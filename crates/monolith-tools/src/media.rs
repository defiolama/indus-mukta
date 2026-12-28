//! Structured perception tools.
//!
//! These tools do not pretend to be an ASR/OCR model. They validate and
//! normalize provider/Agent perception output into the versioned evidence
//! contract so downstream Agents receive timestamps, regions and confidence
//! instead of untyped prose.

use crate::registry::{Tool, ToolContext, ToolResult};
use async_trait::async_trait;
use monolith_domain::tool::RiskLevel;
use serde_json::{json, Value};
use uuid::Uuid;

const MEDIA_SCHEMA_VERSION: u32 = 1;
const MAX_MEDIA_EVIDENCE_ITEMS: usize = 10_000;

fn failure(error: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: Value::Null,
        error: Some(error.into()),
    }
}

fn artifact_id(args: &Value) -> Result<Uuid, String> {
    let raw = args
        .get("artifact_id")
        .and_then(Value::as_str)
        .ok_or("artifact_id is required")?;
    Uuid::parse_str(raw).map_err(|_| "artifact_id must be a UUID".to_string())
}

fn confidence(value: Option<&Value>) -> Result<Option<f32>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value = value.as_f64().ok_or("confidence must be a number")? as f32;
    if !(0.0..=1.0).contains(&value) {
        return Err("confidence must be between 0 and 1".to_string());
    }
    Ok(Some(value))
}

fn time_range(value: &Value) -> Result<Value, String> {
    let start = value
        .get("start_ms")
        .and_then(Value::as_u64)
        .ok_or("start_ms is required")?;
    let end = value
        .get("end_ms")
        .and_then(Value::as_u64)
        .ok_or("end_ms is required")?;
    if end < start {
        return Err("end_ms must be >= start_ms".to_string());
    }
    Ok(json!({"start": start, "end": end}))
}

fn base_output(capability: &str, artifact: Uuid, evidence: Vec<Value>) -> Value {
    json!({
        "schema_version": MEDIA_SCHEMA_VERSION,
        "capability": capability,
        "artifact_id": artifact,
        "evidence": evidence,
    })
}

pub struct AsrTool;

#[async_trait]
impl Tool for AsrTool {
    fn name(&self) -> &str {
        "media.asr"
    }
    fn description(&self) -> &str {
        "Normalize ASR transcript segments with timestamps, speakers and confidence"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type":"object",
            "required":["artifact_id","segments"],
            "properties": {
                "artifact_id":{"type":"string"},
                "language":{"type":"string"},
                "segments":{"type":"array","maxItems":10000},
                "noise_flags":{"type":"array","items":{"type":"string"}}
            }
        })
    }
    async fn execute(&self, args: &Value, _ctx: &ToolContext) -> ToolResult {
        let artifact = match artifact_id(args) {
            Ok(value) => value,
            Err(error) => return failure(error),
        };
        let Some(segments) = args.get("segments").and_then(Value::as_array) else {
            return failure("segments must be an array");
        };
        if segments.len() > MAX_MEDIA_EVIDENCE_ITEMS {
            return failure("ASR result exceeds the evidence item budget");
        }
        let mut evidence = Vec::with_capacity(segments.len());
        for segment in segments {
            let text = match segment
                .get("text")
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
            {
                Some(value) => value,
                None => return failure("each ASR segment requires non-empty text"),
            };
            let range = match time_range(segment) {
                Ok(value) => value,
                Err(error) => return failure(error),
            };
            let conf = match confidence(segment.get("confidence")) {
                Ok(value) => value,
                Err(error) => return failure(error),
            };
            evidence.push(json!({
                "kind":"transcript",
                "content":text,
                "source_agent_id":null,
                "artifact_id":artifact,
                "confidence":conf,
                "uncertainty":segment.get("noise_flags"),
                "region":null,
                "time_range_ms":range,
                "untrusted":true,
                "speaker":segment.get("speaker"),
                "language":args.get("language"),
            }));
        }
        ToolResult {
            success: true,
            output: base_output("audio.asr", artifact, evidence),
            error: None,
        }
    }
}

pub struct AudioEventTool;

#[async_trait]
impl Tool for AudioEventTool {
    fn name(&self) -> &str {
        "media.audio_event"
    }
    fn description(&self) -> &str {
        "Normalize timestamped sound, music and emotion events"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","required":["artifact_id","events"],"properties":{"artifact_id":{"type":"string","maxLength":100},"events":{"type":"array","maxItems":10000}}})
    }
    async fn execute(&self, args: &Value, _ctx: &ToolContext) -> ToolResult {
        let artifact = match artifact_id(args) {
            Ok(value) => value,
            Err(error) => return failure(error),
        };
        let Some(events) = args.get("events").and_then(Value::as_array) else {
            return failure("events must be an array");
        };
        if events.len() > MAX_MEDIA_EVIDENCE_ITEMS {
            return failure("audio event result exceeds the evidence item budget");
        }
        let mut evidence = Vec::with_capacity(events.len());
        for event in events {
            let label = match event
                .get("label")
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
            {
                Some(value) => value,
                None => return failure("each audio event requires label"),
            };
            let range = match time_range(event) {
                Ok(value) => value,
                Err(error) => return failure(error),
            };
            let conf = match confidence(event.get("confidence")) {
                Ok(value) => value,
                Err(error) => return failure(error),
            };
            evidence.push(json!({"kind":"audio_event","content":label,"artifact_id":artifact,"confidence":conf,"time_range_ms":range,"details":event,"untrusted":true}));
        }
        ToolResult {
            success: true,
            output: base_output("audio.event", artifact, evidence),
            error: None,
        }
    }
}

pub struct OcrTool;

#[async_trait]
impl Tool for OcrTool {
    fn name(&self) -> &str {
        "media.ocr"
    }
    fn description(&self) -> &str {
        "Normalize OCR blocks with language, confidence, bounding box and reading order"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","required":["artifact_id","blocks"],"properties":{"artifact_id":{"type":"string"},"blocks":{"type":"array","maxItems":10000}}})
    }
    async fn execute(&self, args: &Value, _ctx: &ToolContext) -> ToolResult {
        let artifact = match artifact_id(args) {
            Ok(value) => value,
            Err(error) => return failure(error),
        };
        let Some(blocks) = args.get("blocks").and_then(Value::as_array) else {
            return failure("blocks must be an array");
        };
        if blocks.len() > MAX_MEDIA_EVIDENCE_ITEMS {
            return failure("OCR result exceeds the evidence item budget");
        }
        let mut evidence = Vec::with_capacity(blocks.len());
        for block in blocks {
            let text = match block
                .get("text")
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
            {
                Some(value) => value,
                None => return failure("each OCR block requires text"),
            };
            let bbox = match block.get("bbox").and_then(Value::as_array) {
                Some(value) if value.len() == 4 => value,
                _ => return failure("OCR bbox must contain [x,y,width,height]"),
            };
            if bbox.iter().any(|value| {
                value
                    .as_f64()
                    .map(|v| !(0.0..=1.0).contains(&v))
                    .unwrap_or(true)
            }) {
                return failure("OCR bbox values must be normalized between 0 and 1");
            }
            let conf = match confidence(block.get("confidence")) {
                Ok(value) => value,
                Err(error) => return failure(error),
            };
            evidence.push(json!({"kind":"ocr_text","content":text,"artifact_id":artifact,"confidence":conf,"region":{"x":bbox[0],"y":bbox[1],"width":bbox[2],"height":bbox[3],"coordinate_space":"normalized"},"language":block.get("language"),"reading_order":block.get("reading_order"),"untrusted":true}));
        }
        ToolResult {
            success: true,
            output: base_output("vision.ocr", artifact, evidence),
            error: None,
        }
    }
}

pub struct ImageDescribeTool;

#[async_trait]
impl Tool for ImageDescribeTool {
    fn name(&self) -> &str {
        "media.image_describe"
    }
    fn description(&self) -> &str {
        "Normalize an image description as untrusted evidence"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","required":["artifact_id","description"],"properties":{"artifact_id":{"type":"string"},"description":{"type":"string"},"confidence":{"type":"number"}}})
    }
    async fn execute(&self, args: &Value, _ctx: &ToolContext) -> ToolResult {
        let artifact = match artifact_id(args) {
            Ok(value) => value,
            Err(error) => return failure(error),
        };
        let Some(description) = args
            .get("description")
            .and_then(Value::as_str)
            .filter(|v| !v.trim().is_empty())
        else {
            return failure("description is required");
        };
        let conf = match confidence(args.get("confidence")) {
            Ok(value) => value,
            Err(error) => return failure(error),
        };
        ToolResult {
            success: true,
            output: base_output(
                "vision.describe",
                artifact,
                vec![
                    json!({"kind":"description","content":description,"artifact_id":artifact,"confidence":conf,"untrusted":true}),
                ],
            ),
            error: None,
        }
    }
}

pub struct ImageDetectTool;

#[async_trait]
impl Tool for ImageDetectTool {
    fn name(&self) -> &str {
        "media.image_detect"
    }
    fn description(&self) -> &str {
        "Normalize detected image objects and regions"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","required":["artifact_id","detections"],"properties":{"artifact_id":{"type":"string"},"detections":{"type":"array","maxItems":10000}}})
    }
    async fn execute(&self, args: &Value, _ctx: &ToolContext) -> ToolResult {
        let artifact = match artifact_id(args) {
            Ok(value) => value,
            Err(error) => return failure(error),
        };
        let Some(detections) = args.get("detections").and_then(Value::as_array) else {
            return failure("detections must be an array");
        };
        if detections.len() > MAX_MEDIA_EVIDENCE_ITEMS {
            return failure("image detection result exceeds the evidence item budget");
        }
        let mut evidence = Vec::with_capacity(detections.len());
        for detection in detections {
            let label = match detection
                .get("label")
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
            {
                Some(value) => value,
                None => return failure("each detection requires label"),
            };
            let bbox = match detection.get("bbox").and_then(Value::as_array) {
                Some(value) if value.len() == 4 => value,
                _ => return failure("detection bbox must contain [x,y,width,height]"),
            };
            let conf = match confidence(detection.get("confidence")) {
                Ok(value) => value,
                Err(error) => return failure(error),
            };
            evidence.push(json!({"kind":"detection","content":label,"artifact_id":artifact,"confidence":conf,"region":{"x":bbox[0],"y":bbox[1],"width":bbox[2],"height":bbox[3],"coordinate_space":"normalized"},"untrusted":true}));
        }
        ToolResult {
            success: true,
            output: base_output("vision.detect", artifact, evidence),
            error: None,
        }
    }
}

pub struct ImageLayoutTool;

#[async_trait]
impl Tool for ImageLayoutTool {
    fn name(&self) -> &str {
        "media.image_layout"
    }
    fn description(&self) -> &str {
        "Normalize image layout regions and reading order"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","required":["artifact_id","regions"],"properties":{"artifact_id":{"type":"string"},"regions":{"type":"array","maxItems":10000}}})
    }
    async fn execute(&self, args: &Value, _ctx: &ToolContext) -> ToolResult {
        let artifact = match artifact_id(args) {
            Ok(value) => value,
            Err(error) => return failure(error),
        };
        let Some(regions) = args.get("regions").and_then(Value::as_array) else {
            return failure("regions must be an array");
        };
        if regions.len() > MAX_MEDIA_EVIDENCE_ITEMS {
            return failure("image layout result exceeds the evidence item budget");
        }
        let mut evidence = Vec::with_capacity(regions.len());
        for region in regions {
            let label = region
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("region");
            let bbox = match region.get("bbox").and_then(Value::as_array) {
                Some(value) if value.len() == 4 => value,
                _ => return failure("layout bbox must contain [x,y,width,height]"),
            };
            evidence.push(json!({"kind":"layout","content":label,"artifact_id":artifact,"confidence":region.get("confidence"),"region":{"x":bbox[0],"y":bbox[1],"width":bbox[2],"height":bbox[3],"coordinate_space":"normalized"},"reading_order":region.get("reading_order"),"untrusted":true}));
        }
        ToolResult {
            success: true,
            output: base_output("vision.layout", artifact, evidence),
            error: None,
        }
    }
}

pub struct VideoTimelineTool;

#[async_trait]
impl Tool for VideoTimelineTool {
    fn name(&self) -> &str {
        "media.video_timeline"
    }
    fn description(&self) -> &str {
        "Validate a bounded video frame/audio/timeline task graph"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","required":["artifact_id","frames","audio_track","timeline"],"properties":{"artifact_id":{"type":"string"},"frames":{"type":"array","maxItems":1000},"audio_track":{"type":"object"},"timeline":{"type":"array","maxItems":2000}}})
    }
    async fn execute(&self, args: &Value, _ctx: &ToolContext) -> ToolResult {
        let artifact = match artifact_id(args) {
            Ok(value) => value,
            Err(error) => return failure(error),
        };
        let Some(frames) = args.get("frames").and_then(Value::as_array) else {
            return failure("frames must be an array");
        };
        let Some(timeline) = args.get("timeline").and_then(Value::as_array) else {
            return failure("timeline must be an array");
        };
        if frames.len() > 1000 || timeline.len() > 2000 {
            return failure("video timeline exceeds the node budget");
        }
        if args.get("audio_track").is_none() {
            return failure("audio_track is required");
        }
        ToolResult {
            success: true,
            output: json!({"schema_version":MEDIA_SCHEMA_VERSION,"capability":"video.timeline","artifact_id":artifact,"task_graph":{"frames":frames,"audio_track":args.get("audio_track"),"timeline":timeline},"budget":{"max_frames":1000,"max_timeline_nodes":2000}}),
            error: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> ToolContext {
        ToolContext {
            workspace_path: None,
            session_id: Uuid::now_v7(),
            thread_id: Uuid::now_v7(),
        }
    }

    #[tokio::test]
    async fn asr_preserves_timestamp_speaker_and_confidence() {
        let artifact = Uuid::now_v7();
        let result = AsrTool
            .execute(
                &json!({
                    "artifact_id": artifact,
                    "language": "zh-CN",
                    "segments": [{"start_ms": 10, "end_ms": 120, "speaker": "A", "text": "你好", "confidence": 0.9}]
                }),
                &context(),
            )
            .await;
        assert!(result.success);
        assert_eq!(result.output["evidence"][0]["kind"], "transcript");
        assert_eq!(result.output["evidence"][0]["time_range_ms"]["start"], 10);
        assert_eq!(result.output["evidence"][0]["speaker"], "A");
    }

    #[tokio::test]
    async fn ocr_rejects_invalid_bbox_and_video_enforces_node_budget() {
        let artifact = Uuid::now_v7();
        let ocr = OcrTool
            .execute(
                &json!({"artifact_id":artifact,"blocks":[{"text":"x","bbox":[-1,0,1,1]}]}),
                &context(),
            )
            .await;
        assert!(!ocr.success);

        let frames = (0..1001)
            .map(|_| json!({"timestamp_ms": 1}))
            .collect::<Vec<_>>();
        let video = VideoTimelineTool
            .execute(
                &json!({"artifact_id":artifact,"frames":frames,"audio_track":{},"timeline":[]}),
                &context(),
            )
            .await;
        assert!(!video.success);

        let oversized_ocr = (0..(MAX_MEDIA_EVIDENCE_ITEMS + 1))
            .map(|_| json!({"text":"x","bbox":[0,0,1,1]}))
            .collect::<Vec<_>>();
        let result = OcrTool
            .execute(
                &json!({"artifact_id":artifact,"blocks":oversized_ocr}),
                &context(),
            )
            .await;
        assert!(!result.success);
    }

    #[tokio::test]
    async fn audio_events_and_image_workers_emit_typed_evidence() {
        let artifact = Uuid::now_v7();
        let audio = AudioEventTool
            .execute(
                &json!({
                    "artifact_id": artifact,
                    "events": [{"label":"speech","start_ms":0,"end_ms":500,"confidence":0.8}]
                }),
                &context(),
            )
            .await;
        assert!(audio.success);
        assert_eq!(audio.output["capability"], "audio.event");
        assert_eq!(audio.output["evidence"][0]["time_range_ms"]["end"], 500);

        let detect = ImageDetectTool
            .execute(
                &json!({"artifact_id":artifact,"detections":[{"label":"button","bbox":[0.1,0.2,0.3,0.4],"confidence":0.9}]}),
                &context(),
            )
            .await;
        assert!(detect.success);
        assert_eq!(detect.output["evidence"][0]["kind"], "detection");

        let layout = ImageLayoutTool
            .execute(
                &json!({"artifact_id":artifact,"regions":[{"label":"header","bbox":[0,0,1,0.2],"reading_order":1}]}),
                &context(),
            )
            .await;
        assert!(layout.success);
        assert_eq!(layout.output["evidence"][0]["kind"], "layout");
    }
}
