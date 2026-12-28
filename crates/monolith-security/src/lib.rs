//! Monolith Security — 凭据存储与安全工具
//!
//! 职责：
//! - 本地加密凭据文件存储（Windows DPAPI；主存储）
//! - 旧系统密钥库条目的一次性迁移读取
//! - API Key 存储、读取、轮换和删除
//! - 脱敏工具

pub mod credential;
pub mod file_store;
pub mod media;
pub mod redact;
pub mod svg;

pub use credential::*;
pub use file_store::FileCredentialStore;
pub use media::*;
pub use redact::{redact_diagnostic_json, redact_json_sensitive, redact_text};
pub use svg::{sanitize_svg, SanitizedSvg};
