//! Collaboration pool domain types.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CollaborationMode {
    Single,
    Parallel,
    Pipeline,
    Debate,
}

impl CollaborationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Parallel => "parallel",
            Self::Pipeline => "pipeline",
            Self::Debate => "debate",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "single" => Some(Self::Single),
            "parallel" => Some(Self::Parallel),
            "pipeline" => Some(Self::Pipeline),
            "debate" => Some(Self::Debate),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CollaborationRole {
    Planner,
    Worker,
    Reviewer,
    Merger,
    Custom,
}

impl CollaborationRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planner => "planner",
            Self::Worker => "worker",
            Self::Reviewer => "reviewer",
            Self::Merger => "merger",
            Self::Custom => "custom",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "planner" => Some(Self::Planner),
            "worker" => Some(Self::Worker),
            "reviewer" => Some(Self::Reviewer),
            "merger" => Some(Self::Merger),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollaborationPool {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub mode: CollaborationMode,
    pub enabled: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollaborationMember {
    pub pool_id: Uuid,
    pub agent_id: Uuid,
    pub role: CollaborationRole,
    pub capability: Option<String>,
    pub priority: i32,
    pub cost_weight: f32,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollaborationPolicy {
    pub pool_id: Uuid,
    pub max_depth: u32,
    pub max_parallel_tasks: u32,
    pub max_input_tokens: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub max_cost_micros: Option<u64>,
    pub timeout_ms: Option<u64>,
    /// Pool-level request rate budget shared by all member agents.
    #[serde(default = "default_requests_per_second")]
    pub requests_per_second: f64,
    pub review_threshold: f32,
    pub fallback_policy: String,
}

fn default_requests_per_second() -> f64 {
    10.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DurableExecutionPlan {
    pub id: Uuid,
    pub pool_id: Option<Uuid>,
    pub session_id: Option<Uuid>,
    pub creator_thread_id: Option<Uuid>,
    pub required_capabilities: Vec<String>,
    pub nodes: Vec<DurablePlanNode>,
    pub merge_strategy: String,
    pub mode: CollaborationMode,
    pub status: String,
    pub error: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DurablePlanNode {
    pub node_id: Uuid,
    pub capability: String,
    pub target_agent_id: Uuid,
    pub role: CollaborationRole,
    pub depends_on: Vec<Uuid>,
}
