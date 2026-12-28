// SkillsFeaturePage — 技能页（精修.md §5.4 P5）
//
// 两套真实后端能力在此合并（backend commands.rs 注明互补关系）：
// - 发现视图 list_skills / set_skill_enabled：扫描用户级 ~/.Monolith/skills 与
//   工作区 .claude/skills、.monolith/skills 的 SKILL.md，name 为键启停——主列表。
// - 用户级闭环 skill_list / skill_install / skill_remove：上传导入与卸载、
//   permission_risk 提示（id = 目录名）；与发现项按 name 对齐。
// 不恢复此前删除的假市场 / 假安装量 / 假进度条。

import { useCallback, useEffect, useMemo, useState } from "react";
import { AlertCircle, Loader2, Sparkles, Trash2, Upload, X } from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  isTauriRuntime,
  listSkills,
  setSkillEnabled,
  skillInstall,
  skillList,
  skillRemove,
  type DiscoveredSkill,
  type SkillInfo,
} from "../lib/ipc";
import { Switch } from "../components/ui/switch";
import { useLocale } from "../lib/i18n";

export function SkillsFeaturePage() {
  const { t } = useLocale();
  const [skills, setSkills] = useState<DiscoveredSkill[]>([]);
  const [records, setRecords] = useState<SkillInfo[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busyName, setBusyName] = useState<string | null>(null);
  const [confirmName, setConfirmName] = useState<string | null>(null);
  const desktop = isTauriRuntime();

  const localizeError = useCallback((cause: unknown) => {
    const message = cause instanceof Error ? cause.message : String(cause);
    if (message === "skillFileRequired" || message === "skillParserError") {
      return t(message);
    }
    return message;
  }, [t]);

  const refresh = useCallback(async () => {
    if (!desktop) {
      setSkills([]);
      setRecords([]);
      setError(null);
      setLoading(false);
      return;
    }
    try {
      // 发现列表是主视图；闭环记录（可能失败不阻塞）提供 permission_risk 与卸载 id
      const discovered = await listSkills();
      setSkills(discovered);
      setError(null);
      try {
        setRecords(await skillList());
      } catch {
        setRecords([]);
      }
    } catch (cause) {
      setError(localizeError(cause));
    } finally {
      setLoading(false);
    }
  }, [desktop, localizeError]);

  useEffect(() => { void refresh(); }, [refresh]);

  // 闭环记录按 name / id（目录名）对齐发现项
  const recordByKey = useMemo(() => {
    const map = new Map<string, SkillInfo>();
    for (const record of records) {
      map.set(record.name, record);
      map.set(record.id, record);
    }
    return map;
  }, [records]);

  const importSkill = async () => {
    if (!desktop) return;
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: "SKILL.md", extensions: ["md"] }],
      });
      const path = Array.isArray(selected) ? selected[0] : selected;
      if (!path) return;
      await skillInstall(path);
      await refresh();
    } catch (cause) {
      setError(localizeError(cause));
    }
  };

  const toggleEnabled = async (skill: DiscoveredSkill, enabled: boolean) => {
    setBusyName(skill.name);
    try {
      await setSkillEnabled(skill.name, enabled);
      await refresh();
    } catch (cause) {
      setError(localizeError(cause));
    } finally {
      setBusyName(null);
    }
  };

  const removeSkill = async (skill: DiscoveredSkill) => {
    const record = recordByKey.get(skill.name);
    if (!record) return;
    setBusyName(skill.name);
    try {
      await skillRemove(record.id);
      setConfirmName(null);
      await refresh();
    } catch (cause) {
      setError(localizeError(cause));
    } finally {
      setBusyName(null);
    }
  };

  return (
    <div className="feature-page feature-page-catalog skills-page">
      <header className="feature-page-header">
        <div className="feature-heading-copy">
          <div className="feature-heading-icon"><Sparkles size={20} /></div>
          <div>
            <h1>{t("skills")}</h1>
            <p>{t("skillsDescription")}</p>
          </div>
        </div>
        <div className="feature-header-actions">
          <button type="button" className="feature-button is-primary" onClick={() => void importSkill()} disabled={!desktop}>
            <Upload size={13} /> {t("uploadSkill")}
          </button>
        </div>
      </header>

      <div className="feature-page-content">
        {error && (
          <div className="search-error" role="alert">
            <AlertCircle size={13} />
            <span>{error}</span>
            <button type="button" aria-label={t("dismiss")} onClick={() => setError(null)}><X size={12} /></button>
          </div>
        )}

        {loading ? (
          <section className="feature-section-card">
            <div className="feature-inline-empty" role="status">
              <Loader2 size={13} className="animate-spin" /> {t("loading")}
            </div>
          </section>
        ) : skills.length === 0 ? (
          <section className="feature-section-card">
            <div className="feature-empty">
              <div className="feature-empty-icon"><Sparkles size={21} /></div>
              <h3>{t("skills")}</h3>
              <p>{desktop ? t("skillUploadHint") : t("desktopOnlyHint")}</p>
              <div className="feature-empty-actions">
                <button type="button" className="feature-button is-primary" onClick={() => void importSkill()} disabled={!desktop}>
                  <Upload size={13} /> {t("uploadSkill")}
                </button>
              </div>
            </div>
          </section>
        ) : (
          <>
            <p className="feature-section-heading"><span>{t("skillPermissionHint")}</span></p>
            <div className="skill-grid">
              {skills.map((skill) => {
                const record = recordByKey.get(skill.name);
                const enabled = skill.enabled ?? false;
                const busy = busyName === skill.name;
                return (
                  <article key={`${skill.source ?? ""}:${skill.name}`} className="resource-card skill-card">
                    <div className="resource-card-top">
                      <div className="skill-card-heading">
                        <div className="skill-icon"><Sparkles size={16} /></div>
                        <div className="resource-card-title"><h3 title={skill.name}>{skill.name}</h3></div>
                      </div>
                      <span className={`feature-status ${enabled ? "is-ready" : "is-neutral"}`}>
                        {enabled ? t("enabled") : t("disabled")}
                      </span>
                    </div>
                    <p className="resource-card-description">{skill.description ?? ""}</p>
                    {record?.permission_risk && (
                      <p className="resource-card-description" role="status">{t("skillPermissionRisk")}</p>
                    )}
                    <div className="skill-meta">
                      {/* 来源：user = 用户级 ~/.Monolith/skills；project = 工作区 skills 目录 */}
                      <span>{skill.source === "project" ? t("source") : t("userUpload")}</span>
                    </div>
                    <div className="skill-card-footer">
                      <Switch
                        checked={enabled}
                        disabled={busy}
                        onCheckedChange={(checked) => void toggleEnabled(skill, checked)}
                        aria-label={`${enabled ? t("disableSkill") : t("enableSkill")}: ${skill.name}`}
                      />
                      {record && (confirmName === skill.name ? (
                        <span className="inline-confirm">
                          <span>{t("confirmUninstall")}</span>
                          <button type="button" onClick={() => setConfirmName(null)}>{t("cancel")}</button>
                          <button type="button" className="is-danger" disabled={busy} onClick={() => void removeSkill(skill)}>{t("confirm")}</button>
                        </span>
                      ) : (
                        <button
                          type="button"
                          className="feature-icon-button"
                          aria-label={t("uninstall")}
                          disabled={busy}
                          onClick={() => setConfirmName(skill.name)}
                        >
                          <Trash2 size={13} />
                        </button>
                      ))}
                    </div>
                  </article>
                );
              })}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
