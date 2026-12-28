//! Permission Gate — 工具审批系统
//!
//! 根据风险等级、Agent 工具授权和用户决策决定是否允许执行。
//! 支持审批范围：once / turn / session / workspace。

use monolith_domain::tool::{DecisionScope, RiskLevel};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

/// 权限决策
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PermissionDecision {
    /// 允许执行
    Allow { scope: DecisionScope },
    /// 拒绝执行
    Deny { reason: String },
}

/// 审批请求
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: Uuid,
    pub tool_name: String,
    pub risk_level: RiskLevel,
    pub arguments: Value,
    pub summary: String,
}

/// 权限门 — 管理工具审批流程
pub struct PermissionGate {
    /// 已授权的（tool_name, scope）对
    /// 当 scope = Session 或 Workspace 时，同一工具不需再次审批
    session_grants: Arc<tokio::sync::Mutex<HashMap<String, DecisionScope>>>,
    /// 审批请求发送端（发给 UI）
    approval_tx: Option<mpsc::UnboundedSender<ApprovalEvent>>,
}

/// 审批事件（发给 UI）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalEvent {
    pub request: ApprovalRequest,
    pub responder_id: Uuid,
}

impl PermissionGate {
    pub fn new() -> Self {
        Self {
            session_grants: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            approval_tx: None,
        }
    }

    /// 设置审批事件发送端
    pub fn with_approval_channel(mut self, tx: mpsc::UnboundedSender<ApprovalEvent>) -> Self {
        self.approval_tx = Some(tx);
        self
    }

    /// 检查是否需要审批
    pub async fn check_permission(
        &self,
        tool_name: &str,
        risk_level: RiskLevel,
        arguments: &Value,
    ) -> PermissionGateResult {
        // 只读工具自动允许
        if risk_level == RiskLevel::ReadOnly {
            return PermissionGateResult::Allowed;
        }

        // 低风险工具自动允许
        if risk_level == RiskLevel::Low {
            return PermissionGateResult::Allowed;
        }

        // 检查 session 级别授权
        let grants = self.session_grants.lock().await;
        if let Some(scope) = grants.get(tool_name) {
            match scope {
                DecisionScope::Session | DecisionScope::Workspace => {
                    return PermissionGateResult::Allowed;
                }
                DecisionScope::Turn => {
                    // Turn 级别授权在 Turn 结束后清除，这里简化处理
                    return PermissionGateResult::Allowed;
                }
                DecisionScope::Once => {
                    // Once 级别需要重新审批
                }
            }
        }
        // MCP 服务器级通配 grant（精修 §5.1）：`mcp__{server}__{tool}` 按
        // 精确名未命中时，再查 `mcp__{server}__*`（仅用户显式选择「允许
        // 整个服务器」时才会写入该 key）。
        if let Some(wildcard) = crate::mcp::mcp_server_wildcard(tool_name) {
            if let Some(scope) = grants.get(&wildcard) {
                match scope {
                    DecisionScope::Session | DecisionScope::Workspace | DecisionScope::Turn => {
                        return PermissionGateResult::Allowed;
                    }
                    DecisionScope::Once => {}
                }
            }
        }
        drop(grants);

        // 需要审批
        if risk_level.requires_approval() {
            PermissionGateResult::NeedsApproval(ApprovalRequest {
                id: Uuid::now_v7(),
                tool_name: tool_name.to_string(),
                risk_level,
                arguments: arguments.clone(),
                summary: summarize_request(tool_name, arguments),
            })
        } else {
            PermissionGateResult::Allowed
        }
    }

    /// 记录审批决策
    pub async fn record_decision(&self, tool_name: &str, decision: &PermissionDecision) {
        match decision {
            PermissionDecision::Allow { scope } => {
                let mut grants = self.session_grants.lock().await;
                // Workspace 级别覆盖 Session 级别
                if matches!(scope, DecisionScope::Workspace | DecisionScope::Session) {
                    grants.insert(tool_name.to_string(), *scope);
                }
            }
            PermissionDecision::Deny { .. } => {}
        }
    }

    /// 清除 Turn 级别授权
    pub async fn clear_turn_grants(&self) {
        let mut grants = self.session_grants.lock().await;
        grants.retain(|_, scope| !matches!(scope, DecisionScope::Turn | DecisionScope::Once));
    }

    /// 清除所有授权
    pub async fn clear_all(&self) {
        self.session_grants.lock().await.clear();
    }
}

impl Default for PermissionGate {
    fn default() -> Self {
        Self::new()
    }
}

/// 权限检查结果
pub enum PermissionGateResult {
    /// 自动允许
    Allowed,
    /// 需要用户审批
    NeedsApproval(ApprovalRequest),
}

/// 生成审批请求的人类可读摘要
fn summarize_request(tool_name: &str, args: &Value) -> String {
    // MCP 代理工具：mcp__{server}__{tool} → 「server / tool」（P1-11）
    if let Some(display) = crate::mcp::display_proxy_tool_name(tool_name) {
        let args_text = args.to_string();
        let truncated: String = args_text.chars().take(200).collect();
        return format!("{}: {}", display, truncated);
    }
    match tool_name {
        "file.write" | "file.patch" => {
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("?");
            format!("{}: {}", tool_name, path)
        }
        "shell.exec" => {
            let cmd = args.get("command").and_then(|v| v.as_str()).unwrap_or("?");
            let truncated = if cmd.len() > 200 { &cmd[..200] } else { cmd };
            format!("shell: {}", truncated)
        }
        _ => format!("{}: {}", tool_name, args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monolith_domain::tool::RiskLevel;
    use serde_json::json;

    #[tokio::test]
    async fn mcp_approval_summary_uses_server_slash_tool() {
        let gate = PermissionGate::new();
        let result = gate
            .check_permission(
                "mcp__github__get_issue",
                RiskLevel::Medium,
                &json!({"id": 1}),
            )
            .await;
        match result {
            PermissionGateResult::NeedsApproval(req) => {
                assert!(
                    req.summary.starts_with("github / get_issue"),
                    "summary was {}",
                    req.summary
                );
                assert!(!req.summary.contains("mcp__"));
            }
            PermissionGateResult::Allowed => panic!("expected approval for medium-risk MCP tool"),
        }
    }

    /// 精修 §5.1：存在 `mcp__srv__*` Session grant 时，该 server 的任意工具
    /// 直接 Allowed；其它 server 的工具不受影响，仍需审批。
    #[tokio::test]
    async fn wildcard_server_grant_allows_any_tool_on_that_server_only() {
        let gate = PermissionGate::new();
        gate.record_decision(
            "mcp__srv__*",
            &PermissionDecision::Allow {
                scope: DecisionScope::Session,
            },
        )
        .await;

        assert!(matches!(
            gate.check_permission("mcp__srv__anytool", RiskLevel::Medium, &json!({}))
                .await,
            PermissionGateResult::Allowed
        ));
        assert!(matches!(
            gate.check_permission("mcp__srv__other_tool", RiskLevel::Medium, &json!({}))
                .await,
            PermissionGateResult::Allowed
        ));
        // 非该 server 的 MCP 工具与内置工具不受通配影响
        assert!(matches!(
            gate.check_permission("mcp__another__anytool", RiskLevel::Medium, &json!({}))
                .await,
            PermissionGateResult::NeedsApproval(_)
        ));
        assert!(matches!(
            gate.check_permission("file.write", RiskLevel::Medium, &json!({}))
                .await,
            PermissionGateResult::NeedsApproval(_)
        ));
    }

    /// 精确 tool_name grant 的既有行为不因通配逻辑而改变。
    #[tokio::test]
    async fn exact_tool_grant_still_works_alongside_wildcard_lookup() {
        let gate = PermissionGate::new();
        gate.record_decision(
            "mcp__srv__exact_tool",
            &PermissionDecision::Allow {
                scope: DecisionScope::Session,
            },
        )
        .await;

        assert!(matches!(
            gate.check_permission("mcp__srv__exact_tool", RiskLevel::Medium, &json!({}))
                .await,
            PermissionGateResult::Allowed
        ));
        // 同 server 其它工具没有通配 grant，仍需审批
        assert!(matches!(
            gate.check_permission("mcp__srv__unrelated", RiskLevel::Medium, &json!({}))
                .await,
            PermissionGateResult::NeedsApproval(_)
        ));
    }
}
