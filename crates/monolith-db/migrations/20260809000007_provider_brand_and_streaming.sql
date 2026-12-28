-- P1 供应商品牌注册表 + Provider/Model 扩展 + 流式分页索引
--
-- 1. provider_brands：后端受控品牌注册表（显示用途，不决定请求协议）
-- 2. providers.brand_id：品牌与协议解耦
-- 3. models.request_headers_json：Model 级自定义 Headers（经过与 Provider 级相同的敏感头过滤）
-- 4. items(thread_id, ordinal DESC)：游标分页复合索引

CREATE TABLE IF NOT EXISTS provider_brands (
    id TEXT PRIMARY KEY NOT NULL,
    display_name TEXT NOT NULL,
    default_protocol TEXT NOT NULL CHECK(default_protocol IN ('openai','anthropic')),
    icon_svg TEXT NOT NULL,
    icon_hash TEXT NOT NULL,
    builtin INTEGER NOT NULL CHECK(builtin IN (0,1)),
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

ALTER TABLE providers ADD COLUMN brand_id TEXT REFERENCES provider_brands(id);

ALTER TABLE models ADD COLUMN request_headers_json TEXT;

CREATE INDEX IF NOT EXISTS idx_items_thread_ordinal_desc ON items(thread_id, ordinal DESC);
CREATE INDEX IF NOT EXISTS idx_items_turn_kind ON items(turn_id, kind, status);