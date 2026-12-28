// WelcomePage — Chat 与 Code 的空会话首屏
//
// - Chat：标题整行居中，Composer 为双行大卡；“在项目或文件夹中工作”为卡内连体附属条
// - Code：用量卡 + 底部停靠 Composer；工作区 / 分支（只读徽章，无 checkout IPC）/ Local
//   chips 在卡片上方；权限、努力度菜单与「计划 ⇧Tab」胶囊在卡片下方
// - 两种模式共用 TaskComposer（发送/停止、附件、模型品牌选择、IME 防误发）

import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ArrowUpRight, BookOpen, Check, ChevronDown, Code2, FileText, FolderOpen, GitBranch, History, KeyRound, Laptop, MessageCircle, Shield, Sparkles, X } from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { createSession, gitBranches, ingestArtifact, listModels, listProviders, listSessions, sendMessage, type ContentPart } from "../lib/ipc";
import { useAppStore, type PermissionMode } from "../store/app";
import { useLocale } from "../lib/i18n";
import { formatRelativeTime } from "../lib/utils";
import { AUTO_MODEL_ID, TaskComposer } from "../components/TaskComposer";
import { WorkspacePickerMenu, pickWorkspaceFolder, resolveActiveWorkspaceId } from "../components/WorkspacePickerMenu";
import { ChatAvatar } from "../components/ChatAvatar";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "../components/ui/dropdown-menu";

export function WelcomePage() {
  const {
    setActiveSession,
    setPage,
    setWorkspacePath,
    workspacePath,
    agentMode,
    selectedModelId,
    setSelectedModelId,
    contextAttachments,
    addAttachment,
    removeAttachment,
    clearAttachments,
    permissionMode,
    setPermissionMode,
    thinkingEffort,
    setThinkingEnabled,
    setThinkingEffort,
    notify,
  } = useAppStore();
  const { t } = useLocale();
  const isCodeMode = agentMode === "dev";
  const [task, setTask] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [now] = useState(() => new Date());
  const hour = now.getHours();
  const greeting = hour < 12 ? "Good morning" : hour < 18 ? "Good afternoon" : "Good evening";
  const { data: sessions = [], isLoading: historyLoading, isError: historyError } = useQuery({ queryKey: ["sessions"], queryFn: () => listSessions(500, 0) });
  const recent = sessions.filter(s => !s.is_archived && !s.is_deleted).sort((a,b) => b.recency_at_ms-a.recency_at_ms).slice(0,3);
  const showHistory = () => {
    const store = useAppStore.getState();
    if (window.matchMedia("(max-width: 980px)").matches) store.setMobileSidebarOpen(true);
    else if (store.sidebarCollapsed) store.toggleSidebar();
  };
  const openRecent = (session: typeof sessions[number]) => {
    const store = useAppStore.getState();
    if (store.agentMode !== session.mode) store.setAgentMode(session.mode);
    store.setActiveSession(session.id);
  };
  const starters = isCodeMode ? [
    { icon: Code2, title: "Review code", prompt: "Review the selected project for bugs and suggest improvements.", text: "Inspect code and identify improvements." },
    { icon: FileText, title: "Write tests", prompt: "Review the existing code and propose useful tests before making changes.", text: "Build confidence with focused tests." },
    { icon: BookOpen, title: "Explain a project", prompt: "Explain the structure and architecture of this project.", text: "Understand a new codebase." },
  ] : [
    { icon: FileText, title: "Write something", prompt: "Help me draft a clear, engaging piece of writing about ", text: "Create a first draft or refine an idea." },
    { icon: BookOpen, title: "Learn a topic", prompt: "Explain the following topic step by step: ", text: "Break down a complex subject." },
    { icon: MessageCircle, title: "Brainstorm ideas", prompt: "Brainstorm practical ideas for ", text: "Explore a new direction together." },
  ];
  const quickPrompts = isCodeMode ? [
    { icon: Code2, title: "Refactor", prompt: "Suggest a focused refactor of this project, and explain the trade-offs." },
    { icon: FileText, title: "Find bugs", prompt: "Inspect this project for likely bugs and propose fixes." },
    { icon: BookOpen, title: "Document", prompt: "Draft clear documentation for the existing project." },
  ] : [
    { icon: FileText, title: "Write", prompt: "Help me write " },
    { icon: BookOpen, title: "Analyze", prompt: "Help me analyze the following information: " },
    { icon: MessageCircle, title: "Explain", prompt: "Explain the following in simple terms: " },
  ];
  const selectStarter = (prompt: string) => {
    setTask(prompt);
    window.requestAnimationFrame(() => document.querySelector<HTMLTextAreaElement>(".indus-home textarea")?.focus());
  };
  // 「新建任务」信号：清空草稿；同时作为 Composer 的 key 触发重挂载 + autoFocus，
  // 已停留在欢迎页时点击也有可见反馈（清稿 + 聚焦）。
  const newTaskSignal = useAppStore((s) => s.newTaskSignal);
  useEffect(() => {
    if (newTaskSignal > 0) setTask("");
  }, [newTaskSignal]);
  const { data: providers = [] } = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const { data: models = [], isFetched: modelsFetched } = useQuery({ queryKey: ["models"], queryFn: () => listModels() });
  // 分支仅作只读展示（后端无 checkout/switch IPC）；无工作区或查询失败时整体隐藏。
  const { data: branches = [] } = useQuery({
    queryKey: ["welcome-branches", workspacePath],
    queryFn: () => gitBranches(workspacePath!),
    enabled: isCodeMode && Boolean(workspacePath),
    staleTime: 30_000,
    retry: false,
  });
  const currentBranch = branches.find((branch) => branch.current) ?? null;
  const enabledModels = models.filter((model) => model.enabled);
  const hasEnabledModels = enabledModels.length > 0;
  const isAutoModel = false;
  const selectedModel = isAutoModel
    ? undefined
    : enabledModels.find((model) => model.id === selectedModelId) ?? enabledModels[0];
  const openModelsPage = () => setPage("models");
  const permissionLabel: Record<PermissionMode, string> = {
    ask: t("permissionAsk"),
    auto_accept: t("permissionAutoAccept"),
    plan: t("permissionPlan"),
    auto: t("permissionAuto"),
    bypass: t("permissionBypass"),
  };

  // 打开文件夹 = 设为当前工作目录 + 注册后端 workspace（P1「选文件夹即注册」；
  // 主目录等被后端拒绝时由共享链路 toast 提示）。取消选择 = 无动作。
  const handleOpenFolder = async () => {
    await pickWorkspaceFolder();
  };

  const handleAttach = async () => {
    try {
      const selected = await openDialog({ multiple: true, directory: false });
      const paths = Array.isArray(selected) ? selected : selected ? [selected] : [];
      paths.forEach((path) => addAttachment({
        id: `file:${path}`,
        type: "file",
        label: path.split(/[\\/]/).pop() ?? path,
        path,
      }));
    } catch {
      return;
    }
  };

  const submit = async () => {
    const content = task.trim();
    if (!content || submitting || !modelsFetched) return;
    if (!hasEnabledModels) {
      openModelsPage();
      return;
    }
    if (!isAutoModel && !selectedModel) {
      openModelsPage();
      return;
    }
    // P1 无文件夹禁发：canSend 已禁用发送按钮，这里兜底拦截其余提交路径
    if (isCodeMode && !workspacePath) {
      notify("error", t("selectFolderFirst"));
      return;
    }

    setSubmitting(true);
    try {
      // 会话必须归属已注册 workspace（P1）：activeWorkspaceId 缺失（如路径仅从
      // localStorage 恢复）时就地注册；注册失败（主目录被拒等）已 toast，中止。
      const workspaceId = isCodeMode ? await resolveActiveWorkspaceId() : undefined;
      if (isCodeMode && !workspaceId) return;
      const session = await createSession({ title: content, mode: agentMode, workspace_id: workspaceId ?? undefined });
      setSelectedModelId(selectedModel!.id);
      setActiveSession(session.id);
      setTask("");

      if (!session.root_thread_id) return;
      const parts: ContentPart[] = [];
      for (const attachment of contextAttachments) {
        if (!attachment.path) continue;
        const artifact = await ingestArtifact({ path: attachment.path, session_id: session.id });
        parts.push({
          type: "artifact_ref",
          artifact_id: artifact.id,
          mime_type: artifact.mime_type,
          filename: attachment.label,
        });
      }
      await sendMessage({
        session_id: session.id,
        thread_id: session.root_thread_id,
        content,
        ...(isAutoModel || !selectedModel ? {} : { model_id: selectedModel.id }),
        workspace_path: isCodeMode ? workspacePath ?? undefined : undefined,
        parts,
      });
      clearAttachments();
    } catch (cause) {
      const detail = cause instanceof Error ? cause.message : String(cause);
      notify("error", detail.trim() ? detail : t("failed"));
    } finally {
      setSubmitting(false);
    }
  };

  // P1 无文件夹禁发（仅欢迎态；会话态 Composer 不经过这里）：未选文件夹时禁用
  // 发送并在按钮上提示原因。
  const canSend = Boolean(task.trim()) && modelsFetched && hasEnabledModels && (isAutoModel || Boolean(selectedModel)) && !submitting && (!isCodeMode || Boolean(workspacePath));
  const sendDisabledReason = isCodeMode && !workspacePath ? t("selectFolderFirst") : undefined;
  const composerModelId = isAutoModel ? selectedModelId : (selectedModel?.id ?? null);
  const folderName = workspacePath ? workspacePath.split(/[\\/]/).filter(Boolean).pop() : null;

  return (
    <main className={`monolith-welcome-page indus-home ${isCodeMode ? "is-code-mode" : "is-chat-mode"}`}>
      <div className="monolith-welcome-center">
        <div className="monolith-welcome-heading-slot">
          <div className="monolith-welcome-heading">
            <div className="indus-date"><Sparkles size={14} />{now.toLocaleDateString(undefined, { weekday: "long", month: "short", day: "numeric" })}</div>
            <h1>{isCodeMode ? "Let's build something." : `${greeting}.`}</h1>
            <p>{isCodeMode ? "Open a project and give your coding agent a task." : "What would you like to create today?"}</p>
          </div>
        </div>

        {!isCodeMode ? (
          <div className="monolith-chat-empty-state">
            <ChatAvatar
              sessionId="welcome"
              stage="idle"
              shouldIntroduce={false}
              placement="welcome"
            />
            {modelsFetched && !hasEnabledModels && <NoModelCta onOpen={openModelsPage} />}
            <TaskComposer
              key={`chat-composer-${newTaskSignal}`}
              mode="chat"
              variant="welcome"
              value={task}
              onValueChange={setTask}
              onSend={() => void submit()}
              canSend={canSend}
              sendDisabledReason={sendDisabledReason}
              placeholder={t("chatTaskPlaceholder")}
              autoFocus
              attachments={contextAttachments}
              onRemoveAttachment={removeAttachment}
              onAttach={() => void handleAttach()}
              models={enabledModels}
              providers={providers}
              selectedModelId={composerModelId}
              onSelectModel={setSelectedModelId}
              onConfigureModels={openModelsPage}
              attachedRow={
                <>
                  {/* 附属条即 Cursor 式选文件夹弹窗入口（Recents + 工作区 + 打开文件夹） */}
                  <WorkspacePickerMenu
                    align="start"
                    trigger={
                      <button type="button" className="monolith-chat-project-row" title={workspacePath || t("selectFolderOptional")}>
                        <FolderOpen size={14} />
                        <span>{folderName ?? t("workInProject")}</span>
                      </button>
                    }
                  />
                  {/* 已选文件夹时给出清除入口：点 × 回到「不选文件夹」状态 */}
                  {workspacePath && (
                    <button
                      type="button"
                      className="monolith-chat-project-clear"
                      onClick={() => setWorkspacePath(null)}
                      title={t("clearFolder")}
                      aria-label={t("clearFolder")}
                    >
                      <X size={13} />
                    </button>
                  )}
                </>
              }
            />
          </div>
        ) : (
          <>

            <div className="monolith-code-composer-area">
              {modelsFetched && !hasEnabledModels && <NoModelCta onOpen={openModelsPage} />}
              <TaskComposer
                key={`code-composer-${newTaskSignal}`}
                mode="code"
                variant="welcome"
                value={task}
                onValueChange={setTask}
                onSend={() => void submit()}
                canSend={canSend}
                sendDisabledReason={sendDisabledReason}
                placeholder={t("codeTaskPlaceholder")}
                // 首屏即聚焦（与 Chat 形态一致），进入页面可直接输入
                autoFocus
                attachments={contextAttachments}
                onRemoveAttachment={removeAttachment}
                onAttach={() => void handleAttach()}
                models={enabledModels}
                providers={providers}
                selectedModelId={composerModelId}
                onSelectModel={setSelectedModelId}
                onConfigureModels={openModelsPage}
                headerRow={
                  <>
                    {/* 工作区 chip = Cursor 式选文件夹弹窗入口（Recents + 已注册
                        工作区 + 打开文件夹；选中即注册 workspace） */}
                    <WorkspacePickerMenu
                      align="start"
                      trigger={
                        <button type="button" className="monolith-code-context-chip" title={workspacePath || t("selectFolderOptional")}>
                          <FolderOpen size={14} />
                          <span>{folderName ?? "Choose project folder"}</span>
                          <ChevronDown size={12} />
                        </button>
                      }
                    />
                    {currentBranch && (
                      <span className="monolith-branch-badge" title={`${t("branches")}: ${currentBranch.name}`}>
                        <GitBranch size={13} />
                        <span>{currentBranch.name}</span>
                      </span>
                    )}
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <button type="button" className="monolith-code-context-chip">
                          <Laptop size={14} />{t("localLabel")}<ChevronDown size={12} />
                        </button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="start" className="monolith-composer-menu w-52">
                        <DropdownMenuItem className="monolith-composer-menu-item">
                          <Laptop size={14} /><span>{t("localLabel")}</span><Check size={13} className="ml-auto" />
                        </DropdownMenuItem>
                        <DropdownMenuSeparator />
                        <DropdownMenuItem className="monolith-composer-menu-item" onClick={() => void handleOpenFolder()}>
                          <FolderOpen size={14} /><span>{t("selectFolderOptional")}</span>
                        </DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </>
                }
                leadingControls={<PermissionMenu value={permissionMode} label={permissionLabel[permissionMode]} onChange={setPermissionMode} />}
                trailingControls={
                  <EffortMenu
                    value={thinkingEffort}
                    onChange={(effort) => { setThinkingEnabled(true); setThinkingEffort(effort); }}
                  />
                }
                planModeActive={permissionMode === "plan"}
                onTogglePlanMode={() => setPermissionMode(permissionMode === "plan" ? "ask" : "plan")}
              />
            </div>
          </>
        )}
        <div className="indus-quick-actions" aria-label="Quick prompts">
          {quickPrompts.map(({ icon: Icon, title, prompt }) => <button type="button" key={title} onClick={() => selectStarter(prompt)}><Icon size={15}/>{title}</button>)}
          <button type="button" onClick={() => useAppStore.getState().setAgentMode(isCodeMode ? "daily" : "dev")}><Code2 size={15}/>{isCodeMode ? "Chat mode" : "Coding agent"}</button>
        </div>
        <section className="indus-recent" aria-label="Recent conversations">
          <header><h2>{recent.length ? "Continue your work" : "Start something new"}</h2><button type="button" onClick={showHistory}><History size={14}/> History <ArrowUpRight size={14}/></button></header>
          <div className="indus-recent-grid">
            {recent.length ? recent.map(session => <button type="button" className="indus-recent-card" key={session.id} onClick={() => openRecent(session)}>
              <div className="indus-card-top"><span>{session.mode === "dev" ? <Code2 size={18}/> : <MessageCircle size={18}/>}</span><small>{formatRelativeTime(session.recency_at_ms)}</small></div>
              <strong>{session.title || "Untitled conversation"}</strong>
              <p>{session.preview || (session.mode === "dev" ? "Coding conversation" : "Chat conversation")}</p>
            </button>) : starters.map(({icon: Icon,title,prompt,text}) => <button type="button" className="indus-recent-card" key={title} onClick={() => selectStarter(prompt)}>
              <div className="indus-card-top"><span><Icon size={18}/></span><ArrowUpRight size={16}/></div>
              <strong>{title}</strong><p>{text}</p>
            </button>)}
          </div>
          {historyLoading && <p className="indus-history-note">Loading conversation history…</p>}
          {historyError && <p className="indus-history-note">Conversation history unavailable in this environment.</p>}
        </section>
      </div>
    </main>
  );
}

function NoModelCta({ onOpen }: { onOpen: () => void }) {
  const { t } = useLocale();
  return (
    <div className="feature-info-bar" role="status" style={{ marginBottom: 10, alignSelf: "stretch", width: "100%" }}>
      <KeyRound size={15} aria-hidden="true" />
      <span>Choose an inference route to start.</span>
      <button type="button" className="feature-text-button" onClick={onOpen}>Configure route</button>
    </div>
  );
}

function PermissionMenu({ value, label, onChange }: { value: PermissionMode; label: string; onChange: (value: PermissionMode) => void }) {
  const { t } = useLocale();
  // 五档与 SessionChat 的 PermissionModeMenu 完全一致（顺序、i18n key 同源），
  // 否则会话页切到 bypass 后回到欢迎页将无法从这里切走。
  const options: { value: PermissionMode; label: string }[] = [
    { value: "ask", label: t("permissionAsk") },
  ];
  return (
    <DropdownMenu>
      {/* 盾牌 + is-<mode> 类与 SessionChat 的权限菜单同款：SVG 颜色即授权风险（规则在 composer.css） */}
      <DropdownMenuTrigger asChild>
        <button type="button" className={`monolith-code-text-action is-${value}`}>
          <Shield size={13} aria-hidden="true" />
          {label}
          <ChevronDown size={11} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="monolith-composer-menu w-44">
        {options.map((option) => (
          <DropdownMenuItem key={option.value} className="monolith-composer-menu-item" onSelect={() => onChange(option.value)}>
            <span>{option.label}</span>{option.value === value && <Check size={13} className="ml-auto" />}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function EffortMenu({ value, onChange }: { value: "low" | "medium" | "high"; onChange: (value: "low" | "medium" | "high") => void }) {
  const { t } = useLocale();
  const options = ["low", "medium", "high"] as const;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="monolith-code-text-action"
          aria-label={`${t("reasoningEffort")}: ${t(`${value}Effort`)}`}
          title={t("reasoningEffort")}
        >
          {t(`${value}Effort`)}
          <ChevronDown size={11} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="monolith-composer-menu w-36">
        {options.map((option) => (
          <DropdownMenuItem key={option} className="monolith-composer-menu-item" onSelect={() => onChange(option)}>
            <span>{t(`${option}Effort`)}</span>{option === value && <Check size={13} className="ml-auto" />}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
