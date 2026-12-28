-- Durable Agent Task execution metadata.
ALTER TABLE agent_tasks ADD COLUMN metadata_json TEXT;
ALTER TABLE agent_tasks ADD COLUMN started_at_ms INTEGER;
ALTER TABLE agent_tasks ADD COLUMN completed_at_ms INTEGER;

CREATE INDEX IF NOT EXISTS idx_agent_tasks_status_priority
    ON agent_tasks(status, priority, created_at_ms);
