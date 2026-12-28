//! Git 工具 — 状态读取和 Checkpoint
//!
//! P1-FW-GIT-001: Git 根目录、分支、SHA 和状态读取
//! P1-FW-GIT-002: 为 Agent 文件修改创建 Checkpoint

use crate::registry::{Tool, ToolContext, ToolResult};
use monolith_domain::tool::RiskLevel;
use serde_json::{json, Value};
use std::path::PathBuf;

/// 获取 Git 仓库信息
pub struct GitStatusTool;

#[async_trait::async_trait]
impl Tool for GitStatusTool {
    fn name(&self) -> &str {
        "git.status"
    }

    fn description(&self) -> &str {
        "Read git repository status: root, branch, SHA, and working tree changes"
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path within the git repository (defaults to workspace root)"
                }
            }
        })
    }

    async fn execute(&self, args: &Value, ctx: &ToolContext) -> ToolResult {
        let workspace = ctx
            .workspace_path
            .clone()
            .unwrap_or_else(|| PathBuf::from("."));
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .unwrap_or(workspace);

        // 找到 git 根目录
        let root = find_git_root(&path);
        let root = match root {
            Some(r) => r,
            None => {
                return ToolResult {
                    success: false,
                    output: Value::Null,
                    error: Some("not a git repository".to_string()),
                };
            }
        };

        // 获取分支
        let branch = run_git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]);
        // 获取 SHA
        let sha = run_git(&root, &["rev-parse", "HEAD"]);
        // 获取状态
        let status = run_git(&root, &["status", "--porcelain=v1"]);

        let result = json!({
            "root": root.to_string_lossy(),
            "branch": branch.trim(),
            "sha": sha.trim(),
            "status": status.lines().collect::<Vec<_>>(),
        });

        ToolResult {
            success: true,
            output: result,
            error: None,
        }
    }
}

/// 创建 Git Checkpoint（自动 commit）
pub struct GitCheckpointTool;

#[async_trait::async_trait]
impl Tool for GitCheckpointTool {
    fn name(&self) -> &str {
        "git.checkpoint"
    }

    fn description(&self) -> &str {
        "Create a git checkpoint commit for Agent file modifications"
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Low
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "message": {
                    "type": "string",
                    "description": "Checkpoint commit message"
                }
            },
            "required": ["message"]
        })
    }

    async fn execute(&self, args: &Value, ctx: &ToolContext) -> ToolResult {
        let workspace = ctx
            .workspace_path
            .clone()
            .unwrap_or_else(|| PathBuf::from("."));
        let message = args
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("agent checkpoint");

        let root = match find_git_root(&workspace) {
            Some(r) => r,
            None => {
                return ToolResult {
                    success: false,
                    output: Value::Null,
                    error: Some("not a git repository".to_string()),
                };
            }
        };

        // Stage all changes
        let _ = run_git(&root, &["add", "-A"]);

        // Check if there are changes to commit
        let status = run_git(&root, &["status", "--porcelain"]);
        if status.trim().is_empty() {
            return ToolResult {
                success: true,
                output: json!({"committed": false, "reason": "no changes"}),
                error: None,
            };
        }

        // Create commit
        let commit_result = run_git(&root, &["commit", "-m", message]);
        let sha = run_git(&root, &["rev-parse", "HEAD"]);

        let success = !commit_result.contains("error") && !commit_result.contains("fatal");

        ToolResult {
            success,
            output: json!({
                "committed": success,
                "sha": sha.trim(),
                "message": message,
            }),
            error: if success { None } else { Some(commit_result) },
        }
    }
}

/// 获取 Git Diff
pub struct GitDiffTool;

#[async_trait::async_trait]
impl Tool for GitDiffTool {
    fn name(&self) -> &str {
        "git.diff"
    }

    fn description(&self) -> &str {
        "Show git diff (staged and unstaged changes)"
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "staged": {
                    "type": "boolean",
                    "description": "Show only staged changes (default: false, show all)"
                }
            }
        })
    }

    async fn execute(&self, args: &Value, ctx: &ToolContext) -> ToolResult {
        let workspace = ctx
            .workspace_path
            .clone()
            .unwrap_or_else(|| PathBuf::from("."));
        let staged = args
            .get("staged")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let root = match find_git_root(&workspace) {
            Some(r) => r,
            None => {
                return ToolResult {
                    success: false,
                    output: Value::Null,
                    error: Some("not a git repository".to_string()),
                };
            }
        };

        let diff_args = if staged {
            &["diff", "--cached"][..]
        } else {
            &["diff", "HEAD"][..]
        };

        let diff = run_git(&root, diff_args);

        ToolResult {
            success: true,
            output: json!({
                "diff": diff,
                "lines": diff.lines().count(),
            }),
            error: None,
        }
    }
}

/// 从给定路径向上查找 Git 根目录
fn find_git_root(start: &PathBuf) -> Option<PathBuf> {
    let mut current = start.clone();
    loop {
        let git_dir = current.join(".git");
        if git_dir.exists() {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

/// 执行 git 命令并返回 stdout
fn run_git(root: &PathBuf, args: &[&str]) -> String {
    let mut cmd = std::process::Command::new("git");
    cmd.args(args).current_dir(root);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW：避免 GUI 进程下弹出控制台窗口
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd.output();

    match output {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
        Err(e) => format!("error: {}", e),
    }
}
