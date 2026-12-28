//! 容错的 SSE (Server-Sent Events) 增量解析器
//!
//! 兼容网关常见的非标准形态，全部按 WHATWG EventSource 语义容错：
//! - `data:` 冒号后空格可有可无（`data:{...}` 与 `data: {...}` 等价）
//! - 事件边界允许 `\n\n`、`\r\n\r\n`、`\r\r` 及混合形态
//! - 一个事件内多条 `data:` 行按规范以 `\n` 拼接
//! - `: ping` 之类注释行忽略
//! - 分块边界可能把 CRLF、字段名甚至 UTF-8 字符截断，解析器内部缓冲
//! - 流结束时缓冲区残留的最后一个未终止事件可通过 `finish()` 取出

/// 单个 SSE 事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// `event:` 字段值；缺省（OpenAI 兼容流通常不发）为 None。
    pub event: Option<String>,
    /// 多行 `data:` 按 `\n` 拼接后的载荷。
    pub data: String,
}

/// 增量 SSE 解析器：`push()` 喂入分块文本，返回其中完整的事件；
/// 流结束后调用 `finish()` 处理未以空行终止的残留事件。
#[derive(Debug, Default)]
pub struct SseParser {
    buffer: String,
    /// 上一分块以 `\r` 结尾时暂存，等待下一分块判断是否为 CRLF 对。
    pending_cr: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// 喂入一个分块，返回其中所有完整事件（可能为空）。
    pub fn push(&mut self, chunk: &str) -> Vec<SseEvent> {
        let mut chunk = chunk;
        if self.pending_cr {
            self.pending_cr = false;
            // 悬置的 \r 与本分块开头的 \n 组成 CRLF；否则按孤立 CR 处理
            if let Some(rest) = chunk.strip_prefix('\n') {
                self.buffer.push('\n');
                chunk = rest;
            } else {
                self.buffer.push('\n');
            }
        }
        let normalized = chunk.replace("\r\n", "\n").replace('\r', "\n");
        // 分块以孤立 \r 结尾（已被 normalize 成 \n）时回退暂存，
        // 防止跨分块的 CRLF 被算成两个换行
        if chunk.ends_with('\r') {
            let mut normalized = normalized;
            normalized.pop();
            self.buffer.push_str(&normalized);
            self.pending_cr = true;
        } else {
            self.buffer.push_str(&normalized);
        }

        let mut events = Vec::new();
        while let Some(pos) = self.buffer.find("\n\n") {
            let raw_event: String = self.buffer.drain(..pos + 2).collect();
            if let Some(event) = parse_event(&raw_event) {
                events.push(event);
            }
        }
        events
    }

    /// 流结束：残留缓冲若包含未终止事件（网关缺最后的空行），照常解析。
    pub fn finish(&mut self) -> Option<SseEvent> {
        if self.pending_cr {
            self.pending_cr = false;
            self.buffer.push('\n');
        }
        let leftover = std::mem::take(&mut self.buffer);
        parse_event(&leftover)
    }
}

fn parse_event(raw: &str) -> Option<SseEvent> {
    let mut event_type: Option<String> = None;
    let mut data_lines: Vec<&str> = Vec::new();
    for line in raw.lines() {
        if line.is_empty() {
            continue;
        }
        // 注释行（如 ": ping"）
        if let Some(rest) = line.strip_prefix(':') {
            let _ = rest;
            continue;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            // 无冒号的行按字段名处理、值为空（规范行为）
            None => (line, ""),
        };
        match field {
            "data" => data_lines.push(value),
            "event" => event_type = Some(value.to_string()),
            _ => {}
        }
    }
    if data_lines.is_empty() && event_type.is_none() {
        return None;
    }
    Some(SseEvent {
        event: event_type,
        data: data_lines.join("\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(chunks: &[&str]) -> Vec<SseEvent> {
        let mut parser = SseParser::new();
        let mut events = Vec::new();
        for chunk in chunks {
            events.extend(parser.push(chunk));
        }
        if let Some(event) = parser.finish() {
            events.push(event);
        }
        events
    }

    #[test]
    fn parses_standard_lf_events_with_done() {
        let events = collect(&["data: {\"a\":1}\n\ndata: [DONE]\n\n"]);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data, "{\"a\":1}");
        assert_eq!(events[1].data, "[DONE]");
    }

    #[test]
    fn parses_crlf_events_including_split_pairs() {
        // 整体 CRLF
        let events = collect(&["data: one\r\n\r\ndata: two\r\n\r\n"]);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data, "one");
        assert_eq!(events[1].data, "two");

        // CRLF 对被分块边界截断（\r 在上一块结尾，\n 在下一块开头）
        let events = collect(&["data: one\r\n\r", "\ndata: two\r\n\r\n"]);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data, "one");
        assert_eq!(events[1].data, "two");
    }

    #[test]
    fn parses_data_without_space_after_colon() {
        let events = collect(&["data:{\"x\":true}\n\n", "data:[DONE]\n\n"]);
        assert_eq!(events[0].data, "{\"x\":true}");
        assert_eq!(events[1].data, "[DONE]");
    }

    #[test]
    fn joins_multi_line_data_with_newline() {
        let events = collect(&["data: line1\ndata: line2\n\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "line1\nline2");
    }

    #[test]
    fn ignores_comment_ping_lines_and_reads_event_field() {
        let events = collect(&[": ping\n\nevent: message_start\ndata: {\"t\":1}\n\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event.as_deref(), Some("message_start"));
        assert_eq!(events[0].data, "{\"t\":1}");
    }

    #[test]
    fn handles_event_split_across_arbitrary_chunk_boundaries() {
        // 在字段名、冒号、payload 中间任意截断
        let events = collect(&["da", "ta", ": {\"choi", "ces\":[]}", "\n", "\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "{\"choices\":[]}");
    }

    #[test]
    fn finish_recovers_unterminated_trailing_event() {
        let mut parser = SseParser::new();
        assert!(parser.push("data: tail-event").is_empty());
        let event = parser.finish().expect("trailing event must be recovered");
        assert_eq!(event.data, "tail-event");
        // finish 后缓冲清空
        assert!(parser.finish().is_none());
    }

    #[test]
    fn cr_only_line_endings_are_tolerated() {
        let events = collect(&["data: legacy\r\r"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "legacy");
    }
}
