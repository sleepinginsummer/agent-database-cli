use crate::types::{DaemonRequest, DaemonResponse};
use anyhow::Result;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[cfg(windows)]
use tokio::net::windows::named_pipe::ClientOptions;
#[cfg(unix)]
use tokio::net::UnixStream;

pub async fn send_daemon_request(request: &DaemonRequest) -> Result<DaemonResponse> {
    send_with_batches(request, &mut None).await
}

pub async fn send_with_batches(
    request: &DaemonRequest,
    pending: &mut Option<crate::batches::Pending>,
) -> Result<DaemonResponse> {
    // 客户端也要有兜底超时：daemon 卡死时不能把 CLI 永久挂住。
    let budget = crate::adapters::deadline::query_timeout() + std::time::Duration::from_secs(30);
    tokio::time::timeout(budget, send_daemon_request_once(request, pending))
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "等待 daemon 响应超时（{} 秒）。daemon 可能卡死，可执行 `daemon stop` 后重试",
                budget.as_secs()
            )
        })?
}

async fn send_daemon_request_once(
    request: &DaemonRequest,
    pending: &mut Option<crate::batches::Pending>,
) -> Result<DaemonResponse> {
    let mut line = serde_json::to_vec(request)?;
    line.push(b'\n');
    #[cfg(unix)]
    let mut stream = UnixStream::connect(crate::daemon::paths::socket_path()?).await?;
    #[cfg(windows)]
    let mut stream = ClientOptions::new().open(crate::daemon::paths::socket_path_string()?)?;
    stream.write_all(&line).await?;
    read_response(BufReader::new(stream), request.batch_rows, pending).await
}

async fn read_response(
    mut reader: impl tokio::io::AsyncBufRead + Unpin,
    batches: bool,
    pending: &mut Option<crate::batches::Pending>,
) -> Result<DaemonResponse> {
    let mut buffer = String::new();
    loop {
        buffer.clear();
        reader.read_line(&mut buffer).await?;
        if !batches || !buffer.starts_with('[') {
            return parse_daemon_response(&buffer);
        }
        let (fields, rows): (Vec<String>, Vec<Vec<serde_json::Value>>) =
            serde_json::from_str(&buffer)?;
        pending
            .get_or_insert_with(|| crate::batches::Pending::new(fields.clone()))
            .append_batch(&fields, rows)?;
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
        batch_rows: false,
    })
    .await
    .map(|response| response.ok)
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn framed_reply_requires_a_complete_successful_tail() {
        let chunk = "[[\"x\"],[[\"中文\"]]]\n";
        for end in [
            "",
            "{",
            "[]\n",
            "[null]\n",
            "[[\"y\"],[[1]]]\n",
            "[[\"x\"],[[1,2]]]\n",
        ] {
            let wire = format!("{chunk}{end}");
            assert!(read_response(wire.as_bytes(), true, &mut None)
                .await
                .is_err());
        }
        assert!(read_response(chunk.as_bytes(), false, &mut None)
            .await
            .is_err());
        let wire = format!("{chunk}{}\n", json!({"ok":false,"error":"超时"}));
        let reply = read_response(wire.as_bytes(), true, &mut None)
            .await
            .unwrap();
        assert!(!reply.ok);
        let tail = json!({"ok":true,"data":{"rows":[{"x":2}],"fields":["x"],"rowCount":2}});
        let wire = format!("{chunk}{tail}\n");
        for size in 1..=wire.len() {
            let mut pending = None;
            let reply = read_response(
                BufReader::with_capacity(size, wire.as_bytes()),
                true,
                &mut pending,
            )
            .await
            .unwrap();
            let mut bytes = Vec::new();
            pending
                .unwrap()
                .publish(reply.data.unwrap(), &mut bytes)
                .unwrap();
            let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(data["rows"], json!([{"x":"中文"},{"x":2}]));
        }
        let mut pending = None;
        assert!(
            read_response(tail.to_string().as_bytes(), true, &mut pending)
                .await
                .unwrap()
                .ok
        );
        assert!(pending.is_none());
    }
}
