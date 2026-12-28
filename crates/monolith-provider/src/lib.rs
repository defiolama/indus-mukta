//! Monolith Provider — Provider 接口与统一事件转换
//!
//! 职责：定义所有 Provider Adapter 必须实现的 trait，
//! 将不同 Provider 的流式响应转换为统一的 ModelEvent。

pub mod sse;

use async_trait::async_trait;
use monolith_protocol::model::{ModelEvent, ModelRequest};
use thiserror::Error;
use tokio::sync::mpsc;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("network error: {0}")]
    Network(String),

    #[error("authentication failed: {0}")]
    Auth(String),

    #[error("rate limited: {message}")]
    RateLimit {
        retry_after_ms: Option<u64>,
        /// HTTP 状态与脱敏前响应体摘要（如 "429: {...}"）；
        /// 上层展示前统一走 redact_text 脱敏。
        message: String,
    },

    #[error("server error ({status}): {message}")]
    Server { status: u16, message: String },

    #[error("client error ({status}): {message}")]
    Client { status: u16, message: String },

    #[error("parse error: {0}")]
    Parse(String),

    #[error("timeout after {0}ms")]
    Timeout(u64),

    #[error("cancelled")]
    Cancelled,

    #[error("credential not found: {0}")]
    CredentialNotFound(String),

    #[error("provider not configured: {0}")]
    NotConfigured(String),

    #[error("{0}")]
    Other(String),
}

/// 单次响应体摘要在错误信息中保留的最大字符数。
const ERROR_BODY_SNIPPET_CHARS: usize = 600;

/// Retry-After 提示的采纳上限，防止服务端异常值卡死重试循环。
pub const RETRY_AFTER_CAP_MS: u64 = 30_000;

fn snippet(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= ERROR_BODY_SNIPPET_CHARS {
        trimmed.to_string()
    } else {
        let cut: String = trimmed.chars().take(ERROR_BODY_SNIPPET_CHARS).collect();
        format!("{cut}…")
    }
}

/// D 统一 HTTP 状态分类（两协议一致）：
/// 401/403 → Auth（不重试）；408/429 → RateLimit（可重试，携带 Retry-After
/// 提示与响应体摘要）；5xx → Server；其余 4xx → Client（协议/参数错误）。
/// 所有分支都保留 HTTP 状态 + 响应体摘要，供 SessionEvent 一路上传显示。
pub fn map_http_error(status: u16, retry_after_ms: Option<u64>, body: &str) -> ProviderError {
    let body = snippet(body);
    match status {
        401 | 403 => ProviderError::Auth(format!("{status}: {body}")),
        408 | 429 => ProviderError::RateLimit {
            retry_after_ms,
            message: format!("{status}: {body}"),
        },
        s if s >= 500 => ProviderError::Server {
            status,
            message: body,
        },
        s => ProviderError::Client {
            status: s,
            message: body,
        },
    }
}

/// 从响应头解析 Retry-After（仅支持秒数形态；HTTP-date 形态保守忽略），
/// 并毫秒化。供 map_http_error 的 retry_after_ms 参数使用。
pub fn parse_retry_after_ms(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(|seconds| seconds.saturating_mul(1000))
}

impl ProviderError {
    /// 转换为跨进程协议层错误（ModelEvent::Error 载荷），保真错误分类、
    /// HTTP 状态码与 Retry-After 提示；message 使用 Display 全文
    /// （已含状态与响应体摘要）。
    pub fn to_model_error(&self) -> monolith_protocol::model::ProviderError {
        use monolith_protocol::model::ProviderErrorKind as Kind;
        let (kind, status_code, retry_after_ms) = match self {
            ProviderError::Network(_) => (Kind::Network, None, None),
            ProviderError::Auth(_) => (Kind::Authentication, None, None),
            ProviderError::RateLimit { retry_after_ms, .. } => {
                (Kind::RateLimit, None, *retry_after_ms)
            }
            ProviderError::Server { status, .. } => (Kind::ServerError, Some(*status), None),
            ProviderError::Client { status, .. } => (Kind::ClientError, Some(*status), None),
            ProviderError::Parse(_) => (Kind::Parse, None, None),
            ProviderError::Timeout(_) => (Kind::Timeout, None, None),
            ProviderError::Cancelled => (Kind::Cancelled, None, None),
            ProviderError::CredentialNotFound(_) => (Kind::Authentication, None, None),
            ProviderError::NotConfigured(_) | ProviderError::Other(_) => (Kind::Unknown, None, None),
        };
        // Auth 错误信息形如 "401: {...}"，尽力回填状态码
        let status_code = status_code.or_else(|| match self {
            ProviderError::Auth(message) => message
                .split(':')
                .next()
                .and_then(|value| value.trim().parse::<u16>().ok()),
            _ => None,
        });
        monolith_protocol::model::ProviderError {
            kind,
            message: self.to_string(),
            status_code,
            retry_after_ms,
        }
    }

    /// 服务端建议的重试延迟（毫秒，封顶 RETRY_AFTER_CAP_MS）；
    /// 无提示时返回 None，调用方回退指数退避。
    pub fn retry_after_hint_ms(&self) -> Option<u64> {
        match self {
            ProviderError::RateLimit {
                retry_after_ms: Some(ms),
                ..
            } => Some((*ms).min(RETRY_AFTER_CAP_MS)),
            _ => None,
        }
    }
}

pub type ProviderResult<T> = Result<T, ProviderError>;

/// Provider Adapter trait — 每个 Provider 实现此接口
///
/// `stream` 返回一个 channel receiver，Agent Runtime 从中消费 ModelEvent。
#[async_trait]
pub trait ProviderAdapter: Send + Sync {
    /// Provider 协议标识
    fn protocol(&self) -> &'static str;

    /// 发起流式请求，返回事件 channel
    async fn stream(
        &self,
        request: &ModelRequest,
        api_key: &str,
        cancel: tokio_util::sync::CancellationToken,
    ) -> ProviderResult<mpsc::Receiver<ModelEvent>>;

    /// 发起非流式请求（测速用）
    async fn complete(&self, request: &ModelRequest, api_key: &str) -> ProviderResult<ModelEvent>;

    /// 发起可取消的非流式请求。
    ///
    /// Provider 实现可以覆盖此方法以在请求构造阶段响应取消；默认实现
    /// 通过 `select!` 丢弃底层 future，确保 reqwest 请求和重试等待不会
    /// 在批量测试取消后继续占用资源。
    async fn complete_with_cancel(
        &self,
        request: &ModelRequest,
        api_key: &str,
        cancel: tokio_util::sync::CancellationToken,
    ) -> ProviderResult<ModelEvent> {
        tokio::select! {
            _ = cancel.cancelled() => Err(ProviderError::Cancelled),
            result = self.complete(request, api_key) => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monolith_protocol::model::ProviderErrorKind as Kind;

    /// D HTTP 状态分类（共享实现，两协议同源）：401/403 认证不重试、
    /// 408/429 限流、5xx 服务端、其余 4xx 协议错误；错误信息必须携带
    /// HTTP 状态 + 响应体摘要。
    #[test]
    fn map_http_error_classifies_and_keeps_status_with_body() {
        assert!(matches!(map_http_error(401, None, "no key"), ProviderError::Auth(m) if m.contains("401") && m.contains("no key")));
        assert!(matches!(map_http_error(403, None, "x"), ProviderError::Auth(_)));
        match map_http_error(429, Some(2_000), r#"{"error":"quota exhausted"}"#) {
            ProviderError::RateLimit {
                retry_after_ms,
                message,
            } => {
                assert_eq!(retry_after_ms, Some(2_000));
                assert!(message.contains("429"));
                assert!(message.contains("quota exhausted"));
            }
            other => panic!("expected RateLimit, got {other:?}"),
        }
        assert!(matches!(
            map_http_error(408, None, "x"),
            ProviderError::RateLimit { .. }
        ));
        assert!(
            matches!(map_http_error(500, None, "boom"), ProviderError::Server { status: 500, message } if message == "boom")
        );
        assert!(
            matches!(map_http_error(404, None, "no route"), ProviderError::Client { status: 404, message } if message == "no route")
        );
    }

    #[test]
    fn map_http_error_truncates_giant_bodies() {
        let body = "x".repeat(10_000);
        match map_http_error(400, None, &body) {
            ProviderError::Client { message, .. } => {
                assert!(message.chars().count() <= 601, "len = {}", message.len());
                assert!(message.ends_with('…'));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// D 错误保真转换：kind/status_code/retry_after 不得丢失，
    /// 401 的状态码从 Auth 信息回填。
    #[test]
    fn to_model_error_preserves_kind_status_and_retry_hint() {
        let auth = map_http_error(401, None, "denied").to_model_error();
        assert_eq!(auth.kind, Kind::Authentication);
        assert_eq!(auth.status_code, Some(401));
        assert!(auth.message.contains("denied"));

        let client = map_http_error(404, None, "no route").to_model_error();
        assert_eq!(client.kind, Kind::ClientError);
        assert_eq!(client.status_code, Some(404));

        let server = map_http_error(503, None, "busy").to_model_error();
        assert_eq!(server.kind, Kind::ServerError);
        assert_eq!(server.status_code, Some(503));

        let rate = map_http_error(429, Some(1_500), "slow down").to_model_error();
        assert_eq!(rate.kind, Kind::RateLimit);
        assert_eq!(rate.retry_after_ms, Some(1_500));

        assert_eq!(
            ProviderError::Timeout(30_000).to_model_error().kind,
            Kind::Timeout
        );
        assert_eq!(
            ProviderError::Cancelled.to_model_error().kind,
            Kind::Cancelled
        );
        assert_eq!(
            ProviderError::Parse("bad json".into()).to_model_error().kind,
            Kind::Parse
        );
    }

    #[test]
    fn retry_after_hint_is_capped() {
        let error = map_http_error(429, Some(600_000), "x");
        assert_eq!(error.retry_after_hint_ms(), Some(RETRY_AFTER_CAP_MS));
        assert_eq!(
            map_http_error(429, None, "x").retry_after_hint_ms(),
            None
        );
        assert_eq!(
            ProviderError::Timeout(1000).retry_after_hint_ms(),
            None
        );
    }

    #[test]
    fn parse_retry_after_supports_second_values_only() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("retry-after", "2".parse().unwrap());
        assert_eq!(parse_retry_after_ms(&headers), Some(2_000));

        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "retry-after",
            "Wed, 21 Oct 2026 07:28:00 GMT".parse().unwrap(),
        );
        assert_eq!(parse_retry_after_ms(&headers), None);

        assert_eq!(parse_retry_after_ms(&reqwest::header::HeaderMap::new()), None);
    }
}
