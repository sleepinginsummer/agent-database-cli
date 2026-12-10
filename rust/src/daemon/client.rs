use crate::types::{DaemonRequest, DaemonResponse};
use anyhow::Result;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[cfg(windows)]
use tokio::net::windows::named_pipe::ClientOptions;
#[cfg(unix)]
use tokio::net::UnixStream;

pub async fn send_daemon_request(request: &DaemonRequest) -> Result<DaemonResponse> {
    // 客户端也要有兜底超时：daemon 卡死时不能把 CLI 永久挂住。
    let budget = crate::adapters::deadline::query_timeout() + std::time::Duration::from_secs(30);
    tokio::time::timeout(budget, send_daemon_request_once(request))
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "等待 daemon 响应超时（{} 秒）。daemon 可能卡死，可执行 `daemon stop` 后重试",
                budget.as_secs()
            )
        })?
}

async fn send_daemon_request_once(request: &DaemonRequest) -> Result<DaemonResponse> {
    let line = serde_json::to_string(request)?;
    #[cfg(unix)]
    {
        let mut stream = UnixStream::connect(crate::daemon::paths::socket_path()?).await?;
        stream.write_all(line.as_bytes()).await?;
        stream.write_all(b"\n").await?;
        let mut reader = BufReader::new(stream);
        let mut buffer = String::new();
        reader.read_line(&mut buffer).await?;
        parse_daemon_response(&buffer)
    }
    #[cfg(windows)]
    {
        let mut pipe = ClientOptions::new().open(crate::daemon::paths::socket_path_string()?)?;
        pipe.write_all(line.as_bytes()).await?;
        pipe.write_all(b"\n").await?;
        let mut reader = BufReader::new(pipe);
        let mut buffer = String::new();
        reader.read_line(&mut buffer).await?;
        parse_daemon_response(&buffer)
    }
}

fn parse_daemon_response(buffer: &str) -> Result<DaemonResponse> {
    let payload = buffer.trim();
    if payload.is_empty() {
        anyhow::bail!("daemon 在写回结果前异常退出，未返回错误详情；请使用 AGENT_DATABASE_CLI_DEBUG=1 重跑查看 daemon 侧错误");
    }
    Ok(serde_json::from_str(payload)?)
}

pub async fn is_daemon_running() -> bool {
    send_daemon_request(&DaemonRequest {
        action: crate::types::DaemonAction::Status,
        db: None,
        command: None,
        metadata: None,
        config_path: None,
    })
    .await
    .map(|response| response.ok)
    .unwrap_or(false)
}
