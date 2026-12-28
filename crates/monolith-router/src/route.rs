//! 能力路由
//!
//! 根据输入 Part、任务类型、Model Capability 和 Route 优先级选择 Agent。
//! P1-008: 完整路由评估
//! P1-009: 视觉子 Agent 路由
//! P1-010: 路由模拟与诊断

use monolith_domain::agent::*;
use monolith_domain::provider::Capability;
use monolith_protocol::model::{ContentPart, MessageRole};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 路由决策结果
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RouteDecision {
    /// 由当前 Agent 直接处理
    HandleDirectly,
    /// 委派给专用 Agent
    Delegate {
        target_agent_id: Uuid,
        capability: String,
        route_id: Uuid,
    },
    /// 没有可用 Agent，询问用户
    AskUser { message: String },
}

/// 从输入 Parts 推断出的所需能力
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequiredCapability {
    /// 文本生成（默认）
    TextGenerate,
    /// 视觉输入（图片）
    VisionInput,
    VisionDescribe,
    VisionOcr,
    VisionDetect,
    VisionLayout,
    /// 音频输入
    AudioInput,
    AudioAsr,
    AudioEvent,
    VideoTimeline,
    /// 工具调用
    ToolCall,
    /// JSON Schema 结构化输出
    JsonSchema,
}

impl RequiredCapability {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::TextGenerate => "text.generate",
            Self::VisionInput => "vision.input",
            Self::VisionDescribe => "vision.describe",
            Self::VisionOcr => "vision.ocr",
            Self::VisionDetect => "vision.detect",
            Self::VisionLayout => "vision.layout",
            Self::AudioInput => "audio.input",
            Self::AudioAsr => "audio.asr",
            Self::AudioEvent => "audio.event",
            Self::VideoTimeline => "video.timeline",
            Self::ToolCall => "tool.call",
            Self::JsonSchema => "json.schema",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "text.generate" => Some(Self::TextGenerate),
            "vision.input" => Some(Self::VisionInput),
            "vision.describe" => Some(Self::VisionDescribe),
            "vision.ocr" => Some(Self::VisionOcr),
            "vision.detect" => Some(Self::VisionDetect),
            "vision.layout" => Some(Self::VisionLayout),
            "audio.input" => Some(Self::AudioInput),
            "audio.asr" => Some(Self::AudioAsr),
            "audio.event" => Some(Self::AudioEvent),
            "video.timeline" => Some(Self::VideoTimeline),
            "tool.call" => Some(Self::ToolCall),
            "json.schema" => Some(Self::JsonSchema),
            _ => None,
        }
    }
}

/// 路由评估上下文
#[derive(Debug, Clone)]
pub struct RouteContext {
    /// 当前 Agent ID
    pub source_agent_id: Option<Uuid>,
    /// 当前 Agent 的 Model 是否支持所需能力
    pub source_model_supports: Vec<Capability>,
    /// 所有 Agent 的 Model 能力映射: agent_id -> (model_id, capabilities)
    pub agent_capabilities: Vec<AgentCapabilityInfo>,
    pub input_mime_types: Vec<String>,
    pub tags: Vec<String>,
    pub workspace: Option<String>,
}

/// Agent 能力信息
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentCapabilityInfo {
    pub agent_id: Uuid,
    pub agent_name: String,
    pub agent_role: AgentRole,
    pub model_id: Option<Uuid>,
    pub model_display_name: Option<String>,
    pub supported_capabilities: Vec<Capability>,
    #[serde(default = "default_enabled")]
    pub agent_enabled: bool,
    #[serde(default = "default_enabled")]
    pub model_enabled: bool,
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionPlan {
    pub plan_id: Uuid,
    pub required_capabilities: Vec<RequiredCapability>,
    pub nodes: Vec<PlanNode>,
    pub merge_strategy: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanNode {
    pub node_id: Uuid,
    pub capability: String,
    pub target_agent_id: Uuid,
    pub route_id: Uuid,
    pub max_attempts: u32,
    pub timeout_ms: Option<u32>,
    pub fallback_policy: FallbackPolicy,
    pub depends_on: Vec<Uuid>,
}

/// 路由评估详情（用于诊断）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteEvaluation {
    /// 推断出的所需能力
    pub required_capabilities: Vec<RequiredCapability>,
    /// 决策结果
    pub decision: RouteDecision,
    /// 评估的规则（按优先级排序）
    pub evaluated_rules: Vec<RouteRuleEvaluation>,
    /// 候选 Agent 列表
    pub candidates: Vec<RouteCandidate>,
    /// 诊断信息
    pub diagnostics: Vec<String>,
}

/// 单条路由规则的评估结果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteRuleEvaluation {
    pub route_id: Uuid,
    pub capability: String,
    pub target_agent_id: Uuid,
    pub priority: i32,
    pub max_attempts: u32,
    pub timeout_ms: Option<u32>,
    pub fallback_policy: FallbackPolicy,
    pub matched: bool,
    pub reason: String,
}

/// 候选 Agent
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteCandidate {
    pub agent_id: Uuid,
    pub agent_name: String,
    pub agent_role: AgentRole,
    pub model_display_name: Option<String>,
    pub supports_required: bool,
    pub missing_capabilities: Vec<String>,
    pub route_id: Option<Uuid>,
    pub priority: Option<i32>,
}

/// 路由评估器
pub struct Router {
    routes: Vec<AgentRoute>,
}

impl Router {
    pub fn new(routes: Vec<AgentRoute>) -> Self {
        let mut routes = routes;
        routes.sort_by_key(|r| r.priority);
        Self { routes }
    }

    /// 从消息 Parts 推断所需能力
    pub fn infer_required_capabilities(
        messages: &[monolith_protocol::model::ModelMessage],
    ) -> Vec<RequiredCapability> {
        let mut caps = vec![RequiredCapability::TextGenerate];

        for msg in messages {
            for part in &msg.parts {
                match part {
                    ContentPart::ImageBase64 { .. } | ContentPart::ImageUrl { .. } => {
                        if !caps.contains(&RequiredCapability::VisionInput) {
                            caps.push(RequiredCapability::VisionInput);
                        }
                    }
                    ContentPart::ArtifactRef {
                        mime_type: Some(mime_type),
                        ..
                    } if mime_type.starts_with("image/") => {
                        if !caps.contains(&RequiredCapability::VisionInput) {
                            caps.push(RequiredCapability::VisionInput);
                        }
                    }
                    ContentPart::ArtifactRef {
                        mime_type: Some(mime_type),
                        ..
                    } if mime_type.starts_with("audio/") => {
                        if !caps.contains(&RequiredCapability::AudioInput) {
                            caps.push(RequiredCapability::AudioInput);
                        }
                    }
                    ContentPart::AudioBase64 { .. } | ContentPart::AudioUrl { .. } => {
                        if !caps.contains(&RequiredCapability::AudioInput) {
                            caps.push(RequiredCapability::AudioInput);
                        }
                    }
                    _ => {}
                }
            }
            // 如果消息中有工具调用，需要 tool.call 能力
            if msg.role == MessageRole::Assistant {
                for part in &msg.parts {
                    if matches!(part, ContentPart::ToolCall { .. }) {
                        if !caps.contains(&RequiredCapability::ToolCall) {
                            caps.push(RequiredCapability::ToolCall);
                        }
                    }
                }
            }
        }

        caps
    }

    /// 评估路由决策，使用外部推断的所需能力
    ///
    /// 这是运行时实际调用的入口：Orchestrator 先从输入消息推断所需能力，
    /// 然后传入此处让 Router 评估是否需要委派。
    pub fn evaluate_with_capabilities(
        &self,
        ctx: &RouteContext,
        required_caps: &[RequiredCapability],
    ) -> RouteEvaluation {
        let mut diagnostics = Vec::new();
        let mut evaluated_rules = Vec::new();
        let mut candidates = Vec::new();

        diagnostics.push(format!(
            "source agent model supports: {:?}",
            ctx.source_model_supports
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
        ));
        diagnostics.push(format!(
            "required capabilities: {:?}",
            required_caps.iter().map(|c| c.as_str()).collect::<Vec<_>>()
        ));

        // 检查 source agent 自身是否满足所有所需能力
        let source_caps: Vec<&str> = ctx
            .source_model_supports
            .iter()
            .map(|c| c.as_str())
            .collect();

        let mut missing_caps: Vec<&RequiredCapability> = required_caps
            .iter()
            .filter(|rc| !source_caps.contains(&rc.as_str()))
            .collect();

        // 如果 source agent 满足所有能力，直接处理
        if missing_caps.is_empty() {
            diagnostics.push("source agent has all required capabilities".to_string());
            return RouteEvaluation {
                required_capabilities: required_caps.to_vec(),
                decision: RouteDecision::HandleDirectly,
                evaluated_rules,
                candidates,
                diagnostics,
            };
        }

        diagnostics.push(format!(
            "missing capabilities on source agent: {:?}",
            missing_caps.iter().map(|c| c.as_str()).collect::<Vec<_>>()
        ));

        // 评估每条路由规则，寻找能补全缺失能力的候选
        for route in &self.routes {
            if !route.enabled {
                evaluated_rules.push(RouteRuleEvaluation {
                    route_id: route.id,
                    capability: route.capability.clone(),
                    target_agent_id: route.target_agent_id,
                    priority: route.priority,
                    max_attempts: route.max_attempts,
                    timeout_ms: route.timeout_ms,
                    fallback_policy: route.fallback_policy,
                    matched: false,
                    reason: "route disabled".to_string(),
                });
                continue;
            }

            // 检查 source_agent_id 匹配
            if let Some(src_id) = route.source_agent_id {
                if Some(src_id) != ctx.source_agent_id {
                    evaluated_rules.push(RouteRuleEvaluation {
                        route_id: route.id,
                        capability: route.capability.clone(),
                        target_agent_id: route.target_agent_id,
                        priority: route.priority,
                        max_attempts: route.max_attempts,
                        timeout_ms: route.timeout_ms,
                        fallback_policy: route.fallback_policy,
                        matched: false,
                        reason: format!(
                            "source agent mismatch: route expects {:?}, current is {:?}",
                            route.source_agent_id, ctx.source_agent_id
                        ),
                    });
                    continue;
                }
            }

            // 检查路由的 capability 是否是缺失的能力之一
            let route_matches = missing_caps
                .iter()
                .any(|rc| rc.as_str() == route.capability);

            if !route_matches {
                evaluated_rules.push(RouteRuleEvaluation {
                    route_id: route.id,
                    capability: route.capability.clone(),
                    target_agent_id: route.target_agent_id,
                    priority: route.priority,
                    max_attempts: route.max_attempts,
                    timeout_ms: route.timeout_ms,
                    fallback_policy: route.fallback_policy,
                    matched: false,
                    reason: format!(
                        "capability not missing: route handles '{}', missing: {:?}",
                        route.capability,
                        missing_caps.iter().map(|c| c.as_str()).collect::<Vec<_>>()
                    ),
                });
                continue;
            }

            // 检查条件匹配（condition_json）
            if let Some(ref cond_json) = route.condition_json {
                if !evaluate_condition(cond_json, ctx) {
                    evaluated_rules.push(RouteRuleEvaluation {
                        route_id: route.id,
                        capability: route.capability.clone(),
                        target_agent_id: route.target_agent_id,
                        priority: route.priority,
                        max_attempts: route.max_attempts,
                        timeout_ms: route.timeout_ms,
                        fallback_policy: route.fallback_policy,
                        matched: false,
                        reason: "condition_json did not match".to_string(),
                    });
                    continue;
                }
            }

            // 检查目标 Agent 的 model 是否支持该能力
            let target_info = ctx
                .agent_capabilities
                .iter()
                .find(|a| a.agent_id == route.target_agent_id);

            let target_supports = if let Some(info) = target_info {
                if !info.agent_enabled || !info.model_enabled {
                    false
                } else {
                    let cap_enum = Capability::from_str(&route.capability);
                    match cap_enum {
                        Some(cap) => info.supported_capabilities.contains(&cap),
                        None => true,
                    }
                }
            } else {
                false
            };

            evaluated_rules.push(RouteRuleEvaluation {
                route_id: route.id,
                capability: route.capability.clone(),
                target_agent_id: route.target_agent_id,
                priority: route.priority,
                max_attempts: route.max_attempts,
                timeout_ms: route.timeout_ms,
                fallback_policy: route.fallback_policy,
                matched: target_supports,
                reason: if target_supports {
                    "matched".to_string()
                } else if target_info
                    .map(|v| !v.agent_enabled || !v.model_enabled)
                    .unwrap_or(false)
                {
                    "target agent or model is disabled".to_string()
                } else if target_info.is_some() {
                    format!("target agent model lacks capability '{}'", route.capability)
                } else {
                    "target agent not found".to_string()
                },
            });

            if let Some(info) = target_info {
                let cap_enum = Capability::from_str(&route.capability);
                let missing = if let Some(cap) = cap_enum {
                    if !info.supported_capabilities.contains(&cap) {
                        vec![route.capability.clone()]
                    } else {
                        vec![]
                    }
                } else {
                    vec![]
                };

                candidates.push(RouteCandidate {
                    agent_id: info.agent_id,
                    agent_name: info.agent_name.clone(),
                    agent_role: info.agent_role,
                    model_display_name: info.model_display_name.clone(),
                    supports_required: missing.is_empty(),
                    missing_capabilities: missing,
                    route_id: Some(route.id),
                    priority: Some(route.priority),
                });
            }
        }

        // 决策：第一个 matched 的规则
        let first_match = evaluated_rules.iter().find(|r| r.matched);
        let decision = match first_match {
            Some(rule) => RouteDecision::Delegate {
                target_agent_id: rule.target_agent_id,
                capability: rule.capability.clone(),
                route_id: rule.route_id,
            },
            None => {
                let has_unsupported_candidates = candidates
                    .iter()
                    .any(|c| !c.supports_required && c.route_id.is_some());

                if has_unsupported_candidates {
                    RouteDecision::AskUser {
                        message: "No agent model supports the required capability. Please configure a model with the needed capability.".to_string(),
                    }
                } else {
                    RouteDecision::AskUser {
                        message: format!(
                            "Missing capabilities {:?} but no route configured. Please add a route for these capabilities.",
                            missing_caps.iter().map(|c| c.as_str()).collect::<Vec<_>>()
                        ),
                    }
                }
            }
        };

        // 从 missing_caps 中移除已被匹配的能力
        let matched_caps: Vec<String> = evaluated_rules
            .iter()
            .filter(|r| r.matched)
            .map(|r| r.capability.clone())
            .collect();
        missing_caps.retain(|rc| !matched_caps.contains(&rc.as_str().to_string()));

        diagnostics.push(format!(
            "decision: {}",
            serde_json::to_string(&decision).unwrap_or_default()
        ));

        RouteEvaluation {
            required_capabilities: required_caps.to_vec(),
            decision,
            evaluated_rules,
            candidates,
            diagnostics,
        }
    }

    /// 评估路由决策（旧接口，保持向后兼容）
    pub fn evaluate(&self, ctx: &RouteContext) -> RouteEvaluation {
        let required_caps = vec![RequiredCapability::TextGenerate];
        self.evaluate_with_capabilities(ctx, &required_caps)
    }

    /// 模拟路由：输入示例消息，返回完整评估详情（P1-010）
    pub fn simulate(
        &self,
        messages: &[monolith_protocol::model::ModelMessage],
        ctx: &RouteContext,
    ) -> RouteEvaluation {
        let inferred = Self::infer_required_capabilities(messages);
        self.evaluate_with_capabilities(ctx, &inferred)
    }

    /// 将缺失能力转换成确定性的多节点计划。
    pub fn build_execution_plan(
        &self,
        ctx: &RouteContext,
        required_caps: &[RequiredCapability],
    ) -> (RouteEvaluation, Option<ExecutionPlan>) {
        let evaluation = self.evaluate_with_capabilities(ctx, required_caps);
        let missing: Vec<&RequiredCapability> = required_caps
            .iter()
            .filter(|cap| {
                !ctx.source_model_supports
                    .iter()
                    .any(|v| v.as_str() == cap.as_str())
            })
            .collect();
        let mut nodes = Vec::new();
        let mut previous = Vec::new();
        for cap in missing {
            let Some(rule) = evaluation
                .evaluated_rules
                .iter()
                .find(|r| r.matched && r.capability == cap.as_str())
            else {
                return (evaluation, None);
            };
            let node_id = Uuid::now_v7();
            nodes.push(PlanNode {
                node_id,
                capability: cap.as_str().to_string(),
                target_agent_id: rule.target_agent_id,
                route_id: rule.route_id,
                max_attempts: rule.max_attempts,
                timeout_ms: rule.timeout_ms,
                fallback_policy: rule.fallback_policy,
                depends_on: previous.clone(),
            });
            previous = vec![node_id];
        }
        if nodes.is_empty() {
            return (evaluation, None);
        }
        (
            evaluation,
            Some(ExecutionPlan {
                plan_id: Uuid::now_v7(),
                required_capabilities: required_caps.to_vec(),
                nodes,
                merge_strategy: "ordered_evidence".to_string(),
            }),
        )
    }
}

/// 评估条件 JSON 是否匹配当前上下文
///
/// 支持的条件字段：
/// - `mime_types`: ["image/png", "image/jpeg"] — 输入中包含指定 MIME 类型的内容
/// - `file_extensions`: [".ts", ".rs"] — 涉及指定文件扩展名
/// - `workspace`: "path/to/workspace" — 当前工作区匹配
/// - `tags`: ["coding", "review"] — 任务标签匹配
///
/// 空条件视为匹配；无法解析或条件不满足时拒绝匹配。
fn evaluate_condition(cond_json: &str, ctx: &RouteContext) -> bool {
    let cond: serde_json::Value = match serde_json::from_str(cond_json) {
        Ok(v) => v,
        Err(_) => return false,
    };

    let obj = match cond.as_object() {
        Some(o) => o,
        None => return false,
    };

    // 检查 mime_types：如果条件指定了 MIME 类型，检查 source agent 的能力是否包含对应类型
    if let Some(mimes) = obj.get("mime_types").and_then(|v| v.as_array()) {
        let mime_strs: Vec<&str> = mimes.iter().filter_map(|v| v.as_str()).collect();
        if mime_strs.is_empty()
            || !mime_strs
                .iter()
                .any(|mime| ctx.input_mime_types.iter().any(|v| v == mime))
        {
            return false;
        }
    }

    // 检查 tags：任务标签匹配
    if let Some(tags) = obj.get("tags").and_then(|v| v.as_array()) {
        let tag_strs: Vec<&str> = tags.iter().filter_map(|v| v.as_str()).collect();
        if tag_strs.is_empty() || !tag_strs.iter().any(|tag| ctx.tags.iter().any(|v| v == tag)) {
            return false;
        }
    }

    if let Some(workspace) = obj.get("workspace").and_then(|v| v.as_str()) {
        if ctx.workspace.as_deref() != Some(workspace) {
            return false;
        }
    }

    // 空条件对象视为匹配
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(source_caps: Vec<Capability>) -> RouteContext {
        RouteContext {
            source_agent_id: None,
            source_model_supports: source_caps,
            agent_capabilities: vec![],
            input_mime_types: vec!["image/png".to_string()],
            tags: vec!["coding".to_string()],
            workspace: Some("workspace".to_string()),
        }
    }

    #[test]
    fn malformed_condition_fails_closed() {
        assert!(!evaluate_condition("{not-json", &context(vec![])));
    }

    #[test]
    fn capability_inference_detects_audio_and_artifacts() {
        let message = monolith_protocol::model::ModelMessage {
            role: MessageRole::User,
            parts: vec![
                ContentPart::AudioBase64 {
                    mime_type: "audio/wav".to_string(),
                    data: "abc".to_string(),
                },
                ContentPart::ArtifactRef {
                    artifact_id: Uuid::now_v7(),
                    mime_type: Some("image/png".to_string()),
                    filename: None,
                },
            ],
        };
        let caps = Router::infer_required_capabilities(&[message]);
        assert!(caps.contains(&RequiredCapability::AudioInput));
        assert!(caps.contains(&RequiredCapability::VisionInput));
    }

    #[test]
    fn execution_plan_has_ordered_nodes_for_multiple_missing_capabilities() {
        let vision_agent = Uuid::now_v7();
        let audio_agent = Uuid::now_v7();
        let routes = vec![
            AgentRoute {
                id: Uuid::now_v7(),
                source_agent_id: None,
                capability: "vision.input".to_string(),
                target_agent_id: vision_agent,
                priority: 0,
                condition_json: None,
                fallback_policy: FallbackPolicy::Fail,
                max_attempts: 1,
                timeout_ms: Some(10_000),
                enabled: true,
                timestamps: Default::default(),
            },
            AgentRoute {
                id: Uuid::now_v7(),
                source_agent_id: None,
                capability: "audio.input".to_string(),
                target_agent_id: audio_agent,
                priority: 1,
                condition_json: None,
                fallback_policy: FallbackPolicy::Fail,
                max_attempts: 1,
                timeout_ms: Some(10_000),
                enabled: true,
                timestamps: Default::default(),
            },
        ];
        let router = Router::new(routes);
        let mut ctx = context(vec![Capability::TextGenerate]);
        ctx.agent_capabilities = vec![
            AgentCapabilityInfo {
                agent_id: vision_agent,
                agent_name: "vision".to_string(),
                agent_role: AgentRole::Vision,
                model_id: Some(Uuid::now_v7()),
                model_display_name: Some("vision".to_string()),
                supported_capabilities: vec![Capability::VisionInput],
                agent_enabled: true,
                model_enabled: true,
            },
            AgentCapabilityInfo {
                agent_id: audio_agent,
                agent_name: "audio".to_string(),
                agent_role: AgentRole::Custom,
                model_id: Some(Uuid::now_v7()),
                model_display_name: Some("audio".to_string()),
                supported_capabilities: vec![Capability::AudioInput],
                agent_enabled: true,
                model_enabled: true,
            },
        ];
        let (_evaluation, plan) = router.build_execution_plan(
            &ctx,
            &[
                RequiredCapability::VisionInput,
                RequiredCapability::AudioInput,
            ],
        );
        let plan = plan.expect("expected plan");
        assert_eq!(plan.nodes.len(), 2);
        assert!(plan.nodes[1].depends_on.contains(&plan.nodes[0].node_id));
    }

    #[test]
    fn execution_plan_preserves_route_fallback_policy_and_limits() {
        let agent_id = Uuid::now_v7();
        let route_id = Uuid::now_v7();
        let route = AgentRoute {
            id: route_id,
            source_agent_id: None,
            capability: "vision.input".to_string(),
            target_agent_id: agent_id,
            priority: 0,
            condition_json: None,
            fallback_policy: FallbackPolicy::AskUser,
            max_attempts: 4,
            timeout_ms: Some(1234),
            enabled: true,
            timestamps: Default::default(),
        };
        let router = Router::new(vec![route]);
        let mut ctx = context(vec![Capability::TextGenerate]);
        ctx.agent_capabilities = vec![AgentCapabilityInfo {
            agent_id,
            agent_name: "vision".to_string(),
            agent_role: AgentRole::Vision,
            model_id: Some(Uuid::now_v7()),
            model_display_name: Some("vision".to_string()),
            supported_capabilities: vec![Capability::VisionInput],
            agent_enabled: true,
            model_enabled: true,
        }];

        let (_, plan) = router.build_execution_plan(&ctx, &[RequiredCapability::VisionInput]);
        let plan = plan.expect("route should produce an execution plan");
        assert_eq!(plan.nodes[0].route_id, route_id);
        assert_eq!(plan.nodes[0].max_attempts, 4);
        assert_eq!(plan.nodes[0].timeout_ms, Some(1234));
        assert_eq!(plan.nodes[0].fallback_policy, FallbackPolicy::AskUser);
    }
}
