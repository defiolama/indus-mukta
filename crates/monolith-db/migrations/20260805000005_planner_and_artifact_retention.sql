-- Durable planner artifacts and configurable media retention.

ALTER TABLE artifacts ADD COLUMN retention_until_ms INTEGER;

CREATE INDEX IF NOT EXISTS idx_artifacts_retention
    ON artifacts(retention_until_ms, created_at_ms);

CREATE TABLE IF NOT EXISTS planner_plans (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT REFERENCES sessions(id) ON DELETE CASCADE,
    creator_thread_id TEXT REFERENCES threads(id) ON DELETE SET NULL,
    request_json TEXT NOT NULL,
    plan_json TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('planned','running','completed','failed','cancelled')),
    error TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_planner_plans_session
    ON planner_plans(session_id, created_at_ms DESC);
