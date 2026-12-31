use super::deadline::{log_cleanup, query_timeout, timeout_error};
use super::DatabaseAdapter;
use crate::types::{MetadataRequest, MetadataType, QueryResult};
use crate::utils::masking::mask_secret;
use anyhow::Result;
use async_trait::async_trait;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tokio::process::Command;
use url::Url;
use uuid::Uuid;

pub struct OracleSqlclAdapter {
    url: String,
    sqlcl_path: String,
    java_home: Option<String>,
    /// 单次查询最多返回的行数，`0` 表示不限制。
    max_rows: u64,
}

impl OracleSqlclAdapter {
    pub fn new(url: String, sqlcl_path: String, java_home: Option<String>, max_rows: u64) -> Self {
        Self {
            url,
            sqlcl_path,
            java_home,
            max_rows,
        }
    }

    /// SQLcl 的 `pagesize 50000` 也可能吐出很多行，统一按上限裁剪。
    fn apply_row_limit(&self, result: &mut QueryResult) -> bool {
        if self.max_rows == 0 {
            return false;
        }
        let cap = self.max_rows as usize;
        if result.rows.len() <= cap {
            return false;
        }
        result.rows.truncate(cap);
        result.row_count = Some(result.rows.len() as u64);
        true
    }

    async fn run_sqlcl(&self, command: &str) -> Result<QueryResult> {
        let markers = Markers::new();
        let dir = std::env::temp_dir().join(format!("agent-database-cli-sqlcl-{}", Uuid::new_v4()));
        create_private_dir(&dir)?;
        let _cleanup = ScriptDirectory(dir.clone());
        let script_path = dir.join("command.sql");
        write_private_script(&script_path, &self.build_script(command, &markers))?;
        self.spawn_sqlcl(&script_path, &markers).await
    }

    async fn spawn_sqlcl(&self, script_path: &Path, markers: &Markers) -> Result<QueryResult> {
        let mut command = Command::new(&self.sqlcl_path);
        command
            .arg("-S")
            .arg("/nolog")
            .arg(format!("@{}", script_path.display()))
            .env("NO_COLOR", "1")
            .env("TERM", "dumb")
            .kill_on_drop(true);
        if let Some(java_home) = &self.java_home {
            command.env("JAVA_HOME", java_home);
        }
        // output 持有子进程；超时或外层请求取消时 kill_on_drop 终止并交由 Tokio 回收。
        let output = tokio::time::timeout(query_timeout(), command.output())
            .await
            .map_err(|_| timeout_error())?
            .map_err(|error| anyhow::anyhow!("SQLcl 启动失败: {}", error))?;
        let stdout = strip_ansi(&String::from_utf8_lossy(&output.stdout));
        let stderr = strip_ansi(&String::from_utf8_lossy(&output.stderr));
        let combined = [stdout.trim(), stderr.trim()]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if debug_enabled() {
            eprintln!(
                "[rust-db-cli] sqlcl stdout={} stderr={}",
                mask_secret(stdout.trim()),
                mask_secret(stderr.trim())
            );
        }
        // 结果集里出现 `ORA-` 之类的字样不算失败：只检查标记区以外的输出和 stderr。
        if contains_sqlcl_error(&stdout_without_result(&stdout, markers))
            || contains_sqlcl_error(&stderr)
            || !output.status.success()
        {
            anyhow::bail!("{}", mask_secret(&format!("SQLcl 执行失败: {combined}")));
        }
        let mut result = parse_sqlcl_output(&stdout, markers)?;
        if self.apply_row_limit(&mut result) {
            result.truncated = true;
        }
        Ok(result)
    }

    fn build_script(&self, command: &str, markers: &Markers) -> String {
        format!("set heading on\nset feedback off\nset pagesize 50000\nset linesize 32767\nset sqlformat json\nwhenever sqlerror exit sql.sqlcode\nconnect {}\nprompt {}\n{};\nprompt {}\nexit", self.build_connect_string(), markers.begin, normalize_sqlcl_sql(command), markers.end)
    }

    fn build_connect_string(&self) -> String {
        let parsed = Url::parse(&self.url).expect("Oracle URL 已在配置阶段校验");
        let user = percent_decode(parsed.username());
        let password = quote_password(&percent_decode(parsed.password().unwrap_or("")));
        let service = parsed.path().trim_start_matches('/');
        format!(
            "{user}/{password}@//{}:{}/{}",
            parsed.host_str().unwrap_or("localhost"),
            parsed.port().unwrap_or(1521),
            service
        )
    }
}

#[async_trait]
impl DatabaseAdapter for OracleSqlclAdapter {
    async fn connect(&mut self) -> Result<()> {
        Ok(())
    }
    async fn disconnect(&mut self) -> Result<()> {
        Ok(())
    }
    async fn test(&mut self) -> Result<()> {
        self.execute("select 1 from dual").await.map(|_| ())
    }
    async fn execute(&mut self, command: &str) -> Result<QueryResult> {
        self.run_sqlcl(command).await
    }
    async fn metadata(&mut self, request: MetadataRequest) -> Result<QueryResult> {
        match request.request_type {
            MetadataType::Tables => {
                self.execute("select table_name from user_tables order by table_name")
                    .await
            }
            MetadataType::Columns => {
                let table = request
                    .table
                    .ok_or_else(|| anyhow::anyhow!("columns 元信息查询必须提供 --table"))?
                    .replace('\'', "''")
                    .to_uppercase();
                self.execute(&format!("select table_name, column_name, data_type from user_tab_columns where table_name = '{}' order by column_id", table)).await
            }
            _ => anyhow::bail!("当前数据库不支持元信息类型: {:?}", request.request_type),
        }
    }
}

/// 请求取消也会执行清理，避免遗留含连接凭据的临时脚本。
/// 清理上次强退留下的临时脚本目录；只动超过一天的，避免误删并发查询。
pub(crate) fn cleanup_stale_script_dirs() {
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name
            .to_string_lossy()
            .starts_with("agent-database-cli-sqlcl-")
        {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|meta| meta.modified()) else {
            continue;
        };
        let Ok(age) = now.duration_since(modified) else {
            continue;
        };
        if age >= std::time::Duration::from_secs(24 * 60 * 60) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

struct ScriptDirectory(PathBuf);

impl Drop for ScriptDirectory {
    fn drop(&mut self) {
        log_cleanup(fs::remove_dir_all(&self.0).map_err(Into::into));
    }
}

struct Markers {
    begin: String,
    end: String,
}
impl Markers {
    fn new() -> Self {
        let id = Uuid::new_v4();
        Self {
            begin: format!("__AGENT_DATABASE_CLI_BEGIN_{id}__"),
            end: format!("__AGENT_DATABASE_CLI_END_{id}__"),
        }
    }
}
fn normalize_sqlcl_sql(command: &str) -> String {
    command.trim().trim_end_matches(';').to_string()
}
fn quote_password(password: &str) -> String {
    format!("\"{}\"", password.replace('"', "\\\""))
}
fn percent_decode(value: &str) -> String {
    // userinfo 是 percent-encoding，不是表单编码：`+` 不能被解成空格。
    percent_encoding::percent_decode_str(value)
        .decode_utf8_lossy()
        .into_owned()
}

/// ANSI 颜色码正则只编译一次。
static ANSI_PATTERN: once_cell::sync::Lazy<regex::Regex> =
    once_cell::sync::Lazy::new(|| regex::Regex::new(r"\x1b\[[0-9;]*m").expect("ANSI 正则必须合法"));

fn strip_ansi(value: &str) -> String {
    ANSI_PATTERN.replace_all(value, "").to_string()
}

/// 结果集（begin..end 标记之间）里可能合法地出现 `ORA-` 之类字样，判定失败时要排除。
fn stdout_without_result(stdout: &str, markers: &Markers) -> String {
    let begin = stdout.find(&markers.begin);
    let end = stdout
        .find(&markers.end)
        .map(|index| index + markers.end.len());
    match (begin, end) {
        (Some(begin), Some(end)) if end > begin => {
            format!("{}\n{}", &stdout[..begin], &stdout[end..])
        }
        _ => stdout.to_string(),
    }
}

/// 临时目录里是含明文连接串的脚本：目录 700、脚本 600。
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

fn write_private_script(path: &Path, payload: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(payload.as_bytes())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, payload)
    }
}
fn contains_sqlcl_error(value: &str) -> bool {
    ["ORA-", "SP2-", "SQL Error"]
        .iter()
        .any(|item| value.contains(item))
}
fn debug_enabled() -> bool {
    std::env::var("AGENT_DATABASE_CLI_DEBUG").is_ok()
}
fn parse_sqlcl_output(stdout: &str, markers: &Markers) -> Result<QueryResult> {
    let payload = extract_marked_output(stdout, markers).unwrap_or(stdout);
    let json_start = find_json_start(payload);
    if let Some(start) = json_start {
        let slice = &payload[start..];
        if let Some(value) = parse_first_json_value(slice) {
            return Ok(sqlcl_json_to_query_result(value));
        }
    }
    let text = payload.trim();
    Ok(QueryResult {
        truncated: false,
        rows: vec![serde_json::json!({ "output": text })],
        fields: Some(vec!["output".to_string()]),
        row_count: if text.is_empty() { Some(0) } else { Some(1) },
    })
}

fn extract_marked_output<'a>(stdout: &'a str, markers: &Markers) -> Option<&'a str> {
    let begin = stdout.find(&markers.begin)? + markers.begin.len();
    let end = stdout[begin..].find(&markers.end)? + begin;
    Some(&stdout[begin..end])
}

fn parse_first_json_value(value: &str) -> Option<Value> {
    serde_json::Deserializer::from_str(value.trim())
        .into_iter::<Value>()
        .next()
        .and_then(Result::ok)
}

fn find_json_start(value: &str) -> Option<usize> {
    match (value.find('{'), value.find('[')) {
        (Some(object), Some(array)) => Some(object.min(array)),
        (Some(object), None) => Some(object),
        (None, Some(array)) => Some(array),
        (None, None) => None,
    }
}

fn sqlcl_json_to_query_result(value: Value) -> QueryResult {
    if let Some(result) = value
        .get("results")
        .and_then(Value::as_array)
        .and_then(|results| results.first())
    {
        let rows = result
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let fields = result
            .get("columns")
            .and_then(Value::as_array)
            .map(|columns| {
                columns
                    .iter()
                    .filter_map(|column| {
                        column
                            .get("name")
                            .and_then(Value::as_str)
                            .map(ToString::to_string)
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|fields| !fields.is_empty());
        return QueryResult {
            truncated: false,
            row_count: Some(rows.len() as u64),
            rows,
            fields,
        };
    }
    let rows = value.as_array().cloned().unwrap_or_else(|| vec![value]);
    QueryResult {
        truncated: false,
        row_count: Some(rows.len() as u64),
        rows,
        fields: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn sqlcl_timeout_and_cancellation_kill_process_and_remove_script() {
        use std::os::unix::fs::PermissionsExt;
        use tokio::time::{sleep, timeout, Duration};
        for cancel in [false, true] {
            let dir = std::env::temp_dir().join(format!("agent-db-sqlcl-test-{}", Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            let _cleanup = ScriptDirectory(dir.clone());
            let executable = dir.join("fake-sqlcl");
            let pid_path = dir.join("pid");
            let script_path_record = dir.join("script-path");
            // exec 让 sleep 与启动进程共用 PID，验证终止的确实是执行中的子进程。
            fs::write(
                &executable,
                format!(
                    "#!/bin/sh\necho $$ > '{}'\nprintf '%s' \"$3\" > '{}'\nexec sleep 30\n",
                    pid_path.display(),
                    script_path_record.display()
                ),
            )
            .unwrap();
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
            let mut adapter = OracleSqlclAdapter::new(
                "oracle://test:test@localhost/FREEPDB1".to_string(),
                executable.to_string_lossy().into_owned(),
                None,
                0,
            );
            let (expire, expired) = tokio::sync::oneshot::channel::<()>();
            let query = tokio::spawn(async move {
                let operation = adapter.execute("select 1 from dual");
                tokio::pin!(operation);
                // 进程启动速度不属于超时断言；等测试确认启动后再施加期限。
                tokio::select! {
                    _ = &mut operation => panic!("测试子进程不应提前结束"),
                    _ = expired => timeout(Duration::from_millis(30), operation).await,
                }
            });
            let (pid, command_path) = timeout(Duration::from_secs(5), async {
                loop {
                    let pid = fs::read_to_string(&pid_path)
                        .ok()
                        .and_then(|value| value.trim().parse::<i32>().ok());
                    let path = fs::read_to_string(&script_path_record)
                        .ok()
                        .filter(|value| !value.is_empty());
                    if let (Some(pid), Some(path)) = (pid, path) {
                        break (pid, path);
                    }
                    sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            let command_path = command_path.trim_start_matches('@');
            assert!(Path::new(command_path).exists());
            if cancel {
                query.abort();
                assert!(query.await.unwrap_err().is_cancelled());
            } else {
                expire.send(()).unwrap();
                assert!(query.await.unwrap().is_err());
            }
            timeout(Duration::from_secs(2), async {
                // kill(pid, 0) 只探测进程是否存在，不发送信号。
                while unsafe { libc::kill(pid, 0) } == 0 {
                    sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            assert!(!Path::new(command_path).exists());
        }
    }

    #[test]
    fn parse_sqlcl_output_uses_markers_and_sqlcl_json_shape() {
        let markers = Markers {
            begin: "__BEGIN__".to_string(),
            end: "__END__".to_string(),
        };
        let stdout = r#"
SQLcl: Release 26
__BEGIN__
{"results":[{"columns":[{"name":"ONE","type":"NUMBER"}],"items":[{"one":1}]}]}
__END__
Disconnected from Oracle Database
"#;

        let result = parse_sqlcl_output(stdout, &markers).unwrap();

        assert_eq!(result.row_count, Some(1));
        assert_eq!(result.fields, Some(vec!["ONE".to_string()]));
        assert_eq!(result.rows, vec![serde_json::json!({ "one": 1 })]);
    }

    #[test]
    fn parse_sqlcl_output_ignores_trailing_text_after_json() {
        let markers = Markers {
            begin: "__BEGIN__".to_string(),
            end: "__END__".to_string(),
        };
        let stdout = "__BEGIN__\n[{\"ONE\":1}]\n1 row selected.\n__END__";

        let result = parse_sqlcl_output(stdout, &markers).unwrap();

        assert_eq!(result.row_count, Some(1));
        assert_eq!(result.rows, vec![serde_json::json!({ "ONE": 1 })]);
    }

    #[test]
    fn build_connect_string_decodes_url_credentials() {
        let adapter = OracleSqlclAdapter::new(
            "oracle://test%40user:p%40ss%2Fword@127.0.0.1:1521/service".to_string(),
            "sql".to_string(),
            None,
            0,
        );

        assert_eq!(
            adapter.build_connect_string(),
            "test@user/\"p@ss/word\"@//127.0.0.1:1521/service"
        );
    }

    #[test]
    fn percent_decode_keeps_plus_like_the_real_password() {
        // 以前走 form_urlencoded，`+` 会被解成空格，导致口令错。
        assert_eq!(percent_decode("p+ss%26word"), "p+ss&word");
    }
}

#[cfg(test)]
mod regression_invariants {
    use super::*;
    use serde_json::json;

    #[test]
    fn marked_rows_and_errors_stay_separate_across_limits() {
        let markers = Markers {
            begin: "<begin>".into(),
            end: "<end>".into(),
        };
        for newline in ["\n", "\r\n"] {
            for error in ["ORA-12345", "SP2-0001", "SQL Error"] {
                for count in 0..=5 {
                    let rows: Vec<_> = (0..count)
                        .map(|i| json!({"N": i, "S": format!("中{error}\n}}[")}))
                        .collect();
                    let payload = json!({"results": [{"columns": [{"name":"N"}, {"name":"S"}], "items": rows}]});
                    let raw = format!(
                        "[0]{newline}<begin>{newline}SQL> {payload}{newline}done [1]<end>{{}}"
                    );
                    assert!(!contains_sqlcl_error(&stdout_without_result(
                        &raw, &markers
                    )));
                    for outside in [format!("{error}{raw}"), format!("{raw}{error}")] {
                        assert!(contains_sqlcl_error(&stdout_without_result(
                            &outside, &markers
                        )));
                    }
                    for limit in 0..=6 {
                        let adapter =
                            OracleSqlclAdapter::new(String::new(), String::new(), None, limit);
                        let mut result = parse_sqlcl_output(&raw, &markers).unwrap();
                        assert_eq!(result.fields.as_ref().unwrap(), &["N", "S"]);
                        let keep = if limit == 0 {
                            count
                        } else {
                            count.min(limit as usize)
                        };
                        assert_eq!(adapter.apply_row_limit(&mut result), keep < count);
                        assert_eq!(result.rows, rows[..keep]);
                        assert_eq!(result.row_count, Some(keep as u64));
                    }
                }
            }
        }
    }

    #[test]
    fn userinfo_decodes_once_without_form_splitting() {
        let parts = [
            ("+", "+"),
            ("%2B", "+"),
            ("%26", "&"),
            ("%3D", "="),
            ("%252F", "%2F"),
            ("%40", "@"),
            ("%E4%B8%AD", "中"),
            ("%20", " "),
        ];
        for (a, left) in parts {
            for (b, right) in parts {
                let url = format!("oracle://u:{a}{b}@db.test/service");
                let adapter = OracleSqlclAdapter::new(url, String::new(), None, 0);
                assert_eq!(
                    adapter.build_connect_string(),
                    format!("u/\"{left}{right}\"@//db.test:1521/service")
                );
            }
        }
    }
}
