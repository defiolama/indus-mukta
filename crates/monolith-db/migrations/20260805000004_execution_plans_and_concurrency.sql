-- Durable collaboration execution plans and provider/model concurrency knobs.
ALTER TABLE providers ADD COLUMN max_parallelism INTEGER NOT NULL DEFAULT 2;
ALTER TABLE models ADD COLUMN max_parallelism INTEGER NOT NULL DEFAULT 2;

CREATE TABLE IF NOT EXISTS execution_plans (
    id TEXT PRIMARY KEY NOT NULL,
    pool_id TEXT REFERENCES collaboration_pools(id) ON DELETE SET NULL,
    session_id TEXT REFERENCES sessions(id) ON DELETE CASCADE,
    creator_thread_id TEXT REFERENCES threads(id) ON DELETE SET NULL,
    required_capabilities_json TEXT NOT NULL,
    nodes_json TEXT NOT NULL,
    merge_strategy TEXT NOT NULL,
    mode TEXT NOT NULL CHECK(mode IN ('single','parallel','pipeline','debate')),
    status TEXT NOT NULL CHECK(status IN ('planned','running','completed','failed','cancelled')),
    error TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_execution_plans_session
    ON execution_plans(session_id, created_at_ms DESC);
CREATE INDEX IF NOT EXISTS idx_execution_plans_pool
    ON execution_plans(pool_id, created_at_ms DESC);
