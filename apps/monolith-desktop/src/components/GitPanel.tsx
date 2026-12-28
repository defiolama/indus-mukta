// GitPanel — Git Status/Diff/Branch/Commit UI (P2-010)
//
// 显示工作区 git 状态、暂存/取消暂存、提交、分支和日志。
// 面板化形态（§3.7）：顶部 34px 工具行（图标 + "Git" + 当前分支 + 刷新），
// 其下紧凑子视图切换（changes/branches/history），适配右栏 340-440px 宽度。

import { useState, useEffect, useCallback } from "react";
import {
  Copy,
  GitBranch as GitBranchIcon,
  GitCommit,
  GitCompare,
  RefreshCw,
  Plus,
  Minus,
  Check,
  FileEdit,
  FilePlus,
  FileX,
  RotateCcw,
} from "lucide-react";
import {
  gitStatus,
  gitStage,
  gitUnstage,
  gitCommit,
  gitDiscard,
  gitBranches,
  gitLog,
  type GitStatus,
  type GitFileStatus,
  type GitBranch,
  type GitCommit as GitCommitType,
} from "../lib/ipc";
import { useAppStore } from "../store/app";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";
import {
  copyToClipboard,
  joinWorkspacePath,
  openInspectorFile,
  relativeToWorkspace,
} from "./panels/inspectorContextActions";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
  ContextMenuTrigger,
} from "./ui/context-menu";

type View = "changes" | "branches" | "history";

export function GitPanel() {
  const workspacePath = useAppStore((s) => s.workspacePath);
  const notify = useAppStore((s) => s.notify);
  const [view, setView] = useState<View>("changes");
  const [status, setStatus] = useState<GitStatus | null>(null);
  const [branches, setBranches] = useState<GitBranch[]>([]);
  const [commits, setCommits] = useState<GitCommitType[]>([]);
  const [loading, setLoading] = useState(false);
  const [commitMsg, setCommitMsg] = useState("");
  const [committing, setCommitting] = useState(false);
  const [checkpointing, setCheckpointing] = useState(false);
  // 检查点成功的内联反馈（替代成功 toast）：按钮图标短暂切换为对勾
  const [checkpointDone, setCheckpointDone] = useState(false);
  const { t } = useLocale();
  const hasChanges = Boolean(status && status.files.length > 0);

  const refresh = useCallback(async () => {
    if (!workspacePath) return;
    setLoading(true);
    try {
      const [s, b, log] = await Promise.all([
        gitStatus(workspacePath),
        gitBranches(workspacePath),
        gitLog(workspacePath, 30),
      ]);
      setStatus(s);
      setBranches(b);
      setCommits(log);
    } catch {
      setStatus(null);
    }
    setLoading(false);
  }, [workspacePath]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  const handleStage = useCallback(async (files: string[]) => {
    if (!workspacePath) return;
    try {
      await gitStage(workspacePath, files);
      refresh();
    } catch {
      notify("error", t("failed"));
    }
  }, [workspacePath, refresh, notify, t]);

  const handleUnstage = useCallback(async (files: string[]) => {
    if (!workspacePath) return;
    try {
      await gitUnstage(workspacePath, files);
      refresh();
    } catch {
      notify("error", t("failed"));
    }
  }, [workspacePath, refresh, notify, t]);

  const handleDiscard = useCallback(async (files: string[]) => {
    if (!workspacePath) return;
    if (!window.confirm(t("confirmGitAction"))) return;
    try {
      await gitDiscard(workspacePath, files);
      refresh();
    } catch {
      notify("error", t("failed"));
    }
  }, [workspacePath, refresh, notify, t]);

  const handleCommit = useCallback(async () => {
    if (!workspacePath || !commitMsg.trim()) return;
    setCommitting(true);
    try {
      await gitCommit(workspacePath, commitMsg);
      setCommitMsg("");
      refresh();
    } catch {
      notify("error", t("failed"));
    }
    setCommitting(false);
  }, [workspacePath, commitMsg, refresh, notify, t]);

  const handleCheckpoint = useCallback(async () => {
    if (!workspacePath || !status || status.files.length === 0) return;
    setCheckpointing(true);
    try {
      const changed = status.files.map((f) => f.path);
      await gitStage(workspacePath, changed);
      await gitCommit(workspacePath, t("toolGitCheckpoint"));
      setCheckpointDone(true);
      window.setTimeout(() => setCheckpointDone(false), 1500);
      refresh();
    } catch {
      notify("error", t("failed"));
    }
    setCheckpointing(false);
  }, [workspacePath, status, refresh, notify, t]);

  // 参考稿第二行：分支名从 gitBranches 的 current 取，没有则整段不显示。
  const currentBranch = branches.find((b) => b.current)?.name;

  if (!workspacePath) {
    return (
      <div className="tool-panel-empty-row">
        <GitBranchIcon size={14} aria-hidden="true" />
        <span>{t("openWorkspaceToViewGit")}</span>
      </div>
    );
  }

  return (
    <div className="git-panel">
      {/* 34px 工具行：与其他标签的 .tool-panel-toolbar 同形态，充当参考稿第二行 */}
      <div className="tool-panel-toolbar">
        <GitBranchIcon size={14} aria-hidden="true" />
        <span className="tool-panel-toolbar-title">Git</span>
        {currentBranch && <span className="git-panel-branch">{currentBranch}</span>}
        <button
          type="button"
          onClick={() => { void handleCheckpoint(); }}
          disabled={!hasChanges || checkpointing}
          className="tool-panel-toolbar-button"
          title={hasChanges ? t("toolGitCheckpoint") : t("noChanges")}
          aria-label={t("toolGitCheckpoint")}
        >
          {checkpointDone ? <Check size={13} /> : <GitCommit size={13} />}
        </button>
        <button
          type="button"
          onClick={refresh}
          disabled={loading}
          className="tool-panel-toolbar-button"
          title={t("refresh")}
          aria-label={t("refresh")}
        >
          <RefreshCw size={13} className={loading ? "animate-spin" : ""} />
        </button>
      </div>

      {/* 子视图切换 */}
      <div className="git-panel-views">
        {(["changes", "branches", "history"] as View[]).map((v) => (
          <button
            key={v}
            type="button"
            onClick={() => setView(v)}
            className={cn("git-panel-view-tab", view === v && "is-active")}
          >
            {t(v)}
          </button>
        ))}
      </div>

      {/* 内容 */}
      <div className="git-panel-scroll">
        {view === "changes" && status && (
          <ChangesView
            status={status}
            workspacePath={workspacePath}
            onStage={handleStage}
            onUnstage={handleUnstage}
            onDiscard={handleDiscard}
          />
        )}

        {view === "changes" && status && (
          <div className="border-t border-border p-2">
            <textarea
              value={commitMsg}
              onChange={(e) => setCommitMsg(e.target.value)}
              placeholder={t("commitMessage")}
              rows={2}
              className="w-full resize-none rounded border border-border bg-bg-tertiary p-2 text-xs focus:border-primary focus:outline-none"
            />
            {/* 紧凑提交按钮（右对齐）：原两枚 btn-primary 全宽大按钮过大，
                检查点入口收敛到顶部工具行的 GitCommit 图标按钮 */}
            <div className="git-commit-actions">
              <button type="button" onClick={handleCommit} disabled={!commitMsg.trim() || committing} className="git-commit-submit">
                <Check size={12} /> {t("commit")}
              </button>
            </div>
          </div>
        )}

        {view === "branches" && (
          <BranchListView branches={branches} />
        )}

        {view === "history" && (
          <HistoryView commits={commits} />
        )}
      </div>
    </div>
  );
}

function ChangesView({
  status,
  workspacePath,
  onStage,
  onUnstage,
  onDiscard,
}: {
  status: GitStatus;
  workspacePath: string;
  onStage: (files: string[]) => void;
  onUnstage: (files: string[]) => void;
  onDiscard: (files: string[]) => void;
}) {
  const { t } = useLocale();
  const staged = status.files.filter((f) => f.staged);
  const unstaged = status.files.filter((f) => !f.staged && !f.untracked);
  const untracked = status.files.filter((f) => f.untracked);
  const repoRoot = status.root || workspacePath;

  return (
    <div className="py-1">
      {/* Staged */}
      {staged.length > 0 && (
        <Section title={t("stagedChanges")} count={staged.length}>
          {staged.map((f) => (
            <FileRow key={f.path} file={f} repoRoot={repoRoot} workspacePath={workspacePath} action="unstage" onAction={() => onUnstage([f.path])} onDiscard={() => onDiscard([f.path])} />
          ))}
        </Section>
      )}

      {/* Unstaged */}
      {unstaged.length > 0 && (
        <Section title={t("changes")} count={unstaged.length}>
          {unstaged.map((f) => (
            <FileRow key={f.path} file={f} repoRoot={repoRoot} workspacePath={workspacePath} action="stage" onAction={() => onStage([f.path])} onDiscard={() => onDiscard([f.path])} />
          ))}
        </Section>
      )}

      {/* Untracked */}
      {untracked.length > 0 && (
        <Section title={t("untracked")} count={untracked.length}>
          {untracked.map((f) => (
            <FileRow key={f.path} file={f} repoRoot={repoRoot} workspacePath={workspacePath} action="stage" onAction={() => onStage([f.path])} onDiscard={() => onDiscard([f.path])} />
          ))}
        </Section>
      )}

      {status.files.length === 0 && (
            <div className="p-2 text-xs text-text-muted">{t("noChangesShort")}</div>
      )}
    </div>
  );
}

function Section({ title, count, children }: { title: string; count: number; children: React.ReactNode }) {
  return (
    <div className="mb-2">
      <div className="px-2 py-0.5 text-xs font-semibold uppercase tracking-wide text-text-muted">
        {title} ({count})
      </div>
      {children}
    </div>
  );
}

function FileRow({
  file,
  repoRoot,
  workspacePath,
  action,
  onAction,
  onDiscard,
}: {
  file: GitFileStatus;
  repoRoot: string;
  workspacePath: string;
  action: "stage" | "unstage";
  onAction: () => void;
  onDiscard?: () => void;
}) {
  const { t } = useLocale();
  const fileName = file.path.split(/[\\/]/).pop() ?? file.path;
  const dir = file.path.split(/[\\/]/).slice(0, -1).join("/");
  const Icon = file.added ? FilePlus : file.deleted ? FileX : FileEdit;
  const color = file.added ? "text-status-success" : file.deleted ? "text-status-failed" : "text-status-waiting";
  const absPath = joinWorkspacePath(repoRoot, file.path);

  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <div className="group flex cursor-pointer items-center gap-1 px-2 py-0.5 hover:bg-bg-hover">
          <Icon size={11} className={cn("shrink-0", color)} />
          <span className="flex-1 truncate text-xs">{fileName}</span>
          {/* 窄面板下目录路径限宽省略，优先保住文件名 */}
          <span className="git-file-dir truncate text-[11px] text-text-muted">{dir}</span>
          <button
            type="button"
            onClick={(e) => { e.stopPropagation(); onAction(); }}
            className="rounded p-0.5 opacity-0 hover:bg-bg-hover group-hover:opacity-100"
          >
            {action === "stage" ? <Plus size={11} /> : <Minus size={11} />}
          </button>
        </div>
      </ContextMenuTrigger>
      <ContextMenuContent>
        <ContextMenuItem onSelect={onAction}>
          {action === "stage" ? <Plus /> : <Minus />} {action === "stage" ? t("stage") : t("unstage")}
        </ContextMenuItem>
        <ContextMenuItem onSelect={() => openInspectorFile(absPath, "diff")}>
          <GitCompare /> {t("openInDiff")}
        </ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuSub>
          <ContextMenuSubTrigger>
            <Copy /> {t("copy")}
          </ContextMenuSubTrigger>
          <ContextMenuSubContent>
            <ContextMenuItem onSelect={() => copyToClipboard(absPath)}>
              {t("copyPath")}
            </ContextMenuItem>
            <ContextMenuItem onSelect={() => copyToClipboard(relativeToWorkspace(absPath, workspacePath))}>
              {t("copyRelativePath")}
            </ContextMenuItem>
          </ContextMenuSubContent>
        </ContextMenuSub>
        {onDiscard && (
          <>
            <ContextMenuSeparator />
            <ContextMenuItem variant="destructive" onSelect={onDiscard}>
              <RotateCcw /> {t("discard")}
            </ContextMenuItem>
          </>
        )}
      </ContextMenuContent>
    </ContextMenu>
  );
}

function BranchListView({ branches }: { branches: GitBranch[] }) {
  const { t } = useLocale();
  return (
    <div className="py-1">
      {branches.map((b) => (
        <div
          key={b.name}
          className={cn(
            "flex items-center gap-1.5 px-2 py-1 text-xs",
            b.current ? "text-primary" : "text-text-secondary hover:bg-bg-hover",
          )}
        >
          <GitBranchIcon size={11} className="shrink-0" />
          <span className="flex-1 truncate">{b.name}</span>
          <span className="text-[11px] text-text-muted">{b.sha}</span>
        </div>
      ))}
      {branches.length === 0 && <div className="p-2 text-xs text-text-muted">{t("noBranches")}</div>}
    </div>
  );
}

function HistoryView({ commits }: { commits: GitCommitType[] }) {
  const { t } = useLocale();
  return (
    <div className="py-1">
      {commits.map((c) => (
        <div key={c.sha} className="flex items-start gap-1.5 px-2 py-1 hover:bg-bg-hover">
          <GitCommit size={11} className="mt-0.5 shrink-0 text-text-muted" />
          <div className="min-w-0 flex-1">
            <p className="truncate text-xs text-text-primary">{c.message}</p>
            <p className="text-[11px] text-text-muted">
              {c.short_sha} · {c.author} · {new Date(c.timestamp * 1000).toLocaleDateString()}
            </p>
          </div>
        </div>
      ))}
      {commits.length === 0 && <div className="p-2 text-xs text-text-muted">{t("noCommits")}</div>}
    </div>
  );
}
