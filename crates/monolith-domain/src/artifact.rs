//! Artifact 领域模型。

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 已安全落盘的用户媒体/文件引用。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artifact {
    pub id: Uuid,
    pub workspace_id: Option<Uuid>,
    pub sha256: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub storage_path: String,
    pub created_at_ms: i64,
    /// Optional expiry timestamp. `None` means the artifact is retained until
    /// the user explicitly deletes it.
    pub retention_until_ms: Option<i64>,
}
