// 异常退出检测 — running.marker 生命周期
//
// 应用是单实例（tauri-plugin-single-instance 最先注册），不存在并发实例
// 误判：启动时 marker 残留 ⇔ 上一次运行没有走到 RunEvent::Exit 清理
//（崩溃 / 强杀 / 断电）。生命周期：
// 1. 启动（lib.rs setup，data_root 解析后）：detect_and_write_marker ——
//    检测残留并（重新）写入本次运行标记，结果记入 AppState.unclean_shutdown，
//    经 get_startup_health 暴露给前端做一次性恢复提示；
// 2. 正常退出（RunEvent::Exit，托盘 Exit / 菜单 Quit / 关闭偏好 quit 均经
//    app.exit(0) 走到）：clear_marker 删除标记。

use std::path::{Path, PathBuf};

const MARKER_FILE: &str = "running.marker";

pub(crate) fn marker_path(data_root: &Path) -> PathBuf {
    data_root.join(MARKER_FILE)
}

/// 检测上次是否异常退出，并（重新）写入本次运行标记。
/// 返回 true ⇔ marker 已存在（上一次未正常退出）。写入失败返回 Err，
/// 调用方只记日志不阻断启动：检测是尽力而为的体验增强，不是硬依赖。
pub(crate) fn detect_and_write_marker(data_root: &Path) -> std::io::Result<bool> {
    let marker = marker_path(data_root);
    let was_running = marker.is_file();
    // 内容仅供人工排查（进程 PID）；检测本身只看文件是否存在。
    std::fs::write(&marker, format!("pid={}\n", std::process::id()))?;
    Ok(was_running)
}

/// 正常退出清理：删除运行标记。文件不存在视为成功（幂等）。
pub(crate) fn clear_marker(data_root: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(marker_path(data_root)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::{clear_marker, detect_and_write_marker, marker_path};

    fn test_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("monolith-startup-health-{}", uuid::Uuid::now_v7()))
    }

    #[test]
    fn first_start_reports_clean_and_writes_marker() {
        let root = test_dir();
        std::fs::create_dir_all(&root).unwrap();

        assert!(!detect_and_write_marker(&root).unwrap());
        assert!(marker_path(&root).is_file());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn start_after_clean_exit_reports_clean() {
        let root = test_dir();
        std::fs::create_dir_all(&root).unwrap();

        // 第一次运行 + 正常退出（RunEvent::Exit 清理）
        detect_and_write_marker(&root).unwrap();
        clear_marker(&root).unwrap();
        assert!(!marker_path(&root).exists());

        // 第二次启动：无残留 → false
        assert!(!detect_and_write_marker(&root).unwrap());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn start_after_crash_reports_unclean_then_recovers() {
        let root = test_dir();
        std::fs::create_dir_all(&root).unwrap();

        // 第一次运行「崩溃」：不经过 clear_marker，标记残留
        detect_and_write_marker(&root).unwrap();

        // 第二次启动：检测到残留 → true，同时标记被重新写入
        assert!(detect_and_write_marker(&root).unwrap());
        assert!(marker_path(&root).is_file());

        // 本次正常退出后，第三次启动回到 false（不粘滞）
        clear_marker(&root).unwrap();
        assert!(!detect_and_write_marker(&root).unwrap());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn clear_marker_is_idempotent_when_marker_is_absent() {
        let root = test_dir();
        std::fs::create_dir_all(&root).unwrap();

        assert!(clear_marker(&root).is_ok());
        let _ = std::fs::remove_dir_all(root);
    }
}
