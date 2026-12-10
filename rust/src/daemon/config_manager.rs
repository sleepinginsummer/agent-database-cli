use crate::config::{load_config, resolve_config_path};
use crate::daemon::connection_manager::ConnectionManager;
use anyhow::Result;
use std::{collections::HashMap, fs, path::PathBuf, sync::Arc, time::SystemTime};

#[derive(Clone)]
struct ConfigSnapshot {
    modified: SystemTime,
    size: u64,
}

struct CachedManager {
    manager: Arc<ConnectionManager>,
    snapshot: ConfigSnapshot,
}

/// 按配置路径缓存连接管理器。
///
/// 之前是单例：两个 CLI 用不同的 `AGENT_DATABASE_CLI_CONFIG` 交替请求时，
/// 每次切换都会 `close_all` 掉对方的连接。现在各路径各管各的。
pub struct DaemonConfigManager {
    managers: HashMap<PathBuf, CachedManager>,
    last_used: Option<PathBuf>,
}

impl DaemonConfigManager {
    pub fn new() -> Self {
        Self {
            managers: HashMap::new(),
            last_used: None,
        }
    }

    pub async fn get_manager(
        &mut self,
        config_path: Option<String>,
    ) -> Result<Arc<ConnectionManager>> {
        let path = config_path
            .map(PathBuf::from)
            .unwrap_or(resolve_config_path()?);
        let snapshot = read_config_snapshot(&path)?;
        let fresh = self
            .managers
            .get(&path)
            .map(|cached| !has_config_changed(&cached.snapshot, &snapshot))
            .unwrap_or(false);
        if !fresh {
            // 只有这一条配置变了，其他路径的连接继续活着。
            if let Some(old) = self.managers.remove(&path) {
                old.manager.close_all().await?;
            }
            let config = load_config(Some(path.clone()))?;
            self.managers.insert(
                path.clone(),
                CachedManager {
                    manager: Arc::new(ConnectionManager::new(config)),
                    snapshot,
                },
            );
        }
        self.last_used = Some(path.clone());
        Ok(self
            .managers
            .get(&path)
            .expect("配置管理器已初始化")
            .manager
            .clone())
    }

    pub fn current_manager(&self) -> Option<Arc<ConnectionManager>> {
        let path = self.last_used.as_ref()?;
        self.managers.get(path).map(|cached| cached.manager.clone())
    }

    pub async fn close_all(&mut self) -> Result<()> {
        for (_, cached) in self.managers.drain() {
            cached.manager.close_all().await?;
        }
        self.last_used = None;
        Ok(())
    }

    pub async fn cleanup_idle(&mut self) -> Result<()> {
        for cached in self.managers.values() {
            cached.manager.cleanup_idle().await?;
        }
        Ok(())
    }
}

fn read_config_snapshot(path: &std::path::Path) -> Result<ConfigSnapshot> {
    let metadata = fs::metadata(path)?;
    Ok(ConfigSnapshot {
        modified: metadata.modified()?,
        size: metadata.len(),
    })
}

fn has_config_changed(current: &ConfigSnapshot, next: &ConfigSnapshot) -> bool {
    current.modified != next.modified || current.size != next.size
}
