//! Git Worktree 隔离与文件冲突检测 (P3-006, P3-007)
//!
//! P3-006: 并行写代码的 Agent 默认独立 Worktree
//! P3-007: 文件所有权与冲突预警
//! P3-FW-GIT-004: Agent Worktree 创建、清理和恢复
//! P3-FW-GIT-005: 并行 Agent 文件冲突检测

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Worktree 信息
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreeInfo {
    pub id: String,
    pub path: String,
    pub branch: String,
    pub agent_id: String,
    pub session_id: String,
    pub thread_id: String,
    pub created_at_ms: i64,
    pub active: bool,
}

/// Worktree 管理器
pub struct WorktreeManager {
    /// thread_id → WorktreeInfo
    worktrees: Arc<Mutex<HashMap<String, WorktreeInfo>>>,
    /// repo_root → 可用 worktree 路径列表
    repo_roots: Arc<Mutex<HashMap<String, Vec<PathBuf>>>>,
}

/// git 子进程统一入口：Windows 下设 CREATE_NO_WINDOW，避免 GUI 进程弹出控制台窗口
fn git_command() -> std::process::Command {
    let mut cmd = std::process::Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

impl WorktreeManager {
    pub fn new() -> Self {
        Self {
            worktrees: Arc::new(Mutex::new(HashMap::new())),
            repo_roots: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 为 Agent 创建独立 Worktree (P3-006)
    pub async fn create_worktree(
        &self,
        repo_root: &Path,
        agent_id: &str,
        session_id: &str,
        thread_id: &str,
    ) -> Result<WorktreeInfo, String> {
        let wt_id = format!(
            "wt-{}",
            uuid::Uuid::now_v7().to_string().split('-').next().unwrap()
        );
        let branch_name = format!("cor/agent-{}", &agent_id[..8.min(agent_id.len())]);
        let wt_path = repo_root
            .parent()
            .unwrap_or(repo_root)
            .join(".monolith-worktrees")
            .join(&wt_id);

        // git worktree add -b <branch> <path> HEAD
        let output = git_command()
            .args([
                "worktree",
                "add",
                "-b",
                &branch_name,
                wt_path.to_str().unwrap_or(""),
                "HEAD",
            ])
            .current_dir(repo_root)
            .output()
            .map_err(|e| e.to_string())?;

        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).to_string());
        }

        let info = WorktreeInfo {
            id: wt_id,
            path: wt_path.to_string_lossy().to_string(),
            branch: branch_name,
            agent_id: agent_id.to_string(),
            session_id: session_id.to_string(),
            thread_id: thread_id.to_string(),
            created_at_ms: chrono::Utc::now().timestamp_millis(),
            active: true,
        };

        self.worktrees
            .lock()
            .await
            .insert(thread_id.to_string(), info.clone());
        Ok(info)
    }

    /// 清理 Worktree (P3-FW-GIT-004)
    pub async fn remove_worktree(&self, thread_id: &str, repo_root: &Path) -> Result<(), String> {
        let info = self.worktrees.lock().await.remove(thread_id);
        if let Some(info) = info {
            // git worktree remove <path>
            let _ = git_command()
                .args(["worktree", "remove", "--force", &info.path])
                .current_dir(repo_root)
                .output();

            // git branch -D <branch>
            let _ = git_command()
                .args(["branch", "-D", &info.branch])
                .current_dir(repo_root)
                .output();
        }
        Ok(())
    }

    /// 获取所有活跃 worktree
    pub async fn list_worktrees(&self) -> Vec<WorktreeInfo> {
        self.worktrees
            .lock()
            .await
            .values()
            .filter(|w| w.active)
            .cloned()
            .collect()
    }

    /// 获取指定 thread 的 worktree
    pub async fn get_worktree(&self, thread_id: &str) -> Option<WorktreeInfo> {
        self.worktrees.lock().await.get(thread_id).cloned()
    }

    /// 恢复中断的 worktree (P3-FW-GIT-004)
    pub async fn recover_worktrees(&self, repo_root: &Path) -> Result<Vec<WorktreeInfo>, String> {
        let output = git_command()
            .args(["worktree", "list", "--porcelain"])
            .current_dir(repo_root)
            .output()
            .map_err(|e| e.to_string())?;

        let text = String::from_utf8_lossy(&output.stdout);
        let mut recovered = Vec::new();

        for line in text.lines() {
            if line.starts_with("worktree ") {
                let path = line[9..].to_string();
                // 检查是否是 cor worktree
                if path.contains(".monolith-worktrees") {
                    // 尝试从路径中提取 worktree ID
                    let wt_id = path
                        .split(std::path::MAIN_SEPARATOR)
                        .last()
                        .unwrap_or("")
                        .to_string();
                    recovered.push(WorktreeInfo {
                        id: wt_id,
                        path,
                        branch: String::new(),
                        agent_id: String::new(),
                        session_id: String::new(),
                        thread_id: String::new(),
                        created_at_ms: 0,
                        active: true,
                    });
                }
            }
        }

        Ok(recovered)
    }
}

impl Default for WorktreeManager {
    fn default() -> Self {
        Self::new()
    }
}

/// 文件所有权追踪 (P3-007)
pub struct FileOwnershipTracker {
    /// file_path → 持有写权限的 thread_id 集合
    ownership: Arc<Mutex<HashMap<String, HashSet<String>>>>,
}

impl FileOwnershipTracker {
    pub fn new() -> Self {
        Self {
            ownership: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 声明文件所有权
    pub async fn claim(&self, file_path: &str, thread_id: &str) -> Result<(), OwnershipConflict> {
        let file_path = normalize_file_path(file_path);
        let mut ownership = self.ownership.lock().await;
        let owners = ownership.entry(file_path.clone()).or_default();

        if owners.is_empty() {
            owners.insert(thread_id.to_string());
            Ok(())
        } else if owners.contains(thread_id) {
            Ok(())
        } else {
            Err(OwnershipConflict {
                file_path: file_path.to_string(),
                current_owners: owners.iter().cloned().collect(),
            })
        }
    }

    /// 释放文件所有权
    pub async fn release(&self, file_path: &str, thread_id: &str) {
        let file_path = normalize_file_path(file_path);
        let mut ownership = self.ownership.lock().await;
        if let Some(owners) = ownership.get_mut(&file_path) {
            owners.remove(thread_id);
            if owners.is_empty() {
                ownership.remove(&file_path);
            }
        }
    }

    /// 释放 thread 的所有所有权
    pub async fn release_all(&self, thread_id: &str) {
        let mut ownership = self.ownership.lock().await;
        ownership.retain(|_, owners| {
            owners.remove(thread_id);
            !owners.is_empty()
        });
    }

    /// 检查文件是否有冲突
    pub async fn check_conflict(
        &self,
        file_path: &str,
        thread_id: &str,
    ) -> Option<OwnershipConflict> {
        let file_path = normalize_file_path(file_path);
        let ownership = self.ownership.lock().await;
        if let Some(owners) = ownership.get(&file_path) {
            if !owners.is_empty() && !owners.contains(thread_id) {
                return Some(OwnershipConflict {
                    file_path: file_path.to_string(),
                    current_owners: owners.iter().cloned().collect(),
                });
            }
        }
        None
    }

    /// 获取所有冲突
    pub async fn list_conflicts(&self) -> Vec<OwnershipConflict> {
        let ownership = self.ownership.lock().await;
        ownership
            .iter()
            .filter(|(_, owners)| owners.len() > 1)
            .map(|(path, owners)| OwnershipConflict {
                file_path: path.clone(),
                current_owners: owners.iter().cloned().collect(),
            })
            .collect()
    }

    /// 获取所有已声明文件
    pub async fn list_claimed_files(&self) -> Vec<(String, Vec<String>)> {
        let ownership = self.ownership.lock().await;
        ownership
            .iter()
            .map(|(path, owners)| (path.clone(), owners.iter().cloned().collect()))
            .collect()
    }
}

impl Default for FileOwnershipTracker {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize_file_path(file_path: &str) -> String {
    let normalized_separators = file_path.replace('\\', "/");
    let is_absolute = normalized_separators.starts_with('/');
    let mut components = Vec::new();
    for component in normalized_separators.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                if components.last().is_some_and(|value| *value != "..") {
                    components.pop();
                } else if !is_absolute {
                    components.push("..".to_string());
                }
            }
            value => components.push(value.to_string()),
        }
    }
    let mut result = components.join("/");
    if is_absolute {
        result.insert(0, '/');
    }
    if cfg!(windows) {
        result.make_ascii_lowercase();
    }
    result
}

/// 文件所有权冲突
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnershipConflict {
    pub file_path: String,
    pub current_owners: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::FileOwnershipTracker;

    #[tokio::test]
    async fn ownership_claims_use_one_key_for_relative_path_aliases() {
        let tracker = FileOwnershipTracker::new();
        tracker.claim("src\\lib.rs", "thread-a").await.unwrap();
        let conflict = tracker.claim("./src/lib.rs", "thread-b").await.unwrap_err();
        assert_eq!(conflict.file_path, "src/lib.rs");
        assert_eq!(conflict.current_owners, vec!["thread-a".to_string()]);

        tracker.release("src/./lib.rs", "thread-a").await;
        tracker.claim("src/lib.rs", "thread-b").await.unwrap();
    }
}
