-- Backend adaptation: durable collaboration pools, capability revisions,
-- model health and auditable model test metadata.

ALTER TABLE model_capabilities ADD COLUMN revision INTEGER NOT NULL DEFAULT 1;
ALTER TABLE model_capabilities ADD COLUMN stale INTEGER NOT NULL DEFAULT 0 CHECK(stale IN (0,1));

ALTER TABLE provider_test_runs ADD COLUMN test_kind TEXT NOT NULL DEFAULT 'text';
ALTER TABLE provider_test_runs ADD COLUMN raw_response_json TEXT;
ALTER TABLE provider_test_runs ADD COLUMN error_kind TEXT;
ALTER TABLE provider_test_runs ADD COLUMN config_fingerprint TEXT;
ALTER TABLE provider_test_runs ADD COLUMN stale INTEGER NOT NULL DEFAULT 0 CHECK(stale IN (0,1));
ALTER TABLE provider_test_runs ADD COLUMN cancel_requested INTEGER NOT NULL DEFAULT 0 CHECK(cancel_requested IN (0,1));

CREATE TABLE IF NOT EXISTS model_health (
    model_id TEXT PRIMARY KEY NOT NULL REFERENCES models(id) ON DELETE CASCADE,
    score REAL NOT NULL DEFAULT 1.0 CHECK(score >= 0.0 AND score <= 1.0),
    consecutive_failures INTEGER NOT NULL DEFAULT 0,
    circuit_state TEXT NOT NULL CHECK(circuit_state IN ('closed','open','half_open')) DEFAULT 'closed',
    stale INTEGER NOT NULL DEFAULT 0 CHECK(stale IN (0,1)),
    last_error TEXT,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS collaboration_pools (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL UNIQUE,
    description TEXT,
    mode TEXT NOT NULL CHECK(mode IN ('single','parallel','pipeline','debate')) DEFAULT 'pipeline',
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)) DEFAULT 1,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS collaboration_pool_members (
    pool_id TEXT NOT NULL REFERENCES collaboration_pools(id) ON DELETE CASCADE,
    agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK(role IN ('planner','worker','reviewer','merger','custom')),
    capability TEXT,
    priority INTEGER NOT NULL DEFAULT 0,
    cost_weight REAL NOT NULL DEFAULT 1.0,
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)) DEFAULT 1,
    PRIMARY KEY(pool_id, agent_id, role)
);

CREATE TABLE IF NOT EXISTS collaboration_policies (
    pool_id TEXT PRIMARY KEY NOT NULL REFERENCES collaboration_pools(id) ON DELETE CASCADE,
    max_depth INTEGER NOT NULL DEFAULT 3,
    max_parallel_tasks INTEGER NOT NULL DEFAULT 4,
    max_input_tokens INTEGER,
    max_output_tokens INTEGER,
    max_cost_micros INTEGER,
    timeout_ms INTEGER,
    review_threshold REAL NOT NULL DEFAULT 0.6 CHECK(review_threshold >= 0.0 AND review_threshold <= 1.0),
    fallback_policy TEXT NOT NULL CHECK(fallback_policy IN ('next_route','ask_user','fail')) DEFAULT 'next_route'
);

CREATE INDEX IF NOT EXISTS idx_pool_members_capability
    ON collaboration_pool_members(pool_id, capability, enabled, priority);
