-- P0 Chat/Code 隔离：会话模式字段（'daily' = Chat，'dev' = Code）
--
-- SQLite 的 ALTER TABLE ADD COLUMN 无法附加 CHECK 约束，取值由应用层保证；
-- NOT NULL DEFAULT 'daily' 使已存在行自动回填为 'daily'（历史会话归 Chat）。

ALTER TABLE sessions ADD COLUMN mode TEXT NOT NULL DEFAULT 'daily';
