//! OpenAI-compatible Provider Adapter
//!
//! 支持 /v1/responses 和 /v1/chat/completions

mod chat_completions;
mod responses;
mod tool_names;
mod tool_wire;
use tool_names::ToolNames;

use async_trait::async_trait;
use monolith_protocol::model::{ModelEvent, ModelRequest};
use monolith_provider::{ProviderAdapter, ProviderResult};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::Client;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub struct OpenAiAdapter {
    client: Client,
    base_url: String,
    timeout: Duration,
    max_retries: u32,
    gateway_chat_only: bool,
}

impl OpenAiAdapter {
    pub fn new(base_url: &str, timeout_ms: u32, max_retries: u32) -> Self {
        Self::new_with_headers(base_url, timeout_ms, max_retries, None)
    }

    pub fn new_with_headers(
        base_url: &str,
        timeout_ms: u32,
        max_retries: u32,
        default_headers_json: Option<&str>,
    ) -> Self {
        // 超时语义：连接超时 + 读空闲超时（含首 Token 等待、流内静默），
        // 不设整请求总超时——流式响应的总时长由内容长度决定，
        // 总超时会把长回答在中途截杀（历史缺陷：2×timeout 总上限）。
        // 建立阶段（连接+响应头）与非流式调用由上层 stream()/complete()
        // 的 tokio timeout 兜底；读空闲超时加固定余量，避免与外层
        // timeout 竞速导致 Timeout 被误分类为 Network。
        let timeout = Duration::from_millis(timeout_ms.max(1) as u64);
        let builder = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(timeout)
            .read_timeout(timeout + Duration::from_millis(250));
        // Unit tests use a loopback mock server. The desktop process may have
        // a global HTTP proxy, so keep the test transport deterministic while
        // preserving proxy behavior in production builds.
        #[cfg(test)]
        let builder = builder.no_proxy();
        let client = builder
            .default_headers(parse_default_headers(default_headers_json))
            .build()
            .expect("failed to build HTTP client");

        Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            timeout: Duration::from_millis(timeout_ms as u64),
            max_retries,
            gateway_chat_only: false,
        }
    }

    /// The dedicated IndusRouter route supports Chat Completions. Do not let
    /// a legacy saved Responses mode/path select a different wire format.
    pub fn with_gateway_chat_completions(mut self, enabled: bool) -> Self {
        self.gateway_chat_only = enabled;
        if enabled {
            if let Some(base) = self.base_url.strip_suffix("/responses") {
                self.base_url = base.to_string();
            }
        }
        self
    }

    fn wire_request<'a>(&self, names: &ToolNames, request: &'a ModelRequest) -> std::borrow::Cow<'a, ModelRequest> {
        let mut wire = names.encode(request);
        if self.gateway_chat_only {
            let extra = &mut wire.to_mut().extra_params;
            if !extra.is_object() {
                *extra = serde_json::json!({});
            }
            let extra = extra.as_object_mut().expect("extra_params ensured object");
            extra.insert("endpoint_mode".into(), serde_json::json!("chat_completions"));
            extra.remove("endpoint_path");
            // A previously saved Responses-style forced function is not valid
            // Chat Completions tool_choice. Normalize without changing selection.
            if let Some(choice) = extra.get_mut("request_overrides").and_then(|v| v.get_mut("tool_choice")) {
                if choice.get("type").and_then(|v| v.as_str()) == Some("function") && choice.get("function").is_none() {
                    if let Some(name) = choice.get("name").and_then(|v| v.as_str()) {
                        *choice = serde_json::json!({"type":"function","function":{"name":name}});
                    }
                }
            }
        }
        wire
    }
}

fn parse_default_headers(raw: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let Some(raw) = raw else {
        return headers;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return headers;
    };
    let Some(object) = value.as_object() else {
        return headers;
    };
    for (name, value) in object.iter().take(32) {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "authorization" | "x-api-key" | "content-type" | "content-length" | "host"
        ) {
            continue;
        }
        let Some(value) = value.as_str() else {
            continue;
        };
        let Ok(name) = HeaderName::from_bytes(lower.as_bytes()) else {
            continue;
        };
        let Ok(value) = HeaderValue::from_str(value) else {
            continue;
        };
        headers.insert(name, value);
    }
    headers
}

/// Model 级自定义请求头（来自 `extra_params["request_headers"]`）。
/// 规则与 `parse_default_headers` 一致：数量上限 32、只取字符串值、
/// 过滤认证/协议强制头，头名转小写校验。认证头由上层显式设置，
/// 模型头中的 Authorization 等会被过滤。
pub(crate) fn parse_request_headers(raw: &serde_json::Value) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let Some(object) = raw.as_object() else {
        return headers;
    };
    for (name, value) in object.iter().take(32) {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "authorization" | "x-api-key" | "content-type" | "content-length" | "host"
        ) {
            continue;
        }
        let Some(value) = value.as_str() else {
            continue;
        };
        let Ok(name) = HeaderName::from_bytes(lower.as_bytes()) else {
            continue;
        };
        let Ok(value) = HeaderValue::from_str(value) else {
            continue;
        };
        headers.insert(name, value);
    }
    headers
}

/// D 重试判定（两协议一致）：网络、429/408（RateLimit）、超时与可恢复 5xx。
/// 可恢复 5xx = 500/502/503/504 与 520+（网关瞬时错误，含 Anthropic 529 overloaded）；
/// 501/505 等实现性错误重试无意义，不重试。
fn is_retryable(error: &monolith_provider::ProviderError) -> bool {
    use monolith_provider::ProviderError as E;
    match error {
        E::Network(_) | E::RateLimit { .. } | E::Timeout(_) => true,
        E::Server { status, .. } => matches!(*status, 500 | 502..=504) || *status >= 520,
        _ => false,
    }
}

fn retry_delay(attempt: u32) -> Duration {
    Duration::from_millis(250u64.saturating_mul(2u64.saturating_pow(attempt.min(4))))
}

/// 重试延迟：优先采纳服务端 Retry-After 提示（封顶），否则指数退避。
fn retry_delay_for(error: &monolith_provider::ProviderError, attempt: u32) -> Duration {
    error
        .retry_after_hint_ms()
        .map(Duration::from_millis)
        .unwrap_or_else(|| retry_delay(attempt))
}

/// A Base URL + endpoint 路径拼接。
///
/// 用户可能填：裸域名、带尾斜杠、已含 /v1（UI 预填与 OpenAI SDK 惯例）、
/// 已含完整接口路径（从参考应用整条复制，实测最高频误配形态）、
/// 第三方网关子路径；默认路径自带 /v1 前缀。规则（比较大小写不敏感，
/// 输出保留用户原始写法）：
/// 1. 自定义路径为绝对 URL 时直接使用（逃生门）；
/// 2. 尾斜杠全部剥除、相对路径补足前导斜杠，保证恰好一个斜杠；
/// 3. base 已以完整 endpoint 路径（或其去掉 /v1 前缀的操作段，如
///    `/chat/completions`、`/messages`）结尾 → 直接使用，不再拼接
///    （实测把 `…/v1/messages` 再拼一次 → 404 NOT_FOUND）；
/// 4. base 以版本段 `/v1` 结尾且路径以 `/v1/` 开头时去掉路径侧的 /v1，
///    避免经典 `/v1/v1/...` 404（与 remote_models_endpoints 的规则一致）。
pub(crate) fn endpoint_url(base_url: &str, request: &ModelRequest, default_path: &str) -> String {
    let path = request
        .extra_params
        .get("endpoint_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(default_path);
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    let base = base_url.trim().trim_end_matches('/');
    let path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    let base_lower = base.to_ascii_lowercase();
    let path_lower = path.to_ascii_lowercase();
    // base 已含完整路径（或操作段，兼容 /v4/ 等非 v1 版本段网关）
    let operation_suffix = path_lower.strip_prefix("/v1").unwrap_or(&path_lower);
    if base_lower.ends_with(&path_lower)
        || (operation_suffix.len() > 1 && base_lower.ends_with(operation_suffix))
    {
        return base.to_string();
    }
    let path = if base_lower.ends_with("/v1") && path_lower.starts_with("/v1/") {
        path["/v1".len()..].to_string()
    } else {
        path
    };
    format!("{base}{path}")
}

pub(crate) fn apply_overrides(body: &mut serde_json::Value, request: &ModelRequest) {
    if let Some(overrides) = request.extra_params.get("request_overrides") {
        if let (Some(target), Some(source)) = (body.as_object_mut(), overrides.as_object()) {
            for (key, value) in source {
                if !matches!(key.as_str(), "model" | "messages" | "input" | "stream" | "tools") {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
    }
}

#[async_trait]
impl ProviderAdapter for OpenAiAdapter {
    fn protocol(&self) -> &'static str {
        "openai"
    }

    async fn stream(
        &self,
        request: &ModelRequest,
        api_key: &str,
        cancel: CancellationToken,
    ) -> ProviderResult<mpsc::Receiver<ModelEvent>> {
        let tool_names = ToolNames::new(request);
        let wire_request = self.wire_request(&tool_names, request);
        let endpoint = wire_request
            .extra_params
            .get("endpoint_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("chat_completions");

        for attempt in 0..=self.max_retries {
            let result = tokio::time::timeout(self.timeout, async {
                match endpoint {
                    "responses" => {
                        self::responses::stream(
                            &self.client,
                            &self.base_url,
                            &wire_request,
                            api_key,
                            cancel.clone(),
                        )
                        .await
                    }
                    _ => {
                        self::chat_completions::stream(
                            &self.client,
                            &self.base_url,
                            &wire_request,
                            api_key,
                            cancel.clone(),
                        )
                        .await
                    }
                }
            })
            .await
            .unwrap_or_else(|_| {
                Err(monolith_provider::ProviderError::Timeout(
                    self.timeout.as_millis() as u64,
                ))
            });
            match result {
                Ok(receiver) => return Ok(tool_names.decode_stream(receiver)),
                Err(error) if attempt < self.max_retries && is_retryable(&error) => {
                    tokio::time::sleep(retry_delay_for(&error, attempt)).await;
                }
                Err(error) => return Err(error),
            }
        }
        unreachable!("retry loop always returns");
    }

    async fn complete(&self, request: &ModelRequest, api_key: &str) -> ProviderResult<ModelEvent> {
        let tool_names = ToolNames::new(request);
        let mut req = self.wire_request(&tool_names, request).into_owned();
        req.stream = false;

        let endpoint = req
            .extra_params
            .get("endpoint_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("chat_completions");

        for attempt in 0..=self.max_retries {
            let result = tokio::time::timeout(self.timeout, async {
                match endpoint {
                    "responses" => {
                        self::responses::complete(&self.client, &self.base_url, &req, api_key).await
                    }
                    _ => {
                        self::chat_completions::complete(
                            &self.client,
                            &self.base_url,
                            &req,
                            api_key,
                        )
                        .await
                    }
                }
            })
            .await
            .unwrap_or_else(|_| {
                Err(monolith_provider::ProviderError::Timeout(
                    self.timeout.as_millis() as u64,
                ))
            });
            match result {
                Ok(event) => return Ok(event),
                Err(error) if attempt < self.max_retries && is_retryable(&error) => {
                    tokio::time::sleep(retry_delay_for(&error, attempt)).await;
                }
                Err(error) => return Err(error),
            }
        }
        unreachable!("retry loop always returns");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monolith_protocol::model::{ContentPart, MessageRole, ModelMessage, ModelRequest};
    use monolith_provider::ProviderAdapter;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn mock_lock() -> &'static tokio::sync::Mutex<()> {
        static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
        LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
    }

    async fn mock_response(status: u16, body: &'static str) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 8192];
            let size = socket.read(&mut request).await.unwrap();
            assert!(String::from_utf8_lossy(&request[..size]).contains("/v1/chat/completions"));
            let response = format!(
                "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                status,
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        format!("http://{}", address)
    }

    fn request() -> ModelRequest {
        ModelRequest {
            model_key: "mock-model".to_string(),
            messages: vec![ModelMessage {
                role: MessageRole::User,
                parts: vec![ContentPart::Text {
                    text: "hello".to_string(),
                }],
            }],
            stream: false,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn stream_sends_valid_tool_name_and_decodes_split_tool_call() {
        let _guard = mock_lock().lock().await;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            // Read the entire HTTP body rather than assuming one TCP read.
            let mut received = Vec::new();
            let (body_start, body_len) = loop {
                let mut buffer = [0u8; 4096];
                let len = socket.read(&mut buffer).await.unwrap();
                assert!(len > 0);
                received.extend_from_slice(&buffer[..len]);
                if let Some(end) = received.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&received[..end]);
                    let length = headers.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap())
                    }).unwrap();
                    if received.len() >= end + 4 + length {
                        break (end + 4, length);
                    }
                }
            };
            assert!(String::from_utf8_lossy(&received[..body_start]).starts_with("POST /v1/chat/completions "));
            let body: serde_json::Value = serde_json::from_slice(&received[body_start..body_start + body_len]).unwrap();
            assert_eq!(body["tools"][0]["type"], "function");
            assert_eq!(body["tools"][0]["function"]["name"], "file_read");
            // Ensure the same alias is used in persisted assistant history.
            assert_eq!(body["messages"][1]["tool_calls"][0]["function"]["name"], "file_read");
            assert_eq!(body["messages"][1]["tool_calls"][0]["id"], "previous");
            assert_eq!(body["messages"][2]["tool_call_id"], "previous");
            let events = [
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"new_call","function":{"name":"file_","arguments":"{\"path\":"}}]},"finish_reason":null}]}"#,
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"read","arguments":"\"hello.txt\"}"}}]},"finish_reason":null}]}"#,
                r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            ];
            let mut response = events.iter().map(|event| format!("data: {event}\n\n")).collect::<String>();
            response.push_str("data: [DONE]\n\n");
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).as_bytes()).await.unwrap();
        });
        let mut request = request();
        request.tools.push(monolith_protocol::model::ToolDefinition {
            name: "file.read".into(), description: "Read a file".into(),
            parameters: serde_json::json!({"type":"object"}),
        });
        request.messages.push(ModelMessage { role: MessageRole::Assistant, parts: vec![
            ContentPart::ToolCall { id: "previous".into(), name: "file.read".into(), arguments: serde_json::json!({}) }
        ] });
        request.messages.push(ModelMessage { role: MessageRole::Tool, parts: vec![
            ContentPart::ToolResult { tool_call_id: "previous".into(), content: "ok".into(), is_error: false }
        ] });
        // Simulate old persisted endpoint settings on a dedicated gateway.
        request.extra_params = serde_json::json!({
            "endpoint_mode": "responses",
            "endpoint_path": "/v1/responses",
        });
        let adapter = OpenAiAdapter::new(&format!("http://{address}/v1/responses"), 2_000, 0)
            .with_gateway_chat_completions(true);
        let mut receiver = adapter.stream(&request, "test-key", CancellationToken::new()).await.unwrap();
        let mut calls = Vec::new();
        while let Some(event) = receiver.recv().await {
            match event {
                ModelEvent::ToolCallComplete { tool_call_id, name, arguments } => calls.push((tool_call_id, name, arguments)),
                ModelEvent::Error { error } => panic!("unexpected error: {error:?}"),
                ModelEvent::Finish { .. } => break,
                _ => {}
            }
        }
        server.await.unwrap();
        assert_eq!(calls, vec![("new_call".to_string(), "file.read".to_string(), serde_json::json!({"path":"hello.txt"}))]);
    }

    #[tokio::test]
    async fn gateway_rejection_reports_verified_wire_format() {
        let _guard = mock_lock().lock().await;
        let base = mock_response(400, r#"{"error":{"message":"Every tool needs type function"}}"#).await;
        let mut req = request();
        req.tools.push(monolith_protocol::model::ToolDefinition {
            name: "file.read".into(), description: "Read".into(),
            parameters: serde_json::json!({"type":"object"}),
        });
        let adapter = OpenAiAdapter::new(&base, 2_000, 0).with_gateway_chat_completions(true);
        let error = adapter.stream(&req, "test-key", CancellationToken::new()).await.unwrap_err().to_string();
        assert!(error.contains("[tool-wire-v2]"));
        assert!(error.contains("chat_completions"));
        assert!(error.contains("1 validated function definitions"));
    }

    /// D 重试分类：只有网络、429/408（RateLimit）、可恢复 5xx、超时可重试；
    /// 认证（401/403）、参数/协议错误（4xx/Parse）、取消一律不重试。
    #[test]
    fn retry_classification_covers_only_recoverable_errors() {
        use monolith_provider::ProviderError as E;
        assert!(is_retryable(&E::Network("connection reset".into())));
        assert!(is_retryable(&E::RateLimit {
            retry_after_ms: None,
            message: "429: slow down".into()
        }));
        assert!(is_retryable(&E::Server {
            status: 503,
            message: "busy".into()
        }));
        assert!(is_retryable(&E::Server {
            status: 529,
            message: "overloaded".into()
        }));
        // 501 Not Implemented 不可恢复，不重试
        assert!(!is_retryable(&E::Server {
            status: 501,
            message: "not implemented".into()
        }));
        assert!(is_retryable(&E::Timeout(1_000)));
        assert!(!is_retryable(&E::Auth("401 unauthorized".into())));
        assert!(!is_retryable(&E::Client {
            status: 400,
            message: "bad request".into()
        }));
        assert!(!is_retryable(&E::Parse("bad json".into())));
        assert!(!is_retryable(&E::Cancelled));
    }

    #[test]
    fn default_headers_and_endpoint_path_are_protected_and_deterministic() {
        let headers = parse_default_headers(Some(
            r#"{"Authorization":"Bearer leaked","X-Trace":"trace-1","Content-Type":"text/plain"}"#,
        ));
        assert_eq!(
            headers.get("x-trace").and_then(|v| v.to_str().ok()),
            Some("trace-1")
        );
        assert!(headers.get("authorization").is_none());
        assert!(headers.get("content-type").is_none());

        let mut custom = request();
        custom.extra_params = serde_json::json!({"endpoint_path":"/custom/responses"});
        assert_eq!(
            endpoint_url("https://example.test/v1", &custom, "/v1/chat/completions"),
            "https://example.test/v1/custom/responses"
        );
    }

    /// A Base URL 与 endpoint 路径拼接：用户可能填带尾斜杠、已含 /v1、
    /// 或第三方网关子路径的 Base URL；默认路径自带 /v1 前缀时必须去重，
    /// 不得出现 /v1/v1 或双斜杠（cursor-byok 生态的经典 404 根因）。
    #[test]
    fn endpoint_url_joins_all_base_url_shapes_without_v1_duplication() {
        let plain = request();
        for (base, expected) in [
            // 裸域名（DeepSeek 文档形态）
            (
                "https://api.deepseek.com",
                "https://api.deepseek.com/v1/chat/completions",
            ),
            // 已含 /v1（OpenAI SDK 与本产品 UI 预填形态）→ 不得重复 /v1
            (
                "https://api.deepseek.com/v1",
                "https://api.deepseek.com/v1/chat/completions",
            ),
            // /v1 + 尾斜杠
            (
                "https://api.openai.com/v1/",
                "https://api.openai.com/v1/chat/completions",
            ),
            // 多重尾斜杠
            (
                "https://api.openai.com//",
                "https://api.openai.com/v1/chat/completions",
            ),
            // 网关子路径 + /v1
            (
                "https://gw.example.test/openrouter/v1",
                "https://gw.example.test/openrouter/v1/chat/completions",
            ),
            // 网关子路径不带 /v1 → 保留默认 /v1 前缀
            (
                "https://gw.example.test/openai",
                "https://gw.example.test/openai/v1/chat/completions",
            ),
            // 域名以 v1 结尾但不是路径段 → 不得误去重
            (
                "https://apiv1.example.test",
                "https://apiv1.example.test/v1/chat/completions",
            ),
            // 用户把完整接口地址贴进 Base URL → 直接使用不再拼接
            (
                "https://gw.example.test/v1/chat/completions",
                "https://gw.example.test/v1/chat/completions",
            ),
            (
                "https://gw.example.test/v1/chat/completions/",
                "https://gw.example.test/v1/chat/completions",
            ),
            // 大小写不规范也不得重复拼接
            (
                "https://gw.example.test/V1/Chat/Completions",
                "https://gw.example.test/V1/Chat/Completions",
            ),
        ] {
            assert_eq!(
                endpoint_url(base, &plain, "/v1/chat/completions"),
                expected,
                "base_url = {base}"
            );
        }

        // 自定义相对路径（不带 / 前缀）也要拼出单斜杠
        let mut custom = request();
        custom.extra_params = serde_json::json!({"endpoint_path":"api/chat"});
        assert_eq!(
            endpoint_url("https://gw.example.test/", &custom, "/v1/chat/completions"),
            "https://gw.example.test/api/chat"
        );
        // 自定义路径同样适用 /v1 去重
        let mut custom_v1 = request();
        custom_v1.extra_params = serde_json::json!({"endpoint_path":"/v1/custom/chat"});
        assert_eq!(
            endpoint_url("https://gw.example.test/v1", &custom_v1, "/v1/chat/completions"),
            "https://gw.example.test/v1/custom/chat"
        );
        // 空白自定义路径回退默认
        let mut blank = request();
        blank.extra_params = serde_json::json!({"endpoint_path":"   "});
        assert_eq!(
            endpoint_url("https://api.openai.com/v1", &blank, "/v1/chat/completions"),
            "https://api.openai.com/v1/chat/completions"
        );
        // 绝对 URL 逃生门：完全绕过拼接
        let mut absolute = request();
        absolute.extra_params =
            serde_json::json!({"endpoint_path":"https://alt.example.test/v1/v1/keep"});
        assert_eq!(
            endpoint_url("https://api.openai.com/v1", &absolute, "/v1/chat/completions"),
            "https://alt.example.test/v1/v1/keep"
        );
    }

    /// D chat_completions 流式路径的可重试错误（503→200）必须真的按
    /// max_retries 重试；历史缺陷：stream() 先 spawn 后请求，重试循环
    /// 永不生效，503 被直接塞进事件流。
    #[tokio::test]
    async fn stream_retries_transient_http_errors_for_chat_completions() {
        let _guard = mock_lock().lock().await;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            // 第一次 503，第二次 200 + SSE 流
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 8192];
            let _ = socket.read(&mut request).await.unwrap();
            let body = r#"{"error":"busy"}"#;
            let response = format!(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();

            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 8192];
            let _ = socket.read(&mut request).await.unwrap();
            let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"recovered\"}}]}\n\ndata: [DONE]\n\n";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });

        let adapter = OpenAiAdapter::new(&format!("http://{}", address), 3_000, 1);
        let mut receiver = adapter
            .stream(&request(), "test-key", CancellationToken::new())
            .await
            .expect("503 must be retried at the HTTP layer, not surfaced as a stream event");
        let mut text = String::new();
        while let Some(event) = receiver.recv().await {
            match event {
                ModelEvent::TextDelta { text: delta } => text.push_str(&delta),
                ModelEvent::Error { error } => panic!("unexpected stream error: {error:?}"),
                ModelEvent::Finish { .. } => break,
                _ => {}
            }
        }
        assert_eq!(text, "recovered");
    }

    /// D 认证错误（401）在流式路径必须以 Auth 分类返回 Err（不重试、
    /// 不得压扁成 Network），错误信息携带 HTTP 状态与响应体摘要。
    #[tokio::test]
    async fn stream_surfaces_auth_error_with_status_and_body() {
        let _guard = mock_lock().lock().await;
        let url = mock_response(401, r#"{"error":{"message":"Invalid API key"}}"#).await;
        let adapter = OpenAiAdapter::new(&url, 2_000, 3);
        let error = adapter
            .stream(&request(), "bad-key", CancellationToken::new())
            .await
            .err()
            .expect("401 must fail the stream call itself");
        match &error {
            monolith_provider::ProviderError::Auth(message) => {
                assert!(message.contains("401"), "message = {message}");
                assert!(message.contains("Invalid API key"), "message = {message}");
            }
            other => panic!("expected Auth error, got {other:?}"),
        }
    }

    /// H 双层防护第二层（Model 级 request_headers）：自定义路由字段保留，
    /// 认证/协议强制头（Authorization/x-api-key/Content-Type/Content-Length/Host）
    /// 被过滤，无法覆盖适配器持有的传输头。与 Anthropic 侧同名测试对齐。
    #[test]
    fn request_headers_keep_custom_fields_and_filter_protected() {
        let headers = parse_request_headers(&serde_json::json!({
            "Authorization": "Bearer leaked",
            "x-api-key": "leaked",
            "Content-Type": "text/plain",
            "Content-Length": "0",
            "Host": "evil.example",
            "X-Route": "proxy-a",
            "X-Trace": "trace-1"
        }));
        assert_eq!(
            headers.get("x-route").and_then(|v| v.to_str().ok()),
            Some("proxy-a")
        );
        assert_eq!(
            headers.get("x-trace").and_then(|v| v.to_str().ok()),
            Some("trace-1")
        );
        assert!(headers.get("authorization").is_none());
        assert!(headers.get("x-api-key").is_none());
        assert!(headers.get("content-type").is_none());
        assert!(headers.get("content-length").is_none());
        assert!(headers.get("host").is_none());
    }

    #[tokio::test]
    async fn complete_maps_http_success_and_rate_limit() {
        let _guard = mock_lock().lock().await;
        let body = r#"{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}],"usage":{"prompt_tokens":2,"completion_tokens":1}}"#;
        let url = mock_response(200, body).await;
        let adapter = OpenAiAdapter::new(&url, 2_000, 0);
        let event = adapter.complete(&request(), "test-key").await.unwrap();
        assert!(
            matches!(event, monolith_protocol::model::ModelEvent::Completed { text, .. } if text == "ok")
        );

        let url = mock_response(429, r#"{"error":"slow down"}"#).await;
        let adapter = OpenAiAdapter::new(&url, 2_000, 0);
        assert!(matches!(
            adapter.complete(&request(), "test-key").await,
            Err(monolith_provider::ProviderError::RateLimit { .. })
        ));
    }

    #[tokio::test]
    async fn complete_retries_a_transient_server_error() {
        let _guard = mock_lock().lock().await;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for (status, body) in [
                (503, r#"{"error":"busy"}"#),
                (
                    200,
                    r#"{"choices":[{"message":{"content":"recovered"},"finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":1}}"#,
                ),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0u8; 8192];
                let _ = socket.read(&mut request).await.unwrap();
                let response = format!(
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status, body.len(), body
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let adapter = OpenAiAdapter::new(&format!("http://{}", address), 2_000, 1);
        let event = adapter.complete(&request(), "test-key").await.unwrap();
        assert!(
            matches!(event, monolith_protocol::model::ModelEvent::Completed { text, .. } if text == "recovered")
        );
    }

    #[tokio::test]
    async fn complete_surfaces_request_timeout() {
        let _guard = mock_lock().lock().await;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 8192];
            let _ = socket.read(&mut request).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let _ = socket.shutdown().await;
        });
        let adapter = OpenAiAdapter::new(&format!("http://{}", address), 20, 0);
        assert!(matches!(
            adapter.complete(&request(), "test-key").await,
            Err(monolith_provider::ProviderError::Timeout(_))
        ));
    }

    #[tokio::test]
    async fn stream_cancellation_interrupts_a_hanging_response() {
        let _guard = mock_lock().lock().await;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 8192];
            let _ = socket.read(&mut request).await.unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n",
                )
                .await
                .unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        });

        let adapter = OpenAiAdapter::new(&format!("http://{}", address), 2_000, 0);
        let cancel = CancellationToken::new();
        let mut receiver = adapter
            .stream(&request(), "test-key", cancel.clone())
            .await
            .unwrap();
        cancel.cancel();
        // 跳过 Start 等前置事件，直到收到取消错误
        let error = loop {
            let event = tokio::time::timeout(std::time::Duration::from_secs(2), receiver.recv())
                .await
                .unwrap()
                .unwrap();
            if let ModelEvent::Error { error } = event {
                break error;
            }
        };
        assert_eq!(
            error.kind,
            monolith_protocol::model::ProviderErrorKind::Cancelled
        );
    }

    /// E 超时语义：客户端不再设「整请求 2×timeout 总超时」。只要分块
    /// 间隔小于读空闲超时，流式响应总时长可以远超 timeout_ms 而不被
    /// 中途截杀（历史缺陷：长回答在 2×timeout 处被掐断报 Network）。
    #[tokio::test]
    async fn long_stream_survives_beyond_total_timeout_cap() {
        let _guard = mock_lock().lock().await;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 8192];
            let _ = socket.read(&mut request).await.unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            // 5 个分块 × 100ms 间隔 ≈ 500ms 总时长 > 2×150ms 旧总超时上限
            for index in 0..5u8 {
                let event = format!(
                    "data: {{\"choices\":[{{\"delta\":{{\"content\":\"c{index}\"}}}}]}}\n\n"
                );
                socket.write_all(event.as_bytes()).await.unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            socket.write_all(b"data: [DONE]\n\n").await.unwrap();
            let _ = socket.shutdown().await;
        });

        let adapter = OpenAiAdapter::new(&format!("http://{}", address), 150, 0);
        let mut receiver = adapter
            .stream(&request(), "test-key", CancellationToken::new())
            .await
            .unwrap();
        let mut text = String::new();
        let mut finished = false;
        while let Some(event) = receiver.recv().await {
            match event {
                ModelEvent::TextDelta { text: delta } => text.push_str(&delta),
                ModelEvent::Error { error } => {
                    panic!("long stream must not be cut mid-flight: {error:?}")
                }
                ModelEvent::Finish { .. } => {
                    finished = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(finished, "stream must finish normally");
        assert_eq!(text, "c0c1c2c3c4");
    }

    /// C 非流式回退：网关无视 stream:true 返回一整段 Chat Completion
    /// JSON 时，不得静默产出空回答，必须回退解析出文本与用量。
    #[tokio::test]
    async fn stream_falls_back_to_non_streaming_json_response() {
        let _guard = mock_lock().lock().await;
        let body = r#"{"choices":[{"message":{"content":"plain json answer"},"finish_reason":"stop"}],"usage":{"prompt_tokens":11,"completion_tokens":7}}"#;
        let url = mock_response(200, body).await;
        let adapter = OpenAiAdapter::new(&url, 2_000, 0);
        let mut receiver = adapter
            .stream(&request(), "test-key", CancellationToken::new())
            .await
            .unwrap();
        let mut text = String::new();
        let mut usage: Option<(u32, u32)> = None;
        let mut finished = false;
        while let Some(event) = receiver.recv().await {
            match event {
                ModelEvent::TextDelta { text: delta } => text.push_str(&delta),
                ModelEvent::Usage {
                    input_tokens,
                    output_tokens,
                    ..
                } => usage = Some((input_tokens, output_tokens)),
                ModelEvent::Error { error } => panic!("fallback must not error: {error:?}"),
                ModelEvent::Finish { .. } => {
                    finished = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(finished);
        assert_eq!(text, "plain json answer");
        assert_eq!(usage, Some((11, 7)));
    }

    /// C 零事件且响应体不可解析：必须上报 Parse 错误（带正文摘要），
    /// 不得把空流静默当成功。
    #[tokio::test]
    async fn stream_reports_parse_error_when_body_is_garbage() {
        let _guard = mock_lock().lock().await;
        let url = mock_response(200, "<html>gateway maintenance page</html>").await;
        let adapter = OpenAiAdapter::new(&url, 2_000, 0);
        let mut receiver = adapter
            .stream(&request(), "test-key", CancellationToken::new())
            .await
            .unwrap();
        let error = loop {
            match receiver.recv().await {
                Some(ModelEvent::Error { error }) => break error,
                Some(ModelEvent::Finish { .. }) | None => {
                    panic!("garbage body must surface a Parse error")
                }
                Some(_) => {}
            }
        };
        assert_eq!(error.kind, monolith_protocol::model::ProviderErrorKind::Parse);
        assert!(
            error.message.contains("gateway maintenance"),
            "error must carry a body snippet, got: {}",
            error.message
        );
    }

    #[tokio::test]
    async fn complete_cancellation_interrupts_a_hanging_response() {
        let _guard = mock_lock().lock().await;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 8192];
            let _ = socket.read(&mut request).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        });

        let adapter = OpenAiAdapter::new(&format!("http://{}", address), 2_000, 0);
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let task = tokio::spawn(async move {
            adapter
                .complete_with_cancel(&request(), "test-key", task_cancel)
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        cancel.cancel();
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            result,
            Err(monolith_provider::ProviderError::Cancelled)
        ));
    }
}
