-- P1 Skills：用户级 SKILL.md 元数据（enabled 默认 0）
-- 正文在 ~/.Monolith/skills/<id>/SKILL.md；本表只存开关与风险标记

CREATE TABLE IF NOT EXISTS skills (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 0,
    permission_risk INTEGER NOT NULL DEFAULT 0,
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_skills_name ON skills(name);
