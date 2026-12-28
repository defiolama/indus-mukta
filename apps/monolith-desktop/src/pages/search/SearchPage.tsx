import { useCallback, useEffect, useMemo, useState } from "react";
import {
  ArrowRight,
  CaseSensitive,
  ChevronDown,
  FileCode2,
  FolderOpen,
  FolderTree,
  Hash,
  Loader2,
  Regex,
  Search,
  SlidersHorizontal,
} from "lucide-react";
import {
  readFileContent,
  searchContent,
  searchFiles,
  type ContentSearchResult,
  type FileSearchResult,
  type SearchOptions,
} from "../../lib/ipc";
import { useLocale } from "../../lib/i18n";
import { FeatureTabs } from "../../components/FeatureTabs";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "../../components/ui/select";
import { cn } from "../../lib/utils";
import { useAppStore } from "../../store/app";
import { open as openDialog } from "@tauri-apps/plugin-dialog";

type SearchMode = "files" | "content";
type SearchScope = "workspace" | "current";
type SearchResult = FileSearchResult | ContentSearchResult;

function resultPath(result: SearchResult): string {
  return "file" in result ? result.file : result.path;
}

function resultLine(result: SearchResult): number {
  return "file" in result ? result.line : 1;
}

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

function relativePath(path: string, root: string | null): string {
  if (!root) return path;
  const normalizedPath = path.replaceAll("\\", "/");
  const normalizedRoot = root.replaceAll("\\", "/").replace(/\/$/, "");
  return normalizedPath.startsWith(`${normalizedRoot}/`)
    ? normalizedPath.slice(normalizedRoot.length + 1)
    : normalizedPath;
}

function languageForPath(path: string): string {
  const ext = fileName(path).split(".").pop()?.toLowerCase() ?? "";
  switch (ext) {
    case "rs": return "rust";
    case "ts":
    case "tsx": return "typescript";
    case "js":
    case "jsx": return "javascript";
    case "json": return "json";
    case "py": return "python";
    case "go": return "go";
    case "md": return "markdown";
    case "css": return "css";
    case "html": return "html";
    default: return "plaintext";
  }
}

export function SearchPage() {
  const { t } = useLocale();
  const workspacePath = useAppStore((state) => state.workspacePath);
  const openTab = useAppStore((state) => state.openTab);
  const notify = useAppStore((state) => state.notify);
  const [mode, setMode] = useState<SearchMode>("files");
  const [scope, setScope] = useState<SearchScope>("workspace");
  const [scopePath, setScopePath] = useState(workspacePath);
  const [query, setQuery] = useState("");
  const [glob, setGlob] = useState("");
  const [exclude, setExclude] = useState("node_modules,dist,target,.git");
  const [regex, setRegex] = useState(false);
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [showOptions, setShowOptions] = useState(false);
  const [results, setResults] = useState<SearchResult[]>([]);
  const [selected, setSelected] = useState<SearchResult | null>(null);
  const [previewContent, setPreviewContent] = useState<string | null>(null);
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [loading, setLoading] = useState(false);
  const [searched, setSearched] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [visibleResultCount, setVisibleResultCount] = useState(50);

  useEffect(() => {
    if (!scopePath || scopePath === workspacePath) setScopePath(workspacePath);
  }, [scopePath, workspacePath]);

  const rootPath = scope === "workspace" ? workspacePath : scopePath || workspacePath;
  const options = useMemo<SearchOptions>(() => ({
    glob: glob.trim() || undefined,
    exclude: exclude.split(",").map((item) => item.trim()).filter(Boolean),
    regex,
    caseSensitive,
  }), [caseSensitive, exclude, glob, regex]);

  const runSearch = useCallback(async () => {
    const trimmedQuery = query.trim();
    if (!rootPath) {
      setError(t("openWorkspaceToSearch"));
      setSearched(true);
      return;
    }
    if (!trimmedQuery) {
      setError(t("searchHint"));
      setSearched(false);
      return;
    }

    setLoading(true);
    setSearched(true);
    setError(null);
    try {
      const next = mode === "files"
        ? await searchFiles(rootPath, trimmedQuery, 200, options)
        : await searchContent(rootPath, trimmedQuery, 200, options);
      setResults(next);
      setSelected(next[0] ?? null);
      setVisibleResultCount(50);
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      setResults([]);
      setSelected(null);
      setError(message || t("searchError"));
    } finally {
      setLoading(false);
    }
  }, [mode, options, query, rootPath, t]);

  useEffect(() => {
    if (!query.trim() || !searched) return;
    const timer = window.setTimeout(() => { void runSearch(); }, 250);
    return () => window.clearTimeout(timer);
  }, [mode, options, query, rootPath]);

  useEffect(() => {
    let alive = true;
    if (!selected || ("is_dir" in selected && selected.is_dir)) {
      setPreviewContent(null);
      setLoadingPreview(false);
      return () => { alive = false; };
    }
    setLoadingPreview(true);
    void readFileContent(resultPath(selected))
      .then((content) => {
        if (alive) setPreviewContent(content);
      })
      .catch(() => {
        if (alive) setPreviewContent(null);
      })
      .finally(() => {
        if (alive) setLoadingPreview(false);
      });
    return () => { alive = false; };
  }, [selected]);

  const openSelected = useCallback(async (result: SearchResult | null) => {
    if (!result || ("is_dir" in result && result.is_dir)) return;
    const path = resultPath(result);
    try {
      const content = await readFileContent(path);
      const name = fileName(path);
      openTab({
        id: path,
        path,
        name,
        isDirty: false,
        content,
        originalContent: content,
        language: languageForPath(path),
        cursor: { line: resultLine(result), column: 1 },
      });
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      notify("error", message || t("unableLoadDirectory"));
    }
  }, [notify, openTab, t]);

  const chooseFolder = useCallback(async () => {
    try {
      const selectedFolder = await openDialog({ directory: true, multiple: false });
      if (typeof selectedFolder === "string") {
        setScope("current");
        setScopePath(selectedFolder);
        setError(null);
      }
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      notify("error", message || t("unableLoadDirectory"));
    }
  }, [notify, t]);

  const previewLines = useMemo(() => {
    if (!previewContent || !selected) return [];
    const lines = previewContent.split(/\r?\n/);
    const line = resultLine(selected);
    const start = Math.max(0, line - 3);
    return lines.slice(start, Math.min(lines.length, start + 9)).map((text, index) => ({
      number: start + index + 1,
      text,
    }));
  }, [previewContent, selected]);

  const clearSearch = () => {
    setQuery("");
    setResults([]);
    setSelected(null);
    setPreviewContent(null);
    setSearched(false);
    setError(null);
  };

  return (
    <div className="feature-page feature-page-workspace search-page">
      <header className="feature-page-header">
        <div className="feature-heading-copy">
          <div className="feature-heading-icon"><Search size={20} /></div>
          <div>
            <h1>{t("search")}</h1>
          </div>
        </div>
        <div className="feature-header-actions">
          <button type="button" className="feature-button is-secondary" onClick={chooseFolder}>
            <FolderOpen size={14} /> {t("chooseFolder")}
          </button>
        </div>
      </header>

      <div className="search-workspace search-workspace-live">
        <section className="search-results-pane">
          <div className="search-toolbar">
            <FeatureTabs className="search-mode-tabs" tabs={[{ id: "files", label: <><FileCode2 size={13} /> {t("filesMode")}</> }, { id: "content", label: <><Hash size={13} /> {t("contentMode")}</> }]} active={mode} onChange={(value) => setMode(value as SearchMode)} ariaLabel={t("search")} />
            <div className="search-scope-row">
              <FolderTree size={13} />
              <Select value={scope} onValueChange={(value) => setScope(value as SearchScope)}>
                <SelectTrigger className="min-w-0 flex-1" aria-label={t("scope")}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="workspace">{t("workspace")}</SelectItem>
                  <SelectItem value="current">{t("currentFolder")}</SelectItem>
                </SelectContent>
              </Select>
            </div>
          </div>

          <div className="search-querybar">
            <Search size={15} />
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => { if (event.key === "Enter") void runSearch(); }}
              placeholder={mode === "files" ? t("searchFilesPlaceholder") : t("searchContentPlaceholder")}
              aria-label={mode === "files" ? t("searchFilesPlaceholder") : t("searchContentPlaceholder")}
              autoFocus
            />
            {query && <button type="button" className="search-clear-button" onClick={clearSearch} aria-label={t("clearSearch")}>×</button>}
            <button type="button" className="feature-button is-primary search-submit" onClick={() => void runSearch()} disabled={loading}>
              {loading ? <Loader2 size={13} className="spin" /> : <Search size={13} />} {t("searchAction")}
            </button>
          </div>

          <div className="search-options-toggle-row">
            <button type="button" className="feature-text-button" onClick={() => setShowOptions((value) => !value)}>
              <SlidersHorizontal size={13} /> {t("searchOptions")} <ChevronDown size={13} className={cn(showOptions && "rotate-180")} />
            </button>
            <span className="feature-result-count">{results.length} {t("resultsLabel")}</span>
          </div>

          {showOptions && (
            <div className="search-options-panel">
              <label><span>{t("globPattern")}</span><input value={glob} onChange={(event) => setGlob(event.target.value)} placeholder="**/*.{ts,tsx}" /></label>
              <label><span>{t("excludePatterns")}</span><input value={exclude} onChange={(event) => setExclude(event.target.value)} placeholder="node_modules,dist" /></label>
              <label className="search-option-check"><input type="checkbox" checked={regex} onChange={(event) => setRegex(event.target.checked)} /><Regex size={13} /><span>{t("regexMode")}</span></label>
              <label className="search-option-check"><input type="checkbox" checked={caseSensitive} onChange={(event) => setCaseSensitive(event.target.checked)} /><CaseSensitive size={13} /><span>{t("caseSensitive")}</span></label>
            </div>
          )}

          {error && <div className="search-error" role="alert">{error}</div>}
          {loading && <div className="search-inline-state"><Loader2 size={16} className="spin" /> {t("searching")}</div>}
          {!loading && !workspacePath && <div className="search-inline-state"><FolderOpen size={17} /><span>{t("openWorkspaceToSearch")}</span></div>}
          {!loading && searched && !error && results.length === 0 && <div className="search-inline-state"><Search size={17} /><span>{t("noResults")}</span></div>}
          {!loading && !searched && workspacePath && <div className="search-inline-state"><Search size={17} /><span>{t("searchHint")}</span></div>}

          {!loading && results.length > 0 && (
            <div className="search-result-list" aria-label={t("resultsLabel")}>
              {results.slice(0, visibleResultCount).map((result, index) => {
                const path = resultPath(result);
                const directory = "is_dir" in result && result.is_dir;
                return (
                  <button type="button" key={`${path}-${resultLine(result)}-${index}`} className={cn("search-result", selected === result && "is-selected")} onClick={() => setSelected(result)}>
                    {directory ? <FolderTree size={16} /> : "file" in result ? <Hash size={16} /> : <FileCode2 size={16} />}
                    <span>
                      <strong>{relativePath(path, rootPath)}</strong>
                      <small>{directory ? t("folder") : `${t("lineLabel")} ${resultLine(result)} · ${"file" in result ? result.text : t("openInEditor")}`}</small>
                    </span>
                    <ArrowRight size={14} />
                  </button>
                );
              })}
              {visibleResultCount < results.length && <button type="button" className="feature-text-button search-load-more" onClick={() => setVisibleResultCount((count) => Math.min(results.length, count + 50))}>{t("showMoreResults")} · {Math.min(results.length - visibleResultCount, 50)}</button>}
            </div>
          )}
        </section>

        <aside className="search-preview" aria-label={t("preview")}>
          <div className="search-preview-head">
            <div><h2>{selected ? fileName(resultPath(selected)) : t("preview")}</h2></div>
            {selected && !("is_dir" in selected && selected.is_dir) && <button type="button" className="feature-button is-secondary" onClick={() => void openSelected(selected)}><ArrowRight size={13} /> {t("openInEditor")}</button>}
          </div>
          {selected && !("is_dir" in selected && selected.is_dir) ? (
            <>
              <div className="preview-file"><FileCode2 size={17} /><div><strong>{relativePath(resultPath(selected), rootPath)}</strong><span>{languageForPath(resultPath(selected))} · {t("lineLabel")} {resultLine(selected)}</span></div></div>
              <div className="preview-content preview-code" aria-live="polite">
                {loadingPreview && <div className="search-inline-state"><Loader2 size={15} className="spin" /> {t("loading")}</div>}
                {!loadingPreview && previewLines.map((line) => <div key={line.number} className={cn("preview-code-line", line.number === resultLine(selected) && "is-match")}><span>{line.number}</span><code>{line.text || " "}</code></div>)}
                {!loadingPreview && previewContent === null && <div className="search-inline-state"><FileCode2 size={16} /> {t("noPreview")}</div>}
              </div>
            </>
          ) : (
            <div className="search-preview-empty"><Search size={23} /><strong>{t("searchPreviewEmpty")}</strong><span>{t("searchPreviewHint")}</span></div>
          )}
        </aside>
      </div>
    </div>
  );
}
