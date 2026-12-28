-- 精修 §5.3：MCP 服务器持久化（不塞进 providers）
--
-- transport = 'stdio'：command/args_json/env_json 生效
-- transport = 'http' ：url/headers_json 生效（Streamable HTTP；SSE 已过时不做）
-- args_json/env_json/headers_json 为 JSON 编码的数组/对象文本

CREATE TABLE IF NOT EXISTS mcp_servers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    transport TEXT NOT NULL CHECK (transport IN ('stdio', 'http')),
    command TEXT,
    args_json TEXT,
    env_json TEXT,
    url TEXT,
    headers_json TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    timeout_ms INTEGER,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);
