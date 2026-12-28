//! 并发控制 — Tool、Provider 和 Agent 的并发上限
//!
//! P1-FW-TOKIO-003: 使用 Semaphore 控制并发
//! P1-FW-HTTP-005: Provider 级限流与熔断状态

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Semaphore};

/// 并发限制配置
#[derive(Debug, Clone)]
pub struct ConcurrencyLimits {
    /// 全局 Tool 并发上限
    pub max_tool_concurrency: usize,
    /// 全局 Provider 并发上限
    pub max_provider_concurrency: usize,
    /// 全局 Agent 并发上限
    pub max_agent_concurrency: usize,
    /// 全局 Model 并发上限
    pub max_model_concurrency: usize,
}

impl Default for ConcurrencyLimits {
    fn default() -> Self {
        Self {
            max_tool_concurrency: 4,
            max_provider_concurrency: 2,
            max_agent_concurrency: 3,
            max_model_concurrency: 2,
        }
    }
}

/// 并发控制器 — 管理 Tool/Provider/Agent 的 Semaphore
pub struct ConcurrencyController {
    tool_sem: Arc<Semaphore>,
    provider_sem: Arc<Semaphore>,
    agent_sem: Arc<Semaphore>,
    model_sem: Arc<Semaphore>,
    provider_keys: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    model_keys: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    pool_keys: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    agent_keys: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    provider_breaker: Arc<CircuitBreaker>,
    model_breaker: Arc<CircuitBreaker>,
    pool_breaker: Arc<CircuitBreaker>,
    provider_rate_limiter: Arc<RateLimiter>,
    model_rate_limiter: Arc<RateLimiter>,
    pool_rate_limiter: Arc<RateLimiter>,
}

impl ConcurrencyController {
    pub fn new(limits: ConcurrencyLimits) -> Self {
        Self {
            tool_sem: Arc::new(Semaphore::new(limits.max_tool_concurrency)),
            provider_sem: Arc::new(Semaphore::new(limits.max_provider_concurrency)),
            agent_sem: Arc::new(Semaphore::new(limits.max_agent_concurrency)),
            model_sem: Arc::new(Semaphore::new(limits.max_model_concurrency)),
            provider_keys: Arc::new(Mutex::new(HashMap::new())),
            model_keys: Arc::new(Mutex::new(HashMap::new())),
            pool_keys: Arc::new(Mutex::new(HashMap::new())),
            agent_keys: Arc::new(Mutex::new(HashMap::new())),
            provider_breaker: Arc::new(CircuitBreaker::new(3, Duration::from_secs(30))),
            model_breaker: Arc::new(CircuitBreaker::new(3, Duration::from_secs(30))),
            pool_breaker: Arc::new(CircuitBreaker::new(3, Duration::from_secs(30))),
            provider_rate_limiter: Arc::new(RateLimiter::new(10.0)),
            model_rate_limiter: Arc::new(RateLimiter::new(10.0)),
            pool_rate_limiter: Arc::new(RateLimiter::new(10.0)),
        }
    }

    /// 获取 Tool 执行许可
    pub async fn acquire_tool(&self) -> tokio::sync::OwnedSemaphorePermit {
        self.tool_sem.clone().acquire_owned().await.unwrap()
    }

    /// 获取 Provider 调用许可
    pub async fn acquire_provider(&self) -> tokio::sync::OwnedSemaphorePermit {
        self.provider_sem.clone().acquire_owned().await.unwrap()
    }

    /// 获取 Agent 执行许可
    pub async fn acquire_agent(&self) -> tokio::sync::OwnedSemaphorePermit {
        self.agent_sem.clone().acquire_owned().await.unwrap()
    }

    pub async fn acquire_provider_key(
        &self,
        provider_key: &str,
        limit: usize,
    ) -> tokio::sync::OwnedSemaphorePermit {
        let semaphore = keyed_semaphore(&self.provider_keys, provider_key, limit).await;
        semaphore.acquire_owned().await.unwrap()
    }

    pub async fn acquire_model_key(
        &self,
        model_key: &str,
        limit: usize,
    ) -> tokio::sync::OwnedSemaphorePermit {
        let semaphore = keyed_semaphore(&self.model_keys, model_key, limit).await;
        semaphore.acquire_owned().await.unwrap()
    }

    pub async fn acquire_pool_key(
        &self,
        pool_key: &str,
        limit: usize,
    ) -> tokio::sync::OwnedSemaphorePermit {
        let semaphore = keyed_semaphore(&self.pool_keys, pool_key, limit).await;
        semaphore.acquire_owned().await.unwrap()
    }

    pub async fn acquire_agent_key(
        &self,
        agent_key: &str,
        limit: usize,
    ) -> tokio::sync::OwnedSemaphorePermit {
        let semaphore = keyed_semaphore(&self.agent_keys, agent_key, limit).await;
        semaphore.acquire_owned().await.unwrap()
    }

    /// 获取一次 Model Call 的全局、Provider、Model、Agent 许可。
    pub async fn acquire_model_call(
        &self,
        provider_key: Option<&str>,
        provider_limit: usize,
        model_key: Option<&str>,
        model_limit: usize,
        pool_key: Option<&str>,
        pool_limit: usize,
        agent_key: Option<&str>,
        agent_limit: usize,
    ) -> ModelCallPermit {
        let global_provider = self.acquire_provider().await;
        let provider = match provider_key {
            Some(key) => Some(self.acquire_provider_key(key, provider_limit).await),
            None => None,
        };
        let global_model = self.model_sem.clone().acquire_owned().await.unwrap();
        let model = match model_key {
            Some(key) => Some(self.acquire_model_key(key, model_limit).await),
            None => None,
        };
        let pool = match pool_key {
            Some(key) => Some(self.acquire_pool_key(key, pool_limit).await),
            None => None,
        };
        let global_agent = self.acquire_agent().await;
        let agent = match agent_key {
            Some(key) => Some(self.acquire_agent_key(key, agent_limit).await),
            None => None,
        };
        ModelCallPermit {
            _global_provider: global_provider,
            _provider: provider,
            _global_model: global_model,
            _model: model,
            _pool: pool,
            _global_agent: global_agent,
            _agent: agent,
        }
    }

    pub async fn allow_provider(&self, provider_key: &str) -> bool {
        self.provider_breaker.allow_request(provider_key).await
    }

    pub async fn record_provider_success(&self, provider_key: &str) {
        self.provider_breaker.record_success(provider_key).await;
    }

    pub async fn record_provider_failure(&self, provider_key: &str) {
        self.provider_breaker.record_failure(provider_key).await;
    }

    pub async fn allow_model(&self, model_key: &str) -> bool {
        self.model_breaker.allow_request(model_key).await
    }

    pub async fn record_model_success(&self, model_key: &str) {
        self.model_breaker.record_success(model_key).await;
    }

    pub async fn record_model_failure(&self, model_key: &str) {
        self.model_breaker.record_failure(model_key).await;
    }

    pub async fn allow_pool(&self, pool_key: &str) -> bool {
        self.pool_breaker.allow_request(pool_key).await
    }

    pub async fn record_pool_success(&self, pool_key: &str) {
        self.pool_breaker.record_success(pool_key).await;
    }

    pub async fn record_pool_failure(&self, pool_key: &str) {
        self.pool_breaker.record_failure(pool_key).await;
    }

    /// Enforce the provider request-rate budget before acquiring concurrency
    /// permits. The bucket is shared by all model calls using this provider.
    pub async fn acquire_provider_rate(&self, provider_key: &str, requests_per_second: f64) {
        self.provider_rate_limiter
            .acquire(provider_key, requests_per_second)
            .await;
    }

    pub async fn acquire_model_rate(&self, model_key: &str, requests_per_second: f64) {
        self.model_rate_limiter
            .acquire(model_key, requests_per_second)
            .await;
    }

    pub async fn acquire_pool_rate(&self, pool_key: &str, requests_per_second: f64) {
        self.pool_rate_limiter
            .acquire(pool_key, requests_per_second)
            .await;
    }
}

pub struct ModelCallPermit {
    _global_provider: tokio::sync::OwnedSemaphorePermit,
    _provider: Option<tokio::sync::OwnedSemaphorePermit>,
    _global_model: tokio::sync::OwnedSemaphorePermit,
    _model: Option<tokio::sync::OwnedSemaphorePermit>,
    _pool: Option<tokio::sync::OwnedSemaphorePermit>,
    _global_agent: tokio::sync::OwnedSemaphorePermit,
    _agent: Option<tokio::sync::OwnedSemaphorePermit>,
}

async fn keyed_semaphore(
    map: &Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    key: &str,
    limit: usize,
) -> Arc<Semaphore> {
    let mut map = map.lock().await;
    map.entry(key.to_string())
        .or_insert_with(|| Arc::new(Semaphore::new(limit.max(1))))
        .clone()
}

/// 熔断状态
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitState {
    /// 正常
    Closed,
    /// 熔断中（拒绝请求）
    Open,
    /// 半开（允许试探请求）
    HalfOpen,
}

/// Provider 级熔断器
pub struct CircuitBreaker {
    /// Provider ID → 熔断状态
    breakers: Arc<Mutex<HashMap<String, BreakerEntry>>>,
    /// 失败阈值
    failure_threshold: u32,
    /// 熔断恢复时间
    recovery_duration: Duration,
}

#[derive(Debug)]
struct BreakerEntry {
    state: CircuitState,
    consecutive_failures: u32,
    last_failure_at: Option<Instant>,
}

impl CircuitBreaker {
    pub fn new(failure_threshold: u32, recovery_duration: Duration) -> Self {
        Self {
            breakers: Arc::new(Mutex::new(HashMap::new())),
            failure_threshold,
            recovery_duration,
        }
    }

    /// 检查是否允许请求
    pub async fn allow_request(&self, provider_key: &str) -> bool {
        let mut breakers = self.breakers.lock().await;
        let entry = breakers
            .entry(provider_key.to_string())
            .or_insert(BreakerEntry {
                state: CircuitState::Closed,
                consecutive_failures: 0,
                last_failure_at: None,
            });

        match entry.state {
            CircuitState::Closed => true,
            CircuitState::Open => {
                // 检查是否到了恢复时间
                if let Some(last) = entry.last_failure_at {
                    if last.elapsed() >= self.recovery_duration {
                        entry.state = CircuitState::HalfOpen;
                        return true;
                    }
                }
                false
            }
            CircuitState::HalfOpen => true,
        }
    }

    /// 记录成功
    pub async fn record_success(&self, provider_key: &str) {
        let mut breakers = self.breakers.lock().await;
        if let Some(entry) = breakers.get_mut(provider_key) {
            entry.consecutive_failures = 0;
            entry.state = CircuitState::Closed;
        }
    }

    /// 记录失败
    pub async fn record_failure(&self, provider_key: &str) {
        let mut breakers = self.breakers.lock().await;
        let entry = breakers
            .entry(provider_key.to_string())
            .or_insert(BreakerEntry {
                state: CircuitState::Closed,
                consecutive_failures: 0,
                last_failure_at: None,
            });

        entry.consecutive_failures += 1;
        entry.last_failure_at = Some(Instant::now());

        if entry.consecutive_failures >= self.failure_threshold {
            entry.state = CircuitState::Open;
            tracing::warn!(
                provider = provider_key,
                failures = entry.consecutive_failures,
                "circuit breaker opened"
            );
        }
    }

    /// 获取当前状态
    pub async fn state(&self, provider_key: &str) -> CircuitState {
        let breakers = self.breakers.lock().await;
        breakers
            .get(provider_key)
            .map(|e| e.state)
            .unwrap_or(CircuitState::Closed)
    }
}

/// Provider 限流器 — 简单的令牌桶
pub struct RateLimiter {
    /// Provider key → 限流状态
    limiters: Arc<Mutex<HashMap<String, TokenBucket>>>,
    /// 每秒允许的请求数
    requests_per_second: f64,
}

#[derive(Debug)]
struct TokenBucket {
    tokens: f64,
    last_refill: Instant,
    capacity: f64,
    requests_per_second: f64,
}

impl RateLimiter {
    pub fn new(requests_per_second: f64) -> Self {
        let requests_per_second = if requests_per_second.is_finite() {
            requests_per_second.max(0.1)
        } else {
            0.1
        };
        Self {
            limiters: Arc::new(Mutex::new(HashMap::new())),
            requests_per_second,
        }
    }

    /// 尝试获取一个令牌，返回是否允许
    pub async fn try_acquire(&self, provider_key: &str, requests_per_second: f64) -> bool {
        let mut limiters = self.limiters.lock().await;
        let now = Instant::now();
        let requests_per_second = if requests_per_second.is_finite() {
            requests_per_second.max(0.1)
        } else {
            self.requests_per_second
        };
        // Keep at least one burst token even for sub-1 req/s policies; a
        // request-rate budget must not make the first request impossible.
        let capacity = requests_per_second.max(1.0);

        let bucket = limiters
            .entry(provider_key.to_string())
            .or_insert(TokenBucket {
                tokens: capacity,
                last_refill: now,
                capacity,
                requests_per_second,
            });

        // 补充令牌
        let elapsed = now.duration_since(bucket.last_refill).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * bucket.requests_per_second).min(bucket.capacity);
        bucket.last_refill = now;
        if (bucket.requests_per_second - requests_per_second).abs() > f64::EPSILON {
            bucket.requests_per_second = requests_per_second;
            bucket.capacity = capacity;
            bucket.tokens = bucket.tokens.min(capacity);
        }

        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    /// 等待直到获取一个令牌
    pub async fn acquire(&self, provider_key: &str, requests_per_second: f64) {
        loop {
            if self.try_acquire(provider_key, requests_per_second).await {
                return;
            }
            // 等待补充
            let wait_ms = (1000.0 / requests_per_second.max(0.1)) as u64;
            tokio::time::sleep(Duration::from_millis(wait_ms.max(10))).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CircuitBreaker, CircuitState, ConcurrencyController, ConcurrencyLimits, RateLimiter,
    };
    use std::time::Duration;

    #[tokio::test]
    async fn keyed_agent_limit_blocks_second_model_call_until_release() {
        let controller = ConcurrencyController::new(ConcurrencyLimits {
            max_tool_concurrency: 2,
            max_provider_concurrency: 2,
            max_agent_concurrency: 2,
            max_model_concurrency: 2,
        });
        let first = controller.acquire_agent_key("agent-a", 1).await;
        assert!(tokio::time::timeout(
            Duration::from_millis(20),
            controller.acquire_agent_key("agent-a", 1)
        )
        .await
        .is_err());
        drop(first);
        assert!(tokio::time::timeout(
            Duration::from_millis(100),
            controller.acquire_agent_key("agent-a", 1)
        )
        .await
        .is_ok());
    }

    #[tokio::test]
    async fn provider_circuit_breaker_cools_down_after_failures() {
        let breaker = CircuitBreaker::new(2, Duration::from_millis(0));
        assert!(breaker.allow_request("provider-a").await);
        breaker.record_failure("provider-a").await;
        breaker.record_failure("provider-a").await;
        assert_eq!(breaker.state("provider-a").await, CircuitState::Open);
        assert!(breaker.allow_request("provider-a").await);
        assert_eq!(breaker.state("provider-a").await, CircuitState::HalfOpen);
        breaker.record_success("provider-a").await;
        assert_eq!(breaker.state("provider-a").await, CircuitState::Closed);
    }

    #[tokio::test]
    async fn model_and_pool_scopes_have_independent_circuit_breakers() {
        let controller = ConcurrencyController::new(ConcurrencyLimits::default());
        for _ in 0..3 {
            controller.record_model_failure("model-a").await;
            controller.record_pool_failure("pool-a").await;
        }
        assert!(!controller.allow_model("model-a").await);
        assert!(!controller.allow_pool("pool-a").await);
        assert!(controller.allow_model("model-b").await);
        assert!(controller.allow_pool("pool-b").await);

        controller.record_model_success("model-a").await;
        controller.record_pool_success("pool-a").await;
        assert!(controller.allow_model("model-a").await);
        assert!(controller.allow_pool("pool-a").await);
    }

    #[tokio::test]
    async fn rate_limiter_applies_per_key_runtime_rate_configuration() {
        let limiter = RateLimiter::new(10.0);
        assert!(limiter.try_acquire("slow-model", 0.1).await);
        assert!(!limiter.try_acquire("slow-model", 0.1).await);
        assert!(limiter.try_acquire("fast-model", 20.0).await);
    }
}
