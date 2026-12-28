// ContextSelector — Composer 上下文选择器 (P2-008)
//
// 支持 @file、@folder、@symbol、Git Diff、终端输出、图片、Session Item

import { useState, useCallback, useRef, useEffect } from "react";
import { AtSign, X, FileText, Folder, GitBranch, Terminal as TerminalIcon, Code } from "lucide-react";
import { useAppStore, type ContextAttachment } from "../store/app";
import { searchFiles, extractSymbols, type FileSearchResult, type Symbol as SymbolType } from "../lib/ipc";
import { useLocale } from "../lib/i18n";

type MentionType = "file" | "folder" | "symbol" | "gitdiff" | "terminal";

export function ContextSelector() {
  const { t } = useLocale();
  const attachments = useAppStore((s) => s.contextAttachments);
  const addAttachment = useAppStore((s) => s.addAttachment);
  const removeAttachment = useAppStore((s) => s.removeAttachment);
  const workspacePath = useAppStore((s) => s.workspacePath);

  const [showPicker, setShowPicker] = useState(false);
  const [pickerQuery, setPickerQuery] = useState("");
  const [mentionType, setMentionType] = useState<MentionType | null>(null);
  const [fileResults, setFileResults] = useState<FileSearchResult[]>([]);
  const [symbolResults, setSymbolResults] = useState<SymbolType[]>([]);
  const [loading, setLoading] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  // 处理 @ 触发
  const handleMention = useCallback((type: MentionType) => {
    setMentionType(type);
    setShowPicker(true);
    setPickerQuery("");
  }, []);

  // 搜索文件/符号
  useEffect(() => {
    if (!showPicker || !mentionType || !workspacePath) return;
    if (pickerQuery.length < 1) {
      setFileResults([]);
      setSymbolResults([]);
      return;
    }

    setLoading(true);
    const timer = setTimeout(async () => {
      try {
        if (mentionType === "file" || mentionType === "folder") {
          const results = await searchFiles(workspacePath, pickerQuery, 20);
          setFileResults(results.filter((r) => mentionType === "folder" ? r.is_dir : !r.is_dir));
        } else if (mentionType === "symbol") {
          // 先找文件，再提取符号（简化）
          const files = await searchFiles(workspacePath, pickerQuery, 5);
          const allSymbols: SymbolType[] = [];
          for (const f of files.slice(0, 3)) {
            try {
              const syms = await extractSymbols(f.path);
              allSymbols.push(...syms.filter((s) => s.name.toLowerCase().includes(pickerQuery.toLowerCase())));
            } catch {
              // ignore
            }
          }
          setSymbolResults(allSymbols);
        }
      } catch {
        // ignore
      }
      setLoading(false);
    }, 200);

    return () => clearTimeout(timer);
  }, [showPicker, mentionType, pickerQuery, workspacePath]);

  const handlePick = useCallback(
    (item: FileSearchResult | SymbolType) => {
      if (mentionType === "file" && "path" in item) {
        const att: ContextAttachment = {
          id: `file-${item.path}`,
          type: "file",
          label: item.name ?? item.path,
          path: item.path,
        };
        addAttachment(att);
      } else if (mentionType === "folder" && "path" in item) {
        const att: ContextAttachment = {
          id: `folder-${item.path}`,
          type: "folder",
          label: item.name ?? item.path,
          path: item.path,
        };
        addAttachment(att);
      } else if (mentionType === "symbol" && "kind" in item) {
        const sym = item as SymbolType;
        const att: ContextAttachment = {
          id: `symbol-${sym.path}-${sym.line}`,
          type: "symbol",
          label: `${sym.name} (${sym.kind})`,
          path: sym.path,
          lineRange: [sym.line, sym.line],
        };
        addAttachment(att);
      } else if (mentionType === "gitdiff") {
        const att: ContextAttachment = {
          id: `gitdiff-${Date.now()}`,
          type: "gitdiff",
          label: "Git Diff",
        };
        addAttachment(att);
      } else if (mentionType === "terminal") {
        const att: ContextAttachment = {
          id: `terminal-${Date.now()}`,
          type: "terminal",
          label: "Terminal Output",
        };
        addAttachment(att);
      }
      setShowPicker(false);
      setMentionType(null);
      setPickerQuery("");
    },
    [mentionType, addAttachment],
  );

  return (
    <div className="flex flex-wrap items-center gap-1">
      {/* 已添加的附件 */}
      {attachments.map((att) => (
        <AttachmentChip key={att.id} attachment={att} onRemove={() => removeAttachment(att.id)} />
      ))}

      {/* @ 触发按钮 */}
      <div className="flex items-center gap-0.5">
        <button
          onClick={() => handleMention("file")}
          className="flex items-center gap-0.5 rounded px-1 py-0.5 text-xs text-text-muted hover:bg-bg-hover hover:text-text-primary"
          title={t("addFileContext")}
        >
          <AtSign size={10} /> {t("files")}
        </button>
        <button
          onClick={() => handleMention("folder")}
          className="flex items-center gap-0.5 rounded px-1 py-0.5 text-xs text-text-muted hover:bg-bg-hover hover:text-text-primary"
          title={t("addFolderContext")}
        >
          <AtSign size={10} /> {t("openFolder")}
        </button>
        <button
          onClick={() => handleMention("symbol")}
          className="flex items-center gap-0.5 rounded px-1 py-0.5 text-xs text-text-muted hover:bg-bg-hover hover:text-text-primary"
          title={t("addSymbolContext")}
        >
          <AtSign size={10} /> {t("symbols")}
        </button>
        <button
          onClick={() => handleMention("gitdiff")}
          className="flex items-center gap-0.5 rounded px-1 py-0.5 text-xs text-text-muted hover:bg-bg-hover hover:text-text-primary"
          title={t("addGitDiff")}
        >
          <GitBranch size={10} /> {t("diff")}
        </button>
        <button
          onClick={() => handleMention("terminal")}
          className="flex items-center gap-0.5 rounded px-1 py-0.5 text-xs text-text-muted hover:bg-bg-hover hover:text-text-primary"
          title={t("addTerminalOutput")}
        >
          <TerminalIcon size={10} /> {t("terminal")}
        </button>
      </div>

      {/* 选择器弹出层 */}
      {showPicker && (
        <div className="fixed inset-0 z-40 flex items-start justify-center pt-[20vh]" onClick={() => setShowPicker(false)}>
          <div className="absolute inset-0 bg-black/30" />
          <div
            className="relative z-10 w-full max-w-md rounded-lg border border-border bg-bg-secondary shadow-xl"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="border-b border-border p-2">
              <input
                ref={inputRef}
                value={pickerQuery}
                onChange={(e) => setPickerQuery(e.target.value)}
                placeholder={`${t("search")} ${mentionType}…`}
                className="w-full bg-transparent text-sm focus:outline-none"
                autoFocus
              />
            </div>
            <div className="max-h-[300px] overflow-y-auto p-1">
              {loading && <div className="p-2 text-xs text-text-muted">{t("searchingShort")}</div>}
              {!loading && mentionType === "file" && fileResults.map((f) => (
                <div
                  key={f.path}
                  onClick={() => handlePick(f)}
                  className="flex cursor-pointer items-center gap-2 rounded px-2 py-1 hover:bg-bg-hover"
                >
                  <FileText size={12} className="text-text-muted" />
                  <span className="flex-1 truncate text-xs">{f.name}</span>
                </div>
              ))}
              {!loading && mentionType === "folder" && fileResults.map((f) => (
                <div
                  key={f.path}
                  onClick={() => handlePick(f)}
                  className="flex cursor-pointer items-center gap-2 rounded px-2 py-1 hover:bg-bg-hover"
                >
                  <Folder size={12} className="text-primary" />
                  <span className="flex-1 truncate text-xs">{f.name}</span>
                </div>
              ))}
              {!loading && mentionType === "symbol" && symbolResults.map((s, i) => (
                <div
                  key={i}
                  onClick={() => handlePick(s)}
                  className="flex cursor-pointer items-center gap-2 rounded px-2 py-1 hover:bg-bg-hover"
                >
                  <Code size={12} className="text-primary" />
                  <span className="flex-1 truncate text-xs">{s.name}</span>
                  <span className="text-[11px] text-text-muted">{s.kind}</span>
                </div>
              ))}
              {!loading && (mentionType === "gitdiff" || mentionType === "terminal") && (
                <div
                  onClick={() => handlePick({} as FileSearchResult)}
                  className="flex cursor-pointer items-center gap-2 rounded px-2 py-2 hover:bg-bg-hover"
                >
                  {mentionType === "gitdiff" ? <GitBranch size={12} /> : <TerminalIcon size={12} />}
                  <span className="text-xs">{mentionType === "gitdiff" ? t("addGitDiff") : t("addTerminalOutput")}</span>
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

function AttachmentChip({
  attachment,
  onRemove,
}: {
  attachment: ContextAttachment;
  onRemove: () => void;
}) {
  const Icon = attachment.type === "folder" ? Folder : FileText;
  return (
    <span className="flex items-center gap-1 rounded border border-border bg-bg-tertiary px-1.5 py-0.5 text-[11px]">
      <Icon size={10} className="text-primary" />
      <span className="max-w-[120px] truncate">{attachment.label}</span>
      <button onClick={onRemove} className="text-text-muted hover:text-text-primary">
        <X size={9} />
      </button>
    </span>
  );
}
