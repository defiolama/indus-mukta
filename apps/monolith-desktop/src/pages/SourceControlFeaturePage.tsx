import { useCallback, useEffect, useMemo, useState, type KeyboardEvent } from "react";
import {
  AlertCircle,
  ArrowDown,
  ArrowUp,
  Check,
  ChevronDown,
  ChevronRight,
  ExternalLink,
  FolderOpen,
  GitBranch,
  GitCommitHorizontal,
  History,
  LoaderCircle,
  RefreshCw,
  Search,
  ListFilter,
  RotateCcw,
} from "lucide-react";
import { open as openExternal } from "@tauri-apps/plugin-shell";
import {
  ghPrList,
  ghPrView,
  gitBranches,
  gitCheckoutBranch,
  gitCommit,
  gitDiff,
  gitDiscard,
  gitLog,
  gitPull,
  gitPush,
  gitStage,
  gitStatus,
  gitUnstage,
  type DiffHunk,
  type GhPrFilter,
  type GhPrListItem,
  type GhPrView,
  type GitBranch as GitBranchInfo,
  type GitCommit as GitCommitInfo,
  type GitDiff,
  type GitFileStatus,
  type GitStatus,
} from "../lib/ipc";
import { useLocale } from "../lib/i18n";
import { cn, formatRelativeTime } from "../lib/utils";
import { useAppStore } from "../store/app";
import { FeatureTabs } from "../components/FeatureTabs";
import { pickWorkspaceFolder } from "../components/WorkspacePickerMenu";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "../components/ui/dialog";

type PageView = "changes" | "pr";
type FileSide = "staged" | "unstaged" | "untracked";
type PrTab = "all" | "review" | "mine";

type FileSelection = {
  path: string;
  side: FileSide;
  origPath?: string | null;
};

const DIFF_LINE_CAP = 2000;

export function isNotGitRepoError(message: string): boolean {
  return /not a git repository/i.test(message);
}

export function splitGitPath(path: string): { name: string; dir: string } {
  const normalized = path.replaceAll("\\", "/");
  const index = normalized.lastIndexOf("/");
  if (index < 0) return { name: normalized, dir: "" };
  return { name: normalized.slice(index + 1), dir: normalized.slice(0, index) };
}

export function indexLetter(code: string): string {
  const letter = code[0] ?? " ";
  return letter === " " || letter === "?" ? "" : letter;
}

export function worktreeLetter(code: string): string {
  if (code.startsWith("??")) return "?";
  const letter = code[1] ?? " ";
  return letter === " " ? "" : letter;
}

export function statusTone(letter: string): string {
  const upper = letter.toUpperCase();
  if (upper === "A") return "is-a";
  if (upper === "D") return "is-d";
  if (upper === "R" || upper === "C") return "is-r";
  if (upper === "M") return "is-m";
  if (upper === "?" || upper === "U") return "is-u";
  return "is-m";
}

export function groupScmFiles(files: GitFileStatus[]) {
  const staged: GitFileStatus[] = [];
  const unstaged: GitFileStatus[] = [];
  const untracked: GitFileStatus[] = [];
  for (const file of files) {
    if (file.untracked || file.status_code.startsWith("??")) {
      untracked.push(file);
      continue;
    }
    if (indexLetter(file.status_code)) staged.push(file);
    if (worktreeLetter(file.status_code) && worktreeLetter(file.status_code) !== "?") unstaged.push(file);
  }
  return { staged, unstaged, untracked };
}

export function ghAuthorLogin(author: GhPrListItem["author"] | GhPrView["author"]): string {
  if (!author) return "";
  if (typeof author === "string") return author;
  return author.login || author.name || author.id || "";
}

export function matchesPrQuery(pr: GhPrListItem, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  const author = ghAuthorLogin(pr.author).toLowerCase();
  const number = String(pr.number);
  return (
    pr.title.toLowerCase().includes(needle)
    || number.includes(needle.replace(/^#/, ""))
    || `#${number}`.includes(needle)
    || author.includes(needle)
  );
}

function causeMessage(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

function truncateHunks(hunks: DiffHunk[], maxLines: number): { hunks: DiffHunk[]; truncated: boolean; total: number } {
  const total = hunks.reduce((sum, hunk) => sum + hunk.lines.length, 0);
  if (total <= maxLines) return { hunks, truncated: false, total };
  const kept: DiffHunk[] = [];
  let count = 0;
  for (const hunk of hunks) {
    if (count >= maxLines) break;
    const remaining = maxLines - count;
    if (hunk.lines.length <= remaining) {
      kept.push(hunk);
      count += hunk.lines.length;
    } else {
      kept.push({ ...hunk, lines: hunk.lines.slice(0, remaining) });
      count += remaining;
      break;
    }
  }
  return { hunks: kept, truncated: true, total };
}

function prStateKey(pr: { state?: string; isDraft?: boolean }): "draft" | "open" | "merged" | "closed" {
  if (pr.isDraft) return "draft";
  const state = (pr.state ?? "OPEN").toUpperCase();
  if (state === "MERGED") return "merged";
  if (state === "CLOSED") return "closed";
  return "open";
}

export function SourceControlFeaturePage() {
  const { t } = useLocale();
  const workspacePath = useAppStore((state) => state.workspacePath);
  const [view, setView] = useState<PageView>("changes");

  return (
    <div className={cn("feature-page feature-page-workspace source-control-page source-control-repo", view === "pr" && "is-pr")} data-workspace={workspacePath ?? ""}>
      <header className="feature-page-header scm-page-header">
        <div className="feature-heading-copy">
          <div className="feature-heading-icon"><GitBranch size={20} /></div>
          <div>
            <h1>{t("sourceControl")}</h1>
            <p>{t("sourceControlDescription")}</p>
          </div>
        </div>
        <FeatureTabs
          className="scm-view-switch"
          ariaLabel={t("sourceControl")}
          idPrefix="scm-view"
          tabs={[
            { id: "changes", label: t("changes") },
            { id: "pr", label: t("pullRequests") },
          ]}
          active={view}
          onChange={(id) => setView(id as PageView)}
        />
      </header>
      {view === "changes" ? <ChangesView /> : <PullRequestView />}
    </div>
  );
}

function ChangesView() {
  const { t } = useLocale();
  const workspacePath = useAppStore((state) => state.workspacePath);
  const [status, setStatus] = useState<GitStatus | null>(null);
  const [branches, setBranches] = useState<GitBranchInfo[]>([]);
  const [history, setHistory] = useState<GitCommitInfo[]>([]);
  const [selected, setSelected] = useState<FileSelection | null>(null);
  const [diff, setDiff] = useState<GitDiff | null>(null);
  const [diffLoading, setDiffLoading] = useState(false);
  const [commitMessage, setCommitMessage] = useState("");
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [branchOpen, setBranchOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [discardTarget, setDiscardTarget] = useState<GitFileStatus | null>(null);
  const [visibleFileCount, setVisibleFileCount] = useState(200);

  const refresh = useCallback(async () => {
    if (!workspacePath) return;
    setLoading(true);
    try {
      const [nextStatus, nextBranches, nextHistory] = await Promise.all([
        gitStatus(workspacePath),
        gitBranches(workspacePath),
        gitLog(workspacePath, 50),
      ]);
      setStatus(nextStatus);
      setBranches(nextBranches);
      setHistory(nextHistory);
      setVisibleFileCount(200);
      setLoadError(null);
      setSelected((current) => {
        if (!current) return null;
        const stillThere = nextStatus.files.some((file) => file.path === current.path);
        return stillThere ? current : null;
      });
    } catch (cause) {
      setStatus(null);
      setBranches([]);
      setHistory([]);
      setDiff(null);
      setSelected(null);
      setLoadError(causeMessage(cause));
    } finally {
      setLoading(false);
    }
  }, [workspacePath]);

  useEffect(() => {
    setStatus(null);
    setDiff(null);
    setSelected(null);
    setLoadError(null);
    setActionError(null);
    setCommitMessage("");
    setBranchOpen(false);
    if (workspacePath) void refresh();
  }, [workspacePath, refresh]);

  useEffect(() => {
    if (!workspacePath || !selected) {
      setDiff(null);
      return;
    }
    let cancelled = false;
    setDiffLoading(true);
    void gitDiff(workspacePath, selected.side === "staged", selected.path, selected.origPath)
      .then((next) => {
        if (!cancelled) {
          setDiff(next);
          setActionError(null);
        }
      })
      .catch((cause) => {
        if (!cancelled) {
          setDiff(null);
          setActionError(causeMessage(cause));
        }
      })
      .finally(() => {
        if (!cancelled) setDiffLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [workspacePath, selected]);

  const groups = useMemo(() => groupScmFiles(status?.files ?? []), [status]);
  const listedCount = groups.staged.length + groups.unstaged.length + groups.untracked.length;
  const renderedDiff = useMemo(() => truncateHunks(diff?.hunks ?? [], DIFF_LINE_CAP), [diff]);
  const remainingBudget = { n: visibleFileCount };
  const visibleStaged = takeVisible(groups.staged, remainingBudget);
  const visibleUnstaged = takeVisible(groups.unstaged, remainingBudget);
  const visibleUntracked = takeVisible(groups.untracked, remainingBudget);

  const runGit = async (operation: () => Promise<unknown>, refreshAfter = true) => {
    if (!workspacePath) return;
    setBusy(true);
    try {
      await operation();
      setActionError(null);
      if (refreshAfter) await refresh();
    } catch (cause) {
      setActionError(causeMessage(cause));
    } finally {
      setBusy(false);
    }
  };

  const commit = async () => {
    if (!workspacePath || !commitMessage.trim() || groups.staged.length === 0) return;
    await runGit(async () => {
      await gitCommit(workspacePath, commitMessage.trim());
      setCommitMessage("");
    });
  };

  const onCommitKey = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
      event.preventDefault();
      void commit();
    }
  };

  const confirmDiscard = async () => {
    if (!workspacePath || !discardTarget) return;
    const target = discardTarget;
    setDiscardTarget(null);
    await runGit(() => gitDiscard(workspacePath, [target.path]));
  };

  if (!workspacePath) {
    return (
      <div className="feature-section-card scm-empty-card">
        <div className="feature-empty">
          <FolderOpen size={23} />
          <h3>{t("noWorkspace")}</h3>
          <p>{t("openWorkspaceToViewGit")}</p>
          <button type="button" className="feature-button is-primary" onClick={() => void pickWorkspaceFolder()}>
            {t("openFolder")}
          </button>
        </div>
      </div>
    );
  }

  if (loadError && !status) {
    const notGit = isNotGitRepoError(loadError);
    return (
      <div className="feature-section-card scm-empty-card">
        <div className="feature-empty">
          <AlertCircle size={23} />
          <h3>{notGit ? t("scmNotGitRepository") : t("gitUnavailable")}</h3>
          <p>{loadError}</p>
          <button type="button" className="feature-button is-quiet" onClick={() => void refresh()} disabled={loading}>
            <RefreshCw size={14} className={cn(loading && "spin")} /> {t("refresh")}
          </button>
        </div>
      </div>
    );
  }

  const letterFor = (file: GitFileStatus, side: FileSide) => {
    if (side === "staged") return indexLetter(file.status_code) || file.status_code.trim() || "M";
    if (side === "untracked") return "?";
    return worktreeLetter(file.status_code) || file.status_code.trim() || "M";
  };

  return (
    <div className="source-control-layout source-control-live scm-changes-layout">
      <aside className="source-file-pane scm-left-pane">
        <div className="scm-toolbar">
          <button
            type="button"
            className="scm-branch-button"
            aria-expanded={branchOpen}
            aria-label={t("scmSwitchBranch")}
            title={workspacePath}
            onClick={() => setBranchOpen((open) => !open)}
          >
            <GitBranch size={13} />
            <strong>{status?.branch || "—"}</strong>
            <ChevronDown size={12} />
          </button>
          <span className="scm-sha" title={status?.sha}>{status?.sha?.slice(0, 7) || "—"}</span>
          <span className="scm-toolbar-spacer" />
          <button type="button" className="scm-icon-button" title={t("scmPull")} aria-label={t("scmPull")} disabled={busy || loading} onClick={() => void runGit(() => gitPull(workspacePath))}>
            <ArrowDown size={13} />
          </button>
          <button type="button" className="scm-icon-button" title={t("scmPush")} aria-label={t("scmPush")} disabled={busy || loading} onClick={() => void runGit(() => gitPush(workspacePath))}>
            <ArrowUp size={13} />
          </button>
          <button type="button" className="scm-icon-button" title={t("refresh")} aria-label={t("refresh")} disabled={loading} onClick={() => void refresh()}>
            <RefreshCw size={13} className={cn(loading && "spin")} />
          </button>
        </div>
        {branchOpen && (
          <div className="scm-branch-menu" role="listbox" aria-label={t("branches")}>
            {branches.length === 0 ? (
              <div className="scm-muted">{t("noBranches")}</div>
            ) : branches.map((branch) => (
              <button
                key={branch.name}
                type="button"
                role="option"
                aria-selected={branch.current}
                className={cn("scm-branch-option", branch.current && "is-current")}
                disabled={branch.current || busy}
                onClick={() => {
                  setBranchOpen(false);
                  void runGit(() => gitCheckoutBranch(workspacePath, branch.name));
                }}
              >
                <GitBranch size={12} />
                <span>{branch.name}</span>
                <small>{branch.sha.slice(0, 7)}</small>
                {branch.current && <Check size={12} />}
              </button>
            ))}
          </div>
        )}
        {actionError && <div className="scm-inline-error" role="alert">{actionError}</div>}
        <div className="scm-file-scroll">
          {loading && !status ? (
            <div className="scm-spinner-block"><LoaderCircle size={16} className="spin" /> {t("loading")}</div>
          ) : groups.staged.length + groups.unstaged.length + groups.untracked.length === 0 ? (
            <div className="source-empty-list scm-clean">
              <Check size={18} />
              <strong>{t("noChangesShort")}</strong>
              <span>{t("workingTreeClean")}</span>
            </div>
          ) : (
            <>
              <FileGroup
                title={t("stagedChanges")}
                files={visibleStaged}
                side="staged"
                selected={selected}
                letterFor={letterFor}
                actionLabel={t("unstage")}
                bulkLabel={t("scmUnstageAll")}
                onSelect={setSelected}
                onAction={(file) => void runGit(() => gitUnstage(workspacePath, [file.path]))}
                onBulk={() => void runGit(() => gitUnstage(workspacePath, groups.staged.map((file) => file.path)))}
                busy={busy}
              />
              <FileGroup
                title={t("changes")}
                files={visibleUnstaged}
                side="unstaged"
                selected={selected}
                letterFor={letterFor}
                actionLabel={t("stage")}
                bulkLabel={t("scmStageAll")}
                discardLabel={t("discard")}
                onSelect={setSelected}
                onAction={(file) => void runGit(() => gitStage(workspacePath, [file.path]))}
                onBulk={() => void runGit(() => gitStage(workspacePath, groups.unstaged.map((file) => file.path)))}
                onDiscard={setDiscardTarget}
                busy={busy}
              />
              <FileGroup
                title={t("untracked")}
                files={visibleUntracked}
                side="untracked"
                selected={selected}
                letterFor={letterFor}
                actionLabel={t("stage")}
                bulkLabel={t("scmStageAll")}
                onSelect={setSelected}
                onAction={(file) => void runGit(() => gitStage(workspacePath, [file.path]))}
                onBulk={() => void runGit(() => gitStage(workspacePath, groups.untracked.map((file) => file.path)))}
                busy={busy}
              />
              {visibleFileCount < listedCount && (
                <button
                  type="button"
                  className="feature-text-button search-load-more"
                  onClick={() => setVisibleFileCount((count) => Math.min(listedCount, count + 200))}
                >
                  {t("showMoreResults")} · {Math.min(listedCount - visibleFileCount, 200)}
                </button>
              )}
            </>
          )}
          <button type="button" className="scm-history-toggle" aria-expanded={historyOpen} onClick={() => setHistoryOpen((open) => !open)}>
            {historyOpen ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
            <History size={12} />
            {t("history")}
            <span>{history.length}</span>
          </button>
          {historyOpen && (
            <div className="scm-history-list">
              {history.length === 0 ? (
                <div className="scm-muted">{t("noCommits")}</div>
              ) : history.map((item) => (
                <div key={item.sha} className="scm-history-row">
                  <GitCommitHorizontal size={12} />
                  <span>
                    <strong title={item.message}>{item.message}</strong>
                    <small>
                      {item.short_sha} · {item.author} · {formatRelativeTime(item.timestamp * 1000)}
                    </small>
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>
        <div className="commit-box scm-commit-box">
          <textarea
            value={commitMessage}
            onChange={(event) => setCommitMessage(event.target.value)}
            onKeyDown={onCommitKey}
            placeholder={t("commitMessage")}
            rows={3}
          />
          <div className="scm-commit-row">
            <span className="scm-muted">{t("scmStagedCount", { count: groups.staged.length })}</span>
            <button
              type="button"
              className="feature-button is-primary scm-commit-button"
              disabled={!commitMessage.trim() || groups.staged.length === 0 || busy}
              onClick={() => void commit()}
            >
              <GitCommitHorizontal size={13} /> {t("commit")}
            </button>
          </div>
        </div>
      </aside>
      <main className="diff-pane scm-diff-pane">
        <div className="diff-pane-header">
          <h2>{selected ? selected.path : t("noChangesShort")}</h2>
        </div>
        {diffLoading ? (
          <div className="scm-spinner-block"><LoaderCircle size={16} className="spin" /> {t("loadingDiff")}</div>
        ) : !selected ? (
          <div className="scm-diff-empty">{t("diffEmptyDescription")}</div>
        ) : renderedDiff.hunks.length === 0 ? (
          <div className="scm-diff-empty">{t("diffEmptyDescription")}</div>
        ) : (
          <div className="scm-diff-hunks">
            {(diff?.truncated || renderedDiff.truncated) && (
              <div className="scm-diff-truncated" role="status">
                {renderedDiff.truncated ? t("scmDiffLineTruncated") : t("diffTruncated")}
              </div>
            )}
            {renderedDiff.hunks.map((hunk, index) => (
              <DiffHunkView key={`${hunk.file}:${hunk.new_start}:${index}`} hunk={hunk} />
            ))}
          </div>
        )}
      </main>
      <Dialog open={Boolean(discardTarget)} onOpenChange={(open) => { if (!open) setDiscardTarget(null); }}>
        <DialogContent className="scm-discard-dialog" showCloseButton={false}>
          <DialogHeader>
            <DialogTitle>{t("discard")}</DialogTitle>
            <DialogDescription>
              {t("scmDiscardConfirm", { path: discardTarget?.path ?? "" })}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <button type="button" className="feature-button is-secondary" onClick={() => setDiscardTarget(null)}>{t("cancel")}</button>
            <button type="button" className="feature-button is-danger" onClick={() => void confirmDiscard()}>{t("discard")}</button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function FileGroup({
  title,
  files,
  side,
  selected,
  letterFor,
  actionLabel,
  bulkLabel,
  discardLabel,
  onSelect,
  onAction,
  onBulk,
  onDiscard,
  busy,
}: {
  title: string;
  files: GitFileStatus[];
  side: FileSide;
  selected: FileSelection | null;
  letterFor: (file: GitFileStatus, side: FileSide) => string;
  actionLabel: string;
  bulkLabel: string;
  discardLabel?: string;
  onSelect: (selection: FileSelection) => void;
  onAction: (file: GitFileStatus) => void;
  onBulk: () => void;
  onDiscard?: (file: GitFileStatus) => void;
  busy: boolean;
}) {
  if (files.length === 0) return null;
  return (
    <section className="scm-file-group">
      <header className="scm-group-head">
        <strong>{title}</strong>
        <span>{files.length}</span>
        <button type="button" className="scm-text-action" disabled={busy} onClick={onBulk}>{bulkLabel}</button>
      </header>
      {files.map((file) => {
        const { name, dir } = splitGitPath(file.path);
        const letter = letterFor(file, side);
        const isSelected = selected?.path === file.path && selected.side === side;
        return (
          <div key={`${side}:${file.path}`} className={cn("source-file-row scm-file-row", isSelected && "is-selected")}>
            <button
              type="button"
              className="scm-file-main"
              aria-label={file.path}
              onClick={() => onSelect({ path: file.path, side, origPath: file.orig_path })}
            >
              <span className={cn("scm-status", statusTone(letter))}>{letter}</span>
              <span className="scm-file-copy">
                <strong>{name}</strong>
                {dir ? <small>{dir}</small> : null}
              </span>
            </button>
            <div className="scm-file-actions">
              <button
                type="button"
                className="scm-text-action"
                disabled={busy}
                aria-label={`${actionLabel} ${name}`}
                onClick={() => onAction(file)}
              >
                {actionLabel}
              </button>
              {onDiscard && discardLabel && (
                <button
                  type="button"
                  className="scm-text-action is-danger"
                  disabled={busy || file.untracked}
                  aria-label={`${discardLabel} ${name}`}
                  onClick={() => onDiscard(file)}
                >
                  <RotateCcw size={11} /> {discardLabel}
                </button>
              )}
            </div>
          </div>
        );
      })}
    </section>
  );
}

function takeVisible(files: GitFileStatus[], remaining: { n: number }): GitFileStatus[] {
  if (remaining.n <= 0) return [];
  const slice = files.slice(0, remaining.n);
  remaining.n -= slice.length;
  return slice;
}

function DiffHunkView({ hunk }: { hunk: DiffHunk }) {
  return (
    <section className="scm-diff-hunk">
      <header className="scm-diff-hunk-head">
        @@ -{hunk.old_start},{hunk.old_count} +{hunk.new_start},{hunk.new_count} @@
      </header>
      {hunk.lines.map((line, index) => {
        const kind = line.startsWith("+") ? "is-add" : line.startsWith("-") ? "is-del" : line.startsWith("\\") ? "is-meta" : "is-ctx";
        return (
          <pre key={index} className={cn("scm-diff-line", kind)}>{line || " "}</pre>
        );
      })}
    </section>
  );
}

function PullRequestView() {
  const { t } = useLocale();
  const workspacePath = useAppStore((state) => state.workspacePath);
  const [tab, setTab] = useState<PrTab>("all");
  const [query, setQuery] = useState("");
  const [items, setItems] = useState<GhPrListItem[]>([]);
  const [selected, setSelected] = useState<number | null>(null);
  const [detail, setDetail] = useState<GhPrView | null>(null);
  const [loading, setLoading] = useState(false);
  const [detailLoading, setDetailLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [detailError, setDetailError] = useState<string | null>(null);

  const filter: GhPrFilter = tab === "all" ? "all" : tab;

  const refresh = useCallback(async () => {
    if (!workspacePath) return;
    setLoading(true);
    try {
      const raw = await ghPrList(workspacePath, filter);
      const parsed = JSON.parse(raw) as GhPrListItem[];
      setItems(Array.isArray(parsed) ? parsed : []);
      setError(null);
    } catch (cause) {
      setItems([]);
      setSelected(null);
      setDetail(null);
      setError(causeMessage(cause));
    } finally {
      setLoading(false);
    }
  }, [workspacePath, filter]);

  useEffect(() => {
    setItems([]);
    setSelected(null);
    setDetail(null);
    setError(null);
    if (workspacePath) void refresh();
  }, [workspacePath, refresh]);

  useEffect(() => {
    if (!workspacePath || selected == null) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    setDetailLoading(true);
    void ghPrView(workspacePath, selected)
      .then((raw) => {
        if (cancelled) return;
        setDetail(JSON.parse(raw) as GhPrView);
        setDetailError(null);
      })
      .catch((cause) => {
        if (cancelled) return;
        setDetail(null);
        setDetailError(causeMessage(cause));
      })
      .finally(() => {
        if (!cancelled) setDetailLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [workspacePath, selected]);

  if (!workspacePath) {
    return (
      <div className="feature-section-card scm-empty-card">
        <div className="feature-empty">
          <FolderOpen size={23} />
          <h3>{t("noWorkspace")}</h3>
          <p>{t("openWorkspaceToViewGit")}</p>
          <button type="button" className="feature-button is-primary" onClick={() => void pickWorkspaceFolder()}>
            {t("openFolder")}
          </button>
        </div>
      </div>
    );
  }

  const visible = items.filter((pr) => matchesPrQuery(pr, query));
  const stateLabel = (key: ReturnType<typeof prStateKey>) => {
    if (key === "draft") return t("scmPrDraft");
    if (key === "merged") return t("scmPrMerged");
    if (key === "closed") return t("scmPrClosed");
    return t("scmPrOpen");
  };

  return (
    <div className="source-control-layout scm-pr-layout">
      <aside className="scm-pr-list-pane">
        <FeatureTabs
          className="scm-pr-tabs"
          ariaLabel={t("pullRequests")}
          idPrefix="scm-pr"
          tabs={[
            { id: "all", label: t("all") },
            { id: "review", label: t("scmPrReviewing") },
            { id: "mine", label: t("scmPrCreatedByMe") },
          ]}
          active={tab}
          onChange={(id) => setTab(id as PrTab)}
        />
        <div className="scm-pr-search-row">
          <label className="scm-pr-search">
            <Search size={13} />
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder={t("scmSearchPullRequest")}
              aria-label={t("scmSearchPullRequest")}
            />
          </label>
          <button type="button" className="scm-icon-button" aria-label={t("scmFilterPullRequests")} title={t("scmFilterPullRequests")}>
            <ListFilter size={13} />
          </button>
          <button type="button" className="scm-icon-button" aria-label={t("refresh")} title={t("refresh")} disabled={loading} onClick={() => void refresh()}>
            <RefreshCw size={13} className={cn(loading && "spin")} />
          </button>
        </div>
        {error && <div className="scm-inline-error" role="alert">{error}</div>}
        <div className="scm-pr-list">
          {loading ? (
            <div className="scm-spinner-block"><LoaderCircle size={16} className="spin" /> {t("loading")}</div>
          ) : visible.length === 0 ? (
            <div className="scm-pr-empty">{t("scmNoPullRequests")}</div>
          ) : visible.map((pr) => {
            const state = prStateKey(pr);
            const updated = pr.updatedAt ? formatRelativeTime(Date.parse(pr.updatedAt)) : "";
            return (
              <button
                key={pr.number}
                type="button"
                className={cn("scm-pr-row", selected === pr.number && "is-selected")}
                onClick={() => setSelected(pr.number)}
              >
                <span className={cn("scm-pr-dot", `is-${state}`)} aria-hidden="true" />
                <span className="scm-pr-copy">
                  <strong><span className="scm-pr-number">#{pr.number}</span> {pr.title}</strong>
                  <small>
                    {ghAuthorLogin(pr.author)}
                    {pr.headRefName ? ` · ${pr.headRefName}` : ""}
                    {updated ? ` · ${updated}` : ""}
                    {` · ${stateLabel(state)}`}
                  </small>
                </span>
              </button>
            );
          })}
        </div>
      </aside>
      <main className="scm-pr-detail">
        {detailLoading ? (
          <div className="scm-spinner-block"><LoaderCircle size={16} className="spin" /> {t("loading")}</div>
        ) : detailError ? (
          <div className="scm-inline-error" role="alert">{detailError}</div>
        ) : !detail ? (
          <div className="scm-pr-empty">{t("scmSelectPullRequest")}</div>
        ) : (
          <article className="scm-pr-article">
            <header className="scm-pr-detail-head">
              <h2>#{detail.number} {detail.title}</h2>
              <div className="scm-pr-meta">
                <span className={cn("scm-pr-badge", `is-${prStateKey(detail)}`)}>{stateLabel(prStateKey(detail))}</span>
                <span>{ghAuthorLogin(detail.author)}</span>
                {detail.headRefName && detail.baseRefName && <span>{detail.headRefName} → {detail.baseRefName}</span>}
                {detail.updatedAt && <span>{formatRelativeTime(Date.parse(detail.updatedAt))}</span>}
              </div>
              <div className="scm-pr-stats">
                <span className="is-add">+{detail.additions ?? 0}</span>
                <span className="is-del">-{detail.deletions ?? 0}</span>
                {detail.changedFiles != null && <span>{detail.changedFiles} {t("filesChanged")}</span>}
              </div>
              {detail.url && (
                <button
                  type="button"
                  className="feature-button is-secondary"
                  onClick={() => void openExternal(detail.url!)}
                >
                  <ExternalLink size={13} /> {t("scmOpenInBrowser")}
                </button>
              )}
            </header>
            {detail.body ? <pre className="scm-pr-body">{detail.body}</pre> : null}
          </article>
        )}
      </main>
    </div>
  );
}
