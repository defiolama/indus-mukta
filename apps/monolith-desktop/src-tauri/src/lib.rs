// Monolith Desktop — Tauri 后端入口
//
// 所有前端通过类型化 Command 调用此处的函数

#[cfg(all(test, target_os = "windows"))]
#[link(name = "monolith-common-controls", kind = "static")]
#[allow(dead_code)]
extern "C" {
    fn monolith_common_controls_manifest_anchor();
}

mod commands;
mod pty;
mod skill;
mod startup_health;
mod state;
mod tray;
mod user_config;

use state::{AppState, EffectiveStoragePaths};
use std::sync::Arc;
use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::{Emitter, Manager};

async fn verify_sqlite_file(path: &std::path::Path) -> std::io::Result<()> {
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path)
        .read_only(true);
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .map_err(|error| std::io::Error::other(format!("SQLite open failed: {error}")))?;
    let result: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&pool)
        .await
        .map_err(|error| {
            std::io::Error::other(format!("SQLite integrity check failed: {error}"))
        })?;
    pool.close().await;
    if result != "ok" {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("SQLite integrity check returned {result}"),
        ));
    }
    Ok(())
}

async fn migrate_legacy_database(
    legacy: &std::path::Path,
    target: &std::path::Path,
) -> std::io::Result<()> {
    use std::io::{Read, Write};

    if target.exists() {
        verify_sqlite_file(target).await?;
        return Ok(());
    }
    if !legacy.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("legacy database does not exist: {}", legacy.display()),
        ));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = target.with_extension("sqlite3.migrating");
    let _ = std::fs::remove_file(&temporary);
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
            "{}{}",
            temporary.display(),
            suffix
        )));
    }
    std::fs::copy(legacy, &temporary).map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!("copy legacy database failed: {error}"),
        )
    })?;

    // A live SQLite database may have committed pages in WAL. Preserve the
    // sidecars under the temporary basename before validating or renaming it.
    for suffix in ["-wal", "-shm"] {
        let source_sidecar = std::path::PathBuf::from(format!("{}{}", legacy.display(), suffix));
        if source_sidecar.exists() {
            let target_sidecar =
                std::path::PathBuf::from(format!("{}{}", temporary.display(), suffix));
            std::fs::copy(source_sidecar, target_sidecar).map_err(|error| {
                std::io::Error::new(error.kind(), format!("copy SQLite sidecar failed: {error}"))
            })?;
        }
    }

    let mut header = [0_u8; 16];
    std::fs::File::open(&temporary)?.read_exact(&mut header)?;
    if &header != b"SQLite format 3\0" {
        let _ = std::fs::remove_file(&temporary);
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
                "{}{}",
                temporary.display(),
                suffix
            )));
        }
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "legacy file is not a SQLite database",
        ));
    }
    #[cfg(not(windows))]
    std::fs::File::open(&temporary)
        .and_then(|file| file.sync_all())
        .map_err(|error| {
            std::io::Error::new(
                error.kind(),
                format!("sync migrated database failed: {error}"),
            )
        })?;
    if let Err(error) = verify_sqlite_file(&temporary).await {
        let _ = std::fs::remove_file(&temporary);
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
                "{}{}",
                temporary.display(),
                suffix
            )));
        }
        return Err(error);
    }
    std::fs::rename(&temporary, target).map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!("rename migrated database into place failed: {error}"),
        )
    })?;
    for suffix in ["-wal", "-shm"] {
        let temporary_sidecar =
            std::path::PathBuf::from(format!("{}{}", temporary.display(), suffix));
        let target_sidecar = std::path::PathBuf::from(format!("{}{}", target.display(), suffix));
        if temporary_sidecar.exists() {
            if let Err(error) = std::fs::rename(&temporary_sidecar, &target_sidecar) {
                let _ = std::fs::remove_file(target);
                for cleanup_suffix in ["-wal", "-shm"] {
                    let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
                        "{}{}",
                        target.display(),
                        cleanup_suffix
                    )));
                }
                return Err(error);
            }
        }
    }
    let marker = target.with_extension("sqlite3.migration.json");
    let marker_temp = marker.with_extension("json.migrating");
    let marker_result = (|| -> std::io::Result<()> {
        let mut marker_file = std::fs::File::create(&marker_temp)?;
        let marker_json = format!(
            "{{\"from\":\"{}\",\"to\":\"{}\",\"version\":1}}",
            legacy.display(),
            target.display()
        );
        marker_file.write_all(marker_json.as_bytes())?;
        marker_file.sync_all()?;
        std::fs::rename(&marker_temp, &marker)
    })();
    if let Err(error) = marker_result {
        let _ = std::fs::remove_file(&marker_temp);
        let _ = std::fs::remove_file(target);
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
                "{}{}",
                target.display(),
                suffix
            )));
        }
        return Err(std::io::Error::new(
            error.kind(),
            format!("write migration marker failed: {error}"),
        ));
    }
    Ok(())
}

fn legacy_app_data_dir(app_data_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let candidate = app_data_dir.parent()?.join("com.cor.desktop");
    (candidate != app_data_dir && candidate.is_dir()).then_some(candidate)
}

/// 应用数据根目录：用户主目录下的 .Monolith（Windows 上为 C:\Users\<user>\.Monolith），
/// 与 .claude/.cursor 的布局风格一致。
pub(crate) fn monolith_data_root_from(home_dir: &std::path::Path) -> std::path::PathBuf {
    home_dir.join(".IndusFree")
}

/// 用户级 Skills 目录：`~/.Monolith/skills/<id>/SKILL.md`
pub(crate) fn monolith_skills_dir() -> std::path::PathBuf {
    dirs::home_dir()
        .map(|home| monolith_data_root_from(&home).join("skills"))
        .unwrap_or_else(|| std::path::PathBuf::from(".IndusFree").join("skills"))
}

/// 旧数据库位置候选（仅当 ~/.Monolith 下无数据库时查找），按优先序：
/// 1. %APPDATA%\com.monolith.desktop\monolith.sqlite3（上一代当前库）
/// 2. %APPDATA%\com.cor.desktop\cor.sqlite3（更早的品牌名）
/// 3. %APPDATA%\com.monolith.desktop\cor.sqlite3（历史上 com.cor 目录缺失时的旧回退位置）
fn legacy_database_candidates(old_app_data_dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut candidates = vec![old_app_data_dir.join("monolith.sqlite3")];
    if let Some(cor_dir) = legacy_app_data_dir(old_app_data_dir) {
        candidates.push(cor_dir.join("cor.sqlite3"));
    }
    candidates.push(old_app_data_dir.join("cor.sqlite3"));
    candidates
}

/// 解析数据库路径。必须在连接池打开之前调用。
///
/// - 新位置已有数据库 → 直接使用（迁移只做一次，不再看旧位置）；
/// - 新位置为空且旧位置存在 → 整体复制数据库及 -wal/-shm 伴生文件到新位置后使用；
/// - 复制失败 → 回退旧路径并记录错误日志，绝不静默丢数据；
/// - 新旧均无 → 返回新位置，由 init_database 全新建库。
async fn prepare_database_path(
    data_root: &std::path::Path,
    old_app_data_dir: &std::path::Path,
) -> std::path::PathBuf {
    let db_path = data_root.join("monolith.sqlite3");
    if db_path.exists() {
        return db_path;
    }
    let Some(source) = legacy_database_candidates(old_app_data_dir)
        .into_iter()
        .find(|candidate| candidate.is_file())
    else {
        return db_path;
    };
    match migrate_legacy_database(&source, &db_path).await {
        Ok(()) => {
            tracing::info!(
                from = %source.display(),
                to = %db_path.display(),
                "migrated database into the Monolith home directory"
            );
            db_path
        }
        Err(error) => {
            tracing::error!(
                %error,
                from = %source.display(),
                "database migration to the Monolith home directory failed; falling back to the legacy database path"
            );
            source
        }
    }
}

/// 解析 artifacts / local-models 等数据子目录：新位置存在则用新位置；否则旧位置已有
/// 数据时原地沿用（数据库行内保存的是绝对路径，原地沿用即保持一致；也避免启动时复制
/// 大体积模型目录，本地模型可通过应用内“迁移存储”自行搬迁）；全新安装落在 ~/.Monolith 下。
fn resolve_data_directory(
    data_root: &std::path::Path,
    old_app_data_dir: &std::path::Path,
    name: &str,
) -> std::path::PathBuf {
    let preferred = data_root.join(name);
    if preferred.exists() {
        return preferred;
    }
    let mut legacy_roots = vec![old_app_data_dir.to_path_buf()];
    if let Some(cor_dir) = legacy_app_data_dir(old_app_data_dir) {
        legacy_roots.push(cor_dir);
    }
    legacy_roots
        .into_iter()
        .map(|root| root.join(name))
        .find(|candidate| candidate.is_dir())
        .unwrap_or(preferred)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,cor=debug".into()),
        )
        .init();

    tauri::Builder::default()
        // single-instance 必须最先注册：第二次启动只恢复并聚焦已有窗口，
        // 避免重复托盘图标与同时写入同一数据库
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            tray::show_main_window(app);
        }))
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // 初始化数据库：应用数据统一存放在 ~/.Monolith（与 .claude/.cursor 同风格）。
            // 旧版本数据位于 %APPDATA%\com.monolith.desktop / com.cor.desktop，首次启动
            // 时在连接池打开之前把数据库整体复制过来（含 -wal/-shm），失败则回退旧路径。
            let app_data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to get app data dir");

            // 锚点根 ~/.Monolith：config.json 与凭据文件固定在这里，不随
            // storage.data_root 覆盖挪动（文档《用户配置文件》§一：锚点不挪，
            // 只允许配置把数据挪走）。home 缺失时回退 app_data_dir（既有行为）。
            let home_dir = dirs::home_dir();
            let anchor_root = home_dir
                .as_deref()
                .map(monolith_data_root_from)
                .unwrap_or_else(|| {
                    tracing::error!(
                        "failed to resolve user home directory; keeping data in the app data dir"
                    );
                    app_data_dir.clone()
                });
            std::fs::create_dir_all(&anchor_root).expect("failed to create Monolith data dir");

            // 凭据文件（credentials.json，Windows 下 DPAPI 加密）固定在锚点根。
            monolith_security::set_credential_data_root(&anchor_root);

            // 用户配置：缺文件写模板；损坏 JSON / 非法枚举降级默认并 warn，
            // 绝不覆盖用户文件（user_config::load 契约）。
            let user_config = home_dir
                .as_deref()
                .map(user_config::load)
                .unwrap_or_default();

            // storage.data_root 覆盖（非空绝对路径才生效）：数据库 / artifacts /
            // local-models 换根读写。只影响本次启动，不迁移数据（文档 §三）；
            // 覆盖根目录不可用时回退默认锚点，启动不因配置手误失败。
            let data_root_override = user_config.storage.data_root_override();
            let (data_root, data_root_overridden) = match data_root_override {
                Some(root) => match std::fs::create_dir_all(&root) {
                    Ok(()) => (root, true),
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            root = %root.display(),
                            "storage.data_root from config.json is not usable; falling back to the default data root"
                        );
                        (anchor_root.clone(), false)
                    }
                },
                None => (anchor_root.clone(), false),
            };

            // 异常退出检测（startup_health.rs）：data_root 解析完成后立即
            // 检测 running.marker 残留并（重新）写入本次运行标记 —— 残留 ⇔
            // 上一次没有走到 RunEvent::Exit 清理（单实例插件已排除并发实例
            // 误判）。结果在 state 创建后写入 AppState.unclean_shutdown；
            // 写入失败只记日志，本次检测按 false 处理，不阻断启动。
            let unclean_shutdown = match startup_health::detect_and_write_marker(&data_root) {
                Ok(unclean) => {
                    if unclean {
                        tracing::warn!(
                            "previous run did not exit cleanly (running.marker was left behind)"
                        );
                    }
                    unclean
                }
                Err(error) => {
                    tracing::warn!(
                        %error,
                        "failed to write running.marker; unclean shutdown detection is disabled for this run"
                    );
                    false
                }
            };

            // 覆盖根不参与 AppData 旧库迁移：只在该根下读写（缺库则全新建库），
            // 避免把过期旧库复制进用户指定目录、遮蔽 ~/.Monolith 的现役数据。
            let db_path = if data_root_overridden {
                data_root.join("monolith.sqlite3")
            } else {
                tauri::async_runtime::block_on(prepare_database_path(
                    &data_root,
                    &app_data_dir,
                ))
            };
            tracing::info!("database path: {}", db_path.display());

            let pool = tauri::async_runtime::block_on(async {
                monolith_db::init_database(&db_path)
                    .await
                    .expect("failed to init database")
            });

            // 恢复 interrupted 状态
            let session_repo = monolith_db::SessionRepository::new(pool.clone());
            let interrupted =
                tauri::async_runtime::block_on(async { session_repo.recover_interrupted().await });
            if let Ok(ref list) = interrupted {
                if !list.is_empty() {
                    tracing::warn!("recovered {} interrupted turn(s)", list.len());
                }
            }

            // 产品决定（2026-08-13）：未选择文件夹的会话默认归属 Home 工作区
            // （send_message · resolve_session_workspace_path 回退主目录），与
            // Claude Code 行为一致。历史版本此处有「启动清理」把 home 工作区
            // 解绑删除，会持续抵消上述归属逻辑，已随需求撤销。

            // artifacts / local-models 目录优先级：config 显式目录（绝对路径）
            // > data_root 覆盖派生（<data_root>/<name>，覆盖根不做 AppData 旧位置
            // 沿用扫描） > 既有 resolve_data_directory 解析。
            let artifact_root = user_config
                .storage
                .artifacts_dir_override()
                .unwrap_or_else(|| {
                    if data_root_overridden {
                        data_root.join("artifacts")
                    } else {
                        resolve_data_directory(&data_root, &app_data_dir, "artifacts")
                    }
                });
            let local_model_root = user_config
                .storage
                .local_models_dir_override()
                .unwrap_or_else(|| {
                    if data_root_overridden {
                        data_root.join("local-models")
                    } else {
                        resolve_data_directory(&data_root, &app_data_dir, "local-models")
                    }
                });
            let state = Arc::new(
                AppState::new(pool, artifact_root.clone(), local_model_root.clone())
                    .with_user_config(
                        user_config,
                        EffectiveStoragePaths {
                            home_dir: home_dir.unwrap_or_else(|| anchor_root.clone()),
                            data_root: data_root.clone(),
                            artifacts_dir: artifact_root,
                            local_models_dir: local_model_root,
                        },
                    ),
            );
            state
                .unclean_shutdown
                .store(unclean_shutdown, std::sync::atomic::Ordering::SeqCst);

            // 中断会话事件化（§17.2 第 2 条）：启动扫描早于前端监听就绪，
            // 结果暂存到 AppState；前端调用 frontend_listeners_ready 后补发
            // InterruptedSessionDetected 事件。
            if let Ok(list) = interrupted {
                if !list.is_empty() {
                    *state
                        .pending_interrupted
                        .lock()
                        .expect("pending_interrupted lock poisoned at startup") = list;
                }
            }

            let restored_tasks = tauri::async_runtime::block_on(state.restore_tasks())
                .expect("failed to restore durable agent tasks");
            if restored_tasks > 0 {
                tracing::info!(count = restored_tasks, "restored durable agent tasks");
            }

            // 内置品牌 seed（§7）：启动时 upsert 内置品牌（存在则保留用户修改），
            // SVG 经安全清洗并计算 hash。失败只记录日志，不阻断启动。
            match tauri::async_runtime::block_on(state.provider_repo.ensure_builtin_brands()) {
                Ok(inserted) if inserted > 0 => {
                    tracing::info!(count = inserted, "seeded builtin provider brands");
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(%error, "failed to seed builtin provider brands");
                }
            }

            // 存量 Provider 品牌一次性回填（§10 保守迁移）：仅 brand_id 为空且
            // 名称/域名/模型标识能与注册表词边界精确匹配者；逐条记日志。
            // 失败只记录日志，不阻断启动。
            match tauri::async_runtime::block_on(state.provider_repo.backfill_provider_brands()) {
                Ok(applied) if !applied.is_empty() => {
                    for (provider_name, brand_id) in &applied {
                        tracing::info!(
                            provider = %provider_name,
                            brand = %brand_id,
                            "backfilled provider brand"
                        );
                    }
                    tracing::info!(count = applied.len(), "provider brand backfill complete");
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(%error, "provider brand backfill failed");
                }
            }

            // Indus Free does not start multi-agent background scheduling.
            app.manage(state.clone());

            // 系统托盘（§8）：初始化失败时 tray_available 保持 false，
            // 关闭行为回退普通确认，绝不静默隐藏窗口。
            let handle = app.handle().clone();
            match tauri::async_runtime::block_on(tray::init_tray(&handle, &state)) {
                Ok(()) => {
                    state
                        .tray_available
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    tracing::info!("system tray initialized");
                }
                Err(error) => {
                    tracing::error!(%error, "system tray initialization failed; falling back to plain close confirmation");
                }
            }

            // ── 原生应用菜单栏 (UI-005a) ──
            let new_session = MenuItemBuilder::with_id("new_session", "New Session")
                .accelerator("CmdOrCtrl+N")
                .build(app)?;
            let close_session = MenuItemBuilder::with_id("close_session", "Close Session")
                .accelerator("CmdOrCtrl+W")
                .build(app)?;
            let open_folder = MenuItemBuilder::with_id("open_folder", "Open Folder…")
                .accelerator("CmdOrCtrl+O")
                .build(app)?;
            let quit_app = MenuItemBuilder::with_id("quit_app", "Quit")
                .accelerator("CmdOrCtrl+Q")
                .build(app)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let file_menu = SubmenuBuilder::new(app, "File")
                .item(&new_session)
                .item(&close_session)
                .item(&sep)
                .item(&open_folder)
                .item(&sep)
                .item(&quit_app)
                .build()?;

            let undo = PredefinedMenuItem::undo(app, None)?;
            let redo = PredefinedMenuItem::redo(app, None)?;
            let cut = PredefinedMenuItem::cut(app, None)?;
            let copy = PredefinedMenuItem::copy(app, None)?;
            let paste = PredefinedMenuItem::paste(app, None)?;
            let find_item = MenuItemBuilder::with_id("find", "Find…")
                .accelerator("CmdOrCtrl+F")
                .build(app)?;
            let prefs = MenuItemBuilder::with_id("preferences", "Preferences…")
                .accelerator("CmdOrCtrl+Comma")
                .build(app)?;
            let edit_menu = SubmenuBuilder::new(app, "Edit")
                .item(&undo)
                .item(&redo)
                .item(&PredefinedMenuItem::separator(app)?)
                .item(&cut)
                .item(&copy)
                .item(&paste)
                .item(&PredefinedMenuItem::separator(app)?)
                .item(&find_item)
                .item(&sep)
                .item(&prefs)
                .build()?;

            let toggle_sidebar = MenuItemBuilder::with_id("toggle_sidebar", "Toggle Sidebar")
                .accelerator("CmdOrCtrl+B")
                .build(app)?;
            let toggle_inspector = MenuItemBuilder::with_id("toggle_inspector", "Toggle Inspector")
                .accelerator("CmdOrCtrl+Backslash")
                .build(app)?;
            let toggle_terminal = MenuItemBuilder::with_id("toggle_terminal", "Toggle Terminal")
                .accelerator("CmdOrCtrl+Backquote")
                .build(app)?;
            let normal_view = MenuItemBuilder::with_id("normal_view", "Normal View").build(app)?;
            let verbose_view =
                MenuItemBuilder::with_id("verbose_view", "Verbose View").build(app)?;
            let summary_view =
                MenuItemBuilder::with_id("summary_view", "Summary View").build(app)?;
            let cmd_palette = MenuItemBuilder::with_id("cmd_palette", "Command Palette…")
                .accelerator("CmdOrCtrl+Shift+P")
                .build(app)?;
            let view_menu = SubmenuBuilder::new(app, "View")
                .item(&toggle_sidebar)
                .item(&toggle_inspector)
                .item(&toggle_terminal)
                .item(&PredefinedMenuItem::separator(app)?)
                .item(&normal_view)
                .item(&verbose_view)
                .item(&summary_view)
                .item(&PredefinedMenuItem::separator(app)?)
                .item(&cmd_palette)
                .build()?;

            let docs = MenuItemBuilder::with_id("docs", "Documentation").build(app)?;
            let shortcuts = MenuItemBuilder::with_id("shortcuts", "Keyboard Shortcuts")
                .accelerator("CmdOrCtrl+Slash")
                .build(app)?;
            let about = MenuItemBuilder::with_id("about", "About IndusMukta").build(app)?;
            let help_menu = SubmenuBuilder::new(app, "Help")
                .item(&docs)
                .item(&shortcuts)
                .item(&sep)
                .item(&about)
                .build()?;

            let menu = MenuBuilder::new(app)
                .item(&file_menu)
                .item(&edit_menu)
                .item(&view_menu)
                .item(&help_menu)
                .build()?;
            app.set_menu(menu)?;

            // Apply the monitor-aware main dimensions before first show.
            if let Some(window) = app.get_webview_window("main") {
                if let Err(error) = commands::set_window_mode(window.clone(), "main".into()) {
                    tracing::warn!(%error, "failed to size IndusMukta window at startup");
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Provider
            commands::list_providers,
            commands::create_provider,
            commands::update_provider,
            commands::delete_provider,
            commands::get_api_key_mask,
            commands::reveal_provider_api_key,
            // 品牌注册表（§7）与远程模型列表（§5.5 / U1 免保存拉取）
            commands::list_provider_brands,
            commands::list_remote_models,
            commands::list_remote_models_by_config,
            // Model
            commands::list_models,
            commands::create_model,
            commands::delete_model,
            commands::update_model,
            commands::clone_model,
            commands::set_model_enabled,
            commands::set_default_model,
            commands::get_default_model,
            commands::test_provider,
            commands::test_models_batch,
            commands::get_model_test_batch,
            commands::cancel_model_tests,
            commands::list_model_tests,
            commands::mark_model_tests_stale,
            commands::get_model_health,
            commands::list_model_probe_profiles,
            commands::probe_model_capabilities,
            // Collaboration pools
            commands::list_collaboration_pools,
            commands::create_collaboration_pool,
            commands::set_collaboration_member,
            commands::set_collaboration_policy,
            commands::plan_collaboration,
            commands::get_collaboration_execution_plan,
            commands::execute_collaboration_plan,
            commands::cancel_collaboration_plan,
            // Agent
            commands::list_agents,
            commands::create_agent,
            commands::update_agent,
            commands::delete_agent,
            commands::list_tool_grants,
            commands::grant_tool,
            commands::revoke_tool,
            commands::list_routes,
            commands::create_route,
            commands::delete_route,
            // Session
            commands::list_sessions,
            commands::list_workspaces,
            commands::get_usage_overview,
            // 用量页改版：按日 × 模型聚合 + CSV 导出
            commands::usage_daily,
            commands::export_usage_csv,
            commands::create_session,
            commands::rename_session,
            commands::toggle_pinned_session,
            commands::archive_session,
            commands::delete_session,
            commands::remove_workspace,
            // 工作区注册（精修 §3.2：选文件夹即落库，空文件夹也进树）
            commands::register_workspace,
            // Turn 级历史用量（精修 §8.1）
            commands::list_turn_usages,
            // Items（游标分页 §6.2）
            commands::list_items,
            commands::list_latest_items,
            commands::list_items_before,
            commands::send_message,
            commands::ingest_artifact,
            commands::delete_artifact,
            commands::export_artifact,
            commands::set_artifact_retention,
            commands::cleanup_expired_artifacts,
            commands::set_model_capability,
            commands::list_model_capabilities,
            commands::interrupt_session,
            // Tools
            commands::list_tools,
            commands::execute_tool,
            // Approvals
            commands::list_pending_approvals,
            commands::decide_approval,
            // Route simulation
            commands::simulate_route,
            // Subagent delegation
            commands::delegate_task,
            // Context
            commands::compact_context,
            commands::get_context_info,
            // Fork
            commands::fork_session,
            commands::list_threads,
            // Workspace
            commands::list_directory,
            commands::read_file_content,
            commands::write_file_content,
            commands::get_workspace_root,
            // PTY Terminal
            commands::pty_create,
            commands::pty_write,
            commands::pty_resize,
            commands::pty_kill,
            // Search
            commands::search_files,
            commands::search_content,
            // MCP
            commands::mcp_add_server,
            commands::mcp_remove_server,
            commands::mcp_list_servers,
            commands::mcp_start_server,
            commands::mcp_list_tools,
            commands::mcp_list_resources,
            commands::mcp_list_prompts,
            commands::mcp_call_tool,
            commands::mcp_stop_server,
            commands::mcp_import_servers,
            commands::import_mcp_json,
            // Skills（用户级 SKILL.md 闭环）
            commands::skill_list,
            commands::skill_install,
            commands::skill_set_enabled,
            commands::skill_remove,
            commands::skill_get,
            // Skills 发现视图（精修 §5.4：用户级 + 项目级扫描）
            commands::list_skills,
            commands::set_skill_enabled,
            // Git Operations (P2-010)
            commands::git_status,
            commands::git_diff,
            commands::git_show_file,
            commands::git_stage,
            commands::git_unstage,
            commands::git_discard,
            commands::git_commit,
            commands::git_branches,
            commands::git_log,
            commands::git_pull,
            commands::git_push,
            commands::git_checkout_branch,
            commands::git_create_branch,
            commands::git_init,
            commands::git_commit_files,
            commands::gh_pr_list,
            commands::gh_pr_view,
            // File Watch
            commands::watch_directory,
            // Symbol Extraction (P2-007)
            commands::extract_symbols,
            // P3: Multi-Agent Team
            commands::team_snapshot,
            commands::team_set_budget,
            commands::team_get_budget,
            commands::team_add_task,
            commands::team_cancel_task,
            commands::team_pause_task,
            commands::team_resume_task,
            commands::team_takeover_task,
            commands::team_retry_task,
            commands::team_review_task,
            commands::team_build_planner_worker_reviewer,
            commands::team_build_cross_validation,
            commands::team_validate_task_plan,
            commands::team_save_task_plan,
            commands::team_get_task_plan,
            commands::team_list_task_plans,
            commands::team_merge_cross_validation,
            commands::team_dag_topological_sort,
            commands::team_dag_has_cycle,
            // P3: Worktree
            commands::worktree_create,
            commands::worktree_remove,
            commands::worktree_list,
            // P3: File Ownership
            commands::file_claim,
            commands::file_release,
            commands::file_release_all,
            commands::file_conflicts,
            commands::file_claimed_files,
            // P3: Session Tree
            commands::session_tree,
            // P3: Route Fallback
            commands::classify_route_error,
            // P4: Session Search
            commands::search_session_items,
            // P4: DB Maintenance
            commands::db_vacuum,
            commands::db_integrity_check,
            commands::db_backup,
            commands::db_stats,
            // P4: Provider Preset
            commands::export_provider_preset,
            commands::import_provider_preset,
            // P4: Session Export
            commands::export_session,
            // P4: Diagnostics
            commands::export_diagnostics,
            // P5: Workspace Trust
            commands::set_workspace_trust,
            commands::get_workspace_trust,
            // P5: Data Retention
            commands::cleanup_old_data,
            // P5: Tool Whitelist
            commands::set_tool_whitelist,
            commands::get_tool_whitelist,
            // 窗口控制与标题栏行为
            commands::window_action,
            commands::set_window_mode,
            commands::set_window_flight_mode,
            commands::quit_app,
            // 托盘与关闭偏好（§8）
            commands::get_close_preference,
            commands::set_close_preference,
            commands::refresh_tray_menu,
            commands::get_tray_status,
            // 监听就绪信令：补发启动扫描暂存的 InterruptedSessionDetected（§17.2）
            commands::frontend_listeners_ready,
            // 启动健康：异常退出检测（running.marker 残留 → 前端诚实恢复提示）
            commands::get_startup_health,
            // Local Gate（UI-033 本地登录门 PIN）
            commands::has_local_pin,
            commands::set_local_pin,
            commands::verify_local_pin,
            commands::clear_local_pin,
            // 用户配置文件（~/.Monolith/config.json，docs/用户配置文件.md）
            commands::get_user_config,
            commands::update_user_config,
            commands::open_config_file,
            // Local models
        ])
        .on_menu_event(|app, event| {
            // 菜单项事件 → 发送到前端 (UI-005b)
            let id = event.id().as_ref();
            let _ = app.emit("menu-event", id);
        })
        .on_window_event(|window, event| {
            // 拦截关闭请求，交由前端处理（关闭对话框 / 最小化到托盘）
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.emit("desktop-close-requested", ());
            }
        })
        .build(tauri::generate_context!())
        .expect("error while running Monolith application")
        .run(|app_handle, event| {
            // 正常退出（托盘 Exit / 菜单 Quit / 关闭偏好 quit，均经 app.exit(0)
            // 走到 RunEvent::Exit）删除 running.marker；崩溃 / 强杀不会执行到
            // 这里，标记残留即下次启动的异常退出信号（startup_health.rs）。
            if let tauri::RunEvent::Exit = event {
                if let Some(state) = app_handle.try_state::<Arc<AppState>>() {
                    if let Err(error) =
                        startup_health::clear_marker(&state.effective_paths.data_root)
                    {
                        tracing::warn!(%error, "failed to clear running.marker on exit");
                    }
                }
            }
        });
}

#[cfg(test)]
mod migration_tests {
    use super::migrate_legacy_database;

    fn test_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("monolith-db-migration-{}", uuid::Uuid::now_v7()))
    }

    #[tokio::test]
    async fn migrates_sqlite_database_and_writes_marker() {
        let root = test_dir();
        std::fs::create_dir_all(&root).unwrap();
        let legacy = root.join("cor.sqlite3");
        let target = root.join("monolith.sqlite3");
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&legacy)
            .create_if_missing(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE migration_probe (id INTEGER PRIMARY KEY)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        drop(pool);

        let migration = migrate_legacy_database(&legacy, &target).await;
        assert!(migration.is_ok(), "migration failed: {migration:?}");

        assert_eq!(&std::fs::read(&target).unwrap()[..16], b"SQLite format 3\0");
        assert!(target.with_extension("sqlite3.migration.json").is_file());
        assert!(legacy.is_file());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn rejects_non_sqlite_input_without_creating_target() {
        let root = test_dir();
        std::fs::create_dir_all(&root).unwrap();
        let legacy = root.join("cor.sqlite3");
        let target = root.join("monolith.sqlite3");
        std::fs::write(&legacy, b"not sqlite").unwrap();

        assert!(migrate_legacy_database(&legacy, &target).await.is_err());
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn rerunning_migration_is_idempotent_and_revalidates_existing_target() {
        let root = test_dir();
        std::fs::create_dir_all(&root).unwrap();
        let legacy = root.join("cor.sqlite3");
        let target = root.join("monolith.sqlite3");
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&legacy)
            .create_if_missing(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE migration_idempotency_probe (id INTEGER PRIMARY KEY)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        migrate_legacy_database(&legacy, &target).await.unwrap();
        let first_target = std::fs::read(&target).unwrap();
        migrate_legacy_database(&legacy, &target).await.unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), first_target);

        std::fs::write(&target, b"SQLite format 3\0corrupt").unwrap();
        assert!(migrate_legacy_database(&legacy, &target).await.is_err());
        assert!(target.is_file());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn marker_failure_rolls_back_target_and_preserves_legacy_database() {
        let root = test_dir();
        std::fs::create_dir_all(&root).unwrap();
        let legacy = root.join("cor.sqlite3");
        let target = root.join("monolith.sqlite3");
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&legacy)
            .create_if_missing(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE migration_rollback_probe (id INTEGER PRIMARY KEY)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let marker = target.with_extension("sqlite3.migration.json");
        std::fs::create_dir(&marker).unwrap();
        let result = migrate_legacy_database(&legacy, &target).await;
        assert!(result.is_err());
        assert!(!target.exists());
        assert!(legacy.is_file());
        assert!(marker.is_dir());
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod data_root_tests {
    use super::{
        legacy_database_candidates, monolith_data_root_from, prepare_database_path,
        resolve_data_directory,
    };

    fn test_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("monolith-data-root-{}", uuid::Uuid::now_v7()))
    }

    async fn create_database(path: &std::path::Path, table: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query(&format!("CREATE TABLE {table} (id INTEGER PRIMARY KEY)"))
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    }

    async fn table_exists(path: &std::path::Path, table: &str) -> bool {
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .read_only(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        let found: Option<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?")
                .bind(table)
                .fetch_optional(&pool)
                .await
                .unwrap();
        pool.close().await;
        found.is_some()
    }

    // ── 路径解析（HOME 注入） ──────────────────────────

    #[test]
    fn data_root_is_dot_monolith_under_injected_home() {
        let home = test_dir();
        let root = monolith_data_root_from(&home);
        assert_eq!(root, home.join(".IndusFree"));
        assert_eq!(root.parent(), Some(home.as_path()));
        assert_eq!(
            root.file_name().and_then(|name| name.to_str()),
            Some(".IndusFree")
        );
    }

    #[test]
    fn legacy_candidates_prefer_monolith_dir_then_cor_dir() {
        let root = test_dir();
        let appdata = root.join("AppData").join("Roaming");
        let monolith_dir = appdata.join("com.monolith.desktop");
        let cor_dir = appdata.join("com.cor.desktop");
        std::fs::create_dir_all(&monolith_dir).unwrap();
        std::fs::create_dir_all(&cor_dir).unwrap();

        assert_eq!(
            legacy_database_candidates(&monolith_dir),
            vec![
                monolith_dir.join("monolith.sqlite3"),
                cor_dir.join("cor.sqlite3"),
                monolith_dir.join("cor.sqlite3"),
            ]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    // ── 迁移编排 ──────────────────────────────────────

    #[tokio::test]
    async fn migrates_appdata_database_into_home_root_and_opens_it() {
        let root = test_dir();
        let old_dir = root.join("AppData").join("com.monolith.desktop");
        let new_root = root.join("home").join(".IndusFree");
        std::fs::create_dir_all(&new_root).unwrap();
        create_database(&old_dir.join("monolith.sqlite3"), "home_migration_probe").await;

        let resolved = prepare_database_path(&new_root, &old_dir).await;
        assert_eq!(resolved, new_root.join("monolith.sqlite3"));
        assert!(resolved.is_file());
        assert_eq!(&std::fs::read(&resolved).unwrap()[..16], b"SQLite format 3\0");
        assert!(table_exists(&resolved, "home_migration_probe").await);
        // 旧库绝不删除
        assert!(old_dir.join("monolith.sqlite3").is_file());
        // 新库可开：走完整初始化（WAL/外键/schema migration）
        let pool = monolith_db::init_database(&resolved).await.unwrap();
        pool.close().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn migration_copies_wal_and_shm_sidecars() {
        let root = test_dir();
        let old_dir = root.join("AppData").join("com.monolith.desktop");
        let new_root = root.join("home").join(".IndusFree");
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::create_dir_all(&new_root).unwrap();
        let legacy = old_dir.join("monolith.sqlite3");

        // 打开 WAL 模式连接并保持不关闭，让 -wal/-shm 留在磁盘上，
        // 模拟旧应用未干净关闭的存量库。
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&legacy)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .create_if_missing(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE sidecar_probe (id INTEGER PRIMARY KEY)")
            .execute(&pool)
            .await
            .unwrap();
        let legacy_wal = std::path::PathBuf::from(format!("{}-wal", legacy.display()));
        assert!(legacy_wal.exists(), "test setup must leave a live WAL file");

        let resolved = prepare_database_path(&new_root, &old_dir).await;
        assert_eq!(resolved, new_root.join("monolith.sqlite3"));
        for suffix in ["-wal", "-shm"] {
            let sidecar = std::path::PathBuf::from(format!("{}{}", resolved.display(), suffix));
            assert!(sidecar.exists(), "sidecar {suffix} must be copied");
        }
        assert!(table_exists(&resolved, "sidecar_probe").await);
        pool.close().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn migration_prefers_monolith_appdata_over_cor() {
        let root = test_dir();
        let appdata = root.join("AppData");
        let old_dir = appdata.join("com.monolith.desktop");
        let cor_dir = appdata.join("com.cor.desktop");
        let new_root = root.join("home").join(".IndusFree");
        std::fs::create_dir_all(&new_root).unwrap();
        create_database(&old_dir.join("monolith.sqlite3"), "newer_generation_probe").await;
        create_database(&cor_dir.join("cor.sqlite3"), "older_generation_probe").await;

        let resolved = prepare_database_path(&new_root, &old_dir).await;
        assert_eq!(resolved, new_root.join("monolith.sqlite3"));
        assert!(table_exists(&resolved, "newer_generation_probe").await);
        assert!(!table_exists(&resolved, "older_generation_probe").await);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn falls_back_to_cor_database_when_monolith_generation_is_absent() {
        let root = test_dir();
        let appdata = root.join("AppData");
        let old_dir = appdata.join("com.monolith.desktop");
        let cor_dir = appdata.join("com.cor.desktop");
        let new_root = root.join("home").join(".IndusFree");
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::create_dir_all(&new_root).unwrap();
        create_database(&cor_dir.join("cor.sqlite3"), "older_generation_probe").await;

        let resolved = prepare_database_path(&new_root, &old_dir).await;
        assert_eq!(resolved, new_root.join("monolith.sqlite3"));
        assert!(table_exists(&resolved, "older_generation_probe").await);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn second_start_uses_home_database_without_rereading_legacy() {
        let root = test_dir();
        let old_dir = root.join("AppData").join("com.monolith.desktop");
        let new_root = root.join("home").join(".IndusFree");
        std::fs::create_dir_all(&new_root).unwrap();
        let legacy = old_dir.join("monolith.sqlite3");
        create_database(&legacy, "second_start_probe").await;

        let first = prepare_database_path(&new_root, &old_dir).await;
        assert_eq!(first, new_root.join("monolith.sqlite3"));
        let first_bytes = std::fs::read(&first).unwrap();

        // 旧库损坏也不影响二次启动：新位置存在即不再读取旧位置
        std::fs::write(&legacy, b"garbage that would fail migration").unwrap();
        let second = prepare_database_path(&new_root, &old_dir).await;
        assert_eq!(second, first);
        assert_eq!(std::fs::read(&second).unwrap(), first_bytes);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn fresh_install_creates_database_in_home_root() {
        let root = test_dir();
        let old_dir = root.join("AppData").join("com.monolith.desktop");
        let new_root = root.join("home").join(".IndusFree");
        std::fs::create_dir_all(&new_root).unwrap();

        let resolved = prepare_database_path(&new_root, &old_dir).await;
        assert_eq!(resolved, new_root.join("monolith.sqlite3"));
        assert!(!resolved.exists(), "prepare must not create the fresh db itself");
        let pool = monolith_db::init_database(&resolved).await.unwrap();
        pool.close().await;
        assert!(resolved.is_file());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn failed_migration_falls_back_to_legacy_path_without_partial_target() {
        let root = test_dir();
        let old_dir = root.join("AppData").join("com.monolith.desktop");
        let new_root = root.join("home").join(".IndusFree");
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::create_dir_all(&new_root).unwrap();
        let legacy = old_dir.join("monolith.sqlite3");
        std::fs::write(&legacy, b"not a sqlite database").unwrap();

        let resolved = prepare_database_path(&new_root, &old_dir).await;
        assert_eq!(resolved, legacy, "must fall back to the legacy path");
        assert!(!new_root.join("monolith.sqlite3").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    // ── artifacts / local-models 目录解析 ─────────────

    #[test]
    fn data_directory_prefers_home_root_when_present() {
        let root = test_dir();
        let old_dir = root.join("AppData").join("com.monolith.desktop");
        let new_root = root.join("home").join(".IndusFree");
        std::fs::create_dir_all(new_root.join("artifacts")).unwrap();
        std::fs::create_dir_all(old_dir.join("artifacts")).unwrap();

        assert_eq!(
            resolve_data_directory(&new_root, &old_dir, "artifacts"),
            new_root.join("artifacts")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn data_directory_keeps_legacy_dir_in_place_when_home_is_empty() {
        let root = test_dir();
        let appdata = root.join("AppData");
        let old_dir = appdata.join("com.monolith.desktop");
        let cor_dir = appdata.join("com.cor.desktop");
        let new_root = root.join("home").join(".IndusFree");
        std::fs::create_dir_all(&new_root).unwrap();
        std::fs::create_dir_all(old_dir.join("local-models")).unwrap();
        std::fs::create_dir_all(cor_dir.join("artifacts")).unwrap();

        // com.monolith.desktop 优先
        assert_eq!(
            resolve_data_directory(&new_root, &old_dir, "local-models"),
            old_dir.join("local-models")
        );
        // com.monolith.desktop 缺失时兜底 com.cor.desktop
        assert_eq!(
            resolve_data_directory(&new_root, &old_dir, "artifacts"),
            cor_dir.join("artifacts")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn data_directory_defaults_to_home_root_for_fresh_install() {
        let root = test_dir();
        let old_dir = root.join("AppData").join("com.monolith.desktop");
        let new_root = root.join("home").join(".IndusFree");
        std::fs::create_dir_all(&new_root).unwrap();

        assert_eq!(
            resolve_data_directory(&new_root, &old_dir, "artifacts"),
            new_root.join("artifacts")
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
