//! Monolith Agent — Agent Runtime
//!
//! P0 阶段：框架定义
//! P1 阶段：完整 Agent Runtime Loop
//! P3 阶段：多 Agent 并行协作 + 多模态能力补全

pub mod concurrency;
pub mod context;
pub mod metrics;
pub mod orchestrator;
pub mod perception;
pub mod runtime;
pub mod team;
pub mod workspace_rules;

pub use concurrency::*;
pub use context::*;
pub use metrics::*;
pub use orchestrator::*;
pub use perception::*;
pub use runtime::*;
pub use team::*;
pub use workspace_rules::{
    compose_system_prompt_with_rules, load_workspace_rules, WORKSPACE_RULES_HEADER,
};
