//! Validate the final serialized tool definitions, not just internal names.
use super::tool_names::valid;
use monolith_provider::{map_http_error, ProviderError, ProviderResult};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub(crate) enum WireFormat {
    Chat,
    Responses,
}

pub(crate) struct CheckedTools {
    format: WireFormat,
    count: usize,
}

fn name_of(tool: &Value, format: WireFormat) -> Option<&str> {
    if tool.get("type")?.as_str()? != "function" {
        return None;
    }
    let name = match format {
        WireFormat::Chat => tool.get("function")?.get("name")?,
        WireFormat::Responses => tool.get("name")?,
    };
    name.as_str().filter(|n| valid(n))
}

pub(crate) fn validate(body: &Value, format: WireFormat) -> ProviderResult<CheckedTools> {
    let mut names = HashSet::new();
    if let Some(tools) = body.get("tools") {
        let tools = tools.as_array().ok_or_else(|| ProviderError::Parse(
            "[tool-wire-v2] tools must be an array".into()
        ))?;
        for (index, tool) in tools.iter().enumerate() {
            let name = name_of(tool, format).ok_or_else(|| ProviderError::Parse(format!(
                "[tool-wire-v2] invalid function definition at index {index}; request not sent"
            )))?;
            if !names.insert(name) {
                return Err(ProviderError::Parse(format!(
                    "[tool-wire-v2] duplicate function name at index {index}; request not sent"
                )));
            }
        }
    }
    // Chat tool history uses the same nested function structure.
    if let WireFormat::Chat = format {
        for message in body.get("messages").and_then(Value::as_array).into_iter().flatten() {
            if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    if name_of(call, format).is_none() {
                        return Err(ProviderError::Parse(
                            "[tool-wire-v2] invalid assistant function history; request not sent".into()
                        ));
                    }
                }
            }
        }
    }
    Ok(CheckedTools { format, count: names.len() })
}

pub(crate) fn http_error(status: u16, retry_after_ms: Option<u64>, body: &str, checked: &CheckedTools) -> ProviderError {
    let error = map_http_error(status, retry_after_ms, body);
    if status == 400 {
        if let ProviderError::Client { status, message } = error {
            let format = match checked.format {
                WireFormat::Chat => "chat_completions (nested function.name)",
                WireFormat::Responses => "responses (flat name)",
            };
            // Count/format only: never include prompt, tool arguments, key or URL.
            return ProviderError::Client { status, message: format!(
                "[tool-wire-v2] Sent {format}; {} validated function definitions. Provider rejected the request: {message}",
                checked.count
            ) };
        }
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn gateway_validation_distinguishes_chat_and_responses_shapes() {
        let nested = json!({"tools":[{"type":"function","function":{"name":"file_read"}}]});
        let flat = json!({"tools":[{"type":"function","name":"file_read"}]});
        assert!(validate(&nested, WireFormat::Chat).is_ok());
        assert!(validate(&flat, WireFormat::Chat).is_err());
        assert!(validate(&flat, WireFormat::Responses).is_ok());
        assert!(validate(&nested, WireFormat::Responses).is_err());
        for name in ["", "file.read", "bad name", "é", &"a".repeat(65)] {
            assert!(validate(&json!({"tools":[{"type":"function","function":{"name":name}}]}), WireFormat::Chat).is_err());
        }
        let checked = validate(&nested, WireFormat::Chat).unwrap();
        let error = http_error(400, None, "Every tool needs type function", &checked).to_string();
        assert!(error.contains("[tool-wire-v2]"));
        assert!(error.contains("1 validated function definitions"));
    }

    #[test]
    fn rejects_duplicate_and_invalid_history_without_sending() {
        let tool = json!({"type":"function","function":{"name":"file_read"}});
        assert!(validate(&json!({"tools":[tool.clone(),tool]}), WireFormat::Chat).is_err());
        assert!(validate(&json!({"messages":[{"tool_calls":[{"type":"function","function":{"name":"file.read"}}]}]}), WireFormat::Chat).is_err());
        assert!(validate(&json!({}), WireFormat::Chat).is_ok());
    }
}
