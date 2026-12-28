-- items.status 放开 'interrupted'（§6.5 / §17.3 第 3 条）
--
-- 背景：恢复扫描需要把"工具调用已开始但无结果"的孤儿 tool_call 直接标记为
-- 真实中断态 interrupted（此前借用 failed），消除时间线"无结果记录"中性态。
-- SQLite 无法修改 CHECK 约束，必须重建 items 表。
--
-- 方案说明（在 sqlx 的迁移事务内执行，外键保持开启，全程原子）：
-- items 被 item_parts / tool_calls / file_changes 三个子表以
-- ON DELETE CASCADE 引用，直接 DROP items 会触发隐式 DELETE 级联清空子表。
-- 因此按以下顺序在同一事务内重建四张表：
--   1. 建 items_rebuilt（唯一差异：status CHECK 增加 'interrupted'）并整表拷贝；
--   2. 三个子表各自重建为 *_rebuilt（外键改指 items_rebuilt）、整表拷贝后
--      DROP 旧子表（子表是叶子表，DROP 不会级联任何其他表）；
--   3. DROP 旧 items（此时已无表引用它，隐式 DELETE 不再级联）；
--   4. RENAME items_rebuilt → items（SQLite ≥3.25 会自动把三个 *_rebuilt
--      子表外键定义中的 items_rebuilt 改写为 items）；
--   5. 三个子表 RENAME 回规范名；
--   6. 重建 items 的四个索引（0001 两个 + 0007 两个；子表无独立索引，
--      UNIQUE 约束随建表语句保留）。
-- 除 items.status CHECK 外，所有列、约束、默认值与 0001 逐字一致；
-- 数据逐列拷贝，不做任何值改写。

CREATE TABLE items_rebuilt (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('message','reasoning_summary','tool_call','tool_result','approval','file_change','agent_task','agent_message','error','checkpoint')),
    role TEXT CHECK(role IN ('user','assistant','tool','system','agent') OR role IS NULL),
    phase TEXT NOT NULL CHECK(phase IN ('commentary','final','analysis_summary','none')) DEFAULT 'none',
    status TEXT NOT NULL CHECK(status IN ('streaming','completed','failed','cancelled','interrupted')) DEFAULT 'completed',
    content_json TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    UNIQUE(thread_id, ordinal)
);

INSERT INTO items_rebuilt (id, session_id, thread_id, turn_id, ordinal, kind, role, phase, status, content_json, created_at_ms, updated_at_ms)
    SELECT id, session_id, thread_id, turn_id, ordinal, kind, role, phase, status, content_json, created_at_ms, updated_at_ms
    FROM items;

CREATE TABLE item_parts_rebuilt (
    id TEXT PRIMARY KEY NOT NULL,
    item_id TEXT NOT NULL REFERENCES items_rebuilt(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    part_type TEXT NOT NULL CHECK(part_type IN ('text','image','audio','file_ref','code_ref','json')),
    text_content TEXT,
    artifact_id TEXT,
    mime_type TEXT,
    metadata_json TEXT,
    UNIQUE(item_id, ordinal)
);

INSERT INTO item_parts_rebuilt (id, item_id, ordinal, part_type, text_content, artifact_id, mime_type, metadata_json)
    SELECT id, item_id, ordinal, part_type, text_content, artifact_id, mime_type, metadata_json
    FROM item_parts;

DROP TABLE item_parts;

CREATE TABLE tool_calls_rebuilt (
    id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT NOT NULL REFERENCES agent_runs(id) ON DELETE CASCADE,
    item_id TEXT NOT NULL REFERENCES items_rebuilt(id) ON DELETE CASCADE,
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

INSERT INTO tool_calls_rebuilt (id, run_id, item_id, tool_name, arguments_json, risk_level, approval_id, status, started_at_ms, completed_at_ms, result_json, error_json)
    SELECT id, run_id, item_id, tool_name, arguments_json, risk_level, approval_id, status, started_at_ms, completed_at_ms, result_json, error_json
    FROM tool_calls;

DROP TABLE tool_calls;

CREATE TABLE file_changes_rebuilt (
    id TEXT PRIMARY KEY NOT NULL,
    item_id TEXT NOT NULL REFERENCES items_rebuilt(id) ON DELETE CASCADE,
    file_path TEXT NOT NULL,
    change_type TEXT NOT NULL CHECK(change_type IN ('create','modify','delete','rename')),
    old_path TEXT,
    diff_text TEXT,
    sha_before TEXT,
    sha_after TEXT,
    is_accepted INTEGER NOT NULL CHECK(is_accepted IN (0,1)) DEFAULT 0,
    created_at_ms INTEGER NOT NULL
);

INSERT INTO file_changes_rebuilt (id, item_id, file_path, change_type, old_path, diff_text, sha_before, sha_after, is_accepted, created_at_ms)
    SELECT id, item_id, file_path, change_type, old_path, diff_text, sha_before, sha_after, is_accepted, created_at_ms
    FROM file_changes;

DROP TABLE file_changes;

DROP TABLE items;

ALTER TABLE items_rebuilt RENAME TO items;
ALTER TABLE item_parts_rebuilt RENAME TO item_parts;
ALTER TABLE tool_calls_rebuilt RENAME TO tool_calls;
ALTER TABLE file_changes_rebuilt RENAME TO file_changes;

CREATE INDEX IF NOT EXISTS idx_items_thread ON items(thread_id, turn_id, ordinal);
CREATE INDEX IF NOT EXISTS idx_items_session ON items(session_id, updated_at_ms DESC);
CREATE INDEX IF NOT EXISTS idx_items_thread_ordinal_desc ON items(thread_id, ordinal DESC);
CREATE INDEX IF NOT EXISTS idx_items_turn_kind ON items(turn_id, kind, status);
