import { parseMarkdownBlocks } from "../lib/markdownBlocks";
import { TextBuffer, needsPlainTextPages, TEXT_PAGE_CHARS } from "../lib/chatRenderBudget";
// Session Chat — 会话对话页面
//
// - 消息时间线完全由真实事件驱动：thinking / tool / task / approval / 错误 / 中断
// - 游标分页：初次 list_latest_items(100)，滚动到顶 list_items_before 前插并补偿滚动位置
// - 流式增量下沉到叶子组件（TextBuffer + useSyncExternalStore），消息项 memo，避免整树重渲染
// - 「处理中 · Ns」状态行仅出现在“已发送但未收到任何可展示事件”的过渡期

import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import {
  listLatestItems,
  listItemsBefore,
  sendMessage,
  ingestArtifact,
  listSessions,
  listPendingApprovals,
  getContextInfo,
  onSessionEvent,
  listModels,
  listProviders,
  interruptSession,
  forkSession,
  compactContext,
  readFileContent,
  teamSnapshot,
  listTurnUsages,
  type Item,
  type ContentPart,
  type SessionEvent,
  type AgentTask,
} from "../lib/ipc";
import { ApprovalCard } from "../components/ApprovalCard";
import { MosaicSpinner } from "../components/MosaicSpinner";
import { KoahAd } from "../components/KoahAd";
import { ChatAvatar } from "../components/ChatAvatar";
import { TaskComposer } from "../components/TaskComposer";
import { useAppStore, type TranscriptView, type PermissionMode } from "../store/app";
import {
  useTasksStore,
  addRunning,
  removeRunning,
  enqueue as enqueueFollowUp,
  dequeue as dequeueFollowUp,
  type QueuedFollowUp,
} from "../store/tasks";
import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type MouseEvent,
} from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  ArrowDown,
  Brain,
  Bot,
  Check,
  ChevronDown,
  ChevronRight,
  Circle,
  Copy,
  FileText,
  FolderOpen,
  GitBranch,
  GitFork,
  Loader2,
  MoreHorizontal,
  Pencil,
  Search,
  Shield,
  SquareTerminal,
  WifiOff,
  Wrench,
  X,
} from "lucide-react";
import { cn } from "../lib/utils";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "../components/ui/dropdown-menu";
import { Switch } from "../components/ui/switch";
import { useLocale, t as translate } from "../lib/i18n";
import { FREE_MODEL_LABEL } from "../lib/indusRoutes";

const PAGE_SIZE = 30;

interface Props {
  sessionId: string;
}

// ── 流式文本缓冲：增量只通知订阅的叶子组件 ─────────────
function useTextBuffer(buffer: TextBuffer): string {
  return useSyncExternalStore(buffer.subscribe, () => buffer.get());
}

// ── 实时时间线条目（结构变化才触发父级渲染） ───────────
type LiveThinking = { kind: "thinking"; key: string; itemId: string | null; startedAtMs: number; buffer: TextBuffer; completed: boolean; durationMs: number | null; truncated: boolean };
type LiveAnswer = { kind: "answer"; key: string; buffer: TextBuffer };
type LiveTool = { kind: "tool"; key: string; callId: string | null; name: string; args: string; status: "running" | "ok" | "failed"; error: string | null; output: string | null };
type LiveTask = { kind: "task"; key: string; taskId: string; title: string; agentId: string | null; status: "running" | "completed" | "failed"; startedAtMs: number; completedAtMs: number | null; buffer: TextBuffer; error: string | null; usage: { input_tokens: number; output_tokens: number } | null };
type LiveEntry = LiveThinking | LiveAnswer | LiveTool | LiveTask;

type RoutedModel = { providerId: string | null; modelId: string | null };
type ReviewCardData = { key: string; taskId: string; action: string; feedback: string | null };

let liveKeyCounter = 0;
function nextLiveKey(prefix: string): string {
  liveKeyCounter += 1;
  return `${prefix}-${liveKeyCounter}`;
}

export function SessionChat({ sessionId }: Props) {
  const queryClient = useQueryClient();
  const [input, setInput] = useState("");
  const [isStreaming, setIsStreaming] = useState(false);
  // sent = 请求已发出但未收到任何可展示事件（唯一允许显示跳动圆点的阶段）
  const [liveStage, setLiveStage] = useState<"idle" | "sent" | "active">("idle");
  // reconnecting = 断流自动重连中（turn_retrying，attempt/max 供文案）；不清实时区，保留已流出内容
  const [statusNotice, setStatusNotice] = useState<{ kind: "error" | "interrupted" | "reconnecting"; message: string | null; attempt?: number; max?: number } | null>(null);
  const [isOffline, setIsOffline] = useState(() => typeof navigator !== "undefined" && !navigator.onLine);
  const unlistenRef = useRef<(() => void) | null>(null);

  const liveRef = useRef<LiveEntry[]>([]);
  const [liveVersion, setLiveVersion] = useState(0);
  const bumpLive = useCallback(() => setLiveVersion((version) => version + 1), []);

  // ── 分页状态 ──
  const [tailItems, setTailItems] = useState<Item[]>([]);
  const [historyItems, setHistoryItems] = useState<Item[]>([]);
  const [historyDone, setHistoryDone] = useState(false);
  const [initialLoading, setInitialLoading] = useState(true);
  const [loadError, setLoadError] = useState(false);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const loadingOlderRef = useRef(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  const pinnedRef = useRef(true);
  const [showJump, setShowJump] = useState(false);
  const scrollCompensationRef = useRef<{ prevHeight: number; prevTop: number } | null>(null);

  const { transcriptView, contextAttachments, removeAttachment, addAttachment, selectedModelId, setSelectedModelId, workspacePath, agentMode } = useAppStore();
  const { t } = useLocale();

  const { data: session, isLoading: sessionLoading, isError: sessionError, refetch: refetchSession } = useQuery({
    queryKey: ["session", sessionId],
    queryFn: async () => {
      const sessions = await listSessions(100, 0);
      return sessions.find((s) => s.id === sessionId);
    },
  });
  // Fork 后在本会话内切到分叉线程（按 sessionId 记录，切换会话自动回落 root thread）。
  const [forkTarget, setForkTarget] = useState<{ sessionId: string; threadId: string } | null>(null);
  const threadId = (forkTarget && forkTarget.sessionId === sessionId ? forkTarget.threadId : null) ?? session?.root_thread_id ?? null;

  const { data: pendingApprovals = [] } = useQuery({
    queryKey: ["pending-approvals", sessionId],
    queryFn: () => listPendingApprovals(sessionId),
    enabled: !!sessionId,
    refetchInterval: 2000,
  });

  const { data: contextInfo, refetch: refetchContext } = useQuery({
    queryKey: ["context-info", threadId],
    queryFn: () => getContextInfo(threadId ?? ""),
    enabled: !!threadId,
  });

  const { data: models = [] } = useQuery({ queryKey: ["models"], queryFn: () => listModels() });
  const { data: providers = [] } = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const { data: teamTasks = [] } = useQuery({
    queryKey: ["team-snapshot"],
    queryFn: teamSnapshot,
    enabled: !!sessionId,
    retry: false,
    refetchInterval: (query) => {
      const tasks = (query.state.data ?? []).filter((task) => task.session_id === sessionId);
      const active = tasks.some((task) => !["completed", "failed", "cancelled", "skipped"].includes(task.status));
      return active ? 3000 : false;
    },
  });
  const invalidateTeamSnapshot = useCallback(() => {
    void queryClient.invalidateQueries({ queryKey: ["team-snapshot"] });
  }, [queryClient]);
  const sessionTasks = useMemo(
    () => teamTasks.filter((task) => task.session_id === sessionId),
    [teamTasks, sessionId],
  );

  // ── Turn 级真实用量（§8）：历史用 list_turn_usages 回填，实时由 turn_completed.usage 增量写入 ──
  const { data: historicalTurnUsages = [] } = useQuery({
    queryKey: ["turn-usages", threadId],
    queryFn: () => listTurnUsages(threadId ?? ""),
    enabled: !!threadId,
  });
  const [liveTurnUsages, setLiveTurnUsages] = useState<Record<string, { input: number; output: number }>>({});
  const [routedModelsByTurn, setRoutedModelsByTurn] = useState<Record<string, RoutedModel>>({});
  const [liveRoutedModel, setLiveRoutedModel] = useState<RoutedModel | null>(null);
  const [reviewCards, setReviewCards] = useState<ReviewCardData[]>([]);
  const turnUsages = useMemo(() => {
    const merged: Record<string, { input: number; output: number }> = {};
    for (const record of historicalTurnUsages) {
      if (!record?.turn_id) continue;
      merged[record.turn_id] = { input: record.input_tokens ?? 0, output: record.output_tokens ?? 0 };
    }
    return { ...merged, ...liveTurnUsages };
  }, [historicalTurnUsages, liveTurnUsages]);

  // 本会话是否有运行中的 turn（store/tasks 全局运行集；TaskDock 从其它入口
  // 发起的运行也计入，避免与后端同会话互斥的 "busy" 撞车）。
  const isSessionBusy = useTasksStore((state) => Boolean(state.runningTurns[sessionId]));
  // 本会话已排队的 follow-up 条数：Composer 上方的内联排队提示（入队 toast 的替代）
  const queuedCount = useTasksStore((state) => state.followUpQueue.reduce((count, entry) => (entry.sessionId === sessionId ? count + 1 : count), 0));

  const items = useMemo(() => {
    const seen = new Set<string>();
    const merged: Item[] = [];
    for (const item of [...historyItems, ...tailItems]) {
      if (seen.has(item.id)) continue;
      seen.add(item.id);
      merged.push(item);
    }
    return merged.sort((a, b) => a.ordinal - b.ordinal);
  }, [historyItems, tailItems]);

  // ── 会话切换复位 ──
  // Workbench 已用 key={activeSessionId} 强制 remount；此处兜底覆盖同一实例
  // 被复用（如持久化缓存渲染）时的场景，确保实时流式状态不泄漏到下一个会话。
  useEffect(() => {
    liveRef.current = [];
    setIsStreaming(false);
    setLiveStage("idle");
    setStatusNotice(null);
    setInput("");
    setLiveTurnUsages({});
    setRoutedModelsByTurn({});
    setLiveRoutedModel(null);
    setReviewCards([]);
    bumpLive();
  }, [sessionId, bumpLive]);

  // ── 初次加载最新 100 条 ──
  useEffect(() => {
    if (!threadId) {
      // 线程不可用（会话被删 / 尚未就绪）：清空旧时间线与实时状态，而不是保留上一份内容
      setTailItems([]);
      setHistoryItems([]);
      setHistoryDone(false);
      setLoadError(false);
      liveRef.current = [];
      setIsStreaming(false);
      setLiveStage("idle");
      setStatusNotice(null);
      bumpLive();
      return;
    }
    let cancelled = false;
    setTailItems([]);
    setHistoryItems([]);
    setHistoryDone(false);
    setInitialLoading(true);
    setLoadError(false);
    (async () => {
      try {
        const latest = await listLatestItems(threadId, PAGE_SIZE);
        if (cancelled) return;
        setTailItems(latest);
        setHistoryDone(latest.length < PAGE_SIZE);
        pinnedRef.current = true;
      } catch {
        if (!cancelled) setLoadError(true);
      } finally {
        if (!cancelled) setInitialLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [threadId, bumpLive]);

  const reloadTail = useCallback(async () => {
    if (!threadId) return;
    try {
      const latest = await listLatestItems(threadId, PAGE_SIZE);
      setTailItems(latest);
      const minTail = latest[0]?.ordinal;
      if (minTail != null) setHistoryItems((current) => current.filter((item) => item.ordinal < minTail));
      setLoadError(false);
    } catch {
      setLoadError(true);
    }
  }, [threadId]);

  const loadOlder = useCallback(async () => {
    if (!threadId || loadingOlderRef.current || historyDone) return;
    const minOrdinal = items[0]?.ordinal;
    if (minOrdinal == null) return;
    loadingOlderRef.current = true;
    setLoadingOlder(true);
    const el = scrollRef.current;
    const prevHeight = el?.scrollHeight ?? 0;
    const prevTop = el?.scrollTop ?? 0;
    try {
      const older = await listItemsBefore(threadId, minOrdinal, PAGE_SIZE);
      setHistoryDone(older.length < PAGE_SIZE);
      if (older.length) {
        scrollCompensationRef.current = { prevHeight, prevTop };
        setHistoryItems((current) => {
          const seen = new Set(current.map((item) => item.id));
          return [...older.filter((item) => !seen.has(item.id)), ...current];
        });
      }
    } catch {
      /* 保持现有内容；下次滚动重试 */
    } finally {
      loadingOlderRef.current = false;
      setLoadingOlder(false);
    }
  }, [threadId, historyDone, items]);

  // 前插历史后补偿 scrollTop，避免视口跳动。
  useLayoutEffect(() => {
    const pending = scrollCompensationRef.current;
    if (!pending) return;
    scrollCompensationRef.current = null;
    const el = scrollRef.current;
    if (!el) return;
    el.scrollTop = pending.prevTop + (el.scrollHeight - pending.prevHeight);
  }, [historyItems]);

  const scrollToBottom = useCallback((smooth = false) => {
    const el = scrollRef.current;
    if (!el) return;
    requestAnimationFrame(() => {
      if (typeof el.scrollTo === "function") {
        el.scrollTo({ top: el.scrollHeight, behavior: smooth ? "smooth" : "auto" });
      } else {
        el.scrollTop = el.scrollHeight;
      }
    });
  }, []);

  const notifyGrowth = useCallback(() => {
    if (pinnedRef.current) scrollToBottom();
  }, [scrollToBottom]);

  // 新消息/初次加载时仅在贴底状态下跟随滚动。
  useEffect(() => {
    if (pinnedRef.current) scrollToBottom();
  }, [items.length, liveVersion, scrollToBottom]);

  const handleScroll = useCallback(() => {
    const el = scrollRef.current;
    if (!el) return;
    const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
    pinnedRef.current = nearBottom;
    setShowJump(!nearBottom && el.scrollHeight > el.clientHeight + 120);
    if (el.scrollTop < 80) void loadOlder();
  }, [loadOlder]);

  useEffect(() => {
    const handleOnline = () => { setIsOffline(false); };
    const handleOffline = () => { setIsOffline(true); };
    window.addEventListener("online", handleOnline);
    window.addEventListener("offline", handleOffline);
    return () => {
      window.removeEventListener("online", handleOnline);
      window.removeEventListener("offline", handleOffline);
    };
  }, []);

  // ── P3 队列联动：turn_completed 后自动出队发送该会话的下一条 follow-up ──
  // 走独立路径而不复用 sendMutation：队列内容不该动用户正在输入的草稿与附件。
  const sendQueued = useCallback(async (queued: QueuedFollowUp) => {
    if (!threadId) return;
    setIsStreaming(true);
    setLiveStage("sent");
    setStatusNotice(null);
    pinnedRef.current = true;
    try {
      await sendMessage({
        session_id: sessionId,
        thread_id: threadId,
        content: queued.content,
        model_id: queued.modelId && queued.modelId !== "__auto__" ? queued.modelId : undefined,
        workspace_path: workspacePath ?? undefined,
        ...collaborationPoolPayload(),
      });
      void reloadTail();
    } catch (error) {
      setIsStreaming(false);
      setLiveStage("idle");
      setStatusNotice({ kind: "error", message: error instanceof Error ? error.message : String(error) });
    }
  }, [sessionId, threadId, workspacePath, reloadTail]);

  // ── 会话事件 → 实时时间线 ──
  useEffect(() => {
    const applyEvent = (event: SessionEvent) => {
      if (event.session_id !== sessionId) return;
      const entries = liveRef.current;
      // 重连成功后新流恢复输出：撤下「正在重新连接」提示（非重连态原样返回，不触发渲染）
      const clearReconnecting = () => setStatusNotice((current) => (current?.kind === "reconnecting" ? null : current));
      switch (event.type) {
        case "turn_started":
          // 冗余写入全局运行集（TaskDock 未挂载时当前会话仍有正确运行态）；同键覆盖幂等
          addRunning(sessionId, { turnId: event.turn_id ?? "", title: event.title ?? "", startedAt: Date.now() });
          break;
        case "model_call_started":
          setLiveStage("active");
          clearReconnecting();
          {
            const routed: RoutedModel = {
              providerId: event.provider_id ?? null,
              modelId: event.model_id ?? null,
            };
            setLiveRoutedModel((current) => ({
              providerId: routed.providerId ?? current?.providerId ?? null,
              modelId: routed.modelId ?? current?.modelId ?? null,
            }));
            if (event.turn_id) {
              const turnId = event.turn_id;
              setRoutedModelsByTurn((current) => {
                const previous = current[turnId];
                return {
                  ...current,
                  [turnId]: {
                    providerId: routed.providerId ?? previous?.providerId ?? null,
                    modelId: routed.modelId ?? previous?.modelId ?? null,
                  },
                };
              });
            }
          }
          break;
        case "model_call_completed":
          setLiveStage("active");
          clearReconnecting();
          break;
        case "thinking_started": {
          setLiveStage("active");
          clearReconnecting();
          entries.push({
            kind: "thinking",
            key: nextLiveKey("thinking"),
            itemId: event.item_id ?? null,
            startedAtMs: event.started_at_ms ?? Date.now(),
            buffer: new TextBuffer(),
            completed: false,
            durationMs: null,
            truncated: false,
          });
          bumpLive();
          break;
        }
        case "thinking_delta": {
          const entry = [...entries].reverse().find(
            (candidate): candidate is LiveThinking => candidate.kind === "thinking" && !candidate.completed && (!event.item_id || candidate.itemId === event.item_id),
          );
          entry?.buffer.append(event.text ?? "");
          break;
        }
        case "thinking_completed": {
          const entry = [...entries].reverse().find(
            (candidate): candidate is LiveThinking => candidate.kind === "thinking" && !candidate.completed && (!event.item_id || candidate.itemId === event.item_id),
          );
          if (entry) {
            entry.completed = true;
            entry.durationMs = event.duration_ms ?? Date.now() - entry.startedAtMs;
            entry.truncated = event.truncated ?? false;
            bumpLive();
          }
          break;
        }
        case "text_delta": {
          setLiveStage("active");
          clearReconnecting();
          let entry = [...entries].reverse().find((candidate): candidate is LiveAnswer => candidate.kind === "answer");
          if (!entry) {
            entry = { kind: "answer", key: nextLiveKey("answer"), buffer: new TextBuffer() };
            entries.push(entry);
            bumpLive();
          }
          entry.buffer.append(event.text ?? "");
          break;
        }
        case "tool_call": {
          setLiveStage("active");
          entries.push({
            kind: "tool",
            key: nextLiveKey("tool"),
            callId: event.tool_call_id ?? event.item_id ?? null,
            name: event.tool_name ?? (typeof event.content === "object" && event.content && "name" in event.content ? String((event.content as Record<string, unknown>).name) : "tool"),
            args: stringifyCompact(event.arguments ?? event.request_json ?? ""),
            status: "running",
            error: null,
            output: null,
          });
          bumpLive();
          break;
        }
        case "tool_result": {
          const entry = [...entries].reverse().find(
            (candidate): candidate is LiveTool => candidate.kind === "tool" && candidate.status === "running" && (!event.tool_call_id || candidate.callId === event.tool_call_id),
          );
          if (entry) {
            entry.status = event.success === false || event.error ? "failed" : "ok";
            entry.error = event.error ?? null;
            entry.output = event.output != null ? stringifyCompact(event.output) : null;
            bumpLive();
          }
          break;
        }
        case "approval_requested":
          setLiveStage("active");
          void queryClient.invalidateQueries({ queryKey: ["pending-approvals", sessionId] });
          break;
        case "task_started": {
          setLiveStage("active");
          invalidateTeamSnapshot();
          entries.push({
            kind: "task",
            key: nextLiveKey("task"),
            taskId: event.task_id ?? nextLiveKey("task-id"),
            title: event.title ?? t("subagentTask"),
            agentId: event.assignee_agent_id ?? null,
            status: "running",
            startedAtMs: Date.now(),
            completedAtMs: null,
            buffer: new TextBuffer(),
            error: null,
            usage: null,
          });
          bumpLive();
          break;
        }
        case "agent_message": {
          const entry = [...entries].reverse().find(
            (candidate): candidate is LiveTask => candidate.kind === "task" && candidate.status === "running" && (!event.task_id || candidate.taskId === event.task_id),
          );
          if (entry) {
            entry.buffer.append(event.text ?? (typeof event.content === "string" ? event.content : ""));
          }
          break;
        }
        case "task_completed": {
          invalidateTeamSnapshot();
          const entry = [...entries].reverse().find(
            (candidate): candidate is LiveTask => candidate.kind === "task" && (!event.task_id || candidate.taskId === event.task_id),
          );
          if (entry) {
            entry.status = event.error ? "failed" : "completed";
            entry.completedAtMs = Date.now();
            entry.error = event.error ?? null;
            entry.usage = event.usage ? { input_tokens: event.usage.input_tokens, output_tokens: event.usage.output_tokens } : null;
            bumpLive();
          }
          break;
        }
        case "task_failed": {
          invalidateTeamSnapshot();
          const entry = [...entries].reverse().find(
            (candidate): candidate is LiveTask => candidate.kind === "task" && (!event.task_id || candidate.taskId === event.task_id),
          );
          if (entry) {
            entry.status = "failed";
            entry.completedAtMs = Date.now();
            entry.error = event.error ?? null;
            bumpLive();
          }
          break;
        }
        case "task_review": {
          invalidateTeamSnapshot();
          setReviewCards((current) => [
            ...current,
            {
              key: nextLiveKey("review"),
              taskId: event.task_id ?? "",
              action: event.action ?? "",
              feedback: event.feedback ?? null,
            },
          ]);
          bumpLive();
          break;
        }
        case "turn_retrying": {
          // 断流自动重连（§6）：不清 liveRef——已流出的思考/正文/工具行原样保留，
          // 只挂「正在重新连接 n/5」提示；最终失败仍由 turn_failed 走错误条。
          setIsStreaming(true);
          setStatusNotice({
            kind: "reconnecting",
            message: event.error ?? null,
            attempt: event.attempt ?? 1,
            max: event.max_attempts ?? 5,
          });
          break;
        }
        case "turn_completed": {
          // 真实 token 消耗（§8）：写入 turn 级用量映射，供对应 assistant 底栏渲染
          if (event.turn_id && event.usage) {
            const { input_tokens, output_tokens } = event.usage;
            const turnId = event.turn_id;
            setLiveTurnUsages((current) => ({ ...current, [turnId]: { input: input_tokens, output: output_tokens } }));
          }
          removeRunning(sessionId);
          void (async () => {
            await reloadTail();
            liveRef.current = [];
            setLiveStage("idle");
            setIsStreaming(false);
            setStatusNotice(null);
            setLiveRoutedModel(null);
            bumpLive();
            void refetchContext();
            invalidateTeamSnapshot();
            void queryClient.invalidateQueries({ queryKey: ["turn-usages", threadId] });
            // P3：该会话队列还有 follow-up → 自动出队串行发送（不并发，避免后端 "busy"）
            const next = dequeueFollowUp(sessionId);
            if (next) void sendQueued(next);
          })();
          break;
        }
        case "turn_failed": {
          removeRunning(sessionId);
          void (async () => {
            await reloadTail();
            liveRef.current = [];
            setLiveStage("idle");
            setIsStreaming(false);
            setStatusNotice({ kind: "error", message: event.error ?? null });
            setLiveRoutedModel(null);
            bumpLive();
          })();
          break;
        }
        case "interrupted_session_detected": {
          void (async () => {
            await reloadTail();
            liveRef.current = [];
            setLiveStage("idle");
            setIsStreaming(false);
            setStatusNotice({ kind: "interrupted", message: null });
            setLiveRoutedModel(null);
            bumpLive();
          })();
          break;
        }
      }
    };

    let disposed = false;
    unlistenRef.current?.();
    void onSessionEvent(applyEvent).then((unlisten) => {
      if (disposed) unlisten();
      else unlistenRef.current = unlisten;
    }).catch(() => undefined);
    return () => {
      disposed = true;
      unlistenRef.current?.();
      unlistenRef.current = null;
    };
  }, [sessionId, threadId, bumpLive, reloadTail, refetchContext, queryClient, t, sendQueued, invalidateTeamSnapshot]);

  const sendMutation = useMutation({
    mutationFn: async (content: string) => {
      if (isOffline) throw new Error(t("disconnected"));
      if (!threadId) throw new Error(t("noActiveSession"));
      const parts: ContentPart[] = [];
      for (const attachment of contextAttachments) {
        if (!attachment.path) continue;
        const artifact = await ingestArtifact({ path: attachment.path, session_id: sessionId });
        parts.push({
          type: "artifact_ref",
          artifact_id: artifact.id,
          mime_type: artifact.mime_type,
          filename: attachment.label,
        });
      }
      const payload: Parameters<typeof sendMessage>[0] & { collaboration_pool_id?: string } = {
        session_id: sessionId,
        thread_id: threadId,
        content,
        workspace_path: workspacePath ?? undefined,
        parts,
        ...collaborationPoolPayload(),
      };
      if (!selectedModelId || selectedModelId === "__auto__") throw new Error("Select an inference route first.");
      payload.model_id = selectedModelId;
      return sendMessage(payload);
    },
    onMutate: () => {
      setIsStreaming(true);
      setLiveStage("sent");
      setStatusNotice(null);
      setInput("");
      pinnedRef.current = true;
    },
    onSuccess: () => {
      // 仅后端成功接受请求后才清空附件。
      useAppStore.getState().clearAttachments();
      void reloadTail();
    },
    onError: (error: unknown) => {
      setIsStreaming(false);
      setLiveStage("idle");
      setStatusNotice({ kind: "error", message: error instanceof Error ? error.message : null });
    },
  });

  // ── Fork：从指定助手消息分叉出新线程并切换过去 ──
  // 后端 fork_session 复制该消息（含）之前的完整历史到新 thread；
  // threadId 变化后分页 effect 自动重新加载分叉出的时间线。
  const forkMutation = useMutation({
    mutationFn: async (itemId: string) => {
      if (!threadId) throw new Error(t("noActiveSession"));
      return forkSession(sessionId, threadId, itemId);
    },
    onSuccess: (forked) => {
      liveRef.current = [];
      setLiveStage("idle");
      setIsStreaming(false);
      setStatusNotice(null);
      bumpLive();
      setForkTarget({ sessionId, threadId: forked.id });
    },
    onError: () => {
      useAppStore.getState().notify("error", t("forkFailed"));
    },
  });
  const { mutate: forkMutate } = forkMutation;
  const handleFork = useCallback((itemId: string) => { forkMutate(itemId); }, [forkMutate]);

  const retrySession = () => {
    void Promise.all([refetchSession(), reloadTail()]);
    setStatusNotice(null);
  };

  const liveEntries = liveRef.current;
  const showTypingDots = liveStage === "sent" && liveEntries.length === 0;
  // 本会话运行中（本地流式或全局运行集）时不禁止输入：发送转为入队（§7 L2）
  const sessionBusy = isStreaming || isSessionBusy;
  const canSend = !isOffline && !sessionLoading && !!threadId
    && (sessionBusy ? input.trim().length > 0 : input.trim().length > 0 || contextAttachments.length > 0);

  const lastAssistantItemId = useMemo(
    () => [...items].reverse().find((item) => item.role === "assistant")?.id ?? null,
    [items],
  );

  // 发送处理：slash 命令在进模型前拦截；流式中入队，空闲直接发送。
  // 附件不入队（队列项只有文本），保留在附件栏供下一次直接发送。
  const handleComposerSend = () => {
    const trimmed = input.trim();
    const slash = parseSlashCommand(trimmed);
    if (slash && (slash.command === "compact" || slash.command === "fork" || slash.command === "plan")) {
      if (slash.command === "compact") {
        if (!threadId) {
          useAppStore.getState().notify("error", t("noActiveSession"));
          return;
        }
        setInput("");
        void (async () => {
          try {
            await compactContext(sessionId, threadId);
            await reloadTail();
            // 成功不再全局 toast：refetchContext 后 Composer 上下文条出现
            //「(已压缩)」内联标记，即操作点旁的真实反馈。
            void refetchContext();
          } catch (error) {
            useAppStore.getState().notify("error", error instanceof Error ? error.message : t("failed"));
          }
        })();
        return;
      }
      if (slash.command === "fork") {
        setInput("");
        if (lastAssistantItemId) handleFork(lastAssistantItemId);
        else useAppStore.getState().notify("error", t("forkFailed"));
        return;
      }
      useAppStore.getState().setPermissionMode("plan");
      if (!slash.rest) {
        setInput("");
        return;
      }
      if (isOffline || sessionLoading || !threadId) return;
      if (sessionBusy) {
        // 入队反馈内联化：Composer 上方的排队行（queuedCount）即时出现，不再 toast
        enqueueFollowUp({ sessionId, content: slash.rest, modelId: selectedModelId });
        setInput("");
        return;
      }
      sendMutation.mutate(slash.rest);
      return;
    }

    if (!canSend) return;
    if (sessionBusy) {
      enqueueFollowUp({ sessionId, content: input, modelId: selectedModelId });
      setInput("");
      return;
    }
    sendMutation.mutate(input);
  };

  // ── 模型信息面板接线：上下文窗口数据 + 「压缩上下文」动作 ──
  // 分母：所选模型的真实 context_window_tokens，未配置时为 null（面板不伪造百分比）。
  // 分子：新后端 breakdown 存在时取五类之和，缺失时回退 estimated_tokens；
  // 圆环、弹窗标题行、进度条三处均消费此处的 usedTokens，保证同一口径。
  const contextUsage = useMemo(() => {
    if (!contextInfo) return undefined;
    const breakdown = contextInfo.breakdown ?? null;
    const usedTokens = breakdown
      ? breakdown.messages + breakdown.system_tools + breakdown.system_prompt + breakdown.skills + breakdown.project_context
      : contextInfo.estimated_tokens;
    return {
      usedTokens,
      windowTokens: (models.find((model) => model.id === selectedModelId) ?? models[0])?.context_window_tokens ?? null,
      usedSummary: contextInfo.used_summary,
      truncatedItems: contextInfo.truncated_items,
      breakdown,
    };
  }, [contextInfo, models, selectedModelId]);

  // 与 /compact 斜杠命令同一调用链：成功后刷新时间线与上下文并提示
  const handleCompactContext = useCallback(() => {
    if (!threadId) {
      useAppStore.getState().notify("error", t("noActiveSession"));
      return;
    }
    void (async () => {
      try {
        await compactContext(sessionId, threadId);
        await reloadTail();
        // 成功反馈内联化（同 /compact 斜杠命令）：上下文条「(已压缩)」标记
        void refetchContext();
      } catch (error) {
        useAppStore.getState().notify("error", error instanceof Error ? error.message : t("failed"));
      }
    })();
  }, [sessionId, threadId, reloadTail, refetchContext, t]);

  // 稳定引用：TaskComposer 内分区芯片已 memo 化，避免流式期间因新函数标识重渲染
  const openModelSettings = useCallback(() => useAppStore.getState().setPage("settings"), []);

  const timeline = useMemo(() => buildTimeline(items, transcriptView), [items, transcriptView]);
  // 每个 turn 最后一条 assistant 消息 → 底部信息栏（时间戳 / 复制 / token）挂载点
  const lastAssistantItemByTurn = useMemo(() => {
    const map = new Map<string, string>();
    for (const item of items) {
      if (item.role === "assistant" && item.kind === "message") map.set(item.turn_id, item.id);
    }
    return map;
  }, [items]);
  const koahExchange = useMemo(() => {
    const lastAssistant = [...items].reverse().find((item) => item.role === "assistant" && item.kind === "message");
    if (!lastAssistant) return null;
    const assistantIndex = items.findIndex((item) => item.id === lastAssistant.id);
    const lastQuestion = [...items.slice(0, assistantIndex)].reverse().find((item) => item.role === "user");
    if (!lastQuestion) return null;
    const questionContent = parseContent(lastQuestion);
    const answerContent = parseContent(lastAssistant);
    const question = typeof questionContent.text === "string"
      ? questionContent.text
      : extractPartsText(questionContent);
    const answer = typeof answerContent.text === "string" ? answerContent.text : "";
    if (!question.trim() || !answer.trim()) return null;
    return { messageId: lastAssistant.id, question, answer };
  }, [items]);

  return (
    <div className="session-view relative flex h-full flex-col">
      {/* 会话头部无独立工具行：标题在工作区顶部控制条；原「更多」入口的
          权限模式迁至 Composer 内菜单，视图模式走原生 View 菜单 / Ctrl+O。 */}
      <ChatAvatar
        sessionId={sessionId}
        stage={liveStage}
        shouldIntroduce={items.length === 0 && !initialLoading && !sessionLoading && !loadError}
      />

      {/* 消息流（session-chat：index.css 已有的 user-select:text 规则挂载点） */}
      <div className="session-scroll session-chat" ref={scrollRef} onScroll={handleScroll}>
        <div className="session-thread">
          {loadingOlder && (
            <div className="session-page-loading" role="status">
              <Loader2 size={13} className="animate-spin" /> {t("loadingEarlier")}
            </div>
          )}
          {(sessionLoading || initialLoading) && items.length === 0 && (
            <div className="session-state-card" role="status">
              <Loader2 size={15} className="animate-spin" /> {t("loading")}
            </div>
          )}
          {(isOffline || sessionError || loadError) && (
            <div className="session-state-card is-warning" role="status">
              {isOffline ? <WifiOff size={15} /> : <Shield size={15} />}
              <span>{isOffline ? t("disconnected") : t("failed")}</span>
              <button type="button" onClick={retrySession}>{t("retry")}</button>
            </div>
          )}
          {/* 空会话不渲染 hero 文案：干净画布 + 底部 Composer；
              上次失败/中断仍由下方 NoticeRow 在文档流内展示。 */}
          {timeline.map((node) => node.type === "item"
            ? (
              <MessageItem
                key={node.item.id}
                item={node.item}
                view={transcriptView}
                onRetry={retrySession}
                onFork={handleFork}
                usage={turnUsages[node.item.turn_id] ?? null}
                routedModel={routedModelsByTurn[node.item.turn_id] ?? null}
                isTurnTail={lastAssistantItemByTurn.get(node.item.turn_id) === node.item.id}
              />
            )
            : <ToolRowGroup key={node.key} rows={node.rows} view={transcriptView} />)}

          {sessionTasks.length > 0 && <PlanCard tasks={sessionTasks} />}
          {reviewCards.map((review) => <ReviewCard key={review.key} review={review} />)}

          {/* 实时区域：真实事件驱动，结构由 liveVersion 控制 */}
          <LiveTurn
            entries={liveEntries}
            version={liveVersion}
            notifyGrowth={notifyGrowth}
            view={transcriptView}
            routedModel={liveRoutedModel}
          />

          {showTypingDots && <TurnStatusRow />}

          {statusNotice && (
            <NoticeRow
              kind={statusNotice.kind}
              message={statusNotice.message}
              attempt={statusNotice.attempt}
              max={statusNotice.max}
              onRetry={statusNotice.kind === "error" ? retrySession : undefined}
              onFork={statusNotice.kind === "error" && lastAssistantItemId ? () => handleFork(lastAssistantItemId) : undefined}
            />
          )}

          {pendingApprovals.length > 0 && (
            <div className="timeline-approvals">
              {pendingApprovals.map((approval) => <ApprovalCard key={approval.id} approval={approval} />)}
            </div>
          )}
        </div>
      </div>

      {showJump && (
        <button type="button" className="session-jump-latest" onClick={() => { pinnedRef.current = true; setShowJump(false); scrollToBottom(true); }}>
          <ArrowDown size={13} /> {t("backToBottom")}
        </button>
      )}

      {/* Composer（共享组件，session 停靠形态） */}
      <div className="composer-wrap">
        {koahExchange && (
          <div className="composer-ad-slot">
            <KoahAd
              messageId={koahExchange.messageId}
              question={koahExchange.question}
              answer={koahExchange.answer}
              conversationId={sessionId}
            />
          </div>
        )}
        <div className="composer-inner">
          {/* 排队内联提示（替代「已加入队列」toast）：队列非空即显示，出队自动消失 */}
          {queuedCount > 0 && (
            <div className="flex items-center gap-1.5 px-3 pb-1 text-[11px] text-text-muted" role="status">
              <Loader2 size={11} className="animate-spin" aria-hidden="true" />
              <span>{t("queuedFollowUps", { count: queuedCount })}</span>
            </div>
          )}
          <TaskComposer
            mode={agentMode === "dev" ? "code" : "chat"}
            variant="session"
            value={input}
            onValueChange={setInput}
            onSend={handleComposerSend}
            onStop={async () => {
              try { await interruptSession(sessionId); } finally { setIsStreaming(false); setLiveStage("idle"); }
            }}
            isStreaming={sessionBusy}
            disabled={isOffline || sessionLoading || !threadId}
            canSend={canSend}
            placeholder={t("sendPlaceholder")}
            attachments={contextAttachments}
            onRemoveAttachment={removeAttachment}
            onAttach={async () => {
              try {
                const selected = await openDialog({ multiple: true, directory: false });
                const paths = Array.isArray(selected) ? selected : selected ? [selected] : [];
                paths.forEach((path) => addAttachment({ id: `file:${path}`, type: "file", label: path.split(/[\\/]/).pop() ?? path, path }));
              } catch { /* browser preview or cancelled picker */ }
            }}
            models={models}
            providers={providers}
            selectedModelId={selectedModelId}
            onSelectModel={setSelectedModelId}
            onConfigureModels={openModelSettings}
            contextUsage={contextUsage}
            onCompactContext={handleCompactContext}
            contextBar={contextInfo && contextUsage ? (
              <div className="composer-context">
                {/* 「N tokens」文案已移除（§8）：真实消耗在各 turn 底部信息栏，
                    此处只保留上下文占用圆环与压缩/截断提示，避免两种数字打架。
                    圆环数值与模型信息面板同源（contextUsage），口径一致。 */}
                {contextInfo.used_summary && <span>({t("compacted")})</span>}
                {!!contextInfo.truncated_items && contextInfo.truncated_items > 0 && (
                  <span style={{ color: "var(--warning)" }}>({contextInfo.truncated_items} {t("truncated")})</span>
                )}
                <ContextUsageRing
                  usedTokens={contextUsage.usedTokens}
                  windowTokens={contextUsage.windowTokens}
                />
              </div>
            ) : undefined}
            leadingControls={<PermissionModeMenu />}
            trailingControls={<ThinkingMenu />}
          />
        </div>
      </div>
    </div>
  );
}

function stringifyCompact(value: unknown): string {
  if (typeof value === "string") return value;
  try {
    return JSON.stringify(value, null, 2) ?? "";
  } catch {
    return String(value);
  }
}

/** Store 若已有 collaborationPoolId 则随 sendMessage 附带；字段未声明时静默跳过。 */
function collaborationPoolPayload(): { collaboration_pool_id?: string } {
  const value = (useAppStore.getState() as { collaborationPoolId?: unknown }).collaborationPoolId;
  return typeof value === "string" && value ? { collaboration_pool_id: value } : {};
}

function parseSlashCommand(trimmed: string): { command: string; rest: string } | null {
  if (!trimmed.startsWith("/")) return null;
  const match = trimmed.match(/^\/([^\s]+)(?:\s+([\s\S]*))?$/);
  if (!match) return null;
  return { command: match[1].toLowerCase(), rest: (match[2] ?? "").trim() };
}

function formatRoutedModel(routed: RoutedModel, fallback: string): string {
  const opaqueId = (value: string | null): value is string =>
    typeof value === "string" && (
      /^[0-9a-f]{8}-[0-9a-f]{4}-[1-5][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(value) ||
      /^[0-9a-f]{32}$/i.test(value)
    );
  const provider = routed.providerId && !opaqueId(routed.providerId) ? routed.providerId : null;
  const model = routed.modelId && !opaqueId(routed.modelId) ? routed.modelId : null;
  if (model === "kado") return FREE_MODEL_LABEL;
  if (provider && model) return `${provider}/${model}`;
  if (model) return model;
  if (provider) return provider;
  return fallback;
}

// ── 实时区域 ────────────────────────────────────────
function LiveTurn({ entries, notifyGrowth, view, routedModel }: {
  entries: LiveEntry[];
  version: number;
  notifyGrowth: () => void;
  view: TranscriptView;
  routedModel: RoutedModel | null;
}) {
  if (entries.length === 0 && !routedModel) return null;
  return (
    <>
      {routedModel && <RoutedModelRow routed={routedModel} />}
      {entries.map((entry) => {
        switch (entry.kind) {
          case "thinking":
            return <LiveThinkingRow key={entry.key} entry={entry} notifyGrowth={notifyGrowth} />;
          case "answer":
            return <LiveAnswerRow key={entry.key} entry={entry} notifyGrowth={notifyGrowth} />;
          case "tool":
            return <ToolRow key={entry.key} name={entry.name} args={entry.args} status={entry.status} error={entry.error} output={entry.output} />;
          case "task":
            return <LiveTaskBlock key={entry.key} entry={entry} notifyGrowth={notifyGrowth} defaultExpanded={view === "verbose"} />;
        }
      })}
    </>
  );
}

function RoutedModelRow({ routed }: { routed: RoutedModel }) {
  const { t } = useLocale();
  return (
    <div className="routed-model-row" role="status">
      <span>{formatRoutedModel(routed, t("permissionAuto"))}</span>
    </div>
  );
}

/** 流式思考行：单行低对比状态 + 实时计时；有内容时可展开实时查看 */
function LiveThinkingRow({ entry, notifyGrowth }: { entry: LiveThinking; notifyGrowth: () => void }) {
  const { t } = useLocale();
  const text = useTextBuffer(entry.buffer);
  const [expanded, setExpanded] = useState(false);
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    if (entry.completed) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [entry.completed]);

  useEffect(() => { notifyGrowth(); }, [text, notifyGrowth]);

  const seconds = entry.completed
    ? Math.max(1, Math.round((entry.durationMs ?? 0) / 1000))
    : Math.max(0, Math.round((now - entry.startedAtMs) / 1000));
  const hasContent = text.length > 0;
  const label = entry.completed ? t("thoughtForSeconds", { seconds }) : t("thinkingLive", { seconds });

  return (
    <div className="thinking-block">
      <button
        type="button"
        className="thinking-head"
        onClick={() => hasContent && setExpanded((value) => !value)}
        aria-expanded={hasContent ? expanded : undefined}
        disabled={!hasContent}
      >
        <span className={cn("thinking-glyph", !entry.completed && "is-live")} aria-hidden="true">✻</span>
        <span>{label}</span>
        {entry.truncated && <em className="thinking-truncated">{t("truncated")}</em>}
        {hasContent && (expanded ? <ChevronDown size={12} className="thinking-chevron" /> : <ChevronRight size={12} className="thinking-chevron" />)}
      </button>
      {expanded && hasContent && <div className="thinking-content">{text}</div>}
    </div>
  );
}

/** 流式正文：markdown 渲染 + 末尾光标点 */
function LiveAnswerRow({ entry, notifyGrowth }: { entry: LiveAnswer; notifyGrowth: () => void }) {
  const text = useTextBuffer(entry.buffer);
  useEffect(() => { notifyGrowth(); }, [text, notifyGrowth]);
  if (!text) return null;
  return (
    <div className="msg-row">
      <div className="msg-ai">
        <RichText text={text} streaming />
      </div>
    </div>
  );
}

/** 子代理任务块：嵌套时间线，默认折叠，头部为代理 + 标题 + 状态 */
function LiveTaskBlock({ entry, notifyGrowth, defaultExpanded }: { entry: LiveTask; notifyGrowth: () => void; defaultExpanded: boolean }) {
  const { t } = useLocale();
  const text = useTextBuffer(entry.buffer);
  const [expanded, setExpanded] = useState(defaultExpanded);
  useEffect(() => { notifyGrowth(); }, [text, notifyGrowth]);

  const durationSeconds = entry.completedAtMs ? Math.max(1, Math.round((entry.completedAtMs - entry.startedAtMs) / 1000)) : null;

  return (
    <SubagentBlock
      title={entry.title}
      status={entry.status}
      summary={entry.status !== "running" && durationSeconds != null
        ? `${durationSeconds}s${entry.usage ? ` · ${t("tokensInOut", { input: entry.usage.input_tokens.toLocaleString(), output: entry.usage.output_tokens.toLocaleString() })}` : ""}`
        : null}
      expanded={expanded}
      onToggle={() => setExpanded((value) => !value)}
      error={entry.error}
    >
      {text && <div className="subagent-message"><RichText text={text} streaming={entry.status === "running"} /></div>}
    </SubagentBlock>
  );
}

function SubagentBlock({ title, status, summary, expanded, onToggle, error, children }: {
  title: string;
  status: "running" | "completed" | "failed";
  summary: string | null;
  expanded: boolean;
  onToggle: () => void;
  error: string | null;
  children?: React.ReactNode;
}) {
  // 状态由 Bot 图标颜色承载（失败红 / 完成 muted），运行中换 Loader2 转圈；
  // 不展示内部代理 ID 之类的技术标识
  return (
    <section className={cn("subagent-block", `is-${status}`)}>
      <button type="button" className="subagent-head" onClick={onToggle} aria-expanded={expanded}>
        {status === "running"
          ? <Loader2 size={13} className="subagent-status-icon animate-spin" aria-hidden="true" />
          : <Bot size={13} className={cn("subagent-status-icon", status === "failed" && "is-failed")} aria-hidden="true" />}
        <strong>{title}</strong>
        {summary && <em>{summary}</em>}
        {/* chevron 常态隐藏，hover / 键盘聚焦 / 展开态浮现（与思考块同模式） */}
        {expanded ? <ChevronDown size={12} className="subagent-chevron" /> : <ChevronRight size={12} className="subagent-chevron" />}
      </button>
      {expanded && (
        <div className="subagent-body">
          {children}
          {error && <div className="subagent-error">{error}</div>}
        </div>
      )}
    </section>
  );
}

function reviewActionLabel(action: string, t: (key: string) => string): string {
  const lower = action.toLowerCase();
  if (lower === "approved" || lower === "approve") return t("approvedByUser");
  if (lower === "rejected" || lower === "reject") return t("reject");
  if (lower === "rework_requested" || lower === "rework") return t("needsAttention");
  return action;
}

/** 评审卡：仅在收到 task_review 事件后渲染；无事件不占位 */
function ReviewCard({ review }: { review: ReviewCardData }) {
  const { t } = useLocale();
  const action = review.action ? reviewActionLabel(review.action, t) : t("unknown");
  return (
    <section className="review-card" aria-label={t("roleReviewer")}>
      <div className="review-card-label">{t("roleReviewer")}</div>
      <div className="review-card-row">
        <strong>{action}</strong>
      </div>
      {review.feedback && <p className="review-card-feedback">{review.feedback}</p>}
    </section>
  );
}

/** 错误 / 中断 / 重连中的紧凑行（错误行与持久化错误 Item 共用同一文档流内结构） */
function NoticeRow({ kind, message, attempt, max, onRetry, onFork }: { kind: "error" | "interrupted" | "reconnecting"; message: string | null; attempt?: number; max?: number; onRetry?: () => void; onFork?: () => void }) {
  const { t } = useLocale();
  if (kind === "reconnecting") {
    // §6：先重连再报错——旋转图标 + 「正在重新连接 n/5」，无重试按钮（自动重试中）
    return (
      <div className="timeline-reconnecting" role="status">
        <Loader2 size={13} className="animate-spin" aria-hidden="true" />
        <span>{t("reconnectingAttempt", { attempt: attempt ?? 1, max: max ?? 5 })}</span>
      </div>
    );
  }
  if (kind === "interrupted") {
    return <div className="timeline-interrupted">{t("responseInterrupted")}</div>;
  }
  return <PersistedErrorRow code={null} message={message} onRetry={onRetry} onFork={onFork} />;
}

/** 当前会话协作任务：真实 teamSnapshot，无任务不渲染；勾选仅 completed */
function PlanCard({ tasks }: { tasks: AgentTask[] }) {
  const { t } = useLocale();
  return (
    <section className="plan-card" aria-label={t("tasks")}>
      <div className="plan-card-label">{t("tasks")}</div>
      {tasks.map((task) => {
        const completed = task.status === "completed";
        const failed = task.status === "failed";
        const running = task.status === "running";
        const inputTokens = task.usage?.input_tokens ?? 0;
        const outputTokens = task.usage?.output_tokens ?? 0;
        const hasTokens = inputTokens > 0 || outputTokens > 0;
        return (
          <div key={task.id} className={cn("plan-card-row", `is-${task.status}`)}>
            {/* 状态图标：完成 ✓ / 失败 ✗ / 运行 Loader2 / 待办空心圆（彩色圆点已废弃） */}
            <span className={cn("plan-card-icon", `is-${task.status}`)} aria-hidden="true">
              {completed ? <Check size={12} />
                : failed ? <X size={12} />
                : running ? <Loader2 size={12} className="animate-spin" />
                : <Circle size={9} />}
            </span>
            <strong>{task.title}</strong>
            {hasTokens && (
              <em>{t("tokensInOut", { input: inputTokens.toLocaleString(), output: outputTokens.toLocaleString() })}</em>
            )}
          </div>
        );
      })}
    </section>
  );
}

// ── 持久化时间线 ────────────────────────────────────
type TimelineNode =
  | { type: "item"; item: Item }
  | { type: "toolGroup"; key: string; rows: Array<{ call: Item | null; result: Item | null }> };

function buildTimeline(items: Item[], view: TranscriptView): TimelineNode[] {
  const visible = items.filter((item) => shouldShowItem(item, view));
  const nodes: TimelineNode[] = [];
  let index = 0;
  while (index < visible.length) {
    const item = visible[index];
    if (item.kind === "tool_call" || item.kind === "tool_result") {
      const rows: Array<{ call: Item | null; result: Item | null }> = [];
      while (index < visible.length && (visible[index].kind === "tool_call" || visible[index].kind === "tool_result")) {
        if (visible[index].kind === "tool_call") {
          const call = visible[index];
          const result = visible[index + 1]?.kind === "tool_result" ? visible[index + 1] : null;
          rows.push({ call, result });
          index += result ? 2 : 1;
        } else {
          rows.push({ call: null, result: visible[index] });
          index += 1;
        }
      }
      nodes.push({ type: "toolGroup", key: `tools-${rows[0]?.call?.id ?? rows[0]?.result?.id ?? index}`, rows });
    } else {
      nodes.push({ type: "item", item });
      index += 1;
    }
  }
  return nodes;
}

function shouldShowItem(item: Item, view: TranscriptView): boolean {
  if (view === "summary") {
    return (item.role === "assistant" && item.kind === "message") || item.kind === "file_change";
  }
  return true;
}

function parseContent(item: Item): Record<string, unknown> {
  try {
    return JSON.parse(item.content_json) as Record<string, unknown>;
  } catch {
    return { text: item.content_json };
  }
}

// ── 上下文用量圆环（参考稿右下角「◔ 4%」）──
// 分母是所选模型的真实 context_window_tokens；模型未配置窗口大小时
// 不显示圆环（不伪造百分比），仅保留 token 计数文本。
function ContextUsageRing({ usedTokens, windowTokens }: { usedTokens: number; windowTokens: number | null }) {
  const { t } = useLocale();
  if (!windowTokens || windowTokens <= 0) return null;
  const percent = Math.min(100, Math.round((usedTokens / windowTokens) * 100));
  const radius = 5;
  const circumference = 2 * Math.PI * radius;
  const tone = percent >= 90 ? "is-danger" : percent >= 75 ? "is-warning" : "";
  return (
    <span
      className={cn("context-usage-ring", tone)}
      title={`${t("contextWindow")}: ${usedTokens.toLocaleString()} / ${windowTokens.toLocaleString()}`}
    >
      <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true">
        <circle className="context-usage-ring-track" cx="7" cy="7" r={radius} fill="none" strokeWidth="2" />
        <circle
          className="context-usage-ring-fill"
          cx="7"
          cy="7"
          r={radius}
          fill="none"
          strokeWidth="2"
          strokeLinecap="round"
          strokeDasharray={circumference}
          strokeDashoffset={circumference * (1 - percent / 100)}
          transform="rotate(-90 7 7)"
        />
      </svg>
      <em>{percent}%</em>
    </span>
  );
}

// ── Composer 的权限模式菜单（沿用全局 store 状态） ──
// 原会话头部「更多」菜单已移除；权限模式是真实功能且设置页无等价入口
// （设置→权限区只有工作区信任 / 工具白名单），故迁至 Composer 行内保留唯一入口。
// 视图模式不在此重复：原生 View 菜单与 Ctrl+O 快捷键已覆盖三档切换。
function PermissionModeMenu() {
  const { t } = useLocale();
  const permissionMode = useAppStore((s) => s.permissionMode);
  const setPermissionMode = useAppStore((s) => s.setPermissionMode);

  const permLabels: Record<PermissionMode, string> = {
    ask: t("permissionAsk"),
    auto_accept: t("permissionAutoAccept"),
    plan: t("permissionPlan"),
    auto: t("permissionAuto"),
    bypass: t("permissionBypass"),
  };

  return (
    <DropdownMenu>
      {/* is-<mode> 类驱动 SVG 着色（规则在 composer.css）：颜色即当前授权风险等级 */}
      <DropdownMenuTrigger asChild>
        <button type="button" className={cn("monolith-code-text-action", `is-${permissionMode}`)} aria-label={t("permissionMode")} title={t("permissionMode")}>
          <Shield size={13} aria-hidden="true" />
          <span>{permLabels[permissionMode]}</span>
          <ChevronDown size={11} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="monolith-composer-menu w-44">
        {(["ask"] as PermissionMode[]).map((mode) => (
          <DropdownMenuItem key={mode} className="monolith-composer-menu-item" onSelect={() => setPermissionMode(mode)}>
            <span>{permLabels[mode]}</span>
            {mode === permissionMode && <Check size={13} className="ml-auto" />}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

// ── Composer 的思考配置菜单（沿用现有真实配置状态） ──
const THINKING_EFFORTS = ["low", "medium", "high"] as const;

function ThinkingMenu() {
  const { t } = useLocale();
  const thinkingEnabled = useAppStore((s) => s.thinkingEnabled);
  const thinkingEffort = useAppStore((s) => s.thinkingEffort);
  const setThinkingEnabled = useAppStore((s) => s.setThinkingEnabled);
  const setThinkingEffort = useAppStore((s) => s.setThinkingEffort);

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className={cn("monolith-code-text-action", thinkingEnabled && "is-on")}
          aria-label={`${t("reasoningEffort")}: ${t(`${thinkingEffort}Effort`)}`}
          title={t("reasoningEffort")}
        >
          <span>{t(`${thinkingEffort}Effort`)}</span>
          <ChevronDown size={11} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="monolith-composer-menu w-56">
        <DropdownMenuItem className="monolith-composer-menu-item" onSelect={(e) => e.preventDefault()} onClick={() => setThinkingEnabled(!thinkingEnabled)}>
          <Brain size={14} className="text-text-muted" />
          <span className="flex-1">{t("thinking")}</span>
          <Switch checked={thinkingEnabled} tabIndex={-1} className="pointer-events-none" />
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuLabel className="monolith-composer-menu-label">{t("thinkingEffort")}</DropdownMenuLabel>
        {THINKING_EFFORTS.map((effort) => (
          <DropdownMenuItem
            key={effort}
            className="monolith-composer-menu-item"
            disabled={!thinkingEnabled}
            onClick={() => {
              setThinkingEnabled(true);
              setThinkingEffort(effort);
            }}
          >
            <span className="truncate">{t(`${effort}Effort`)}</span>
            {thinkingEffort === effort && thinkingEnabled && <span className="ml-auto">✓</span>}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

// ── 「正在生成」状态行 ────────────────────────────────
// 已发送但未收到任何可展示事件的过渡期：马赛克 spinner + 「处理中 · Ns」。
// 计时从组件挂载起自增（与 LiveThinkingRow 的计时同款写法）。
function TurnStatusRow() {
  const { t } = useLocale();
  const [startedAt] = useState(() => Date.now());
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);

  const seconds = Math.max(0, Math.round((now - startedAt) / 1000));
  return (
    <div className="turn-status-row" role="status">
      <MosaicSpinner size={12} />
      <span>{t("workingLive", { seconds })}</span>
    </div>
  );
}

// ── 工具行（Claude Code 两级结构：图标 动词(目标) 主行 + ⎿ 结果摘要行；非写类可展开详情） ──
type ToolKind = "read" | "edit" | "run" | "search" | "list" | "git" | "other";

/** 工具类别 → 语义 SVG 图标（彩色状态圆点已废弃，状态由图标颜色/旋转表达） */
const TOOL_KIND_ICONS: Record<ToolKind, typeof Wrench> = {
  read: FileText,
  edit: Pencil,
  run: SquareTerminal,
  search: Search,
  list: FolderOpen,
  git: GitBranch,
  other: Wrench,
};

function toolSummary(name: string, args: unknown): { verb: string; target: string; kind: ToolKind } {
  const record = (args && typeof args === "object" ? args : {}) as Record<string, unknown>;
  const firstString = (...keys: string[]): string => {
    for (const key of keys) {
      const value = record[key];
      if (typeof value === "string" && value) return value;
    }
    const fallback = Object.values(record).find((value) => typeof value === "string" && value);
    return typeof fallback === "string" ? fallback : "";
  };
  const lower = name.toLowerCase();
  if (lower.includes("read")) return { verb: translate("toolVerbRead"), target: firstString("path", "file", "file_path"), kind: "read" };
  if (lower.includes("write") || lower.includes("patch") || lower.includes("edit")) return { verb: translate("toolVerbEdit"), target: firstString("path", "file", "file_path"), kind: "edit" };
  if (lower.includes("shell") || lower.includes("exec") || lower.includes("run") || lower.includes("command")) return { verb: translate("toolVerbRun"), target: firstString("command", "cmd"), kind: "run" };
  if (lower.includes("search") || lower.includes("grep")) return { verb: translate("toolVerbSearch"), target: firstString("query", "pattern"), kind: "search" };
  if (lower.includes("list") || lower.includes("dir")) return { verb: translate("toolVerbList"), target: firstString("path", "directory"), kind: "list" };
  if (lower.startsWith("git")) return { verb: "Git", target: name.replace(/^git[_-]?/, ""), kind: "git" };
  return { verb: name, target: firstString("path", "query", "command"), kind: "other" };
}

function isWriteLikeTool(name: string): boolean {
  const lower = name.toLowerCase();
  return lower.includes("write") || lower.includes("patch") || lower.includes("edit");
}

/** 工具目标是否像可打开的文件路径（排除命令行、URL、纯查询词） */
function looksLikeFilePath(target: string): boolean {
  const trimmed = target.trim().replace(/^["']|["']$/g, "");
  if (!trimmed || trimmed.includes("\n")) return false;
  if (/^[a-z][a-z0-9+.-]*:/i.test(trimmed) && !/^[A-Za-z]:[\\/]/.test(trimmed)) return false;
  if (/\s(-{1,2}\w|&&|\||[<>])/.test(trimmed)) return false;
  if (/^[A-Za-z]:[\\/]/.test(trimmed) || trimmed.startsWith("\\\\") || trimmed.startsWith("/") || trimmed.startsWith("./") || trimmed.startsWith(".\\")) return true;
  if (trimmed.includes("/") || trimmed.includes("\\")) return true;
  return /\.[A-Za-z0-9]{1,8}$/.test(trimmed) && !trimmed.includes(" ");
}

function resolveToolPath(target: string, workspacePath: string | null): string {
  const trimmed = target.trim().replace(/^["']|["']$/g, "");
  if (/^[A-Za-z]:[\\/]/.test(trimmed) || trimmed.startsWith("/") || trimmed.startsWith("\\\\")) return trimmed;
  if (!workspacePath) return trimmed;
  const sep = workspacePath.includes("\\") ? "\\" : "/";
  return `${workspacePath.replace(/[\\/]+$/, "")}${sep}${trimmed.replace(/^[\\/]+/, "")}`;
}

function languageForToolPath(path: string): string {
  const ext = (path.split(/[\\/]/).pop() ?? "").split(".").pop()?.toLowerCase() ?? "";
  switch (ext) {
    case "rs": return "rust";
    case "ts":
    case "tsx": return "typescript";
    case "js":
    case "jsx": return "javascript";
    case "json": return "json";
    case "toml": return "toml";
    case "py": return "python";
    case "go": return "go";
    case "md": return "markdown";
    case "css": return "css";
    case "html": return "html";
    case "yaml":
    case "yml": return "yaml";
    case "sql": return "sql";
    case "sh": return "shell";
    default: return "plaintext";
  }
}

function splitPathRef(raw: string): { path: string; line: number | null; column: number | null } {
  const trimmed = raw.trim().replace(/^["'`]+|["'`]+$/g, "");
  const match = trimmed.match(/^(.*):(\d+)(?::(\d+))?$/);
  if (!match) return { path: trimmed, line: null, column: null };
  return {
    path: match[1],
    line: Number(match[2]),
    column: match[3] ? Number(match[3]) : 1,
  };
}

function isUrlLike(value: string): boolean {
  return /^[a-z][a-z0-9+.-]*:/i.test(value) && !/^[A-Za-z]:[\\/]/.test(value);
}

/** Markdown 正文里的工作区风格路径：必须带分隔符或 `:line`，排除 URL 与单词。 */
function isMarkdownFileRef(raw: string): boolean {
  const { path, line } = splitPathRef(raw);
  if (!path || path.includes("\n") || isUrlLike(path) || isUrlLike(raw)) return false;
  const hasSlash = path.includes("/") || path.includes("\\");
  if (!hasSlash && line == null) return false;
  if (!hasSlash) return /\.[A-Za-z0-9]{1,8}$/.test(path) && !path.includes(" ");
  return looksLikeFilePath(path);
}

const FILE_REF_RE = /(?:[A-Za-z]:[\\/]|\/|\.{1,2}[\\/]|[A-Za-z0-9_.-]+[\\/])[A-Za-z0-9_./\\-]*\.[A-Za-z0-9]{1,8}(?::\d+(?::\d+)?)?|[A-Za-z0-9_.-]+\.[A-Za-z0-9]{1,8}:\d+(?::\d+)?/g;

function splitFilePathParts(value: string): Array<{ text: string; path: boolean }> {
  // Avoid expensive unanchored path matching for long or path-free tokens.
  if (value.length > 2048 || !/[\\/:]/.test(value)) return [{ text: value, path: false }];
  const parts: Array<{ text: string; path: boolean }> = [];
  let cursor = 0;
  const pattern = new RegExp(FILE_REF_RE.source, FILE_REF_RE.flags);
  for (const match of value.matchAll(pattern)) {
    const start = match.index ?? 0;
    const tokenStart = value.lastIndexOf(" ", start) + 1;
    const prefix = value.slice(tokenStart, start);
    if (isUrlLike(prefix) || prefix.endsWith("://") || (start >= 3 && value.slice(start - 3, start) === "://")) {
      continue;
    }
    if (!isMarkdownFileRef(match[0])) continue;
    if (start > cursor) parts.push({ text: value.slice(cursor, start), path: false });
    parts.push({ text: match[0], path: true });
    cursor = start + match[0].length;
  }
  if (cursor < value.length) parts.push({ text: value.slice(cursor), path: false });
  return parts;
}

function openWorkspaceFile(raw: string, inspectorTab: "files" | "diff" = "files"): void {
  const { path: relative, line, column } = splitPathRef(raw);
  const workspacePath = useAppStore.getState().workspacePath;
  const path = resolveToolPath(relative, workspacePath);
  const nameFromPath = path.split(/[\\/]/).pop() ?? path;
  useAppStore.getState().setInspectorTab(inspectorTab);
  void readFileContent(path).then((content) => {
    useAppStore.getState().openTab({
      id: path,
      path,
      name: nameFromPath,
      isDirty: false,
      content,
      originalContent: content,
      language: languageForToolPath(path),
      cursor: line != null ? { line, column: column ?? 1 } : undefined,
    });
  }).catch((cause) => {
    const message = cause instanceof Error ? cause.message : String(cause);
    useAppStore.getState().notify("error", message || translate("failed"));
  });
}

function FilePathLink({ raw, label }: { raw: string; label?: string }) {
  const { t } = useLocale();
  return (
    <button
      type="button"
      className="md-file-ref"
      title={t("openInEditor")}
      aria-label={`${t("openInEditor")}: ${raw}`}
      onClick={(event) => {
        event.preventDefault();
        event.stopPropagation();
        openWorkspaceFile(raw, "files");
      }}
    >
      {label ?? raw}
    </button>
  );
}

function FilePathText({ value }: { value: string }) {
  const parts = splitFilePathParts(value);
  if (parts.length === 1 && !parts[0].path) return <>{value}</>;
  return (
    <>
      {parts.map((part, index) => (
        part.path ? <FilePathLink key={index} raw={part.text} /> : <span key={index}>{part.text}</span>
      ))}
    </>
  );
}

// ── 工具摘要提取（纯函数，导出供单测）────────────────
// 输出常是 stringifyCompact 后的 JSON：必须解析回结构再提取「人话」，
// 绝不把 "{"、"[" 这类裸结构符号当摘要展示。

/** 结构化输出里承载正文的常见键（按优先级递归探测） */
const BRIEF_TEXT_KEYS = ["text", "content", "output", "stdout", "message", "summary", "result", "data", "value", "body"] as const;
/** 失败摘要优先探测的键 */
const BRIEF_ERROR_KEYS = ["error", "stderr", "message", "detail", "reason"] as const;
/** 条目数组的常见键（列表 / 搜索结果） */
const BRIEF_LIST_KEYS = ["entries", "files", "items", "paths", "results", "matches"] as const;
/** 仅由 JSON 结构符号组成的行（"{"、"}]," 等）没有信息量 */
const BARE_STRUCTURAL_LINE_RE = /^[{}[\]()"'`,:;\s]*$/;

/** 首个有信息量的非空行；全是结构符号时返回 null */
function firstMeaningfulLine(text: string): string | null {
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (line && !BARE_STRUCTURAL_LINE_RE.test(line)) return line;
  }
  return null;
}

/** 形如 JSON 的输出才解析（stringifyCompact 的对象/数组产物）；其余走纯文本路径 */
function tryParseStructured(raw: string): unknown {
  const trimmed = raw.trim();
  if (!trimmed.startsWith("{") && !trimmed.startsWith("[")) return undefined;
  try { return JSON.parse(trimmed); } catch { return undefined; }
}

/** 深度受限地收集结构里的候选正文字符串（优先级键在前，兜底任意字符串值） */
function collectBriefCandidates(value: unknown, depth = 0, bucket: string[] = []): string[] {
  if (value == null || depth > 3 || bucket.length >= 6) return bucket;
  if (typeof value === "string") {
    if (value.trim()) bucket.push(value);
    return bucket;
  }
  if (Array.isArray(value)) {
    for (const element of value) {
      collectBriefCandidates(element, depth + 1, bucket);
      if (bucket.length >= 6) break;
    }
    return bucket;
  }
  if (typeof value !== "object") return bucket;
  const record = value as Record<string, unknown>;
  for (const key of BRIEF_TEXT_KEYS) {
    if (key in record) collectBriefCandidates(record[key], depth + 1, bucket);
    if (bucket.length >= 6) return bucket;
  }
  for (const [key, candidate] of Object.entries(record)) {
    if (bucket.length >= 6) return bucket;
    if (typeof candidate === "string" && candidate.trim() && !(BRIEF_TEXT_KEYS as readonly string[]).includes(key)) bucket.push(candidate);
  }
  return bucket;
}

/** 结构 → 人话首行；提不出返回 null */
function extractBriefText(value: unknown): string | null {
  for (const candidate of collectBriefCandidates(value)) {
    const line = firstMeaningfulLine(candidate);
    if (line) return line;
  }
  return null;
}

/** 结构 → 完整正文字符串（读取类按行计数用）；提不出返回 null */
function extractBriefSource(value: unknown): string | null {
  return collectBriefCandidates(value)[0] ?? null;
}

function countTextLines(text: string): number {
  const trimmed = text.trimEnd();
  return trimmed ? trimmed.split("\n").length : 0;
}

function briefBaseName(path: string): string {
  return path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
}

/** 条目 → 显示名：字符串首行或对象的 name/path/file/title */
function briefEntryLabel(entry: unknown): string | null {
  if (typeof entry === "string") return firstMeaningfulLine(entry);
  if (entry && typeof entry === "object" && !Array.isArray(entry)) {
    const record = entry as Record<string, unknown>;
    for (const key of ["name", "path", "file", "title"]) {
      const value = record[key];
      if (typeof value === "string" && value.trim()) return value.trim();
    }
  }
  return extractBriefText(entry);
}

/** 数组 → 「N 项 · 首条目」；空数组返回 null */
function briefFromArray(values: unknown[]): string | null {
  if (values.length === 0) return null;
  const count = translate("toolBriefItems", { count: values.length });
  const first = briefEntryLabel(values[0]);
  return first ? `${count} · ${first}` : count;
}

/** 对象/数组的通用语义摘要：shell 形态 → diff 统计 → 行数 → 条目数组 → 文件名 → 正文首行 */
function briefFromStructured(parsed: unknown): string | null {
  if (Array.isArray(parsed)) return briefFromArray(parsed);
  if (!parsed || typeof parsed !== "object") return null;
  const record = parsed as Record<string, unknown>;
  // shell / exec 形态：stdout 首个有效行；空 stdout 按 exit code 给语义
  if ("stdout" in record || "exit_code" in record || "stderr" in record) {
    const stdout = typeof record.stdout === "string" ? firstMeaningfulLine(record.stdout) : null;
    if (stdout) return stdout;
    const exitCode = typeof record.exit_code === "number" ? record.exit_code : null;
    if (exitCode === 0) return translate("eventDone");
    if (exitCode != null) return translate("toolBriefExit", { code: exitCode });
    const stderr = typeof record.stderr === "string" ? firstMeaningfulLine(record.stderr) : null;
    if (stderr) return stderr;
  }
  if (typeof record.added === "number" || typeof record.removed === "number") {
    return `+${typeof record.added === "number" ? record.added : 0} -${typeof record.removed === "number" ? record.removed : 0}`;
  }
  if (Array.isArray(record.lines)) return translate("toolBriefLines", { count: record.lines.length });
  if (typeof record.line_count === "number") return translate("toolBriefLines", { count: record.line_count });
  for (const key of BRIEF_LIST_KEYS) {
    const value = record[key];
    if (Array.isArray(value)) return briefFromArray(value);
  }
  if (typeof record.path === "string" && record.path.trim()) return briefBaseName(record.path.trim());
  return extractBriefText(record);
}

/** 失败摘要：error/stderr/message 等键优先，其次 exit code，最后任意正文 */
function briefFromFailure(raw: string | null): string | null {
  if (!raw) return null;
  const parsed = tryParseStructured(raw);
  if (parsed === undefined) return firstMeaningfulLine(raw);
  if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
    const record = parsed as Record<string, unknown>;
    for (const key of BRIEF_ERROR_KEYS) {
      const line = extractBriefText(record[key] ?? null);
      if (line) return line;
    }
    const exitCode = typeof record.exit_code === "number" ? record.exit_code : null;
    if (exitCode != null && exitCode !== 0) return translate("toolBriefExit", { code: exitCode });
  }
  return extractBriefText(parsed);
}

/** 摘要行内容：按工具类型 + 输出结构生成一行「不点开也知道结果如何」的概览；返回 null 时不渲染 */
export function toolBrief(
  name: string,
  status: "running" | "ok" | "failed" | "norecord",
  output: string | null,
  error: string | null,
): { text: string; failed: boolean } | null {
  if (status === "running") return null;
  // 失败：错误摘要（无 error 时退回 output 提取），柔和 danger 色由 CSS 承担
  if (status === "failed") {
    const line = briefFromFailure(error) ?? briefFromFailure(output);
    return line ? { text: truncateText(line, 96), failed: true } : null;
  }
  if (!output) return null;
  const done = (text: string | null): { text: string; failed: boolean } | null =>
    text ? { text: truncateText(text, 96), failed: false } : null;
  const parsed = tryParseStructured(output);
  const lower = name.toLowerCase();

  // 读取类：报正文行数 —— line_count / lines 优先，其次正文键计行；
  // 无正文键的结果对象（success/path 等元数据）走通用摘要；纯文本按原样计行
  if (lower.includes("read")) {
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      const record = parsed as Record<string, unknown>;
      if (typeof record.line_count === "number") return done(translate("toolBriefLines", { count: record.line_count }));
      if (Array.isArray(record.lines)) return done(translate("toolBriefLines", { count: record.lines.length }));
      for (const key of BRIEF_TEXT_KEYS) {
        if (key in record) {
          const source = extractBriefSource(record[key]);
          if (source) return done(translate("toolBriefLines", { count: countTextLines(source) }));
        }
      }
      if ("success" in record || "ok" in record || "path" in record || "exit_code" in record) {
        return done(briefFromStructured(parsed));
      }
    }
    // 纯文本（含恰好是合法 JSON 的文件内容）：行数即文件行数
    return done(translate("toolBriefLines", { count: countTextLines(output) }));
  }

  // 写入 / 编辑类：diff 统计「+A -R」→ 文件名 → 「已更新」
  if (lower.includes("write") || lower.includes("patch") || lower.includes("edit")) {
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      const record = parsed as Record<string, unknown>;
      if (typeof record.added === "number" || typeof record.removed === "number") {
        return done(`+${typeof record.added === "number" ? record.added : 0} -${typeof record.removed === "number" ? record.removed : 0}`);
      }
      if (typeof record.path === "string" && record.path.trim()) return done(briefBaseName(record.path.trim()));
    }
    return done(translate("toolBriefUpdated"));
  }

  // 搜索类：结构化数组按条数报「N 处匹配」；纯文本多行按行数、单行直出
  if (lower.includes("search") || lower.includes("grep")) {
    if (parsed !== undefined) {
      if (Array.isArray(parsed)) return done(translate("toolBriefMatches", { count: parsed.length }));
      if (parsed && typeof parsed === "object") {
        const record = parsed as Record<string, unknown>;
        for (const key of BRIEF_LIST_KEYS) {
          const value = record[key];
          if (Array.isArray(value)) return done(translate("toolBriefMatches", { count: value.length }));
        }
        if (typeof record.count === "number") return done(translate("toolBriefMatches", { count: record.count }));
      }
      return done(extractBriefText(parsed));
    }
    const lines = output.split("\n").map((line) => line.trim()).filter((line) => line && !BARE_STRUCTURAL_LINE_RE.test(line));
    if (lines.length > 1) return done(translate("toolBriefMatches", { count: lines.length }));
    return done(lines[0] ?? null);
  }

  // 列出类：条目数 + 首条目名（「N · 首条目」）
  if (lower.includes("list") || lower.includes("dir")) {
    if (parsed !== undefined) {
      if (Array.isArray(parsed)) return done(briefFromArray(parsed));
      if (parsed && typeof parsed === "object") {
        const record = parsed as Record<string, unknown>;
        for (const key of BRIEF_LIST_KEYS) {
          const value = record[key];
          if (Array.isArray(value)) return done(briefFromArray(value));
        }
      }
      return done(briefFromStructured(parsed));
    }
    const lines = output.split("\n").map((line) => line.trim()).filter((line) => line && !BARE_STRUCTURAL_LINE_RE.test(line));
    return done(briefFromArray(lines));
  }

  // 其余（shell / git / MCP…）：结构化走语义摘要，纯文本取首个有信息量的行
  if (parsed !== undefined) return done(briefFromStructured(parsed));
  return done(firstMeaningfulLine(output));
}

/** 从写类工具的 output/args JSON 提取 added/removed 行数统计（导出供单测） */
export function extractDiffStats(...sources: Array<string | null>): { added: number; removed: number } | null {
  for (const raw of sources) {
    if (!raw) continue;
    const parsed = tryParseStructured(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) continue;
    const record = parsed as Record<string, unknown>;
    const added = typeof record.added === "number" ? record.added : null;
    const removed = typeof record.removed === "number" ? record.removed : null;
    if (added != null || removed != null) return { added: added ?? 0, removed: removed ?? 0 };
  }
  return null;
}

/** 写类工具 / 文件变更共用的紧凑编辑行（参考稿「已编辑 file.tex +21 -11」形态）：
 *  铅笔图标 + 「已编辑」 + 文件名 + ±行数；被修改的代码内容不进对话流，
 *  点击整行打开右栏 diff。失败态例外：红色调 + 一行错误摘要。 */
function EditRow({ path, added, removed, status, errorText, onOpen }: {
  path: string;
  added: number | null;
  removed: number | null;
  status: "running" | "ok" | "failed" | "norecord";
  errorText: string | null;
  onOpen?: (event: MouseEvent) => void;
}) {
  const { t } = useLocale();
  const fileName = path ? briefBaseName(path) : "";
  const IconComp = status === "running" ? Loader2 : Pencil;
  return (
    <div className={cn("tool-row is-edit", `is-${status}`)}>
      <button
        type="button"
        className="tool-edit-row"
        onClick={onOpen}
        disabled={!onOpen}
        title={path || undefined}
        aria-label={fileName ? `${t("editedFile")}: ${fileName}` : t("editedFile")}
      >
        <IconComp size={13} className={cn("tool-row-icon", status === "running" && "animate-spin")} aria-hidden="true" />
        <span className="tool-edit-label">{status === "ok" ? t("editedFile") : t("toolVerbEdit")}</span>
        {fileName && <code className="tool-edit-name">{fileName}</code>}
        {(added != null || removed != null) && (
          <span className="tool-edit-stats">
            <em>+{added ?? 0}</em>
            <i>-{removed ?? 0}</i>
          </span>
        )}
      </button>
      {status === "failed" && errorText && (
        <div className="tool-row-brief is-error is-static">
          <span className="tool-row-brief-mark" aria-hidden="true">⎿</span>
          <span className="tool-row-brief-text">{errorText}</span>
        </div>
      )}
    </div>
  );
}

function ToolRow({ name, args, status, error, output, defaultExpanded = false }: {
  name: string;
  args: string;
  /** norecord：持久化记录中无对应 tool_result，中性展示（muted-2 图标） */
  status: "running" | "ok" | "failed" | "norecord";
  error: string | null;
  output: string | null;
  defaultExpanded?: boolean;
}) {
  // 订阅语言切换：verb / brief 文案由模块级 translate 生成，需随语言即时刷新
  const { t } = useLocale();
  const [expanded, setExpanded] = useState(defaultExpanded);
  const setInspectorTab = useAppStore((s) => s.setInspectorTab);
  const openTab = useAppStore((s) => s.openTab);
  const workspacePath = useAppStore((s) => s.workspacePath);
  let parsedArgs: unknown = null;
  try { parsedArgs = args ? JSON.parse(args) : null; } catch { parsedArgs = null; }
  const { verb, target, kind } = toolSummary(name, parsedArgs);
  const writeLike = isWriteLikeTool(name);
  // 写类不提供内容展开（修改内容不暴露在对话里），详情仅限只读类工具
  const hasDetail = !writeLike && Boolean(args || output || error);
  const brief = writeLike ? null : toolBrief(name, status, output, error);
  const pathLike = Boolean(target && looksLikeFilePath(target));

  const openTarget = useCallback((event: MouseEvent) => {
    event.preventDefault();
    event.stopPropagation();
    if (!target) return;
    const path = resolveToolPath(target, workspacePath);
    const nameFromPath = path.split(/[\\/]/).pop() ?? path;
    setInspectorTab(isWriteLikeTool(name) ? "diff" : "files");
    void readFileContent(path).then((content) => {
      openTab({
        id: path,
        path,
        name: nameFromPath,
        isDirty: false,
        content,
        originalContent: content,
        language: languageForToolPath(path),
      });
    }).catch((cause) => {
      const message = cause instanceof Error ? cause.message : String(cause);
      useAppStore.getState().notify("error", message || t("failed"));
    });
  }, [name, openTab, setInspectorTab, t, target, workspacePath]);

  // 写类 → 紧凑编辑行：不暴露 args/output，点击整行打开右栏 diff
  if (writeLike) {
    const stats = extractDiffStats(output, args);
    const failText = status === "failed" ? (toolBrief(name, "failed", output, error)?.text ?? null) : null;
    return (
      <EditRow
        path={target}
        added={stats?.added ?? null}
        removed={stats?.removed ?? null}
        status={status}
        errorText={failText}
        onOpen={target ? openTarget : undefined}
      />
    );
  }

  const IconComp = status === "running" ? Loader2 : TOOL_KIND_ICONS[kind];
  return (
    <div className={cn("tool-row", `is-${status}`)}>
      {/* 状态靠语义图标颜色表达（成功 muted / 失败红 / 运行 Loader2 / 无记录 muted-2），不写状态文字 */}
      <div className="tool-row-head-row">
        <button type="button" className="tool-row-head" onClick={() => hasDetail && setExpanded((value) => !value)} aria-expanded={hasDetail ? expanded : undefined}>
          <IconComp size={13} className={cn("tool-row-icon", status === "running" && "animate-spin")} aria-hidden="true" />
          <span className="tool-row-verb">{verb}</span>
          {target && !pathLike && <code className="tool-row-target">({target})</code>}
        </button>
        {target && pathLike && (
          <button
            type="button"
            className="tool-row-target-btn"
            onClick={openTarget}
            title={t("openInEditor")}
            aria-label={`${t("openInEditor")}: ${target}`}
          >
            <code className="tool-row-target">({target})</code>
          </button>
        )}
      </div>
      {/* 折叠态摘要：⎿ 一行概览；点击同样展开完整详情（键盘路径走主行按钮，故移出 Tab 序） */}
      {!expanded && brief && (
        <button type="button" className={cn("tool-row-brief", brief.failed && "is-error")} onClick={() => hasDetail && setExpanded(true)} tabIndex={-1}>
          <span className="tool-row-brief-mark" aria-hidden="true">⎿</span>
          <span className="tool-row-brief-text">{brief.text}</span>
        </button>
      )}
      {expanded && hasDetail && (
        <div className="tool-row-detail">
          {args && <pre>{truncateText(args, 4000)}</pre>}
          {output && <pre>{truncateText(output, 4000)}</pre>}
          {error && <pre className="is-error">{truncateText(error, 4000)}</pre>}
        </div>
      )}
    </div>
  );
}

function truncateText(value: string, max: number): string {
  return value.length > max ? `${value.slice(0, max)}…` : value;
}

/** 连续工具调用聚合为一组紧凑行 */
const ToolRowGroup = memo(function ToolRowGroup({ rows, view }: { rows: Array<{ call: Item | null; result: Item | null }>; view: TranscriptView }) {
  return (
    <div className="tool-row-group">
      {rows.map((row, index) => {
        const call = row.call ? parseContent(row.call) : null;
        const result = row.result ? parseContent(row.result) : null;
        const name = (call && typeof call.name === "string" ? call.name : result && typeof result.name === "string" ? result.name : "tool");
        const args = call?.arguments != null ? stringifyCompact(call.arguments) : "";
        const success = result ? result.success === true : null;
        // 无 tool_result 且调用本身未失败：中性“无结果记录”，避免乐观的成功语义。
        const status: "running" | "ok" | "failed" | "norecord" = row.result == null
          ? (row.call?.status === "interrupted" || row.call?.status === "failed" ? "failed" : "norecord")
          : success ? "ok" : "failed";
        const error = result && typeof result.error === "string" ? result.error : null;
        const output = result?.output != null ? stringifyCompact(result.output) : null;
        return (
          <ToolRow
            key={row.call?.id ?? row.result?.id ?? index}
            name={name}
            args={args}
            status={status}
            error={error}
            output={output}
            defaultExpanded={view === "verbose"}
          />
        );
      })}
    </div>
  );
});

// ── 持久化 MessageItem（memo：流式期间不重渲染历史消息） ──
const MessageItem = memo(function MessageItem({ item, view, onRetry, onFork, usage, routedModel, isTurnTail }: {
  item: Item;
  view: TranscriptView;
  onRetry?: () => void;
  onFork?: (itemId: string) => void;
  /** 该消息所属 turn 的真实 token 消耗（无记录为 null） */
  usage?: { input: number; output: number } | null;
  /** 本轮 model_call_* 事件给出的实际模型；无事件不显示 */
  routedModel?: RoutedModel | null;
  /** 是否为该 turn 最后一条 assistant 消息（底部信息栏挂载点） */
  isTurnTail?: boolean;
}) {
  const { t } = useLocale();
  const content = parseContent(item);
  const text = typeof content.text === "string" ? content.text : "";

  // 恢复的思考块：kind = reasoning_summary，默认折叠
  if (item.kind === "reasoning_summary") {
    return <PersistedThinkingItem item={item} content={content} />;
  }

  // 子 Agent 消息：嵌套块（不展示内部代理 ID）
  if (item.kind === "agent_message") {
    return <PersistedSubagentItem title={t("subagentTask")} text={text} failed={item.status === "failed"} defaultExpanded={view === "verbose"} />;
  }

  // file_change：与写类工具同一紧凑编辑行视觉，点击打开右栏 diff
  if (item.kind === "file_change") {
    const filePath = typeof content.path === "string" ? content.path : "";
    const added = typeof content.added === "number" ? content.added : 0;
    const removed = typeof content.removed === "number" ? content.removed : 0;
    return (
      <EditRow
        path={filePath}
        added={added}
        removed={removed}
        status="ok"
        errorText={null}
        onOpen={filePath ? (event) => {
          event.preventDefault();
          event.stopPropagation();
          openWorkspaceFile(filePath, "diff");
        } : undefined}
      />
    );
  }

  // 错误 Item
  if (item.kind === "error") {
    const errorCode = typeof content.code === "string" ? content.code : null;
    return <PersistedErrorRow code={errorCode} message={text || null} onRetry={onRetry} onFork={onFork ? () => onFork(item.id) : undefined} />;
  }

  // 用户消息
  if (item.role === "user") {
    return (
      <div className="msg-row user">
        <div className="msg-user-bubble">{text || extractPartsText(content)}</div>
      </div>
    );
  }

  // assistant 消息
  if (item.role === "assistant") {
    const interrupted = item.status === "interrupted";
    const failed = item.status === "failed";
    return (
      <div className="msg-row">
        <div className="msg-ai">
          <RichText text={text} />
          {interrupted && <div className="timeline-interrupted">{t("responseInterrupted")}</div>}
          {failed && !interrupted && <PersistedErrorRow code={null} message={null} onRetry={onRetry} onFork={onFork ? () => onFork(item.id) : undefined} inline />}
          {isTurnTail ? (
            <TurnMetaBar item={item} markdown={text} usage={usage ?? null} routedModel={routedModel ?? null} onFork={onFork} />
          ) : (
            <AssistantMessageActions item={item} markdown={text} onFork={onFork} />
          )}
        </div>
      </div>
    );
  }

  return null;
});

/** Turn 完成信息栏（§8）：时间戳 + 复制 + turn 级真实 token，左对齐常驻；
 *  Fork / 复制消息保留在行尾原「···」菜单。挂在每个 turn 最后一条
 *  assistant 消息底部，数字与 LiveTaskBlock 的实时用量同源（TurnCompleted.usage）。 */
function TurnMetaBar({ item, markdown, usage, routedModel, onFork }: {
  item: Item;
  markdown: string;
  usage: { input: number; output: number } | null;
  routedModel: RoutedModel | null;
  onFork?: (itemId: string) => void;
}) {
  const { t, locale } = useLocale();
  // 复制反馈内联化（CodeBlock 同款 1.2s「已复制」模式），不再全局 toast
  const [copied, setCopied] = useState(false);
  const handleCopy = async () => {
    try {
      await navigator.clipboard?.writeText(markdown);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1200);
    } catch { /* 剪贴板不可用（权限被拒等）时静默 */ }
  };
  return (
    <div className="msg-turn-meta">
      <span className="msg-turn-meta-time">{formatTurnTimestamp(item.created_at_ms, locale)}</span>
      <button type="button" className="msg-turn-meta-action" onClick={() => void handleCopy()} title={t("copyMessage")}>
        {copied ? <Check size={12} aria-hidden="true" /> : <Copy size={12} aria-hidden="true" />}
        <span>{copied ? t("copied") : t("copy")}</span>
      </button>
      {usage && (
        <span className="msg-turn-meta-tokens">
          {t("tokensInOut", { input: usage.input.toLocaleString(), output: usage.output.toLocaleString() })}
        </span>
      )}
      {routedModel && (
        <span className="msg-turn-meta-model">{formatRoutedModel(routedModel, t("permissionAuto"))}</span>
      )}
      <AssistantMessageActions item={item} markdown={markdown} onFork={onFork} />
    </div>
  );
}

/** 「周一 16:44」样式的 turn 时间戳（跟随界面语言） */
function formatTurnTimestamp(ms: number, locale: string): string {
  try {
    return new Intl.DateTimeFormat(locale, { weekday: "short", hour: "2-digit", minute: "2-digit", hour12: false }).format(new Date(ms));
  } catch {
    return new Date(ms).toLocaleString();
  }
}

/** 助手消息「···」菜单：Fork（真实 fork_session 命令）/ 复制 markdown 原文。
 *  内部轮次 / 会话 ID 不暴露到 UI（安全要求）。
 *  hover 或键盘聚焦时浮现，菜单复用 Composer 弹层规范（12px 圆角轻菜单）。 */
function AssistantMessageActions({ item, markdown, onFork }: { item: Item; markdown: string; onFork?: (itemId: string) => void }) {
  const { t } = useLocale();
  const copyToClipboard = async (value: string) => {
    // 菜单随选择即关闭，无内联反馈落点；复制静默完成，不再全局 toast
    try {
      await navigator.clipboard?.writeText(value);
    } catch { /* 剪贴板不可用（权限被拒等）时静默 */ }
  };
  return (
    <div className="msg-actions">
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <button type="button" className="msg-actions-trigger" aria-label={t("messageActions")} title={t("messageActions")}>
            <MoreHorizontal size={14} aria-hidden="true" />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="monolith-composer-menu w-52">
          {onFork && (
            <>
              <DropdownMenuItem className="monolith-composer-menu-item" onSelect={() => onFork(item.id)}>
                <GitFork size={13} className="text-text-muted" />
                <span>{t("forkChat")}</span>
              </DropdownMenuItem>
              <DropdownMenuSeparator />
            </>
          )}
          <DropdownMenuItem className="monolith-composer-menu-item" onSelect={() => void copyToClipboard(markdown)}>
            <Copy size={13} className="text-text-muted" />
            <span>{t("copyMessage")}</span>
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

/** 用户消息可能以 parts 形式存储（附件 + 文本） */
function extractPartsText(content: Record<string, unknown>): string {
  const parts = content.parts;
  if (!Array.isArray(parts)) return "";
  return parts
    .map((part) => (part && typeof part === "object" && (part as Record<string, unknown>).type === "text" ? String((part as Record<string, unknown>).text ?? "") : ""))
    .filter(Boolean)
    .join("\n");
}

function PersistedThinkingItem({ item, content }: { item: Item; content: Record<string, unknown> }) {
  const { t } = useLocale();
  const [expanded, setExpanded] = useState(false);
  const text = typeof content.text === "string" ? content.text : typeof content.summary === "string" ? content.summary : "";
  const durationMs = typeof content.duration_ms === "number"
    ? content.duration_ms
    : Math.max(0, item.updated_at_ms - item.created_at_ms);
  const seconds = Math.max(1, Math.round(durationMs / 1000));
  const interrupted = item.status === "interrupted" || item.status === "failed";
  const hasContent = text.length > 0;

  return (
    <div className="thinking-block">
      <button
        type="button"
        className="thinking-head"
        onClick={() => hasContent && setExpanded((value) => !value)}
        aria-expanded={hasContent ? expanded : undefined}
        disabled={!hasContent}
      >
        <span className="thinking-glyph" aria-hidden="true">✻</span>
        <span>{interrupted ? t("thinkingInterrupted") : t("thoughtForSeconds", { seconds })}</span>
        {content.truncated === true && <em className="thinking-truncated">{t("truncated")}</em>}
        {hasContent && (expanded ? <ChevronDown size={12} className="thinking-chevron" /> : <ChevronRight size={12} className="thinking-chevron" />)}
      </button>
      {expanded && hasContent && <div className="thinking-content">{text}</div>}
    </div>
  );
}

function PersistedSubagentItem({ title, text, failed, defaultExpanded }: {
  title: string;
  text: string;
  failed: boolean;
  defaultExpanded: boolean;
}) {
  const [expanded, setExpanded] = useState(defaultExpanded);
  return (
    <SubagentBlock
      title={title}
      status={failed ? "failed" : "completed"}
      summary={null}
      expanded={expanded}
      onToggle={() => setExpanded((value) => !value)}
      error={null}
    >
      {text && <div className="subagent-message"><RichText text={text} /></div>}
    </SubagentBlock>
  );
}

/** 失败行：普通文档流内的紧凑单行 —— ✗ 失败 + 后端错误摘要 + 重试 / 分叉；点击可展开完整错误 */
function PersistedErrorRow({ code, message, onRetry, onFork, inline }: { code: string | null; message: string | null; onRetry?: () => void; onFork?: () => void; inline?: boolean }) {
  const { t } = useLocale();
  const [expanded, setExpanded] = useState(false);
  const summary = message ? truncateText(message.replace(/\s+/g, " ").trim(), 200) : "";
  return (
    <div className={cn("timeline-error-row", inline && "is-inline")}>
      <button
        type="button"
        className="timeline-error-head"
        onClick={() => summary && setExpanded((value) => !value)}
        aria-expanded={summary ? expanded : undefined}
        disabled={!summary}
      >
        <span className="timeline-error-dot" aria-hidden="true">✗</span>
        <span className="timeline-error-label">{code ?? t("failed")}</span>
        {summary && <span className="timeline-error-summary">{summary}</span>}
        {summary && (expanded ? <ChevronDown size={12} /> : <ChevronRight size={12} />)}
      </button>
      {onRetry && <button type="button" className="timeline-error-retry" onClick={onRetry}>{t("retry")}</button>}
      {onFork && <button type="button" className="timeline-error-retry" onClick={onFork}>{t("forkChat")}</button>}
      {expanded && message && <pre className="timeline-error-detail">{message}</pre>}
    </div>
  );
}

// ── Markdown 渲染（代码块 / 列表 / 表格 / 标题 / 引用 / 内联） ──
export function RichText({ text, streaming = false }: { text: string; streaming?: boolean }) {
  if (needsPlainTextPages(text)) {
    return <PlainTextPages text={text} streaming={streaming} />;
  }
  const chunks = text.split(/```([^\n`]*)\n?([\s\S]*?)(?:```|$)/g);
  const rendered: React.ReactNode[] = [];
  for (let index = 0; index < chunks.length; index += 3) {
    const plain = chunks[index];
    if (plain) rendered.push(<MarkdownBlocks key={`text-${index}`} value={plain} />);
    if (index + 2 < chunks.length) {
      const language = (chunks[index + 1] ?? "").trim();
      const code = chunks[index + 2] ?? "";
      if (code.length > 0 || language) {
        rendered.push(<CodeBlock key={`code-${index}`} language={language} value={code.replace(/\n$/, "")} />);
      }
    }
  }
  return (
    <div className="rich-text">
      {rendered}
      {streaming && <span className="stream-cursor" aria-hidden="true" />}
    </div>
  );
}

function PlainTextPages({ text, streaming }: { text: string; streaming: boolean }) {
  const [pageIndex, setPageIndex] = useState(0);
  const pageCount = Math.max(1, Math.ceil(text.length / TEXT_PAGE_CHARS));
  const page = Math.min(pageIndex, pageCount - 1);
  const start = page * TEXT_PAGE_CHARS;
  return (
    <div className="rich-text">
      <p className="text-text-muted text-xs" role="status">
        Large response — plain text {pageCount > 1 ? `page ${page + 1} of ${pageCount}` : "view"}.
      </p>
      <pre style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere", fontFamily: "inherit" }}>{text.slice(start, start + TEXT_PAGE_CHARS)}</pre>
      {pageCount > 1 && (
        <div className="flex items-center gap-3">
          <button type="button" disabled={page === 0} onClick={() => setPageIndex(page - 1)}>Previous page</button>
          <button type="button" disabled={page >= pageCount - 1} onClick={() => setPageIndex(page + 1)}>Next page</button>
        </div>
      )}
      {streaming && <span className="stream-cursor" aria-hidden="true" />}
    </div>
  );
}

function MarkdownBlocks({ value }: { value: string }) {
  const blocks = parseMarkdownBlocks(value);
  return (
    <>
      {blocks.map((block, index) => {
        switch (block.type) {
          case "heading": {
            const Tag = (`h${Math.min(6, block.level + 2)}`) as "h3" | "h4" | "h5" | "h6";
            return <Tag key={index} className="md-heading"><InlineMarkdown value={block.text} /></Tag>;
          }
          case "list":
            return block.ordered ? (
              <ol key={index} className="md-list">{block.items.map((item, itemIndex) => <li key={itemIndex}><InlineMarkdown value={item} /></li>)}</ol>
            ) : (
              <ul key={index} className="md-list">{block.items.map((item, itemIndex) => <li key={itemIndex}><InlineMarkdown value={item} /></li>)}</ul>
            );
          case "table":
            return (
              <div key={index} className="md-table-wrap">
                <table className="md-table">
                  <thead><tr>{block.header.map((cell, cellIndex) => <th key={cellIndex}><InlineMarkdown value={cell} /></th>)}</tr></thead>
                  <tbody>{block.rows.map((row, rowIndex) => <tr key={rowIndex}>{row.map((cell, cellIndex) => <td key={cellIndex}><InlineMarkdown value={cell} /></td>)}</tr>)}</tbody>
                </table>
              </div>
            );
          case "quote":
            return <blockquote key={index} className="md-quote">{block.lines.map((line, lineIndex) => <p key={lineIndex}><InlineMarkdown value={line} /></p>)}</blockquote>;
          case "paragraph":
            return (
              <p key={index}>
                {block.lines.map((line, lineIndex) => (
                  <span key={lineIndex}>
                    <InlineMarkdown value={line} />
                    {lineIndex < block.lines.length - 1 && <br />}
                  </span>
                ))}
              </p>
            );
        }
      })}
    </>
  );
}

function InlineMarkdown({ value }: { value: string }) {
  return (
    <>
      {value.split(/(\*\*[^*]+\*\*|`[^`]+`|\[[^\]]+\]\([^)]+\)|\*[^*\s][^*]*\*)/g).map((part, index) => {
        if (part.startsWith("**") && part.endsWith("**")) return <strong key={index}><FilePathText value={part.slice(2, -2)} /></strong>;
        if (part.startsWith("`") && part.endsWith("`")) {
          const inner = part.slice(1, -1);
          if (isMarkdownFileRef(inner)) {
            return <code key={index} className="inline-code"><FilePathLink raw={inner} /></code>;
          }
          return <code key={index} className="inline-code">{inner}</code>;
        }
        if (part.startsWith("*") && part.endsWith("*") && part.length > 2) return <em key={index}><FilePathText value={part.slice(1, -1)} /></em>;
        const link = part.match(/^\[([^\]]+)\]\(([^)]+)\)$/);
        if (link) {
          if (isMarkdownFileRef(link[2]) || looksLikeFilePath(link[2])) {
            return <FilePathLink key={index} raw={link[2]} label={link[1]} />;
          }
          return <a key={index} href={link[2]} target="_blank" rel="noreferrer">{link[1]}</a>;
        }
        return <FilePathText key={index} value={part} />;
      })}
    </>
  );
}

function CodeBlock({ value, language }: { value: string; language?: string }) {
  const [copied, setCopied] = useState(false);
  const { t } = useLocale();
  return (
    <div className="message-code-block">
      <div className="message-code-toolbar">
        <span>{language || t("code")}</span>
        <button type="button" onClick={() => { void navigator.clipboard?.writeText(value); setCopied(true); window.setTimeout(() => setCopied(false), 1200); }}>{copied ? t("copied") : t("copy")}</button>
      </div>
      <pre><code>{value}</code></pre>
    </div>
  );
}
