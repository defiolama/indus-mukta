//! Monolith 领域类型 — 所有 crate 共享的核心类型定义
//!
//! 职责：定义 Provider/Model/Agent/Session/Thread/Turn/Item 的领域模型，
//! 不依赖任何基础设施（DB、HTTP、IPC）。

pub mod agent;
pub mod artifact;
pub mod collaboration;
pub mod error;
pub mod ids;
pub mod provider;
pub mod session;
pub mod tool;
pub mod usage;

pub use agent::*;
pub use artifact::*;
pub use collaboration::*;
pub use error::*;
pub use ids::*;
pub use provider::*;
pub use session::*;
pub use tool::*;
pub use usage::*;
