// SearchPanel — 文件/内容搜索 (P2-006)
//
// 支持文件名搜索和内容搜索，结果可点击跳转

import { useState, useCallback } from "react";
import { Search, FileText, Hash, X } from "lucide-react";
import {
  searchFiles,
  searchContent,
  readFileContent,
  type FileSearchResult,
  type ContentSearchResult,
} from "../lib/ipc";
import { useAppStore } from "../store/app";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";

type SearchMode = "files" | "content";
type SearchResult = FileSearchResult | ContentSearchResult;

export function SearchPanel() {
  const [query, setQuery] = useState("");
  const [mode, setMode] = useState<SearchMode>("files");
  const [results, setResults] = useState<SearchResult[]>([]);
  const [loading, setLoading] = useState(false);
  const [searched, setSearched] = useState(false);
  const workspacePath = useAppStore((s) => s.workspacePath);
  const openTab = useAppStore((s) => s.openTab);
  const { t } = useLocale();

  const handleSearch = useCallback(async () => {
    if (!query.trim() || !workspacePath) return;
    setLoading(true);
    setSearched(true);
    try {
      if (mode === "files") {
        const r = await searchFiles(workspacePath, query, 100);
        setResults(r);
      } else {
        const r = await searchContent(workspacePath, query, 100);
        setResults(r);
      }
    } catch {
      setResults([]);
    }
    setLoading(false);
  }, [query, mode, workspacePath]);

  const handleResultClick = useCallback(
    (result: SearchResult) => {
      if ("file" in result) {
        // Content search result
        void readFileContent(result.file).then((content) => {
            const name = result.file.split(/[\\/]/).pop() ?? result.file;
            const ext = name.split(".").pop() ?? "";
            openTab({
              id: result.file,
              path: result.file,
              name,
              isDirty: false,
              content,
              originalContent: content,
              language: extToLang(ext),
            });
          });
      } else {
        // File search result
        void readFileContent(result.path).then((content) => {
            const ext = result.name.split(".").pop() ?? "";
            openTab({
              id: result.path,
              path: result.path,
              name: result.name,
              isDirty: false,
              content,
              originalContent: content,
              language: extToLang(ext),
            });
          });
      }
    },
    [openTab],
  );

  return (
    <div className="flex h-full flex-col">
      {/* 搜索栏 */}
      <div className="shrink-0 border-b border-border p-2">
        <div className="flex gap-1.5">
          <div className="flex shrink-0 gap-0.5">
            <button
              onClick={() => setMode("files")}
              className={cn(
                "rounded px-2 py-1 text-xs",
                mode === "files" ? "bg-bg-hover text-text-primary" : "text-text-muted hover:text-text-primary",
              )}
            >
              {t("filesMode")}
            </button>
            <button
              onClick={() => setMode("content")}
              className={cn(
                "rounded px-2 py-1 text-xs",
                mode === "content" ? "bg-bg-hover text-text-primary" : "text-text-muted hover:text-text-primary",
              )}
            >
              {t("contentMode")}
            </button>
          </div>
          <div className="relative flex-1">
            <Search size={12} className="absolute left-2 top-1/2 -translate-y-1/2 text-text-muted" />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && handleSearch()}
              placeholder={mode === "files" ? t("searchFilesPlaceholder") : t("searchContentPlaceholder")}
              className="w-full rounded border border-border bg-bg-tertiary py-1 pl-7 pr-2 text-xs text-text-primary focus:border-primary focus:outline-none"
              autoFocus
            />
          </div>
          {query && (
            <button onClick={() => { setQuery(""); setResults([]); setSearched(false); }} className="rounded p-1 text-text-muted hover:bg-bg-hover">
              <X size={12} />
            </button>
          )}
        </div>
      </div>

      {/* 结果列表 */}
      <div className="flex-1 overflow-y-auto">
        {loading && <div className="p-2 text-xs text-text-muted">{t("searching")}</div>}

        {!loading && searched && results.length === 0 && (
          <div className="p-2 text-xs text-text-muted">{t("noResults")}</div>
        )}

        {!loading && results.length > 0 && (
          <div className="py-1">
            {results.map((r, i) => (
              <SearchResultItem key={i} result={r} onClick={() => handleResultClick(r)} />
            ))}
          </div>
        )}

        {!loading && !searched && (
          <div className="p-2 text-xs text-text-muted">
            {workspacePath ? t("searchHint") : t("openWorkspaceToSearch")}
          </div>
        )}
      </div>
    </div>
  );
}

function SearchResultItem({ result, onClick }: { result: SearchResult; onClick: () => void }) {
  if ("file" in result) {
    const fileName = result.file.split(/[\\/]/).pop() ?? result.file;
    const dir = result.file.split(/[\\/]/).slice(0, -1).join("/");
    return (
      <div
        onClick={onClick}
        className="cursor-pointer px-2 py-1 hover:bg-bg-hover"
      >
        <div className="flex items-center gap-1.5">
          <Hash size={11} className="shrink-0 text-text-muted" />
          <span className="truncate text-xs text-text-primary">{result.text}</span>
        </div>
        <div className="ml-4 truncate text-[11px] text-text-muted">
          {fileName}:{result.line} {dir && `· ${dir}`}
        </div>
      </div>
    );
  }
  return (
    <div
      onClick={onClick}
      className="cursor-pointer px-2 py-1 hover:bg-bg-hover"
    >
      <div className="flex items-center gap-1.5">
        <FileText size={11} className="shrink-0 text-text-muted" />
        <span className="truncate text-xs text-text-primary">{result.name}</span>
      </div>
      <div className="ml-4 truncate text-[11px] text-text-muted">
        {result.path.split(/[\\/]/).slice(0, -1).join("/")}
      </div>
    </div>
  );
}

function extToLang(ext: string): string {
  switch (ext) {
    case "rs": return "rust";
    case "ts": case "tsx": return "typescript";
    case "js": case "jsx": return "javascript";
    case "json": return "json";
    case "py": return "python";
    case "go": return "go";
    case "md": return "markdown";
    default: return "plaintext";
  }
}
