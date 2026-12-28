//! Provider 和 Tool 指标收集
//!
//! P1-FW-TRACE-004: Provider 延迟、错误率和 Tool 指标

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Provider 指标
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProviderMetrics {
    pub total_requests: u64,
    pub successful_requests: u64,
    pub failed_requests: u64,
    pub total_latency_ms: u64,
    pub min_latency_ms: u64,
    pub max_latency_ms: u64,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
}

impl ProviderMetrics {
    pub fn avg_latency_ms(&self) -> f64 {
        if self.successful_requests == 0 {
            return 0.0;
        }
        self.total_latency_ms as f64 / self.successful_requests as f64
    }

    pub fn error_rate(&self) -> f64 {
        if self.total_requests == 0 {
            return 0.0;
        }
        self.failed_requests as f64 / self.total_requests as f64
    }
}

/// Tool 指标
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolMetrics {
    pub total_calls: u64,
    pub successful_calls: u64,
    pub failed_calls: u64,
    pub total_latency_ms: u64,
    pub approved_calls: u64,
    pub rejected_calls: u64,
}

impl ToolMetrics {
    pub fn avg_latency_ms(&self) -> f64 {
        if self.successful_calls == 0 {
            return 0.0;
        }
        self.total_latency_ms as f64 / self.successful_calls as f64
    }

    pub fn error_rate(&self) -> f64 {
        if self.total_calls == 0 {
            return 0.0;
        }
        self.failed_calls as f64 / self.total_calls as f64
    }
}

/// 指标收集器
pub struct MetricsCollector {
    /// Provider key → metrics
    provider_metrics: Arc<Mutex<HashMap<String, ProviderMetrics>>>,
    /// Tool name → metrics
    tool_metrics: Arc<Mutex<HashMap<String, ToolMetrics>>>,
}

impl MetricsCollector {
    pub fn new() -> Self {
        Self {
            provider_metrics: Arc::new(Mutex::new(HashMap::new())),
            tool_metrics: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 记录 Provider 请求
    pub async fn record_provider_request(
        &self,
        provider_key: &str,
        success: bool,
        latency: Duration,
        input_tokens: u64,
        output_tokens: u64,
    ) {
        let mut metrics = self.provider_metrics.lock().await;
        let entry = metrics.entry(provider_key.to_string()).or_default();

        entry.total_requests += 1;
        if success {
            entry.successful_requests += 1;
            entry.total_latency_ms += latency.as_millis() as u64;
            entry.total_input_tokens += input_tokens;
            entry.total_output_tokens += output_tokens;
            let lat = latency.as_millis() as u64;
            if entry.min_latency_ms == 0 || lat < entry.min_latency_ms {
                entry.min_latency_ms = lat;
            }
            if lat > entry.max_latency_ms {
                entry.max_latency_ms = lat;
            }
        } else {
            entry.failed_requests += 1;
        }
    }

    /// 记录 Tool 调用
    pub async fn record_tool_call(
        &self,
        tool_name: &str,
        success: bool,
        latency: Duration,
        approved: bool,
    ) {
        let mut metrics = self.tool_metrics.lock().await;
        let entry = metrics.entry(tool_name.to_string()).or_default();

        entry.total_calls += 1;
        if approved {
            entry.approved_calls += 1;
        } else {
            entry.rejected_calls += 1;
        }
        if success {
            entry.successful_calls += 1;
            entry.total_latency_ms += latency.as_millis() as u64;
        } else {
            entry.failed_calls += 1;
        }
    }

    /// 获取所有 Provider 指标
    pub async fn provider_metrics(&self) -> HashMap<String, ProviderMetrics> {
        self.provider_metrics.lock().await.clone()
    }

    /// 获取所有 Tool 指标
    pub async fn tool_metrics(&self) -> HashMap<String, ToolMetrics> {
        self.tool_metrics.lock().await.clone()
    }

    /// 获取指标摘要
    pub async fn summary(&self) -> MetricsSummary {
        let providers = self.provider_metrics().await;
        let tools = self.tool_metrics().await;

        let total_provider_requests: u64 = providers.values().map(|m| m.total_requests).sum();
        let total_provider_errors: u64 = providers.values().map(|m| m.failed_requests).sum();
        let total_tool_calls: u64 = tools.values().map(|m| m.total_calls).sum();
        let total_tool_errors: u64 = tools.values().map(|m| m.failed_calls).sum();

        MetricsSummary {
            providers,
            tools,
            total_provider_requests,
            total_provider_errors,
            total_tool_calls,
            total_tool_errors,
        }
    }
}

impl Default for MetricsCollector {
    fn default() -> Self {
        Self::new()
    }
}

/// 指标摘要
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsSummary {
    pub providers: HashMap<String, ProviderMetrics>,
    pub tools: HashMap<String, ToolMetrics>,
    pub total_provider_requests: u64,
    pub total_provider_errors: u64,
    pub total_tool_calls: u64,
    pub total_tool_errors: u64,
}

/// 计时器 — 用于测量操作耗时
pub struct Timer {
    start: Instant,
}

impl Timer {
    pub fn start() -> Self {
        Self {
            start: Instant::now(),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}
