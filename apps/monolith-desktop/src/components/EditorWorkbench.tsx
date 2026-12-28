// EditorWorkbench — Monaco 编辑器工作区 (P2-002~003)
//
// 多 Tab 管理 + Monaco Editor + Diff Editor
// 本组件只能通过 LazyEditorWorkbench 懒加载引用（Monaco 全量依赖在懒 chunk 中）。

import "../lib/monaco-setup";
import * as monaco from "monaco-editor";
import { useRef, useCallback, useMemo, memo } from "react";
import Editor, { DiffEditor, type OnMount } from "@monaco-editor/react";
import { X, Circle, Image as ImageIcon, FileWarning, FolderOpen, FilePlus2, Save, PanelRightOpen, TerminalSquare } from "lucide-react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useAppStore, type EditorTab } from "../store/app";
import { readFileContent, writeFileContent, gitShowFile } from "../lib/ipc";
import { cn } from "../lib/utils";
import { useState, useEffect } from "react";
import { useLocale } from "../lib/i18n";

// ── Monaco 主题跟随应用主题 ─────────────────────────────
// 亮色基于 "vs"、暗色基于 "vs-dark"，editor.background/foreground 取应用画布的
// --surface/--foreground（index.css :root 与 .dark 的实际值），消除亮色模式下
// 硬编码 vs-dark 造成的黑块。CSS 变量非 hex（异常场景）时退回内置画布色。
const MONACO_SURFACE_FALLBACK = {
  light: { background: "#ffffff", foreground: "#111113" },
  dark: { background: "#121215", foreground: "#ededee" },
} as const;

function defineMonolithMonacoTheme(isDark: boolean): string {
  const name = isDark ? "monolith-dark" : "monolith-light";
  const fallback = isDark ? MONACO_SURFACE_FALLBACK.dark : MONACO_SURFACE_FALLBACK.light;
  const styles = getComputedStyle(document.documentElement);
  const pick = (variable: string, defaultValue: string): string => {
    const value = styles.getPropertyValue(variable).trim();
    return /^#(?:[0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(value) ? value : defaultValue;
  };
  monaco.editor.defineTheme(name, {
    base: isDark ? "vs-dark" : "vs",
    inherit: true,
    rules: [],
    colors: {
      "editor.background": pick("--surface", fallback.background),
      "editor.foreground": pick("--foreground", fallback.foreground),
    },
  });
  return name;
}

/** 当前应有的 Monaco 主题名：store 的 applyTheme 先切 .dark 再触发重渲，
 *  这里读取的即切换后的表面色；defineTheme 同名重定义会即时应用到已挂载实例。 */
function useMonacoAppTheme(): string {
  const theme = useAppStore((s) => s.theme);
  const isDark = theme === "dark" || (theme === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  return useMemo(() => defineMonolithMonacoTheme(isDark), [isDark]);
}

export function EditorWorkbench() {
  const { t } = useLocale();
  const {
    editorTabs,
    activeTabId,
    setActiveTab,
    closeTab,
    updateTabContent,
    markTabClean,
    openTab,
    setWorkspacePath,
    notify,
    inspectorCollapsed,
    toggleInspector,
    setInspectorTab,
    diffReviewOpen,
    diffReviewFilePath,
  } = useAppStore();

  const activeTab = editorTabs.find((t) => t.id === activeTabId);
  const [cursor, setCursor] = useState({ line: activeTab?.cursor?.line ?? 1, column: activeTab?.cursor?.column ?? 1 });
  const [saveState, setSaveState] = useState<"saved" | "saving" | "error">("saved");

  useEffect(() => {
    setCursor({ line: activeTab?.cursor?.line ?? 1, column: activeTab?.cursor?.column ?? 1 });
    setSaveState(activeTab?.isDirty ? "saved" : "saved");
  }, [activeTab?.cursor?.column, activeTab?.cursor?.line, activeTab?.id, activeTab?.isDirty]);

  const saveActive = useCallback(async () => {
    if (!activeTab) return;
    setSaveState("saving");
    try {
      await writeFileContent(activeTab.path, activeTab.content);
      markTabClean(activeTab.id);
      setSaveState("saved");
    } catch (cause) {
      setSaveState("error");
      notify("error", cause instanceof Error ? cause.message : String(cause));
    }
  }, [activeTab, markTabClean, notify]);

  const openWorkspace = useCallback(async () => {
    try {
      const selected = await openDialog({ directory: true, multiple: false });
      if (typeof selected === "string") setWorkspacePath(selected);
    } catch (cause) {
      notify("error", cause instanceof Error ? cause.message : String(cause));
    }
  }, [notify, setWorkspacePath]);

  const createFile = useCallback(() => {
    const path = `Untitled-${Date.now()}.txt`;
    openTab({ id: path, path, name: path, isDirty: false, content: "", originalContent: "", language: "plaintext" });
  }, [openTab]);

  if (editorTabs.length === 0) {
    return (
      <div className="editor-empty-state">
        <div className="editor-empty-icon"><FileWarning size={24} /></div>
        <h1>{t("editorEmptyTitle")}</h1>
        <p>{t("editorEmptyDescription")}</p>
        <div className="editor-empty-actions">
          <button type="button" className="feature-button is-primary" onClick={() => void openWorkspace()}><FolderOpen size={14} /> {t("openWorkspace")}</button>
          <button type="button" className="feature-button is-secondary" onClick={createFile}><FilePlus2 size={14} /> {t("newFile")}</button>
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col">
      <div className="editor-context-bar"><nav className="editor-breadcrumb" aria-label={t("breadcrumb")}><span>{t("workspace")}</span>{(activeTab?.path ?? "Untitled").split(/[\\/]/).map((part, index, parts) => <span key={`${part}-${index}`}><span aria-hidden="true">›</span><strong>{index === parts.length - 1 ? part : part}</strong></span>)}</nav><span className={cn("editor-save-state", activeTab?.isDirty && "is-dirty", saveState === "error" && "is-error")}>{saveState === "saving" ? t("saving") : saveState === "error" ? t("failed") : activeTab?.isDirty ? t("unsaved") : t("savedChanges")}</span><button type="button" className="feature-icon-button" aria-label={t("saveFile")} title={t("saveFile")} onClick={() => void saveActive()} disabled={!activeTab || saveState === "saving"}><Save size={14} /></button><button type="button" className={cn("feature-icon-button", !inspectorCollapsed && "is-active")} aria-label={t("toggleInspector")} title={t("toggleInspector")} onClick={() => { if (inspectorCollapsed) setInspectorTab("context"); else toggleInspector(); }}><PanelRightOpen size={14} /></button><button type="button" className="feature-icon-button" aria-label={t("openTerminal")} title={t("openTerminal")} onClick={() => { setInspectorTab("tasks"); }}><TerminalSquare size={14} /></button></div>
      {/* Tab Bar */}
      <div className="flex shrink-0 overflow-x-auto border-b border-border bg-bg-primary">
        {editorTabs.map((tab) => (
          <TabBar
            key={tab.id}
            tab={tab}
            active={tab.id === activeTabId}
            onClick={() => setActiveTab(tab.id)}
            onClose={() => closeTab(tab.id)}
          />
        ))}
      </div>

      {/* Editor or Diff */}
      <div className="flex-1 overflow-hidden">
        {diffReviewOpen && diffReviewFilePath ? (
          <DiffView filePath={diffReviewFilePath} />
        ) : activeTab ? isImagePath(activeTab.path) ? (
          <ImagePreview tab={activeTab} />
        ) : (
          <CodeEditor tab={activeTab} onChange={(c) => updateTabContent(activeTab.id, c)} onCursorChange={(line, column) => setCursor({ line, column })} onSave={saveActive} />
        ) : null}
      </div>
      {activeTab && <div className="editor-status-bar"><span>{activeTab.language}</span><span>Ln {cursor.line}, Col {cursor.column}</span><span>UTF-8</span><span>LF</span><span>Spaces: 2</span></div>}
    </div>
  );
}

function isImagePath(path: string): boolean {
  return /\.(png|jpe?g|gif|webp|svg|bmp|ico|avif)$/i.test(path);
}

function ImagePreview({ tab }: { tab: EditorTab }) {
  const [src, setSrc] = useState("");
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
    if (tab.content.startsWith("data:image/") || tab.content.startsWith("blob:")) {
      setSrc(tab.content);
      return;
    }
    try {
      setSrc(convertFileSrc(tab.path));
    } catch {
      setSrc(tab.path);
    }
  }, [tab.content, tab.path]);

  return (
    <div className="image-preview-workbench">
      <div className="image-preview-toolbar">
        <div className="image-preview-title"><ImageIcon size={15} /><strong>{tab.name}</strong></div>
        <span>{tab.path}</span>
      </div>
      <div className="image-preview-canvas">
        {failed || !src ? (
          <div className="image-preview-empty"><FileWarning size={26} /><strong>Preview unavailable</strong><span>{tab.path}</span></div>
        ) : (
          <img src={src} alt={tab.name} onError={() => setFailed(true)} />
        )}
      </div>
      <div className="image-preview-status"><span>Image preview</span><span>{tab.isDirty ? "Unsaved" : "Read only"}</span></div>
    </div>
  );
}

const TabBar = memo(function TabBar({
  tab,
  active,
  onClick,
  onClose,
}: {
  tab: EditorTab;
  active: boolean;
  onClick: () => void;
  onClose: () => void;
}) {
  return (
    <div
      onClick={onClick}
      className={cn(
        "group flex cursor-pointer items-center gap-1.5 border-r border-border px-3 py-1.5 text-xs",
        active ? "bg-bg-secondary text-text-primary" : "bg-bg-primary text-text-muted hover:bg-bg-hover",
      )}
    >
      <span className="truncate max-w-[140px]">{tab.name}</span>
      {tab.isDirty && <Circle size={6} className="fill-primary text-primary" />}
      <button
        onClick={(e) => {
          e.stopPropagation();
          onClose();
        }}
        className="rounded p-0.5 opacity-0 hover:bg-bg-hover group-hover:opacity-100"
      >
        <X size={12} />
      </button>
    </div>
  );
});

const CodeEditor = memo(function CodeEditor({
  tab,
  onChange,
  onCursorChange,
  onSave,
}: {
  tab: EditorTab;
  onChange: (content: string) => void;
  onCursorChange: (line: number, column: number) => void;
  onSave: () => void;
}) {
  const editorRef = useRef<Parameters<OnMount>[0] | null>(null);
  const [, setSelection] = useState<string>("");
  const monacoTheme = useMonacoAppTheme();

  const handleMount = useCallback((editor: Parameters<OnMount>[0]) => {
    editorRef.current = editor;
    if (tab.cursor) {
      editor.setPosition({ lineNumber: tab.cursor.line, column: tab.cursor.column });
      editor.revealLineInCenter(tab.cursor.line);
      editor.focus();
    }
    editor.onDidChangeCursorSelection((e) => {
      onCursorChange(e.selection.positionLineNumber, e.selection.positionColumn);
      const sel = e.selection;
      if (sel.startLineNumber !== sel.endLineNumber || sel.startColumn !== sel.endColumn) {
        const model = editor.getModel();
        if (model) {
          setSelection(model.getValueInRange(sel));
        }
      } else {
        setSelection("");
      }
    });
  }, [onCursorChange, tab.cursor?.column, tab.cursor?.line]);

  useEffect(() => {
    const editor = editorRef.current;
    if (!editor || !tab.cursor) return;
    editor.setPosition({ lineNumber: tab.cursor.line, column: tab.cursor.column });
    editor.revealLineInCenter(tab.cursor.line);
  }, [tab.cursor?.column, tab.cursor?.line]);

  // Ctrl+S to save
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "s") {
        e.preventDefault();
        onSave();
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [onSave]);

  return (
    <Editor
      height="100%"
      language={tab.language}
      value={tab.content}
      onMount={handleMount}
      onChange={(v) => onChange(v ?? "")}
      theme={monacoTheme}
      options={{
        fontSize: 13,
        fontFamily: "JetBrains Mono, Menlo, monospace",
        lineHeight: 20,
        minimap: { enabled: false },
        scrollBeyondLastLine: false,
        renderWhitespace: "selection",
        tabSize: 2,
        automaticLayout: true,
      }}
    />
  );
});

// Diff View — P2-003/004
function DiffView({ filePath }: { filePath: string }) {
  const { t } = useLocale();
  const monacoTheme = useMonacoAppTheme();
  const [original, setOriginal] = useState("");
  const [modified, setModified] = useState("");
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    setLoading(true);
    void (async () => {
      try {
        const content = await readFileContent(filePath);
        setModified(content);
        try {
          setOriginal(await gitShowFile(filePath, filePath, "HEAD"));
        } catch {
          // New/untracked files have no HEAD version; keep an empty original side.
          setOriginal("");
        }
      } catch {
        setModified("");
        setOriginal("");
      }
      setLoading(false);
    })();
  }, [filePath]);

  if (loading) {
    return <div className="p-4 text-sm text-text-muted">{t("loadingDiff")}</div>;
  }

  return (
    <DiffEditor
      height="100%"
      original={original}
      modified={modified}
      language="plaintext"
      theme={monacoTheme}
      options={{
        readOnly: true,
        renderSideBySide: true,
        fontSize: 13,
        fontFamily: "JetBrains Mono, Menlo, monospace",
      }}
    />
  );
}
