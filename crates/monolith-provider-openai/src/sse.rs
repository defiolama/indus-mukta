//! SSE (Server-Sent Events) 解析器
//!
//! 解析 `data: {json}\n\n` 格式的流式响应

use futures_util::StreamExt;
use reqwest::Response;
use std::pin::Pin;
use tokio::sync::mpsc;

/// SSE 事件
pub struct SseEvent {
    pub data: String,
}

/// 从 HTTP Response 提取 SSE 事件流
pub async fn parse_sse_stream(response: Response, tx: mpsc::Sender<String>) -> Result<(), String> {
    let mut stream = response.bytes_stream();

    let mut buffer = String::new();

    while let Some(chunk_result) = stream.next().await {
        match chunk_result {
            Ok(chunk) => {
                let text = String::from_utf8_lossy(&chunk);
                buffer.push_str(&text);

                // 按 \n\n 分割 SSE 事件
                while let Some(pos) = buffer.find("\n\n") {
                    let event_str = buffer[..pos].to_string();
                    buffer = buffer[pos + 2..].to_string();

                    for line in event_str.lines() {
                        if let Some(data) = line.strip_prefix("data: ") {
                            if data.trim() == "[DONE]" {
                                let _ = tx.send("[DONE]".to_string()).await;
                                return Ok(());
                            }
                            let _ = tx.send(data.to_string()).await;
                        }
                    }
                }
            }
            Err(e) => {
                return Err(format!("stream error: {}", e));
            }
        }
    }

    Ok(())
}
