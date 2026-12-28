//! 文件只读工具 — list / read / search / stat
//!
//! 路径必须限制在授权 Workspace 内；VCS 内部（.git/.hg/.svn 目录组件）
//! 一律不可读、不可列、不可搜（仓库状态走 git.status / git.diff 工具）

use crate::registry::*;
use async_trait::async_trait;
use monolith_domain::tool::RiskLevel;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// 列出目录内容
pub struct FileListTool;

#[async_trait]
impl Tool for FileListTool {
    fn name(&self) -> &str {
        "file.list"
    }
    fn description(&self) -> &str {
        "List directory contents in the workspace"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Directory path relative to workspace root" },
                "recursive": { "type": "boolean", "description": "List recursively", "default": false }
            },
            "required": ["path"]
        })
    }

    async fn execute(&self, args: &Value, ctx: &ToolContext) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let recursive = args
            .get("recursive")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let full_path = match resolve_workspace_path_guarded(path_str, ctx) {
            Ok(p) => p,
            Err(e) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(e),
                }
            }
        };

        if !full_path.is_dir() {
            return ToolResult {
                success: false,
                output: json!({}),
                error: Some(format!("not a directory: {}", path_str)),
            };
        }

        let entries = match list_dir(&full_path, recursive, 0, 500) {
            Ok(e) => e,
            Err(e) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(e.to_string()),
                }
            }
        };

        ToolResult {
            success: true,
            output: json!({ "entries": entries }),
            error: None,
        }
    }
}

/// 读取文件内容
pub struct FileReadTool;

#[async_trait]
impl Tool for FileReadTool {
    fn name(&self) -> &str {
        "file.read"
    }
    fn description(&self) -> &str {
        "Read the contents of a file"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "File path relative to workspace root" },
                "offset": { "type": "integer", "description": "Start line (1-indexed)", "default": 1 },
                "limit": { "type": "integer", "description": "Max lines to read", "default": 2000 }
            },
            "required": ["path"]
        })
    }

    async fn execute(&self, args: &Value, ctx: &ToolContext) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(2000) as usize;

        let full_path = match resolve_workspace_path_guarded(path_str, ctx) {
            Ok(p) => p,
            Err(e) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(e),
                }
            }
        };

        if !full_path.is_file() {
            return ToolResult {
                success: false,
                output: json!({}),
                error: Some(format!("not a file: {}", path_str)),
            };
        }

        // 大文件保护
        if let Ok(meta) = full_path.metadata() {
            if meta.len() > 10 * 1024 * 1024 {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(format!("file too large ({} bytes, max 10MB)", meta.len())),
                };
            }
        }

        match tokio::fs::read_to_string(&full_path).await {
            Ok(content) => {
                let lines: Vec<&str> = content.lines().collect();
                let start = (offset.saturating_sub(1)).min(lines.len());
                let end = (start + limit).min(lines.len());
                let selected: Vec<String> = lines[start..end]
                    .iter()
                    .enumerate()
                    .map(|(i, line)| format!("{:6}|{}", start + i + 1, line))
                    .collect();

                ToolResult {
                    success: true,
                    output: json!({
                        "path": path_str,
                        "total_lines": lines.len(),
                        "start_line": start + 1,
                        "end_line": end,
                        "content": selected.join("\n"),
                    }),
                    error: None,
                }
            }
            Err(e) => ToolResult {
                success: false,
                output: json!({}),
                error: Some(format!("failed to read file: {}", e)),
            },
        }
    }
}

/// 文件搜索（简单通配符匹配）
pub struct FileSearchTool;

#[async_trait]
impl Tool for FileSearchTool {
    fn name(&self) -> &str {
        "file.search"
    }
    fn description(&self) -> &str {
        "Search for files by name pattern in the workspace"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "Glob pattern (e.g. *.rs)" },
                "path": { "type": "string", "description": "Search root relative to workspace", "default": "." }
            },
            "required": ["pattern"]
        })
    }

    async fn execute(&self, args: &Value, ctx: &ToolContext) -> ToolResult {
        let pattern = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("*");
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");

        let root = match resolve_workspace_path_guarded(path_str, ctx) {
            Ok(p) => p,
            Err(e) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(e),
                }
            }
        };

        let mut matches = Vec::new();
        search_files(&root, pattern, &root, &mut matches, 200);

        ToolResult {
            success: true,
            output: json!({ "matches": matches }),
            error: None,
        }
    }
}

/// 文件信息
pub struct FileStatTool;

#[async_trait]
impl Tool for FileStatTool {
    fn name(&self) -> &str {
        "file.stat"
    }
    fn description(&self) -> &str {
        "Get file metadata (size, modified time, type)"
    }
    fn risk_level(&self) -> RiskLevel {
        RiskLevel::ReadOnly
    }
    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "File path relative to workspace root" }
            },
            "required": ["path"]
        })
    }

    async fn execute(&self, args: &Value, ctx: &ToolContext) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let full_path = match resolve_workspace_path_guarded(path_str, ctx) {
            Ok(p) => p,
            Err(e) => {
                return ToolResult {
                    success: false,
                    output: json!({}),
                    error: Some(e),
                }
            }
        };

        match tokio::fs::metadata(&full_path).await {
            Ok(meta) => {
                let file_type = if meta.is_dir() {
                    "directory"
                } else if meta.is_file() {
                    "file"
                } else {
                    "symlink"
                };

                ToolResult {
                    success: true,
                    output: json!({
                        "path": path_str,
                        "type": file_type,
                        "size": meta.len(),
                        "modified_ms": meta.modified()
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_millis() as u64),
                    }),
                    error: None,
                }
            }
            Err(e) => ToolResult {
                success: false,
                output: json!({}),
                error: Some(format!("stat failed: {}", e)),
            },
        }
    }
}

// ── 辅助函数 ───────────────────────────────────────

/// VCS 内部目录名单。只有路径组件「精确等于」这些名字才算命中（大小写
/// 不敏感，兼容 Windows 文件系统），因此 `.gitignore`、`.github`、
/// `.gitkeep` 等以 `.git` 开头的合法名字不受影响。
const VCS_INTERNAL_DIRS: [&str; 3] = [".git", ".hg", ".svn"];

/// 判断单个路径组件名是否为 VCS 内部目录名
fn is_vcs_internal_name(name: &str) -> bool {
    VCS_INTERNAL_DIRS
        .iter()
        .any(|dir| name.eq_ignore_ascii_case(dir))
}

/// 返回路径中第一个命中的 VCS 内部目录组件（无命中返回 None）
fn vcs_internal_component(path: &Path) -> Option<&'static str> {
    path.components().find_map(|component| match component {
        std::path::Component::Normal(name) => name.to_str().and_then(|name| {
            VCS_INTERNAL_DIRS
                .iter()
                .copied()
                .find(|dir| name.eq_ignore_ascii_case(dir))
        }),
        _ => None,
    })
}

/// 解析路径，确保在 workspace 范围内
pub fn resolve_workspace_path(path_str: &str, ctx: &ToolContext) -> Result<PathBuf, String> {
    resolve_workspace_path_impl(path_str, ctx).map(|(canonical, _)| canonical)
}

/// 同 resolve_workspace_path，且额外拒绝 VCS 内部路径——file.* 工具统一
/// 走这里。真机观察：模型会成批 file.read `.git/objects/**` 压缩对象
/// （烧 token 且毫无价值），写入 `.git` 更可能直接损坏仓库。shell cwd
/// 等其他调用方仍走 resolve_workspace_path，行为不变。
pub fn resolve_workspace_path_guarded(path_str: &str, ctx: &ToolContext) -> Result<PathBuf, String> {
    let (canonical, workspace_canonical) = resolve_workspace_path_impl(path_str, ctx)?;
    // 只检查 workspace 之下的相对部分：workspace 自身的祖先目录名不参与判定
    let relative = canonical
        .strip_prefix(&workspace_canonical)
        .unwrap_or(&canonical);
    if let Some(vcs_dir) = vcs_internal_component(relative) {
        return Err(format!(
            "VCS internals are off-limits ('{vcs_dir}' in '{path_str}'); use git.status / git.diff instead"
        ));
    }
    Ok(canonical)
}

/// 返回 (目标 canonical 路径, workspace canonical 根)
fn resolve_workspace_path_impl(
    path_str: &str,
    ctx: &ToolContext,
) -> Result<(PathBuf, PathBuf), String> {
    let workspace = ctx
        .workspace_path
        .as_ref()
        .ok_or("no workspace configured")?;

    let path = if Path::new(path_str).is_absolute() {
        PathBuf::from(path_str)
    } else {
        workspace.join(path_str)
    };

    // 确保在 workspace 范围内（防 Path Traversal）
    let workspace_canonical = workspace
        .canonicalize()
        .map_err(|e| format!("workspace not found: {}", e))?;
    let mut missing_components = Vec::new();
    let mut existing = path.clone();
    while !existing.exists() {
        let component = existing
            .file_name()
            .ok_or_else(|| format!("invalid path: {}", path_str))?;
        missing_components.push(component.to_os_string());
        existing = existing
            .parent()
            .ok_or_else(|| format!("invalid path: {}", path_str))?
            .to_path_buf();
    }
    if !existing.is_dir() && !missing_components.is_empty() {
        return Err(format!("parent is not a directory: {}", path_str));
    }
    let mut canonical = existing
        .canonicalize()
        .map_err(|e| format!("path not found: {}", e))?;
    for component in missing_components.iter().rev() {
        canonical.push(component);
    }
    if !canonical.starts_with(&workspace_canonical) {
        return Err(format!("path outside workspace: {}", path_str));
    }

    Ok((canonical, workspace_canonical))
}

fn list_dir(
    dir: &Path,
    recursive: bool,
    depth: usize,
    max_entries: usize,
) -> Result<Vec<Value>, String> {
    let mut entries = Vec::new();
    let mut reader = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => return Err(e.to_string()),
    };

    loop {
        let entry = match reader.next() {
            Some(Ok(e)) => e,
            Some(Err(e)) => return Err(e.to_string()),
            None => break,
        };

        if entries.len() >= max_entries {
            entries.push(json!({ "truncated": true }));
            break;
        }

        let name = entry.file_name().to_string_lossy().to_string();
        // VCS 内部目录（.git/.hg/.svn）既不列出也不递归
        if is_vcs_internal_name(&name) {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let meta = entry.metadata().ok();
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);

        entries.push(json!({
            "name": name,
            "type": if is_dir { "directory" } else { "file" },
            "size": size,
        }));

        if recursive && is_dir && depth < 5 {
            let sub = list_dir(&entry.path(), true, depth + 1, max_entries - entries.len())?;
            for s in sub {
                entries.push(s);
            }
        }
    }

    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_write::{FilePatchTool, FileWriteTool};
    use crate::registry::Tool;

    fn test_context(workspace_path: PathBuf) -> ToolContext {
        ToolContext {
            workspace_path: Some(workspace_path),
            session_id: uuid::Uuid::now_v7(),
            thread_id: uuid::Uuid::now_v7(),
        }
    }

    /// 临时 workspace：.git 内部树 + .gitignore / .github 等 lookalike 文件
    fn setup_vcs_fixture() -> (PathBuf, ToolContext) {
        let workspace =
            std::env::temp_dir().join(format!("monolith-vcs-guard-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(workspace.join(".git").join("objects").join("7c")).unwrap();
        std::fs::write(workspace.join(".git").join("config"), "[core]\n").unwrap();
        std::fs::write(
            workspace.join(".git").join("objects").join("7c").join("5668ab"),
            "packed-object",
        )
        .unwrap();
        std::fs::create_dir_all(workspace.join(".github").join("workflows")).unwrap();
        std::fs::write(
            workspace.join(".github").join("workflows").join("ci.yml"),
            "on: push\n",
        )
        .unwrap();
        std::fs::write(workspace.join(".gitignore"), "target/\n").unwrap();
        std::fs::write(workspace.join("hello.txt"), "hello\n").unwrap();
        let ctx = test_context(workspace.clone());
        (workspace, ctx)
    }

    #[test]
    fn vcs_guard_matches_exact_directory_components_only() {
        // 命中：目录组件精确等于 .git/.hg/.svn（大小写不敏感）
        assert_eq!(
            vcs_internal_component(Path::new(".git/objects/7c/5668ab")),
            Some(".git")
        );
        assert_eq!(vcs_internal_component(Path::new("vendor/.hg/store")), Some(".hg"));
        assert_eq!(vcs_internal_component(Path::new("vendor/.svn/wc.db")), Some(".svn"));
        assert_eq!(vcs_internal_component(Path::new(".GIT/config")), Some(".git"));
        // 不命中：前缀相似但组件不相等 → 不得误伤
        assert_eq!(vcs_internal_component(Path::new(".gitignore")), None);
        assert_eq!(
            vcs_internal_component(Path::new(".github/workflows/ci.yml")),
            None
        );
        assert_eq!(vcs_internal_component(Path::new("docs/.gitkeep")), None);
        assert_eq!(vcs_internal_component(Path::new("src/git/mod.rs")), None);
    }

    #[tokio::test]
    async fn file_read_and_stat_reject_vcs_internals_without_hurting_lookalikes() {
        let (workspace, ctx) = setup_vcs_fixture();

        let denied = FileReadTool
            .execute(&json!({ "path": ".git/objects/7c/5668ab" }), &ctx)
            .await;
        assert!(!denied.success);
        assert!(denied.error.unwrap().contains("off-limits"));

        let denied_stat = FileStatTool.execute(&json!({ "path": ".git" }), &ctx).await;
        assert!(!denied_stat.success);
        assert!(denied_stat.error.unwrap().contains("off-limits"));

        // lookalike 文件/目录不受影响
        let gitignore = FileReadTool.execute(&json!({ "path": ".gitignore" }), &ctx).await;
        assert!(gitignore.success, "{:?}", gitignore.error);
        let github = FileReadTool
            .execute(&json!({ "path": ".github/workflows/ci.yml" }), &ctx)
            .await;
        assert!(github.success, "{:?}", github.error);
        let stat_ok = FileStatTool.execute(&json!({ "path": ".gitignore" }), &ctx).await;
        assert!(stat_ok.success, "{:?}", stat_ok.error);

        let _ = std::fs::remove_dir_all(workspace);
    }

    #[tokio::test]
    async fn file_write_and_patch_reject_vcs_internals() {
        let (workspace, ctx) = setup_vcs_fixture();

        let write_denied = FileWriteTool
            .execute(
                &json!({ "path": ".git/hooks/pre-commit", "content": "#!/bin/sh" }),
                &ctx,
            )
            .await;
        assert!(!write_denied.success);
        assert!(write_denied.error.unwrap().contains("off-limits"));
        assert!(!workspace.join(".git").join("hooks").exists());

        // 尚不存在的 VCS 目录同样在解析阶段被拒（不会顺手创建 .hg）
        let hg_denied = FileWriteTool
            .execute(&json!({ "path": ".hg/hgrc", "content": "x" }), &ctx)
            .await;
        assert!(!hg_denied.success);
        assert!(!workspace.join(".hg").exists());

        let patch_denied = FilePatchTool
            .execute(
                &json!({ "path": ".git/config", "old_text": "[core]", "new_text": "[hack]" }),
                &ctx,
            )
            .await;
        assert!(!patch_denied.success);
        assert_eq!(
            std::fs::read_to_string(workspace.join(".git").join("config")).unwrap(),
            "[core]\n"
        );

        // `.gitignore` 是普通文件：写入不受影响
        let gitignore_write = FileWriteTool
            .execute(&json!({ "path": ".gitignore", "content": "dist/\n" }), &ctx)
            .await;
        assert!(gitignore_write.success, "{:?}", gitignore_write.error);

        let _ = std::fs::remove_dir_all(workspace);
    }

    #[tokio::test]
    async fn file_list_hides_vcs_dirs_and_rejects_listing_them() {
        let (workspace, ctx) = setup_vcs_fixture();

        let listed = FileListTool
            .execute(&json!({ "path": ".", "recursive": true }), &ctx)
            .await;
        assert!(listed.success, "{:?}", listed.error);
        let names: Vec<String> = listed.output["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["name"].as_str().map(str::to_string))
            .collect();
        assert!(names.iter().any(|n| n == ".gitignore"));
        assert!(names.iter().any(|n| n == ".github"));
        assert!(names.iter().any(|n| n == "ci.yml"), "recursion should still work");
        assert!(!names.iter().any(|n| n == ".git"));
        assert!(
            !names.iter().any(|n| n == "config" || n == "objects"),
            ".git subtree must not be recursed into"
        );

        let denied = FileListTool.execute(&json!({ "path": ".git" }), &ctx).await;
        assert!(!denied.success);
        assert!(denied.error.unwrap().contains("off-limits"));

        let _ = std::fs::remove_dir_all(workspace);
    }

    #[tokio::test]
    async fn file_search_skips_vcs_directories() {
        let (workspace, ctx) = setup_vcs_fixture();

        let all = FileSearchTool.execute(&json!({ "pattern": "*" }), &ctx).await;
        assert!(all.success, "{:?}", all.error);
        let matches: Vec<String> = all.output["matches"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m.as_str().map(str::to_string))
            .collect();
        assert!(matches.iter().any(|m| m == "hello.txt"));
        assert!(matches.iter().any(|m| m.ends_with("ci.yml")));
        assert!(
            matches
                .iter()
                .all(|m| vcs_internal_component(Path::new(m)).is_none()),
            "no match may come from VCS internals: {matches:?}"
        );

        // `.git*` 通配符仍能找到 lookalike，但 `.git` 目录本身不出现
        let lookalikes = FileSearchTool
            .execute(&json!({ "pattern": ".git*" }), &ctx)
            .await;
        let names: Vec<String> = lookalikes.output["matches"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m.as_str().map(str::to_string))
            .collect();
        assert!(names.iter().any(|m| m == ".gitignore"));
        assert!(names.iter().any(|m| m == ".github"));
        assert!(!names.iter().any(|m| m == ".git"));

        let _ = std::fs::remove_dir_all(workspace);
    }

    #[test]
    fn resolves_new_nested_paths_without_relaxing_workspace_boundary() {
        let workspace =
            std::env::temp_dir().join(format!("monolith-tools-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&workspace).unwrap();
        let ctx = test_context(workspace.clone());

        let new_path = resolve_workspace_path("nested/new.txt", &ctx).unwrap();
        assert!(new_path.starts_with(workspace.canonicalize().unwrap()));
        assert!(resolve_workspace_path("../outside.txt", &ctx).is_err());

        std::fs::remove_dir_all(workspace).unwrap();
    }

    #[tokio::test]
    async fn file_write_creates_new_parent_directories_inside_workspace() {
        let workspace =
            std::env::temp_dir().join(format!("monolith-file-write-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&workspace).unwrap();
        let ctx = test_context(workspace.clone());
        let result = FileWriteTool
            .execute(
                &serde_json::json!({
                    "path": "nested/new.txt",
                    "content": "created by runtime",
                    "create_dirs": true,
                }),
                &ctx,
            )
            .await;

        assert!(result.success, "file.write failed: {:?}", result.error);
        assert_eq!(
            std::fs::read_to_string(workspace.join("nested/new.txt")).unwrap(),
            "created by runtime"
        );
        std::fs::remove_dir_all(workspace).unwrap();
    }
}

fn search_files(dir: &Path, pattern: &str, root: &Path, matches: &mut Vec<String>, max: usize) {
    if matches.len() >= max {
        return;
    }

    let Ok(reader) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in reader.flatten() {
        if matches.len() >= max {
            return;
        }

        let name = entry.file_name().to_string_lossy().to_string();
        // VCS 内部目录跳过：不作为匹配结果，也不递归进入
        if is_vcs_internal_name(&name) {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);

        if glob_match(pattern, &name) {
            if let Ok(rel) = entry.path().strip_prefix(root) {
                matches.push(rel.to_string_lossy().to_string());
            }
        }

        if is_dir && depth_check(dir, root) < 10 {
            search_files(&entry.path(), pattern, root, matches, max);
        }
    }
}

fn depth_check(dir: &Path, root: &Path) -> usize {
    dir.strip_prefix(root)
        .map(|p| p.components().count())
        .unwrap_or(0)
}

/// 简单 glob 匹配（支持 * 和 ?）
fn glob_match(pattern: &str, name: &str) -> bool {
    // 简化实现：将 glob 转为正则
    let regex_str: String = pattern
        .chars()
        .map(|c| match c {
            '*' => ".*".to_string(),
            '?' => ".".to_string(),
            c if c.is_alphanumeric() || c == '.' || c == '-' || c == '_' => c.to_string(),
            _ => format!("\\{}", c),
        })
        .collect();

    regex::Regex::new(&format!("^{}$", regex_str))
        .map(|re| re.is_match(name))
        .unwrap_or(false)
}
