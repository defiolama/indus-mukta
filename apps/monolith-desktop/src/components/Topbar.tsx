import { routeDisplayName } from "../lib/indusRoutes";
// Topbar — Windows 风格的应用导航与工作区快捷控制。

import { useState } from "react";
import { ArrowLeft, ArrowRight, ChevronRight, Network, PanelLeft } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { useAppStore } from "../store/app";
import { createSession, listSessions, listModels, listProviders } from "../lib/ipc";
import { runWindowAction } from "../lib/window";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";
import { pickWorkspaceFolder, resolveActiveWorkspaceId } from "./WorkspacePickerMenu";

type MenuId = "file" | "edit" | "view" | "help" | null;
export type MenuEntry = {
  action?: string;
  label?: string;
  shortcut?: string;
  separator?: boolean;
  submenu?: boolean;
};

const separator = (): MenuEntry => ({ separator: true });

/** 菜单定义（纯数据）：Topbar 渲染与快捷键总览对话框（HelpDialogs）共用同一
 * 份数据，对话框列出的快捷键即菜单真实注册的快捷键，不另行硬编码。
 *
 * 帮助菜单整改（2026-08 右下角弹窗严查）：documents / newFeatures /
 * troubleshooting / systemStatus / feedback / taskManager / startTrace
 * 七项没有真实实现，已从菜单移除（不置灰、不再弹自己名字的 toast 充数）；
 * 保留的 shortcuts / checkUpdates / aboutCor 走居中小对话框。 */
export function buildTopbarMenus(t: (key: string) => string): Array<{ id: Exclude<MenuId, null>; label: string; items: MenuEntry[] }> {
  return [
    {
      id: "file",
      label: t("file"),
      items: [
        { action: "newWindow", label: t("newWindow"), shortcut: "Ctrl+Shift+N" },
        { action: "newSession", label: t("menuNewSession"), shortcut: "Ctrl+N" },
        separator(),
        { action: "openWorkspace", label: t("menuOpenFolder"), shortcut: "Ctrl+O" },
        separator(),
        { action: "closeSession", label: t("menuClose"), shortcut: "Ctrl+W" },
        separator(),
        { action: "logout", label: t("logout") },
        { action: "quitApp", label: t("quitApp"), shortcut: "Ctrl+Q" },
      ],
    },
    {
      id: "edit",
      label: t("edit"),
      items: [
        { action: "undo", label: t("undo"), shortcut: "Ctrl+Z" },
        { action: "redo", label: t("redo"), shortcut: "Ctrl+Y" },
        separator(),
        { action: "cut", label: t("cut"), shortcut: "Ctrl+X" },
        { action: "copy", label: t("copy"), shortcut: "Ctrl+C" },
        { action: "paste", label: t("paste"), shortcut: "Ctrl+V" },
        { action: "delete", label: t("delete") },
        separator(),
        { action: "selectAll", label: t("selectAll"), shortcut: "Ctrl+A" },
        separator(),
        { action: "preferences", label: t("preferences"), shortcut: "Ctrl+," },
      ],
    },
    {
      id: "view",
      label: t("view"),
      items: [
        { action: "toggleSidebar", label: t("toggleSidebar"), shortcut: "Ctrl+B" },
        { action: "toggleBottomPanel", label: t("toggleBottomPanel"), shortcut: "Ctrl+J" },
        { action: "toggleSummary", label: t("toggleSummary") },
        { action: "openTerminal", label: t("openTerminal"), shortcut: "Ctrl+`" },
        { action: "toggleFileTree", label: t("toggleFileTree"), shortcut: "Ctrl+Shift+E" },
        { action: "toggleReviewPanel", label: t("toggleReviewPanel"), shortcut: "Alt+Ctrl+B" },
        separator(),
        { action: "browser", label: t("browser"), submenu: true },
        separator(),
        { action: "find", label: t("find"), shortcut: "Ctrl+F" },
        separator(),
        { action: "previousChat", label: t("previousChat"), shortcut: "Ctrl+Shift+[" },
        { action: "nextChat", label: t("nextChat"), shortcut: "Ctrl+Shift+]" },
        { action: "back", label: t("back"), shortcut: "Ctrl+[" },
        { action: "forward", label: t("forward"), shortcut: "Ctrl+]" },
        separator(),
        { action: "zoomIn", label: t("zoomIn"), shortcut: "Ctrl+Shift+=" },
        { action: "zoomOut", label: t("zoomOut"), shortcut: "Ctrl+-" },
        { action: "actualSize", label: t("actualSize"), shortcut: "Ctrl+0" },
        separator(),
        { action: "fullScreen", label: t("fullScreen"), shortcut: "F11" },
      ],
    },
    {
      id: "help",
      label: t("help"),
      items: [
        { action: "shortcuts", label: t("shortcuts"), shortcut: "Ctrl+/" },
        separator(),
        { action: "checkUpdates", label: t("checkUpdates") },
        { action: "aboutCor", label: t("aboutCor") },
      ],
    },
  ];
}

export function Topbar() {
  const {
    toggleSidebar,
    setMobileSidebarOpen,
    mobileSidebarOpen,
    sidebarCollapsed,
  } = useAppStore();
  const selectedModelId = useAppStore(s => s.selectedModelId);
  const { data: providers = [] } = useQuery({queryKey:["providers"],queryFn:listProviders});
  const { data: models = [] } = useQuery({queryKey:["models"],queryFn:()=>listModels()});
  const selected = models.find(model => model.id === selectedModelId && model.enabled);
  const route = providers.find(provider => provider.id === selected?.provider_id && provider.enabled);
  const [openMenu, setOpenMenu] = useState<MenuId>(null);
  const { t } = useLocale();

  const runMenuAction = async (item: string) => {
    setOpenMenu(null);
    const store = useAppStore.getState();

    if (item === "newWindow") {
      // The desktop shell can add a native window later; keep the command
      // visible without a placeholder toast (右下角弹窗整改：信息类不再 toast).
      window.dispatchEvent(new Event("monolith-new-window"));
      return;
    }
    if (item === "newSession") {
      // P1：无当前文件夹先引导选文件夹（与欢迎页一致），避免建出无归属会话
      if (!store.workspacePath) {
        store.notify("error", t("selectFolderFirst"));
        store.requestNewTask();
        return;
      }
      try {
        // 目录未注册（如仅从 localStorage 恢复）时就地注册；失败已 toast，中止
        const workspaceId = await resolveActiveWorkspaceId();
        if (!workspaceId) return;
        const session = await createSession({ title: t("newSession"), mode: store.agentMode, workspace_id: workspaceId });
        store.setActiveSession(session.id);
      } catch {
        store.notify("error", t("noActiveSession"));
      }
      return;
    }
    if (item === "openWorkspace") {
      // 选完文件夹注册 workspace（P1「选文件夹即注册」，主目录被拒时 toast）
      // 并落在欢迎页；取消选择/对话框不可用 = 无动作。
      const picked = await pickWorkspaceFolder();
      if (picked) store.setPage("welcome");
      return;
    }
    if (item === "closeSession") {
      store.setActiveSession(null);
      return;
    }
    if (item === "logout") {
      localStorage.removeItem("monolith.gate.remember");
      window.dispatchEvent(new Event("monolith-logout"));
      return;
    }
    if (item === "quitApp") {
      await runWindowAction("quit");
      return;
    }
    if (item === "openTerminal") {
      store.setActiveBottomTab("terminal");
      return;
    }
    if (item === "toggleFileTree") {
      store.setInspectorTab("files");
      return;
    }
    if (item === "toggleReviewPanel") {
      store.setInspectorTab("diff");
      return;
    }
    if (item === "browser") {
      store.setInspectorTab("browser");
      return;
    }
    if (item === "toggleSidebar") {
      store.toggleSidebar();
      return;
    }
    if (item === "toggleInspector") {
      store.toggleInspector();
      return;
    }
    if (item === "toggleBottomPanel") {
      store.toggleBottomPanel();
      return;
    }
    if (item === "toggleSummary") {
      store.setTranscriptView(store.transcriptView === "summary" ? "normal" : "summary");
      return;
    }
    if (item === "find") {
      store.setPage("search");
      return;
    }
    if (item === "previousChat" || item === "nextChat") {
      // 真实实现（原为弹自己名字的占位 toast）：按会话列表顺序切换相邻会话；
      // previous = 更早的一条（列表向下），next = 更新的一条。列表不可用无动作。
      try {
        const sessions = await listSessions(200, 0);
        if (sessions.length === 0) return;
        const index = sessions.findIndex((session) => session.id === store.activeSessionId);
        const target = index === -1
          ? 0
          : item === "previousChat"
            ? Math.min(sessions.length - 1, index + 1)
            : Math.max(0, index - 1);
        if (index !== -1 && target === index) return;
        store.setActiveSession(sessions[target].id);
      } catch { /* 会话列表读取失败：保持现状，不弹占位提示 */ }
      return;
    }
    if (item === "back") {
      window.history.back();
      return;
    }
    if (item === "forward") {
      window.history.forward();
      return;
    }
    if (item === "fullScreen") {
      try {
        if (document.fullscreenElement) await document.exitFullscreen();
        else await document.documentElement.requestFullscreen();
      } catch {
        // 真实失败（webview 禁用全屏 API 等）→ 错误通知如实上报
        store.notify("error", `${t("fullScreen")}: ${t("failed")}`);
      }
      return;
    }
    if (item === "zoomIn" || item === "zoomOut" || item === "actualSize") {
      // 缩放结果界面本身立即可见，不再追加 toast（右下角弹窗整改）
      const root = document.documentElement;
      const current = Number(root.dataset.monolithZoom || "100");
      const next = item === "actualSize" ? 100 : Math.min(150, Math.max(75, current + (item === "zoomIn" ? 10 : -10)));
      root.dataset.monolithZoom = String(next);
      root.style.zoom = next === 100 ? "" : `${next}%`;
      return;
    }
    if (["cut", "copy", "paste", "delete", "selectAll"].includes(item)) {
      const command = item === "selectAll" ? "selectAll" : item;
      try {
        document.execCommand(command);
      } catch {
        // execCommand is unavailable in some webviews; the menu remains harmless.
      }
      return;
    }
    if (item === "undo") {
      // 撤销/重做效果在焦点输入框内立即可见，不再追加 toast
      document.execCommand("undo");
      return;
    }
    if (item === "redo") {
      document.execCommand("redo");
      return;
    }
    if (item === "preferences") {
      store.setPage("settings");
      return;
    }
    // 帮助菜单三个保留项 → 居中小对话框（HelpDialogs，App 层挂载）
    if (item === "shortcuts" || item === "checkUpdates") {
      store.setHelpDialog(item);
      return;
    }
    if (item === "aboutCor") {
      store.setHelpDialog("about");
    }
  };

  const menuItems = buildTopbarMenus(t);

  const handleSidebarToggle = () => {
    if (window.matchMedia("(max-width: 980px)").matches) {
      setMobileSidebarOpen(!mobileSidebarOpen);
      return;
    }
    toggleSidebar();
  };

  return (
    // 窗口拖动统一由 DesktopFrame 标题栏的捕获阶段 mousedown 处理
    // （空白区拖动、按钮/菜单点击不拖动），此处不再挂 data-tauri-drag-region，
    // 避免同一次按下触发两条拖动通道。
    <header className="topbar" onPointerDown={(event) => event.stopPropagation()}>
      <div className="topbar-leading">
        <span className="indus-window-title">IndusMukta</span>
        <button className={cn("topbar-icon", !sidebarCollapsed && "active")} onClick={handleSidebarToggle} aria-label={t("toggleSidebar")} title={t("toggleSidebar")}>
          <PanelLeft size={15} />
        </button>
        <button className="topbar-icon" onClick={() => void runMenuAction("back")} aria-label={t("back")} title={t("back")}><ArrowLeft size={15} /></button>
        <button className="topbar-icon" onClick={() => void runMenuAction("forward")} aria-label={t("forward")} title={t("forward")}><ArrowRight size={15} /></button>
        <div className="topbar-divider" />
        <nav className="topbar-menus" aria-label={t("menu")}>
          {menuItems.map((menu) => (
            <div key={menu.id} className="topbar-menu-wrap">
              <button
                className={cn("topbar-menu-button", openMenu === menu.id && "active")}
                onClick={() => setOpenMenu(openMenu === menu.id ? null : menu.id)}
              >
                {menu.label}
              </button>
              {openMenu === menu.id && (
                <>
                  <button className="menu-dismiss" aria-label={t("closeMenu")} onClick={() => setOpenMenu(null)} />
                  <div className={cn("topbar-dropdown", `topbar-dropdown-${menu.id}`)} role="menu">
                    {menu.items.map((item, index) => item.separator ? (
                      <div key={`separator-${index}`} className="topbar-dropdown-separator" role="separator" />
                    ) : (
                      <button
                        key={item.action}
                        type="button"
                        role="menuitem"
                        onClick={() => item.action && void runMenuAction(item.action)}
                      >
                        <span className="topbar-dropdown-label">{item.label}</span>
                        {item.shortcut && <kbd>{item.shortcut}</kbd>}
                        {item.submenu && <ChevronRight className="topbar-dropdown-arrow" size={14} />}
                      </button>
                    ))}
                  </div>
                </>
              )}
            </div>
          ))}
        </nav>
      </div>

      <div className="indus-topbar-end">
        <button className="indus-route-pill" type="button" title="Manage inference routes" onClick={() => useAppStore.getState().setPage("models")}>
          <Network size={14}/><span>{routeDisplayName(route?.name) ?? "Configure inference"}</span>
        </button>
      </div>

      {/* 标题栏不放面板开关（参考产品标题栏只有菜单 + 窗口控制）：
          右侧面板入口在会话区顶部控制条（SessionChat 的 viewSessionPanel 按钮），
          终端入口在 视图 菜单与 Ctrl+J / Ctrl+`。空出的区域并入标题栏拖动区。 */}
    </header>
  );
}


