// CommandPalette — 全局命令面板
//
// Ctrl+P / Ctrl+Shift+P 打开。搜索命令、Agent，以及会话 title/preview（不是全文消息）。

import { useState, useEffect, useCallback, useRef } from "react";
import { Search, X } from "lucide-react";
import { useAppStore } from "../store/app";
import { compactContext, listSessions, listAgents } from "../lib/ipc";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";

interface PaletteItem {
  id: string;
  label: string;
  description: string;
  category: string;
  /** title + preview for sessions; omitted for commands/agents */
  searchText?: string;
  action: () => void;
}

export function CommandPalette() {
  const open = useAppStore((s) => s.commandPaletteOpen);
  const setOpen = useAppStore((s) => s.setCommandPaletteOpen);
  const { setPage, setActiveSession, notify } = useAppStore();
  const { t } = useLocale();
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [items, setItems] = useState<PaletteItem[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);

  const close = useCallback(() => {
    setOpen(false);
    setQuery("");
    setSelectedIndex(0);
  }, [setOpen]);

  const runCompact = useCallback(async () => {
    const sessionId = useAppStore.getState().activeSessionId;
    if (!sessionId) {
      notify("error", t("noActiveSession"));
      close();
      return;
    }
    try {
      const sessions = await listSessions(200, 0);
      const threadId = sessions.find((s) => s.id === sessionId)?.root_thread_id;
      if (!threadId) {
        notify("error", t("noActiveSession"));
        close();
        return;
      }
      // 成功不再 toast：压缩结果由会话 Composer 上下文条的「(已压缩)」标记呈现
      await compactContext(sessionId, threadId);
    } catch {
      notify("error", t("failed"));
    }
    close();
  }, [close, notify, t]);

  // 全局快捷键
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && (e.key === "p" || e.key === "P")) {
        e.preventDefault();
        setOpen(true);
      } else if (e.key === "Escape") {
        close();
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [setOpen, close]);

  // 聚焦输入框
  useEffect(() => {
    if (open) {
      setTimeout(() => inputRef.current?.focus(), 0);
    }
  }, [open]);

  // 构建命令列表
  useEffect(() => {
    if (!open) return;

    const commands: PaletteItem[] = [
      { id: "cmd-new-session", label: t("newSession"), description: t("startConversation"), category: t("command"), action: () => { setPage("session"); close(); } },
      { id: "cmd-models", label: t("openModelLibrary"), description: t("modelAndAgent"), category: t("command"), action: () => { setPage("models"); close(); } },
      { id: "cmd-skills", label: t("skills"), description: t("skills"), category: t("command"), action: () => { setPage("skills"); close(); } },
      { id: "cmd-integrations", label: t("integrations"), description: t("integrations"), category: t("command"), action: () => { setPage("integrations"); close(); } },
      { id: "cmd-settings", label: t("settings"), description: t("appearanceDescription"), category: t("command"), action: () => { setPage("settings"); close(); } },
      { id: "cmd-editor", label: t("editor"), description: t("openWorkspaceHint"), category: t("command"), action: () => { setPage("editor"); close(); } },
      { id: "cmd-git", label: t("gitStatus"), description: t("gitStatus"), category: t("command"), action: () => { setPage("git"); close(); } },
      { id: "cmd-mcp", label: "MCP", description: t("modelAndAgent"), category: t("command"), action: () => { setPage("mcp"); close(); } },
      { id: "cmd-search", label: t("searchFiles"), description: t("searchHint"), category: t("command"), action: () => { setPage("search"); close(); } },
      { id: "cmd-compact", label: t("compacted"), description: t("context"), category: t("command"), action: () => { void runCompact(); } },
    ];

    setItems(commands);

    // 会话搜 title/preview，不扫消息全文
    Promise.all([
      listSessions(200, 0).catch(() => []),
      listAgents().catch(() => []),
    ]).then(([sessions, agents]) => {
      const sessionItems: PaletteItem[] = sessions.map((s) => ({
        id: `session-${s.id}`,
        label: s.title,
        description: s.preview?.trim() || t("sessionCategory"),
        category: t("sessionCategory"),
        searchText: `${s.title} ${s.preview ?? ""}`,
        action: () => { setActiveSession(s.id); close(); },
      }));
      const agentItems: PaletteItem[] = agents.map((a) => ({
        id: `agent-${a.id}`,
        label: a.name,
        description: `${t("agentCategory")} · ${a.role}`,
        category: t("agentCategory"),
        action: () => { setPage("models"); close(); },
      }));
      setItems([...commands, ...sessionItems, ...agentItems]);
    });
  }, [open, close, setPage, setActiveSession, runCompact, t]);

  // 过滤：命令/Agent 用 label+description；会话用 title/preview（searchText）
  const filtered = query.trim()
    ? items.filter((i) => {
        const q = query.toLowerCase();
        const haystack = (i.searchText ?? `${i.label} ${i.description}`).toLowerCase();
        return haystack.includes(q);
      })
    : items;

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedIndex((i) => Math.min(i + 1, filtered.length - 1));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedIndex((i) => Math.max(i - 1, 0));
      } else if (e.key === "Enter") {
        e.preventDefault();
        filtered[selectedIndex]?.action();
      }
    },
    [filtered, selectedIndex],
  );

  if (!open) return null;

  return (
    <div className="palette-backdrop" onClick={close}>
      <div className="palette-card" onClick={(e) => e.stopPropagation()}>
        {/* 搜索栏：搜命令与会话 title/preview，不是消息全文 */}
        <div className="palette-input-row">
          <Search size={15} />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setSelectedIndex(0);
            }}
            onKeyDown={handleKeyDown}
            placeholder={t("searchSessions")}
          />
          <button
            onClick={close}
            className="icon-button"
            aria-label={t("close")}
          >
            <X size={14} />
          </button>
        </div>

        {/* 结果列表 */}
        <div className="palette-list">
          {filtered.length === 0 && (
            <div className="palette-empty">{t("noResults")}</div>
          )}
          {filtered.map((item, i) => (
            <button
              key={item.id}
              onClick={() => item.action()}
              onMouseEnter={() => setSelectedIndex(i)}
              className={cn("palette-item", i === selectedIndex && "selected")}
            >
              <div>
                <strong>{item.label}</strong>
                <small>{item.description}</small>
              </div>
              <span className="palette-category">{item.category}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
