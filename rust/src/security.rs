use crate::types::{DatabaseConfig, DatabaseType};
use anyhow::Result;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;

static SQL_READ_COMMANDS: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    ["select", "show", "describe", "desc", "explain", "with"]
        .into_iter()
        .collect()
});
static SQL_WRITE_COMMANDS: &[&str] = &[
    "insert", "update", "delete", "merge", "replace", "drop", "truncate", "alter", "create",
    "grant", "revoke", "call", "copy", "load", "vacuum", "analyze",
];
static SQL_WRITE_PATTERNS: Lazy<Vec<Regex>> = Lazy::new(|| {
    [
        // PostgreSQL SELECT INTO 会创建新表，首词仍是 select，不能按普通查询放行。
        r"(?i)\binto\b",
        // CTE 后接写操作时首词是 with，也需要按写操作拒绝。
        r"(?i)(^|[^\p{L}\p{N}_$])with\s+.+\)\s*(insert|update|delete|merge)\b",
        // SELECT 里也能调用带副作用的函数（终止会话、写序列、导出文件），只读模式要拦住。
        r"(?i)\b(pg_terminate_backend|pg_cancel_backend|pg_reload_conf|pg_rotate_logfile|setval|lo_import|lo_export|dblink_exec)\s*\(",
    ]
    .into_iter()
    .map(|pattern| Regex::new(pattern).expect("SQL 写入模式正则必须合法"))
    .collect()
});
/// 写操作关键字合并成一条正则：只读检查不再每条命令都编译一遍所有关键字。
static SQL_WRITE_KEYWORDS: Lazy<Regex> = Lazy::new(|| {
    let alternatives = SQL_WRITE_COMMANDS
        .iter()
        .map(|keyword| regex::escape(keyword))
        .collect::<Vec<_>>()
        .join("|");
    Regex::new(&format!(
        r"(?i)(^|[^\p{{L}}\p{{N}}_$])({alternatives})($|[^\p{{L}}\p{{N}}_$])"
    ))
    .expect("SQL 写关键字正则必须合法")
});
static REDIS_READ_COMMANDS: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    [
        "get",
        "ping",
        "mget",
        "exists",
        "ttl",
        "pttl",
        "type",
        "strlen",
        "scan",
        "hget",
        "hgetall",
        "hmget",
        "hexists",
        "hlen",
        "hkeys",
        "hvals",
        "lrange",
        "llen",
        "lindex",
        "smembers",
        "scard",
        "sismember",
        "zrange",
        "zrevrange",
        "zcard",
        "zscore",
    ]
    .into_iter()
    .collect()
});
static MONGO_READ_COMMANDS: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    [
        "find",
        "findone",
        "aggregate",
        "count",
        "countdocuments",
        "estimateddocumentcount",
        "distinct",
    ]
    .into_iter()
    .collect()
});
static MONGO_AGGREGATE_WRITE_STAGES: Lazy<HashSet<&'static str>> =
    Lazy::new(|| ["$out", "$merge"].into_iter().collect());

/// 编辑器黑名单输入框的推荐补全项。
///
/// 这是「值得拉黑的高危命令」推荐清单，不是完整枚举：真正决定命令能否执行的判定在
/// `assert_command_allowed` 与 `is_read_only_command`；Redis / MongoDB 采用「只读白名单，
/// 其余视为写」的判定方式，本来也无法穷举，所以推荐项与判定表用途不同、允许不一致。
/// SQL 侧这里取判定表 `SQL_WRITE_COMMANDS` 的并集，避免漏掉已知写命令。
static RECOMMENDED_BLACKLIST_SQL: &[&str] = &[
    "drop", "truncate", "delete", "update", "insert", "merge", "alter", "create", "replace",
    "grant", "revoke", "call", "copy", "load", "vacuum", "analyze",
];
static RECOMMENDED_BLACKLIST_REDIS: &[&str] = &[
    "flushall", "flushdb", "del", "unlink", "set", "mset", "expire", "rename", "hset", "lpush",
    "rpush", "sadd", "zadd", "keys",
];
static RECOMMENDED_BLACKLIST_MONGODB: &[&str] = &[
    "insertOne",
    "insertMany",
    "updateOne",
    "updateMany",
    "replaceOne",
    "deleteOne",
    "deleteMany",
    "findAndModify",
    "findOneAndUpdate",
    "findOneAndDelete",
    "drop",
    "dropDatabase",
    "createIndex",
    "dropIndex",
    "$out",
    "$merge",
];

pub fn recommended_blacklists() -> Value {
    serde_json::json!({
        "sql": RECOMMENDED_BLACKLIST_SQL,
        "redis": RECOMMENDED_BLACKLIST_REDIS,
        "mongodb": RECOMMENDED_BLACKLIST_MONGODB,
    })
}

pub fn normalize_command(command: &str) -> String {
    command.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn get_command_head(command: &str, db_type: &DatabaseType) -> Result<String> {
    let normalized = command;
    if *db_type == DatabaseType::Mongodb {
        return Ok(get_mongo_command_name(&normalized)?.to_lowercase());
    }
    Ok(normalized
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_end_matches(';')
        .to_lowercase())
}

pub fn assert_command_allowed(config: &DatabaseConfig, command: &str) -> Result<()> {
    let readonly = config.readonly.unwrap_or(true);
    if is_sql_database(&config.db_type) {
        if !readonly
            && config
                .blacklist
                .iter()
                .flatten()
                .all(|item| item.trim().is_empty())
        {
            return Ok(());
        }
        return check_sql(&config.db_type, command, |sql| {
            let head = get_command_head(sql, &config.db_type)?;
            assert_not_blacklisted(config, sql, &head)?;
            if readonly && !read_only_sql(sql, &head) {
                anyhow::bail!("只读模式仅允许单条只读查询");
            }
            Ok(())
        });
    }
    let normalized = normalize_command(command);
    let head = get_command_head(&normalized, &config.db_type)?;
    assert_not_blacklisted(config, &normalized, &head)?;
    if readonly && !is_read_only_command(&config.db_type, &normalized)? {
        anyhow::bail!("只读模式拒绝执行命令: {head}");
    }
    Ok(())
}

fn assert_not_blacklisted(
    config: &DatabaseConfig,
    command_for_blacklist: &str,
    head: &str,
) -> Result<()> {
    for item in config.blacklist.as_deref().unwrap_or(&[]) {
        let black = normalize_command(item).to_lowercase();
        if black.is_empty() {
            continue;
        }
        if head == black || has_blacklisted_keyword(command_for_blacklist, &black) {
            anyhow::bail!("黑名单拒绝执行命令: {item}");
        }
    }
    Ok(())
}

fn has_blacklisted_keyword(command: &str, keyword: &str) -> bool {
    keyword_regex(keyword).is_match(command)
}

/// 动态黑名单关键字按内容缓存编译结果，避免每条命令 × 每个关键字都重新编译一次。
fn keyword_regex(keyword: &str) -> Regex {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: Lazy<Mutex<HashMap<String, Regex>>> = Lazy::new(|| Mutex::new(HashMap::new()));
    if let Some(cached) = CACHE
        .lock()
        .expect("黑名单正则缓存锁中毒")
        .get(keyword)
        .cloned()
    {
        return cached;
    }
    let escaped = regex::escape(keyword).replace(r"\ ", r"\s+");
    let re = Regex::new(&format!(
        r"(?i)(^|[^\p{{L}}\p{{N}}_$]){}($|[^\p{{L}}\p{{N}}_$])",
        escaped
    ))
    .expect("黑名单正则必须合法");
    CACHE
        .lock()
        .expect("黑名单正则缓存锁中毒")
        .insert(keyword.to_string(), re.clone());
    re
}

fn is_sql_database(db_type: &DatabaseType) -> bool {
    matches!(
        db_type,
        DatabaseType::Mysql | DatabaseType::Postgres | DatabaseType::Oracle
    )
}

pub fn is_read_only_command(db_type: &DatabaseType, command: &str) -> Result<bool> {
    let head = get_command_head(command, db_type)?;
    match db_type {
        DatabaseType::Redis => Ok(REDIS_READ_COMMANDS.contains(head.as_str())),
        DatabaseType::Mongodb => is_mongo_read_only_command(command),
        DatabaseType::Mysql | DatabaseType::Postgres | DatabaseType::Oracle => {
            Ok(check_sql(db_type, command, |sql| {
                anyhow::ensure!(
                    read_only_sql(sql, &get_command_head(sql, db_type)?),
                    "拒绝非只读 SQL"
                );
                Ok(())
            })
            .is_ok())
        }
    }
}

fn is_mongo_read_only_command(command: &str) -> Result<bool> {
    let parsed: Value = serde_json::from_str(command)
        .map_err(|_| anyhow::anyhow!("MongoDB 命令必须是合法 JSON"))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("MongoDB 命令必须是对象"))?;
    let (operation, payload) = object
        .iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("MongoDB 命令 JSON 不能为空"))?;
    let operation = operation.to_lowercase();
    if !MONGO_READ_COMMANDS.contains(operation.as_str()) {
        return Ok(false);
    }
    if operation == "aggregate" && mongo_payload_has_write_stage(payload) {
        return Ok(false);
    }
    Ok(true)
}

fn mongo_payload_has_write_stage(value: &Value) -> bool {
    let Some(pipeline) = value.get("pipeline").and_then(Value::as_array) else {
        return false;
    };
    pipeline.iter().any(|stage| {
        stage.as_object().is_some_and(|object| {
            object
                .keys()
                .any(|key| MONGO_AGGREGATE_WRITE_STAGES.contains(key.as_str()))
        })
    })
}

fn read_only_sql(sql: &str, head: &str) -> bool {
    // 允许一个末尾分号。字面量已替换成占位符，不会把后续常量误当作尾部空白。
    SQL_READ_COMMANDS.contains(head)
        && !sql.strip_suffix(';').unwrap_or(sql).contains(';')
        && !SQL_WRITE_PATTERNS.iter().any(|p| p.is_match(sql))
        && !SQL_WRITE_KEYWORDS.is_match(sql)
}

// 校验只使用原文派生的副本，交给驱动的 SQL 保持原样。
fn check_sql(db: &DatabaseType, command: &str, check: impl Fn(&str) -> Result<()>) -> Result<()> {
    let chars: Vec<char> = command.chars().collect();
    check(&sql_tokens(db, &chars, false)?)?;
    // MySQL 会话的 NO_BACKSLASH_ESCAPES 未知，涉及反斜杠时两种解释均须通过。
    if *db == DatabaseType::Mysql && command.contains('\\') {
        check(&sql_tokens(db, &chars, true)?)?;
    }
    Ok(())
}

fn sql_tokens(db: &DatabaseType, chars: &[char], backslash: bool) -> Result<String> {
    let mysql = *db == DatabaseType::Mysql;
    let pg = *db == DatabaseType::Postgres;
    let mut result = String::new();
    let mut index = 0;
    while index < chars.len() {
        let char = chars[index];
        let next = chars.get(index + 1).copied();
        let token_start = index == 0 || !identifier_char(chars[index - 1]);
        if *db == DatabaseType::Oracle
            && matches!(char, 'q' | 'Q')
            && next == Some('\'')
            && token_start
        {
            index = find_oracle_quoted_literal_end(chars, index)
                .ok_or_else(|| anyhow::anyhow!("Oracle 引文未闭合"))?;
            result.push_str(" ? ");
            continue;
        }
        if pg && char == '$' && token_start {
            if let Some(end) = find_dollar_quoted_end(chars, index) {
                result.push_str(" ? ");
                index = end;
                continue;
            }
        }
        // MySQL 的双横线后必须有空白或控制字符。PG 中 # 可以是运算符。
        if (char == '-'
            && next == Some('-')
            && (!mysql
                || chars
                    .get(index + 2)
                    .is_some_and(|c| c.is_ascii_whitespace() || c.is_ascii_control())))
            || (mysql && char == '#')
        {
            while index < chars.len() && chars[index] != '\n' && !(pg && chars[index] == '\r') {
                index += 1;
            }
            result.push(' ');
            continue;
        }
        if char == '/' && next == Some('*') {
            // 带版本条件的可执行注释会在服务端运行，无法按普通注释忽略。
            if mysql
                && (chars.get(index + 2) == Some(&'!')
                    || chars[index + 2..].starts_with(&['M', '!']))
            {
                anyhow::bail!("SQL 策略拒绝可执行注释");
            }
            index += 2;
            let mut depth = 1;
            while depth > 0 {
                anyhow::ensure!(index + 1 < chars.len(), "SQL 块注释未闭合");
                if chars[index..].starts_with(&['*', '/']) {
                    depth -= 1;
                    index += 2;
                } else if pg && chars[index..].starts_with(&['/', '*']) {
                    depth += 1;
                    index += 2;
                } else {
                    index += 1;
                }
            }
            result.push(' ');
            continue;
        }
        if matches!(char, '\'' | '"') || (mysql && char == '`') {
            let escape = (backslash && char != '`')
                || (pg
                    && char == '\''
                    && index > 0
                    && matches!(chars[index - 1], 'e' | 'E')
                    && (index == 1 || !identifier_char(chars[index - 2])));
            index += 1;
            loop {
                let Some(&current) = chars.get(index) else {
                    anyhow::bail!("SQL 引文未闭合")
                };
                index += 1;
                if current == char {
                    if chars.get(index) != Some(&char) {
                        break;
                    }
                    index += 1;
                } else if escape && current == '\\' {
                    index += 1;
                }
            }
            result.push_str(" ? ");
            continue;
        }
        result.push(char);
        index += 1;
    }
    Ok(normalize_command(&result))
}

fn identifier_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$') || !c.is_ascii()
}

/// 识别 PostgreSQL dollar-quoting：`$$...$$` 或 `$tag$...$tag$`，返回结束后的下标。
fn find_dollar_quoted_end(chars: &[char], start: usize) -> Option<usize> {
    debug_assert_eq!(chars.get(start), Some(&'$'));
    let mut index = start + 1;
    while index < chars.len() {
        let char = chars[index];
        if char == '$' {
            if index > start + 1 && chars[start + 1].is_ascii_digit() {
                return None;
            }
            let delimiter_len = index - start + 1;
            let mut probe = index + 1;
            while probe + delimiter_len <= chars.len() {
                if (0..delimiter_len).all(|offset| chars[probe + offset] == chars[start + offset]) {
                    return Some(probe + delimiter_len);
                }
                probe += 1;
            }
            return None;
        }
        // 标签只允许标识符字符（含空标签），否则不是 dollar-quoting。
        if !(char.is_alphanumeric() || char == '_') {
            return None;
        }
        index += 1;
    }
    None
}

fn find_oracle_quoted_literal_end(chars: &[char], start: usize) -> Option<usize> {
    let open = *chars.get(start + 2)?;
    let close = match open {
        '[' => ']',
        '(' => ')',
        '{' => '}',
        '<' => '>',
        other => other,
    };
    let mut index = start + 3;
    while index + 1 < chars.len() {
        if chars[index] == close && chars[index + 1] == '\'' {
            return Some(index + 2);
        }
        index += 1;
    }
    None
}

fn get_mongo_command_name(command: &str) -> Result<String> {
    let parsed: Value = serde_json::from_str(command)
        .map_err(|_| anyhow::anyhow!("MongoDB 命令必须是合法 JSON"))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("MongoDB 命令必须是对象"))?;
    object
        .keys()
        .next()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("MongoDB 命令 JSON 不能为空"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_boundaries_respect_dialect_and_keep_data_inert() {
        use DatabaseType::{Mysql, Oracle, Postgres};
        for db in [Mysql, Oracle, Postgres] {
            for end in ["\n", "\r\n"] {
                for tail in ["SELECT 2", "DROP TABLE t", "UPDATE t SET a=1"] {
                    let sql = format!("SELECT 1; -- 备注{end}{tail}");
                    assert!(!is_read_only_command(&db, &sql).unwrap(), "{sql}");
                }
            }
            for sql in [
                "SELECT '; drop' AS v; -- end",
                "SELECT 'it''s; drop'",
                "SELECT 1 /* ; DROP */;",
            ] {
                assert!(is_read_only_command(&db, sql).unwrap(), "{sql}");
            }
        }
        for sql in [
            "select 1--1; drop table t",
            "select 1 /*! into outfile 'out' */",
            "select 1 /*M!100000 INTO DUMPFILE 'out' */",
            "select 1 /*!50000 ; DROP TABLE t */",
            "select 'x' into outfile 'out'",
            "select 1; select 2",
            "select 1; ;",
            "select 1 /*!50000 ; SELECT 2 */",
            "select 1 into/**/outfile 'x'",
            "SELECT 1 /* unclosed",
            "SELECT 'unclosed",
        ] {
            assert!(!is_read_only_command(&Mysql, sql).unwrap(), "{sql}");
        }
        for sql in [
            r"SELECT 1 # 2; DROP TABLE t",
            r"SELECT '\'; DROP TABLE t; -- '",
            "SELECT 1 -- note\r; SELECT 2",
            "SELECT ARRAY[setval('x',1)]",
            "SELECT 1 /* a /* b */ ; DROP */; SELECT 2",
            "SELECT 1; $$text$$",
        ] {
            assert!(!is_read_only_command(&Postgres, sql).unwrap(), "{sql}");
        }
        for sql in [
            r"SELECT E'it\'s; drop'",
            "SELECT /* outer /* x */ DROP */ 1;",
            "SELECT $a$ ; DELETE $a$",
            r"SELECT '\'",
            "SELECT 1 # 2",
        ] {
            assert!(is_read_only_command(&Postgres, sql).unwrap(), "{sql}");
        }
        assert!(is_read_only_command(&Mysql, "SELECT 1 # ; DROP\n;").unwrap());
        assert!(is_read_only_command(&Oracle, "SELECT q'[it's; DROP]' FROM dual").unwrap());
    }

    #[test]
    fn blacklist_only_uses_the_original_boundaries_and_allows_unrelated_statements() {
        for (kind, sql) in [
            ("mysql", "SELECT 1--1; DROP TABLE t"),
            ("mysql", "SELECT 1 /*!50000 DROP TABLE t */"),
            ("postgres", "SELECT 1 # 2; DROP TABLE t"),
            ("postgres", r"SELECT '\'; DROP TABLE t; -- '"),
        ] {
            let cfg = serde_json::from_value(serde_json::json!({
                "type":kind,"url":"unused","readonly":false,"blacklist":["drop","alter table"]
            }))
            .unwrap();
            assert!(assert_command_allowed(&cfg, sql).is_err(), "{sql}");
            assert!(assert_command_allowed(&cfg, "SELECT 1; SELECT 'drop'").is_ok());
            assert!(assert_command_allowed(&cfg, "ALTER /* note */\nTABLE t").is_err());
        }
    }
    #[test]
    fn sql_recommendation_covers_every_sql_write_command() {
        for command in SQL_WRITE_COMMANDS {
            assert!(
                RECOMMENDED_BLACKLIST_SQL.contains(command),
                "推荐黑名单缺少写命令: {command}"
            );
        }
    }

    #[test]
    fn redis_ping_is_read_only() {
        assert!(is_read_only_command(&DatabaseType::Redis, "PING").unwrap());
    }

    #[test]
    fn redis_keys_is_not_read_only() {
        assert!(!is_read_only_command(&DatabaseType::Redis, "KEYS *").unwrap());
    }

    #[test]
    fn postgres_select_into_is_not_read_only() {
        assert!(!is_read_only_command(
            &DatabaseType::Postgres,
            "select * into new_table from users"
        )
        .unwrap());
    }

    #[test]
    fn dollar_quoting_does_not_trip_read_only_check() {
        assert!(is_read_only_command(
            &DatabaseType::Postgres,
            "select $$drop table users$$ as note"
        )
        .unwrap());
        assert!(is_read_only_command(
            &DatabaseType::Postgres,
            "select $tag$update all rows$tag$ as note"
        )
        .unwrap());
    }

    #[test]
    fn wildcard_is_not_dollar_quoting() {
        // `$1` 之类的占位符不能被当成 dollar-quoting 吞掉，关键字仍要能命中。
        assert!(!is_read_only_command(
            &DatabaseType::Postgres,
            "select $1 from users where x = $2 for update"
        )
        .unwrap());
    }

    #[test]
    fn side_effect_functions_are_not_read_only() {
        assert!(!is_read_only_command(
            &DatabaseType::Postgres,
            "select pg_terminate_backend(12345)"
        )
        .unwrap());
        assert!(!is_read_only_command(&DatabaseType::Postgres, "select setval('s', 1)").unwrap());
    }

    #[test]
    fn cte_followed_by_insert_is_not_read_only() {
        assert!(!is_read_only_command(
            &DatabaseType::Postgres,
            "with rows as (select * from users) insert into audit select * from rows"
        )
        .unwrap());
    }

    #[test]
    fn mongo_aggregate_with_out_is_not_read_only() {
        assert!(!is_read_only_command(
            &DatabaseType::Mongodb,
            r#"{"aggregate":{"collection":"users","pipeline":[{"$match":{}},{"$out":"backup"}]}}"#
        )
        .unwrap());
    }

    #[test]
    fn mongo_aggregate_with_merge_is_not_read_only() {
        assert!(!is_read_only_command(
            &DatabaseType::Mongodb,
            r#"{"aggregate":{"collection":"users","pipeline":[{"$merge":{"into":"backup"}}]}}"#
        )
        .unwrap());
    }

    #[test]
    fn mongo_find_is_read_only() {
        assert!(is_read_only_command(
            &DatabaseType::Mongodb,
            r#"{"find":{"collection":"users","filter":{}}}"#
        )
        .unwrap());
    }
}
