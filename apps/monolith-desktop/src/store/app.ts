// Monolith Store — 全局 UI 状态

import { create } from "zustand";
import { getUserConfig } from "../lib/ipc";

export type Page = "welcome" | "session" | "projects" | "artifacts" | "models" | "skills" | "automation" | "integrations" | "settings" | "editor" | "search" | "source-control" | "git" | "mcp";

export type BottomTab = "terminal" | "problems" | "output" | "eventlog";

export type SidebarTab = "sessions" | "agents" | "workspace" | "system";

export type Theme = "dark" | "light" | "system";

export type SessionFilter = "all" | "active" | "archived";

export type TranscriptView = "normal" | "verbose" | "summary";

export type PermissionMode = "ask" | "auto_accept" | "plan" | "auto" | "bypass";

// config.json defaults.permission_mode 的运行时校验表（后端已降级非法值，这里再兜一层）
const PERMISSION_MODES: readonly PermissionMode[] = ["ask", "auto_accept", "plan", "auto", "bypass"];

// permissionMode 是纯会话内状态（无 localStorage 持久化）；此标记记录用户本次
// 会话是否手动切换过，config.json 的默认值只在未切换时补入，绝不覆盖用户选择。
let permissionModeTouched = false;

export type InspectorTab = "files" | "context" | "session" | "diff" | "tasks" | "subagents" | "browser" | "git" | "terminal";

const INSPECTOR_TABS: InspectorTab[] = ["files", "context", "session", "diff", "tasks", "subagents", "browser", "git", "terminal"];

// 全宽管理页（无右栏列位）：setPage 进入时收起底部 Dock；openTab 在这些页上
// 打开文件时需要先回到会话/欢迎页，右栏工作台才有落点。
const MANAGEMENT_PAGES: readonly Page[] = ["projects", "artifacts", "models", "skills", "automation", "integrations", "settings", "search", "source-control", "git", "mcp"];

export type InspectorPanelType = "info" | "review" | "workbench" | "browser";

export const SIDEBAR_MIN_WIDTH = 236;
export const SIDEBAR_MAX_WIDTH = 420;

export function clampSidebarWidth(width: number): number {
  return Math.min(SIDEBAR_MAX_WIDTH, Math.max(SIDEBAR_MIN_WIDTH, Math.round(width)));
}

// 右栏宽度与标签无关（§3.7 参考稿）：所有功能标签共用同一 min/max 与同一持久化宽度，
// 切换标签时面板尺寸完全一致，不再按面板类型互换宽度。
export const INSPECTOR_MIN_WIDTH = 340;
export const INSPECTOR_MAX_WIDTH = 860;
export const INSPECTOR_DEFAULT_WIDTH = 440;

export function clampInspectorWidth(width: number): number {
  return Math.min(INSPECTOR_MAX_WIDTH, Math.max(INSPECTOR_MIN_WIDTH, Math.round(width)));
}

// 兼容保留：历史上按面板类型取默认宽度；现在四类共用同一默认值。
export const INSPECTOR_PANEL_DEFAULTS: Record<InspectorPanelType, number> = {
  info: INSPECTOR_DEFAULT_WIDTH,
  review: INSPECTOR_DEFAULT_WIDTH,
  workbench: INSPECTOR_DEFAULT_WIDTH,
  browser: INSPECTOR_DEFAULT_WIDTH,
};

/** 侧栏模式（daily = 日常对话 / dev = 开发者） */
export type AgentMode = "daily" | "dev";

export interface Toast {
  id: string;
  type: "success" | "error";
  message: string;
}

/** 帮助菜单对话框（2026-08 右下角弹窗整改）：检查更新 / 快捷键总览 / 关于 */
export type HelpDialogKind = "checkUpdates" | "shortcuts" | "about";

// 旧版本存过 "launcher"（已移除的快捷入口页）；一律规整为真实标签，默认打开文件。
const rawStoredInspectorTab = localStorage.getItem("inspector.activeTab");
const storedInspectorTab: InspectorTab = INSPECTOR_TABS.includes(rawStoredInspectorTab as InspectorTab)
  ? (rawStoredInspectorTab as InspectorTab)
  : "files";
// 面板类型仅用于 data-panel-type 等标记；宽度不再按类型区分。
const storedInspectorPanelType = inspectorPanelTypeForTab(storedInspectorTab);
// 单一持久化宽度：优先读统一键，缺省时回退旧的按类型键（升级兼容），最后落到统一默认值。
const storedInspectorWidth = clampInspectorWidth(
  Number(localStorage.getItem("inspector.width")) ||
  Number(localStorage.getItem(`inspector.width.${storedInspectorPanelType}`)) ||
  INSPECTOR_DEFAULT_WIDTH,
);
const storedInspectorWidths: Record<InspectorPanelType, number> = {
  info: storedInspectorWidth,
  review: storedInspectorWidth,
  workbench: storedInspectorWidth,
  browser: storedInspectorWidth,
};

export interface EditorTab {
  id: string;
  path: string;
  name: string;
  isDirty: boolean;
  content: string;
  originalContent: string;
  language: string;
  cursor?: { line: number; column: number };
}

export interface ContextAttachment {
  id: string;
  type: "file" | "folder" | "symbol" | "selection" | "gitdiff" | "terminal" | "image" | "sessionitem";
  label: string;
  path?: string;
  lineRange?: [number, number];
  content?: string;
}

interface AppState {
  currentPage: Page;
  settingsReturnPage: Exclude<Page, "settings">;
  // 打开设置大模态时要定位到的分区 id（一次性请求，设置页挂载后消费并清空）
  settingsSectionRequest: string | null;
  activeSessionId: string | null;
  // 「新建任务」信号：每次点击自增。欢迎页以它为 Composer 的 key，
  // 已在欢迎页时点击也会清空草稿并重新聚焦输入框（可见反馈）。
  newTaskSignal: number;
  sidebarCollapsed: boolean;
  sidebarWidth: number;
  sidebarTab: SidebarTab;
  sessionFilter: SessionFilter;
  inspectorCollapsed: boolean;
  inspectorWidth: number;
  inspectorPanelType: InspectorPanelType;
  inspectorWidths: Record<InspectorPanelType, number>;
  inspectorTab: InspectorTab;
  // 右栏最大化为覆盖层（shell.css .is-maximized）；与折叠态互不影响。
  inspectorMaximized: boolean;
  bottomPanelCollapsed: boolean;
  bottomDockExpanded: boolean;
  bottomDockHeight: number;
  activeBottomTab: BottomTab;
  workspacePath: string | null;
  /** workspacePath 对应的已注册后端 workspace id（register_workspace 成功后由
   * 选文件夹链路回填；换目录 / 清目录时重置为 null，发任务前可按需再解析）。 */
  activeWorkspaceId: string | null;
  theme: Theme;
  transcriptView: TranscriptView;
  permissionMode: PermissionMode;
  toasts: Toast[];
  mobileSidebarOpen: boolean;
  helpDialog: HelpDialogKind | null;

  // Editor
  editorTabs: EditorTab[];
  activeTabId: string | null;

  // Context attachments for Composer
  contextAttachments: ContextAttachment[];

  // Agent mode (daily / dev)
  agentMode: AgentMode;

  // Thinking configuration
  thinkingEnabled: boolean;
  thinkingEffort: "low" | "medium" | "high";
  selectedModelId: string | null;
  /** Composer 协作芯片：null = 关/单模型；非空为所选协作池 id */
  collaborationPoolId: string | null;

  // Command Palette
  commandPaletteOpen: boolean;

  // Diff review
  diffReviewOpen: boolean;
  diffReviewFilePath: string | null;

  // Actions
  setPage: (page: Page) => void;
  setSettingsSectionRequest: (section: string | null) => void;
  setActiveSession: (id: string | null) => void;
  /** 「新建任务」：清空活动会话回欢迎页，并递增信号让 Composer 清稿聚焦 */
  requestNewTask: () => void;
  toggleSidebar: () => void;
  setSidebarWidth: (width: number) => void;
  setSidebarTab: (tab: SidebarTab) => void;
  setSessionFilter: (filter: SessionFilter) => void;
  toggleInspector: () => void;
  setInspectorWidth: (width: number) => void;
  setInspectorTab: (tab: InspectorTab) => void;
  setInspectorMaximized: (maximized: boolean) => void;
  toggleBottomPanel: () => void;
  setBottomDockHeight: (height: number) => void;
  setBottomDockExpanded: (expanded: boolean) => void;
  setActiveBottomTab: (tab: BottomTab) => void;
  setWorkspacePath: (path: string | null) => void;
  setActiveWorkspaceId: (id: string | null) => void;
  setTheme: (theme: Theme) => void;
  setTranscriptView: (view: TranscriptView) => void;
  cycleTranscriptView: () => void;
  setPermissionMode: (mode: PermissionMode) => void;
  /** 把 config.json 的 defaults 补入 store（目前只有 permission_mode）。
   * 参数用结构类型而非 ipc 的 UserConfig，避免 store 静态依赖 ipc 模块。 */
  applyConfigDefaults: (config: { defaults?: { permission_mode?: string | null } | null }) => void;
  notify: (type: Toast["type"], message: string) => void;
  dismissToast: (id: string) => void;
  setMobileSidebarOpen: (open: boolean) => void;
  setHelpDialog: (dialog: HelpDialogKind | null) => void;

  // Editor actions
  openTab: (tab: EditorTab) => void;
  closeTab: (id: string) => void;
  setActiveTab: (id: string | null) => void;
  updateTabContent: (id: string, content: string) => void;
  markTabClean: (id: string) => void;

  // Context attachments
  addAttachment: (att: ContextAttachment) => void;
  removeAttachment: (id: string) => void;
  clearAttachments: () => void;

  // Agent mode
  setAgentMode: (mode: AgentMode) => void;

  // Thinking configuration
  setThinkingEnabled: (enabled: boolean) => void;
  setThinkingEffort: (effort: "low" | "medium" | "high") => void;
  setSelectedModelId: (id: string | null) => void;
  setCollaborationPoolId: (id: string | null) => void;

  // Command palette
  setCommandPaletteOpen: (open: boolean) => void;

  // Diff review
  openDiffReview: (filePath: string) => void;
  closeDiffReview: () => void;
}

export const useAppStore = create<AppState>((set, get) => ({
  currentPage: "welcome",
  settingsReturnPage: "welcome",
  settingsSectionRequest: null,
  activeSessionId: null,
  newTaskSignal: 0,
  sidebarCollapsed: localStorage.getItem("sidebar.collapsed") !== "false",
  sidebarWidth: clampSidebarWidth(Number(localStorage.getItem("sidebar.width")) || 272),
  sidebarTab: (localStorage.getItem("sidebar.activeTab") as SidebarTab) || "sessions",
  sessionFilter: "all",
  // 右侧控制面板默认关闭，仅在用户主动打开后显示。
  inspectorCollapsed: localStorage.getItem("inspector.collapsed") !== "false",
  inspectorPanelType: storedInspectorPanelType,
  inspectorWidths: storedInspectorWidths,
  inspectorWidth: storedInspectorWidth,
  inspectorTab: storedInspectorTab,
  inspectorMaximized: localStorage.getItem("inspector.maximized") === "true",
  bottomPanelCollapsed: localStorage.getItem("bottom.dock.collapsed") === "true",
  // 底部面板默认收起；只有用户明确保留了“展开”状态时才恢复。
  bottomDockExpanded: localStorage.getItem("bottom.dock.collapsed") === "false",
  bottomDockHeight: clampBottomDockHeight(Number(localStorage.getItem("bottom.dock.height")) || Math.round(window.innerHeight * 0.30)),
  activeBottomTab: "terminal",
  workspacePath: localStorage.getItem("monolith.workspacePath") || null,
  // 不持久化：重启后由「选文件夹即注册」链路（components/WorkspacePickerMenu）按需重新解析
  activeWorkspaceId: null,
  theme: (localStorage.getItem("monolith.theme") as Theme) || "light",
  transcriptView: "normal",
  permissionMode: "ask",
  toasts: [],
  mobileSidebarOpen: false,
  helpDialog: null,

  editorTabs: [],
  activeTabId: null,

  contextAttachments: [],

  agentMode: (localStorage.getItem("monolith.agentMode") as AgentMode) || "daily",

  thinkingEnabled: localStorage.getItem("monolith.thinkingEnabled") === "true",
  thinkingEffort: (localStorage.getItem("monolith.thinkingEffort") as "low" | "medium" | "high") || "medium",
  selectedModelId: localStorage.getItem("monolith.selectedModelId") || null,
  collaborationPoolId: localStorage.getItem("monolith.collaborationPoolId") || null,

  commandPaletteOpen: false,

  diffReviewOpen: false,
  diffReviewFilePath: null,

  setPage: (page) => set((state) => {
    // 「会话页」必须有活动会话：无会话时（如命令面板「新建会话」直接
    // setPage("session")）导向欢迎页新任务输入，避免 Workbench 渲染出
    // 空白主区、入口看起来“点击无反应”。
    if (page === "session" && !state.activeSessionId) page = "welcome";
    const managementPage = MANAGEMENT_PAGES.includes(page);
    if (!managementPage) return { currentPage: page };
    localStorage.setItem("bottom.dock.collapsed", "true");
    if (page === "settings") {
      return {
        currentPage: page,
        settingsReturnPage: state.currentPage === "settings" ? state.settingsReturnPage : state.currentPage as Exclude<Page, "settings">,
        bottomPanelCollapsed: true,
        bottomDockExpanded: false,
      };
    }
    return { currentPage: page, bottomPanelCollapsed: true, bottomDockExpanded: false };
  }),
  setSettingsSectionRequest: (section) => set({ settingsSectionRequest: section }),
  setActiveSession: (id) => set({ activeSessionId: id, currentPage: id ? "session" : "welcome" }),
  requestNewTask: () => set((s) => ({ activeSessionId: null, currentPage: "welcome", newTaskSignal: s.newTaskSignal + 1 })),
  toggleSidebar: () => set((s) => {
    const collapsed = !s.sidebarCollapsed;
    localStorage.setItem("sidebar.collapsed", String(collapsed));
    return { sidebarCollapsed: collapsed };
  }),
  setSidebarWidth: (width) => {
    const next = clampSidebarWidth(width);
    localStorage.setItem("sidebar.width", String(next));
    set({ sidebarWidth: next });
  },
  setSidebarTab: (tab) => {
    localStorage.setItem("sidebar.activeTab", tab);
    set({ sidebarTab: tab });
  },
  setSessionFilter: (filter) => set({ sessionFilter: filter }),
  toggleInspector: () => set((s) => {
    const collapsed = !s.inspectorCollapsed;
    localStorage.setItem("inspector.collapsed", String(collapsed));
    if (!collapsed) {
      // 打开即回到上次使用的真实标签（§3.7），不再经过快捷入口占位页。
      // 宽度保持统一持久化值，不随标签/面板类型互换。
      const type = inspectorPanelTypeForTab(s.inspectorTab);
      localStorage.setItem("inspector.panelType", type);
      return { inspectorCollapsed: false, inspectorPanelType: type };
    }
    return { inspectorCollapsed: true };
  }),
  setInspectorWidth: (width) => {
    const next = clampInspectorWidth(width);
    localStorage.setItem("inspector.width", String(next));
    set({
      inspectorWidth: next,
      inspectorWidths: { info: next, review: next, workbench: next, browser: next },
    });
  },
  setInspectorTab: (tab) => {
    // 切换标签只换内容，不换宽度：面板尺寸在所有功能标签间完全一致（§3.7 参考稿）。
    const type = inspectorPanelTypeForTab(tab);
    localStorage.setItem("inspector.activeTab", tab);
    localStorage.setItem("inspector.panelType", type);
    set({ inspectorTab: tab, inspectorPanelType: type, inspectorCollapsed: false });
  },
  setInspectorMaximized: (maximized) => {
    localStorage.setItem("inspector.maximized", String(maximized));
    set({ inspectorMaximized: maximized });
  },
  toggleBottomPanel: () => set((s) => {
    const expanded = !s.bottomDockExpanded;
    localStorage.setItem("bottom.dock.collapsed", String(!expanded));
    return { bottomPanelCollapsed: !expanded, bottomDockExpanded: expanded };
  }),
  setBottomDockHeight: (height) => {
    const next = clampBottomDockHeight(height);
    localStorage.setItem("bottom.dock.height", String(next));
    set({ bottomDockHeight: next });
  },
  setBottomDockExpanded: (expanded) => {
    localStorage.setItem("bottom.dock.collapsed", String(!expanded));
    set({ bottomPanelCollapsed: !expanded, bottomDockExpanded: expanded });
  },
  setActiveBottomTab: (tab) => set({ activeBottomTab: tab, bottomPanelCollapsed: false, bottomDockExpanded: true }),
  setWorkspacePath: (path) => {
    if (path) {
      localStorage.setItem("monolith.workspacePath", path);
      recordRecentFolder(path);
    } else {
      localStorage.removeItem("monolith.workspacePath");
    }
    // 换目录 / 清目录即失效旧的注册 id；注册链路（adoptWorkspacePath）成功后回填
    set({ workspacePath: path, activeWorkspaceId: null });
  },
  setActiveWorkspaceId: (id) => set({ activeWorkspaceId: id }),
  setTheme: (theme) => {
    localStorage.setItem("monolith.theme", theme);
    applyTheme(theme);
    set({ theme });
  },
  setTranscriptView: (view) => set({ transcriptView: view }),
  cycleTranscriptView: () => set((s) => {
    const order: TranscriptView[] = ["normal", "verbose", "summary"];
    const idx = order.indexOf(s.transcriptView);
    return { transcriptView: order[(idx + 1) % order.length] };
  }),
  setPermissionMode: (mode) => {
    // 用户显式选择：之后 config 默认不再覆盖（会话内切换不回写 config.json）
    permissionModeTouched = true;
    set({ permissionMode: "ask" });
  },
  applyConfigDefaults: (config) => {
    const mode = config?.defaults?.permission_mode;
    if (permissionModeTouched || typeof mode !== "string") return;
    if ((PERMISSION_MODES as readonly string[]).includes(mode)) {
      set({ permissionMode: "ask" });
    }
  },
  notify: (type, message) => {
    const id = crypto.randomUUID();
    // 顶部居中横幅（右下角弹窗整改）：同屏最多 2 条，新条目挤掉最旧的；
    // 被挤掉条目的定时器稍后空转 dismiss，无副作用。8s 自动消失。
    set((s) => ({ toasts: [...s.toasts, { id, type, message }].slice(-2) }));
    setTimeout(() => get().dismissToast(id), 8000);
  },
  dismissToast: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),
  setMobileSidebarOpen: (open) => set({ mobileSidebarOpen: open }),
  setHelpDialog: (dialog) => set({ helpDialog: dialog }),

  openTab: (tab) =>
    set((s) => {
      // 打开文件不再把中心区切到 editor 页：中心区保持当前会话/欢迎页，文件在
      // 右栏 files 标签的 Monaco 工作台内呈现。调用方已把右栏切到 files/diff
      //（工具行路径点击、diff 跳转）的保持其语义，其余入口统一落到 files。
      // 用户显式停留在中心区编辑器页时不动右栏（文件已在中心工作台可见）。
      const patch: Partial<AppState> = {};
      if (s.currentPage !== "editor") {
        const inspectorTab: InspectorTab = s.inspectorTab === "files" || s.inspectorTab === "diff" ? s.inspectorTab : "files";
        const panelType = inspectorPanelTypeForTab(inspectorTab);
        localStorage.setItem("inspector.activeTab", inspectorTab);
        localStorage.setItem("inspector.panelType", panelType);
        patch.inspectorTab = inspectorTab;
        patch.inspectorPanelType = panelType;
        patch.inspectorCollapsed = false;
        // 全宽管理页没有右栏列位：回到会话/欢迎页（中心区始终是对话区），
        // 右栏工作台随之可见；绝不落到 "editor" 页。
        if (MANAGEMENT_PAGES.includes(s.currentPage)) {
          patch.currentPage = s.activeSessionId ? "session" : "welcome";
        }
      }
      const existing = s.editorTabs.find((t) => t.path === tab.path);
      if (existing) {
        return {
          ...patch,
          editorTabs: s.editorTabs.map((item) => item.id === existing.id ? { ...item, cursor: tab.cursor ?? item.cursor } : item),
          activeTabId: existing.id,
        };
      }
      return { ...patch, editorTabs: [...s.editorTabs, tab], activeTabId: tab.id };
    }),
  closeTab: (id) =>
    set((s) => {
      const idx = s.editorTabs.findIndex((t) => t.id === id);
      const newTabs = s.editorTabs.filter((t) => t.id !== id);
      const newActive =
        s.activeTabId === id
          ? newTabs[Math.min(idx, newTabs.length - 1)]?.id ?? null
          : s.activeTabId;
      return { editorTabs: newTabs, activeTabId: newActive };
    }),
  setActiveTab: (id) => set({ activeTabId: id }),
  updateTabContent: (id, content) =>
    set((s) => ({
      editorTabs: s.editorTabs.map((t) =>
        t.id === id ? { ...t, content, isDirty: content !== t.originalContent } : t,
      ),
    })),
  markTabClean: (id) =>
    set((s) => ({
      editorTabs: s.editorTabs.map((t) =>
        t.id === id ? { ...t, isDirty: false, originalContent: t.content } : t,
      ),
    })),

  addAttachment: (att) =>
    set((s) => ({
      contextAttachments: [...s.contextAttachments.filter((a) => a.id !== att.id), att],
    })),
  removeAttachment: (id) =>
    set((s) => ({ contextAttachments: s.contextAttachments.filter((a) => a.id !== id) })),
  clearAttachments: () => set({ contextAttachments: [] }),

  setAgentMode: (mode) => {
    localStorage.setItem("monolith.agentMode", mode);
    // Chat/Code 隔离（精修方案 §2.2）：切换模式即清空当前会话并回该模式的
    // 欢迎页，避免把另一模式的时间线带过来。
    set({ agentMode: mode, activeSessionId: null, currentPage: "welcome" });
  },

  setThinkingEnabled: (enabled) => {
    localStorage.setItem("monolith.thinkingEnabled", String(enabled));
    set({ thinkingEnabled: enabled });
  },
  setThinkingEffort: (effort) => {
    localStorage.setItem("monolith.thinkingEffort", effort);
    set({ thinkingEffort: effort });
  },
  setSelectedModelId: (id) => {
    if (id) localStorage.setItem("monolith.selectedModelId", id);
    else localStorage.removeItem("monolith.selectedModelId");
    set({ selectedModelId: id });
  },
  setCollaborationPoolId: (id) => {
    if (id) localStorage.setItem("monolith.collaborationPoolId", id);
    else localStorage.removeItem("monolith.collaborationPoolId");
    set({ collaborationPoolId: id });
  },

  setCommandPaletteOpen: (open) => set({ commandPaletteOpen: open }),

  openDiffReview: (filePath) => set({ diffReviewOpen: true, diffReviewFilePath: filePath }),
  closeDiffReview: () => set({ diffReviewOpen: false, diffReviewFilePath: null }),
}));

// ── 主题应用 ──────────────────────────────────────────
function applyTheme(theme: Theme) {
  const root = document.documentElement;
  const isDark =
    theme === "dark" ||
    (theme === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  root.classList.toggle("dark", isDark);
}

function inspectorPanelTypeForTab(tab: InspectorTab): InspectorPanelType {
  if (tab === "files") return "workbench";
  if (tab === "diff") return "review";
  if (tab === "browser") return "browser";
  return "info";
}

function clampBottomDockHeight(height: number): number {
  return Math.min(Math.max(120, Math.round(height)), Math.max(120, Math.round(window.innerHeight * 0.5)));
}

// ── 最近文件夹（参考稿「添加文件夹」菜单的 Recents 分区）─────────────
// 只记录用户真实选择过的目录（setWorkspacePath 时写入），与后端 workspaces
// （有会话归属才会出现）互补；路径按 Windows 习惯大小写不敏感去重，保留原始拼写。
const RECENT_FOLDERS_KEY = "monolith.recentFolders";
const RECENT_FOLDERS_LIMIT = 8;

export interface RecentFolder {
  path: string;
  last_used_ms: number;
}

function normalizeFolderKey(path: string): string {
  return path.replace(/[\\/]+$/, "").toLowerCase();
}

export function listRecentFolders(): RecentFolder[] {
  try {
    const parsed = JSON.parse(localStorage.getItem(RECENT_FOLDERS_KEY) || "[]") as RecentFolder[];
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((entry) => typeof entry?.path === "string" && entry.path.trim().length > 0);
  } catch {
    return [];
  }
}

export function recordRecentFolder(path: string): void {
  const trimmed = path.trim();
  if (!trimmed) return;
  const key = normalizeFolderKey(trimmed);
  const next: RecentFolder[] = [
    { path: trimmed, last_used_ms: Date.now() },
    ...listRecentFolders().filter((entry) => normalizeFolderKey(entry.path) !== key),
  ].slice(0, RECENT_FOLDERS_LIMIT);
  try {
    localStorage.setItem(RECENT_FOLDERS_KEY, JSON.stringify(next));
  } catch {
    /* 存储满等异常忽略：Recents 是便利功能，不阻塞选目录 */
  }
}

// 初始化主题
applyTheme((localStorage.getItem("monolith.theme") as Theme) || "light");

// ── config.json 默认值接入（docs/用户配置文件.md §五）───────────────────
// permissionMode 无持久化，每次启动都是内置默认 "ask"；这里在应用启动时
// 异步读一次用户配置补默认。静态引入 ipc，避免 Vite 对混合 static/dynamic import 硬失败。
// 非 Tauri 预览或读取失败时静默沿用内置默认。
if ("__TAURI_INTERNALS__" in window) {
  void getUserConfig()
    .then((snapshot) => useAppStore.getState().applyConfigDefaults(snapshot.config))
    .catch(() => { /* 配置不可用（后端未就绪/文件损坏）时保持 "ask" */ });
}
