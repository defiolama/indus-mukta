// BottomPanel — 底部面板
//
// 标签: Terminal / Problems / Output / Event Log

import { useAppStore } from "../store/app";
import { LazyTerminalView } from "./LazyTerminalView";
import { cn } from "../lib/utils";
import { Terminal, Plus } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useLocale } from "../lib/i18n";
import { isTauriRuntime } from "../lib/ipc";
import { homeDir } from "@tauri-apps/api/path";

export function BottomPanel() {
  const { t } = useLocale();
  const { setActiveBottomTab, bottomDockExpanded, bottomDockHeight, setBottomDockHeight, workspacePath } = useAppStore();
  const [dragging, setDragging] = useState(false);
  // 无工作区时终端默认在用户主目录启动（后端 resolve_cwd 的回退），页签标题
  // 必须显示同一目录，不能再出现 "C:\Program Files" 之类的占位符。
  const [homePath, setHomePath] = useState<string | null>(null);
  const draggingRef = useRef(false);
  const pendingHeightRef = useRef(bottomDockHeight);
  const frameRef = useRef<number | null>(null);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    homeDir()
      .then((dir) => {
        if (!cancelled) setHomePath(dir.replace(/[\\/]+$/, ""));
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, []);

  // 拖拽期间 rAF 合并 pointermove，仅更新 CSS 变量；释放时提交状态。
  const previewHeight = useCallback((height: number) => {
    pendingHeightRef.current = Math.min(Math.max(120, Math.round(height)), Math.max(120, Math.round(window.innerHeight * 0.5)));
    if (frameRef.current !== null) return;
    frameRef.current = requestAnimationFrame(() => {
      frameRef.current = null;
      const next = pendingHeightRef.current;
      const shell = document.querySelector<HTMLElement>(".bottom-dock-shell");
      if (shell) shell.style.height = `${next}px`;
      document.querySelector<HTMLElement>(".workspace")?.style.setProperty("--bottom-dock-height", `${next}px`);
    });
  }, []);

  const onPointerDown = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    document.body.classList.add("is-resizing");
    draggingRef.current = true;
    pendingHeightRef.current = useAppStore.getState().bottomDockHeight;
    setDragging(true);
  }, []);

  const onPointerMove = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    if (draggingRef.current) previewHeight(window.innerHeight - event.clientY);
  }, [previewHeight]);

  const onPointerUp = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    setDragging(false);
    document.body.classList.remove("is-resizing");
    if (frameRef.current !== null) {
      cancelAnimationFrame(frameRef.current);
      frameRef.current = null;
    }
    setBottomDockHeight(pendingHeightRef.current);
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
  }, [setBottomDockHeight]);

  const onKeyDown = useCallback((event: React.KeyboardEvent<HTMLDivElement>) => {
    const current = useAppStore.getState().bottomDockHeight;
    const step = event.shiftKey ? 40 : 16;
    let next: number | null = null;
    if (event.key === "ArrowUp") next = current + step;
    if (event.key === "ArrowDown") next = current - step;
    if (event.key === "Home") next = Math.max(120, Math.round(window.innerHeight * 0.5));
    if (event.key === "End") next = 120;
    if (next === null) return;
    event.preventDefault();
    setBottomDockHeight(next);
  }, [setBottomDockHeight]);

  return (
    <div className={cn("bottom-dock flex h-full flex-col", !bottomDockExpanded && "is-collapsed")}>
      {bottomDockExpanded && <div
        className={cn("bottom-dock-resizer", dragging && "dragging")}
        role="separator"
        aria-orientation="horizontal"
        aria-label={t("resizeBottomDock")}
        aria-valuemin={120}
        aria-valuemax={Math.max(120, Math.round(window.innerHeight * 0.5))}
        aria-valuenow={bottomDockHeight}
        tabIndex={0}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onKeyDown={onKeyDown}
        onDoubleClick={() => setBottomDockHeight(220)}
      />}
      {bottomDockExpanded && <>
      {/* Terminal 工作台标签栏 */}
      <div className="bottom-dock-head">
        <div className="bottom-dock-tab-strip">
          <button className="bottom-dock-terminal-tab active" type="button" onClick={() => setActiveBottomTab("terminal")}>
            <Terminal size={13} />
            <span>{workspacePath ?? homePath ?? t("terminal")}</span>
          </button>
          <button className="bottom-dock-new-tab" type="button" title={t("terminal")} aria-label={t("terminal")} onClick={() => setActiveBottomTab("terminal")}>
            <Plus size={14} />
          </button>
        </div>
      </div>

      {/* 内容 */}
      <div className="bottom-dock-content min-h-0 flex-1 overflow-hidden">
        <LazyTerminalView />
      </div>
      </>}
    </div>
  );
}
