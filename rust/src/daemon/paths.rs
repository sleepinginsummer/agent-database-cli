use crate::utils::paths::runtime_dir;
#[cfg(windows)]
use anyhow::Context;
use anyhow::Result;
use std::path::PathBuf;

// 隔离仅在服务端检查 SQL 的旧进程，防止新客户端沿用旧校验。
const DAEMON_NAME: &str = "agent-db-v2";
pub fn pid_path() -> Result<PathBuf> {
    Ok(runtime_dir()?.join(format!("{DAEMON_NAME}.pid")))
}

#[cfg(unix)]
pub fn socket_path() -> Result<PathBuf> {
    Ok(runtime_dir()?.join(format!("{DAEMON_NAME}.sock")))
}

#[cfg(windows)]
pub fn socket_path_string() -> Result<String> {
    use sha1::{Digest, Sha1};
    let home = dirs::home_dir().context("无法解析用户主目录")?;
    let mut hasher = Sha1::new();
    hasher.update(home.to_string_lossy().as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    Ok(format!(r"\\.\pipe\{DAEMON_NAME}-{}", &digest[..12]))
}
