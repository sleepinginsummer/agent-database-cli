use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const SECRET_KEY_FILE: &str = "secret.key";
const SECRETS_FILE: &str = "secrets.json";
const SECRETS_VERSION: u8 = 1;

#[derive(Debug, Serialize, Deserialize, Default)]
struct SecretsFile {
    version: u8,
    items: HashMap<String, SecretItem>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SecretItem {
    nonce: String,
    ciphertext: String,
}

fn config_dir(config_path: &Path) -> Result<PathBuf> {
    let absolute = if config_path.is_absolute() {
        config_path.to_path_buf()
    } else {
        std::env::current_dir()?.join(config_path)
    };
    absolute
        .parent()
        .map(Path::to_path_buf)
        .context("配置路径缺少父目录")
}

fn secret_key_path(config_path: &Path) -> Result<PathBuf> {
    Ok(config_dir(config_path)?.join(SECRET_KEY_FILE))
}

fn secrets_path(config_path: &Path) -> Result<PathBuf> {
    Ok(config_dir(config_path)?.join(SECRETS_FILE))
}

fn load_or_create_secret_key(config_path: &Path) -> Result<[u8; 32]> {
    let path = secret_key_path(config_path)?;
    if path.exists() {
        return load_local_secret_key(config_path);
    }
    let mut key = [0_u8; 32];
    OsRng.fill_bytes(&mut key);
    write_private_file(&path, BASE64_STANDARD.encode(key).as_bytes())?;
    Ok(key)
}

fn load_local_secret_key(config_path: &Path) -> Result<[u8; 32]> {
    let path = secret_key_path(config_path)?;
    let encoded = fs::read_to_string(&path)
        .with_context(|| format!("读取本地密码密钥失败: {}", path.display()))?;
    let bytes = BASE64_STANDARD
        .decode(encoded.trim())
        .context("读取本地密码密钥失败")?;
    bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("本地密码密钥长度非法"))
}

fn load_secrets(config_path: &Path) -> Result<SecretsFile> {
    let path = secrets_path(config_path)?;
    if !path.exists() {
        return Ok(SecretsFile {
            version: SECRETS_VERSION,
            items: HashMap::new(),
        });
    }
    let raw = fs::read_to_string(&path)?;
    let secrets: SecretsFile = serde_json::from_str(&raw).context("secrets.json 解析失败")?;
    if secrets.version != SECRETS_VERSION {
        anyhow::bail!("secrets.json 版本不支持");
    }
    Ok(secrets)
}

fn save_secrets(config_path: &Path, secrets: &SecretsFile) -> Result<()> {
    let path = secrets_path(config_path)?;
    let raw = serde_json::to_vec_pretty(secrets)?;
    write_private_file(&path, &raw)
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // 临时名带进程号与随机串：并发写入 secret.key / secrets.json 时不互相覆盖或抢同一个临时文件。
    let tmp = crate::config::unique_temp_path(path);
    let result = (|| -> Result<()> {
        fs::write(&tmp, bytes)?;
        #[cfg(unix)]
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn encrypt_secret(config_path: &Path, secret_ref: &str, plaintext: &str) -> Result<()> {
    let key = load_or_create_secret_key(config_path)?;
    let cipher = ChaCha20Poly1305::new(Key::from_slice(&key));
    let mut nonce_bytes = [0_u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_bytes())
        .map_err(|_| anyhow::anyhow!("加密密码失败"))?;
    let mut secrets = load_secrets(config_path)?;
    secrets.items.insert(
        secret_ref.to_string(),
        SecretItem {
            nonce: BASE64_STANDARD.encode(nonce_bytes),
            ciphertext: BASE64_STANDARD.encode(ciphertext),
        },
    );
    save_secrets(config_path, &secrets)
}

pub fn decrypt_secret(config_path: &Path, secret_ref: &str) -> Result<String> {
    let key = load_local_secret_key(config_path)?;
    let secrets = load_secrets(config_path)?;
    let item = secrets
        .items
        .get(secret_ref)
        .ok_or_else(|| anyhow::anyhow!("未找到 secretRef 对应的本地密码: {secret_ref}"))?;
    let nonce = BASE64_STANDARD
        .decode(&item.nonce)
        .context("本地密码 nonce 非法")?;
    if nonce.len() != 12 {
        anyhow::bail!("本地密码 nonce 长度非法");
    }
    let ciphertext = BASE64_STANDARD
        .decode(&item.ciphertext)
        .context("本地密码密文非法")?;
    let plaintext = ChaCha20Poly1305::new(Key::from_slice(&key))
        .decrypt(Nonce::from_slice(&nonce), ciphertext.as_ref())
        .map_err(|_| anyhow::anyhow!("解密本地密码失败: {secret_ref}"))?;
    String::from_utf8(plaintext).context("本地密码编码非法")
}
