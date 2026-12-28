//! Session / Thread / Turn / Item Repository

use monolith_domain::ids::*;
use monolith_domain::session::*;
use sqlx::{sqlite::SqlitePool, Row};
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

/// 词法规范化工作区路径（不访问文件系统、不解析符号链接）：
/// - 相对路径基于进程当前目录绝对化；
/// - 折叠重复分隔符、去掉 `.`、按词法解析 `..`；
/// - 统一为平台原生分隔符（Windows 为 `\`）；
/// - 去掉尾部分隔符（`C:\`、`/` 这类根路径除外）。
pub fn normalize_workspace_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let path = Path::new(trimmed);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };

    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            // 词法上解析 `..`（到达根/盘符前缀时 pop 为 no-op，与 `C:\..` = `C:\` 一致）
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }

    let mut text = normalized.to_string_lossy().into_owned();
    while text.len() > 1
        && (text.ends_with('/') || text.ends_with('\\'))
        && !text.ends_with(":\\")
        && !text.ends_with(":/")
    {
        text.pop();
    }
    text
}

/// 工作区路径的比较键：Windows 文件系统大小写不敏感，统一转小写比较；
/// 其他平台原样比较。
pub fn workspace_path_key(normalized: &str) -> String {
    if cfg!(windows) {
        normalized.to_lowercase()
    } else {
        normalized.to_string()
    }
}

/// 工作区显示名 = 规范化路径的末段（盘符根等无末段时退回完整路径）
fn workspace_display_name(normalized: &str) -> String {
    Path::new(normalized)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| normalized.to_string())
}

/// Turn 级历史用量行（精修 §8.1）：usage_records 无 turn_id 列，经
/// agent_runs.turn_id JOIN 聚合到 turn；completed_at_ms / duration_ms 取自 turns。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnUsageRow {
    pub turn_id: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub completed_at_ms: Option<i64>,
    pub duration_ms: Option<i64>,
}

pub struct SessionRepository {
    pool: SqlitePool,
}

impl SessionRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// 获取只读 pool 引用（供其他模块执行辅助查询）
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// 获取 pool 克隆（供 monolith-agent 执行 UPDATE）
    pub fn pool_for_update(&self) -> SqlitePool {
        self.pool.clone()
    }

    // ── Session ──────────────────────────────────────

    pub async fn create_session(
        &self,
        workspace_id: Option<Uuid>,
        title: &str,
        default_agent_id: Option<Uuid>,
    ) -> anyhow::Result<Session> {
        self.create_session_with_mode(workspace_id, title, default_agent_id, "daily")
            .await
    }

    /// [`Self::create_session`] 变体：显式指定会话 mode
    /// （"daily" = Chat，"dev" = Code），供 IPC create_session 传入前端模式。
    pub async fn create_session_with_mode(
        &self,
        workspace_id: Option<Uuid>,
        title: &str,
        default_agent_id: Option<Uuid>,
        mode: &str,
    ) -> anyhow::Result<Session> {
        let id = new_id();
        let now = now_ms();

        // 插入 Session。workspace_id 经标量子查询在同一条 INSERT 内解引用：
        // 行存在 → 取其 id；行已不存在（如「从侧栏移除」删行后前端仍缓存旧 id，
        // 缺陷 B 的真机链路）→ 子查询得 NULL，自动降级为独立会话。相比
        // 「先 SELECT 校验再 INSERT」，这里不存在校验与插入之间的删除窗口，
        // 任何输入都不会再把「FOREIGN KEY constraint failed (code 787)」
        // 原始数据库错误抛给调用方/前端。
        sqlx::query(
            r#"INSERT INTO sessions (id, workspace_id, root_thread_id, title, preview, status, mode, default_agent_id, is_pinned, is_archived, is_deleted, created_at_ms, updated_at_ms, recency_at_ms, archived_at_ms)
               VALUES (?, (SELECT id FROM workspaces WHERE id = ?), NULL, ?, NULL, 'active', ?, ?, 0, 0, 0, ?, ?, ?, NULL)"#,
        )
        .bind(id.to_string())
        .bind(workspace_id.map(|w| w.to_string()))
        .bind(title)
        .bind(mode)
        .bind(default_agent_id.map(|a| a.to_string()))
        .bind(now)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        // 创建 Root Thread
        let thread_id = new_id();
        sqlx::query(
            r#"INSERT INTO threads (id, session_id, parent_thread_id, forked_from_thread_id, forked_from_item_id, agent_id, kind, status, cwd, worktree_path, git_branch, git_sha, history_mode, created_at_ms, updated_at_ms, recency_at_ms)
               VALUES (?, ?, NULL, NULL, NULL, ?, 'root', 'queued', NULL, NULL, NULL, NULL, 'paginated', ?, ?, ?)"#,
        )
        .bind(thread_id.to_string())
        .bind(id.to_string())
        .bind(default_agent_id.map(|a| a.to_string()))
        .bind(now)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        // 回填 root_thread_id
        sqlx::query("UPDATE sessions SET root_thread_id = ? WHERE id = ?")
            .bind(thread_id.to_string())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;

        let session = self
            .get_session(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("session not found after insert"))?;
        // 请求绑定了 workspace 但落库为 NULL ⇒ 上面的子查询发现行缺失，已降级
        if let Some(requested) = workspace_id {
            if session.workspace_id.is_none() {
                tracing::warn!(
                    workspace_id = %requested,
                    session_id = %id,
                    "create_session: workspace row does not exist (possibly deleted); degraded to standalone session (workspace_id=NULL)"
                );
            }
        }
        Ok(session)
    }

    pub async fn get_session(&self, id: Uuid) -> anyhow::Result<Option<Session>> {
        let row = sqlx::query("SELECT * FROM sessions WHERE id = ? AND is_deleted = 0")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_session(&r)).transpose()
    }

    pub async fn list_sessions(
        &self,
        workspace_id: Option<Uuid>,
        limit: u32,
        offset: u32,
    ) -> anyhow::Result<Vec<Session>> {
        let rows = if let Some(wid) = workspace_id {
            sqlx::query(
                "SELECT * FROM sessions WHERE is_deleted = 0 AND workspace_id = ? ORDER BY is_archived, is_pinned DESC, recency_at_ms DESC LIMIT ? OFFSET ?",
            )
            .bind(wid.to_string())
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query(
                "SELECT * FROM sessions WHERE is_deleted = 0 ORDER BY is_archived, is_pinned DESC, recency_at_ms DESC LIMIT ? OFFSET ?",
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?
        };

        rows.iter().map(row_to_session).collect()
    }

    pub async fn rename_session(&self, id: Uuid, title: &str) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query("UPDATE sessions SET title = ?, updated_at_ms = ? WHERE id = ?")
            .bind(title)
            .bind(now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn toggle_pinned(&self, id: Uuid, pinned: bool) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query("UPDATE sessions SET is_pinned = ?, updated_at_ms = ? WHERE id = ?")
            .bind(pinned as i64)
            .bind(now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn archive_session(&self, id: Uuid, archived: bool) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query("UPDATE sessions SET is_archived = ?, archived_at_ms = ?, updated_at_ms = ? WHERE id = ?")
            .bind(archived as i64)
            .bind(if archived { Some(now) } else { None })
            .bind(now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn soft_delete_session(&self, id: Uuid) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query("UPDATE sessions SET is_deleted = 1, updated_at_ms = ? WHERE id = ?")
            .bind(now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn touch_recency(&self, id: Uuid) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query("UPDATE sessions SET recency_at_ms = ?, updated_at_ms = ? WHERE id = ?")
            .bind(now)
            .bind(now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ── Workspace ────────────────────────────────────

    /// 按 root_path upsert 工作区行，返回（已存在或新建的）工作区 id。
    ///
    /// 路径先经 [`normalize_workspace_path`] 词法规范化；与已有行比较使用
    /// [`workspace_path_key`]（Windows 大小写不敏感）。二次 upsert 命中已有行,
    /// 不产生重复。大小写不敏感比较在 Rust 侧完成——SQLite 的 LOWER/NOCASE
    /// 仅覆盖 ASCII，而 workspaces 行数（用户打开过的目录）很小,全量取回可接受。
    pub async fn upsert_workspace_by_root_path(&self, raw_path: &str) -> anyhow::Result<Uuid> {
        let normalized = normalize_workspace_path(raw_path);
        if normalized.is_empty() {
            anyhow::bail!("workspace root path is empty");
        }
        let key = workspace_path_key(&normalized);

        let rows = sqlx::query("SELECT id, root_path FROM workspaces")
            .fetch_all(&self.pool)
            .await?;
        for row in &rows {
            let existing: String = row.try_get("root_path")?;
            if workspace_path_key(&normalize_workspace_path(&existing)) == key {
                return Ok(Uuid::parse_str(row.try_get::<String, _>("id")?.as_str())?);
            }
        }

        let id = new_id();
        let now = now_ms();
        sqlx::query(
            r#"INSERT INTO workspaces (id, name, root_path, trust_level, is_default, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, 'untrusted', 0, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(workspace_display_name(&normalized))
        .bind(&normalized)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(id)
    }

    /// 按 id 读取工作区完整行（register_workspace 返回值用）
    pub async fn get_workspace(&self, id: Uuid) -> anyhow::Result<Option<Workspace>> {
        let row = sqlx::query("SELECT * FROM workspaces WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.map(|r| row_to_workspace(&r)).transpose()
    }

    /// 回填 sessions.workspace_id：仅当当前为 NULL 时写入，已有归属不覆盖。
    /// 返回是否实际写入。
    pub async fn backfill_session_workspace(
        &self,
        session_id: Uuid,
        workspace_id: Uuid,
    ) -> anyhow::Result<bool> {
        let now = now_ms();
        let result = sqlx::query(
            "UPDATE sessions SET workspace_id = ?, updated_at_ms = ? WHERE id = ? AND workspace_id IS NULL AND is_deleted = 0",
        )
        .bind(workspace_id.to_string())
        .bind(now)
        .bind(session_id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// 首条消息的工作区归属一步到位：workspaces upsert（匹配规则同
    /// [`Self::upsert_workspace_by_root_path`]）、可选显示名覆盖（Home 回退场景
    /// 固定命名「Home」）、sessions.workspace_id 回填（仅 NULL 时写入），全部在
    /// 同一事务内完成。被引用的 workspaces 行先于引用方 sessions 写入且原子提交，
    /// 中途不存在「引用了尚未/不再存在的行」的窗口——此前 upsert 与回填是两条
    /// 各自提交的语句，其间工作区行被并发删除（如侧栏「从侧栏移除」）会让回填
    /// 触发 sessions.workspace_id → workspaces.id 外键失败（SQLite code 787）。
    ///
    /// 返回 (workspace_id, 本次是否实际回填)。会话已有归属时不覆盖，返回 false。
    pub async fn bind_session_workspace_by_root_path(
        &self,
        session_id: Uuid,
        raw_path: &str,
        display_name: Option<&str>,
    ) -> anyhow::Result<(Uuid, bool)> {
        let normalized = normalize_workspace_path(raw_path);
        if normalized.is_empty() {
            anyhow::bail!("workspace root path is empty");
        }
        let key = workspace_path_key(&normalized);
        let now = now_ms();

        let mut tx = self.pool.begin().await?;

        // 大小写不敏感匹配在 Rust 侧完成（理由见 upsert_workspace_by_root_path）
        let rows = sqlx::query("SELECT id, root_path, name FROM workspaces")
            .fetch_all(&mut *tx)
            .await?;
        let mut matched: Option<(Uuid, String)> = None;
        for row in &rows {
            let existing: String = row.try_get("root_path")?;
            if workspace_path_key(&normalize_workspace_path(&existing)) == key {
                matched = Some((
                    Uuid::parse_str(row.try_get::<String, _>("id")?.as_str())?,
                    row.try_get("name")?,
                ));
                break;
            }
        }

        let workspace_id = match matched {
            Some((id, current_name)) => {
                // 显示名覆盖幂等：仅在与目标名不同时 UPDATE
                if let Some(name) = display_name {
                    if current_name != name {
                        sqlx::query("UPDATE workspaces SET name = ?, updated_at_ms = ? WHERE id = ?")
                            .bind(name)
                            .bind(now)
                            .bind(id.to_string())
                            .execute(&mut *tx)
                            .await?;
                    }
                }
                id
            }
            None => {
                let id = new_id();
                sqlx::query(
                    r#"INSERT INTO workspaces (id, name, root_path, trust_level, is_default, created_at_ms, updated_at_ms)
                       VALUES (?, ?, ?, 'untrusted', 0, ?, ?)"#,
                )
                .bind(id.to_string())
                .bind(display_name.map(str::to_string).unwrap_or_else(|| workspace_display_name(&normalized)))
                .bind(&normalized)
                .bind(now)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                id
            }
        };

        let bound = sqlx::query(
            "UPDATE sessions SET workspace_id = ?, updated_at_ms = ? WHERE id = ? AND workspace_id IS NULL AND is_deleted = 0",
        )
        .bind(workspace_id.to_string())
        .bind(now)
        .bind(session_id.to_string())
        .execute(&mut *tx)
        .await?
        .rows_affected()
            > 0;

        tx.commit().await?;
        Ok((workspace_id, bound))
    }

    /// 按 root_path 清理误注册的工作区（匹配规则与 [`Self::upsert_workspace_by_root_path`]
    /// 一致：词法规范化 + Windows 大小写不敏感）：先把绑到该工作区的全部会话
    /// 解绑回「独立会话」（workspace_id 置 NULL），再删除 workspaces 行本身。
    /// 返回（解绑会话数, 删除工作区行数）。
    ///
    /// 供桌面端启动迁移调用：历史版本的 send_message 会把「未选择文件夹」的
    /// 会话绑到用户主目录工作区，主目录绝不该是工作区。SQL 迁移文件无法得知
    /// 运行期用户主目录，故以仓库方法承载、启动时执行；幂等，重复执行无副作用。
    /// （sessions/artifacts 对 workspaces 的外键均为 ON DELETE SET NULL，
    /// workspace_rules 为 CASCADE；这里仍显式解绑会话，不依赖连接的 FK 配置。）
    pub async fn purge_workspace_by_root_path(&self, raw_path: &str) -> anyhow::Result<(u64, u64)> {
        let normalized = normalize_workspace_path(raw_path);
        if normalized.is_empty() {
            return Ok((0, 0));
        }
        let key = workspace_path_key(&normalized);

        let rows = sqlx::query("SELECT id, root_path FROM workspaces")
            .fetch_all(&self.pool)
            .await?;
        let mut unbound_sessions = 0u64;
        let mut removed_workspaces = 0u64;
        let now = now_ms();
        for row in &rows {
            let existing: String = row.try_get("root_path")?;
            if workspace_path_key(&normalize_workspace_path(&existing)) != key {
                continue;
            }
            let workspace_id: String = row.try_get("id")?;
            unbound_sessions += sqlx::query(
                "UPDATE sessions SET workspace_id = NULL, updated_at_ms = ? WHERE workspace_id = ?",
            )
            .bind(now)
            .bind(&workspace_id)
            .execute(&self.pool)
            .await?
            .rows_affected();
            removed_workspaces += sqlx::query("DELETE FROM workspaces WHERE id = ?")
                .bind(&workspace_id)
                .execute(&self.pool)
                .await?
                .rows_affected();
        }
        Ok((unbound_sessions, removed_workspaces))
    }

    /// 按工作区 ID 移除侧栏分组（右键菜单「从侧栏移除」）：先把绑到该工作区
    /// 的全部会话解绑回「独立会话」（workspace_id 置 NULL），再删除 workspaces
    /// 行本身；会话数据不删除、不归档。返回（解绑会话数, 删除工作区行数）。
    /// 与 [`Self::purge_workspace_by_root_path`]（按路径匹配的启动期历史清理）
    /// 的区别：这里按 ID 精确移除单个工作区，供前端交互调用。
    pub async fn remove_workspace_by_id(&self, workspace_id: Uuid) -> anyhow::Result<(u64, u64)> {
        let now = now_ms();
        let unbound_sessions = sqlx::query(
            "UPDATE sessions SET workspace_id = NULL, updated_at_ms = ? WHERE workspace_id = ?",
        )
        .bind(now)
        .bind(workspace_id.to_string())
        .execute(&self.pool)
        .await?
        .rows_affected();
        let removed_workspaces = sqlx::query("DELETE FROM workspaces WHERE id = ?")
            .bind(workspace_id.to_string())
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok((unbound_sessions, removed_workspaces))
    }

    /// list_sessions 变体：LEFT JOIN workspaces 带出 root_path 与 name,
    /// 供侧栏按工作区分组时优先显示工作区名（如 Home 工作区固定名「Home」），
    /// 缺失时回退真实文件夹名（root_path 末段）。排序与 [`Self::list_sessions`]
    /// 一致。返回元组 = (Session, workspace_root_path, workspace_name)。
    pub async fn list_sessions_with_workspace(
        &self,
        limit: u32,
        offset: u32,
    ) -> anyhow::Result<Vec<(Session, Option<String>, Option<String>)>> {
        let rows = sqlx::query(
            "SELECT s.*, w.root_path AS workspace_root_path, w.name AS workspace_name \
             FROM sessions s \
             LEFT JOIN workspaces w ON w.id = s.workspace_id \
             WHERE s.is_deleted = 0 \
             ORDER BY s.is_archived, s.is_pinned DESC, s.recency_at_ms DESC LIMIT ? OFFSET ?",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok((
                    row_to_session(r)?,
                    r.try_get::<Option<String>, _>("workspace_root_path")?,
                    r.try_get::<Option<String>, _>("workspace_name")?,
                ))
            })
            .collect()
    }

    // ── Thread ───────────────────────────────────────

    /// 创建子 Agent Thread（用于 Agent Task 委派）
    pub async fn create_subagent_thread(
        &self,
        session_id: Uuid,
        parent_thread_id: Uuid,
        agent_id: Option<Uuid>,
        cwd: Option<&str>,
    ) -> anyhow::Result<Thread> {
        let id = new_id();
        let now = now_ms();

        sqlx::query(
            r#"INSERT INTO threads (id, session_id, parent_thread_id, forked_from_thread_id, forked_from_item_id, agent_id, kind, status, cwd, worktree_path, git_branch, git_sha, history_mode, created_at_ms, updated_at_ms, recency_at_ms)
               VALUES (?, ?, ?, NULL, NULL, ?, 'subagent', 'queued', ?, NULL, NULL, NULL, 'paginated', ?, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(session_id.to_string())
        .bind(parent_thread_id.to_string())
        .bind(agent_id.map(|a| a.to_string()))
        .bind(cwd)
        .bind(now)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        self.get_thread(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("thread not found after insert"))
    }

    /// 从指定 Item 分叉创建新 Thread（Fork）
    ///
    /// 复制源 Thread 中 ordinal <= fork_from_item_ordinal 的所有 Items 到新 Thread。
    pub async fn fork_thread(
        &self,
        session_id: Uuid,
        source_thread_id: Uuid,
        fork_from_item_id: Uuid,
        agent_id: Option<Uuid>,
    ) -> anyhow::Result<Thread> {
        // 获取 fork point item
        let fork_item = self
            .get_item(fork_from_item_id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("fork source item not found"))?;

        // 创建 fork thread
        let id = new_id();
        let now = now_ms();

        sqlx::query(
            r#"INSERT INTO threads (id, session_id, parent_thread_id, forked_from_thread_id, forked_from_item_id, agent_id, kind, status, cwd, worktree_path, git_branch, git_sha, history_mode, created_at_ms, updated_at_ms, recency_at_ms)
               VALUES (?, ?, NULL, ?, ?, ?, 'fork', 'queued', NULL, NULL, NULL, NULL, 'paginated', ?, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(session_id.to_string())
        .bind(source_thread_id.to_string())
        .bind(fork_from_item_id.to_string())
        .bind(agent_id.map(|a| a.to_string()))
        .bind(now)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        let new_thread = self
            .get_thread(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("fork thread not found after insert"))?;

        // 创建新 Turn 用于 fork thread
        let new_turn = self.create_turn(new_thread.id).await?;

        // 复制 ordinal <= fork_item.ordinal 的全部 items 到新 thread。
        // 正向游标分页扫描，长会话（>500 项）也复制完整历史，不写死上限。
        const FORK_COPY_PAGE: u32 = 500;
        let mut cursor = 0u32;
        loop {
            let page = self
                .list_items_after(source_thread_id, cursor, FORK_COPY_PAGE)
                .await?;
            if page.is_empty() {
                break;
            }
            cursor = page.last().map(|item| item.ordinal).unwrap_or(cursor);
            let mut reached_fork_point = false;
            for item in &page {
                if item.ordinal > fork_item.ordinal {
                    reached_fork_point = true;
                    break;
                }
                // 复制 item 到新 thread
                let copy_id = new_id();
                let now = now_ms();
                sqlx::query(
                    r#"INSERT INTO items (id, session_id, thread_id, turn_id, ordinal, kind, role, phase, status, content_json, created_at_ms, updated_at_ms)
                       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
                )
                .bind(copy_id.to_string())
                .bind(session_id.to_string())
                .bind(new_thread.id.to_string())
                .bind(new_turn.id.to_string())
                .bind(item.ordinal as i64)
                .bind(item.kind.as_str())
                .bind(item.role.map(|r| r.as_str()))
                .bind(item.phase.as_str())
                .bind(item.status.as_str())
                .bind(&item.content_json)
                .bind(now)
                .bind(now)
                .execute(&self.pool)
                .await?;
            }
            if reached_fork_point {
                break;
            }
        }

        Ok(new_thread)
    }

    /// 获取单个 Thread
    pub async fn get_thread(&self, id: Uuid) -> anyhow::Result<Option<Thread>> {
        let row = sqlx::query("SELECT * FROM threads WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_thread(&r)).transpose()
    }

    pub async fn get_root_thread(&self, session_id: Uuid) -> anyhow::Result<Option<Thread>> {
        let row = sqlx::query("SELECT * FROM threads WHERE session_id = ? AND kind = 'root'")
            .bind(session_id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_thread(&r)).transpose()
    }

    pub async fn list_threads(&self, session_id: Uuid) -> anyhow::Result<Vec<Thread>> {
        let rows =
            sqlx::query("SELECT * FROM threads WHERE session_id = ? ORDER BY recency_at_ms DESC")
                .bind(session_id.to_string())
                .fetch_all(&self.pool)
                .await?;

        rows.iter().map(row_to_thread).collect()
    }

    pub async fn update_thread_status(&self, id: Uuid, status: ThreadStatus) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query(
            "UPDATE threads SET status = ?, updated_at_ms = ?, recency_at_ms = ? WHERE id = ?",
        )
        .bind(status.as_str())
        .bind(now)
        .bind(now)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // ── Turn ─────────────────────────────────────────

    pub async fn create_turn(&self, thread_id: Uuid) -> anyhow::Result<Turn> {
        // 获取下一个 ordinal
        let max_ordinal: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(ordinal), 0) FROM turns WHERE thread_id = ?")
                .bind(thread_id.to_string())
                .fetch_one(&self.pool)
                .await?;

        let id = new_id();
        let now = now_ms();
        let ordinal = (max_ordinal + 1) as u32;

        sqlx::query(
            r#"INSERT INTO turns (id, thread_id, ordinal, status, error_code, error_json, started_at_ms, completed_at_ms, duration_ms, first_user_item_id, final_agent_item_id)
               VALUES (?, ?, ?, 'running', NULL, NULL, ?, NULL, NULL, NULL, NULL)"#,
        )
        .bind(id.to_string())
        .bind(thread_id.to_string())
        .bind(ordinal)
        .bind(now)
        .execute(&self.pool)
        .await?;

        self.get_turn(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("turn not found after insert"))
    }

    pub async fn get_turn(&self, id: Uuid) -> anyhow::Result<Option<Turn>> {
        let row = sqlx::query("SELECT * FROM turns WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_turn(&r)).transpose()
    }

    pub async fn complete_turn(
        &self,
        id: Uuid,
        status: TurnStatus,
        error_code: Option<&str>,
        error_json: Option<&str>,
    ) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query(
            r#"UPDATE turns SET status = ?, completed_at_ms = ?, duration_ms = ?, error_code = ?, error_json = ? WHERE id = ?
               "#,
        )
        .bind(status.as_str())
        .bind(now)
        .bind(now)
        .bind(error_code)
        .bind(error_json)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;

        // duration_ms 需要单独计算（started_at_ms 与 completed_at_ms 的差）
        sqlx::query("UPDATE turns SET duration_ms = completed_at_ms - started_at_ms WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;

        Ok(())
    }

    pub async fn list_turns(
        &self,
        thread_id: Uuid,
        limit: u32,
        offset: u32,
    ) -> anyhow::Result<Vec<Turn>> {
        let rows = sqlx::query(
            "SELECT * FROM turns WHERE thread_id = ? ORDER BY ordinal DESC LIMIT ? OFFSET ?",
        )
        .bind(thread_id.to_string())
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(row_to_turn).collect()
    }

    /// thread 内全部 turn 的用量聚合（按 ordinal 升序）：
    /// usage_records 经 agent_runs.turn_id JOIN 汇总 input/output tokens。
    /// 无 usage 记录的 turn 也返回（tokens 为 0），前端按 turn_id 对齐
    /// 消息底栏（精修 §8.1）。
    pub async fn list_turn_usages(&self, thread_id: Uuid) -> anyhow::Result<Vec<TurnUsageRow>> {
        let rows = sqlx::query(
            "SELECT t.id AS turn_id, \
                    COALESCE(SUM(u.input_tokens), 0) AS input_tokens, \
                    COALESCE(SUM(u.output_tokens), 0) AS output_tokens, \
                    t.completed_at_ms, t.duration_ms \
             FROM turns t \
             LEFT JOIN agent_runs r ON r.turn_id = t.id \
             LEFT JOIN usage_records u ON u.run_id = r.id \
             WHERE t.thread_id = ? \
             GROUP BY t.id, t.ordinal, t.completed_at_ms, t.duration_ms \
             ORDER BY t.ordinal ASC",
        )
        .bind(thread_id.to_string())
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|row| {
                Ok(TurnUsageRow {
                    turn_id: row.try_get("turn_id")?,
                    input_tokens: row.try_get("input_tokens")?,
                    output_tokens: row.try_get("output_tokens")?,
                    completed_at_ms: row.try_get("completed_at_ms")?,
                    duration_ms: row.try_get("duration_ms")?,
                })
            })
            .collect()
    }

    // ── Item ─────────────────────────────────────────

    pub async fn create_item(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        turn_id: Uuid,
        kind: ItemKind,
        role: Option<ItemRole>,
        phase: ItemPhase,
        status: ItemStatus,
        content_json: &str,
    ) -> anyhow::Result<Item> {
        // 获取下一个 ordinal
        let max_ordinal: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(ordinal), 0) FROM items WHERE thread_id = ?")
                .bind(thread_id.to_string())
                .fetch_one(&self.pool)
                .await?;

        let id = new_id();
        let now = now_ms();
        let ordinal = (max_ordinal + 1) as u32;

        sqlx::query(
            r#"INSERT INTO items (id, session_id, thread_id, turn_id, ordinal, kind, role, phase, status, content_json, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(session_id.to_string())
        .bind(thread_id.to_string())
        .bind(turn_id.to_string())
        .bind(ordinal)
        .bind(kind.as_str())
        .bind(role.map(|r| r.as_str()))
        .bind(phase.as_str())
        .bind(status.as_str())
        .bind(content_json)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        // 将多模态引用拆到 item_parts，content_json 仍保留可回放的原始协议。
        if let Ok(content) = serde_json::from_str::<serde_json::Value>(content_json) {
            if let Some(parts) = content.get("parts").and_then(|v| v.as_array()) {
                for (ordinal, part) in parts.iter().enumerate() {
                    let part_type = part.get("type").and_then(|v| v.as_str()).unwrap_or("json");
                    let db_type = match part_type {
                        "text" => "text",
                        "image_url" | "image_base64" => "image",
                        "audio_url" | "audio_base64" => "audio",
                        "artifact_ref" => "file_ref",
                        _ => "json",
                    };
                    let text_content = part.get("text").and_then(|v| v.as_str());
                    let artifact_id = part
                        .get("artifact_id")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let mime_type = part
                        .get("mime_type")
                        .and_then(|v| v.as_str())
                        .or_else(|| part.get("mimeType").and_then(|v| v.as_str()));
                    sqlx::query(
                        "INSERT OR REPLACE INTO item_parts (id, item_id, ordinal, part_type, text_content, artifact_id, mime_type, metadata_json) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                    )
                    .bind(new_id().to_string())
                    .bind(id.to_string())
                    .bind(ordinal as i64)
                    .bind(db_type)
                    .bind(text_content)
                    .bind(artifact_id)
                    .bind(mime_type)
                    .bind(part.to_string())
                    .execute(&self.pool)
                    .await?;
                }
            }
        }

        self.get_item(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("item not found after insert"))
    }

    pub async fn get_item(&self, id: Uuid) -> anyhow::Result<Option<Item>> {
        let row = sqlx::query("SELECT * FROM items WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_item(&r)).transpose()
    }

    pub async fn list_items(
        &self,
        thread_id: Uuid,
        limit: u32,
        offset: u32,
    ) -> anyhow::Result<Vec<Item>> {
        let rows = sqlx::query(
            "SELECT * FROM items WHERE thread_id = ? ORDER BY ordinal ASC LIMIT ? OFFSET ?",
        )
        .bind(thread_id.to_string())
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(row_to_item).collect()
    }

    /// 返回 thread 最新 limit 条 Item（ordinal 降序取，结果反转为升序）
    pub async fn list_latest_items(
        &self,
        thread_id: Uuid,
        limit: u32,
    ) -> anyhow::Result<Vec<Item>> {
        let mut rows = sqlx::query(
            "SELECT * FROM items WHERE thread_id = ? ORDER BY ordinal DESC LIMIT ?",
        )
        .bind(thread_id.to_string())
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        rows.reverse();

        rows.iter().map(row_to_item).collect()
    }

    /// 返回 ordinal < before_ordinal 的最新 limit 条（升序）
    pub async fn list_items_before(
        &self,
        thread_id: Uuid,
        before_ordinal: u32,
        limit: u32,
    ) -> anyhow::Result<Vec<Item>> {
        let mut rows = sqlx::query(
            "SELECT * FROM items WHERE thread_id = ? AND ordinal < ? ORDER BY ordinal DESC LIMIT ?",
        )
        .bind(thread_id.to_string())
        .bind(before_ordinal)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        rows.reverse();

        rows.iter().map(row_to_item).collect()
    }

    /// 返回 ordinal > after_ordinal 的最早 limit 条（升序）。
    /// 正向游标：fork 复制、summary/compaction、导出等全量扫描用，
    /// 替代一次性拉取固定项数的写死读取。
    pub async fn list_items_after(
        &self,
        thread_id: Uuid,
        after_ordinal: u32,
        limit: u32,
    ) -> anyhow::Result<Vec<Item>> {
        let rows = sqlx::query(
            "SELECT * FROM items WHERE thread_id = ? AND ordinal > ? ORDER BY ordinal ASC LIMIT ?",
        )
        .bind(thread_id.to_string())
        .bind(after_ordinal)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(row_to_item).collect()
    }

    /// 定向查询：thread 中指定 kind（可选 role）的最新一条 completed Item。
    /// 替代"拉取最新 N 条再线性查找"的固定项数读取。
    pub async fn latest_completed_item(
        &self,
        thread_id: Uuid,
        kind: ItemKind,
        role: Option<ItemRole>,
    ) -> anyhow::Result<Option<Item>> {
        let row = if let Some(role) = role {
            sqlx::query(
                "SELECT * FROM items WHERE thread_id = ? AND kind = ? AND role = ? AND status = 'completed' ORDER BY ordinal DESC LIMIT 1",
            )
            .bind(thread_id.to_string())
            .bind(kind.as_str())
            .bind(role.as_str())
            .fetch_optional(&self.pool)
            .await?
        } else {
            sqlx::query(
                "SELECT * FROM items WHERE thread_id = ? AND kind = ? AND status = 'completed' ORDER BY ordinal DESC LIMIT 1",
            )
            .bind(thread_id.to_string())
            .bind(kind.as_str())
            .fetch_optional(&self.pool)
            .await?
        };

        row.map(|r| row_to_item(&r)).transpose()
    }

    /// 仅统计 thread 的 Item 总数（session_tree 用，避免拉取全量）
    pub async fn count_items(&self, thread_id: Uuid) -> anyhow::Result<u32> {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM items WHERE thread_id = ?")
            .bind(thread_id.to_string())
            .fetch_one(&self.pool)
            .await?;

        Ok(count as u32)
    }

    pub async fn update_item_content(
        &self,
        id: Uuid,
        content_json: &str,
        status: ItemStatus,
    ) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query(
            "UPDATE items SET content_json = ?, status = ?, updated_at_ms = ? WHERE id = ?",
        )
        .bind(content_json)
        .bind(status.as_str())
        .bind(now)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn append_item_text(&self, id: Uuid, text: &str) -> anyhow::Result<()> {
        // 读取当前 content_json，追加文本，然后写回
        let item = self
            .get_item(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("item not found"))?;
        let mut content: serde_json::Value =
            serde_json::from_str(&item.content_json).unwrap_or_else(|_| serde_json::json!({}));
        let current = content.get("text").and_then(|v| v.as_str()).unwrap_or("");
        let new_text = format!("{}{}", current, text);
        content["text"] = serde_json::Value::String(new_text);

        let now = now_ms();
        sqlx::query("UPDATE items SET content_json = ?, updated_at_ms = ? WHERE id = ?")
            .bind(content.to_string())
            .bind(now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// 批量刷写 Item 内容（流式更新优化）
    ///
    /// P1-FW-SQLITE-006: 在流式输出时批量提交多个 item 更新，
    /// 减少数据库写入次数。
    pub async fn flush_items_batch(
        &self,
        updates: &[(Uuid, String, ItemStatus)],
    ) -> anyhow::Result<()> {
        if updates.is_empty() {
            return Ok(());
        }

        let mut tx = self.pool.begin().await?;
        let now = now_ms();

        for (id, content_json, status) in updates {
            sqlx::query(
                "UPDATE items SET content_json = ?, status = ?, updated_at_ms = ? WHERE id = ?",
            )
            .bind(content_json)
            .bind(status.as_str())
            .bind(now)
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    // ── Interrupted 恢复 ──────────────────────────────

    /// 应用启动恢复（§6.5 / §17.3 第 3 条）：
    /// - running Thread/Turn → interrupted；
    /// - streaming 的 answer/reasoning Item → failed（规范允许的可识别中断态，
    ///   内容不消失，前端显示"响应已中断"并提供重试）；
    /// - 被中断 thread 中"工具调用开始但无结果"的孤儿 tool_call Item →
    ///   interrupted（0008 迁移放开 items.status CHECK 后的真实中断语义），
    ///   消除时间线"无结果记录"中性态，不伪造成功结果。
    pub async fn recover_interrupted(&self) -> anyhow::Result<Vec<(Uuid, Uuid, Uuid)>> {
        // Threads
        let running_threads = sqlx::query("UPDATE threads SET status = 'interrupted' WHERE status = 'running' RETURNING id, session_id")
            .fetch_all(&self.pool)
            .await?;

        let mut result = Vec::new();

        for row in &running_threads {
            let thread_id: String = row.try_get("id")?;
            let session_id: String = row.try_get("session_id")?;
            let tid = Uuid::parse_str(&thread_id)?;
            let sid = Uuid::parse_str(&session_id)?;

            // 该 thread 下 running 的 turns
            let running_turns = sqlx::query("UPDATE turns SET status = 'interrupted' WHERE status = 'running' AND thread_id = ? RETURNING id")
                .bind(&thread_id)
                .fetch_all(&self.pool)
                .await?;

            for turn_row in &running_turns {
                let turn_id: String = turn_row.try_get("id")?;
                let trid = Uuid::parse_str(&turn_id)?;
                result.push((sid, tid, trid));
            }

            // 孤儿工具调用：tool_call 已写入但同 thread 无对应 tool_result，
            // 说明进程在工具执行期间被终止，直接标记 interrupted（真实中断
            // 语义，§17.3 第 3 条），防止伪装成功或留下"无结果记录"中性态。
            sqlx::query(
                r#"UPDATE items SET status = 'interrupted', updated_at_ms = ?
                   WHERE thread_id = ? AND kind = 'tool_call'
                     AND status IN ('streaming','completed')
                     AND json_extract(content_json, '$.tool_call_id') IS NOT NULL
                     AND json_extract(content_json, '$.tool_call_id') NOT IN (
                         SELECT json_extract(content_json, '$.tool_call_id')
                         FROM items
                         WHERE thread_id = ? AND kind = 'tool_result'
                           AND json_extract(content_json, '$.tool_call_id') IS NOT NULL
                     )"#,
            )
            .bind(now_ms())
            .bind(&thread_id)
            .bind(&thread_id)
            .execute(&self.pool)
            .await?;
        }

        // Items：streaming 的 answer/reasoning 一律转为可识别的 failed，不得消失
        sqlx::query("UPDATE items SET status = 'failed' WHERE status = 'streaming'")
            .execute(&self.pool)
            .await?;

        Ok(result)
    }

    // ── Session Summary (Compaction) ─────────────────

    pub async fn save_summary(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        summary_text: &str,
        covered_from_ordinal: u32,
        covered_to_ordinal: u32,
        model_id: Option<Uuid>,
    ) -> anyhow::Result<()> {
        let id = new_id();
        let now = now_ms();
        sqlx::query(
            r#"INSERT INTO session_summaries (id, session_id, thread_id, summary_text, covered_from_ordinal, covered_to_ordinal, model_id, created_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(session_id.to_string())
        .bind(thread_id.to_string())
        .bind(summary_text)
        .bind(covered_from_ordinal as i64)
        .bind(covered_to_ordinal as i64)
        .bind(model_id.map(|m| m.to_string()))
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_latest_summary(
        &self,
        thread_id: Uuid,
    ) -> anyhow::Result<Option<SessionSummary>> {
        let row = sqlx::query(
            "SELECT * FROM session_summaries WHERE thread_id = ? ORDER BY created_at_ms DESC LIMIT 1",
        )
        .bind(thread_id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        row.map(|r| row_to_summary(&r)).transpose()
    }

    pub async fn list_summaries(&self, thread_id: Uuid) -> anyhow::Result<Vec<SessionSummary>> {
        let rows = sqlx::query(
            "SELECT * FROM session_summaries WHERE thread_id = ? ORDER BY created_at_ms ASC",
        )
        .bind(thread_id.to_string())
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(row_to_summary).collect()
    }

    // ── Approval ─────────────────────────────────────

    pub async fn create_approval(
        &self,
        session_id: Uuid,
        thread_id: Uuid,
        turn_id: Uuid,
        tool_call_id: Option<Uuid>,
        approval_type: &str,
        risk_level: monolith_domain::tool::RiskLevel,
        request_json: &str,
    ) -> anyhow::Result<monolith_domain::tool::Approval> {
        let id = new_id();
        let now = now_ms();

        sqlx::query(
            r#"INSERT INTO approvals (id, session_id, thread_id, turn_id, tool_call_id, approval_type, risk_level, request_json, status, decision_scope, decided_at_ms, created_at_ms, updated_at_ms)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'pending', 'once', NULL, ?, ?)"#,
        )
        .bind(id.to_string())
        .bind(session_id.to_string())
        .bind(thread_id.to_string())
        .bind(turn_id.to_string())
        .bind(tool_call_id.map(|c| c.to_string()))
        .bind(approval_type)
        .bind(risk_level.as_str())
        .bind(request_json)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        self.get_approval(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("approval not found after insert"))
    }

    pub async fn get_approval(
        &self,
        id: Uuid,
    ) -> anyhow::Result<Option<monolith_domain::tool::Approval>> {
        let row = sqlx::query("SELECT * FROM approvals WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| row_to_approval(&r)).transpose()
    }

    pub async fn list_pending_approvals(
        &self,
        session_id: Uuid,
    ) -> anyhow::Result<Vec<monolith_domain::tool::Approval>> {
        let rows = sqlx::query("SELECT * FROM approvals WHERE session_id = ? AND status = 'pending' ORDER BY created_at_ms")
            .bind(session_id.to_string())
            .fetch_all(&self.pool)
            .await?;

        rows.iter().map(row_to_approval).collect()
    }

    /// `server_wide`（精修 §5.1）：true 且被批准工具是 `mcp__{server}__{tool}`
    /// 时，runtime 会把 PermissionGate grant 记为 `mcp__{server}__*`。
    pub async fn decide_approval(
        &self,
        id: Uuid,
        status: monolith_domain::tool::ApprovalStatus,
        scope: monolith_domain::tool::DecisionScope,
        server_wide: bool,
    ) -> anyhow::Result<()> {
        let now = now_ms();
        sqlx::query("UPDATE approvals SET status = ?, decision_scope = ?, server_wide = ?, decided_at_ms = ?, updated_at_ms = ? WHERE id = ?")
            .bind(status.as_str())
            .bind(scope.as_str())
            .bind(server_wide as i64)
            .bind(now)
            .bind(now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

// ── Row 映射 ───────────────────────────────────────

fn row_to_workspace(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Workspace> {
    Ok(Workspace {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        name: r.try_get("name")?,
        root_path: r.try_get("root_path")?,
        trust_level: r.try_get("trust_level")?,
        is_default: r.try_get::<i64, _>("is_default")? != 0,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
    })
}

fn row_to_session(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Session> {
    Ok(Session {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        workspace_id: r
            .try_get::<Option<String>, _>("workspace_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        root_thread_id: r
            .try_get::<Option<String>, _>("root_thread_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        title: r.try_get("title")?,
        preview: r.try_get("preview")?,
        status: SessionStatus::from_str(r.try_get::<String, _>("status")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid status"))?,
        mode: r.try_get("mode")?,
        default_agent_id: r
            .try_get::<Option<String>, _>("default_agent_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        is_pinned: r.try_get::<i64, _>("is_pinned")? != 0,
        is_archived: r.try_get::<i64, _>("is_archived")? != 0,
        is_deleted: r.try_get::<i64, _>("is_deleted")? != 0,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
        recency_at_ms: r.try_get("recency_at_ms")?,
        archived_at_ms: r.try_get("archived_at_ms")?,
    })
}

fn row_to_thread(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Thread> {
    Ok(Thread {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        session_id: Uuid::parse_str(r.try_get::<String, _>("session_id")?.as_str())?,
        parent_thread_id: r
            .try_get::<Option<String>, _>("parent_thread_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        forked_from_thread_id: r
            .try_get::<Option<String>, _>("forked_from_thread_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        forked_from_item_id: r
            .try_get::<Option<String>, _>("forked_from_item_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        agent_id: r
            .try_get::<Option<String>, _>("agent_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        kind: ThreadKind::from_str(r.try_get::<String, _>("kind")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid kind"))?,
        status: ThreadStatus::from_str(r.try_get::<String, _>("status")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid thread status"))?,
        cwd: r.try_get("cwd")?,
        worktree_path: r.try_get("worktree_path")?,
        git_branch: r.try_get("git_branch")?,
        git_sha: r.try_get("git_sha")?,
        history_mode: r.try_get("history_mode")?,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
        recency_at_ms: r.try_get("recency_at_ms")?,
    })
}

fn row_to_turn(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Turn> {
    Ok(Turn {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        thread_id: Uuid::parse_str(r.try_get::<String, _>("thread_id")?.as_str())?,
        ordinal: r.try_get::<i64, _>("ordinal")? as u32,
        status: TurnStatus::from_str(r.try_get::<String, _>("status")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid turn status"))?,
        error_code: r.try_get("error_code")?,
        error_json: r.try_get("error_json")?,
        started_at_ms: r.try_get("started_at_ms")?,
        completed_at_ms: r.try_get("completed_at_ms")?,
        duration_ms: r
            .try_get::<Option<i64>, _>("duration_ms")?
            .map(|v| v as u64),
        first_user_item_id: r
            .try_get::<Option<String>, _>("first_user_item_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        final_agent_item_id: r
            .try_get::<Option<String>, _>("final_agent_item_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
    })
}

fn row_to_item(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Item> {
    Ok(Item {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        session_id: Uuid::parse_str(r.try_get::<String, _>("session_id")?.as_str())?,
        thread_id: Uuid::parse_str(r.try_get::<String, _>("thread_id")?.as_str())?,
        turn_id: Uuid::parse_str(r.try_get::<String, _>("turn_id")?.as_str())?,
        ordinal: r.try_get::<i64, _>("ordinal")? as u32,
        kind: ItemKind::from_str(r.try_get::<String, _>("kind")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid item kind"))?,
        role: r
            .try_get::<Option<String>, _>("role")?
            .and_then(|s| ItemRole::from_str(&s)),
        phase: ItemPhase::from_str(r.try_get::<String, _>("phase")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid phase"))?,
        status: ItemStatus::from_str(r.try_get::<String, _>("status")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid item status"))?,
        content_json: r.try_get("content_json")?,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
    })
}

fn row_to_approval(r: &sqlx::sqlite::SqliteRow) -> anyhow::Result<monolith_domain::tool::Approval> {
    use monolith_domain::tool::*;
    Ok(Approval {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        session_id: Uuid::parse_str(r.try_get::<String, _>("session_id")?.as_str())?,
        thread_id: Uuid::parse_str(r.try_get::<String, _>("thread_id")?.as_str())?,
        turn_id: Uuid::parse_str(r.try_get::<String, _>("turn_id")?.as_str())?,
        tool_call_id: r
            .try_get::<Option<String>, _>("tool_call_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        approval_type: r.try_get("approval_type")?,
        risk_level: RiskLevel::from_str(r.try_get::<String, _>("risk_level")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid risk_level"))?,
        request_json: r.try_get("request_json")?,
        status: ApprovalStatus::from_str(r.try_get::<String, _>("status")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid approval status"))?,
        decision_scope: DecisionScope::from_str(r.try_get::<String, _>("decision_scope")?.as_str())
            .ok_or_else(|| anyhow::anyhow!("invalid decision_scope"))?,
        server_wide: r.try_get::<i64, _>("server_wide")? != 0,
        decided_at_ms: r.try_get("decided_at_ms")?,
        timestamps: Timestamps {
            created_at_ms: r.try_get("created_at_ms")?,
            updated_at_ms: r.try_get("updated_at_ms")?,
        },
    })
}

fn row_to_summary(
    r: &sqlx::sqlite::SqliteRow,
) -> anyhow::Result<monolith_domain::session::SessionSummary> {
    Ok(monolith_domain::session::SessionSummary {
        id: Uuid::parse_str(r.try_get::<String, _>("id")?.as_str())?,
        session_id: Uuid::parse_str(r.try_get::<String, _>("session_id")?.as_str())?,
        thread_id: Uuid::parse_str(r.try_get::<String, _>("thread_id")?.as_str())?,
        summary_text: r.try_get("summary_text")?,
        covered_from_ordinal: r.try_get::<i64, _>("covered_from_ordinal")? as u32,
        covered_to_ordinal: r.try_get::<i64, _>("covered_to_ordinal")? as u32,
        model_id: r
            .try_get::<Option<String>, _>("model_id")?
            .map(|s| Uuid::parse_str(&s))
            .transpose()?,
        created_at_ms: r.try_get("created_at_ms")?,
    })
}

// ── 测试 ───────────────────────────────────────────

/// 缺陷 B 回归（欢迎页建会话弹 FOREIGN KEY constraint failed (787)）：
/// register_workspace → create_session 级联，以及 workspaces 行被删除后
/// 前端仍持旧 id 建会话时的降级行为。
#[cfg(test)]
mod workspace_session_tests {
    use super::*;
    use crate::migration::MIGRATOR;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::str::FromStr;

    /// 与生产 init_database 一致启用外键约束——787 只在 FK 开启时可复现。
    async fn test_repo() -> SessionRepository {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        SessionRepository::new(pool)
    }

    fn temp_workspace_path(tag: &str) -> String {
        std::env::temp_dir()
            .join(format!("monolith-ws-{tag}-{}", new_id()))
            .to_string_lossy()
            .into_owned()
    }

    #[tokio::test]
    async fn upsert_workspace_id_is_durable_and_survives_create_session() {
        let repo = test_repo().await;
        let base = temp_workspace_path("cascade");

        // register_workspace 的内部链路：upsert 返回的 id 必须真实落库、能读回整行
        let id = repo.upsert_workspace_by_root_path(&base).await.unwrap();
        assert!(
            repo.get_workspace(id).await.unwrap().is_some(),
            "upsert 返回的 id 必须对应真实存在的 workspaces 行"
        );

        // 尾部分隔符变体命中同一行，不产生重复行
        let id_trailing = repo
            .upsert_workspace_by_root_path(&format!("{base}{}", std::path::MAIN_SEPARATOR))
            .await
            .unwrap();
        assert_eq!(id, id_trailing, "尾部分隔符变体必须命中同一工作区行");

        // Windows 大小写不敏感：大小写变体也命中同一行
        #[cfg(windows)]
        {
            let id_upper = repo
                .upsert_workspace_by_root_path(&base.to_uppercase())
                .await
                .unwrap();
            assert_eq!(id, id_upper, "大小写变体必须命中同一工作区行");
        }

        // 级联：create_session 直接使用 upsert 返回的 id，绑定成功且不得 FK 失败
        let session = repo
            .create_session_with_mode(Some(id), "welcome", None, "daily")
            .await
            .expect("register→create_session 级联不得触发外键失败");
        assert_eq!(session.workspace_id, Some(id));
    }

    #[tokio::test]
    async fn create_session_with_stale_workspace_id_degrades_to_standalone() {
        let repo = test_repo().await;
        let id = repo
            .upsert_workspace_by_root_path(&temp_workspace_path("stale"))
            .await
            .unwrap();

        // 「从侧栏移除」删除工作区行后，前端缓存的 workspace id 悬空
        repo.remove_workspace_by_id(id).await.unwrap();

        // 悬空 id 建会话：必须降级为独立会话（workspace_id=NULL），
        // 绝不把「FOREIGN KEY constraint failed (code 787)」原始错误抛给调用方
        let session = repo
            .create_session_with_mode(Some(id), "welcome", None, "daily")
            .await
            .expect("悬空 workspace_id 必须降级为独立会话，而不是抛外键错误");
        assert_eq!(session.workspace_id, None);
    }
}
