// Monolith 主工作台
//
// DesktopFrame（窗口壳）
// └─ app-shell
//    ├─ Sidebar | Workspace (Topbar + 主区 + 状态栏)
//    ├─ Bottom Panel (Terminal / Problems / Output / Event Log)
//    └─ Status Bar
//
// 登录门（UI-031/032/035）：
// 启动状态机 "checking" → ("setup" | "unlock") → "main"。
// - checking：调 hasLocalPin()；若 cor.gate.remember==="true" 且有 PIN 则直通 main；
// - setup/unlock：渲染 <LoginGate>（不渲染主工作台），窗口模式置 "login"，
//   data-monolith-signed-in 不设置（DesktopFrame 自动显示登录态标题栏）；
// - onUnlocked：写入 sessionStorage「本次运行已解锁」标记（lib/gateSession.ts）
//   并置 main → 挂载 <MainShell>，由 MainShell 触发 flight/app-entering
//   入场序列（沿用原有逻辑，仅把触发时机从「挂载即触发」改为「解锁后触发」）；
//   reload（F5 / WebView2 右键刷新）时凭该标记直通 main，不再回登录门。

import { AppContextMenu } from "./components/AppContextMenu";
import { DesktopFrame } from "./components/DesktopFrame";
import { Sidebar } from "./components/Sidebar";
import { IndusNavigation } from "./components/IndusNavigation";
import { Workbench } from "./components/Workbench";
import { SidebarResizer } from "./components/SidebarResizer";
import { AgentInspector } from "./components/AgentInspector";
import { BottomPanel } from "./components/BottomPanel";
import { CommandPalette } from "./components/CommandPalette";
import { HelpDialogHost } from "./components/HelpDialogs";
import { InspectorResizer } from "./components/InspectorResizer";
import { ToastContainer } from "./components/ToastContainer";
// 契约组件（精修 §7 多任务悬浮窗，由并行代理落地）：默认导出，仅在此挂载
import TaskDock from "./components/TaskDock";
import { CollapsedToolLauncher } from "./components/panels/CollapsedToolLauncher";
import { resolveActiveWorkspaceId } from "./components/WorkspacePickerMenu";
import { useAppStore } from "./store/app";
import { useMenuEvents } from "./lib/useMenuEvents";
import { frontendListenersReady, getClosePreference, getStartupHealth, createSession, listSessions, onTrayNavigate } from "./lib/ipc";
import { cacheCloseBehavior } from "./lib/window";
import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useLocale } from "./lib/i18n";
import { FolderOpen } from "lucide-react";

// 侧栏折叠/展开动画由 sidebar.css 的 `.sidebar-shell { transition: width … }` 承担
//（等价于原 framer-motion 0.28s cubic-bezier(0.4,0,0.2,1)；framer-motion 已移出主包）。

export default function App() {
  return <><DesktopFrame signedIn><MainShell /></DesktopFrame><AppContextMenu /></>;
}

// ── 主工作台外壳 ──────────────────────────────────────
// 独立组件：保证 useMenuEvents / 全局快捷键 / flight 等 effect 仅在解锁后（挂载时）注册，
// 避免条件调用 hook。

// 异常退出提示只 toast 一次（模块级标记：StrictMode 双挂载与登录门往返
// 重挂 MainShell 时不重复提示；后端值在本次运行期间恒定，无需重查）。
let startupHealthNoticeShown = false;

function MainShell() {
  const { t } = useLocale();
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed);
  const sidebarWidth = useAppStore((s) => s.sidebarWidth);
  const inspectorCollapsed = useAppStore((s) => s.inspectorCollapsed);
  const inspectorWidth = useAppStore((s) => s.inspectorWidth);
  const inspectorPanelType = useAppStore((s) => s.inspectorPanelType);
  const bottomDockExpanded = useAppStore((s) => s.bottomDockExpanded);
  const bottomDockHeight = useAppStore((s) => s.bottomDockHeight);
  const currentPage = useAppStore((s) => s.currentPage);
  const settingsReturnPage = useAppStore((s) => s.settingsReturnPage);
  const workspacePath = useAppStore((s) => s.workspacePath);
  const settingsOpen = currentPage === "settings";
  const visiblePage = settingsOpen ? settingsReturnPage : currentPage;
  const showToolLauncher = ["welcome", "session", "editor"].includes(visiblePage);
  const showWorkspaceBanner = showToolLauncher && visiblePage !== "welcome";
  const showWelcomeTools = showToolLauncher && visiblePage === "welcome";
  const mobileSidebarOpen = useAppStore((s) => s.mobileSidebarOpen);
  const setMobileSidebarOpen = useAppStore((s) => s.setMobileSidebarOpen);
  const activeSessionId = useAppStore((s) => s.activeSessionId);

  // 顶部控制条标题：仅真实 Session 拥有标题时显示
  const { data: sessions = [] } = useQuery({ queryKey: ["sessions"], queryFn: () => listSessions(500, 0) });
  const activeSessionTitle = activeSessionId
    ? sessions.find((session) => session.id === activeSessionId)?.title ?? null
    : null;

  // ── 原生菜单事件监听 (UI-005b) ──
  useMenuEvents();

  // ── 托盘导航事件（monolith://tray-navigate） ──
  useEffect(() => {
    let dispose: (() => void) | undefined;
    void onTrayNavigate((payload) => {
      const app = useAppStore.getState();
      if (payload.action === "new_chat") {
        app.setActiveSession(null);
      } else if (payload.action === "open_session" && payload.session_id) {
        app.setActiveSession(payload.session_id);
      } else if (payload.action === "show_sessions") {
        // 回到主页并确保侧栏展开，最近会话列表可见。
        app.setActiveSession(null);
        if (app.sidebarCollapsed) app.toggleSidebar();
      }
    }).then((unlisten) => { dispose = unlisten; }).catch(() => undefined);
    return () => dispose?.();
  }, []);

  // ── 监听就绪信令（§17.2 第 2 条）──
  // 启动恢复扫描早于前端监听注册，后端暂存 InterruptedSessionDetected；
  // 主工作台挂载完成（子组件如 SessionChat 的事件监听在同一提交中先于本
  // effect 注册）后通知后端补发。重复调用安全（后端一次性 drain）。
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    void frontendListenersReady().catch(() => undefined);
  }, []);

  // 启动时用后端持久化的关闭偏好水合本地只读缓存（后端 app_settings 是
  // 单一事实源；这里只回填缓存，绝不触发偏好回写）。
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    void getClosePreference()
      .then((state) => cacheCloseBehavior(state.preference === "ask" ? null : state.preference))
      .catch(() => undefined);
  }, []);

  // 异常退出检测（诚实恢复提示）：上一次运行未正常退出（后端 running.marker
  // 残留）时 toast 一次说明；只提示、不弹模态框，查询失败静默跳过。
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window) || startupHealthNoticeShown) return;
    startupHealthNoticeShown = true;
    void getStartupHealth()
      .then((health) => {
        if (health.unclean_shutdown) {
          useAppStore.getState().notify("error", t("uncleanShutdownNotice"));
        }
      })
      .catch(() => undefined);
  }, []);

  // Native setup sizes and shows the window once. The desktop no longer uses
  // the login flight animation; do not resize, re-center or focus it from React
  // (including StrictMode re-mounts). Clear obsolete interaction locks.
  useEffect(() => {
    const root = document.documentElement;
    root.dataset.monolithSignedIn = "true";
    root.classList.remove("app-entering", "app-revealing");
    root.removeAttribute("data-monolith-flight-stage");
    root.removeAttribute("data-monolith-flight-preparing");
    root.removeAttribute("data-monolith-flight-active");
    root.style.removeProperty("--desktop-flight-duration");
    root.style.removeProperty("--app-entry-workspace-origin-x");
    root.style.removeProperty("--app-entry-workspace-origin-y");
  }, []);

  // Keep wide catalog/settings pages focused, while allowing the contextual
  // panel to be opened from the welcome page and editor workbench.
  useEffect(() => {
    if (["projects", "artifacts", "models", "skills", "automation", "integrations", "settings", "search", "source-control", "git", "mcp"].includes(currentPage) && !inspectorCollapsed) {
      useAppStore.getState().toggleInspector();
    }
  }, [currentPage, inspectorCollapsed]);

  // ── 全局快捷键系统 (UI-005c) ──
  const queryClient = useQueryClient();
  const { setActiveSession, toggleSidebar, toggleInspector, setCommandPaletteOpen, cycleTranscriptView } = useAppStore();

  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;

      // Ctrl+N 新建 Session（带当前 Chat/Code 模式，getState 取最新值避免闭包过期）
      if (mod && e.key === "n" && !e.shiftKey) {
        e.preventDefault();
        const app = useAppStore.getState();
        // P1：无当前文件夹先引导选文件夹（与欢迎页一致），避免建出无归属会话
        if (!app.workspacePath) {
          app.notify("error", t("selectFolderFirst"));
          app.requestNewTask();
          return;
        }
        // 目录未注册（如仅从 localStorage 恢复）时就地注册；失败已 toast，中止
        void resolveActiveWorkspaceId().then((workspaceId) => {
          if (!workspaceId) return;
          return createSession({ title: t("newChat"), mode: useAppStore.getState().agentMode, workspace_id: workspaceId }).then((session) => {
            queryClient.invalidateQueries({ queryKey: ["sessions"] });
            setActiveSession(session.id);
          });
        });
        return;
      }
      // Ctrl+B 切换侧边栏
      if (mod && e.key === "b") {
        e.preventDefault();
        if (window.matchMedia("(max-width: 980px)").matches) {
          setMobileSidebarOpen(!useAppStore.getState().mobileSidebarOpen);
        } else {
          toggleSidebar();
        }
        return;
      }
      // Ctrl+\ 关闭聚焦面板 (Inspector)
      if (mod && e.key === "\\") {
        e.preventDefault();
        toggleInspector();
        return;
      }
      // Ctrl+Shift+P 打开 Command Palette
      if (mod && e.shiftKey && e.key === "P") {
        e.preventDefault();
        setCommandPaletteOpen(true);
        return;
      }
      // Ctrl+O 循环视图模式
      if (mod && e.key === "o" && !e.shiftKey) {
        e.preventDefault();
        cycleTranscriptView();
        return;
      }
      // Ctrl+, 打开设置
      if (mod && e.key === ",") {
        e.preventDefault();
        useAppStore.getState().setPage("settings");
        return;
      }
      // Ctrl+W 关闭当前 Session
      if (mod && e.key === "w" && !e.shiftKey) {
        e.preventDefault();
        setActiveSession(null);
        return;
      }
      // Ctrl+/ 打开快捷键总览对话框（原为 toast 一行提示，右下角弹窗整改）
      if (mod && e.key === "/") {
        e.preventDefault();
        useAppStore.getState().setHelpDialog("shortcuts");
        return;
      }
      // Ctrl+Shift+D 切换 Diff 面板
      if (mod && e.shiftKey && e.key === "D") {
        e.preventDefault();
        useAppStore.getState().setInspectorTab("diff");
        return;
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [toggleSidebar, toggleInspector, setMobileSidebarOpen, setCommandPaletteOpen, cycleTranscriptView, setActiveSession, queryClient]);

  return (
    <div className="app-shell indus-shell relative h-full" data-indus-page={visiblePage}>
      <IndusNavigation />
      {/* 桌面端侧边栏：外层与内层同步宽度，长语言文案可随拖拽空间收缩 */}
      <div
        style={{ width: sidebarCollapsed ? 0 : sidebarWidth }}
        className="sidebar-shell h-full shrink-0 overflow-hidden"
      >
        <Sidebar />
      </div>

      {/* 8px 拖拽条（折叠时隐藏） */}
      {!sidebarCollapsed && <SidebarResizer />}

      {/* 移动端侧边栏抽屉 (UI-021) */}
      {mobileSidebarOpen && (
        <>
          <div
            className="fixed inset-0 z-[100] bg-black/40 lg:hidden"
            onClick={() => setMobileSidebarOpen(false)}
          />
          <div
            className="mobile-sidebar-drawer fixed left-0 top-0 z-[101] h-full lg:hidden"
            style={{ animation: "slide-in 0.2s ease both" }}
          >
            <Sidebar />
          </div>
        </>
      )}

      {/* 工作区 */}
      <div
        className={["workspace relative", showToolLauncher ? "collapsed-inspector-workspace" : "", showToolLauncher && !inspectorCollapsed ? "inspector-open" : ""].join(" ")}
        style={{
          "--bottom-dock-height": bottomDockExpanded ? `${bottomDockHeight}px` : "0px",
          "--open-inspector-width": !inspectorCollapsed ? `${inspectorWidth}px` : "0px",
        } as React.CSSProperties}
      >
        <div className={showToolLauncher ? "workspace-frame workspace-frame-with-tools" : "workspace-frame"}>
          <div className="workspace-layout">
            {/* 顶部横幅、Composer、右栏与 Terminal 属于同一个工作区 DOM。 */}
            {showWorkspaceBanner && (
              <div className="workspace-tool-banner">
                <div className="workspace-tool-banner-title">
                  {visiblePage === "session" ? (
                    activeSessionTitle ? <strong>{activeSessionTitle}</strong> : null
                  ) : (
                    <>
                      <FolderOpen size={16} aria-hidden="true" />
                      <strong>{workspacePath?.split(/[\\/]/).filter(Boolean).pop() ?? t("workspaceProject")}</strong>
                    </>
                  )}
                </div>
                <CollapsedToolLauncher />
              </div>
            )}

            {showWelcomeTools && (
              <div className="workspace-empty-tools">
                <CollapsedToolLauncher />
              </div>
            )}

            {/* Composer、右侧工具区与底部 Terminal 共享同一个工作区边界。 */}
            <div className="workspace-main-row">
              <div className="workspace-main-view">
                <Workbench />
              </div>

              {!settingsOpen && !inspectorCollapsed && (
                <>
                  <button type="button" className="inspector-backdrop" aria-label={t("closePanel")} onClick={() => useAppStore.getState().toggleInspector()} />
                  <div className="inspector-shell tool-panel-shell" data-panel-type={inspectorPanelType} style={{ "--inspector-width": `${inspectorWidth}px` } as React.CSSProperties}>
                    <InspectorResizer />
                    <AgentInspector />
                  </div>
                </>
              )}
            </div>

            {!settingsOpen && bottomDockExpanded && ["welcome", "session", "editor"].includes(visiblePage) && (
              <div className="bottom-dock-shell" style={{ height: `${bottomDockHeight}px` }}>
                <BottomPanel />
              </div>
            )}
          </div>
        </div>
      </div>

      {/* Command Palette */}
      <CommandPalette />

      {/* 帮助菜单对话框（检查更新 / 快捷键 / 关于） */}
      <HelpDialogHost />

      {/* Toast 通知（顶部居中错误横幅） */}
      <ToastContainer />

      {/* TaskDock 现为无 UI 的全局运行集监听器（右下角悬浮窗已按需求移除）：
          维护 store/tasks.runningTurns 供侧栏运行 spinner 使用，挂载保留 */}
      <TaskDock />

    </div>
  );
}


