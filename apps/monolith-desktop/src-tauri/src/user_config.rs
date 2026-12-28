// 用户本地配置文件（<home>/.Monolith/config.json）
//
// 契约：docs/用户配置文件.md §二/§三/§四。设计要点：
// - 锚点固定：config.json 永远位于 <home>/.Monolith/，storage.* 只能把「数据」挪走，
//   配置文件本身不挪；
// - 宽容读取：缺文件写出带 _comment 的完整模板；损坏 JSON / 非法枚举降级内置默认
//   并 warn，绝不覆盖用户文件（保存时才修复）；
// - 未知字段：读进 extra（serde flatten）原样写回，向前兼容用户手加的键；
// - 原子写：同目录临时文件 + rename（Windows 下 std::fs::rename 对应
//   MoveFileExW(REPLACE_EXISTING)，可覆盖既有文件），避免半写状态；
// - 枚举用字符串常量校验（与前端字面量一致），不建 Rust enum，保持 JSON 透传简单。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// defaults.permission_mode 合法值（与前端权限模式字面量一致）
pub const PERMISSION_MODES: [&str; 5] = ["ask", "auto_accept", "plan", "auto", "bypass"];
/// defaults.workspace_fallback 合法值
pub const WORKSPACE_FALLBACKS: [&str; 2] = [WORKSPACE_FALLBACK_HOME, WORKSPACE_FALLBACK_NONE];
/// 未选目录的会话绑定 Home 工作区（当前产品默认行为）
pub const WORKSPACE_FALLBACK_HOME: &str = "home";
/// 未选目录的会话保留「独立会话」，不绑定工作区（旧行为开关）
pub const WORKSPACE_FALLBACK_NONE: &str = "none";

/// Schema v1（文档 §三）。全字段容错：缺失字段取内置默认，未知顶层键进 extra。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserConfig {
    pub version: u32,
    pub storage: StorageConfig,
    pub defaults: DefaultsConfig,
    /// 未知顶层字段原样保留（含模板写出的 _comment），保存时写回
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            version: 1,
            storage: StorageConfig::default(),
            defaults: DefaultsConfig::default(),
            extra: serde_json::Map::new(),
        }
    }
}

/// 存储位置覆盖。null = 默认位置（data_root → ~/.Monolith，其余 → <data_root>/<name>）。
/// 全部「重启生效」，覆盖只影响本次启动往哪读写，不迁移数据。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageConfig {
    pub data_root: Option<String>,
    pub artifacts_dir: Option<String>,
    pub local_models_dir: Option<String>,
}

impl StorageConfig {
    /// data_root 覆盖值：非空且为绝对路径才生效，否则忽略（启动不能因配置手误失败）
    pub fn data_root_override(&self) -> Option<PathBuf> {
        resolved_override(self.data_root.as_deref(), "storage.data_root")
    }

    pub fn artifacts_dir_override(&self) -> Option<PathBuf> {
        resolved_override(self.artifacts_dir.as_deref(), "storage.artifacts_dir")
    }

    pub fn local_models_dir_override(&self) -> Option<PathBuf> {
        resolved_override(self.local_models_dir.as_deref(), "storage.local_models_dir")
    }
}

/// 核心默认值。permission_mode 供前端 store 初始化（下次启动生效）；
/// workspace_fallback 由 send_message 每次读内存快照（即时生效）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DefaultsConfig {
    pub permission_mode: String,
    pub workspace_fallback: String,
}

impl Default for DefaultsConfig {
    fn default() -> Self {
        Self {
            permission_mode: "ask".to_string(),
            workspace_fallback: WORKSPACE_FALLBACK_HOME.to_string(),
        }
    }
}

/// config.json 固定路径：<home>/.Monolith/config.json（与数据锚点根同目录）
pub fn config_file_path(home: &Path) -> PathBuf {
    crate::monolith_data_root_from(home).join("config.json")
}

/// 读取用户配置：
/// - 文件不存在 → 写出带 _comment 的完整默认模板并返回它（_comment 留在 extra，
///   后续 save 原样写回，手编说明不丢失）；
/// - 读取/解析失败 → warn + 返回内置默认，绝不覆盖用户文件；
/// - 非法枚举值 → 对应字段降级默认 + warn，其余字段照常生效。
pub fn load(home: &Path) -> UserConfig {
    let path = config_file_path(home);
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let template = template_config();
            if let Err(error) = save(home, &template) {
                tracing::warn!(
                    %error,
                    path = %path.display(),
                    "failed to write the default config.json template; running with built-in defaults"
                );
            }
            return template;
        }
        Err(error) => {
            tracing::warn!(
                %error,
                path = %path.display(),
                "failed to read config.json; running with built-in defaults"
            );
            return UserConfig::default();
        }
    };
    let mut config = match serde_json::from_str::<UserConfig>(&raw) {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!(
                %error,
                path = %path.display(),
                "config.json is not valid; running with built-in defaults (file left untouched)"
            );
            return UserConfig::default();
        }
    };
    sanitize_enums(&mut config);
    config
}

/// 原子保存：同目录临时文件写入 + rename 覆盖；pretty 序列化便于手编。
pub fn save(home: &Path, config: &UserConfig) -> std::io::Result<()> {
    let path = config_file_path(home);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut json = serde_json::to_string_pretty(config)
        .map_err(|error| std::io::Error::other(format!("serialize config failed: {error}")))?;
    json.push('\n');
    // 固定临时文件名（同类任务复用同一名字），rename 失败时清理残留
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, json.as_bytes())?;
    match std::fs::rename(&temporary, &path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// update_user_config 的浅合并：只接受已知字段（storage.* 三项、defaults.* 两项），
/// 未知键忽略。任一字段非法立即报错（调用方对克隆快照操作，出错即整体丢弃）：
/// - storage.*：null 清除覆盖；字符串必须非空且为绝对路径；
/// - defaults.*：必须是合法枚举字符串。
pub fn apply_patch(config: &mut UserConfig, patch: &serde_json::Value) -> Result<(), String> {
    let root = patch.as_object().ok_or("patch must be a JSON object")?;
    if let Some(storage) = root.get("storage") {
        let storage = storage.as_object().ok_or("storage must be a JSON object")?;
        for (field, slot) in [
            ("data_root", &mut config.storage.data_root),
            ("artifacts_dir", &mut config.storage.artifacts_dir),
            ("local_models_dir", &mut config.storage.local_models_dir),
        ] {
            if let Some(value) = storage.get(field) {
                *slot = storage_patch_value(field, value)?;
            }
        }
    }
    if let Some(defaults) = root.get("defaults") {
        let defaults = defaults.as_object().ok_or("defaults must be a JSON object")?;
        if let Some(value) = defaults.get("permission_mode") {
            let raw = value
                .as_str()
                .ok_or("defaults.permission_mode must be a string")?;
            if !PERMISSION_MODES.contains(&raw) {
                return Err(format!(
                    "defaults.permission_mode must be one of {}, got: {raw}",
                    PERMISSION_MODES.join("|")
                ));
            }
            config.defaults.permission_mode = raw.to_string();
        }
        if let Some(value) = defaults.get("workspace_fallback") {
            let raw = value
                .as_str()
                .ok_or("defaults.workspace_fallback must be a string")?;
            if !WORKSPACE_FALLBACKS.contains(&raw) {
                return Err(format!(
                    "defaults.workspace_fallback must be one of {}, got: {raw}",
                    WORKSPACE_FALLBACKS.join("|")
                ));
            }
            config.defaults.workspace_fallback = raw.to_string();
        }
    }
    Ok(())
}

/// 首次启动写出的模板：默认值 + 顶层 _comment 手编说明（JSON 无注释语法，用键代替）
fn template_config() -> UserConfig {
    let mut config = UserConfig::default();
    config.extra.insert(
        "_comment".to_string(),
        serde_json::Value::String(
            "Monolith user configuration, editable by hand. storage.*: null means the default location, otherwise an absolute path\
             (takes effect on restart; existing data is not migrated). defaults.permission_mode: ask|auto_accept|plan|\
             auto|bypass; defaults.workspace_fallback: home|none. Corrupt or invalid values fall back to defaults."
                .to_string(),
        ),
    );
    config
}

/// 非法枚举值降级默认并 warn（文档 §四：不 panic、不丢文件）
fn sanitize_enums(config: &mut UserConfig) {
    if !PERMISSION_MODES.contains(&config.defaults.permission_mode.as_str()) {
        tracing::warn!(
            value = %config.defaults.permission_mode,
            "invalid defaults.permission_mode in config.json; falling back to \"ask\""
        );
        config.defaults.permission_mode = "ask".to_string();
    }
    if !WORKSPACE_FALLBACKS.contains(&config.defaults.workspace_fallback.as_str()) {
        tracing::warn!(
            value = %config.defaults.workspace_fallback,
            "invalid defaults.workspace_fallback in config.json; falling back to \"home\""
        );
        config.defaults.workspace_fallback = WORKSPACE_FALLBACK_HOME.to_string();
    }
}

/// 启动期路径覆盖解析：非空且为绝对路径才生效；非法值 warn 后忽略（回退默认路径）。
/// 与 apply_patch 的硬报错不同——启动绝不能因配置手误而失败。
fn resolved_override(value: Option<&str>, field: &str) -> Option<PathBuf> {
    let raw = value?.trim();
    if raw.is_empty() {
        return None;
    }
    match validate_storage_path(raw) {
        Ok(path) => Some(path),
        Err(reason) => {
            tracing::warn!(
                field,
                value = raw,
                %reason,
                "invalid storage path override in config.json; ignoring it"
            );
            None
        }
    }
}

/// storage.* 补丁值：null → 清除覆盖；非空绝对路径字符串 → 覆盖（存 trim 后的值）
fn storage_patch_value(field: &str, value: &serde_json::Value) -> Result<Option<String>, String> {
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(raw) => {
            let path =
                validate_storage_path(raw).map_err(|reason| format!("storage.{field}: {reason}"))?;
            Ok(Some(path.to_string_lossy().into_owned()))
        }
        _ => Err(format!(
            "storage.{field} must be null or an absolute path string"
        )),
    }
}

/// 存储路径共用校验：非空 + 绝对路径
fn validate_storage_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("path must not be empty".to_string());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err(format!("path must be absolute, got relative path: {trimmed}"));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每个测试独立 temp home，避免相互污染，测试尾部清理
    fn test_home() -> PathBuf {
        let home =
            std::env::temp_dir().join(format!("monolith-user-config-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    #[test]
    fn missing_file_writes_template_and_returns_defaults() {
        let home = test_home();
        let config = load(&home);
        // 语义字段等于内置默认
        assert_eq!(config.version, 1);
        assert_eq!(config.storage, StorageConfig::default());
        assert_eq!(config.defaults, DefaultsConfig::default());
        // 模板落盘且含 _comment 手编说明
        let raw = std::fs::read_to_string(config_file_path(&home)).unwrap();
        assert!(raw.contains("_comment"), "template must carry _comment: {raw}");
        assert!(raw.contains("\"data_root\": null"), "template must spell out defaults: {raw}");
        // 可读回：再次 load 得到同样内容（_comment 保留在 extra）
        assert_eq!(load(&home), config);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn corrupt_json_falls_back_to_defaults_without_overwriting() {
        let home = test_home();
        let path = config_file_path(&home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ this is not json").unwrap();

        assert_eq!(load(&home), UserConfig::default());
        // 原文件原样保留，绝不覆盖（保存时才修复）
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ this is not json");
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn unknown_fields_survive_load_save_roundtrip() {
        let home = test_home();
        let path = config_file_path(&home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{
              "version": 1,
              "storage": { "data_root": null, "artifacts_dir": null, "local_models_dir": null },
              "defaults": { "permission_mode": "plan", "workspace_fallback": "none" },
              "my_custom_flag": { "nested": [1, 2, 3] }
            }"#,
        )
        .unwrap();

        let config = load(&home);
        assert_eq!(config.defaults.permission_mode, "plan");
        assert_eq!(config.defaults.workspace_fallback, "none");

        save(&home, &config).unwrap();
        let reloaded: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            reloaded["my_custom_flag"]["nested"],
            serde_json::json!([1, 2, 3]),
            "user-added unknown fields must survive a load→save roundtrip"
        );
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn invalid_enum_values_downgrade_to_defaults() {
        let home = test_home();
        let path = config_file_path(&home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{ "defaults": { "permission_mode": "yolo", "workspace_fallback": "never" } }"#,
        )
        .unwrap();

        let config = load(&home);
        assert_eq!(config.defaults.permission_mode, "ask");
        assert_eq!(config.defaults.workspace_fallback, "home");
        // 降级只影响内存快照，文件不动
        assert!(std::fs::read_to_string(&path).unwrap().contains("yolo"));
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn startup_override_ignores_relative_or_empty_paths() {
        let storage = StorageConfig {
            data_root: Some("data/relative".to_string()),
            artifacts_dir: Some("   ".to_string()),
            local_models_dir: Some(std::env::temp_dir().to_string_lossy().into_owned()),
        };
        assert_eq!(storage.data_root_override(), None, "relative path must be ignored");
        assert_eq!(storage.artifacts_dir_override(), None, "blank value must be ignored");
        assert_eq!(storage.local_models_dir_override(), Some(std::env::temp_dir()));
    }

    #[test]
    fn apply_patch_validates_paths_and_enums() {
        let mut config = UserConfig::default();
        // 相对路径拒绝
        let error = apply_patch(
            &mut config,
            &serde_json::json!({ "storage": { "data_root": "data/monolith" } }),
        )
        .unwrap_err();
        assert!(error.contains("absolute"), "unexpected error: {error}");
        // 空字符串拒绝（清除必须显式传 null）
        assert!(apply_patch(
            &mut config,
            &serde_json::json!({ "storage": { "artifacts_dir": "   " } })
        )
        .is_err());
        // 非字符串拒绝
        assert!(apply_patch(
            &mut config,
            &serde_json::json!({ "storage": { "data_root": 42 } })
        )
        .is_err());
        // 非法枚举拒绝
        assert!(apply_patch(
            &mut config,
            &serde_json::json!({ "defaults": { "permission_mode": "yolo" } })
        )
        .is_err());
        assert_eq!(config, UserConfig::default(), "failed patches must not mutate known fields");

        // 合法补丁：绝对路径 + null 清除 + 枚举；未知键忽略（不进 extra）
        let root = std::env::temp_dir().join("monolith-config-root");
        let patch = serde_json::json!({
            "storage": { "data_root": root.to_string_lossy(), "artifacts_dir": null },
            "defaults": { "workspace_fallback": "none" },
            "unknown_key": true,
        });
        apply_patch(&mut config, &patch).unwrap();
        assert_eq!(
            config.storage.data_root.as_deref(),
            Some(root.to_string_lossy().as_ref())
        );
        assert_eq!(config.storage.artifacts_dir, None);
        assert_eq!(config.defaults.workspace_fallback, "none");
        assert!(!config.extra.contains_key("unknown_key"));
    }
}
