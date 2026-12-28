//! 敏感信息脱敏

/// 脱敏 API Key，只保留最后 4 个字符。
pub fn redact_api_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 4 {
        "****".to_string()
    } else {
        format!(
            "••••••••{}",
            chars[chars.len() - 4..].iter().collect::<String>()
        )
    }
}

/// 脱敏 Authorization Header 值
pub fn redact_auth_header(value: &str) -> String {
    if value
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Bearer "))
    {
        let token = value.get(7..).unwrap_or_default();
        format!("Bearer {}", redact_api_key(token))
    } else if value.chars().count() > 8 {
        let prefix: String = value.chars().take(4).collect();
        format!("{}••••", prefix)
    } else {
        "****".to_string()
    }
}

/// 检查字段名是否包含需要在诊断/日志中隐藏的敏感关键词。
pub fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase().replace(['-', '.', ' '], "_");
    let exact = matches!(
        lower.as_str(),
        "authorization"
            | "api_key"
            | "apikey"
            | "x_api_key"
            | "secret"
            | "token"
            | "password"
            | "cookie"
            | "set_cookie"
            | "private_key"
            | "credential"
    );
    exact
        || lower.contains("authorization")
        || lower.contains("api_key")
        || lower.contains("secret")
        || lower.contains("password")
        || lower.ends_with("_token")
}

/// 脱敏 JSON 对象中的敏感字段。
///
/// 该函数只改变敏感字段的值，不会把普通业务文本误判为密钥；诊断包若
/// 需要排除整段用户内容，应在构建诊断包时显式丢弃对应字段。
pub fn redact_json_sensitive(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut new_map = serde_json::Map::new();
            for (k, v) in map {
                if is_sensitive_key(k) {
                    let redacted = if k.eq_ignore_ascii_case("authorization") {
                        v.as_str()
                            .map(redact_auth_header)
                            .unwrap_or_else(|| "••••••••".to_string())
                    } else {
                        "••••••••".to_string()
                    };
                    new_map.insert(k.clone(), serde_json::Value::String(redacted));
                } else if k.to_ascii_lowercase().ends_with("_json")
                    && v.as_str()
                        .and_then(|raw| {
                            serde_json::from_str::<serde_json::Value>(raw)
                                .ok()
                                .map(|embedded| redact_json_sensitive(&embedded).to_string())
                        })
                        .is_some()
                {
                    let redacted = v
                        .as_str()
                        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                        .map(|embedded| redact_json_sensitive(&embedded).to_string())
                        .unwrap_or_else(|| "••••••••".to_string());
                    new_map.insert(k.clone(), serde_json::Value::String(redacted));
                } else {
                    new_map.insert(k.clone(), redact_json_sensitive(v));
                }
            }
            serde_json::Value::Object(new_map)
        }
        serde_json::Value::Array(arr) => {
            serde_json::Value::Array(arr.iter().map(redact_json_sensitive).collect())
        }
        other => other.clone(),
    }
}

/// 构建诊断包时移除可能包含用户内容或完整请求/响应的字段。
pub fn redact_diagnostic_json(value: &serde_json::Value) -> serde_json::Value {
    const OMIT_KEYS: &[&str] = &[
        "content",
        "content_json",
        "request_body",
        "response_body",
        "raw_response",
        "raw_response_json",
        "system_prompt",
        "prompt",
        "input",
        "messages",
        "default_headers_json",
        "request_overrides_json",
        "config_json",
    ];

    match value {
        serde_json::Value::Object(map) => {
            let mut output = serde_json::Map::new();
            for (key, child) in map {
                if is_sensitive_key(key) {
                    output.insert(
                        key.clone(),
                        serde_json::Value::String("••••••••".to_string()),
                    );
                } else if OMIT_KEYS
                    .iter()
                    .any(|candidate| key.eq_ignore_ascii_case(candidate))
                {
                    output.insert(
                        key.clone(),
                        serde_json::Value::String("[omitted from diagnostic]".to_string()),
                    );
                } else {
                    output.insert(key.clone(), redact_diagnostic_json(child));
                }
            }
            serde_json::Value::Object(output)
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(redact_diagnostic_json).collect())
        }
        other => other.clone(),
    }
}

/// Redact common secret-bearing fragments embedded in an error or model
/// output string. This is intentionally conservative and never changes
/// ordinary prose.
pub fn redact_text(value: &str) -> String {
    let mut output = value.to_string();
    for prefix in [
        "bearer ",
        "api_key=",
        "api-key=",
        "api-key: ",
        "apikey=",
        "x-api-key=",
        "x-api-key: ",
        "token=",
        "password=",
        "secret=",
        // Cookie 值整体视为敏感（session/auth cookie 常携带凭据）
        "cookie: ",
        "cookie=",
        "set-cookie: ",
        // 非 Bearer 形式的 Authorization 值（如网关直接收裸 key）。
        // Bearer 形式已由上方 "bearer " 前缀先行处理。
        "authorization: ",
        "authorization=",
        // URL query 中的 key 参数（如 ?key=<凭据>）。限定 ?/& 上下文，
        // 避免把普通文本中以 key= 结尾的单词（如 monkey=）误脱敏。
        "?key=",
        "&key=",
    ] {
        // 逐个出现处理：同一前缀出现多次（例如批量测试摘要里多条 URL）
        // 时全部脱敏，已脱敏的出现处跳过而不是提前终止。
        let mut search_from = 0usize;
        loop {
            let lower = output.to_ascii_lowercase();
            let Some(relative) = lower[search_from..].find(prefix) else {
                break;
            };
            let start = search_from + relative;
            let value_start = start + prefix.len();
            if output[value_start..].starts_with("••••••••") {
                search_from = value_start;
                continue;
            }
            let end = output[value_start..]
                .char_indices()
                .find(|(_, ch)| {
                    matches!(
                        ch,
                        ' ' | '\n' | '\r' | '"' | '\'' | '&' | ',' | ';' | ')' | ']'
                    )
                })
                .map(|(offset, _)| value_start + offset)
                .unwrap_or(output.len());
            if end <= value_start {
                search_from = value_start;
                continue;
            }
            output.replace_range(value_start..end, "••••••••");
            search_from = value_start;
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redaction_is_unicode_safe_and_case_insensitive() {
        assert_eq!(redact_api_key("密钥abcdefgh"), "••••••••efgh");
        assert_eq!(redact_auth_header("bearer abcdefgh"), "Bearer ••••••••efgh");
        let result = redact_json_sensitive(&json!({
            "X-API-Key": "secret-value",
            "nested": {"refresh_token": "refresh-value"},
            "visible": "ok"
        }));
        assert_eq!(result["X-API-Key"], "••••••••");
        assert_eq!(result["nested"]["refresh_token"], "••••••••");
        assert_eq!(result["visible"], "ok");
    }

    #[test]
    fn diagnostic_redaction_omits_payload_fields() {
        let result = redact_diagnostic_json(&json!({
            "error_message": "bad",
            "raw_response_json": {"token": "secret"},
            "content_json": {"text": "private"},
            "provider": {"default_headers": {"Authorization": "Bearer secret"}}
        }));
        assert_eq!(result["raw_response_json"], "[omitted from diagnostic]");
        assert_eq!(result["content_json"], "[omitted from diagnostic]");
        assert_eq!(
            result["provider"]["default_headers"]["Authorization"],
            "••••••••"
        );
    }

    #[test]
    fn text_redaction_hides_embedded_bearer_and_query_secrets() {
        let value = redact_text("request failed Bearer abcdef api_key=secret-value&ok=1");
        assert_eq!(
            value,
            "request failed Bearer •••••••• api_key=••••••••&ok=1"
        );
    }

    #[test]
    fn text_redaction_hides_cookie_values() {
        let value = redact_text("Cookie: session=sk-full-secret-000\nnext line");
        assert!(!value.contains("sk-full-secret-000"));
        assert!(value.contains("next line"));

        let value = redact_text("Set-Cookie: auth=sk-full-secret-000; Path=/");
        assert!(!value.contains("sk-full-secret-000"));
    }

    #[test]
    fn text_redaction_hides_raw_authorization_values() {
        // 非 Bearer 形式（网关直接收裸 key）：值整体脱敏
        let value = redact_text("request failed: authorization: sk-raw-secret-000 rejected");
        assert!(!value.contains("sk-raw-secret-000"));

        // Bearer 形式：token 已由 bearer 规则脱敏，不残留完整值
        let value = redact_text("Authorization: Bearer sk-tok-abcdef1234");
        assert!(!value.contains("sk-tok-abcdef1234"));

        let value = redact_text("authorization=sk-query-secret&next=1");
        assert!(!value.contains("sk-query-secret"));
        assert!(value.contains("&next=1"));
    }

    #[test]
    fn text_redaction_hides_url_query_key_values_only_in_query_context() {
        let value =
            redact_text("GET https://api.example.test/v1/models?key=AIzaSecret123&page=2 failed");
        assert!(!value.contains("AIzaSecret123"));
        assert!(value.contains("&page=2"));

        let value = redact_text("retry https://api.example.test/v1?a=1&key=AIzaSecret456 later");
        assert!(!value.contains("AIzaSecret456"));

        // 普通文本中的 key= 结尾单词（非 ?/& 上下文）不得误脱敏
        assert_eq!(redact_text("monkey=banana stays"), "monkey=banana stays");
    }

    #[test]
    fn text_redaction_covers_every_occurrence_of_the_same_prefix() {
        let value = redact_text(
            "first https://a.test/v1?key=secret-one failed; second https://b.test/v1?key=secret-two failed",
        );
        assert!(!value.contains("secret-one"));
        assert!(!value.contains("secret-two"));

        let value = redact_text("api_key=alpha-secret retry api_key=beta-secret");
        assert!(!value.contains("alpha-secret"));
        assert!(!value.contains("beta-secret"));
    }

    #[test]
    fn redaction_handles_embedded_json_headers_and_colon_secrets() {
        let result = redact_json_sensitive(&json!({
            "default_headers_json": r#"{"X-API-Key":"secret","Accept":"application/json"}"#,
            "request_overrides_json": r#"{"metadata":{"access_token":"secret"}}"#,
        }));
        assert!(!result["default_headers_json"]
            .as_str()
            .unwrap()
            .contains("secret"));
        assert!(!result["request_overrides_json"]
            .as_str()
            .unwrap()
            .contains("secret"));
        assert_eq!(
            redact_text("x-api-key: secret-value"),
            "x-api-key: ••••••••"
        );
    }
}
