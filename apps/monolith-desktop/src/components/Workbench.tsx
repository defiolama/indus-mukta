// Workbench — 主工作区路由
//
// Session 对话页占满全宽；编辑器/搜索/Git/MCP 占满；
// 其余页面使用居中内容容器。

import { useAppStore, type Page } from "../store/app";
import type { ReactNode } from "react";
import { WelcomePage } from "../pages/WelcomePage";
import { SessionChat } from "../pages/SessionChat";
import { SkillsFeaturePage } from "../pages/SkillsFeaturePage";
import { LazyEditorWorkbench } from "./LazyEditorWorkbench";
import { FeaturePageShell, type FeaturePageShellVariant } from "./FeaturePageShell";
import { FeatureSettingsPage } from "../pages/FeaturePages";
import { IndusRoutesPage } from "../pages/IndusRoutesPage";
import { SearchPage } from "../pages/search/SearchPage";
import { IntegrationsFeaturePage } from "../pages/IntegrationsFeaturePage";
import { SourceControlFeaturePage } from "../pages/SourceControlFeaturePage";
import { AutomationFeaturePage } from "../pages/AutomationFeaturePage";
import { ArtifactsFeaturePage, ProjectsFeaturePage } from "../pages/SidebarFeaturePages";

type PageEntry = {
  shell: FeaturePageShellVariant;
  render: () => ReactNode;
};

const PAGE_REGISTRY: Partial<Record<Page, PageEntry>> = {
  editor: { shell: "workspace", render: () => <LazyEditorWorkbench /> },
  search: { shell: "focused", render: () => <SearchPage /> },
  git: { shell: "master-detail", render: () => <SourceControlFeaturePage /> },
  "source-control": { shell: "master-detail", render: () => <SourceControlFeaturePage /> },
  projects: { shell: "focused", render: () => <ProjectsFeaturePage /> },
  models: { shell: "operational", render: () => <IndusRoutesPage /> },
  welcome: { shell: "focused", render: () => <WelcomePage /> },
};

export function Workbench() {
  const page = useAppStore((s) => s.currentPage);
  const settingsReturnPage = useAppStore((s) => s.settingsReturnPage);
  const activeSessionId = useAppStore((s) => s.activeSessionId);

  // key 按会话强制 remount，避免 SessionChat 本地流式/草稿状态泄漏到下一个会话
  const sessionView = activeSessionId ? <SessionChat key={activeSessionId} sessionId={activeSessionId} /> : null;
  const basePage = page === "settings" ? settingsReturnPage : page;
  const entry = PAGE_REGISTRY[basePage];
  const pageView = entry?.render() ?? <WelcomePage />;
  const content = basePage === "session" && activeSessionId
    ? sessionView
    : <FeaturePageShell variant={entry?.shell ?? "focused"}>{pageView}</FeaturePageShell>;

  return (
    <>
      {basePage !== "session" && sessionView && <div className="session-persistent-cache" aria-hidden="true">{sessionView}</div>}
      {content}
      {page === "settings" && <FeatureSettingsPage />}
    </>
  );
}
