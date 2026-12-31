use crate::adapters::deadline::timeout_from_env;
use crate::daemon::config_manager::DaemonConfigManager;
use crate::types::{DaemonAction, DaemonRequest, DaemonResponse};
use crate::utils::masking::to_error_message;
use crate::utils::paths::runtime_dir;
use anyhow::Result;
use futures::FutureExt;
use serde_json::{json, Value};
use std::{
    panic::AssertUnwindSafe,
    sync::{Arc, Mutex as StdMutex},
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use tokio::time::{sleep, Duration, Instant};

#[cfg(windows)]
use tokio::net::windows::named_pipe::ServerOptions;
#[cfg(unix)]
use tokio::net::UnixListener;

/// 接收请求与决定退出共用一把锁，避免空闲检查之后又有请求开始执行。
struct DaemonActivity {
    active: usize,
    last_activity: Instant,
    shutting_down: bool,
}

impl DaemonActivity {
    fn new() -> Arc<StdMutex<Self>> {
        Arc::new(StdMutex::new(Self {
            active: 0,
            last_activity: Instant::now(),
            shutting_down: false,
        }))
    }

    fn enter(activity: &Arc<StdMutex<Self>>) -> Option<ActiveRequest> {
        let mut state = activity.lock().expect("daemon 活动锁中毒");
        if state.shutting_down {
            return None;
        }
        state.active += 1;
        Some(ActiveRequest(activity.clone()))
    }

    fn begin_shutdown(&mut self, idle: Duration) -> bool {
        if !self.shutting_down && self.active == 0 && self.last_activity.elapsed() >= idle {
            self.shutting_down = true;
            true
        } else {
            false
        }
    }
}

/// 从 accept 到完整响应写出均持有；错误、panic 和任务取消也会刷新活动时间。
struct ActiveRequest(Arc<StdMutex<DaemonActivity>>);

impl Drop for ActiveRequest {
    fn drop(&mut self) {
        let mut activity = self.0.lock().expect("daemon 活动锁中毒");
        activity.last_activity = Instant::now();
        activity.active -= 1;
    }
}

/// 单个 daemon 请求行的上限（1MB），超长直接拒绝，避免无界读取吃内存。
const MAX_REQUEST_LINE_BYTES: usize = 1024 * 1024;
/// 半开连接最多占用活动位多久。
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// 先按字节限制长度，整行解码，避免字符跨网络分片时被替换。
async fn read_limited_line<R>(reader: &mut R, line: &mut String) -> Result<()>
where
    R: tokio::io::AsyncBufRead + Unpin,
{
    use tokio::io::AsyncReadExt;
    let mut limited = reader.take(MAX_REQUEST_LINE_BYTES as u64 + 1);
    if limited.read_line(line).await? > MAX_REQUEST_LINE_BYTES {
        anyhow::bail!("daemon 请求超过上限 {MAX_REQUEST_LINE_BYTES} 字节");
    }
    Ok(())
}

/// 停止流程：置位 shutting_down → 等在途请求收尾（有上限）→ 关连接 → 删 socket/pid。
async fn graceful_shutdown(
    activity: Arc<StdMutex<DaemonActivity>>,
    manager: Arc<Mutex<DaemonConfigManager>>,
) {
    activity.lock().expect("daemon 活动锁中毒").shutting_down = true;
    let grace = timeout_from_env("AGENT_DB_DAEMON_STOP_GRACE_SECS", 5);
    let deadline = Instant::now() + grace;
    loop {
        let remaining = activity
            .lock()
            .expect("daemon 活动锁中毒")
            .active
            .saturating_sub(1);
        if remaining == 0 || Instant::now() >= deadline {
            break;
        }
        sleep(Duration::from_millis(20)).await;
    }
    if let Err(error) = manager.lock().await.close_all().await {
        debug_log(&format!("daemon 停止时关闭连接失败: {error}"));
    }
    #[cfg(unix)]
    if let Ok(path) = crate::daemon::paths::socket_path() {
        let _ = tokio::fs::remove_file(&path).await;
    }
    if let Ok(path) = crate::daemon::paths::pid_path() {
        let _ = tokio::fs::remove_file(&path).await;
    }
    // 给当前 stop 请求的响应留出写回时间。
    sleep(Duration::from_millis(20)).await;
}

/// 抢 pid 文件的排他锁，避免并发启动时两个 daemon 互删 socket。
#[cfg(unix)]
fn lock_pid_file(pid_path: &std::path::Path) -> Result<std::fs::File> {
    use std::os::unix::io::AsRawFd;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(pid_path)?;
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result != 0 {
        anyhow::bail!("已有 daemon 在运行（pid 文件被占用）");
    }
    Ok(file)
}

/// 旧版本用过 `agent-database-cli-rs.*` 这组文件名，启动时顺手清掉。
#[cfg(unix)]
fn cleanup_legacy_runtime_files(dir: &std::path::Path) {
    for name in ["agent-database-cli-rs.pid", "agent-database-cli-rs.sock"] {
        let path = dir.join(name);
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

pub async fn run_server() -> Result<()> {
    #[cfg(unix)]
    {
        let runtime_dir = runtime_dir()?;
        tokio::fs::create_dir_all(&runtime_dir).await?;
        cleanup_legacy_runtime_files(&runtime_dir);
        let pid_path = crate::daemon::paths::pid_path()?;
        // 先抢 pid 锁再动 socket：并发启动时不会互相删掉对方的 socket。
        let _pid_lock = lock_pid_file(&pid_path)?;
        tokio::fs::write(&pid_path, std::process::id().to_string()).await?;
        let socket_path = crate::daemon::paths::socket_path()?;
        let _ = tokio::fs::remove_file(&socket_path).await;
        let listener = UnixListener::bind(&socket_path)?;
        // 上次强退可能留下含明文连接串的 SQLcl 临时脚本，启动时清掉陈旧的。
        crate::adapters::oracle_sqlcl::cleanup_stale_script_dirs();

        let manager = Arc::new(Mutex::new(DaemonConfigManager::new()));
        let activity = DaemonActivity::new();
        spawn_idle_shutdown(
            manager.clone(),
            activity.clone(),
            socket_path.clone(),
            pid_path.clone(),
        );

        loop {
            let (stream, _) = listener.accept().await?;
            let manager = manager.clone();
            let Some(active) = DaemonActivity::enter(&activity) else {
                continue;
            };
            tokio::spawn(async move {
                if let Err(error) = handle_duplex_stream(stream, manager, active).await {
                    debug_log(&format!(
                        "daemon 请求处理失败: {}",
                        to_error_message(&error)
                    ));
                }
            });
        }
    }
    #[cfg(windows)]
    {
        let runtime_dir = runtime_dir()?;
        tokio::fs::create_dir_all(&runtime_dir).await?;
        let pipe_name = crate::daemon::paths::socket_path_string()?;
        let pid_path = crate::daemon::paths::pid_path()?;
        tokio::fs::write(&pid_path, std::process::id().to_string()).await?;

        let manager = Arc::new(Mutex::new(DaemonConfigManager::new()));
        let activity = DaemonActivity::new();
        spawn_idle_shutdown(manager.clone(), activity.clone(), pid_path.clone());

        loop {
            let server = ServerOptions::new().create(&pipe_name)?;
            server.connect().await?;
            let manager = manager.clone();
            let Some(active) = DaemonActivity::enter(&activity) else {
                continue;
            };
            tokio::spawn(async move {
                if let Err(error) = handle_duplex_stream(server, manager, active).await {
                    debug_log(&format!(
                        "daemon 请求处理失败: {}",
                        to_error_message(&error)
                    ));
                }
            });
        }
    }
}

async fn handle_duplex_stream<S>(
    stream: S,
    manager: Arc<Mutex<DaemonConfigManager>>,
    _active: ActiveRequest,
) -> Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
{
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    // 半开连接不能一直占着活动位；单行长度也要有上限，避免超长请求吃内存。
    tokio::time::timeout(
        REQUEST_READ_TIMEOUT,
        read_limited_line(&mut reader, &mut line),
    )
    .await
    .map_err(|_| {
        anyhow::anyhow!(
            "daemon 读取请求超时（{} 秒）",
            REQUEST_READ_TIMEOUT.as_secs()
        )
    })??;
    let mut stream = reader.into_inner();
    let response = build_response(line.trim(), manager, _active.0.clone(), &mut stream).await;
    stream
        .write_all(serde_json::to_string(&response)?.as_bytes())
        .await?;
    stream.write_all(b"\n").await?;
    stream.flush().await?;
    Ok(())
}

async fn build_response(
    payload: &str,
    manager: Arc<Mutex<DaemonConfigManager>>,
    activity: Arc<StdMutex<DaemonActivity>>,
    sink: crate::batches::Sink<'_>,
) -> DaemonResponse {
    let request = match serde_json::from_str::<DaemonRequest>(payload) {
        Ok(request) => request,
        Err(error) => {
            return DaemonResponse {
                ok: false,
                data: None,
                error: Some(error.to_string()),
            };
        }
    };

    // 单个请求内部的业务错误必须通过协议写回，避免客户端误报 daemon 无响应。
    match AssertUnwindSafe(handle_request(request, manager, activity, sink))
        .catch_unwind()
        .await
    {
        Ok(Ok(data)) => DaemonResponse {
            ok: true,
            data: Some(data),
            error: None,
        },
        Ok(Err(error)) => DaemonResponse {
            ok: false,
            data: None,
            error: Some(to_error_message(&error)),
        },
        Err(payload) => DaemonResponse {
            ok: false,
            data: None,
            error: Some(format!("daemon 请求处理 panic: {}", panic_message(payload))),
        },
    }
}

async fn handle_request(
    request: DaemonRequest,
    manager: Arc<Mutex<DaemonConfigManager>>,
    activity: Arc<StdMutex<DaemonActivity>>,
    sink: crate::batches::Sink<'_>,
) -> Result<Value> {
    match request.action {
        DaemonAction::Status => {
            let current = manager.lock().await.current_manager();
            match current {
                Some(current) => Ok(current.status().await),
                None => Ok(json!({ "connections": [] })),
            }
        }
        DaemonAction::Stop => {
            // 优雅停止：先拒绝新请求、等在途请求收尾，再关连接、删 socket/pid。
            // 直接 process::exit 会跳过 Drop，SQLcl 的临时脚本和连接都来不及清理。
            tokio::spawn(async move {
                graceful_shutdown(activity, manager).await;
                std::process::exit(0);
            });
            Ok(json!({ "stopped": true }))
        }
        DaemonAction::Test
        | DaemonAction::Execute
        | DaemonAction::Metadata
        | DaemonAction::Reset => {
            let db = request
                .db
                .ok_or_else(|| anyhow::anyhow!("daemon 请求必须提供 db"))?;
            let current = {
                let mut guard = manager.lock().await;
                guard.get_manager(request.config_path).await?
            };
            match request.action {
                DaemonAction::Test => current.test(&db).await,
                DaemonAction::Execute => {
                    let command = request
                        .command
                        .ok_or_else(|| anyhow::anyhow!("execute 请求必须提供 command"))?;
                    let writer = request.batch_rows.then_some(sink);
                    Ok(serde_json::to_value(
                        current.execute(&db, &command, writer).await?,
                    )?)
                }
                DaemonAction::Metadata => {
                    let metadata = request
                        .metadata
                        .ok_or_else(|| anyhow::anyhow!("metadata 请求必须提供 metadata"))?;
                    Ok(serde_json::to_value(
                        current.metadata(&db, metadata).await?,
                    )?)
                }
                DaemonAction::Reset => current.reset(&db).await,
                _ => unreachable!(),
            }
        }
    }
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        return message.to_string();
    }
    if let Some(message) = payload.downcast_ref::<String>() {
        return message.clone();
    }
    "未知 panic".to_string()
}

fn debug_log(message: &str) {
    if std::env::var("AGENT_DATABASE_CLI_DEBUG").is_ok() {
        eprintln!("[agent-database-cli daemon] {message}");
    }
}

fn spawn_idle_shutdown(
    manager: Arc<Mutex<DaemonConfigManager>>,
    activity: Arc<StdMutex<DaemonActivity>>,
    #[cfg(unix)] socket_path: std::path::PathBuf,
    pid_path: std::path::PathBuf,
) {
    let idle = timeout_from_env("AGENT_DB_DAEMON_IDLE_SECS", 1800);
    tokio::spawn(async move {
        loop {
            sleep(Duration::from_secs(5)).await;
            let mut manager = manager.lock().await;
            if let Err(error) = manager.cleanup_idle().await {
                debug_log(&format!("空闲连接清理失败: {}", to_error_message(&error)));
            }
            let shutdown = activity
                .lock()
                .expect("daemon 活动锁中毒")
                .begin_shutdown(idle);
            if shutdown {
                debug_log("daemon 空闲期限已到且无活跃请求，开始退出");
                if let Err(error) = manager.close_all().await {
                    debug_log(&format!("退出时关闭连接失败: {}", to_error_message(&error)));
                }
                #[cfg(unix)]
                if let Err(error) = tokio::fs::remove_file(&socket_path).await {
                    debug_log(&format!("清理 daemon socket 失败: {error}"));
                }
                if let Err(error) = tokio::fs::remove_file(&pid_path).await {
                    debug_log(&format!("清理 daemon pid 文件失败: {error}"));
                }
                std::process::exit(0);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    #[tokio::test]
    async fn utf8_request_is_independent_of_socket_fragmentation() {
        let sql = "{\"command\":\"SELECT '中文🌱'\"}\n";
        for size in 1..=sql.len() {
            let mut reader = BufReader::with_capacity(size, sql.as_bytes());
            let mut line = String::new();
            read_limited_line(&mut reader, &mut line).await.unwrap();
            assert_eq!(line, sql);
        }
    }
    #[tokio::test]
    async fn response_write_keeps_request_active_and_shutdown_excludes_new_requests() {
        // 只有一个字节的缓冲区让响应稳定阻塞在写入阶段，而不是依赖慢数据库。
        let (server, mut client) = tokio::io::duplex(1);
        let activity = DaemonActivity::new();
        let active = DaemonActivity::enter(&activity).unwrap();
        let task = tokio::spawn(handle_duplex_stream(
            server,
            Arc::new(Mutex::new(DaemonConfigManager::new())),
            active,
        ));
        client
            .write_all(b"{\"action\":\"status\"}\n")
            .await
            .unwrap();
        tokio::task::yield_now().await;
        {
            let mut state = activity.lock().unwrap();
            state.last_activity -= Duration::from_secs(20);
            assert_eq!(state.active, 1);
            assert!(!state.begin_shutdown(Duration::from_secs(1)));
        }
        let mut response = String::new();
        timeout(
            Duration::from_secs(1),
            BufReader::new(client).read_line(&mut response),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(
            serde_json::from_str::<DaemonResponse>(&response)
                .unwrap()
                .ok
        );
        task.await.unwrap().unwrap();
        {
            let mut state = activity.lock().unwrap();
            assert_eq!(state.active, 0);
            assert!(
                !state.begin_shutdown(Duration::from_secs(1)),
                "写完后重新计算空闲时间"
            );
            state.last_activity -= Duration::from_secs(20);
            assert!(state.begin_shutdown(Duration::from_secs(1)));
        }
        assert!(DaemonActivity::enter(&activity).is_none());
    }

    #[tokio::test]
    async fn aborted_and_failed_requests_release_activity() {
        let activity = DaemonActivity::new();
        let (server, client) = tokio::io::duplex(1);
        let task = tokio::spawn(handle_duplex_stream(
            server,
            Arc::new(Mutex::new(DaemonConfigManager::new())),
            DaemonActivity::enter(&activity).unwrap(),
        ));
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(activity.lock().unwrap().active, 0);
        drop(client);

        let (server, mut client) = tokio::io::duplex(64);
        client
            .write_all(b"{\"action\":\"status\"}\n")
            .await
            .unwrap();
        drop(client);
        assert!(handle_duplex_stream(
            server,
            Arc::new(Mutex::new(DaemonConfigManager::new())),
            DaemonActivity::enter(&activity).unwrap()
        )
        .await
        .is_err());
        assert_eq!(activity.lock().unwrap().active, 0);
    }
}
