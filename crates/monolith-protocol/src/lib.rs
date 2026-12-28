//! Monolith Protocol — 统一 IPC DTO 与 Model 事件
//!
//! 职责：
//! - 定义前后端 IPC 的类型化 DTO 和稳定错误码
//! - 定义统一 ModelRequest / ModelEvent，Agent Runtime 不引用 OpenAI/Anthropic 原始类型

pub mod delegation;
pub mod error;
pub mod ipc;
pub mod model;

pub use delegation::*;
pub use error::*;
pub use ipc::*;
pub use model::*;
