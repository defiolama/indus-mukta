//! Structured perception output parsing for delegated media workers.
//!
//! The worker is still an ordinary model call, but its result crosses the
//! Agent boundary only after it has been parsed into the versioned Evidence
//! contract.  Invalid or free-form output is rejected by this parser and the
//! runtime can retain it as explicitly untrusted fallback text.

use monolith_protocol::delegation::{Evidence, EvidenceKind, EvidenceRegion, TimeRangeMs};
use serde_json::Value;
use uuid::Uuid;

pub const MAX_PERCEPTION_EVIDENCE: usize = 10_000;

#[derive(Debug, Clone)]
pub struct ParsedPerception {
    pub summary: Option<String>,
    pub evidence: Vec<Evidence>,
}

pub fn parse_media_output(
    capability: &str,
    raw: &str,
    artifact_ids: &[Uuid],
) -> Result<ParsedPerception, String> {
    let json = parse_json_payload(raw)?;
    let (summary, entries) = match json {
        Value::Array(entries) => (None, entries),
        Value::Object(mut object) => {
            let summary = object
                .remove("summary")
                .or_else(|| object.remove("description"))
                .and_then(|value| value.as_str().map(str::to_string));
            let entries = object
                .remove("evidence")
                .ok_or("structured media output requires an evidence array")?
                .as_array()
                .cloned()
                .ok_or("evidence must be an array")?;
            (summary, entries)
        }
        _ => return Err("structured media output must be an object or array".to_string()),
    };
    if entries.len() > MAX_PERCEPTION_EVIDENCE {
        return Err("structured media output exceeds the evidence item budget".to_string());
    }
    let mut evidence = Vec::with_capacity(entries.len());
    for entry in entries {
        evidence.push(parse_evidence(capability, &entry, artifact_ids)?);
    }
    if evidence.is_empty() {
        return Err("structured media output must contain evidence".to_string());
    }
    Ok(ParsedPerception { summary, evidence })
}

fn parse_json_payload(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    let without_fence = trimmed
        .strip_prefix("```")
        .and_then(|value| value.strip_suffix("```"))
        .map(|value| value.strip_prefix("json").unwrap_or(value).trim())
        .unwrap_or(trimmed);
    if let Ok(value) = serde_json::from_str::<Value>(without_fence) {
        return Ok(value);
    }
    let start = without_fence
        .find(['{', '['])
        .ok_or("media worker did not return JSON")?;
    let end = without_fence
        .rfind(['}', ']'])
        .ok_or("media worker returned incomplete JSON")?;
    serde_json::from_str(&without_fence[start..=end])
        .map_err(|error| format!("invalid structured media JSON: {error}"))
}

fn parse_evidence(
    capability: &str,
    value: &Value,
    artifact_ids: &[Uuid],
) -> Result<Evidence, String> {
    let kind = value
        .get("kind")
        .and_then(Value::as_str)
        .map(parse_kind)
        .transpose()?
        .unwrap_or_else(|| default_kind(capability));
    let content = value
        .get("content")
        .or_else(|| value.get("text"))
        .or_else(|| value.get("label"))
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .ok_or("each evidence item requires non-empty content")?
        .to_string();
    let confidence = value
        .get("confidence")
        .map(|value| {
            let number = value
                .as_f64()
                .ok_or("evidence confidence must be a number")? as f32;
            if !number.is_finite() || !(0.0..=1.0).contains(&number) {
                return Err("evidence confidence must be between 0 and 1".to_string());
            }
            Ok(number)
        })
        .transpose()?;
    let artifact_id = value
        .get("artifact_id")
        .and_then(Value::as_str)
        .map(|raw| {
            Uuid::parse_str(raw).map_err(|_| "evidence artifact_id must be a UUID".to_string())
        })
        .transpose()?
        .or_else(|| artifact_ids.first().copied());
    let region = value.get("region").map(parse_region).transpose()?;
    let time_range_ms = value
        .get("time_range_ms")
        .or_else(|| value.get("time_range"))
        .map(parse_time_range)
        .transpose()?;
    let uncertainty = value
        .get("uncertainty")
        .and_then(Value::as_str)
        .map(str::to_string);
    let metadata = value.get("metadata").cloned().or_else(|| {
        let mut fields = serde_json::Map::new();
        for key in [
            "language",
            "speaker",
            "noise_flags",
            "reading_order",
            "details",
        ] {
            if let Some(value) = value.get(key) {
                fields.insert(key.to_string(), value.clone());
            }
        }
        (!fields.is_empty()).then_some(Value::Object(fields))
    });
    Ok(Evidence {
        id: value
            .get("id")
            .and_then(Value::as_str)
            .map(|raw| Uuid::parse_str(raw).map_err(|_| "evidence id must be a UUID".to_string()))
            .transpose()?
            .unwrap_or_else(Uuid::now_v7),
        kind,
        content,
        source_agent_id: value
            .get("source_agent_id")
            .and_then(Value::as_str)
            .map(|raw| {
                Uuid::parse_str(raw).map_err(|_| "source_agent_id must be a UUID".to_string())
            })
            .transpose()?,
        artifact_id,
        confidence,
        uncertainty,
        region,
        time_range_ms,
        // Model output is always untrusted, even if it attempts to set this
        // field to false or omits it entirely.
        untrusted: true,
        metadata,
    })
}

fn parse_kind(raw: &str) -> Result<EvidenceKind, String> {
    match raw.to_ascii_lowercase().as_str() {
        "description" | "describe" => Ok(EvidenceKind::Description),
        "ocr" | "ocr_text" | "text" => Ok(EvidenceKind::OcrText),
        "detection" | "detect" | "object" => Ok(EvidenceKind::Detection),
        "layout" | "region" => Ok(EvidenceKind::Layout),
        "transcript" | "asr" => Ok(EvidenceKind::Transcript),
        "audio_event" | "event" | "music" | "emotion" => Ok(EvidenceKind::AudioEvent),
        "review" => Ok(EvidenceKind::Review),
        _ => Err(format!("unsupported evidence kind {raw}")),
    }
}

fn default_kind(capability: &str) -> EvidenceKind {
    match capability {
        "vision.ocr" => EvidenceKind::OcrText,
        "vision.detect" => EvidenceKind::Detection,
        "vision.layout" => EvidenceKind::Layout,
        "audio.asr" => EvidenceKind::Transcript,
        "audio.event" => EvidenceKind::AudioEvent,
        "audio.input" => EvidenceKind::Transcript,
        "review" => EvidenceKind::Review,
        _ if capability.starts_with("audio") => EvidenceKind::AudioEvent,
        _ => EvidenceKind::Description,
    }
}

fn parse_region(value: &Value) -> Result<EvidenceRegion, String> {
    let get = |name: &str| {
        value
            .get(name)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("evidence region requires {name}"))
            .map(|number| number as f32)
    };
    let region = EvidenceRegion {
        x: get("x")?,
        y: get("y")?,
        width: get("width")?,
        height: get("height")?,
        coordinate_space: value
            .get("coordinate_space")
            .and_then(Value::as_str)
            .unwrap_or("normalized")
            .to_string(),
    };
    if [region.x, region.y, region.width, region.height]
        .iter()
        .any(|number| !number.is_finite() || !(0.0..=1.0).contains(number))
    {
        return Err("evidence region values must be normalized between 0 and 1".to_string());
    }
    Ok(region)
}

fn parse_time_range(value: &Value) -> Result<TimeRangeMs, String> {
    let start = value
        .get("start")
        .or_else(|| value.get("start_ms"))
        .and_then(Value::as_u64)
        .ok_or("evidence time range requires start")?;
    let end = value
        .get("end")
        .or_else(|| value.get("end_ms"))
        .and_then(Value::as_u64)
        .ok_or("evidence time range requires end")?;
    if end < start {
        return Err("evidence time range end must be >= start".to_string());
    }
    Ok(TimeRangeMs { start, end })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fenced_ocr_output_and_forces_untrusted() {
        let artifact = Uuid::now_v7();
        let result = parse_media_output(
            "vision.ocr",
            &format!(
                "```json\n{{\"summary\":\"receipt\",\"evidence\":[{{\"kind\":\"ocr\",\"text\":\"42\",\"confidence\":0.9,\"artifact_id\":\"{}\",\"region\":{{\"x\":0,\"y\":0,\"width\":1,\"height\":1}}}}]}}\n```",
                artifact
            ),
            &[],
        )
        .unwrap();
        assert_eq!(result.summary.as_deref(), Some("receipt"));
        assert_eq!(result.evidence[0].kind, EvidenceKind::OcrText);
        assert!(result.evidence[0].untrusted);
    }

    #[test]
    fn rejects_invalid_confidence_and_time_range() {
        assert!(parse_media_output(
            "audio.asr",
            r#"{"evidence":[{"content":"x","confidence":2.0}]}"#,
            &[],
        )
        .is_err());
        assert!(parse_media_output(
            "audio.asr",
            r#"{"evidence":[{"content":"x","time_range_ms":{"start":3,"end":2}}]}"#,
            &[],
        )
        .is_err());
    }
}
