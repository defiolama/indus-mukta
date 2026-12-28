//! Monolith Tools — 工具注册与执行
//!
//! P1 实现：
//! - Tool Registry
//! - 文件只读工具（list/read/search/stat）
//! - 文件修改工具（write/patch）
//! - Shell 工具
//! - Permission Gate（权限门）
//! - Git 工具（status/checkpoint/diff）

pub mod file_read;
pub mod file_write;
pub mod git;
pub mod mcp;
pub mod media;
pub mod skill;
pub mod permission;
pub mod registry;
pub mod shell;
pub mod worktree;

pub use permission::*;
pub use registry::*;
