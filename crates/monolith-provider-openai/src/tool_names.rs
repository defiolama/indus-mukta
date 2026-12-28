//! Translate internal tool identifiers to OpenAI-compatible function names.
//!
//! Only the wire request changes. Persisted IDs, registry lookup, permissions,
//! approvals and tool results continue using the exact internal name.

use monolith_protocol::model::{ContentPart, ModelEvent, ModelRequest};
use monolith_provider::ProviderError;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use tokio::sync::mpsc;

const MAX_NAME_LEN: usize = 64;

fn allowed_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

pub(crate) fn valid(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME_LEN && name.chars().all(allowed_char)
}

pub(crate) struct ToolNames {
    aliases: HashMap<String, String>,
    // Only aliases actually advertised in the *current* request can execute.
    offered: HashMap<String, String>,
}

impl ToolNames {
    pub(crate) fn new(request: &ModelRequest) -> Self {
        let mut names: BTreeSet<&str> = request.tools.iter().map(|t| t.name.as_str()).collect();
        for message in &request.messages {
            for part in &message.parts {
                if let ContentPart::ToolCall { name, .. } = part {
                    names.insert(name.as_str());
                }
            }
        }

        // Reserve all valid names before creating aliases so file.read can't
        // collide with a real tool named file_read.
        let mut used: HashSet<String> = names.iter().filter(|n| valid(n))
            .map(|n| (*n).to_string()).collect();
        let mut aliases = HashMap::new();
        for name in names {
            let alias = if valid(name) {
                name.to_string()
            } else {
                let mut base: String = name.chars().take(MAX_NAME_LEN)
                    .map(|c| if allowed_char(c) { c } else { '_' }).collect();
                if base.is_empty() {
                    base = "tool".to_string();
                }
                let mut alias = base.clone();
                let mut counter = 1;
                while used.contains(&alias) {
                    let suffix = format!("_{counter}");
                    let limit = MAX_NAME_LEN - suffix.len();
                    alias = format!("{}{}", &base[..base.len().min(limit)], suffix);
                    counter += 1;
                }
                used.insert(alias.clone());
                alias
            };
            aliases.insert(name.to_string(), alias);
        }
        let offered = request.tools.iter().map(|tool| {
            (aliases[&tool.name].clone(), tool.name.clone())
        }).collect();
        Self { aliases, offered }
    }

    fn wire(&self, name: &str) -> Option<&str> {
        self.aliases.get(name).map(String::as_str)
    }

    fn internal(&self, wire_name: &str) -> Option<&str> {
        self.offered.get(wire_name).map(String::as_str)
    }

    pub(crate) fn encode<'a>(&self, request: &'a ModelRequest) -> Cow<'a, ModelRequest> {
        if self.aliases.iter().all(|(name, alias)| name == alias) {
            return Cow::Borrowed(request);
        }
        let mut encoded = request.clone();
        for tool in &mut encoded.tools {
            if let Some(alias) = self.wire(&tool.name) {
                tool.name = alias.to_string();
            }
        }
        for message in &mut encoded.messages {
            for part in &mut message.parts {
                if let ContentPart::ToolCall { name, .. } = part {
                    if let Some(alias) = self.wire(name) {
                        *name = alias.to_string();
                    }
                }
            }
        }
        // Both supported OpenAI endpoints allow a named tool_choice override.
        if let Some(choice) = encoded.extra_params.get_mut("request_overrides")
            .and_then(|v| v.get_mut("tool_choice")) {
            if let Some(name) = choice.get_mut("function").and_then(|v| v.get_mut("name")) {
                if let Some(alias) = name.as_str().and_then(|n| self.wire(n)) {
                    *name = serde_json::Value::String(alias.to_string());
                }
            }
            if let Some(name) = choice.get_mut("name") {
                if let Some(alias) = name.as_str().and_then(|n| self.wire(n)) {
                    *name = serde_json::Value::String(alias.to_string());
                }
            }
        }
        Cow::Owned(encoded)
    }

    fn decode(&self, mut event: ModelEvent) -> Result<ModelEvent, ProviderError> {
        match &mut event {
            ModelEvent::ToolCallDelta { name, .. } => {
                // Function names may themselves be split across deltas.
                *name = name.as_deref().and_then(|n| self.internal(n)).map(str::to_string);
            }
            ModelEvent::ToolCallComplete { name, .. } => {
                *name = self.internal(name).ok_or_else(|| ProviderError::Parse(
                    "Model returned a function that was not offered in this request.".to_string()
                ))?.to_string();
            }
            _ => {}
        }
        Ok(event)
    }

    pub(crate) fn decode_stream(self, mut upstream: mpsc::Receiver<ModelEvent>) -> mpsc::Receiver<ModelEvent> {
        let (tx, rx) = mpsc::channel(128);
        tokio::spawn(async move {
            while let Some(event) = upstream.recv().await {
                match self.decode(event) {
                    Ok(event) => {
                        if tx.send(event).await.is_err() { break; }
                    }
                    Err(error) => {
                        let _ = tx.send(ModelEvent::Error { error: error.to_model_error() }).await;
                        break;
                    }
                }
            }
        });
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monolith_protocol::model::{MessageRole, ModelMessage, ToolDefinition};
    use serde_json::json;

    fn tool(name: &str) -> ToolDefinition {
        ToolDefinition { name: name.into(), description: "test tool".into(), parameters: json!({"type": "object"}) }
    }

    #[test]
    fn aliases_are_valid_unique_and_reversible_without_changing_history_ids() {
        let long = "mcp.".repeat(30);
        let request = ModelRequest {
            tools: vec![tool("file.read"), tool("file_read"), tool("shell.exec"), tool(&long), tool("工具"), tool("")],
            messages: vec![ModelMessage {
                role: MessageRole::Assistant,
                parts: vec![ContentPart::ToolCall {
                    id: "call-123".into(), name: "file.read".into(), arguments: json!({"path": "abc"}),
                }],
            }],
            ..Default::default()
        };
        let names = ToolNames::new(&request);
        let encoded = names.encode(&request);
        let mut aliases = HashSet::new();
        for (original, wire) in request.tools.iter().zip(encoded.tools.iter()) {
            assert!(valid(&wire.name));
            assert!(aliases.insert(&wire.name));
            assert_eq!(names.internal(&wire.name), Some(original.name.as_str()));
        }
        assert_eq!(encoded.tools[1].name, "file_read");
        assert_ne!(encoded.tools[0].name, encoded.tools[1].name);
        assert_eq!(encoded.tools[2].name, "shell_exec");
        let ContentPart::ToolCall { id, name, arguments } = &encoded.messages[0].parts[0] else { panic!("missing history"); };
        assert_eq!(id, "call-123");
        assert_eq!(name, &encoded.tools[0].name);
        assert_eq!(arguments, &json!({"path": "abc"}));
        assert_eq!(request.tools[0].name, "file.read");
    }

    #[test]
    fn decodes_only_currently_offered_functions() {
        let request = ModelRequest {
            tools: vec![tool("file.read")],
            messages: vec![ModelMessage { role: MessageRole::Assistant, parts: vec![
                ContentPart::ToolCall { id: "old".into(), name: "shell.exec".into(), arguments: json!({}) }
            ] }],
            ..Default::default()
        };
        let names = ToolNames::new(&request);
        let call = |name: &str| ModelEvent::ToolCallComplete {
            tool_call_id: "call".into(), name: name.into(), arguments: json!({}),
        };
        match names.decode(call("file_read")).unwrap() {
            ModelEvent::ToolCallComplete { name, .. } => assert_eq!(name, "file.read"),
            _ => panic!("wrong event"),
        }
        assert!(names.decode(call("shell_exec")).is_err());
        assert!(names.decode(call("file.read")).is_err());
    }
}
