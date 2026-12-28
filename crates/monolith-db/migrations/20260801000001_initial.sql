-- P0 初始 Schema：系统设置、Provider/Model、Credential、Workspace、Session/Thread/Turn/Item

-- ── 系统 ──────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS feature_flags (
    key TEXT PRIMARY KEY NOT NULL,
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
    updated_at_ms INTEGER NOT NULL
);

-- ── Provider / Credential ─────────────────────────────

CREATE TABLE IF NOT EXISTS provider_credentials (
    id TEXT PRIMARY KEY NOT NULL,
    label TEXT NOT NULL,
    keychain_service TEXT NOT NULL,
    keychain_account TEXT NOT NULL,
    secret_last4 TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS providers (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    protocol TEXT NOT NULL CHECK(protocol IN ('openai','anthropic')),
    base_url TEXT NOT NULL,
    credential_id TEXT REFERENCES provider_credentials(id) ON DELETE SET NULL,
    default_headers_json TEXT,
    timeout_ms INTEGER NOT NULL CHECK(timeout_ms > 0),
    max_retries INTEGER NOT NULL CHECK(max_retries >= 0 AND max_retries <= 10),
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    UNIQUE(protocol, base_url, name)
);

CREATE INDEX IF NOT EXISTS idx_providers_enabled ON providers(enabled);

CREATE TABLE IF NOT EXISTS models (
    id TEXT PRIMARY KEY NOT NULL,
    provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
    model_key TEXT NOT NULL,
    display_name TEXT NOT NULL,
    endpoint_mode TEXT NOT NULL CHECK(endpoint_mode IN ('responses','chat_completions','messages','custom')),
    endpoint_path TEXT,
    context_window_tokens INTEGER,
    max_output_tokens INTEGER,
    reasoning_effort TEXT,
    request_overrides_json TEXT,
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    UNIQUE(provider_id, model_key, endpoint_mode, endpoint_path)
);

CREATE INDEX IF NOT EXISTS idx_models_provider ON models(provider_id);

CREATE TABLE IF NOT EXISTS model_capabilities (
    model_id TEXT NOT NULL REFERENCES models(id) ON DELETE CASCADE,
    capability TEXT NOT NULL,
    support_level TEXT NOT NULL CHECK(support_level IN ('supported','unsupported','unknown')),
    source TEXT NOT NULL CHECK(source IN ('user_declared','preset','probe','runtime_observed')),
    confidence REAL,
    checked_at_ms INTEGER NOT NULL,
    PRIMARY KEY(model_id, capability)
);

CREATE TABLE IF NOT EXISTS provider_test_runs (
    id TEXT PRIMARY KEY NOT NULL,
    provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
    model_id TEXT REFERENCES models(id) ON DELETE SET NULL,
    status TEXT NOT NULL CHECK(status IN ('running','success','failed','cancelled')),
    first_token_ms INTEGER,
    total_ms INTEGER,
    tokens_per_second REAL,
    input_tokens INTEGER,
    output_tokens INTEGER,
    output_sample TEXT,
    error_message TEXT,
    started_at_ms INTEGER NOT NULL,
    completed_at_ms INTEGER
);

CREATE INDEX IF NOT EXISTS idx_test_runs_provider ON provider_test_runs(provider_id, started_at_ms DESC);

-- ── Agent ─────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS agents (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    role TEXT NOT NULL CHECK(role IN ('orchestrator','coder','vision','reviewer','researcher','planner','custom')),
    description TEXT,
    default_model_id TEXT REFERENCES models(id) ON DELETE SET NULL,
    system_prompt TEXT,
    is_orchestrator INTEGER NOT NULL CHECK(is_orchestrator IN (0,1)),
    max_parallelism INTEGER NOT NULL DEFAULT 1,
    max_turns INTEGER NOT NULL DEFAULT 25,
    token_budget INTEGER,
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
    config_json TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_tool_grants (
    agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    tool_name TEXT NOT NULL,
    granted_at_ms INTEGER NOT NULL,
    PRIMARY KEY(agent_id, tool_name)
);

CREATE TABLE IF NOT EXISTS agent_routes (
    id TEXT PRIMARY KEY NOT NULL,
    source_agent_id TEXT REFERENCES agents(id) ON DELETE CASCADE,
    capability TEXT NOT NULL,
    target_agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    priority INTEGER NOT NULL DEFAULT 0,
    condition_json TEXT,
    fallback_policy TEXT NOT NULL CHECK(fallback_policy IN ('fail','next_route','ask_user')),
    max_attempts INTEGER NOT NULL DEFAULT 1,
    timeout_ms INTEGER,
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_agent_routes_lookup ON agent_routes(source_agent_id, capability, enabled, priority);

-- ── Workspace ─────────────────────────────────────────

CREATE TABLE IF NOT EXISTS workspaces (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    root_path TEXT NOT NULL,
    trust_level TEXT NOT NULL DEFAULT 'untrusted',
    is_default INTEGER NOT NULL CHECK(is_default IN (0,1)),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS workspace_rules (
    id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    rule_type TEXT NOT NULL,
    content TEXT NOT NULL,
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

-- ── Session / Thread / Turn / Item ────────────────────

CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT REFERENCES workspaces(id) ON DELETE SET NULL,
    root_thread_id TEXT,
    title TEXT NOT NULL DEFAULT 'New Session',
    preview TEXT,
    status TEXT NOT NULL CHECK(status IN ('active','idle','completed','failed')) DEFAULT 'active',
    default_agent_id TEXT REFERENCES agents(id) ON DELETE SET NULL,
    is_pinned INTEGER NOT NULL CHECK(is_pinned IN (0,1)) DEFAULT 0,
    is_archived INTEGER NOT NULL CHECK(is_archived IN (0,1)) DEFAULT 0,
    is_deleted INTEGER NOT NULL CHECK(is_deleted IN (0,1)) DEFAULT 0,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    recency_at_ms INTEGER NOT NULL,
    archived_at_ms INTEGER
);

CREATE INDEX IF NOT EXISTS idx_sessions_sidebar ON sessions(is_archived, is_pinned DESC, recency_at_ms DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_sessions_workspace ON sessions(workspace_id, is_archived, recency_at_ms DESC, id DESC);

CREATE TABLE IF NOT EXISTS threads (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    parent_thread_id TEXT REFERENCES threads(id) ON DELETE SET NULL,
    forked_from_thread_id TEXT REFERENCES threads(id) ON DELETE SET NULL,
    forked_from_item_id TEXT,
    agent_id TEXT REFERENCES agents(id) ON DELETE SET NULL,
    kind TEXT NOT NULL CHECK(kind IN ('root','subagent','fork','review')),
    status TEXT NOT NULL CHECK(status IN ('queued','running','waiting_approval','waiting_input','completed','failed','cancelled','interrupted')),
    cwd TEXT,
    worktree_path TEXT,
    git_branch TEXT,
    git_sha TEXT,
    history_mode TEXT NOT NULL DEFAULT 'paginated',
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    recency_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_threads_session ON threads(session_id, recency_at_ms DESC);
CREATE INDEX IF NOT EXISTS idx_threads_parent ON threads(parent_thread_id, status);

CREATE TABLE IF NOT EXISTS turns (
    id TEXT PRIMARY KEY NOT NULL,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('running','completed','failed','cancelled','interrupted')),
    error_code TEXT,
    error_json TEXT,
    started_at_ms INTEGER NOT NULL,
    completed_at_ms INTEGER,
    duration_ms INTEGER,
    first_user_item_id TEXT,
    final_agent_item_id TEXT,
    UNIQUE(thread_id, ordinal)
);

CREATE INDEX IF NOT EXISTS idx_turns_thread ON turns(thread_id, ordinal);

CREATE TABLE IF NOT EXISTS items (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('message','reasoning_summary','tool_call','tool_result','approval','file_change','agent_task','agent_message','error','checkpoint')),
    role TEXT CHECK(role IN ('user','assistant','tool','system','agent') OR role IS NULL),
    phase TEXT NOT NULL CHECK(phase IN ('commentary','final','analysis_summary','none')) DEFAULT 'none',
    status TEXT NOT NULL CHECK(status IN ('streaming','completed','failed','cancelled')) DEFAULT 'completed',
    content_json TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    UNIQUE(thread_id, ordinal)
);

CREATE INDEX IF NOT EXISTS idx_items_thread ON items(thread_id, turn_id, ordinal);
CREATE INDEX IF NOT EXISTS idx_items_session ON items(session_id, updated_at_ms DESC);

CREATE TABLE IF NOT EXISTS item_parts (
    id TEXT PRIMARY KEY NOT NULL,
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    part_type TEXT NOT NULL CHECK(part_type IN ('text','image','audio','file_ref','code_ref','json')),
    text_content TEXT,
    artifact_id TEXT,
    mime_type TEXT,
    metadata_json TEXT,
    UNIQUE(item_id, ordinal)
);

-- ── Agent Run / Model Call ────────────────────────────

CREATE TABLE IF NOT EXISTS agent_runs (
    id TEXT PRIMARY KEY NOT NULL,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    agent_id TEXT REFERENCES agents(id) ON DELETE SET NULL,
    status TEXT NOT NULL CHECK(status IN ('running','completed','failed','cancelled','interrupted')),
    started_at_ms INTEGER NOT NULL,
    completed_at_ms INTEGER,
    error_json TEXT
);

CREATE INDEX IF NOT EXISTS idx_agent_runs_turn ON agent_runs(turn_id);

CREATE TABLE IF NOT EXISTS run_events (
    id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT NOT NULL REFERENCES agent_runs(id) ON DELETE CASCADE,
    sequence INTEGER NOT NULL,
    event_type TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    UNIQUE(run_id, sequence)
);

CREATE INDEX IF NOT EXISTS idx_run_events_run ON run_events(run_id, sequence);

CREATE TABLE IF NOT EXISTS model_calls (
    id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT NOT NULL REFERENCES agent_runs(id) ON DELETE CASCADE,
    provider_id TEXT NOT NULL,
    model_id TEXT NOT NULL,
    provider_name TEXT NOT NULL,
    model_key TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('running','completed','failed','cancelled')),
    started_at_ms INTEGER NOT NULL,
    completed_at_ms INTEGER,
    first_token_ms INTEGER,
    input_tokens INTEGER,
    output_tokens INTEGER,
    cache_read_tokens INTEGER,
    cache_write_tokens INTEGER,
    finish_reason TEXT,
    error_kind TEXT,
    error_message TEXT,
    retry_seq INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_model_calls_run ON model_calls(run_id);

-- ── Tool Calls / Approvals ────────────────────────────

CREATE TABLE IF NOT EXISTS tool_calls (
    id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT NOT NULL REFERENCES agent_runs(id) ON DELETE CASCADE,
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    tool_name TEXT NOT NULL,
    arguments_json TEXT NOT NULL,
    risk_level TEXT NOT NULL CHECK(risk_level IN ('read_only','low','medium','high','critical')),
    approval_id TEXT,
    status TEXT NOT NULL CHECK(status IN ('pending','approved','rejected','running','completed','failed','cancelled')),
    started_at_ms INTEGER NOT NULL,
    completed_at_ms INTEGER,
    result_json TEXT,
    error_json TEXT
);

CREATE TABLE IF NOT EXISTS approvals (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    tool_call_id TEXT,
    approval_type TEXT NOT NULL,
    risk_level TEXT NOT NULL CHECK(risk_level IN ('read_only','low','medium','high','critical')),
    request_json TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('pending','approved','rejected','expired')) DEFAULT 'pending',
    decision_scope TEXT NOT NULL CHECK(decision_scope IN ('once','turn','session','workspace')) DEFAULT 'once',
    decided_at_ms INTEGER,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

-- ── Agent Tasks ───────────────────────────────────────

CREATE TABLE IF NOT EXISTS agent_tasks (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    creator_thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    assignee_agent_id TEXT REFERENCES agents(id) ON DELETE SET NULL,
    assignee_thread_id TEXT REFERENCES threads(id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    description TEXT,
    required_capability TEXT,
    status TEXT NOT NULL CHECK(status IN ('queued','running','completed','failed','cancelled')),
    priority INTEGER NOT NULL DEFAULT 0,
    result_item_id TEXT,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_task_dependencies (
    task_id TEXT NOT NULL REFERENCES agent_tasks(id) ON DELETE CASCADE,
    depends_on_task_id TEXT NOT NULL REFERENCES agent_tasks(id) ON DELETE CASCADE,
    PRIMARY KEY(task_id, depends_on_task_id)
);

CREATE TABLE IF NOT EXISTS agent_messages (
    id TEXT PRIMARY KEY NOT NULL,
    task_id TEXT NOT NULL REFERENCES agent_tasks(id) ON DELETE CASCADE,
    direction TEXT NOT NULL CHECK(direction IN ('to_subagent','from_subagent')),
    content_json TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
);

-- ── Artifacts / File Changes ──────────────────────────

CREATE TABLE IF NOT EXISTS artifacts (
    id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT REFERENCES workspaces(id) ON DELETE SET NULL,
    sha256 TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    storage_path TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS file_changes (
    id TEXT PRIMARY KEY NOT NULL,
    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    file_path TEXT NOT NULL,
    change_type TEXT NOT NULL CHECK(change_type IN ('create','modify','delete','rename')),
    old_path TEXT,
    diff_text TEXT,
    sha_before TEXT,
    sha_after TEXT,
    is_accepted INTEGER NOT NULL CHECK(is_accepted IN (0,1)) DEFAULT 0,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS checkpoints (
    id TEXT PRIMARY KEY NOT NULL,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    git_sha TEXT,
    label TEXT,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS session_summaries (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    summary_text TEXT NOT NULL,
    covered_from_ordinal INTEGER NOT NULL,
    covered_to_ordinal INTEGER NOT NULL,
    model_id TEXT,
    created_at_ms INTEGER NOT NULL
);

-- ── Usage ─────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS usage_records (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT REFERENCES sessions(id) ON DELETE SET NULL,
    thread_id TEXT REFERENCES threads(id) ON DELETE SET NULL,
    run_id TEXT REFERENCES agent_runs(id) ON DELETE SET NULL,
    model_call_id TEXT REFERENCES model_calls(id) ON DELETE SET NULL,
    provider_id TEXT NOT NULL,
    model_id TEXT NOT NULL,
    input_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    cache_read_tokens INTEGER,
    cache_write_tokens INTEGER,
    estimated_cost_micros INTEGER,
    latency_ms INTEGER,
    recorded_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_usage_session ON usage_records(session_id, recorded_at_ms);
CREATE INDEX IF NOT EXISTS idx_usage_model ON usage_records(provider_id, model_id, recorded_at_ms);