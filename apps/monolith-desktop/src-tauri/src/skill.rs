// Skill 发现与解析（精修 §5.4）
//
// Skill = 目录 + SKILL.md：YAML frontmatter（name / description，可选
// allowed-tools）+ markdown 正文。发现路径：
// - 用户级   ~/.Monolith/skills/*/SKILL.md
// - 项目级   {workspace}/.monolith/skills/*/SKILL.md
//            {workspace}/.claude/skills/*/SKILL.md
//
// Skill 不是 Tool：启用后由 send_message 在组装 system prompt 时把正文以
// `[Skill: name]` 段落追加到 agent.system_prompt 之后；frontmatter 的
// allowed-tools 只在当次 turn 并入工具授权列表，不写 agent_tool_grants。
//
// frontmatter 用手写极简解析（顶层 `key: value` 与 `-` 块列表），workspace
// 无 serde_yaml 依赖，不为两三个字段引入新依赖。

use std::path::{Path, PathBuf};

/// 单个已发现 Skill
#[derive(Debug, Clone)]
pub struct DiscoveredSkill {
    pub name: String,
    pub description: String,
    /// SKILL.md 去掉 frontmatter 后的 markdown 正文
    pub body: String,
    /// frontmatter `allowed-tools`（未声明则为空）
    pub allowed_tools: Vec<String>,
    /// "user" | "project"
    pub source: &'static str,
    /// SKILL.md 所在目录（诊断 / 打开目录用）
    pub dir: PathBuf,
}

/// parse_skill_md 的中间结果（name 缺失时由调用方回退目录名）
#[derive(Debug, Default, PartialEq, Eq)]
struct ParsedSkillMd {
    name: Option<String>,
    description: String,
    allowed_tools: Vec<String>,
    body: String,
}

/// 解析 SKILL.md：frontmatter 位于文首两条 `---` 之间；没有（合法的）
/// frontmatter 时整个文件视为正文。只识别顶层 `name:` / `description:` /
/// `allowed-tools:`（行内逗号或 `[a, b]`，或后续 `- item` 块列表）。
fn parse_skill_md(content: &str) -> ParsedSkillMd {
    let text = content.trim_start_matches('\u{feff}');
    let lines: Vec<&str> = text.lines().collect();
    let body_only = |text: &str| ParsedSkillMd {
        body: text.trim().to_string(),
        ..ParsedSkillMd::default()
    };

    if lines.first().map(|l| l.trim()) != Some("---") {
        return body_only(text);
    }
    // 闭栅栏：第二行起首个 `---`
    let Some(end) = lines
        .iter()
        .skip(1)
        .position(|l| l.trim() == "---")
        .map(|i| i + 1)
    else {
        return body_only(text);
    };

    let mut parsed = ParsedSkillMd::default();
    let mut in_allowed_block = false;
    for raw in &lines[1..end] {
        let line = raw.trim_end();
        if in_allowed_block {
            let trimmed = line.trim_start();
            if let Some(item) = trimmed.strip_prefix('-') {
                let item = unquote(item);
                if !item.is_empty() {
                    parsed.allowed_tools.push(item);
                }
                continue;
            }
            in_allowed_block = false;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        // 缩进行是嵌套结构，极简解析只认顶层键
        if key.starts_with(' ') || key.starts_with('\t') {
            continue;
        }
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "name" => {
                let name = unquote(value);
                if !name.is_empty() {
                    parsed.name = Some(name);
                }
            }
            "description" => parsed.description = unquote(value),
            "allowed-tools" | "allowed_tools" => {
                if value.is_empty() {
                    in_allowed_block = true;
                } else {
                    parsed.allowed_tools = split_tool_list(value);
                }
            }
            _ => {}
        }
    }
    parsed.body = lines[end + 1..].join("\n").trim().to_string();
    parsed
}

/// 去掉围绕值的单/双引号与空白
fn unquote(value: &str) -> String {
    let trimmed = value.trim();
    trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| {
            trimmed
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
        })
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

/// `a, b` 或 `[a, b]` → 工具名列表
fn split_tool_list(value: &str) -> Vec<String> {
    let inner = value.trim();
    let inner = inner
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(inner);
    inner
        .split(',')
        .map(|item| unquote(item))
        .filter(|item| !item.is_empty())
        .collect()
}

/// 用户级 skill 根目录：~/.Monolith/skills
fn user_skill_root() -> Option<PathBuf> {
    Some(crate::monolith_skills_dir())
}

/// 项目级 skill 根目录（.monolith 优先于 .claude）
fn project_skill_roots(workspace_root: &Path) -> [PathBuf; 2] {
    [
        workspace_root.join(".monolith").join("skills"),
        workspace_root.join(".claude").join("skills"),
    ]
}

/// 扫描单个根目录下的 `*/SKILL.md`。目录不存在 / 不可读 → 空集，绝不报错。
fn scan_root(root: &Path, source: &'static str) -> Vec<DiscoveredSkill> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut skills = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(dir.join("SKILL.md")) else {
            continue;
        };
        let parsed = parse_skill_md(&content);
        let name = parsed.name.unwrap_or_else(|| {
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        if name.is_empty() {
            continue;
        }
        skills.push(DiscoveredSkill {
            name,
            description: parsed.description,
            body: parsed.body,
            allowed_tools: parsed.allowed_tools,
            source,
            dir,
        });
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// 发现全部 skill：项目级（workspace_roots 顺序）优先于用户级，
/// 同名去重先见者胜（对齐 Claude Code「更具体作用域优先」的语义）。
pub fn discover_skills(workspace_roots: &[PathBuf]) -> Vec<DiscoveredSkill> {
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    for workspace in workspace_roots {
        for root in project_skill_roots(workspace) {
            for skill in scan_root(&root, "project") {
                if seen.insert(skill.name.clone()) {
                    result.push(skill);
                }
            }
        }
    }
    if let Some(root) = user_skill_root() {
        for skill in scan_root(&root, "user") {
            if seen.insert(skill.name.clone()) {
                result.push(skill);
            }
        }
    }
    result
}

/// 启动扫描（lib.rs setup 里 spawn，非阻塞）：扫一遍用户级 + 全部已注册
/// 工作区的 skill 目录并记录发现结果。任何失败只记日志，绝不影响启动。
pub async fn startup_scan(state: &crate::state::AppState) {
    let workspace_roots: Vec<PathBuf> =
        match sqlx::query_scalar::<_, String>("SELECT root_path FROM workspaces")
            .fetch_all(&state.pool)
            .await
        {
            Ok(paths) => paths.into_iter().map(PathBuf::from).collect(),
            Err(error) => {
                tracing::warn!(%error, "skill startup scan: failed to list workspaces; scanning user skills only");
                Vec::new()
            }
        };
    let skills = discover_skills(&workspace_roots);
    if skills.is_empty() {
        tracing::info!("skill startup scan: no skills discovered");
    } else {
        let names: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
        tracing::info!(count = skills.len(), skills = ?names, "skill startup scan complete");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter_name_description_and_body() {
        let parsed = parse_skill_md(
            "---\nname: pdf-tools\ndescription: \"Read and create PDF files\"\n---\n\nUse poppler.\nSecond line.\n",
        );
        assert_eq!(parsed.name.as_deref(), Some("pdf-tools"));
        assert_eq!(parsed.description, "Read and create PDF files");
        assert!(parsed.allowed_tools.is_empty());
        assert_eq!(parsed.body, "Use poppler.\nSecond line.");
    }

    #[test]
    fn parses_inline_and_block_allowed_tools() {
        let inline = parse_skill_md("---\nname: a\nallowed-tools: file.read, shell.exec\n---\nbody");
        assert_eq!(inline.allowed_tools, vec!["file.read", "shell.exec"]);

        let bracketed = parse_skill_md("---\nname: a\nallowed-tools: [file.read, 'git.status']\n---\nbody");
        assert_eq!(bracketed.allowed_tools, vec!["file.read", "git.status"]);

        let block = parse_skill_md(
            "---\nname: a\nallowed-tools:\n  - file.read\n  - shell.exec\ndescription: after block\n---\nbody",
        );
        assert_eq!(block.allowed_tools, vec!["file.read", "shell.exec"]);
        // 块列表结束后回到普通键值解析
        assert_eq!(block.description, "after block");
    }

    #[test]
    fn missing_or_unclosed_frontmatter_is_body_only() {
        let plain = parse_skill_md("Just instructions.\nNo fence.");
        assert_eq!(plain.name, None);
        assert_eq!(plain.body, "Just instructions.\nNo fence.");

        let unclosed = parse_skill_md("---\nname: broken\nnever closed");
        assert_eq!(unclosed.name, None);
        assert!(unclosed.body.contains("name: broken"));
    }

    #[test]
    fn crlf_and_bom_are_tolerated() {
        let parsed = parse_skill_md("\u{feff}---\r\nname: win\r\ndescription: line\r\n---\r\nbody\r\n");
        assert_eq!(parsed.name.as_deref(), Some("win"));
        assert_eq!(parsed.description, "line");
        assert_eq!(parsed.body, "body");
    }

    #[test]
    fn scan_discovers_project_and_user_layout_with_name_fallback() {
        let root = std::env::temp_dir().join(format!("monolith-skill-scan-{}", uuid::Uuid::now_v7()));
        let workspace = root.join("workspace");

        // 项目级 .monolith：frontmatter 带 name
        let named = workspace.join(".monolith").join("skills").join("alpha-dir");
        std::fs::create_dir_all(&named).unwrap();
        std::fs::write(
            named.join("SKILL.md"),
            "---\nname: alpha\ndescription: first\n---\nAlpha body",
        )
        .unwrap();

        // 项目级 .claude：无 frontmatter → 目录名兜底
        let fallback = workspace.join(".claude").join("skills").join("beta");
        std::fs::create_dir_all(&fallback).unwrap();
        std::fs::write(fallback.join("SKILL.md"), "Beta body only").unwrap();

        // 同名 skill 出现在 .claude → 被 .monolith 的先见者去重
        let duplicate = workspace.join(".claude").join("skills").join("alpha-dup");
        std::fs::create_dir_all(&duplicate).unwrap();
        std::fs::write(duplicate.join("SKILL.md"), "---\nname: alpha\n---\ndup").unwrap();

        let skills = discover_skills(&[workspace.clone()]);
        let names: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"alpha"));
        assert!(names.contains(&"beta"));
        assert_eq!(names.iter().filter(|n| **n == "alpha").count(), 1);

        let alpha = skills.iter().find(|s| s.name == "alpha").unwrap();
        assert_eq!(alpha.source, "project");
        assert_eq!(alpha.body, "Alpha body");
        let beta = skills.iter().find(|s| s.name == "beta").unwrap();
        assert_eq!(beta.body, "Beta body only");

        let _ = std::fs::remove_dir_all(root);
    }
}
