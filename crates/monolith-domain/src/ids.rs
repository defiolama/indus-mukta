//! 统一 ID 与时间类型
//!
//! - 所有实体主键使用 UUIDv7（可排序、全局唯一）
//! - 持久化时间使用 Unix epoch milliseconds

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 生成一个新的 UUIDv7
pub fn new_id() -> Uuid {
    Uuid::now_v7()
}

/// 将 UUID 转为字符串用于持久化
pub fn id_to_string(id: Uuid) -> String {
    id.to_string()
}

/// 从字符串解析 UUID
pub fn parse_id(s: &str) -> Result<Uuid, uuid::Error> {
    Uuid::parse_str(s)
}

/// 当前时间的 Unix epoch milliseconds
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// 通用时间戳字段
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Timestamps {
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl Timestamps {
    pub fn new() -> Self {
        let now = now_ms();
        Self {
            created_at_ms: now,
            updated_at_ms: now,
        }
    }

    pub fn touch(&mut self) {
        self.updated_at_ms = now_ms();
    }
}

impl Default for Timestamps {
    fn default() -> Self {
        Self::new()
    }
}
