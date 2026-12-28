//! MCP Client — Model Context Protocol 客户端（基于官方 rmcp SDK）
//!
//! 精修 §5.3：
//! - stdio 传输：TokioChildProcess 子进程，rmcp 完成 initialize / notifications/initialized 握手
//! - Streamable HTTP 传输：StreamableHttpClientTransport（SSE 已过时，不做）
//! - 连接生命周期：保存运行中的 RunningService 句柄，可停止/断开（drop 即取消并回收子进程）
//! - tools/list 发现并缓存工具；tools/call 读取真实响应并返回结构化结果
//! - McpProxyTool：把 MCP 工具以 `mcp__{server}__{tool}` 命名接入 ToolRegistry，
//!   默认 RiskLevel::Medium 走现有审批流

use crate::registry::{Tool, ToolContext, ToolRegistry, ToolResult};
use monolith_domain::tool::RiskLevel;
use rmcp::{
    model::{
        CallToolRequestParams, GetPromptRequestParams, JsonObject, ReadResourceRequestParams,
    },
    service::RunningService,
    transport::{
        streamable_http_client::StreamableHttpClientTransportConfig, ConfigureCommandExt,
        StreamableHttpClientTransport, TokioChildProcess,
    },
    RoleClient, ServiceExt,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// 默认单次 MCP 操作超时（连接/发现/调用）
pub const DEFAULT_MCP_TIMEOUT_MS: u64 = 30_000;

fn default_enabled() -> bool {
    true
}

fn default_timeout_ms() -> u64 {
    DEFAULT_MCP_TIMEOUT_MS
}

/// MCP 服务器配置
///
/// 序列化形状与前端 ipc.ts 的 McpServerConfig 保持兼容；
/// `headers` 为增量可选字段（HTTP transport 的自定义请求头）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    pub transport: McpTransport,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub url: Option<String>,
    /// HTTP transport 的自定义请求头（可选、增量字段）
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
}

/// 传输类型
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpTransport {
    Stdio,
    Http,
}

/// MCP 工具（`name` 为服务器侧原始工具名；注册进 ToolRegistry 时用
/// `mcp__{server}__{tool}` 前缀名，见 [`proxy_tool_name`]）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub server_id: String,
}

/// MCP resource (resources/list). Fields are a stable subset of the spec;
/// `_meta` / icons are omitted so server metadata cannot leak secrets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResource {
    pub server_id: String,
    pub uri: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// MCP prompt (prompts/list). Argument values are names/flags only.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpPrompt {
    pub server_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub arguments: Vec<McpPromptArgument>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpPromptArgument {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
}

type McpService = RunningService<RoleClient, ()>;

/// MCP 客户端管理器
///
/// Clone 共享同一份内部状态（Arc），AppState 与 McpProxyTool 均持有句柄。
#[derive(Clone)]
pub struct McpClient {
    /// 服务器配置（key = server id）
    configs: Arc<Mutex<HashMap<String, McpServerConfig>>>,
    /// 已发现的工具（key = `mcp__{server}__{tool}` 代理名）
    tools: Arc<Mutex<HashMap<String, McpTool>>>,
    /// 运行中的 rmcp service（key = server id；drop 即取消连接并回收子进程）
    services: Arc<Mutex<HashMap<String, Arc<McpService>>>>,
}

impl McpClient {
    pub fn new() -> Self {
        Self {
            configs: Arc::new(Mutex::new(HashMap::new())),
            tools: Arc::new(Mutex::new(HashMap::new())),
            services: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 注册 MCP 服务器配置（仅内存；持久化由命令层负责）
    pub async fn add_server(&self, config: McpServerConfig) -> Result<(), String> {
        let id = config.id.clone();
        self.configs.lock().await.insert(id, config);
        Ok(())
    }

    /// 移除 MCP 服务器：断开连接、清除工具与配置
    pub async fn remove_server(&self, id: &str) -> Result<(), String> {
        self.disconnect(id).await;
        self.configs.lock().await.remove(id);
        Ok(())
    }

    /// 列出所有注册的服务器
    pub async fn list_servers(&self) -> Vec<McpServerConfig> {
        self.configs.lock().await.values().cloned().collect()
    }

    /// 查询单个服务器配置
    pub async fn get_config(&self, id: &str) -> Option<McpServerConfig> {
        self.configs.lock().await.get(id).cloned()
    }

    /// 服务器当前是否已连接
    pub async fn is_connected(&self, id: &str) -> bool {
        self.services.lock().await.contains_key(id)
    }

    /// 按 transport 分流启动（stdio 子进程 / streamable HTTP），完成
    /// initialize 握手并发现工具。已连接的先断开再重连（重启语义）。
    pub async fn start_server(&self, server_id: &str) -> Result<Vec<McpTool>, String> {
        let config = self
            .get_config(server_id)
            .await
            .ok_or_else(|| "server not found".to_string())?;

        // 重启语义：旧连接（含其工具缓存）先拆掉
        self.disconnect(server_id).await;

        let timeout = Duration::from_millis(config.timeout_ms.max(1_000));

        let service: McpService = match config.transport {
            McpTransport::Stdio => {
                let command = config
                    .command
                    .as_deref()
                    .filter(|c| !c.trim().is_empty())
                    .ok_or_else(|| "command not specified".to_string())?;
                let command = expand_env_vars(command);
                let args: Vec<String> = config.args.iter().map(|a| expand_env_vars(a)).collect();
                let env: HashMap<String, String> = config
                    .env
                    .iter()
                    .map(|(k, v)| (k.clone(), expand_env_vars(v)))
                    .collect();

                // Windows 上 npx.cmd 之类的 shim 需要 which 解析出全路径才能 spawn
                let cmd = match rmcp::transport::which_command(&command) {
                    Ok(cmd) => cmd,
                    Err(_) => tokio::process::Command::new(&command),
                };
                let cmd = cmd.configure(|c| {
                    c.args(&args);
                    c.envs(&env);
                    #[cfg(windows)]
                    {
                        // CREATE_NO_WINDOW：避免 GUI 进程下弹出控制台窗口
                        c.creation_flags(0x0800_0000);
                    }
                });
                let transport = TokioChildProcess::new(cmd)
                    .map_err(|e| format!("failed to spawn MCP server process: {e}"))?;
                tokio::time::timeout(timeout, ().serve(transport))
                    .await
                    .map_err(|_| format!("MCP initialize timed out after {}ms", timeout.as_millis()))?
                    .map_err(|e| format!("MCP initialize failed: {e}"))?
            }
            McpTransport::Http => {
                let url = config
                    .url
                    .as_deref()
                    .filter(|u| !u.trim().is_empty())
                    .ok_or_else(|| "url not specified".to_string())?;
                let url = expand_env_vars(url);
                let mut http_config = StreamableHttpClientTransportConfig::with_uri(url);
                if !config.headers.is_empty() {
                    let mut header_map = HashMap::new();
                    for (key, value) in &config.headers {
                        let name = http::HeaderName::from_bytes(key.as_bytes())
                            .map_err(|e| format!("invalid header name '{key}': {e}"))?;
                        let value = http::HeaderValue::from_str(&expand_env_vars(value))
                            .map_err(|e| format!("invalid header value for '{key}': {e}"))?;
                        header_map.insert(name, value);
                    }
                    http_config = http_config.custom_headers(header_map);
                }
                let transport = StreamableHttpClientTransport::from_config(http_config);
                tokio::time::timeout(timeout, ().serve(transport))
                    .await
                    .map_err(|_| format!("MCP initialize timed out after {}ms", timeout.as_millis()))?
                    .map_err(|e| format!("MCP initialize failed: {e}"))?
            }
        };

        // tools/list（分页聚合）
        let discovered = match tokio::time::timeout(timeout, service.list_all_tools()).await {
            Ok(Ok(tools)) => tools,
            Ok(Err(e)) => {
                let _ = service; // drop → 取消连接
                return Err(format!("tools/list failed: {e}"));
            }
            Err(_) => {
                return Err(format!(
                    "tools/list timed out after {}ms",
                    timeout.as_millis()
                ));
            }
        };

        let mut mcp_tools = Vec::with_capacity(discovered.len());
        {
            let mut tools = self.tools.lock().await;
            tools.retain(|_, tool| tool.server_id != server_id);
            for tool in discovered {
                let mcp_tool = McpTool {
                    name: tool.name.to_string(),
                    description: tool
                        .description
                        .as_deref()
                        .unwrap_or_default()
                        .to_string(),
                    input_schema: Value::Object(tool.input_schema.as_ref().clone()),
                    server_id: server_id.to_string(),
                };
                let proxy_name = proxy_tool_name(&config.name, &mcp_tool.name);
                tools.insert(proxy_name, mcp_tool.clone());
                mcp_tools.push(mcp_tool);
            }
        }

        self.services
            .lock()
            .await
            .insert(server_id.to_string(), Arc::new(service));

        tracing::info!(
            server = %config.name,
            tools = mcp_tools.len(),
            transport = ?config.transport,
            "MCP server connected"
        );
        Ok(mcp_tools)
    }

    /// 兼容旧 API：启动 stdio MCP 服务器并发现工具
    pub async fn start_stdio(&self, server_id: &str) -> Result<Vec<McpTool>, String> {
        let config = self
            .get_config(server_id)
            .await
            .ok_or_else(|| "server not found".to_string())?;
        if config.transport != McpTransport::Stdio {
            return Err("not a stdio transport".to_string());
        }
        self.start_server(server_id).await
    }

    /// 列出所有已发现的 MCP 工具
    pub async fn list_tools(&self) -> Vec<McpTool> {
        self.tools.lock().await.values().cloned().collect()
    }

    /// resources/list across connected servers.
    ///
    /// rmcp 3.1.2 exposes `Peer::list_all_resources`. A server that does not
    /// implement resources (or times out) contributes nothing — never placeholder
    /// rows. Underlying errors are not interpolated (HTTP transports may echo
    /// Authorization headers).
    pub async fn list_resources(&self) -> Vec<McpResource> {
        let snapshot = self.connected_services().await;
        let mut out = Vec::new();
        for (server_id, service) in snapshot {
            let timeout_ms = self.timeout_ms_for(&server_id).await;
            match tokio::time::timeout(
                Duration::from_millis(timeout_ms),
                service.list_all_resources(),
            )
            .await
            {
                Ok(Ok(resources)) => {
                    for resource in resources {
                        out.push(McpResource {
                            server_id: server_id.clone(),
                            uri: resource.uri,
                            name: resource.name,
                            title: resource.title,
                            description: resource.description,
                            mime_type: resource.mime_type,
                            size: resource.size,
                        });
                    }
                }
                Ok(Err(_)) | Err(_) => {
                    tracing::warn!(server = %server_id, "MCP resources/list failed");
                }
            }
        }
        out
    }

    /// prompts/list across connected servers. Same honesty/timeout policy as
    /// [`Self::list_resources`].
    pub async fn list_prompts(&self) -> Vec<McpPrompt> {
        let snapshot = self.connected_services().await;
        let mut out = Vec::new();
        for (server_id, service) in snapshot {
            let timeout_ms = self.timeout_ms_for(&server_id).await;
            match tokio::time::timeout(Duration::from_millis(timeout_ms), service.list_all_prompts())
                .await
            {
                Ok(Ok(prompts)) => {
                    for prompt in prompts {
                        out.push(McpPrompt {
                            server_id: server_id.clone(),
                            name: prompt.name,
                            title: prompt.title,
                            description: prompt.description,
                            arguments: prompt
                                .arguments
                                .unwrap_or_default()
                                .into_iter()
                                .map(|arg| McpPromptArgument {
                                    name: arg.name,
                                    title: arg.title,
                                    description: arg.description,
                                    required: arg.required,
                                })
                                .collect(),
                        });
                    }
                }
                Ok(Err(_)) | Err(_) => {
                    tracing::warn!(server = %server_id, "MCP prompts/list failed");
                }
            }
        }
        out
    }

    /// resources/read (read-only). Error strings never include the underlying
    /// Display (may contain secrets from HTTP headers).
    pub async fn read_resource(&self, server_id: &str, uri: &str) -> Result<Value, String> {
        let service = self
            .services
            .lock()
            .await
            .get(server_id)
            .cloned()
            .ok_or_else(|| "server not started".to_string())?;
        let timeout_ms = self.timeout_ms_for(server_id).await;
        let params = ReadResourceRequestParams::new(uri.to_string());
        let result = tokio::time::timeout(
            Duration::from_millis(timeout_ms),
            service.read_resource(params),
        )
        .await
        .map_err(|_| mcp_op_error("resources/read"))?
        .map_err(|_| mcp_op_error("resources/read"))?;
        serde_json::to_value(&result).map_err(|_| mcp_op_error("resources/read"))
    }

    /// prompts/get (read-only). `arguments` must be a JSON object or null.
    pub async fn get_prompt(
        &self,
        server_id: &str,
        name: &str,
        arguments: Value,
    ) -> Result<Value, String> {
        let service = self
            .services
            .lock()
            .await
            .get(server_id)
            .cloned()
            .ok_or_else(|| "server not started".to_string())?;
        let timeout_ms = self.timeout_ms_for(server_id).await;
        let mut params = GetPromptRequestParams::new(name.to_string());
        match arguments {
            Value::Object(map) => params = params.with_arguments(map),
            Value::Null => {}
            _ => return Err("prompt arguments must be a JSON object".to_string()),
        }
        let result = tokio::time::timeout(
            Duration::from_millis(timeout_ms),
            service.get_prompt(params),
        )
        .await
        .map_err(|_| mcp_op_error("prompts/get"))?
        .map_err(|_| mcp_op_error("prompts/get"))?;
        serde_json::to_value(&result).map_err(|_| mcp_op_error("prompts/get"))
    }

    async fn connected_services(&self) -> Vec<(String, Arc<McpService>)> {
        self.services
            .lock()
            .await
            .iter()
            .map(|(id, service)| (id.clone(), service.clone()))
            .collect()
    }

    async fn timeout_ms_for(&self, server_id: &str) -> u64 {
        self.get_config(server_id)
            .await
            .map(|c| c.timeout_ms)
            .unwrap_or(DEFAULT_MCP_TIMEOUT_MS)
            .max(1_000)
    }

    /// 停止 MCP 服务器（保留配置，可再次启动）
    pub async fn stop_server(&self, id: &str) -> Result<(), String> {
        self.disconnect(id).await;
        Ok(())
    }

    /// 断开连接并清除该服务器的工具缓存；配置保留
    async fn disconnect(&self, id: &str) {
        let service = self.services.lock().await.remove(id);
        if let Some(service) = service {
            // Arc drop 后 RunningService 的 DropGuard 取消服务循环并回收子进程；
            // 若当前无并发调用持有引用，则显式 cancel 等待清理完成。
            match Arc::try_unwrap(service) {
                Ok(service) => {
                    let _ = service.cancel().await;
                }
                Err(shared) => drop(shared),
            }
        }
        self.tools
            .lock()
            .await
            .retain(|_, tool| tool.server_id != id);
    }

    /// 调用 MCP 工具并读取真实响应
    ///
    /// 返回完整的 CallToolResult JSON（content / structuredContent / isError）。
    pub async fn call_tool(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: Value,
    ) -> Result<Value, String> {
        let service = self
            .services
            .lock()
            .await
            .get(server_id)
            .cloned()
            .ok_or_else(|| "server not started".to_string())?;
        let timeout_ms = self
            .get_config(server_id)
            .await
            .map(|c| c.timeout_ms)
            .unwrap_or(DEFAULT_MCP_TIMEOUT_MS)
            .max(1_000);

        let mut params = CallToolRequestParams::new(tool_name.to_string());
        match arguments {
            Value::Object(map) => params = params.with_arguments(map),
            Value::Null => {}
            other => {
                let mut map = JsonObject::new();
                map.insert("value".to_string(), other);
                params = params.with_arguments(map);
            }
        }

        let result = tokio::time::timeout(
            Duration::from_millis(timeout_ms),
            service.call_tool(params),
        )
        .await
        .map_err(|_| format!("tools/call timed out after {timeout_ms}ms"))?
        .map_err(|e| format!("tools/call failed: {e}"))?;

        serde_json::to_value(&result).map_err(|e| e.to_string())
    }

    /// 把已连接服务器的工具以 McpProxyTool 注册进给定 ToolRegistry
    pub async fn register_proxy_tools(&self, registry: &mut ToolRegistry) {
        let connected: std::collections::HashSet<String> =
            self.services.lock().await.keys().cloned().collect();
        if connected.is_empty() {
            return;
        }
        let tools = self.tools.lock().await;
        for (proxy_name, tool) in tools.iter() {
            if !connected.contains(&tool.server_id) {
                continue;
            }
            registry.register(Arc::new(McpProxyTool {
                client: self.clone(),
                proxy_name: proxy_name.clone(),
                server_id: tool.server_id.clone(),
                tool_name: tool.name.clone(),
                description: {
                    let display = display_proxy_tool_name(proxy_name)
                        .unwrap_or_else(|| proxy_name.clone());
                    if tool.description.is_empty() {
                        display
                    } else {
                        format!("{display}: {}", tool.description)
                    }
                },
                parameters: tool.input_schema.clone(),
            }));
        }
    }
}

impl Default for McpClient {
    fn default() -> Self {
        Self::new()
    }
}

/// MCP 工具代理 — 实现 Tool trait，把 registry 调用转发给 MCP server
///
/// 命名对齐 Claude Code：`mcp__{server}__{tool}`；默认 Medium 风险走审批。
pub struct McpProxyTool {
    client: McpClient,
    proxy_name: String,
    server_id: String,
    tool_name: String,
    description: String,
    parameters: Value,
}

#[async_trait::async_trait]
impl Tool for McpProxyTool {
    fn name(&self) -> &str {
        &self.proxy_name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Medium
    }

    fn parameters_schema(&self) -> Value {
        if self.parameters.is_object() {
            self.parameters.clone()
        } else {
            serde_json::json!({ "type": "object", "properties": {} })
        }
    }

    async fn execute(&self, args: &Value, _ctx: &ToolContext) -> ToolResult {
        match self
            .client
            .call_tool(&self.server_id, &self.tool_name, args.clone())
            .await
        {
            Ok(output) => {
                let is_error = output
                    .get("isError")
                    .or_else(|| output.get("is_error"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let error = is_error.then(|| {
                    let text = extract_text_content(&output);
                    if text.is_empty() {
                        format!("MCP tool '{}' reported an error", self.tool_name)
                    } else {
                        text
                    }
                });
                ToolResult {
                    success: !is_error,
                    output,
                    error,
                }
            }
            Err(e) => ToolResult {
                success: false,
                output: Value::Null,
                error: Some(e),
            },
        }
    }
}

/// 拼接 registry 中的代理工具名：`mcp__{server}__{tool}`（对齐 Claude Code）。
///
/// 段内非 `[A-Za-z0-9_-]` 字符替换为 `-`，保证符合各 provider 的
/// tool name 约束；原始工具名单独保存用于实际 tools/call。
pub fn proxy_tool_name(server_name: &str, tool_name: &str) -> String {
    format!(
        "mcp__{}__{}",
        sanitize_name_segment(server_name),
        sanitize_name_segment(tool_name)
    )
}

/// Human-readable MCP proxy name: `mcp__server__tool` → `server / tool`.
pub fn display_proxy_tool_name(proxy_name: &str) -> Option<String> {
    let rest = proxy_name.strip_prefix("mcp__")?;
    let (server, tool) = match rest.split_once("__") {
        Some((server, tool)) if !server.is_empty() => {
            (server, if tool.is_empty() { "?" } else { tool })
        }
        _ => ("?", rest),
    };
    Some(format!("{server} / {tool}"))
}

/// MCP 代理工具名 → 服务器级通配授权 key（精修 §5.1）：
/// `mcp__{server}__{tool}` → `mcp__{server}__*`。
///
/// 非 MCP 代理名（或本身已是通配名）返回 None；只有用户显式选择
/// 「允许整个服务器」时才应以该 key 写 PermissionGate grant。
pub fn mcp_server_wildcard(proxy_name: &str) -> Option<String> {
    let rest = proxy_name.strip_prefix("mcp__")?;
    let (server, tool) = rest.split_once("__")?;
    if server.is_empty() || tool.is_empty() || tool == "*" {
        return None;
    }
    Some(format!("mcp__{server}__*"))
}

/// Do not interpolate rmcp/reqwest Display: HTTP transports may echo
/// Authorization / API keys. Callers log server id separately.
fn mcp_op_error(op: &str) -> String {
    format!("{op} failed")
}

fn sanitize_name_segment(segment: &str) -> String {
    let cleaned: String = segment
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "unnamed".to_string()
    } else {
        cleaned
    }
}

/// 展开 `${VAR}` 与 `${VAR:-default}`（对齐 Claude Code .mcp.json 契约；
/// 未定义且无默认值时保留原文）
pub fn expand_env_vars(input: &str) -> String {
    static PATTERN: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        regex::Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)(?::-([^}]*))?\}")
            .expect("env var pattern must compile")
    });
    pattern
        .replace_all(input, |caps: &regex::Captures<'_>| {
            let var = &caps[1];
            match std::env::var(var) {
                Ok(value) => value,
                Err(_) => match caps.get(2) {
                    Some(default) => default.as_str().to_string(),
                    None => caps[0].to_string(),
                },
            }
        })
        .into_owned()
}

/// 解析 Claude Desktop / Cursor 风格的 MCP 导入 JSON。
///
/// 支持：
/// - `{ "mcpServers": { "<name>": { command, args, env } | { url } } }`
/// - 单个本应用 `McpServerConfig` 对象
///
/// 失败信息不包含 env / headers 的值。
pub fn parse_mcp_import_document(raw: &Value) -> Result<Vec<McpServerConfig>, String> {
    if let Some(map) = raw
        .get("mcpServers")
        .and_then(Value::as_object)
    {
        if map.is_empty() {
            return Err("invalid MCP configuration".to_string());
        }
        let mut servers = Vec::with_capacity(map.len());
        for (name, spec) in map {
            servers.push(imported_entry_to_config(name, spec)?);
        }
        return Ok(servers);
    }
    if raw.is_object() {
        return Ok(vec![imported_entry_to_config(
            raw.get("name").and_then(Value::as_str).unwrap_or("imported"),
            raw,
        )?]);
    }
    Err("invalid MCP configuration".to_string())
}

fn imported_entry_to_config(name: &str, spec: &Value) -> Result<McpServerConfig, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("server name must not be empty".to_string());
    }
    let obj = spec
        .as_object()
        .ok_or_else(|| format!("server '{name}' has an invalid configuration"))?;

    let url = string_field(obj, "url");
    let command = string_field(obj, "command");
    let transport_kind = obj
        .get("transport")
        .and_then(|t| t.get("kind"))
        .and_then(Value::as_str)
        .or_else(|| obj.get("type").and_then(Value::as_str))
        .unwrap_or("");

    let transport = if transport_kind.eq_ignore_ascii_case("http")
        || transport_kind.eq_ignore_ascii_case("streamable-http")
        || transport_kind.eq_ignore_ascii_case("sse")
        || url.is_some()
    {
        McpTransport::Http
    } else {
        McpTransport::Stdio
    };

    if transport == McpTransport::Stdio && command.as_deref().unwrap_or("").is_empty() {
        return Err(format!("server '{name}' is missing a command"));
    }
    if transport == McpTransport::Http && url.as_deref().unwrap_or("").is_empty() {
        return Err(format!("server '{name}' is missing a URL"));
    }

    let args = match obj.get("args") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect(),
        Some(Value::String(s)) => s.split_whitespace().map(ToOwned::to_owned).collect(),
        _ => Vec::new(),
    };

    Ok(McpServerConfig {
        id: format!("mcp-{}", uuid::Uuid::now_v7()),
        name: name.to_string(),
        transport,
        command,
        args,
        env: string_map_field(obj, "env"),
        url,
        headers: string_map_field(obj, "headers"),
        enabled: true,
        timeout_ms: obj
            .get("timeout_ms")
            .or_else(|| obj.get("timeoutMs"))
            .and_then(Value::as_u64)
            .filter(|v| *v > 0)
            .unwrap_or(DEFAULT_MCP_TIMEOUT_MS),
    })
}

/// 解析 `.mcp.json` 文本（项目级 `{workspace}/.mcp.json` / 用户级
/// `~/.Monolith/mcp.json`，精修 §5.3 第 8 条）→ 服务器配置列表。
///
/// 形状同 Claude Code：`{"mcpServers": {"<name>": {...}}}`；条目支持
/// stdio（`command`/`args`/`env`）与 http（`type:"http"|"streamable-http"`
/// + `url` + 可选 `headers`）。字段值应用 [`expand_env_vars`] 的
/// `${VAR}` / `${VAR:-default}` 展开。空 `mcpServers` 映射返回空列表。
pub fn parse_mcp_json_text(raw: &str) -> Result<Vec<McpServerConfig>, String> {
    let value: Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid JSON: {e}"))?;
    if value
        .get("mcpServers")
        .and_then(Value::as_object)
        .is_some_and(|map| map.is_empty())
    {
        return Ok(Vec::new());
    }
    let mut servers = parse_mcp_import_document(&value)?;
    for server in &mut servers {
        expand_config_env_vars(server);
    }
    Ok(servers)
}

/// 就地展开配置各字段中的 `${VAR}` / `${VAR:-default}`（.mcp.json 导入用；
/// 未定义且无默认值时保留原文，连接时 `start_server` 还会再展开一次）
fn expand_config_env_vars(config: &mut McpServerConfig) {
    if let Some(command) = &config.command {
        config.command = Some(expand_env_vars(command));
    }
    for arg in &mut config.args {
        *arg = expand_env_vars(arg);
    }
    for value in config.env.values_mut() {
        *value = expand_env_vars(value);
    }
    if let Some(url) = &config.url {
        config.url = Some(expand_env_vars(url));
    }
    for value in config.headers.values_mut() {
        *value = expand_env_vars(value);
    }
}

fn string_field(obj: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn string_map_field(obj: &serde_json::Map<String, Value>, key: &str) -> HashMap<String, String> {
    obj.get(key)
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_str().map(|value| (k.clone(), value.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// 从 CallToolResult JSON 中抽取 text content 拼接为纯文本（用于错误摘要）
fn extract_text_content(result: &Value) -> String {
    const MAX_LEN: usize = 500;
    let mut text = String::new();
    if let Some(blocks) = result.get("content").and_then(Value::as_array) {
        for block in blocks {
            if let Some(t) = block.get("text").and_then(Value::as_str) {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(t);
                if text.len() >= MAX_LEN {
                    break;
                }
            }
        }
    }
    if text.len() > MAX_LEN {
        let mut end = MAX_LEN;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("…");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_tool_name_matches_claude_code_convention() {
        assert_eq!(proxy_tool_name("github", "get_issue"), "mcp__github__get_issue");
        assert_eq!(
            proxy_tool_name("my server", "read/file"),
            "mcp__my-server__read-file"
        );
        assert_eq!(proxy_tool_name("", ""), "mcp__unnamed__unnamed");
    }

    #[test]
    fn display_proxy_tool_name_uses_server_slash_tool() {
        assert_eq!(
            display_proxy_tool_name("mcp__github__get_issue").as_deref(),
            Some("github / get_issue")
        );
        assert_eq!(
            display_proxy_tool_name("mcp__my-server__read-file").as_deref(),
            Some("my-server / read-file")
        );
        assert_eq!(display_proxy_tool_name("file.write"), None);
    }

    #[test]
    fn mcp_server_wildcard_maps_proxy_names_only() {
        assert_eq!(
            mcp_server_wildcard("mcp__github__get_issue").as_deref(),
            Some("mcp__github__*")
        );
        // 非 MCP 代理名 / 残缺名 / 已是通配名 → None
        assert_eq!(mcp_server_wildcard("file.write"), None);
        assert_eq!(mcp_server_wildcard("mcp__github"), None);
        assert_eq!(mcp_server_wildcard("mcp__github__*"), None);
    }

    #[tokio::test]
    async fn list_resources_and_prompts_are_empty_without_servers() {
        let client = McpClient::new();
        assert!(client.list_resources().await.is_empty());
        assert!(client.list_prompts().await.is_empty());
        let err = client
            .read_resource("missing", "file:///x")
            .await
            .unwrap_err();
        assert_eq!(err, "server not started");
        assert!(!err.to_lowercase().contains("authorization"));
        let err = client
            .get_prompt("missing", "demo", serde_json::Value::Null)
            .await
            .unwrap_err();
        assert_eq!(err, "server not started");
    }

    #[test]
    fn expand_env_vars_handles_defaults() {
        std::env::set_var("MONOLITH_MCP_TEST_VAR", "value1");
        assert_eq!(expand_env_vars("${MONOLITH_MCP_TEST_VAR}"), "value1");
        assert_eq!(
            expand_env_vars("${MONOLITH_MCP_TEST_UNSET:-fallback}"),
            "fallback"
        );
        // 未定义且无默认值：保留原文
        assert_eq!(
            expand_env_vars("${MONOLITH_MCP_TEST_UNSET}"),
            "${MONOLITH_MCP_TEST_UNSET}"
        );
        std::env::remove_var("MONOLITH_MCP_TEST_VAR");
    }

    #[test]
    fn extract_text_content_joins_text_blocks() {
        let result = serde_json::json!({
            "content": [
                { "type": "text", "text": "line one" },
                { "type": "text", "text": "line two" }
            ],
            "isError": true
        });
        assert_eq!(extract_text_content(&result), "line one\nline two");
    }

    #[test]
    fn parse_mcp_import_reads_claude_and_cursor_maps() {
        let raw = serde_json::json!({
            "mcpServers": {
                "filesystem": {
                    "command": "npx",
                    "args": ["-y", "@modelcontextprotocol/server-filesystem", "."]
                },
                "remote": {
                    "url": "https://example.com/mcp",
                    "headers": { "Authorization": "secret-token" }
                }
            }
        });
        let servers = parse_mcp_import_document(&raw).unwrap();
        assert_eq!(servers.len(), 2);
        let fs = servers.iter().find(|s| s.name == "filesystem").unwrap();
        assert_eq!(fs.transport, McpTransport::Stdio);
        assert_eq!(fs.command.as_deref(), Some("npx"));
        let remote = servers.iter().find(|s| s.name == "remote").unwrap();
        assert_eq!(remote.transport, McpTransport::Http);
        assert_eq!(remote.url.as_deref(), Some("https://example.com/mcp"));
        assert_eq!(
            remote.headers.get("Authorization").map(String::as_str),
            Some("secret-token")
        );
    }

    #[test]
    fn parse_mcp_import_rejects_empty_command_without_leaking_env() {
        let raw = serde_json::json!({
            "mcpServers": {
                "broken": {
                    "env": { "GITHUB_TOKEN": "should-not-appear" }
                }
            }
        });
        let err = parse_mcp_import_document(&raw).unwrap_err();
        assert!(err.contains("broken"));
        assert!(!err.contains("should-not-appear"));
        assert!(!err.contains("GITHUB_TOKEN"));
    }

    /// 精修 §5.3 第 8 条：.mcp.json 文本 → 配置列表，覆盖 stdio / http
    /// （`streamable-http` 别名）两形态与 `${VAR}` / `${VAR:-default}` 展开。
    #[test]
    fn parse_mcp_json_text_reads_both_transports_and_expands_vars() {
        std::env::set_var("MONOLITH_MCP_JSON_TEST_TOKEN", "tok-123");
        let raw = r#"{
            "mcpServers": {
                "local-fs": {
                    "command": "npx",
                    "args": ["-y", "@scope/server-${MONOLITH_MCP_JSON_TEST_UNSET:-filesystem}"],
                    "env": { "TOKEN": "${MONOLITH_MCP_JSON_TEST_TOKEN}" }
                },
                "remote": {
                    "type": "streamable-http",
                    "url": "https://example.com/${MONOLITH_MCP_JSON_TEST_UNSET:-mcp}",
                    "headers": { "Authorization": "Bearer ${MONOLITH_MCP_JSON_TEST_TOKEN}" }
                }
            }
        }"#;
        let servers = parse_mcp_json_text(raw).unwrap();
        assert_eq!(servers.len(), 2);

        let local = servers.iter().find(|s| s.name == "local-fs").unwrap();
        assert_eq!(local.transport, McpTransport::Stdio);
        assert_eq!(local.command.as_deref(), Some("npx"));
        assert_eq!(local.args[1], "@scope/server-filesystem");
        assert_eq!(local.env.get("TOKEN").map(String::as_str), Some("tok-123"));

        let remote = servers.iter().find(|s| s.name == "remote").unwrap();
        assert_eq!(remote.transport, McpTransport::Http);
        assert_eq!(remote.url.as_deref(), Some("https://example.com/mcp"));
        assert_eq!(
            remote.headers.get("Authorization").map(String::as_str),
            Some("Bearer tok-123")
        );
        std::env::remove_var("MONOLITH_MCP_JSON_TEST_TOKEN");

        // 空 mcpServers 映射：合法文件、零服务器
        assert!(parse_mcp_json_text(r#"{ "mcpServers": {} }"#).unwrap().is_empty());
        // 非 JSON 文本报错
        assert!(parse_mcp_json_text("not json").is_err());
    }
}
