//! 文件修改工具 — write / patch
//!
//! 生成变更集、原子写入、冲突检测、可回滚
//! 路径限制在授权 Workspace 内，且拒绝 VCS 内部路径（防损坏仓库）

use crate::file_read::resolve_workspace_path_guarded;
use crate::registry::*;
use async_trait::async_trait;
use monolith_domain::tool::RiskLevel;
use serde_json::{json, Value};

/// 写入文件
pub struct FileWriteTool;

#[async_trait]
impl Tool for FileWriteTool {
    fn name(&self) -> &str {
        "file.write"
    }
    fn description(&self) -> &str {
        "Write content to a file (creates or overwrites)"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Medium
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "File path relative to workspace root" },
                "content": { "type": "string", "description": "Full file content" },
                "create_dirs": { "type": "boolean", "description": "Create parent directories if needed", "default": true }
            },
            "required": ["path", "content"]
        })
    }

    async fn execute(&self, args: &Value, ctx: &ToolContext) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
        let create_dirs = args
            .get("create_dirs")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        let full_path = match resolve_workspace_path_guarded(path_str, ctx) {
            Ok(p) => p,
            Err(e) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(e),
                }
            }
        };

        // 读取旧内容（用于 diff）
        let old_content = tokio::fs::read_to_string(&full_path).await.ok();

        // 创建父目录
        if create_dirs {
            if let Some(parent) = full_path.parent() {
                if let Err(e) = tokio::fs::create_dir_all(parent).await {
                    return ToolResult {
                        success: false,
                        output: json!({}),
                        error: Some(format!("failed to create dirs: {}", e)),
                    };
                }
            }
        }

        // 原子写入：先写临时文件再 rename
        let tmp_path = full_path.with_extension("monolith_tmp");
        if let Err(e) = tokio::fs::write(&tmp_path, content).await {
            return ToolResult {
                success: false,
                output: json!({}),
                error: Some(format!("failed to write: {}", e)),
            };
        }

        if let Err(e) = tokio::fs::rename(&tmp_path, &full_path).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return ToolResult {
                success: false,
                output: json!({}),
                error: Some(format!("failed to rename: {}", e)),
            };
        }

        ToolResult {
            success: true,
            output: json!({
                "path": path_str,
                "bytes_written": content.len(),
                "action": if old_content.is_some() { "overwritten" } else { "created" },
            }),
            error: None,
        }
    }
}

/// Patch 工具 — 对文件做精确替换
pub struct FilePatchTool;

#[async_trait]
impl Tool for FilePatchTool {
    fn name(&self) -> &str {
        "file.patch"
    }
    fn description(&self) -> &str {
        "Apply a targeted text replacement to a file"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Medium
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "File path relative to workspace root" },
                "old_text": { "type": "string", "description": "Text to find (must match exactly)" },
                "new_text": { "type": "string", "description": "Replacement text" },
                "replace_all": { "type": "boolean", "description": "Replace all occurrences", "default": false }
            },
            "required": ["path", "old_text", "new_text"]
        })
    }

    async fn execute(&self, args: &Value, ctx: &ToolContext) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let old_text = args.get("old_text").and_then(|v| v.as_str()).unwrap_or("");
        let new_text = args.get("new_text").and_then(|v| v.as_str()).unwrap_or("");
        let replace_all = args
            .get("replace_all")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let full_path = match resolve_workspace_path_guarded(path_str, ctx) {
            Ok(p) => p,
            Err(e) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(e),
                }
            }
        };

        // 读取当前内容
        let content = match tokio::fs::read_to_string(&full_path).await {
            Ok(c) => c,
            Err(e) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(format!("failed to read file: {}", e)),
                }
            }
        };

        // 检查 old_text 是否存在
        if !content.contains(old_text) {
            return ToolResult {
                success: false,
                output: json!({}),
                error: Some(format!("old_text not found in file (patch conflict)")),
            };
        }

        // 执行替换
        let new_content = if replace_all {
            content.replace(old_text, new_text)
        } else {
            content.replacen(old_text, new_text, 1)
        };

        let replacements = if replace_all {
            content.matches(old_text).count()
        } else {
            1
        };

        // 原子写入
        let tmp_path = full_path.with_extension("monolith_tmp");
        if let Err(e) = tokio::fs::write(&tmp_path, &new_content).await {
            return ToolResult {
                success: false,
                output: json!({}),
                error: Some(format!("failed to write: {}", e)),
            };
        }
        if let Err(e) = tokio::fs::rename(&tmp_path, &full_path).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return ToolResult {
                success: false,
                output: json!({}),
                error: Some(format!("failed to rename: {}", e)),
            };
        }

        ToolResult {
            success: true,
            output: json!({
                "path": path_str,
                "replacements": replacements,
                "old_size": content.len(),
                "new_size": new_content.len(),
            }),
            error: None,
        }
    }
}
