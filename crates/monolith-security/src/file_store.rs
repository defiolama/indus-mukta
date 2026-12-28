//! 本地凭据文件存储（参考 cursor-byok 的本地持久化语义）
//!
//! - 持久化位置：`<data_root>/credentials.json`（默认 `~/.Monolith/credentials.json`）。
//! - Windows：值经 DPAPI（`CryptProtectData`，用户级作用域）加密后以 base64 落盘，
//!   与用户账户绑定、无服务依赖、无交互弹窗。
//! - 非 Windows 或 DPAPI 不可用：按用户授权回退明文存储（与 cursor-byok 一致）。
//! - 键结构沿用既有 SQLite `provider_credentials` 表中的
//!   `keychain_service` / `keychain_account` 引用，数据库无需迁移。
//! - 安全约束：密钥值绝不写入日志；诊断导出不包含本文件。

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use tracing::warn;

/// 凭据文件名（位于应用数据根目录下）。
pub const CREDENTIAL_FILE_NAME: &str = "credentials.json";

const FILE_VERSION: u32 = 1;
const SCHEME_DPAPI_USER: &str = "dpapi-user";
const SCHEME_PLAIN: &str = "plain";

/// 进程内写锁：保护 credentials.json 的读-改-写序列。
/// 桌面应用单实例运行，跨进程并发不在设计范围内。
static FILE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSecret {
    /// 加密方案："dpapi-user"（Windows DPAPI，base64）或 "plain"（明文）。
    scheme: String,
    value: String,
    updated_at_ms: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CredentialFile {
    #[serde(default)]
    version: u32,
    /// entries[service][account] = secret
    #[serde(default)]
    entries: BTreeMap<String, BTreeMap<String, StoredSecret>>,
}

/// 基于本地文件的凭据存储。
#[derive(Debug, Clone)]
pub struct FileCredentialStore {
    root: PathBuf,
}

impl FileCredentialStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 凭据文件完整路径。
    pub fn file_path(&self) -> PathBuf {
        self.root.join(CREDENTIAL_FILE_NAME)
    }

    /// 写入（或覆盖）一条密钥。失败时错误信息包含真实原因（不含密钥值）。
    pub fn store(&self, service: &str, account: &str, secret: &str) -> Result<()> {
        let _guard = FILE_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
        let mut file = self.read_file_lenient();
        let entry = encode_secret(secret);
        file.version = FILE_VERSION;
        file.entries
            .entry(service.to_string())
            .or_default()
            .insert(account.to_string(), entry);
        self.write_file(&file).with_context(|| {
            format!(
                "failed to persist credential file {} (service={service})",
                self.file_path().display()
            )
        })
    }

    /// 读取一条密钥。
    /// - 条目不存在 → `Ok(None)`；
    /// - 条目存在但无法解密（如更换 Windows 用户/重装系统）→ 带重存指导的错误。
    pub fn load(&self, service: &str, account: &str) -> Result<Option<String>> {
        let _guard = FILE_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
        let file = self.read_file_lenient();
        let Some(entry) = file
            .entries
            .get(service)
            .and_then(|accounts| accounts.get(account))
        else {
            return Ok(None);
        };
        decode_secret(entry, service).map(Some)
    }

    /// 删除一条密钥（不存在时静默成功）。
    pub fn delete(&self, service: &str, account: &str) -> Result<()> {
        let _guard = FILE_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
        let mut file = self.read_file_lenient();
        let mut removed = false;
        if let Some(accounts) = file.entries.get_mut(service) {
            removed = accounts.remove(account).is_some();
            if accounts.is_empty() {
                file.entries.remove(service);
            }
        }
        if !removed {
            return Ok(());
        }
        self.write_file(&file).with_context(|| {
            format!(
                "failed to persist credential file {} after delete (service={service})",
                self.file_path().display()
            )
        })
    }

    /// 读取凭据文件；文件缺失或损坏时返回空表（损坏内容在下次写入时被
    /// 完整重建，用户重新保存密钥即可自愈），并记录告警。
    fn read_file_lenient(&self) -> CredentialFile {
        let path = self.file_path();
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    warn!(%error, path = %path.display(), "credential file unreadable; treating as empty");
                }
                return CredentialFile::default();
            }
        };
        match serde_json::from_str::<CredentialFile>(&raw) {
            Ok(file) => file,
            Err(error) => {
                warn!(%error, path = %path.display(), "credential file corrupted; treating as empty");
                CredentialFile::default()
            }
        }
    }

    /// 原子写：先写临时文件再替换目标；Unix 上收紧权限至 0o600。
    /// Windows 依赖用户主目录默认 ACL（仅本人/SYSTEM/管理员）+ DPAPI 加密。
    fn write_file(&self, file: &CredentialFile) -> Result<()> {
        std::fs::create_dir_all(&self.root)
            .with_context(|| format!("failed to create data dir {}", self.root.display()))?;
        let path = self.file_path();
        let temporary = self.root.join(format!(
            "{CREDENTIAL_FILE_NAME}.tmp-{}",
            std::process::id()
        ));
        let payload = serde_json::to_string_pretty(file).context("failed to encode credential file")?;
        std::fs::write(&temporary, payload)
            .with_context(|| format!("failed to write {}", temporary.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600));
        }
        // Windows 上 rename 不覆盖已存在目标：先移除旧文件。临时文件始终保留
        // 完整内容，中断窗口内不会丢数据。
        if path.exists() {
            std::fs::remove_file(&path)
                .with_context(|| format!("failed to replace {}", path.display()))?;
        }
        std::fs::rename(&temporary, &path)
            .with_context(|| format!("failed to move credential file into {}", path.display()))?;
        Ok(())
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

/// 编码密钥值：Windows 优先 DPAPI（用户级），失败或非 Windows 回退明文。
fn encode_secret(secret: &str) -> StoredSecret {
    #[cfg(windows)]
    {
        if let Some(blob) = dpapi::protect(secret.as_bytes()) {
            use base64::Engine;
            return StoredSecret {
                scheme: SCHEME_DPAPI_USER.to_string(),
                value: base64::engine::general_purpose::STANDARD.encode(blob),
                updated_at_ms: now_ms(),
            };
        }
        warn!("DPAPI encryption unavailable; storing credential as plain text (authorized fallback)");
    }
    StoredSecret {
        scheme: SCHEME_PLAIN.to_string(),
        value: secret.to_string(),
        updated_at_ms: now_ms(),
    }
}

/// 解码密钥值。错误信息不包含密钥内容。
fn decode_secret(entry: &StoredSecret, service: &str) -> Result<String> {
    match entry.scheme.as_str() {
        SCHEME_PLAIN => Ok(entry.value.clone()),
        SCHEME_DPAPI_USER => {
            #[cfg(windows)]
            {
                use base64::Engine;
                let blob = base64::engine::general_purpose::STANDARD
                    .decode(&entry.value)
                    .with_context(|| {
                        format!("stored credential for {service} is not valid base64; re-save the API key")
                    })?;
                let plain = dpapi::unprotect(&blob).with_context(|| {
                    format!(
                        "stored credential for {service} could not be decrypted with the current Windows account; re-save the API key"
                    )
                })?;
                return String::from_utf8(plain).with_context(|| {
                    format!("decrypted credential for {service} is not valid UTF-8; re-save the API key")
                });
            }
            #[cfg(not(windows))]
            anyhow::bail!(
                "credential for {service} was encrypted with Windows DPAPI and cannot be read on this platform; re-save the API key"
            )
        }
        other => anyhow::bail!(
            "credential for {service} uses unsupported storage scheme {other}; re-save the API key"
        ),
    }
}

/// Windows DPAPI 封装（用户级作用域、禁止 UI 弹窗）。
#[cfg(windows)]
mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    fn take_blob(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: cbData/pbData 由成功返回的 DPAPI 调用填充；复制后立即 LocalFree。
        unsafe {
            let bytes = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
            LocalFree(blob.pbData.cast());
            bytes
        }
    }

    pub fn protect(plain: &[u8]) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: plain.len() as u32,
            pbData: plain.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: 输入 blob 指向有效切片；输出 blob 由系统分配并在 take_blob 中释放。
        let ok = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        (ok != 0).then(|| take_blob(output))
    }

    pub fn unprotect(blob: &[u8]) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: blob.len() as u32,
            pbData: blob.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: 同 protect。
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        (ok != 0).then(|| take_blob(output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_store() -> (FileCredentialStore, PathBuf) {
        let root = std::env::temp_dir().join(format!("monolith-cred-file-{}", uuid::Uuid::now_v7()));
        (FileCredentialStore::new(&root), root)
    }

    #[test]
    fn store_load_delete_roundtrip_survives_new_instances() {
        let (store, root) = test_store();
        store
            .store("monolith.credential/round", "account-1", "sk-test-roundtrip")
            .unwrap();

        // 用全新实例读取：验证真实落盘（keyring v3 mock 后端正是栽在这一步）。
        let fresh = FileCredentialStore::new(&root);
        assert_eq!(
            fresh.load("monolith.credential/round", "account-1").unwrap(),
            Some("sk-test-roundtrip".to_string())
        );

        // 覆盖更新
        fresh
            .store("monolith.credential/round", "account-1", "sk-test-rotated")
            .unwrap();
        assert_eq!(
            fresh.load("monolith.credential/round", "account-1").unwrap(),
            Some("sk-test-rotated".to_string())
        );

        fresh.delete("monolith.credential/round", "account-1").unwrap();
        assert_eq!(
            fresh.load("monolith.credential/round", "account-1").unwrap(),
            None
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn secret_value_is_not_stored_verbatim_on_windows_and_file_never_logs_it() {
        let (store, root) = test_store();
        store
            .store("monolith.credential/cipher", "account-1", "sk-super-secret-value")
            .unwrap();
        let raw = std::fs::read_to_string(store.file_path()).unwrap();
        if cfg!(windows) {
            // Windows 下必须是 DPAPI 密文，明文绝不落盘。
            assert!(!raw.contains("sk-super-secret-value"));
            assert!(raw.contains(SCHEME_DPAPI_USER));
        } else {
            // 非 Windows 平台按用户授权回退明文（cursor-byok 同款语义）。
            assert!(raw.contains(SCHEME_PLAIN));
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn corrupted_file_degrades_to_empty_and_is_rebuilt_on_next_store() {
        let (store, root) = test_store();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(store.file_path(), "{ not valid json").unwrap();

        assert_eq!(store.load("monolith.credential/x", "a").unwrap(), None);
        store
            .store("monolith.credential/x", "a", "sk-after-corruption")
            .unwrap();
        assert_eq!(
            store.load("monolith.credential/x", "a").unwrap(),
            Some("sk-after-corruption".to_string())
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn multiple_services_and_accounts_are_isolated() {
        let (store, root) = test_store();
        store.store("monolith.credential/a", "acc-1", "key-a1").unwrap();
        store.store("monolith.credential/a", "acc-2", "key-a2").unwrap();
        store.store("monolith.credential/b", "acc-1", "key-b1").unwrap();

        assert_eq!(
            store.load("monolith.credential/a", "acc-1").unwrap(),
            Some("key-a1".to_string())
        );
        assert_eq!(
            store.load("monolith.credential/a", "acc-2").unwrap(),
            Some("key-a2".to_string())
        );
        assert_eq!(
            store.load("monolith.credential/b", "acc-1").unwrap(),
            Some("key-b1".to_string())
        );
        store.delete("monolith.credential/a", "acc-1").unwrap();
        assert_eq!(store.load("monolith.credential/a", "acc-1").unwrap(), None);
        assert_eq!(
            store.load("monolith.credential/a", "acc-2").unwrap(),
            Some("key-a2".to_string())
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip_protects_and_unprotects() {
        let plain = b"monolith-dpapi-roundtrip";
        let blob = dpapi::protect(plain).expect("DPAPI protect failed");
        assert_ne!(blob.as_slice(), plain.as_slice());
        let restored = dpapi::unprotect(&blob).expect("DPAPI unprotect failed");
        assert_eq!(restored.as_slice(), plain.as_slice());
        // 随机破坏密文必须解密失败而不是返回错误数据
        let mut tampered = blob.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        assert!(dpapi::unprotect(&tampered).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn credential_file_permissions_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let (store, root) = test_store();
        store.store("monolith.credential/perm", "a", "key").unwrap();
        let mode = std::fs::metadata(store.file_path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(root);
    }
}
