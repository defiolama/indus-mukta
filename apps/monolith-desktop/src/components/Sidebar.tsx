// Sidebar — 左侧边栏（悬浮卡片式）
// 结构：
// ┌─ brand-row：纸飞机 logo + Monolith 品牌
// ├─ New Chat 主按钮
// ├─ sidebar-scroll：会话区（搜索 + 筛选 + 分组列表）
// ├─ 分组导航（Models/Workspace/System）
// └─ sidebar-foot：底部用户区（头像 + 用户菜单 + 默认模型名）

import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import {
  listSessions,
  listWorkspaces,
  createSession,
  renameSession,
  togglePinnedSession,
  archiveSession,
  deleteSession,
  removeWorkspace,
  type Session,
} from "../lib/ipc";
import { useAppStore } from "../store/app";
import { cn, formatRelativeTime } from "../lib/utils";
import {
  Plus,
  Search,
  X,
  Pin,
  Archive,
  Trash2,
  Settings,
  ChevronDown,
  ChevronRight,
  Check,
  Copy,
  MoreHorizontal,
  Sun,
  Moon,
  Monitor,
  Languages,
  PencilLine,
  ChevronsUpDown,
  Folder,
  FolderOpen,
  FolderPlus,
  FolderKanban,
  FolderX,
  ListFilter,
  Boxes,
  Workflow,
  SlidersHorizontal,
  LogOut,
} from "lucide-react";
import { useState, useRef, useEffect, useMemo } from "react";
import { ModeTab } from "./sidebar/ModeTab";
import { MosaicSpinner } from "./MosaicSpinner";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuTrigger,
} from "./ui/context-menu";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "./ui/dropdown-menu";
import { Avatar, AvatarFallback } from "./ui/avatar";
import { useLocale, useLocaleStore } from "../lib/i18n";
import { WorkspacePickerMenu } from "./WorkspacePickerMenu";
// 契约模块（精修 §7 全局运行集，由并行代理落地）：仅订阅 runningTurns 做运行判定
import { useTasksStore } from "../store/tasks";

// ── 会话行状态记号 ──────────────────────────────────
// 运行判定（精修 §9）：不再读 sessions.status（创建后恒为 'active'、全库无
// UPDATE，会让动画全员常亮），改由全局运行集 store/tasks.runningTurns 驱动
// （turn_started 加入，turn_completed / turn_failed 移除）。
// - 运行中 → 12px 马赛克旋转圈（MosaicSpinner，prefers-reduced-motion 时静止）；
// - 其余（完成/空闲/失败/归档等）→ 6px 灰点。
// 旧的 status 判定集与点位表暂留（并行改动期间不移除既有标识符）。
const RUNNING_STATUSES = new Set(["running", "active"]);

const SPINNER_DOT_OPACITIES = [1, 0.85, 0.7, 0.55, 0.4, 0.3, 0.22, 0.15];

// 防御式判定：store/tasks 为契约模块（runningTurns: Record<sessionId, …>）；
// 实现为 Map 或模块尚未就绪时，都安全降级为「无运行」。
function isSessionRunning(runningTurns: unknown, sessionId: string): boolean {
  if (!runningTurns) return false;
  if (runningTurns instanceof Map) return runningTurns.has(sessionId);
  if (typeof runningTurns === "object") {
    return Boolean((runningTurns as Record<string, unknown>)[sessionId]);
  }
  return false;
}

function useSessionRunning(sessionId: string): boolean {
  const runningTurns = useTasksStore((state) => state?.runningTurns);
  return isSessionRunning(runningTurns, sessionId);
}

function StatusDot({ running, isArchived }: { running: boolean; isArchived: boolean }) {
  // 固定 14px 尺寸槽（与组头文件夹图标同宽）：不同记号下标题起点对齐
  return (
    <span className="session-status" aria-hidden="true">
      {running && !isArchived ? (
        <MosaicSpinner size={12} className="session-status-running" />
      ) : (
        <span className="session-status-dot" />
      )}
    </span>
  );
}

// ── 头像渐变背景 ────────────────────────────────────
function avatarGradient(name: string): string {
  const gradients = [
    "linear-gradient(145deg, #7c3aed, #3b0764)",
    "linear-gradient(145deg, #2563eb, #172554)",
    "linear-gradient(145deg, #db2777, #701a75)",
    "linear-gradient(145deg, #ea580c, #7c2d12)",
    "linear-gradient(145deg, #059669, #064e3b)",
    "linear-gradient(145deg, #0891b2, #164e63)",
  ];
  const hash = name.split("").reduce((a, c) => a + c.charCodeAt(0), 0);
  return gradients[hash % gradients.length];
}

export function Sidebar() {
  const { locale, t } = useLocale();
  const sidebarWidth = useAppStore((state) => state.sidebarWidth);

  return (
    <nav
      aria-label={t("sidebar")}
      className="sidebar"
      data-locale={locale}
      style={{ "--sidebar-width": `${sidebarWidth}px` } as React.CSSProperties}
    >
      {/* 顶部固定：品牌 + Chat/Code 切换（切换不改变品牌与标题槽纵向位置） */}
      <div className="sidebar-fixed-head"> 
        <div className="sidebar-mode-row">
          <ModeTab />
        </div>
      </div>

      {/* 中间滚动：New task + 一级入口（Chat/Code 两模式一致）+ 项目库（Repositories） */}
      <div className="sidebar-scroll">
        <NewTaskEntry />
        <SessionsSection />
      </div>

      {/* 底部固定：用户入口 */}
      <SidebarUser />
    </nav>
  );
}

function NewTaskEntry() {
  const requestNewTask = useAppStore((state) => state.requestNewTask);
  const { t } = useLocale();

  return (
    <button type="button" className="sidebar-new-task" onClick={requestNewTask}>
      <span className="sidebar-new-task-icon" aria-hidden="true"><Plus size={16} /></span>
      <span>{t("newTask")}</span>
    </button>
  );
}

// ── 品牌区：标题文字 ────────────────────────
function BrandRow() {
  return (
    <span className="brand-word">IndusMukta</span>
  );
}

// ── 会话区 ────────────────────────────────────────
function SessionsSection() {
  const [search, setSearch] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const [grouping, setGrouping] = useState<"project" | "list">(
    () => (localStorage.getItem("sidebar.grouping") as "project" | "list") || "project",
  );
  const [sortMode, setSortMode] = useState<"priority" | "recent" | "manual">(
    () => (localStorage.getItem("sidebar.sort") as "priority" | "recent" | "manual") || "priority",
  );
  const [recentCollapsed, setRecentCollapsed] = useState(() => localStorage.getItem("sidebar.recent.collapsed") === "true");
  // 已归档分组默认折叠，展开状态持久化；「还原」入口在行右键菜单
  const [archivedCollapsed, setArchivedCollapsed] = useState(() => localStorage.getItem("sidebar.archived.collapsed") !== "false");
  // 「未归类」组（workspace_id 为 null 的历史会话）默认折叠，不再作为常规主分组
  const [unassignedCollapsed, setUnassignedCollapsed] = useState(() => localStorage.getItem("sidebar.unassigned.collapsed") !== "false");
  const { activeSessionId, agentMode, currentPage, setActiveSession, setPage, setSettingsSectionRequest, setWorkspacePath } = useAppStore();
  const queryClient = useQueryClient();
  const [collapsedGroups, setCollapsedGroups] = useState<Set<string>>(
    () => new Set(JSON.parse(localStorage.getItem("sidebar.collapsedProjects") || "[]")),
  );
  const searchRef = useRef<HTMLInputElement>(null);
  const { t, locale } = useLocale();
  // 动态语言包异步加载完成后 revision 自增：分组 memo 需要感知以刷新组名文案
  const localeRevision = useLocaleStore((state) => state.revision);

  const { data: sessions = [] } = useQuery({
    queryKey: ["sessions"],
    queryFn: () => listSessions(500, 0),
  });

  // 会话树一级节点数据（精修 §3.2.2/§3.2.6）：以后端 workspaces 为真相源，空
  // 文件夹也进树；打开/注册新文件夹（activeWorkspaceId 回填）后立即刷新列表。
  const { data: workspaces = [] } = useQuery({
    queryKey: ["workspaces"],
    queryFn: listWorkspaces,
  });
  const activeWorkspaceId = useAppStore((state) => state.activeWorkspaceId);
  useEffect(() => {
    void queryClient.invalidateQueries({ queryKey: ["workspaces"] });
  }, [activeWorkspaceId, queryClient]);

  // P2：运行中会话集合（store/tasks 契约模块，防御式读取）——组头旋转圈数据源
  const runningTurns = useTasksStore((state) => state?.runningTurns);

  // 打开搜索框：项目库区折叠时输入框不渲染，必须先展开再聚焦
  //（闭包只引用稳定的 setState 与 localStorage，供下方 [] 依赖的快捷键 effect 复用是安全的）
  const openSearch = () => {
    localStorage.setItem("sidebar.recent.collapsed", "false");
    setRecentCollapsed(false);
    setSearchOpen(true);
    requestAnimationFrame(() => searchRef.current?.focus());
  };

  // Ctrl+F 聚焦搜索
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "f" && !e.shiftKey) {
        e.preventDefault();
        openSearch();
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  // ── 会话树（精修 §3.2.5）────────────────────────────
  // 「按项目」：一级 = workspace 节点（来自 listWorkspaces，空文件夹也显示、
  // 按最近使用排序），二级 = 该 workspace 下当前模式的会话；workspace_id 为
  // null 的历史会话进默认折叠的「未归类」组。「在一个列表中」保持平铺。
  type SessionGroup = {
    key: string;
    kind: "recent" | "workspace";
    name: string;
    rootPath: string | null;
    items: Session[];
  };
  // 过滤 + 分组集中 useMemo：会话数百条时避免每次渲染（悬停、输入、无关
  // store 更新、添加工作区引发的重渲染风暴）都重复 filter/sort/建组。
  // t 是模块级稳定函数，语言相关性由 locale 依赖表达。
  const { filtered, archivedSessions, unassignedSessions, groupEntries, visibleGroups } = useMemo(() => {
    // 过滤（Chat/Code 隔离：只显示当前模式的会话，历史无 mode 数据按 daily 处理）
    const matchesSearch = (s: Session) => {
      if (!search) return true;
      const q = search.toLowerCase();
      return s.title.toLowerCase().includes(q) || (s.preview?.toLowerCase().includes(q) ?? false);
    };
    const inMode = (s: Session) => (s.mode ?? "daily") === agentMode;
    const filtered = sessions.filter((s) => !s.is_archived && inMode(s) && matchesSearch(s));
    // 已归档会话不混入常规分组，在列表尾部单独折叠区展示（否则归档后前端无入口还原）
    const archivedSessions = sessions.filter((s) => s.is_archived && inMode(s) && matchesSearch(s));

    const compareSessions = (a: Session, b: Session) => {
      if (sortMode === "manual") return 0;
      if (sortMode === "priority" && a.is_pinned !== b.is_pinned) return a.is_pinned ? -1 : 1;
      return b.recency_at_ms - a.recency_at_ms;
    };

    const unassignedSessions: Session[] = [];
    const groupEntries: SessionGroup[] = [];
    if (grouping === "list") {
      if (filtered.length > 0) {
        groupEntries.push({ key: "recent", kind: "recent", name: t("recent"), rootPath: null, items: [...filtered] });
      }
    } else {
      const byWorkspace = new Map<string, Session[]>();
      for (const s of filtered) {
        if (!s.workspace_id) {
          unassignedSessions.push(s);
          continue;
        }
        const bucket = byWorkspace.get(s.workspace_id);
        if (bucket) bucket.push(s);
        else byWorkspace.set(s.workspace_id, [s]);
      }
      // 组名优先级：workspaces.name（Home 工作区固定名「Home」，避免显示成
      // 用户名目录）→ root_path 末段（真实文件夹名）→「工作区 + 短 ID」兜底。
      const knownWorkspaceIds = new Set<string>();
      for (const workspace of [...workspaces].sort((a, b) => b.last_used_at_ms - a.last_used_at_ms)) {
        knownWorkspaceIds.add(workspace.id);
        groupEntries.push({
          key: workspace.id,
          kind: "workspace",
          name: workspace.name || (workspaceBasename(workspace.root_path) ?? `${t("workspace")} ${workspace.id.slice(0, 8)}`),
          rootPath: workspace.root_path,
          items: byWorkspace.get(workspace.id) ?? [],
        });
      }
      // 会话带 workspace_id 但 listWorkspaces 尚未返回（刚注册等竞态）：仍按
      // 工作区节点渲染，不丢会话；组名沿用同一优先级（数据来自 LEFT JOIN 字段）。
      for (const [workspaceId, items] of byWorkspace) {
        if (knownWorkspaceIds.has(workspaceId)) continue;
        const workspaceName = items.find((s) => s.workspace_name)?.workspace_name ?? null;
        const rootPath = items.find((s) => s.workspace_root_path)?.workspace_root_path ?? null;
        groupEntries.push({
          key: workspaceId,
          kind: "workspace",
          name: workspaceName ?? workspaceBasename(rootPath) ?? `${t("workspace")} ${workspaceId.slice(0, 8)}`,
          rootPath,
          items,
        });
      }
    }
    if (sortMode !== "manual") {
      for (const group of groupEntries) group.items.sort(compareSessions);
      unassignedSessions.sort(compareSessions);
    }
    // 搜索时隐藏无命中的空节点（不搜索时空文件夹保留在树上）
    const visibleGroups = search ? groupEntries.filter((group) => group.items.length > 0) : groupEntries;
    return { filtered, archivedSessions, unassignedSessions, groupEntries, visibleGroups };
  }, [sessions, workspaces, search, sortMode, grouping, agentMode, locale, localeRevision]);

  const createChatMutation = useMutation({
    // P1：新任务必须归属文件夹——从工作区节点的「+」创建，带上该节点的 workspace_id
    mutationFn: (workspaceId: string) => createSession({ title: t("newChat"), mode: agentMode, workspace_id: workspaceId }),
    onSuccess: (session) => {
      queryClient.invalidateQueries({ queryKey: ["sessions"] });
      setActiveSession(session.id);
    },
  });

  // 分组右键「全部归档」：目标集合取自未按模式过滤的全量 sessions（跨
  // Chat/Code 归档整个工作区分组，见调用处），逐个复用单会话归档命令
  //（无批量后端）；中途失败也在 onSettled 刷新列表，已归档部分立即进入
  // 「已归档」区可还原。
  const archiveGroupMutation = useMutation({
    mutationFn: async (targets: Session[]) => {
      for (const session of targets) await archiveSession(session.id, true);
      return targets;
    },
    onSuccess: (targets) => {
      // 当前会话被归档 → 清空活动会话回欢迎页（与单行归档语义一致）
      const { activeSessionId: activeId, setActiveSession: setActive } = useAppStore.getState();
      if (activeId && targets.some((session) => session.id === activeId)) setActive(null);
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: ["sessions"] }),
  });

  // 分组右键「从侧栏移除」：删除工作区分组本身；其下会话解绑为「独立会话」
  //（后端 remove_workspace 不删会话数据）。
  const removeWorkspaceMutation = useMutation({
    mutationFn: (workspaceId: string) => removeWorkspace(workspaceId),
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: ["sessions"] });
      queryClient.invalidateQueries({ queryKey: ["workspaces"] });
    },
  });

  // 打开/选择文件夹改由共享的 WorkspacePickerMenu 承担（选完注册 workspace +
  // 落回欢迎页组任务，见 components/WorkspacePickerMenu 的 adoptWorkspacePath）。

  // 自定义：打开设置大模态并定位到「自定义」分组（首项为技能）
  const openCustomize = () => {
    setSettingsSectionRequest("skills");
    setPage("settings");
  };

  const updateGrouping = (value: "project" | "list") => {
    localStorage.setItem("sidebar.grouping", value);
    setGrouping(value);
  };

  const updateSortMode = (value: "priority" | "recent" | "manual") => {
    localStorage.setItem("sidebar.sort", value);
    setSortMode(value);
  };

  const toggleRecent = () => {
    const next = !recentCollapsed;
    localStorage.setItem("sidebar.recent.collapsed", String(next));
    setRecentCollapsed(next);
  };

  const toggleArchived = () => {
    const next = !archivedCollapsed;
    localStorage.setItem("sidebar.archived.collapsed", String(next));
    setArchivedCollapsed(next);
  };

  const toggleUnassigned = () => {
    const next = !unassignedCollapsed;
    localStorage.setItem("sidebar.unassigned.collapsed", String(next));
    setUnassignedCollapsed(next);
  };

  const toggleGroup = (key: string) => {
    setCollapsedGroups((prev) => {
      const next = new Set(prev);
      next.has(key) ? next.delete(key) : next.add(key);
      localStorage.setItem("sidebar.collapsedProjects", JSON.stringify([...next]));
      return next;
    });
  };

  // 参考图整理菜单的「全部折叠」：把当前全部分组一次性收起（真实分组 key，持久化同 toggleGroup）。
  const collapseAllGroups = () => {
    setCollapsedGroups((prev) => {
      const next = new Set(prev);
      for (const group of groupEntries) next.add(group.key);
      localStorage.setItem("sidebar.collapsedProjects", JSON.stringify([...next]));
      return next;
    });
    // 「未归类」组是独立折叠态，一并收起
    localStorage.setItem("sidebar.unassigned.collapsed", "true");
    setUnassignedCollapsed(true);
  };

  const isDev = agentMode === "dev";
  const hasSessions = sessions.some((s) => !s.is_archived);

  return (
    <>
      <div className="sidebar-feature-list">
        {/* Chat 模式：项目 / 产物 / 自动化；Code 模式不显示这三项 */}
        {!isDev && <>
          <div className={cn("sidebar-feature-entry", currentPage === "projects" && "is-active")}>
            <button type="button" className="sidebar-feature-main" onClick={() => setPage("projects")}>
              <FolderKanban size={16} aria-hidden="true" />
              <span>{t("projects")}</span>
            </button>
            <div className="sidebar-feature-actions">
              <SidebarOrganizerMenu grouping={grouping} sortMode={sortMode} onGroupingChange={updateGrouping} onSortChange={updateSortMode} />
              <WorkspacePickerMenu
                onPicked={() => setPage("welcome")}
                trigger={
                  <button type="button" className="sidebar-section-action" title={t("openFolder")} aria-label={t("openFolder")}>
                    <FolderOpen size={16} />
                  </button>
                }
              />
            </div>
          </div>


        </>}

        {/* 两模式共有：自定义（打开设置大模态的「自定义」分组） */}
        <div className="sidebar-feature-entry">
          <button type="button" className="sidebar-feature-main" onClick={openCustomize}>
            <SlidersHorizontal size={16} aria-hidden="true" />
            <span>{t("customize")}</span>
          </button>
        </div>
      </div>

      {/* 分区标题（参考图）：「项目库/Repositories ▾」两模式常驻——Code 模式
          无会话时同样渲染（此前被 .sidebar-code-empty 空态整体替换，导致 Code
          模式没有项目库区）；可点击折叠整区；右侧固定两个 hover 显现的小按钮：
          ①筛选/整理（复用整理菜单）②添加文件夹（复用最近工作区 + 打开文件夹）。 */}
      <div className="sidebar-section-title sidebar-section-title-recent">
        <button type="button" className="sidebar-section-heading" onClick={toggleRecent} aria-expanded={!recentCollapsed}>
          <span>{t("repositories")}</span>
          {recentCollapsed ? <ChevronRight size={13} aria-hidden="true" /> : <ChevronDown size={13} aria-hidden="true" />}
        </button>
        <div className="sidebar-section-actions">
          {/* 搜索原本只有 Ctrl+F 隐藏入口，这里补一个可见按钮提升可发现性 */}
          <button type="button" className="sidebar-section-action" title={`${t("search")} (Ctrl+F)`} aria-label={`${t("search")} (Ctrl+F)`} onClick={openSearch}>
            <Search size={15} />
          </button>
          <SidebarOrganizerMenu trigger="filter" grouping={grouping} sortMode={sortMode} onGroupingChange={updateGrouping} onSortChange={updateSortMode} onCollapseAll={collapseAllGroups} />
          <WorkspacePickerMenu
            onPicked={() => setPage("welcome")}
            trigger={
              <button type="button" className="sidebar-section-action" title={t("newProject")} aria-label={t("newProject")}>
                <FolderPlus size={15} />
              </button>
            }
          />
        </div>
      </div>

      {!recentCollapsed && <>
        {/* Ctrl+F 仍可按需打开搜索框。 */}
        {searchOpen && <div className="side-search">
          <Search size={14} />
          <input
            ref={searchRef}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            onKeyDown={(e) => {
              // Escape：有内容先清空（保持焦点便于重新输入），已空则收起搜索框
              if (e.key === "Escape") {
                e.preventDefault();
                if (search) setSearch("");
                else setSearchOpen(false);
              }
            }}
            placeholder={t("searchSessions")}
          />
          {search && <button type="button" onClick={() => setSearch("")} aria-label={t("clearSearch")} title={t("clearSearch")}><X size={12} /></button>}
          <button type="button" onClick={() => { setSearch(""); setSearchOpen(false); }} aria-label={t("close")} title={t("close")}><X size={12} /></button>
        </div>}

        {/* 空态 = 标题行下方一行弱色占位（普通行，不再 flex:1 居中）：
            Code 模式保留原「你开始的会话会显示在这里」文案；搜索无结果时仍用「暂无会话」
            （搜索仅命中归档会话时不显示，避免与下方归档区结果矛盾）。
            有 workspace 节点（空文件夹也算树内容）时不显示占位。 */}
        {filtered.length === 0 && visibleGroups.length === 0 && (!search || archivedSessions.length === 0) && (
          <div className="sidebar-empty-label">
            {isDev && !hasSessions ? t("sessionsShowUpHere") : t("noChats")}
          </div>
        )}
        <div className="session-list">
          {visibleGroups.map((group) => {
            // 搜索时强制展开：折叠的分组会把命中的结果藏起来
            const collapsed = collapsedGroups.has(group.key) && !search;
            const isWorkspaceGroup = group.kind === "workspace";
            // 组头运行指示与行内一致：该组任一会话在全局运行集中即转圈（P2，
            // 不再读恒为 active 的 sessions.status）
            const hasRunning = group.items.some((s) => isSessionRunning(runningTurns, s.id));

            // 分组标题为可点击折叠的按钮（文件夹图标 + basename；折叠箭头与计数徽标已按需求移除）；
            // 工作区分组再包一层右键菜单（asChild 只透传事件，不改变按钮/aria-expanded 行为）。
            // 图标放进与会话行同款 .session-status 记号槽：文件夹图标与行内灰点/旋转圈
            // 同列、文件夹名与会话标题同列；组内有运行会话时旋转圈原位替换文件夹图标，
            // 任何状态下都不挤动名称起点。
            const groupTitle = (
              <button
                type="button"
                className="session-group-title"
                onClick={() => toggleGroup(group.key)}
                aria-expanded={!collapsed}
                title={group.rootPath ?? undefined}
              >
                {isWorkspaceGroup && (
                  <span className="session-status" aria-hidden="true">
                    {hasRunning
                      ? <MosaicSpinner size={12} className="session-group-spinner" />
                      : collapsed
                        ? <Folder size={14} className="session-group-folder" />
                        : <FolderOpen size={14} className="session-group-folder" />}
                  </span>
                )}
                {!isWorkspaceGroup && hasRunning && <MosaicSpinner size={10} className="session-group-spinner" />}
                <span>{group.name}</span>
              </button>
            );

            return (
              <div key={group.key} className="session-group">
                {grouping === "project" && (
                  <div className="session-group-head">
                    {isWorkspaceGroup ? (
                      <ContextMenu>
                        <ContextMenuTrigger asChild>{groupTitle}</ContextMenuTrigger>
                        <ContextMenuContent className="w-52">
                          <ContextMenuItem
                            disabled={archiveGroupMutation.isPending}
                            onSelect={() => {
                              if (window.confirm(t("confirmArchiveAllInGroup", { name: group.name }))) {
                                // 「全部归档」= 整个工作区分组：items 只含当前模式
                                //（Chat/Code）过滤后的会话，这里改从全量 sessions 取
                                // 该工作区下所有未归档会话，另一模式的一并归档。
                                archiveGroupMutation.mutate(
                                  sessions.filter((s) => s.workspace_id === group.key && !s.is_archived),
                                );
                              }
                            }}
                          >
                            <Archive className="size-4" /> {t("archiveAllInGroup")}
                          </ContextMenuItem>
                          <ContextMenuItem
                            disabled={removeWorkspaceMutation.isPending}
                            onSelect={() => {
                              if (window.confirm(t("confirmRemoveFromSidebar", { name: group.name }))) {
                                removeWorkspaceMutation.mutate(group.key);
                              }
                            }}
                          >
                            <FolderX className="size-4" /> {t("removeFromSidebar")}
                          </ContextMenuItem>
                        </ContextMenuContent>
                      </ContextMenu>
                    ) : groupTitle}
                    <div className="session-group-actions">
                      <SidebarOrganizerMenu grouping={grouping} sortMode={sortMode} onGroupingChange={updateGrouping} onSortChange={updateSortMode} />
                      {/* 「+」仅在该文件夹节点下建任务（P1：新会话必须归属 workspace） */}
                      {isWorkspaceGroup && (
                        <button type="button" className="sidebar-section-action" title={t("newTask")} aria-label={t("newTask")} onClick={() => createChatMutation.mutate(group.key)} disabled={createChatMutation.isPending}>
                          <Plus size={15} />
                        </button>
                      )}
                    </div>
                  </div>
                )}
                {(!collapsed || grouping === "list") && <div className={cn("session-list", grouping === "project" && "session-group-items")}>
                  {group.items.map((s) => <SessionRow key={s.id} session={s} active={s.id === activeSessionId} onClick={() => setActiveSession(s.id)} />)}
                </div>}
              </div>
            );
          })}
        </div>

        {/* 未归类（workspace_id 为 null 的历史会话）：默认折叠的兜底组，不再
            作为常规主分组；搜索时强制展开。不提供「+」——新会话必须归属文件夹。 */}
        {grouping === "project" && unassignedSessions.length > 0 && (
          <div className="session-group session-group-unassigned">
            <div className="session-group-head">
              <button
                type="button"
                className="session-group-title"
                onClick={toggleUnassigned}
                aria-expanded={!unassignedCollapsed || Boolean(search)}
              >
                <span>{t("standalone")}</span>
              </button>
            </div>
            {(!unassignedCollapsed || Boolean(search)) && (
              <div className="session-list session-group-items">
                {unassignedSessions.map((s) => <SessionRow key={s.id} session={s} active={s.id === activeSessionId} onClick={() => setActiveSession(s.id)} />)}
              </div>
            )}
          </div>
        )}

        {/* 已归档：列表尾部独立折叠区（搜索时强制展开）。之前归档会话被整体过滤、
            右键菜单的「恢复」永远不可达；这里补上唯一的还原入口。 */}
        {archivedSessions.length > 0 && (
          <div className="session-group session-group-archived">
            <div className="session-group-head">
              <button
                type="button"
                className="session-group-title"
                onClick={toggleArchived}
                aria-expanded={!archivedCollapsed || Boolean(search)}
              >
                {/* 与工作区组头同款记号槽：归档图标与行内灰点同列 */}
                <span className="session-status" aria-hidden="true">
                  <Archive size={12} />
                </span>
                <span>{t("archived")}</span>
              </button>
            </div>
            {(!archivedCollapsed || Boolean(search)) && (
              <div className="session-list session-group-items">
                {archivedSessions.map((s) => <SessionRow key={s.id} session={s} active={s.id === activeSessionId} onClick={() => setActiveSession(s.id)} />)}
              </div>
            )}
          </div>
        )}
      </>}
    </>
  );
}

function SidebarOrganizerMenu({
  grouping,
  sortMode,
  onGroupingChange,
  onSortChange,
  onCollapseAll,
  trigger = "more",
}: {
  grouping: "project" | "list";
  sortMode: "priority" | "recent" | "manual";
  onGroupingChange: (value: "project" | "list") => void;
  onSortChange: (value: "priority" | "recent" | "manual") => void;
  /** 参考图菜单的「全部折叠」；仅 Repositories 标题行入口传入 */
  onCollapseAll?: () => void;
  /** 触发器图标：Repositories 标题行用筛选图标（参考图），其余入口保持「···」 */
  trigger?: "more" | "filter";
}) {
  const { t } = useLocale();
  const check = (active: boolean) => <Check size={15} className={cn("sidebar-menu-check", !active && "invisible")} />;

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button type="button" className="sidebar-section-action" title={t("organizeSidebar")} aria-label={t("organizeSidebar")}>
          {trigger === "filter" ? <ListFilter size={15} /> : <MoreHorizontal size={16} />}
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" sideOffset={6} className="sidebar-organize-menu w-56">
        <DropdownMenuLabel>{t("organizeSidebar")}</DropdownMenuLabel>
        <DropdownMenuItem onSelect={() => onGroupingChange("project")}>{check(grouping === "project")}<span>{t("byProject")}</span></DropdownMenuItem>
        <DropdownMenuItem onSelect={() => onGroupingChange("list")}>{check(grouping === "list")}<span>{t("inOneList")}</span></DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuLabel>{t("sortChatsBy")}</DropdownMenuLabel>
        <DropdownMenuItem onSelect={() => onSortChange("priority")}>{check(sortMode === "priority")}<span>{t("priority")}</span></DropdownMenuItem>
        <DropdownMenuItem onSelect={() => onSortChange("recent")}>{check(sortMode === "recent")}<span>{t("recentlyUpdated")}</span></DropdownMenuItem>
        <DropdownMenuItem onSelect={() => onSortChange("manual")}>{check(sortMode === "manual")}<span>{t("manualSort")}</span></DropdownMenuItem>
        {onCollapseAll && <>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={onCollapseAll}>
            <Check size={15} className="sidebar-menu-check invisible" />
            <span>{t("collapseAll")}</span>
          </DropdownMenuItem>
        </>}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

// 工作区选择菜单已抽出为共享组件 components/WorkspacePickerMenu（精修 §4）：
// Recents（basename 主行 + 路径次行）+ 已注册工作区分区 + 打开文件夹 / 登记
// 当前目录；侧栏两个触发器与欢迎页 Chat 附属条、Code 工作区 chip 复用。

// ── Session 列表区 ──────────────────────────────────
function SessionRow({
  session,
  active,
  onClick,
}: {
  session: Session;
  active: boolean;
  onClick: () => void;
}) {
  const queryClient = useQueryClient();
  const [editing, setEditing] = useState(false);
  const [editTitle, setEditTitle] = useState(session.title);
  // Escape 取消重命名时先置位再触发 blur，让统一的 blur 提交路径跳过本次
  const cancelEditRef = useRef(false);
  // P2：运行判定来自全局运行集（store/tasks.runningTurns），不再用 sessions.status
  const running = useSessionRunning(session.id);
  const { t } = useLocale();

  const pinMutation = useMutation({
    mutationFn: () => togglePinnedSession(session.id, !session.is_pinned),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["sessions"] }),
  });
  const archiveMutation = useMutation({
    mutationFn: () => archiveSession(session.id, !session.is_archived),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["sessions"] });
      // 归档的是当前会话 → 清空活动会话回欢迎页（恢复归档不清）。
      const { activeSessionId, setActiveSession } = useAppStore.getState();
      if (!session.is_archived && activeSessionId === session.id) setActiveSession(null);
    },
  });
  const deleteMutation = useMutation({
    mutationFn: () => deleteSession(session.id),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["sessions"] });
      // 删除的是当前会话 → 清空活动会话，主区离开旧时间线回欢迎页。
      const { activeSessionId, setActiveSession } = useAppStore.getState();
      if (activeSessionId === session.id) setActiveSession(null);
    },
  });
  const renameMutation = useMutation({
    mutationFn: (title: string) => renameSession(session.id, title),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["sessions"] });
      setEditing(false);
    },
  });

  // 进入重命名（右键菜单或双击行）：草稿重置为当前标题，避免残留上次未提交的输入
  const startEditing = () => {
    setEditTitle(session.title);
    cancelEditRef.current = false;
    setEditing(true);
  };

  // 统一在 blur 提交（Enter/Escape 都先触发 blur）：取消、空白或未修改时只退出编辑，不发请求
  const commitEdit = () => {
    if (cancelEditRef.current) {
      cancelEditRef.current = false;
      setEditing(false);
      return;
    }
    const next = editTitle.trim();
    if (!next || next === session.title) {
      setEditing(false);
      return;
    }
    renameMutation.mutate(next);
  };

  const copyTitle = () => {
    // 右键菜单随选择即关闭，无内联反馈落点；复制静默完成，不再全局 toast
    void navigator.clipboard.writeText(session.title).catch(() => {});
  };

  if (editing) {
    return (
      <div className="session-row">
        {/* 与常规行状态记号同宽的占位，编辑框与标题起点对齐 */}
        <span className="session-status" aria-hidden="true" />
        <input
          autoFocus
          value={editTitle}
          onChange={(e) => setEditTitle(e.target.value)}
          onFocus={(e) => e.currentTarget.select()}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
            if (e.key === "Escape") {
              cancelEditRef.current = true;
              e.currentTarget.blur();
            }
          }}
          onBlur={commitEdit}
          className="flex-1 bg-transparent text-xs outline-none"
        />
      </div>
    );
  }

  // 单行条目（28px 密度，参考图）：状态记号 + 标题；完整标题走原生 title 提示。
  // 双击直接进入重命名（与右键菜单「重命名」同一入口）。
  const leaf = (
    <div
      onClick={onClick}
      onDoubleClick={startEditing}
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          onClick();
        }
      }}
      role="button"
      tabIndex={0}
      aria-current={active ? "page" : undefined}
      className={cn("session-row", active && "active")}
      title={session.title}
    >
      <StatusDot running={running} isArchived={session.is_archived} />

      <div className="session-row-copy">
        <strong>
          {session.is_pinned && <Pin size={9} style={{ color: "var(--accent)" }} />} {session.title}
        </strong>
      </div>
    </div>
  );

  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>{leaf}</ContextMenuTrigger>
      <ContextMenuContent className="w-40">
        <ContextMenuItem onSelect={startEditing}>
          <PencilLine className="size-4" /> {t("rename")}
        </ContextMenuItem>
        <ContextMenuItem onSelect={copyTitle}>
          <Copy className="size-4" /> {t("copyTitle")}
        </ContextMenuItem>
        <ContextMenuItem onSelect={() => pinMutation.mutate()}>
          <Pin className="size-4" /> {session.is_pinned ? t("unpin") : t("pin")}
        </ContextMenuItem>
        <ContextMenuItem onSelect={() => archiveMutation.mutate()}>
          <Archive className="size-4" /> {session.is_archived ? t("restore") : t("archive")}
        </ContextMenuItem>
        <ContextMenuItem
          className="text-destructive focus:text-destructive"
          onSelect={() => {
            if (confirm(t("deleteSession"))) deleteMutation.mutate();
          }}
        >
          <Trash2 className="size-4" /> {t("delete")}
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

// ── 底部用户区 ─────────────────────────────────────
function SidebarUser() {
  const setPage = useAppStore((s) => s.setPage);
  const theme = useAppStore((s) => s.theme);
  const setTheme = useAppStore((s) => s.setTheme);
  const { locale, setLocale, locales, localeLabels, t } = useLocale();
  const themeLabel = theme === "light" ? t("light") : theme === "dark" ? t("dark") : t("system");

  const userName = t("localUser");
  const initials = userName.slice(0, 2).toUpperCase();

  return (
    <div className="sidebar-foot">
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <button
            type="button"
            className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left transition-colors hover:bg-bg-hover"
          >
            <Avatar className="size-7">
            <AvatarFallback
              className="text-xs text-white"
              style={{ background: avatarGradient(userName) }}
            >
              {initials}
            </AvatarFallback>
            </Avatar>
            <span className="flex-1 truncate">
              <strong className="block text-xs">{userName}</strong>
            </span>
            <ChevronsUpDown className="size-4 shrink-0 text-text-muted" />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" side="top" className="sidebar-user-menu w-[252px]">
          <DropdownMenuItem onSelect={() => setPage("settings")}>
            <Settings className="size-4" /> <span className="flex-1">{t("settings")}</span>
            <kbd className="sidebar-menu-kbd">Ctrl+,</kbd>
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuSub>
            <DropdownMenuSubTrigger className="sidebar-language-trigger">
              <Languages className="size-4" aria-hidden="true" />
              <span className="flex-1">{t("language")}</span>
              <span className="sidebar-language-value">{localeLabels[locale]}</span>
            </DropdownMenuSubTrigger>
            <DropdownMenuSubContent className="sidebar-language-menu w-[188px]">
              {locales.map((code) => (
                <DropdownMenuItem
                  key={code}
                  onSelect={() => setLocale(code)}
                  className={cn(locale === code && "bg-bg-hover")}
                >
                  <span className="flex-1">{localeLabels[code]}</span>
                  {locale === code && <Check className="size-4" />}
                </DropdownMenuItem>
              ))}
            </DropdownMenuSubContent>
          </DropdownMenuSub>
          <DropdownMenuSeparator />
          <DropdownMenuSub>
            <DropdownMenuSubTrigger className="sidebar-theme-trigger">
              <Sun className="size-4" />
              <span className="flex-1">{t("theme")}</span>
              <span className="sidebar-language-value">{themeLabel}</span>
            </DropdownMenuSubTrigger>
            <DropdownMenuSubContent className="sidebar-theme-menu w-[168px]">
              <DropdownMenuItem onSelect={() => setTheme("light")} className={cn(theme === "light" && "bg-bg-hover")}>
                <Sun className="size-4" /> {t("light")}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => setTheme("dark")} className={cn(theme === "dark" && "bg-bg-hover")}>
                <Moon className="size-4" /> {t("dark")}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => setTheme("system")} className={cn(theme === "system" && "bg-bg-hover")}>
                <Monitor className="size-4" /> {t("system")}
              </DropdownMenuItem>
            </DropdownMenuSubContent>
          </DropdownMenuSub>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={() => window.dispatchEvent(new Event("monolith-logout"))}>
            <LogOut className="size-4" /> {t("logout")}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

export { formatRelativeTime };

// 工作区根目录末段（兼容 Windows `\` 与 POSIX `/`，忽略尾部分隔符）；
// 路径缺失或无末段时返回 null，由调用方走「工作区 + 短 ID」兜底。
function workspaceBasename(path: string | null | undefined): string | null {
  if (!path) return null;
  const segment = path.split(/[\\/]/).filter(Boolean).pop();
  return segment ?? null;
}

