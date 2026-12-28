// 右侧面板顶部：34px 纯图标标签条（§3.7）。
// 左侧为真实标签图标（Git / 终端 / 内嵌浏览器 / 打开文件 / 侧边聊天；diff 等标签仅在被
// 快捷键或页面动作激活时临时出现），右端是两个真实控制：最大化/还原、收起面板。

import { FileCode, Files, GitBranch, GitCompare, Globe2, ListTodo, Maximize2, MessageCircle, Minimize2, PanelRight, Terminal, Users, type LucideIcon } from "lucide-react";
import { useAppStore, type InspectorTab } from "../../store/app";
import { useLocale } from "../../lib/i18n";

export const TAB_LABELS: Record<InspectorTab, string> = {
  files: "files",
  context: "context",
  session: "sideChat",
  diff: "diff",
  tasks: "tasks",
  subagents: "subagents",
  browser: "browser",
  git: "Git",
  terminal: "terminal",
};

/** "Git" 是专有名词直接硬编码，不走翻译键；其余标签经 t() 取文案。 */
export function tabLabel(tab: InspectorTab, translate: (key: string) => string): string {
  return tab === "git" ? "Git" : translate(TAB_LABELS[tab]);
}

export const TAB_ICONS: Record<InspectorTab, LucideIcon> = {
  files: Files,
  context: FileCode,
  session: MessageCircle,
  diff: GitCompare,
  tasks: ListTodo,
  subagents: Users,
  browser: Globe2,
  git: GitBranch,
  terminal: Terminal,
};

const PRIMARY_TABS: InspectorTab[] = ["git", "terminal", "browser", "files", "session"];

export function ToolPanelTabs() {
  const { t } = useLocale();
  const inspectorTab = useAppStore((state) => state.inspectorTab);
  const setInspectorTab = useAppStore((state) => state.setInspectorTab);
  const toggleInspector = useAppStore((state) => state.toggleInspector);
  const inspectorMaximized = useAppStore((state) => state.inspectorMaximized);
  const setInspectorMaximized = useAppStore((state) => state.setInspectorMaximized);

  const tabs = PRIMARY_TABS.includes(inspectorTab) ? PRIMARY_TABS : [...PRIMARY_TABS, inspectorTab];

  return (
    <nav className="tool-panel-tabs" aria-label={t("toggleInspector")}>
      {tabs.map((tab) => {
        const Icon = TAB_ICONS[tab];
        const label = tabLabel(tab, t);
        return (
          <button
            key={tab}
            type="button"
            className={tab === inspectorTab ? "is-active" : undefined}
            title={label}
            aria-label={label}
            aria-pressed={tab === inspectorTab}
            onClick={() => setInspectorTab(tab)}
          >
            {/* 参考稿密度：16px 图标充满 26px 胶囊（约 0.62 占比） */}
            <Icon size={16} aria-hidden="true" />
          </button>
        );
      })}
      <span className="tool-panel-tabs-spacer" aria-hidden="true" />
      <button
        type="button"
        title={t("maximize")}
        aria-label={t("maximize")}
        aria-pressed={inspectorMaximized}
        onClick={() => setInspectorMaximized(!inspectorMaximized)}
      >
        {inspectorMaximized ? <Minimize2 size={16} aria-hidden="true" /> : <Maximize2 size={16} aria-hidden="true" />}
      </button>
      <button
        type="button"
        title={t("closePanel")}
        aria-label={t("closePanel")}
        onClick={toggleInspector}
      >
        <PanelRight size={16} aria-hidden="true" />
      </button>
    </nav>
  );
}
