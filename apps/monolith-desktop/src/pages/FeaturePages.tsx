// FeatureSettingsPage — 设置大模态
//
// 左列细分导航（搜索真实过滤标题+描述）+ 右侧单一滚动内容区。
// 分区全部由真实功能支撑；行式布局与分组小标题在 settings/ 子组件中实现。

import { useEffect, useState } from "react";
import {
  Bot,
  Box,
  Database,
  HardDrive,
  Info,
  Keyboard,
  Link2,
  Monitor,
  Palette,
  Search,
  Settings2,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import { useAppStore } from "../store/app";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";
import { useDialogFocus } from "../lib/useDialogFocus";
import { IndusRoutesPage } from "./IndusRoutesPage";
import { SkillsFeaturePage } from "./SkillsFeaturePage";
import { IntegrationsFeaturePage } from "./IntegrationsFeaturePage";
import { AboutSettings } from "./settings/AboutSettings";
import { AgentsSettings } from "./settings/AgentsSettings";
import { AppearanceSettings } from "./settings/AppearanceSettings";
import { DataStorageSettings } from "./settings/DataStorageSettings";
import { DesktopGeneralSettings } from "./settings/DesktopGeneralSettings";
import { GeneralSettings } from "./settings/GeneralSettings";
import { PermissionsSettings } from "./settings/PermissionsSettings";
import { ShortcutsSettings } from "./settings/ShortcutsSettings";
import { UsageSettings } from "./settings/UsageSettings";

const SECTION_ALIASES: Record<string, string> = {
  privacy: "permissions",
  // 设置里已移除 Git 分区（源代码管理走主工作区页），旧入口回落到常规
  "source-control": "general",
};

const settingsSections = [
  { id: "general", group: "settings", labelKey: "settingsSectionGeneral", descriptionKey: "settingsGeneralDescription", icon: Settings2, keywordKeys: ["language", "startupStatus", "behavior"] },
  { id: "appearance", group: "settings", labelKey: "appearance", descriptionKey: "appearanceDescription", icon: Palette, keywordKeys: ["theme", "themeMode", "accentColor", "light", "dark", "system"] },
  { id: "models", group: "settings", labelKey: "modelConfiguration", descriptionKey: "settingsProvidersDescription", icon: Box, keywordKeys: ["models", "cloudProviders"] },
  { id: "permissions", group: "settings", labelKey: "settingsSectionPermissions", descriptionKey: "settingsPermissionsDescription", icon: ShieldCheck, keywordKeys: ["workspaceTrust", "toolWhitelist", "defaultPermissionMode", "permissions", "settingsSectionPrivacy"] },
  { id: "data", group: "settings", labelKey: "settingsSectionData", descriptionKey: "settingsDataDescription", icon: HardDrive, keywordKeys: ["backup", "vacuum", "diagnostics", "dataRetention", "databaseSize", "configFile"] },
  { id: "usage", group: "settings", labelKey: "settingsSectionUsage", descriptionKey: "settingsUsageDescription", icon: Database, keywordKeys: ["usage", "usageActivity"] },
  { id: "desktop-general", group: "desktop", labelKey: "settingsSectionGeneral", descriptionKey: "settingsDesktopDescription", icon: Monitor, keywordKeys: ["systemTray", "closeBehavior", "activeWorkspace", "workspaceFallbackLabel"] },
  { id: "shortcuts", group: "customize", labelKey: "keyboardShortcuts", descriptionKey: "settingsShortcutsDescription", icon: Keyboard, keywordKeys: ["shortcuts"] },
  { id: "about", group: "about", labelKey: "about", descriptionKey: "settingsAboutDescription", icon: Info, keywordKeys: ["version", "platform", "checkUpdates", "aboutCor"] },
];

const embeddedSettingsSections = new Set(["skills", "connectors"]);

function resolveSectionId(requested: string | null | undefined): string {
  if (!requested) return "general";
  return SECTION_ALIASES[requested] ?? requested;
}

export function FeatureSettingsPage() {
  const { t } = useLocale();
  const setPage = useAppStore((s) => s.setPage);
  const settingsReturnPage = useAppStore((s) => s.settingsReturnPage);
  const settingsSectionRequest = useAppStore((s) => s.settingsSectionRequest);
  const setSettingsSectionRequest = useAppStore((s) => s.setSettingsSectionRequest);
  const [active, setActive] = useState(() => resolveSectionId(settingsSectionRequest));
  useEffect(() => {
    if (settingsSectionRequest) setSettingsSectionRequest(null);
  }, [settingsSectionRequest, setSettingsSectionRequest]);
  const [query, setQuery] = useState("");
  const closeSettings = () => setPage(settingsReturnPage);
  const dialogRef = useDialogFocus(closeSettings);
  const localizedSections = settingsSections.map((section) => ({
    ...section,
    label: t(section.labelKey),
    description: t(section.descriptionKey),
    keywords: section.keywordKeys.map((key) => t(key)).join(" "),
  }));
  const filteredSections = localizedSections.filter((section) =>
    `${section.label} ${section.description} ${section.keywords}`.toLowerCase().includes(query.toLowerCase()),
  );
  const embeddedSection = embeddedSettingsSections.has(active);
  const currentLabel = localizedSections.find((section) => section.id === active)?.label ?? "";
  const groups = [
    { id: "settings", label: t("settings") },
    { id: "desktop", label: t("desktopApp") },
    { id: "customize", label: t("customize") },
    { id: "about", label: t("about") },
  ];

  return (
    <div className="settings-modal-backdrop" role="presentation" onMouseDown={(event) => { if (event.target === event.currentTarget) closeSettings(); }}>
      <section ref={dialogRef} tabIndex={-1} className="settings-modal-window" role="dialog" aria-modal="true" aria-label={t("settings")}>
        <div className="feature-settings">
          <aside className="feature-settings-nav">
            <label className="feature-search"><Search size={15} /><input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("searchSettings")} /></label>
            <div className="settings-nav-scroll">
              {groups.map((group) => {
                const sections = filteredSections.filter((section) => section.group === group.id);
                if (!sections.length) return null;
                return (
                  <div className="settings-nav-group" key={group.id} data-group={group.id}>
                    {group.label ? <span className="settings-nav-group-label">{group.label}</span> : null}
                    <div className="settings-nav-list">
                      {sections.map((section) => {
                        const Icon = section.icon;
                        return (
                          <button type="button" key={section.id} className={cn(active === section.id && "is-active")} onClick={() => setActive(section.id)}>
                            <Icon size={16} />
                            <span><strong>{section.label}</strong></span>
                          </button>
                        );
                      })}
                    </div>
                  </div>
                );
              })}
              {filteredSections.length === 0 && (
                <div className="settings-filtered-empty">
                  <Search size={16} />
                  <span>{t("noMatchingSettings")}</span>
                  <button className="feature-text-button" onClick={() => setQuery("")}>{t("clearSearch")}</button>
                </div>
              )}
            </div>
            <div className="settings-nav-footer"><span>IndusMukta v0.1.0</span></div>
          </aside>
          <main className={cn("feature-settings-main", embeddedSection && "is-embedded-feature")}>
            {/* 右上角悬浮关闭；分区名作为内容区顶部标题，无灰色副标题 */}
            <div className="settings-embedded-window-actions">
              <button className="feature-icon-button" aria-label={t("close")} onClick={closeSettings}><X size={18} /></button>
            </div>
            <div className={cn("settings-content-scroll", embeddedSection && "is-feature-page")}>
              <h2 className="settings-content-title">{currentLabel}</h2>
              {active === "general" && <GeneralSettings />}
              {active === "appearance" && <AppearanceSettings />}
              {active === "models" && <IndusRoutesPage />}
              {active === "permissions" && <PermissionsSettings />}
              {active === "data" && <DataStorageSettings />}
              {active === "usage" && <UsageSettings />}
              {active === "desktop-general" && <DesktopGeneralSettings />}
              {active === "shortcuts" && <ShortcutsSettings />}
              {active === "about" && <AboutSettings />}
            </div>
          </main>
        </div>
      </section>
    </div>
  );
}
