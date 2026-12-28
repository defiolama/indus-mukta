//! 用量记录

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageRecord {
    pub id: Uuid,
    pub session_id: Option<Uuid>,
    pub thread_id: Option<Uuid>,
    pub run_id: Option<Uuid>,
    pub model_call_id: Option<Uuid>,
    pub provider_id: Uuid,
    pub model_id: Uuid,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub cache_read_tokens: Option<u32>,
    pub cache_write_tokens: Option<u32>,
    pub estimated_cost_micros: Option<i64>,
    pub latency_ms: Option<u64>,
    pub recorded_at_ms: i64,
}
