import { routeDisplayName } from "../lib/indusRoutes";
// AgentInspector — 右侧工作面板（§3.7）
//
// 顶部 34px 图标标签条（Git / 终端 / 内嵌浏览器 / 打开文件 / 侧边聊天；diff 等标签仅在
// 被激活时出现），其下是与参考稿一致的 34px 工具行（标签图标 + 标题 + 真实元信息；
// 浏览器标签由同高的导航/地址栏充当，Git 标签由 GitPanel 自带的同形态工具行充当），
// 再往下直接渲染真实内容：Git = 真实 IPC 的状态/分支/历史，终端 = 独立 PTY 实例，
// 文件 = 文件树 / Monaco 工作台，侧边聊天 = 当前会话的真实消息，浏览器 = 内嵌浏览器。
// 空态统一为一行紧凑提示（在面板内垂直居中）；折叠/展开由工作区右上角按钮或 Ctrl+\ 控制。

import { useAppStore, type InspectorTab } from "../store/app";
import { ContextSelector } from "./ContextSelector";
import { cn } from "../lib/utils";
import {
  Bot,
  ClipboardPaste,
  Copy,
  Eraser,
  FileCode,
  MessageCircle,
  GitCompare,
  GitBranch,
  ListTodo,
  Users,
  Circle,
  Loader2,
  CheckCircle2,
  AlertCircle,
  FolderOpen,
  Globe2,
  ArrowLeft,
  ArrowRight,
  RefreshCw,
  Search,
  LockKeyhole,
  Pause,
  Play,
  RotateCcw,
  Square,
  type LucideIcon,
} from "lucide-react";
import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  getContextInfo,
  gitDiscard,
  gitDiff,
  gitStage,
  gitStatus,
  listAgents,
  listLatestItems,
  listModels,
  listProviders,
  listSessions,
  listSkills,
  mcpListTools,
  onSessionEvent,
  skillList,
  teamCancelTask,
  teamPauseTask,
  teamResumeTask,
  teamRetryTask,
  teamSnapshot,
  type Agent,
  type AgentTask,
  type DiffHunk,
  type GitFileStatus,
  type Item,
  type SessionEvent,
} from "../lib/ipc";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { FileTree } from "./FileTree";
import { GitPanel } from "./GitPanel";
import { LazyEditorWorkbench } from "./LazyEditorWorkbench";
import { LazyTerminalView } from "./LazyTerminalView";
import { useLocale } from "../lib/i18n";
import { isEditableContextTarget, openClipboardContextMenu } from "./AppContextMenu";
import { TAB_ICONS, tabLabel, ToolPanelTabs } from "./panels/ToolPanelHeader";
import { copyToClipboard } from "./panels/inspectorContextActions";
import { clearXterm, copyXtermSelection, findXtermHelper, pasteIntoXterm, xtermHasSelection } from "./panels/xtermDom";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from "./ui/context-menu";

export function AgentInspector() {
  const inspectorTab = useAppStore((s) => s.inspectorTab);
  const activeSessionId = useAppStore((s) => s.activeSessionId);
  const workspacePath = useAppStore((s) => s.workspacePath);
  const inspectorMaximized = useAppStore((s) => s.inspectorMaximized);
  const editorTabCount = useAppStore((s) => s.editorTabs.length);
  const { t } = useLocale();
  const panelRef = useRef<HTMLElement>(null);
  // files 标签的搜索过滤与刷新（key 递增强制 FileTree 重挂载 = 重新拉取目录树）
  const [fileFilter, setFileFilter] = useState("");
  const [filesReloadToken, setFilesReloadToken] = useState(0);

  // 右栏打开期间预热 git 查询（不轮询）：工具行切到 diff 时直接用缓存，避免先空闪再填入。
  useInspectorGit(workspacePath);
  useInspectorSessionSync(activeSessionId);

  // .inspector-shell 由 App.tsx 组装（不在本组件 DOM 内）；就近向上找宿主挂
  // is-maximized，避免为一个 class 跨文件改 App.tsx（降低并行改动冲突面）。
  useEffect(() => {
    const shell = panelRef.current?.closest(".inspector-shell");
    if (!shell) return;
    shell.classList.toggle("is-maximized", inspectorMaximized);
    return () => shell.classList.remove("is-maximized");
  }, [inspectorMaximized]);

  // files 标签只有真正显示文件树时才有搜索行（Monaco 工作台形态不受过滤影响）
  const filesShowsTree = !!workspacePath && editorTabCount === 0;
  // 浏览器由地址栏充当第二行；git 有工作区时由 GitPanel 自带工具行充当
  const showGenericToolbar = inspectorTab !== "browser" && !(inspectorTab === "git" && workspacePath);

  return (
    <aside
      ref={panelRef}
      className="agent-inspector-panel flex h-full flex-col"
      aria-label={t("toggleInspector")}
      onContextMenu={(event) => {
        if (event.defaultPrevented) return;
        if (isEditableContextTarget(event.target)) return;
        event.preventDefault();
        openClipboardContextMenu(event.clientX, event.clientY, event.target);
      }}
    >
      <ToolPanelTabs />
      {showGenericToolbar && (
        <PanelToolbar
          tab={inspectorTab}
          showFilesSearch={inspectorTab === "files" && filesShowsTree}
          fileFilter={fileFilter}
          onFileFilterChange={setFileFilter}
          onFilesReload={() => setFilesReloadToken((token) => token + 1)}
        />
      )}
      <div className="agent-inspector-content min-h-0 flex-1 overflow-y-auto">
        {inspectorTab === "git" && (
          workspacePath
            ? <GitPanel />
            : <PanelEmptyRow icon={GitBranch} text={t("openWorkspaceToViewGit")} />
        )}
        {inspectorTab === "terminal" && <TerminalTab />}
        {inspectorTab === "files" && <FilesTab filter={fileFilter} reloadToken={filesReloadToken} />}
        {inspectorTab === "context" && <ContextTab />}
        {inspectorTab === "session" && <SessionTab />}
        {inspectorTab === "diff" && <DiffTab />}
        {inspectorTab === "tasks" && <TasksTab />}
        {inspectorTab === "subagents" && <SubAgentsTab sessionId={activeSessionId} />}
        {inspectorTab === "browser" && <BrowserTab />}
      </div>
    </aside>
  );
}

/** 参考稿第二行：34px 工具行（标签图标 + 标题；文件标签在显示文件树时换成
 *  实时过滤输入框 + 刷新按钮，否则右侧显示当前工作区名）。
 *  浏览器标签不走本组件，由同高的导航/地址栏（.browser-toolbar）充当这一行；
 *  Git 标签有工作区时由 GitPanel 自带的同形态工具行充当。 */
function PanelToolbar({ tab, showFilesSearch, fileFilter, onFileFilterChange, onFilesReload }: {
  tab: InspectorTab;
  showFilesSearch: boolean;
  fileFilter: string;
  onFileFilterChange: (value: string) => void;
  onFilesReload: () => void;
}) {
  const workspacePath = useAppStore((s) => s.workspacePath);
  const { t } = useLocale();
  const Icon = TAB_ICONS[tab];
  const workspaceName = workspacePath?.split(/[\\/]/).filter(Boolean).pop();

  if (showFilesSearch) {
    return (
      <div className="tool-panel-toolbar">
        <Icon size={14} aria-hidden="true" />
        <div className="tool-panel-search">
          <Search size={12} aria-hidden="true" />
          <input
            value={fileFilter}
            placeholder={t("searchFilesPlaceholder")}
            aria-label={t("searchFilesPlaceholder")}
            onChange={(event) => onFileFilterChange(event.target.value)}
          />
        </div>
        <button
          type="button"
          className="tool-panel-toolbar-button"
          title={t("refresh")}
          aria-label={t("refresh")}
          onClick={onFilesReload}
        >
          <RefreshCw size={13} aria-hidden="true" />
        </button>
      </div>
    );
  }

  return (
    <div className="tool-panel-toolbar">
      <Icon size={14} aria-hidden="true" />
      <span className="tool-panel-toolbar-title">{tabLabel(tab, t)}</span>
      {tab === "files" && workspaceName && <span className="tool-panel-toolbar-meta">{workspaceName}</span>}
      {tab === "diff" && <DiffToolbarMeta />}
    </div>
  );
}

/** 右栏终端：TerminalView 每次挂载都会创建带唯一 id 的独立 PTY（卸载即回收），
 *  与底部 Dock 的终端实例互不干扰，可同时存在。自带的 18px 标题条被面板的
 *  34px 工具行取代（tool-panel.css 内隐藏），避免双标题。 */
function TerminalTab() {
  const wrapRef = useRef<HTMLDivElement>(null);
  const { t } = useLocale();
  const [hasSelection, setHasSelection] = useState(false);
  const [terminalReady, setTerminalReady] = useState(false);

  const syncTerminalMenu = () => {
    const root = wrapRef.current;
    setTerminalReady(!!findXtermHelper(root));
    setHasSelection(xtermHasSelection(root));
  };

  return (
    <ContextMenu onOpenChange={(open) => { if (open) syncTerminalMenu(); }}>
      <ContextMenuTrigger asChild>
        <div ref={wrapRef} className="inspector-terminal">
          <LazyTerminalView />
        </div>
      </ContextMenuTrigger>
      <ContextMenuContent>
        <ContextMenuItem disabled={!hasSelection} onSelect={() => copyXtermSelection(wrapRef.current)}>
          <Copy /> {t("copySelection")}
        </ContextMenuItem>
        <ContextMenuItem disabled={!terminalReady} onSelect={() => { void pasteIntoXterm(wrapRef.current); }}>
          <ClipboardPaste /> {t("paste")}
        </ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem disabled={!terminalReady} onSelect={() => clearXterm(wrapRef.current)}>
          <Eraser /> {t("clearTerminal")}
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

/** 紧凑空态：一行图标 + 一句话（§3.7），不渲染大面积说明块。 */
function PanelEmptyRow({ icon: Icon, text }: { icon: LucideIcon; text: string }) {
  return (
    <div className="tool-panel-empty-row">
      <Icon size={14} aria-hidden="true" />
      <span>{text}</span>
    </div>
  );
}

function BrowserTab() {
  const { t } = useLocale();
  // 地址栏初始留空（占位提示可见，参考稿形态）；导航历史仍以 about:blank 起步。
  const [address, setAddress] = useState("");
  const [history, setHistory] = useState(["about:blank"]);
  const [historyIndex, setHistoryIndex] = useState(0);
  const submittedAddress = history[historyIndex];

  const navigate = (value: string) => {
    const next = value.trim() || "about:blank";
    setHistory((current) => [...current.slice(0, historyIndex + 1), next]);
    setHistoryIndex((current) => current + 1);
    setAddress(next);
  };

  const isWebAddress = /^https?:\/\//i.test(submittedAddress);

  return (
    <div className="browser-tab">
      <div className="browser-toolbar">
        <button type="button" title={t("back")} aria-label={t("back")} disabled={historyIndex === 0} onClick={() => { setHistoryIndex((current) => Math.max(0, current - 1)); setAddress(history[Math.max(0, historyIndex - 1)]); }}><ArrowLeft size={14} /></button>
        <button type="button" title={t("forward")} aria-label={t("forward")} disabled={historyIndex >= history.length - 1} onClick={() => { setHistoryIndex((current) => Math.min(history.length - 1, current + 1)); setAddress(history[Math.min(history.length - 1, historyIndex + 1)]); }}><ArrowRight size={14} /></button>
        <button type="button" title={t("refresh")} aria-label={t("refresh")} onClick={() => setHistory((current) => [...current])}><RefreshCw size={14} /></button>
        <form className="browser-address" onSubmit={(event) => { event.preventDefault(); navigate(address); }}>
          {isWebAddress ? <LockKeyhole size={12} /> : <Globe2 size={12} />}
          <input value={address} placeholder={t("browserEmptyHint")} onChange={(event) => setAddress(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); navigate(event.currentTarget.value); } }} aria-label={t("browser")} />
        </form>
      </div>
      <div className="browser-viewport" aria-live="polite">
        {isWebAddress ? (
          <iframe title={t("browser")} src={submittedAddress} />
        ) : (
          <PanelEmptyRow icon={Globe2} text={t("browserEmptyHint")} />
        )}
      </div>
    </div>
  );
}

const TEAM_SNAPSHOT_KEY = ["team-snapshot"] as const;
const ACTIVE_TASK_STATUSES = new Set(["running", "queued", "pending", "waiting_deps", "paused"]);

function sessionEventMatches(event: SessionEvent, sessionId: string): boolean {
  return event.session_id === sessionId;
}

/** 右栏打开时预热 git status/diff，与 DiffTab 共用 queryKey。
 *  poll=true 才启用 4 秒轮询（仅 DiffTab 传入）：预热与工具栏计数只取一次 +
 *  事件驱动失效（tool_result / turn_completed 已 invalidate 这两个 key），
 *  避免右栏常开时每 4 秒各起一个 git status/diff 子进程（大仓库上是持续的
 *  磁盘与 CPU 负担，添加/切换工作区瞬间还会与注册、列目录 IPC 叠加）。 */
function useInspectorGit(workspacePath: string | null, poll = false) {
  const statusQuery = useQuery({
    queryKey: ["inspector-git-status", workspacePath],
    queryFn: () => gitStatus(workspacePath ?? ""),
    enabled: !!workspacePath,
    staleTime: 1500,
    placeholderData: keepPreviousData,
    refetchInterval: poll && workspacePath ? 4000 : false,
    retry: false,
  });
  const diffQuery = useQuery({
    queryKey: ["inspector-git-diff", workspacePath],
    queryFn: () => gitDiff(workspacePath ?? ""),
    enabled: !!workspacePath,
    staleTime: 1500,
    placeholderData: keepPreviousData,
    refetchInterval: poll && workspacePath ? 4000 : false,
    retry: false,
  });
  return { statusQuery, diffQuery };
}

/** 同 sessionId 的 session-event：刷新侧边聊天 / 任务快照 / 上下文，不再靠 3 秒轮询。 */
function useInspectorSessionSync(activeSessionId: string | null) {
  const queryClient = useQueryClient();
  const { data: sessions = [] } = useQuery({
    queryKey: ["sessions"],
    queryFn: () => listSessions(100, 0),
    enabled: !!activeSessionId,
  });
  useQuery({
    queryKey: TEAM_SNAPSHOT_KEY,
    queryFn: teamSnapshot,
    enabled: !!activeSessionId,
    retry: false,
    refetchInterval: (query) => {
      if (!activeSessionId) return false;
      const active = (query.state.data ?? []).some(
        (task) => task.session_id === activeSessionId && ACTIVE_TASK_STATUSES.has(task.status),
      );
      return active ? 3000 : false;
    },
  });
  const threadId = sessions.find((item) => item.id === activeSessionId)?.root_thread_id ?? null;

  useEffect(() => {
    if (!activeSessionId) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void onSessionEvent((event) => {
      if (!sessionEventMatches(event, activeSessionId)) return;
      const type = event.type;
      if (type === "task_started" || type === "task_completed" || type === "turn_completed" || type === "turn_failed" || type === "approval_requested") {
        void queryClient.invalidateQueries({ queryKey: TEAM_SNAPSHOT_KEY });
      }
      if (type === "turn_completed" || type === "turn_failed" || type === "interrupted_session_detected" || type === "tool_result" || type === "task_completed") {
        void queryClient.invalidateQueries({ queryKey: ["sessions"] });
        if (threadId) {
          void queryClient.invalidateQueries({ queryKey: ["items", threadId] });
          void queryClient.invalidateQueries({ queryKey: ["context-info", threadId] });
        }
      }
      if (type === "tool_result" || type === "turn_completed") {
        void queryClient.invalidateQueries({ queryKey: ["inspector-git-status"] });
        void queryClient.invalidateQueries({ queryKey: ["inspector-git-diff"] });
      }
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    }).catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [activeSessionId, threadId, queryClient]);
}

/** 当前会话的紧凑查看器：初次 listLatestItems，之后同 session 事件 invalidate / 追加预览。 */
function SessionTab() {
  const activeSessionId = useAppStore((s) => s.activeSessionId);
  const { t } = useLocale();
  const [livePreview, setLivePreview] = useState<string | null>(null);
  const { data: sessions = [] } = useQuery({
    queryKey: ["sessions"],
    queryFn: () => listSessions(100, 0),
    enabled: !!activeSessionId,
  });
  const session = sessions.find((item) => item.id === activeSessionId);
  const threadId = session?.root_thread_id ?? null;
  const { data: items = [] } = useQuery({
    queryKey: ["items", threadId],
    queryFn: () => listLatestItems(threadId ?? "", 80),
    enabled: !!threadId,
  });

  useEffect(() => {
    setLivePreview(null);
    if (!activeSessionId) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void onSessionEvent((event) => {
      if (!sessionEventMatches(event, activeSessionId)) return;
      if (event.type === "turn_started") {
        setLivePreview("");
        return;
      }
      if (event.type === "text_delta" && event.text) {
        setLivePreview((current) => `${current ?? ""}${event.text}`);
        return;
      }
      if (event.type === "turn_completed" || event.type === "turn_failed" || event.type === "interrupted_session_detected") {
        setLivePreview(null);
      }
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    }).catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [activeSessionId]);

  if (!activeSessionId || !session) {
    return <PanelEmptyRow icon={MessageCircle} text={t("noActiveSession")} />;
  }

  // 只保留真实对话消息（kind === "message" 且 role 为 user/assistant）：
  // tool_call / tool_result / reasoning_summary / agent_message 等细节由主时间线承载，
  // 侧边会话是干净的迷你对话视图。
  const messages = items
    .filter((item) => item.kind === "message" && (item.role === "user" || item.role === "assistant"))
    .map((item) => ({ item, text: sessionMessageText(item) }))
    .filter((entry) => entry.text.length > 0)
    .slice(-12);
  const previewText = livePreview?.trim() ? truncatePreview(livePreview) : null;
  return (
    <div className="inspector-session-tab">
      <div className="inspector-session-summary">
        <div className="inspector-session-title-row">
          <span className={cn("session-status-dot", (session.status === "active" || session.status === "running") && "is-running")} />
          <strong className="truncate">{session.title}</strong>
        </div>
        <span className="inspector-session-meta">{sessionStatusLabel(session.status, t)}</span>
      </div>
      <div className="inspector-session-messages">
        {messages.length === 0 && !previewText ? (
          <PanelEmptyRow icon={MessageCircle} text={t("sessionEmptyTitle")} />
        ) : (
          <>
            {messages.map(({ item, text }) => (
              <SessionMessage key={item.id} role={item.role} text={text} />
            ))}
            {previewText && (
              <SessionMessage role="assistant" text={previewText} live />
            )}
          </>
        )}
      </div>
    </div>
  );
}

function SessionMessage({ role, text, live = false }: { role: string | null; text: string; live?: boolean }) {
  const { t } = useLocale();
  const heading = role === "user" ? t("you") : t("agent");
  const markdown = `**${heading}**\n\n${text}`;
  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <article
          className={cn(
            "inspector-session-message",
            role === "user" ? "is-user" : "is-assistant",
            live && "is-live",
          )}
        >
          <p>{truncatePreview(text)}</p>
        </article>
      </ContextMenuTrigger>
      <ContextMenuContent>
        <ContextMenuItem onSelect={() => copyToClipboard(text)}>
          <Copy /> {t("copyMessage")}
        </ContextMenuItem>
        <ContextMenuItem onSelect={() => copyToClipboard(markdown)}>
          <FileCode /> {t("copyAsMarkdown")}
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

/** 消息正文：content_json 的 text 字段，缺失时拼接 parts 里的 text 段（与主时间线同语义）。 */
function sessionMessageText(item: Item): string {
  let content: Record<string, unknown>;
  try {
    content = JSON.parse(item.content_json) as Record<string, unknown>;
  } catch {
    return item.content_json.trim();
  }
  if (typeof content.text === "string" && content.text.trim().length > 0) return content.text.trim();
  const parts = content.parts;
  if (!Array.isArray(parts)) return "";
  return parts
    .map((part) => (part && typeof part === "object" && (part as Record<string, unknown>).type === "text" ? String((part as Record<string, unknown>).text ?? "") : ""))
    .filter(Boolean)
    .join("\n")
    .trim();
}

function truncatePreview(text: string): string {
  const trimmed = text.trim();
  return trimmed.length > 240 ? `${trimmed.slice(0, 240)}…` : trimmed;
}

function sessionStatusLabel(status: string | null | undefined, translate: (key: string) => string): string {
  switch (status) {
    case "active":
    case "running":
      return translate("generating");
    case "waiting_approval":
    case "waiting_input":
      return translate("approvalRequired");
    case "failed":
    case "error":
      return translate("failed");
    case "cancelled":
    case "interrupted":
      return translate("stopped");
    case "completed":
    case "idle":
      return translate("ready");
    default:
      return status || translate("ready");
  }
}

function FilesTab({ filter, reloadToken }: { filter: string; reloadToken: number }) {
  const workspacePath = useAppStore((s) => s.workspacePath);
  const editorTabs = useAppStore((s) => s.editorTabs);
  const setWorkspacePath = useAppStore((s) => s.setWorkspacePath);
  const { t } = useLocale();

  // 与 Sidebar.openProject 同链路：系统目录选择器 → setWorkspacePath。
  const openFolder = async () => {
    try {
      const selected = await openDialog({ directory: true, multiple: false });
      if (typeof selected === "string") setWorkspacePath(selected);
    } catch {
      // 用户取消或对话框不可用：保持空态
    }
  };

  // 有打开文件即在右栏渲染完整工作台（编辑器 / Diff / 图片预览）：
  // 文件一律在右栏打开，与中心区当前页面无关（中心区始终是对话区）。
  if (editorTabs.length > 0) {
    return <LazyEditorWorkbench />;
  }
  if (workspacePath) {
    return (
      <div className="h-full overflow-y-auto p-2">
        {/* key 含工作区路径与刷新计数：切工作区或点刷新都重挂载 = 重新拉取整棵目录树 */}
        <FileTree key={`${workspacePath}:${reloadToken}`} rootPath={workspacePath} filter={filter} />
      </div>
    );
  }
  return (
    <div className="tool-panel-files-empty">
      <PanelEmptyRow icon={FolderOpen} text={t("openWorkspaceHint")} />
      <button type="button" className="tool-panel-empty-action" onClick={() => void openFolder()}>
        <FolderOpen size={14} aria-hidden="true" />
        {t("openFolder")}
      </button>
    </div>
  );
}

// ── Context Tab ─────────────────────────────────────
function ContextTab() {
  const { contextAttachments } = useAppStore();
  const activeSessionId = useAppStore((s) => s.activeSessionId);
  const { data: agents = [] } = useQuery({ queryKey: ["agents"], queryFn: listAgents });
  const { data: providers = [] } = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const { data: models = [] } = useQuery({ queryKey: ["models"], queryFn: () => listModels() });
  const { data: sessions = [] } = useQuery({
    queryKey: ["sessions"],
    queryFn: () => listSessions(100, 0),
    enabled: !!activeSessionId,
  });
  const threadId = sessions.find((item) => item.id === activeSessionId)?.root_thread_id ?? null;
  const { data: contextInfo, isFetched } = useQuery({
    queryKey: ["context-info", threadId],
    queryFn: () => getContextInfo(threadId ?? ""),
    enabled: !!threadId,
    retry: false,
  });
  const { data: enabledSkills = [] } = useQuery({
    queryKey: ["inspector-enabled-skills"],
    queryFn: loadEnabledSkillNames,
    retry: false,
  });
  const { data: mcpTools = [] } = useQuery({
    queryKey: ["inspector-mcp-tools"],
    queryFn: async () => {
      try { return await mcpListTools(); } catch { return []; }
    },
    retry: false,
  });

  const currentAgent = agents[0];
  const currentModel = models.find((m) => m.id === currentAgent?.default_model_id);
  const { t } = useLocale();
  const hasInjection = !!contextInfo && (contextInfo.estimated_tokens > 0 || contextInfo.included_items > 0);
  const fileAttachments = contextAttachments.filter((a) => a.type === "file" || a.type === "folder");
  const symbolAttachments = contextAttachments.filter((a) => a.type === "symbol");
  const mentionAttachments = contextAttachments.filter((a) => a.type === "selection");

  return (
    <div className="flex h-full flex-col overflow-y-auto p-3">
      {/* Reader Head */}
      <div className="mb-3 border-b border-border pb-3">
        <div className="flex items-center gap-2">
          <div className="flex h-8 w-8 items-center justify-center rounded-full bg-primary/10">
            <Bot size={14} className="text-primary" />
          </div>
          <div className="min-w-0 flex-1">
            <p className="truncate text-xs font-medium">{currentAgent?.name ?? t("unknown")}</p>
            <p className="truncate text-[11px] text-text-muted">
              {currentModel?.display_name ?? routeDisplayName(providers[0]?.name) ?? t("noModel")}
            </p>
          </div>
        </div>
      </div>

      <ContextGroup title={t("usage")} icon={<Circle size={11} />}>
        {!activeSessionId || !threadId ? (
          <EmptyHint text={t("noActiveSession")} />
        ) : !isFetched ? (
          <EmptyHint text={t("loading")} />
        ) : contextInfo && hasInjection ? (
          <div className="inspector-context-stats">
            <span>{t("totalTokens")}: {contextInfo.estimated_tokens.toLocaleString()}</span>
            <span>{t("items")}: {contextInfo.included_items}</span>
            {contextInfo.used_summary && <span>{t("compacted")}</span>}
            {contextInfo.truncated_items > 0 && (
              <span>{contextInfo.truncated_items} {t("truncated")}</span>
            )}
          </div>
        ) : (
          <EmptyHint text="" />
        )}
      </ContextGroup>

      <ContextGroup title={t("files")} icon={<FileCode size={11} />}>
        {fileAttachments.length === 0 ? (
          <EmptyHint text={t("noFiles")} />
        ) : (
          fileAttachments.map((att) => (
            <div key={att.id} className="flex items-center gap-2 rounded-md px-2 py-1 text-xs hover:bg-bg-hover">
              <FileCode size={11} className="text-text-muted" />
              <span className="flex-1 truncate">{att.label}</span>
            </div>
          ))
        )}
      </ContextGroup>

      <ContextGroup title={t("symbols")} icon={<Circle size={11} />}>
        {symbolAttachments.length === 0 ? (
          <EmptyHint text={t("noSymbols")} />
        ) : (
          symbolAttachments.map((att) => (
            <div key={att.id} className="flex items-center gap-2 rounded-md px-2 py-1 text-xs hover:bg-bg-hover">
              <span className="flex-1 truncate">{att.label}</span>
            </div>
          ))
        )}
      </ContextGroup>

      <ContextGroup title={t("mentions")} icon={<Circle size={11} />}>
        {mentionAttachments.length === 0 ? (
          <EmptyHint text={t("noMentions")} />
        ) : (
          mentionAttachments.map((att) => (
            <div key={att.id} className="rounded-md px-2 py-1 text-xs hover:bg-bg-hover">
              {att.label}
            </div>
          ))
        )}
      </ContextGroup>

      <ContextGroup title={t("skills")} icon={<Circle size={11} />}>
        {enabledSkills.length === 0 ? (
          <EmptyHint text={t("noSkillsFound")} />
        ) : (
          enabledSkills.map((name) => (
            <div key={name} className="rounded-md px-2 py-1 text-xs hover:bg-bg-hover">
              {name}
            </div>
          ))
        )}
      </ContextGroup>

      <ContextGroup title={t("tools")} icon={<Circle size={11} />}>
        {mcpTools.length === 0 ? (
          <EmptyHint text={t("noToolsDiscovered")} />
        ) : (
          mcpTools.map((tool) => {
            const server = tool.server_name || tool.server_id;
            const name = tool.display_name || tool.name;
            return (
              <div key={`${tool.server_id}:${tool.name}`} className="rounded-md px-2 py-1 text-xs hover:bg-bg-hover">
                <span className="truncate">{server}/{name}</span>
              </div>
            );
          })
        )}
      </ContextGroup>

      <div className="mt-3 border-t border-border pt-2">
        <p className="nav-label mb-1.5 px-1">{t("attachments")}</p>
        <ContextSelector />
      </div>
    </div>
  );
}

async function loadEnabledSkillNames(): Promise<string[]> {
  const names = new Set<string>();
  try {
    for (const skill of await listSkills()) {
      if (skill.enabled) names.add(skill.name);
    }
  } catch {
    // 发现列表不可用时仍尝试闭环记录
  }
  try {
    for (const record of await skillList()) {
      if (record.enabled) names.add(record.name);
    }
  } catch {
    // 闭环 API 与发现列表互补，失败不阻塞
  }
  return [...names];
}

function ContextGroup({ title, icon, children }: { title: string; icon: ReactNode; children: ReactNode }) {
  const [expanded, setExpanded] = useState(true);
  return (
    <section className="agent-inspector-section mb-2">
      <button
        onClick={() => setExpanded(!expanded)}
        className="flex w-full items-center gap-1.5 rounded px-1 py-1 hover:bg-bg-hover"
      >
        <span className="text-text-muted">{icon}</span>
        <span className="nav-label flex-1 text-left">{title}</span>
      </button>
      {expanded && <div className="ml-1">{children}</div>}
    </section>
  );
}

function EmptyHint({ text }: { text: string }) {
  return <p className="px-2 py-1.5 text-xs text-text-muted">{text}</p>;
}

// ── Diff Tab ────────────────────────────────────────
function DiffToolbarMeta() {
  const workspacePath = useAppStore((s) => s.workspacePath);
  const { t } = useLocale();
  const { statusQuery } = useInspectorGit(workspacePath);
  const count = statusQuery.data?.files.length ?? 0;
  if (!count) return null;
  return <span className="tool-panel-toolbar-meta">{count} {t("filesChanged")}</span>;
}

function normalizeGitPath(path: string): string {
  return path.replaceAll("\\", "/").replace(/^\.\//, "");
}

function hunkMatchesFile(hunkFile: string, statusPath: string): boolean {
  const hunk = normalizeGitPath(hunkFile);
  const file = normalizeGitPath(statusPath);
  return hunk === file || hunk.endsWith(`/${file}`) || file.endsWith(`/${hunk}`);
}

function DiffTab() {
  const workspacePath = useAppStore((s) => s.workspacePath);
  const notify = useAppStore((s) => s.notify);
  const queryClient = useQueryClient();
  const { t } = useLocale();
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  // Diff 页签可见期间才轮询（外部编辑兜底）；其余场景靠事件失效刷新
  const { statusQuery, diffQuery } = useInspectorGit(workspacePath, true);
  const files = statusQuery.data?.files ?? [];
  const activePath = selectedPath && files.some((file) => file.path === selectedPath)
    ? selectedPath
    : files[0]?.path ?? null;
  const selectedFile = files.find((file) => file.path === activePath) ?? null;
  const selectedHunks = useMemo(
    () => (selectedFile && diffQuery.data ? diffQuery.data.hunks.filter((hunk) => hunkMatchesFile(hunk.file, selectedFile.path)) : []),
    [diffQuery.data, selectedFile],
  );

  const invalidateGit = () => {
    void queryClient.invalidateQueries({ queryKey: ["inspector-git-status", workspacePath] });
    void queryClient.invalidateQueries({ queryKey: ["inspector-git-diff", workspacePath] });
  };

  const stageMutation = useMutation({
    mutationFn: (file: GitFileStatus) => gitStage(workspacePath ?? "", [file.path]),
    onSuccess: invalidateGit,
    onError: (cause) => notify("error", cause instanceof Error ? cause.message : String(cause)),
  });
  const discardMutation = useMutation({
    mutationFn: (file: GitFileStatus) => gitDiscard(workspacePath ?? "", [file.path]),
    onSuccess: invalidateGit,
    onError: (cause) => notify("error", cause instanceof Error ? cause.message : String(cause)),
  });

  if (!workspacePath) {
    return <PanelEmptyRow icon={GitCompare} text={t("openWorkspaceToViewGit")} />;
  }
  if (statusQuery.isPending || (!statusQuery.isFetched && !statusQuery.isError)) {
    return <PanelEmptyRow icon={GitCompare} text={t("loadingDiff")} />;
  }
  if (statusQuery.isError) {
    return <PanelEmptyRow icon={GitCompare} text={t("gitUnavailable")} />;
  }
  if (files.length === 0) {
    return <PanelEmptyRow icon={GitCompare} text={t("noChanges")} />;
  }

  const busy = stageMutation.isPending || discardMutation.isPending;
  const hunksPending = diffQuery.isPending || (diffQuery.isFetching && selectedHunks.length === 0);

  return (
    <div className="inspector-diff">
      <div className="inspector-diff-files" role="list" aria-label={t("filesChanged")}>
        {files.map((file) => {
          const name = file.path.split(/[\\/]/).pop() ?? file.path;
          return (
            <button
              key={file.path}
              type="button"
              role="listitem"
              className={cn("inspector-diff-file", activePath === file.path && "is-selected")}
              onClick={() => setSelectedPath(file.path)}
            >
              <span className={cn("inspector-diff-code", file.added && "is-add", file.deleted && "is-del")}>
                {file.status_code.trim() || (file.untracked ? "??" : "M")}
              </span>
              <span className="min-w-0 flex-1 truncate">{name}</span>
              {file.staged && <span className="inspector-diff-badge">{t("stagedChanges")}</span>}
            </button>
          );
        })}
      </div>
      <div className="inspector-diff-hunks" aria-live="polite">
        {hunksPending ? (
          <PanelEmptyRow icon={GitCompare} text={t("loadingDiff")} />
        ) : diffQuery.isError && selectedHunks.length === 0 ? (
          <PanelEmptyRow icon={GitCompare} text={t("gitUnavailable")} />
        ) : selectedHunks.length === 0 ? (
          <PanelEmptyRow icon={GitCompare} text={t("diffEmptyDescription")} />
        ) : (
          selectedHunks.map((hunk, index) => <DiffHunkView key={`${hunk.file}:${hunk.new_start}:${index}`} hunk={hunk} />)
        )}
      </div>
      <div className="inspector-diff-actions">
        <button
          type="button"
          className="inspector-action-button"
          disabled={!selectedFile || busy}
          onClick={() => selectedFile && stageMutation.mutate(selectedFile)}
        >
          {t("stage")}
        </button>
        <button
          type="button"
          className="inspector-action-button is-danger"
          disabled={!selectedFile || selectedFile.untracked || busy}
          onClick={() => selectedFile && discardMutation.mutate(selectedFile)}
        >
          {t("discard")}
        </button>
      </div>
    </div>
  );
}

function DiffHunkView({ hunk }: { hunk: DiffHunk }) {
  return (
    <section className="inspector-diff-hunk">
      <header className="inspector-diff-hunk-head">
        @@ -{hunk.old_start},{hunk.old_count} +{hunk.new_start},{hunk.new_count} @@
      </header>
      {hunk.lines.map((line, index) => {
        const kind = line.startsWith("+") ? "is-add" : line.startsWith("-") ? "is-del" : line.startsWith("\\") ? "is-meta" : "is-ctx";
        return (
          <pre key={index} className={cn("inspector-diff-line", kind)}>{line || " "}</pre>
        );
      })}
    </section>
  );
}

function taskStatusLabel(status: string, translate: (key: string) => string): string {
  switch (status) {
    case "running":
      return translate("running");
    case "queued":
      return translate("queued");
    case "pending":
      return translate("pendingStatus");
    case "waiting_deps":
      return translate("waitingDeps");
    case "paused":
      return translate("pausedStatus");
    case "completed":
      return translate("completedStatus");
    case "failed":
      return translate("failedStatus");
    case "cancelled":
      return translate("cancelledStatus");
    case "skipped":
      return translate("skippedStatus");
    default:
      return status || translate("unknownLabel");
  }
}

function InspectorTaskActions({
  task,
  onCancel,
  onRetry,
  onPause,
  onResume,
}: {
  task: AgentTask;
  onCancel: () => void;
  onRetry: () => void;
  onPause: () => void;
  onResume: () => void;
}) {
  const { t } = useLocale();
  const running = task.status === "running";
  const pausable = ["running", "queued", "pending", "waiting_deps"].includes(task.status);
  const retryable = task.status === "failed" || task.status === "cancelled";
  return (
    <div className="inspector-task-actions">
      {running && (
        <button type="button" className="inspector-action-button is-danger" onClick={onCancel} title={t("cancelTask")}>
          <Square size={11} aria-hidden="true" /> {t("cancel")}
        </button>
      )}
      {retryable && (
        <button type="button" className="inspector-action-button" onClick={onRetry} title={t("retryTask")}>
          <RotateCcw size={11} aria-hidden="true" /> {t("retry")}
        </button>
      )}
      {pausable && (
        <button type="button" className="inspector-action-button" onClick={onPause} title={t("pauseTask")}>
          <Pause size={11} aria-hidden="true" /> {t("pauseTask")}
        </button>
      )}
      {task.status === "paused" && (
        <button type="button" className="inspector-action-button" onClick={onResume} title={t("resumeTask")}>
          <Play size={11} aria-hidden="true" /> {t("resumeTask")}
        </button>
      )}
    </div>
  );
}

function useSessionTeamTasks(sessionId: string | null) {
  const { data: tasks = [] } = useQuery({
    queryKey: TEAM_SNAPSHOT_KEY,
    queryFn: teamSnapshot,
    enabled: !!sessionId,
    retry: false,
    refetchInterval: (query) => {
      if (!sessionId) return false;
      const active = (query.state.data ?? []).some(
        (task) => task.session_id === sessionId && ACTIVE_TASK_STATUSES.has(task.status),
      );
      return active ? 3000 : false;
    },
  });
  const sessionTasks = sessionId ? tasks.filter((task) => task.session_id === sessionId) : [];
  return { tasks, sessionTasks };
}

function taskField<T>(task: AgentTask, key: string): T | undefined {
  if (!Object.prototype.hasOwnProperty.call(task, key)) return undefined;
  return (task as unknown as Record<string, T>)[key];
}

function agentRoleLabel(role: string, translate: (key: string) => string): string {
  const key = `role${role.charAt(0).toUpperCase()}${role.slice(1)}`;
  const value = translate(key);
  return value === key ? role : value;
}

function dependencyLabels(task: AgentTask, allTasks: AgentTask[]): string[] {
  const ids = Array.isArray(task.dependencies) ? task.dependencies.filter(Boolean) : [];
  if (ids.length === 0) return [];
  const byId = new Map(allTasks.map((item) => [item.id, item.title]));
  return ids.map((id) => byId.get(id) ?? id);
}

// ── Tasks Tab ───────────────────────────────────────
function TasksTab() {
  const activeSessionId = useAppStore((s) => s.activeSessionId);
  const notify = useAppStore((s) => s.notify);
  const queryClient = useQueryClient();
  const { t } = useLocale();
  const { sessionTasks } = useSessionTeamTasks(activeSessionId);

  const invalidateTasks = () => {
    void queryClient.invalidateQueries({ queryKey: TEAM_SNAPSHOT_KEY });
  };
  const onError = (cause: unknown) => notify("error", cause instanceof Error ? cause.message : String(cause));
  const cancelMutation = useMutation({ mutationFn: teamCancelTask, onSuccess: invalidateTasks, onError });
  const retryMutation = useMutation({ mutationFn: teamRetryTask, onSuccess: invalidateTasks, onError });
  const pauseMutation = useMutation({ mutationFn: teamPauseTask, onSuccess: invalidateTasks, onError });
  const resumeMutation = useMutation({ mutationFn: teamResumeTask, onSuccess: invalidateTasks, onError });

  if (!activeSessionId) {
    return <PanelEmptyRow icon={ListTodo} text={t("noActiveSession")} />;
  }
  if (sessionTasks.length === 0) {
    return <PanelEmptyRow icon={ListTodo} text={t("noActiveTasks")} />;
  }

  return (
    <div className="inspector-task-list">
      {sessionTasks.map((task) => (
        <article key={task.id} className="inspector-task-card">
          <div className="inspector-task-title">
            {task.status === "running" ? (
              <Loader2 size={12} className="animate-spin text-primary" />
            ) : task.status === "completed" ? (
              <CheckCircle2 size={12} className="text-status-success" />
            ) : task.status === "failed" ? (
              <AlertCircle size={12} className="text-status-failed" />
            ) : (
              <Circle size={10} className="text-text-muted" />
            )}
            <span className="min-w-0 flex-1 truncate text-xs font-medium">{task.title}</span>
            <span className="inspector-diff-badge">{taskStatusLabel(task.status, t)}</span>
          </div>
          {(task.usage.input_tokens > 0 || task.usage.output_tokens > 0) && (
            <p className="inspector-task-usage">
              {t("tokensInOut", { input: task.usage.input_tokens.toLocaleString(), output: task.usage.output_tokens.toLocaleString() })}
            </p>
          )}
          <InspectorTaskActions
            task={task}
            onCancel={() => cancelMutation.mutate(task.id)}
            onRetry={() => retryMutation.mutate(task.id)}
            onPause={() => pauseMutation.mutate(task.id)}
            onResume={() => resumeMutation.mutate(task.id)}
          />
        </article>
      ))}
    </div>
  );
}

// ── Sub-agents Tab（真实协作任务快照，不显示装饰性进度） ──
function SubAgentsTab({ sessionId }: { sessionId: string | null }) {
  const notify = useAppStore((s) => s.notify);
  const queryClient = useQueryClient();
  const { data: agents = [] } = useQuery({ queryKey: ["agents"], queryFn: listAgents, enabled: !!sessionId, retry: false });
  const { tasks, sessionTasks } = useSessionTeamTasks(sessionId);
  const { t } = useLocale();
  const agentsById = useMemo(() => new Map(agents.map((agent) => [agent.id, agent])), [agents]);

  const invalidateTasks = () => {
    void queryClient.invalidateQueries({ queryKey: TEAM_SNAPSHOT_KEY });
  };
  const onError = (cause: unknown) => notify("error", cause instanceof Error ? cause.message : String(cause));
  const cancelMutation = useMutation({ mutationFn: teamCancelTask, onSuccess: invalidateTasks, onError });
  const retryMutation = useMutation({ mutationFn: teamRetryTask, onSuccess: invalidateTasks, onError });

  if (!sessionId) {
    return <PanelEmptyRow icon={Users} text={t("noActiveSession")} />;
  }
  if (sessionTasks.length === 0) {
    return <PanelEmptyRow icon={Users} text={t("noSubagents")} />;
  }

  return (
    <div className="inspector-task-list">
      {sessionTasks.map((task) => {
        const assignee = resolveTaskAssignee(task, agentsById);
        const role = resolveTaskRole(task, assignee, t);
        const deps = dependencyLabels(task, tasks);
        return (
          <div key={task.id} className="inspector-task-card">
            <div className="inspector-task-title">
              {task.status === "running" ? (
                <Loader2 size={12} className="animate-spin text-primary" />
              ) : task.status === "completed" ? (
                <CheckCircle2 size={12} className="text-status-success" />
              ) : task.status === "failed" ? (
                <AlertCircle size={12} className="text-status-failed" />
              ) : (
                <Circle size={10} className="text-text-muted" />
              )}
              <span className="min-w-0 flex-1 truncate text-xs font-medium">{task.title}</span>
              <span className="inspector-diff-badge">{taskStatusLabel(task.status, t)}</span>
            </div>
            {(assignee || role) && (
              <p className="inspector-task-meta">
                {assignee ? assignee.name : t("unknownAgent")}
                {role ? ` · ${t("role")} ${role}` : ""}
              </p>
            )}
            {deps.length > 0 && (
              <p className="inspector-task-meta">{t("waitingDeps")}: {deps.join(", ")}</p>
            )}
            {(task.usage.input_tokens > 0 || task.usage.output_tokens > 0) && (
              <p className="inspector-task-usage">
                {t("tokensInOut", { input: task.usage.input_tokens.toLocaleString(), output: task.usage.output_tokens.toLocaleString() })}
              </p>
            )}
            <div className="inspector-task-actions">
              {task.status === "running" && (
                <button type="button" className="inspector-action-button is-danger" onClick={() => cancelMutation.mutate(task.id)} title={t("cancelTask")}>
                  <Square size={11} aria-hidden="true" /> {t("cancel")}
                </button>
              )}
              {(task.status === "failed" || task.status === "cancelled") && (
                <button type="button" className="inspector-action-button" onClick={() => retryMutation.mutate(task.id)} title={t("retryTask")}>
                  <RotateCcw size={11} aria-hidden="true" /> {t("retry")}
                </button>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
}

function resolveTaskAssignee(task: AgentTask, agentsById: Map<string, Agent>): { name: string; role?: string } | undefined {
  const explicit = taskField<string>(task, "assignee");
  if (explicit) {
    const agent = agentsById.get(explicit);
    return { name: agent?.name ?? explicit, role: agent?.role };
  }
  if (task.assignee_agent_id) {
    const agent = agentsById.get(task.assignee_agent_id);
    return agent ? { name: agent.name, role: agent.role } : { name: task.assignee_agent_id };
  }
  return undefined;
}

function resolveTaskRole(
  task: AgentTask,
  assignee: { role?: string } | undefined,
  translate: (key: string) => string,
): string | undefined {
  const explicit = taskField<string>(task, "role");
  const raw = explicit || assignee?.role;
  if (!raw) return undefined;
  return agentRoleLabel(raw, translate);
}
