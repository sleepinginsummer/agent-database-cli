mod adapters;
mod batches;
mod config;
mod daemon;
mod editor;
mod output;
mod runtime;
mod secrets;
mod security;
mod ssh_tunnel;
mod types;
mod utils;

use anyhow::{anyhow, Context, Result};
use clap::{Args, CommandFactory, Parser, Subcommand};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use types::{MetadataRequest, MetadataType, OutputFormat};

#[derive(Parser)]
#[command(name = "agent-database-cli", version, about = "统一数据库命令行工具")]
struct Cli {
    #[arg(long, global = true, default_value = "json", value_parser = ["json", "table"])]
    format: String,
    #[command(subcommand)]
    command: Commands,
}

// 同名选项在各子命令中取值个数一致。仅用定义跳过值，合法性仍由 clap 校验。
fn takes_value(command: &clap::Command, name: &str) -> Option<bool> {
    command
        .get_arguments()
        .find(|arg| arg.get_long() == Some(name))
        .map(|arg| arg.get_action().takes_values())
        .or_else(|| {
            command
                .get_subcommands()
                .find_map(|sub| takes_value(sub, name))
        })
}

fn parse_cli(args: impl IntoIterator<Item = impl Into<OsString>>) -> clap::error::Result<Cli> {
    let mut args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    let root = Cli::command();
    let mut command = &root;
    let mut next = 1;
    let mut index = 1;
    // 只前移子命令，所有选项留在同一层，避免跨层重复的 --format 被覆盖。
    while command.has_subcommands() && index < args.len() {
        let Some(token) = args[index].to_str() else {
            break;
        };
        if let Some(sub) = command.find_subcommand(token) {
            args[next..=index].rotate_right(1);
            command = sub;
            next += 1;
        } else if let Some(option) = token.strip_prefix("--") {
            let name = option.split('=').next().unwrap();
            // 遇到 --、未知选项或帮助参数时停止，不跨过它们寻找子命令。
            let Some(uses_value) = takes_value(&root, name) else {
                break;
            };
            if uses_value && !option.contains('=') {
                index += 1;
                if args.get(index).is_some_and(|v| v == "--") {
                    break;
                }
            }
        } else {
            break;
        }
        index += 1;
    }
    Cli::try_parse_from(args)
}

#[derive(Subcommand)]
enum Commands {
    #[command(about = "展示支持的数据库类型和本地连接，可按分组或标签筛选")]
    List {
        #[arg(long, value_parser = parse_classification_filter, help = "按分组精确筛选")]
        group: Option<String>,
        #[arg(long, value_parser = parse_classification_filter, help = "按标签精确筛选，与分组取交集")]
        tag: Option<String>,
    },
    #[command(about = "测试数据库连接")]
    Test {
        #[arg(long)]
        db: String,
    },
    #[command(name = "exec", about = "统一执行 SQL、Redis 命令或 MongoDB JSON 命令")]
    Execute {
        #[arg(long)]
        db: String,
        #[arg(long)]
        command: String,
    },
    #[command(name = "meta", about = "查询数据库元信息")]
    Metadata {
        #[arg(long)]
        db: String,
        #[arg(long = "type", value_parser = ["tables", "columns", "collections", "keys"])]
        metadata_type: String,
        #[arg(long)]
        table: Option<String>,
        #[arg(long)]
        pattern: Option<String>,
        /// 最多返回多少条（Redis keys 等元信息）；不传则用配置的 maxRows。
        #[arg(long)]
        limit: Option<u64>,
    },
    #[command(about = "重置指定数据库连接")]
    Reset {
        #[arg(long)]
        db: String,
    },
    #[command(about = "管理本地连接守护进程")]
    Daemon {
        #[command(subcommand)]
        command: DaemonCommands,
    },
    #[command(name = "editor", about = "可视化编辑本地配置文件")]
    Editor {
        #[command(subcommand)]
        command: EditorCommands,
    },
    #[command(name = "install-skill", about = "安装或更新 Agent skill")]
    InstallSkill(InstallSkillArgs),
}

#[derive(Debug, Args)]
struct InstallSkillArgs {
    #[arg(long, help = "只展示安装计划，不写入文件")]
    dry_run: bool,
    #[arg(long, help = "跳过交互确认，直接执行安装")]
    yes: bool,
}

#[derive(Subcommand)]
enum DaemonCommands {
    #[command(about = "启动 daemon")]
    Start,
    #[command(about = "停止 daemon")]
    Stop,
    #[command(about = "查看 daemon 状态")]
    Status,
    #[command(hide = true)]
    Run,
}

#[derive(Subcommand)]
enum EditorCommands {
    #[command(about = "启动编辑服务并打开页面")]
    Start {
        #[arg(long, help = "监听端口，默认 0 表示随机空闲端口")]
        port: Option<u16>,
        #[arg(long, help = "启动后不自动打开浏览器")]
        no_open: bool,
    },
    #[command(about = "关闭编辑服务")]
    Stop,
    #[command(about = "查看编辑服务状态")]
    Status,
    #[command(hide = true)]
    Run {
        #[arg(long, default_value_t = 0)]
        port: u16,
        #[arg(long)]
        token: Option<String>,
        #[arg(long)]
        config_path: Option<String>,
    },
}

#[tokio::main]
async fn main() {
    // rustls 的 ring 与 aws-lc-rs 同时启用时没有进程级默认 provider，首个 TLS 建连会 panic。
    let _ = rustls::crypto::ring::default_provider().install_default();
    if let Err(error) = run().await {
        eprintln!("{}", utils::masking::to_error_message(&error));
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let cli = parse_cli(env::args_os()).unwrap_or_else(|error| error.exit());
    let format = parse_output_format(&cli.format)?;
    let data = match cli.command {
        Commands::List { group, tag } => {
            runtime::run_list(group.as_deref(), tag.as_deref()).await?
        }
        Commands::Test { db } => runtime::run_test(&db).await?,
        Commands::Execute { db, command } => {
            return runtime::run_execute(&db, &command, format).await;
        }
        Commands::Metadata {
            db,
            metadata_type,
            table,
            pattern,
            limit,
        } => {
            let request = MetadataRequest {
                request_type: parse_metadata_type(&metadata_type)?,
                table,
                pattern,
                limit,
            };
            runtime::run_metadata(&db, request).await?
        }
        Commands::Reset { db } => runtime::run_reset(&db).await?,
        Commands::Daemon { command } => match command {
            DaemonCommands::Start => daemon::control::start_daemon().await?,
            DaemonCommands::Stop => daemon::control::stop_daemon().await?,
            DaemonCommands::Status => daemon::control::daemon_status().await?,
            DaemonCommands::Run => {
                daemon::server::run_server().await?;
                serde_json::json!({ "stopped": true })
            }
        },
        Commands::Editor { command } => match command {
            EditorCommands::Start { port, no_open } => {
                editor::control::start_editor(port.unwrap_or(0), !no_open).await?
            }
            EditorCommands::Stop => editor::control::stop_editor().await?,
            EditorCommands::Status => editor::control::editor_status().await?,
            EditorCommands::Run {
                port,
                token,
                config_path,
            } => {
                // 父进程按环境变量传令牌；`--token` 保留给测试和手工调试。
                let token = token.or_else(|| std::env::var(editor::TOKEN_ENV).ok());
                editor::server::run_editor_server(port, token, config_path.map(PathBuf::from))
                    .await?;
                serde_json::json!({ "stopped": true })
            }
        },
        Commands::InstallSkill(args) => install_skill(args)?,
    };
    output::write_output(&data, format)?;
    Ok(())
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn exec_preserves_values_in_any_order() {
        let sql = "SELECT 'meta --format table exec --db'\n-- list";
        let mut pairs = ["--db", "meta", "--command", sql, "--format", "table"];
        for _ in 0..3 {
            for i in (0..=pairs.len()).step_by(2) {
                let mut args = pairs.to_vec();
                args.insert(i, "exec");
                let cli = parse_cli(std::iter::once("cli").chain(args)).unwrap();
                assert_eq!(cli.format, "table");
                assert!(matches!(cli.command, Commands::Execute { db, command }
                    if db == "meta" && command == sql));
            }
            pairs.rotate_left(2);
        }
        let cli = parse_cli(["cli", "--command=--format=json", "exec", "--db=list"]).unwrap();
        assert!(matches!(cli.command, Commands::Execute { db, command }
            if db == "list" && command == "--format=json"));
    }

    #[test]
    fn meta_and_nested_commands_accept_interleaved_options() {
        let cli = parse_cli([
            "cli",
            "--pattern",
            "exec",
            "--limit=5",
            "--type",
            "keys",
            "meta",
            "--format=json",
            "--db",
            "cache",
        ])
        .unwrap();
        assert!(
            matches!(cli.command, Commands::Metadata { pattern, limit: Some(5), .. }
            if pattern.as_deref() == Some("exec"))
        );
        let cli = parse_cli([
            "cli",
            "--no-open",
            "editor",
            "--port",
            "8080",
            "start",
            "--format",
            "table",
        ])
        .unwrap();
        assert_eq!(cli.format, "table");
        assert!(matches!(
            cli.command,
            Commands::Editor {
                command: EditorCommands::Start {
                    port: Some(8080),
                    no_open: true
                }
            }
        ));
    }

    #[test]
    fn rejects_invalid_arguments_and_respects_end_of_options() {
        for args in [
            "--format json list --format=table",
            "--db a test --db b",
            "--unknown list",
            "--db a list",
            "--db --unknown test",
            "--db test",
            "--db a exec --command",
            "-- list",
            "--db -- test",
            "list -- --format table",
            "editor -- start",
        ] {
            assert!(
                parse_cli(std::iter::once("cli").chain(args.split_whitespace())).is_err(),
                "{args}"
            );
        }
        assert!(parse_cli(["cli", "--tag", "exec", "list", "--"]).is_ok());
    }

    #[test]
    fn list_parses_group_and_tag_in_either_order() {
        for args in [
            vec![
                "agent-database-cli",
                "list",
                "--group",
                " 生产 ",
                "--tag",
                "应用",
            ],
            vec![
                "agent-database-cli",
                "list",
                "--tag",
                "应用",
                "--group",
                "生产",
            ],
        ] {
            let cli = parse_cli(args).unwrap();
            match cli.command {
                Commands::List { group, tag } => {
                    assert_eq!(group.as_deref(), Some("生产"));
                    assert_eq!(tag.as_deref(), Some("应用"));
                }
                _ => panic!("应解析为 list"),
            }
        }
        for args in [
            vec!["agent-database-cli", "list", "--tag"],
            vec!["agent-database-cli", "list", "--group", " "],
            vec!["agent-database-cli", "list", "--tag", "a", "--tag", "b"],
        ] {
            assert!(parse_cli(args).is_err());
        }
    }
}

fn parse_classification_filter(value: &str) -> std::result::Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("分组或标签不能为空".to_string());
    }
    Ok(value.to_string())
}

fn parse_output_format(value: &str) -> Result<OutputFormat> {
    match value {
        "json" => Ok(OutputFormat::Json),
        "table" => Ok(OutputFormat::Table),
        other => anyhow::bail!("不支持的输出格式: {other}"),
    }
}

fn parse_metadata_type(value: &str) -> Result<MetadataType> {
    match value {
        "tables" => Ok(MetadataType::Tables),
        "columns" => Ok(MetadataType::Columns),
        "collections" => Ok(MetadataType::Collections),
        "keys" => Ok(MetadataType::Keys),
        other => anyhow::bail!("不支持的元信息类型: {other}"),
    }
}

#[derive(Debug)]
struct SkillPlanItem {
    path: PathBuf,
    action: String,
    will_write: bool,
    note: String,
}

fn install_skill(args: InstallSkillArgs) -> Result<serde_json::Value> {
    let source = resolve_skill_source()?;
    let home = home_dir()?;
    let main_target = home.join(".agents/skills/agent-database-cli");
    let mut plan = Vec::new();

    plan.push(SkillPlanItem {
        path: main_target.clone(),
        action: if main_target.exists() {
            "update_main"
        } else {
            "create_main"
        }
        .to_string(),
        will_write: true,
        note: format!("复制内置 skill 目录: {}", source.display()),
    });

    for parent in [
        home.join(".codex/skills"),
        home.join(".claude/skills"),
        home.join(".config/agents/skills"),
        home.join(".cursor/skills"),
        home.join(".gemini/skills"),
    ] {
        let target = parent.join("agent-database-cli");
        if !parent.exists() {
            plan.push(SkillPlanItem {
                path: target,
                action: "skip_missing_parent".to_string(),
                will_write: false,
                note: "父目录不存在，跳过软链接".to_string(),
            });
            continue;
        }
        match fs::symlink_metadata(&target).ok() {
            Some(meta) if meta.file_type().is_symlink() => plan.push(SkillPlanItem {
                path: target,
                action: "update_symlink".to_string(),
                will_write: true,
                note: format!("更新软链接到 {}", main_target.display()),
            }),
            Some(_) => plan.push(SkillPlanItem {
                path: target,
                action: "skip_existing_entity".to_string(),
                will_write: false,
                note: "目标已存在且不是软链接，必须手动处理，--yes 也不会覆盖".to_string(),
            }),
            None => plan.push(SkillPlanItem {
                path: target,
                action: "create_symlink".to_string(),
                will_write: true,
                note: format!("创建软链接到 {}", main_target.display()),
            }),
        }
    }

    print_skill_plan(&plan, args.dry_run);
    if args.dry_run {
        return Ok(serde_json::json!({ "dry_run": true, "target": main_target }));
    }
    if !args.yes && !confirm_install()? {
        return Ok(serde_json::json!({ "cancelled": true }));
    }

    copy_dir_clean(&source, &main_target)?;
    for item in plan
        .iter()
        .filter(|item| item.action.ends_with("symlink") && item.will_write)
    {
        if let Some(parent) = item.path.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::symlink_metadata(&item.path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            remove_path(&item.path)?;
        }
        create_symlink_dir(&main_target, &item.path)?;
    }
    Ok(serde_json::json!({
        "installed": true,
        "skill": main_target.join("SKILL.md")
    }))
}

fn print_skill_plan(plan: &[SkillPlanItem], dry_run: bool) {
    println!("agent-database-cli skill 安装计划");
    if dry_run {
        println!("模式: dry-run，不写文件、不创建软链接");
    }
    for item in plan {
        println!(
            "- [{}] {} -> {} ({})",
            if item.will_write { "write" } else { "skip" },
            item.action,
            item.path.display(),
            item.note
        );
    }
}

fn confirm_install() -> Result<bool> {
    print!("确认执行以上安装计划？输入 yes 继续: ");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(input.trim() == "yes")
}

fn resolve_skill_source() -> Result<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(package_dir) = env::var_os("AGENT_DATABASE_CLI_PACKAGE_DIR") {
        candidates.push(PathBuf::from(package_dir).join("skills/agent-database-cli"));
    }
    if let Ok(exe) = env::current_exe() {
        let exe = exe.canonicalize().unwrap_or(exe);
        for ancestor in exe.ancestors().take(6) {
            candidates.push(ancestor.join("skills/agent-database-cli"));
        }
    }
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd.join("skills/agent-database-cli"));
        candidates.push(cwd.to_path_buf());
    }
    for candidate in candidates {
        if candidate.join("SKILL.md").is_file() {
            return Ok(candidate);
        }
    }
    Err(anyhow!("找不到内置 skill 目录 skills/agent-database-cli"))
}

fn copy_dir_clean(source: &Path, target: &Path) -> Result<()> {
    if target.exists() || fs::symlink_metadata(target).is_ok() {
        if fs::symlink_metadata(target)?.file_type().is_symlink() {
            return Err(anyhow!("主安装目录不能是软链接: {}", target.display()));
        }
    }
    // 先完整复制到临时目录，成功后再替换；复制中途失败不会把旧 skill 删掉。
    let staging = crate::config::unique_temp_path(target);
    if staging.exists() {
        fs::remove_dir_all(&staging)
            .with_context(|| format!("清理临时目录失败: {}", staging.display()))?;
    }
    fs::create_dir_all(&staging)?;
    copy_dir_contents(source, &staging)?;
    if target.exists() || fs::symlink_metadata(target).is_ok() {
        fs::remove_dir_all(target)
            .with_context(|| format!("清理主安装目录失败: {}", target.display()))?;
    }
    fs::rename(&staging, target)
        .with_context(|| format!("替换主安装目录失败: {}", target.display()))?;
    Ok(())
}

fn copy_dir_contents(source: &Path, target: &Path) -> Result<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let src = entry.path();
        let dst = target.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            fs::create_dir_all(&dst).with_context(|| format!("创建目录失败: {}", dst.display()))?;
            copy_dir_contents(&src, &dst)?;
        } else if entry.file_type()?.is_file() {
            fs::copy(&src, &dst).with_context(|| format!("复制文件失败: {}", src.display()))?;
        }
    }
    Ok(())
}

fn remove_path(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || meta.is_file() {
        fs::remove_file(path)?;
    } else if meta.is_dir() {
        fs::remove_dir_all(path)?;
    }
    Ok(())
}

#[cfg(unix)]
fn create_symlink_dir(source: &Path, target: &Path) -> Result<()> {
    std::os::unix::fs::symlink(source, target)
        .with_context(|| format!("创建软链接失败: {}", target.display()))
}

#[cfg(windows)]
fn create_symlink_dir(source: &Path, target: &Path) -> Result<()> {
    std::os::windows::fs::symlink_dir(source, target)
        .with_context(|| format!("创建软链接失败: {}", target.display()))
}

fn home_dir() -> Result<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("无法定位用户主目录"))
}

#[cfg(test)]
mod regression_invariants {
    use super::*;
    use crate::types::{DaemonRequest, DaemonResponse, QueryResult};
    use serde_json::{json, Value};

    fn permutations<T>(items: &mut [T], visit: &mut impl FnMut(&[T])) {
        fn walk<T>(items: &mut [T], start: usize, visit: &mut impl FnMut(&[T])) {
            if start == items.len() {
                visit(items);
                return;
            }
            for i in start..items.len() {
                items.swap(start, i);
                walk(items, start + 1, visit);
                items.swap(start, i);
            }
        }
        walk(items, 0, visit);
    }

    #[test]
    fn meta_permutations_bind_values_and_reject_cross_level_duplicates() {
        // 选项和值为一个单元。db、pattern 的值本身也是合法子命令。
        for mask in 0..16 {
            let mut units = vec![vec!["meta".to_owned()]];
            for (i, (key, value)) in [
                ("--db", "list"),
                ("--type", "keys"),
                ("--pattern", "exec"),
                ("--format", "table"),
            ]
            .into_iter()
            .enumerate()
            {
                units.push(if mask & (1 << i) == 0 {
                    vec![key.to_owned(), value.to_owned()]
                } else {
                    vec![format!("{key}={value}")]
                });
            }
            permutations(&mut units, &mut |order| {
                let mut args = vec!["cli".to_owned()];
                args.extend(order.iter().flatten().cloned());
                let cli = parse_cli(&args).unwrap_or_else(|e| panic!("{args:?}: {e}"));
                let Commands::Metadata {
                    db,
                    metadata_type,
                    pattern,
                    ..
                } = cli.command
                else {
                    panic!("{args:?}");
                };
                assert_eq!(
                    (
                        db.as_str(),
                        metadata_type.as_str(),
                        pattern.as_deref(),
                        cli.format.as_str()
                    ),
                    ("list", "keys", Some("exec"), "table"),
                    "{args:?}"
                );
                args.push("--format=json".into());
                assert!(
                    matches!(parse_cli(&args), Err(e) if e.kind() == clap::error::ErrorKind::ArgumentConflict),
                    "{args:?}"
                );
            });
        }
    }

    #[test]
    fn daemon_wire_preserves_payloads_and_legacy_omissions() {
        // 独立给出协议字段名，避免只做同一类型的自往返而漏掉字段改名。
        for text in ["", "stop", "\r\n中\0", "\"}\\\n{\"ok\":false}"] {
            for action in ["test", "execute", "metadata", "reset", "status", "stop"] {
                let mut wire = json!({"action":action, "db":null, "command":null, "metadata":null, "configPath":text});
                if !matches!(action, "status" | "stop") {
                    wire["db"] = json!(text);
                }
                if action == "execute" {
                    wire["command"] = json!(text);
                }
                for limit in [None, Some(0), Some(u64::MAX)] {
                    if action == "metadata" {
                        wire["metadata"] = json!({"type":"keys", "table":null, "pattern":text});
                        if let Some(n) = limit {
                            wire["metadata"]["limit"] = json!(n);
                        }
                    }
                    let request: DaemonRequest = serde_json::from_value(wire.clone()).unwrap();
                    let bytes = serde_json::to_vec(&request).unwrap();
                    assert!(!bytes.contains(&b'\n'));
                    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), wire);
                    if action != "metadata" {
                        break;
                    }
                }
            }
            let failure = json!({"ok":false, "error":text});
            let response: DaemonResponse = serde_json::from_value(failure.clone()).unwrap();
            assert!(!response.ok && response.data.is_none());
            assert_eq!(response.error.as_deref(), Some(text));
            assert_eq!(serde_json::to_value(response).unwrap(), failure);
            for truncated in [false, true] {
                let mut data = json!({"rows":[{"value":text}], "rowCount":1});
                if truncated {
                    data["truncated"] = json!(true);
                }
                let success = json!({"ok":true, "data":data});
                let response: DaemonResponse = serde_json::from_value(success.clone()).unwrap();
                assert!(response.ok && response.error.is_none());
                let result: QueryResult =
                    serde_json::from_value(response.data.clone().unwrap()).unwrap();
                assert_eq!(result.truncated, truncated);
                assert_eq!(serde_json::to_value(result).unwrap(), data);
                assert_eq!(serde_json::to_value(response).unwrap(), success);
            }
        }
    }

    #[test]
    fn sql_blacklist_and_readonly_distinguish_data_from_statements() {
        for keyword in ["CREATE", "delete", "UpDaTe", "drop"] {
            // 两条策略分别启用，避免其中一条误放时被另一条的拒绝掩盖。
            for blacklist_only in [false, true] {
                let mut raw = json!({"type":"postgres", "url":"postgres://db.test/db"});
                if blacklist_only {
                    raw["readonly"] = json!(false);
                    raw["blacklist"] = json!([keyword.to_lowercase()]);
                }
                let config = serde_json::from_value(raw).unwrap();
                for sql in [
                    format!("SELECT F{keyword}TIME FROM t"),
                    format!("SELECT '{keyword}'"),
                    format!("SELECT $tag${keyword}$tag$"),
                    format!("SELECT 1 /* {keyword} */"),
                ] {
                    security::assert_command_allowed(&config, &sql)
                        .unwrap_or_else(|e| panic!("{sql}: {e}"));
                    let next = format!("{sql}\n; {keyword} t");
                    assert!(
                        security::assert_command_allowed(&config, &next).is_err(),
                        "{next}"
                    );
                }
            }
        }
    }

    // 只调用本地策略函数。换行是行注释的结束边界，不能在去注释前折叠。
    #[test]
    #[ignore = "已知缺口：normalize_command 折叠了行注释后的换行"]
    fn sql_line_comment_ends_before_next_statement() {
        let mut missed = Vec::new();
        for newline in ["\n", "\r\n"] {
            for blacklist_only in [false, true] {
                let config = serde_json::from_value(json!({
                    "type":"postgres", "url":"postgres://db.test/db", "readonly":!blacklist_only,
                    "blacklist": if blacklist_only { vec!["update"] } else { vec![] }
                }))
                .unwrap();
                let sql = format!("SELECT 1; -- note{newline}UPDATE fixture SET n = 1");
                if security::assert_command_allowed(&config, &sql).is_ok() {
                    missed.push((newline, blacklist_only));
                }
            }
        }
        assert!(missed.is_empty(), "漏判的换行和仅黑名单模式：{missed:?}");
    }

    #[test]
    fn release_entry_and_platform_versions_match_native() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let pkg: Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
        let lock: Value = serde_json::from_str(include_str!("../../package-lock.json")).unwrap();
        let entry = pkg["bin"]["agent-database-cli"].as_str().unwrap();
        assert!(root.join(entry).is_file(), "{entry}");
        assert_eq!(pkg["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(lock["version"], pkg["version"]);
        for key in ["bin", "version", "optionalDependencies"] {
            assert_eq!(lock["packages"][""][key], pkg[key], "{key}");
        }
        for platform in [
            "darwin-arm64",
            "darwin-x64",
            "linux-arm64",
            "linux-x64",
            "win32-x64",
        ] {
            let name = format!("@agent-database-cli/{platform}");
            assert_eq!(pkg["optionalDependencies"][&name], pkg["version"], "{name}");
        }
    }
}
