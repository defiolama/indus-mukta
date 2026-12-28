//! Monolith DB — SQLite 持久化层
//!
//! 职责：
//! - 数据库初始化、Migration、WAL 配置
//! - 按领域划分 Repository

pub mod migration;
pub mod pool;
pub mod repository;

pub use pool::*;
pub use repository::*;
