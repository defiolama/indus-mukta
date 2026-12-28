//! Shell 工具 — 命令执行
//!
//! 命令预览、工作目录、超时、取消、输出截断和危险等级

use crate::registry::*;
use async_trait::async_trait;
use monolith_domain::tool::RiskLevel;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::process::Command;

/// Shell 命令执行工具
pub struct ShellExecTool;

/// 危险命令模式
const DANGEROUS_PATTERNS: &[&str] = &[
    "rm -rf /",
    "rm -rf ~",
    "rm -rf /*",
    ":(){ :|:& };:",
    "mkfs",
    "dd if=/dev/zero of=",
    "> /dev/sda",
    "chmod -R 777 /",
];

#[async_trait]
impl Tool for ShellExecTool {
    fn name(&self) -> &str {
        "shell.exec"
    }
    fn description(&self) -> &str {
        "Execute a shell command in the workspace directory"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::High
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "Shell command to execute" },
                "cwd": { "type": "string", "description": "Working directory (defaults to workspace root)", "default": "." },
                "timeout_ms": { "type": "integer", "description": "Timeout in milliseconds", "default": 30000 },
                "env": { "type": "object", "description": "Additional environment variables" }
            },
            "required": ["command"]
        })
    }

    async fn execute(&self, args: &Value, ctx: &ToolContext) -> ToolResult {
        let command = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
        let cwd_str = args.get("cwd").and_then(|v| v.as_str()).unwrap_or(".");
        let timeout_ms = args
            .get("timeout_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(30000);
        let env_vars = args.get("env").cloned().unwrap_or(json!({}));

        if command.is_empty() {
            return ToolResult {
                success: false,
                output: json!({}),
                error: Some("empty command".to_string()),
            };
        }

        // 危险命令检测
        for pattern in DANGEROUS_PATTERNS {
            if command.contains(pattern) {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(format!("dangerous command pattern detected: {}", pattern)),
                };
            }
        }

        // 确定工作目录
        let cwd = if ctx.workspace_path.is_some() {
            match crate::file_read::resolve_workspace_path(cwd_str, ctx) {
                Ok(p) => p,
                Err(e) => {
                    return ToolResult {
                        success: false,
                        output: json!({}),
                        error: Some(e),
                    }
                }
            }
        } else {
            std::env::current_dir().unwrap_or_default()
        };

        // 构建命令（跨平台）
        let (program, cmd_args) = if cfg!(target_os = "windows") {
            ("cmd", vec!["/C".to_string(), command.to_string()])
        } else {
            ("sh", vec!["-c".to_string(), command.to_string()])
        };

        let mut cmd = Command::new(program);
        cmd.args(&cmd_args);
        cmd.current_dir(&cwd);
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW：避免 GUI 进程下弹出控制台窗口
            cmd.creation_flags(0x0800_0000);
        }

        // 设置环境变量
        if let Some(env_map) = env_vars.as_object() {
            for (k, v) in env_map {
                if let Some(vstr) = v.as_str() {
                    cmd.env(k, vstr);
                }
            }
        }

        // 执行（带超时）
        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(format!("failed to spawn command: {}", e)),
                }
            }
        };

        let timeout = Duration::from_millis(timeout_ms);
        let result = match tokio::time::timeout(timeout, child.wait_with_output()).await {
            Ok(Ok(output)) => output,
            Ok(Err(e)) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(format!("command failed: {}", e)),
                }
            }
            Err(_) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(format!("command timed out after {}ms", timeout_ms)),
                }
            }
        };

        let stdout = String::from_utf8_lossy(&result.stdout).to_string();
        let stderr = String::from_utf8_lossy(&result.stderr).to_string();
        let exit_code = result.status.code().unwrap_or(-1);

        // 输出截断
        let max_output = 50_000;
        let stdout_truncated = if stdout.len() > max_output {
            format!("{}... (truncated)", &stdout[..max_output])
        } else {
            stdout
        };
        let stderr_truncated = if stderr.len() > max_output {
            format!("{}... (truncated)", &stderr[..max_output])
        } else {
            stderr
        };

        ToolResult {
            success: exit_code == 0,
            output: json!({
                "command": command,
                "exit_code": exit_code,
                "stdout": stdout_truncated,
                "stderr": stderr_truncated,
                "cwd": cwd_str,
            }),
            error: if exit_code != 0 {
                Some(format!("exit code: {}", exit_code))
            } else {
                None
            },
        }
    }
}
