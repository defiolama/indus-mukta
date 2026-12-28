//! Agent 领域模型

use crate::ids::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Agent 角色
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    Orchestrator,
    Coder,
    Vision,
    Reviewer,
    Researcher,
    Planner,
    Custom,
}

impl AgentRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Orchestrator => "orchestrator",
            Self::Coder => "coder",
            Self::Vision => "vision",
            Self::Reviewer => "reviewer",
            Self::Researcher => "researcher",
            Self::Planner => "planner",
            Self::Custom => "custom",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "orchestrator" => Some(Self::Orchestrator),
            "coder" => Some(Self::Coder),
            "vision" => Some(Self::Vision),
            "reviewer" => Some(Self::Reviewer),
            "researcher" => Some(Self::Researcher),
            "planner" => Some(Self::Planner),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// Agent 实体
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agent {
    pub id: Uuid,
    pub name: String,
    pub role: AgentRole,
    pub description: Option<String>,
    pub default_model_id: Option<Uuid>,
    pub system_prompt: Option<String>,
    pub is_orchestrator: bool,
    pub max_parallelism: u32,
    pub max_turns: u32,
    pub token_budget: Option<u64>,
    pub enabled: bool,
    pub config_json: Option<String>,
    #[serde(flatten)]
    pub timestamps: Timestamps,
}

/// 路由失败策略
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackPolicy {
    Fail,
    NextRoute,
    AskUser,
}

impl FallbackPolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Fail => "fail",
            Self::NextRoute => "next_route",
            Self::AskUser => "ask_user",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "fail" => Some(Self::Fail),
            "next_route" => Some(Self::NextRoute),
            "ask_user" => Some(Self::AskUser),
            _ => None,
        }
    }
}

/// Agent 能力路由
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRoute {
    pub id: Uuid,
    pub source_agent_id: Option<Uuid>,
    pub capability: String,
    pub target_agent_id: Uuid,
    pub priority: i32,
    pub condition_json: Option<String>,
    pub fallback_policy: FallbackPolicy,
    pub max_attempts: u32,
    pub timeout_ms: Option<u32>,
    pub enabled: bool,
    #[serde(flatten)]
    pub timestamps: Timestamps,
}
