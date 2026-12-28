//! 凭据存储门面
//!
//! 主存储：本地加密文件 `~/.Monolith/credentials.json`（见 [`crate::file_store`]，
//! Windows 上 DPAPI 用户级加密，非 Windows 回退明文——cursor-byok 同款语义）。
//!
//! 系统密钥库（keyring：Windows Credential Manager / macOS Keychain）**仅保留
//! 作旧密钥的一次性迁移读取**：文件存储未命中时尝试从密钥库读旧条目并自动
//! 迁移到文件；密钥库读取失败绝不阻塞主链路。旧条目迁移后保留不删除。
//!
//! 历史根因备注：keyring v3 未启用 `windows-native` feature 时在 Windows 上
//! 静默退化为进程内 mock 存储（写入被丢弃、读取永远 NoEntry），导致
//! 「保存显示成功、测试报 api key not found」。现主链路已不依赖系统密钥库。

use crate::file_store::FileCredentialStore;
use anyhow::Result;
use keyring::Entry;
use std::path::PathBuf;
use std::sync::RwLock;
use tracing::{debug, info, warn};

/// 密钥库服务名前缀
const SERVICE_PREFIX: &str = "monolith.credential";
const LEGACY_SERVICE_PREFIX: &str = "cor.credential";

/// 凭据文件所在的数据根目录。应用启动时由宿主注入（`~/.Monolith`）；
/// 未注入时回退到用户主目录下的 `.Monolith`。
static DATA_ROOT: RwLock<Option<PathBuf>> = RwLock::new(None);

/// 注入凭据文件的数据根目录（应用启动或测试初始化时调用）。
pub fn set_credential_data_root(root: impl Into<PathBuf>) {
    let root = root.into();
    let mut guard = DATA_ROOT
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    *guard = Some(root);
}

fn default_data_root() -> PathBuf {
    if let Some(root) = DATA_ROOT
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
    {
        return root;
    }
    dirs::home_dir()
        .map(|home| home.join(".IndusFree"))
        .unwrap_or_else(|| PathBuf::from(".IndusFree"))
}

fn default_store() -> FileCredentialStore {
    FileCredentialStore::new(default_data_root())
}

/// 凭据存储门面（API 兼容旧版；实现为本地加密文件）
pub struct CredentialStore;

impl CredentialStore {
    /// 存储 API Key 到本地凭据文件（Windows 下 DPAPI 加密）。
    pub fn store(service: &str, account: &str, secret: &str) -> Result<()> {
        default_store().store(service, account, secret)?;
        info!(
            "credential stored: service={}, account={}",
            service, account
        );
        Ok(())
    }

    /// 读取 API Key。
    /// 1. 本地凭据文件命中 → 直接返回；
    /// 2. 未命中 → 尝试从系统密钥库读取旧条目（含 cor.credential 旧命名空间），
    ///    命中则自动迁移到凭据文件后返回；密钥库任何错误只记日志、不阻塞。
    pub fn load(service: &str, account: &str) -> Result<Option<String>> {
        let store = default_store();
        if let Some(secret) = store.load(service, account)? {
            return Ok(Some(secret));
        }
        let Some(secret) = Self::keychain_migration_load(service, account) else {
            return Ok(None);
        };
        // 迁移写入失败不影响本次读取；下次读取会重试迁移。
        if let Err(error) = store.store(service, account, &secret) {
            warn!(%error, service, "legacy keychain credential migration deferred");
        } else {
            info!(service, "legacy keychain credential migrated to local credential file");
        }
        Ok(Some(secret))
    }

    /// 删除本地凭据文件中的 API Key。
    /// 系统密钥库中的旧条目按迁移策略保留，不在此删除。
    pub fn delete(service: &str, account: &str) -> Result<()> {
        default_store().delete(service, account)?;
        info!(
            "credential deleted: service={}, account={}",
            service, account
        );
        Ok(())
    }

    // ── 旧系统密钥库读取（仅迁移用，保留原代码路径）────────────────

    /// 从系统密钥库读取旧密钥（新旧两个命名空间），任何失败返回 None。
    fn keychain_migration_load(service: &str, account: &str) -> Option<String> {
        match Self::keychain_load_entry(service, account) {
            Ok(Some(secret)) => return Some(secret),
            Ok(None) => {}
            Err(error) => {
                debug!(%error, service, "legacy keychain read failed; continuing without it");
                return None;
            }
        }
        let alternate_service = Self::alternate_service_name(service)?;
        match Self::keychain_load_entry(&alternate_service, account) {
            Ok(secret) => secret,
            Err(error) => {
                debug!(%error, alternate_service, "legacy keychain read failed; continuing without it");
                None
            }
        }
    }

    fn keychain_load_entry(service: &str, account: &str) -> Result<Option<String>> {
        let entry = Entry::new(service, account)
            .map_err(|e| anyhow::anyhow!("failed to create keyring entry: {e}"))?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(anyhow::anyhow!("failed to load credential: {}", e)),
        }
    }

    // ── 命名与掩码 ───────────────────────────────────────────────

    /// 生成标准 service 名
    pub fn service_name(provider_id: &str) -> String {
        format!("{}/{}", SERVICE_PREFIX, provider_id)
    }

    /// 旧版本 Credential service 名称，仅用于兼容读取和迁移测试。
    pub fn legacy_service_name(provider_id: &str) -> String {
        format!("{}/{}", LEGACY_SERVICE_PREFIX, provider_id)
    }

    /// 将新旧 Credential service 名称归一到 Monolith 命名空间。
    pub fn migrated_service_name(service: &str) -> String {
        service
            .strip_prefix(LEGACY_SERVICE_PREFIX)
            .map(|suffix| format!("{}{}", SERVICE_PREFIX, suffix))
            .unwrap_or_else(|| service.to_string())
    }

    fn alternate_service_name(service: &str) -> Option<String> {
        if let Some(suffix) = service.strip_prefix(SERVICE_PREFIX) {
            return Some(format!("{}{}", LEGACY_SERVICE_PREFIX, suffix));
        }
        service
            .strip_prefix(LEGACY_SERVICE_PREFIX)
            .map(|suffix| format!("{}{}", SERVICE_PREFIX, suffix))
    }

    /// 生成标准 account 名
    pub fn account_name(credential_id: &str) -> String {
        credential_id.to_string()
    }

    /// 获取 API Key 的最后 4 位用于掩码展示
    pub fn mask_key(key: &str) -> String {
        if key.len() <= 4 {
            "****".to_string()
        } else {
            let last4 = &key[key.len() - 4..];
            format!("••••••••{}", last4)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{set_credential_data_root, CredentialStore};

    #[test]
    fn new_credentials_use_monolith_namespace_and_migrate_legacy_names() {
        assert_eq!(
            CredentialStore::service_name("provider-1"),
            "monolith.credential/provider-1"
        );
        assert_eq!(
            CredentialStore::legacy_service_name("provider-1"),
            "cor.credential/provider-1"
        );
        assert_eq!(
            CredentialStore::migrated_service_name("cor.credential/provider-1"),
            "monolith.credential/provider-1"
        );
        assert_eq!(
            CredentialStore::migrated_service_name("monolith.credential/provider-1"),
            "monolith.credential/provider-1"
        );
        assert_eq!(
            CredentialStore::migrated_service_name("custom.service/provider-1"),
            "custom.service/provider-1"
        );
    }

    /// 门面级综合测试：全局数据根只在本测试内注入一次，避免并行互踩。
    /// 覆盖：保存→跨调用读回→删除；以及（Windows）旧 keychain 条目自动迁移。
    #[test]
    fn facade_roundtrip_and_legacy_keychain_migration() {
        let root =
            std::env::temp_dir().join(format!("monolith-cred-facade-{}", uuid::Uuid::now_v7()));
        set_credential_data_root(&root);

        // 1) 保存 → 读回 → 删除（纯文件路径，不依赖系统密钥库）
        let service = CredentialStore::service_name("facade-provider");
        CredentialStore::store(&service, "account-1", "sk-facade-roundtrip").unwrap();
        assert_eq!(
            CredentialStore::load(&service, "account-1").unwrap(),
            Some("sk-facade-roundtrip".to_string())
        );
        CredentialStore::delete(&service, "account-1").unwrap();
        assert_eq!(CredentialStore::load(&service, "account-1").unwrap(), None);

        // 2) Windows：预置真实 Credential Manager 旧条目 → load 触发自动迁移
        #[cfg(windows)]
        {
            let migration_service = CredentialStore::service_name(&format!(
                "facade-migration-{}",
                uuid::Uuid::now_v7()
            ));
            let account = "migration-account";
            let entry = keyring::Entry::new(&migration_service, account).unwrap();
            entry.set_password("sk-legacy-keychain-value").unwrap();

            // 文件存储无该条目 → 门面应从 keychain 迁移读取
            assert_eq!(
                CredentialStore::load(&migration_service, account).unwrap(),
                Some("sk-legacy-keychain-value".to_string())
            );
            // 迁移后文件存储已有条目（直接读文件层验证，绕过 keychain）
            let file_store = crate::file_store::FileCredentialStore::new(&root);
            assert_eq!(
                file_store.load(&migration_service, account).unwrap(),
                Some("sk-legacy-keychain-value".to_string())
            );
            // keychain 旧条目保留不删（迁移策略），测试自身负责清理
            assert_eq!(
                entry.get_password().unwrap(),
                "sk-legacy-keychain-value".to_string()
            );
            entry.delete_credential().unwrap();
        }

        let _ = std::fs::remove_dir_all(root);
    }
}
