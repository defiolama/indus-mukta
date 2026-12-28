// SidebarResizer — 侧栏与工作区共用边界上的拖拽条
// 拖拽期间直接预览 DOM 宽度，结束时再提交全局状态，避免整棵应用树逐帧重渲染。

import { useState, useCallback, useRef } from "react";
import {
  clampSidebarWidth,
  SIDEBAR_MAX_WIDTH,
  SIDEBAR_MIN_WIDTH,
  useAppStore,
} from "../store/app";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";

export function SidebarResizer() {
  const { t } = useLocale();
  const setSidebarWidth = useAppStore((s) => s.setSidebarWidth);
  const sidebarWidth = useAppStore((s) => s.sidebarWidth);
  const [dragging, setDragging] = useState(false);
  const draggingRef = useRef(false);
  const pendingWidthRef = useRef(sidebarWidth);
  const frameRef = useRef<number | null>(null);

  const previewWidth = useCallback((width: number) => {
    pendingWidthRef.current = clampSidebarWidth(width);
    if (frameRef.current !== null) return;
    frameRef.current = requestAnimationFrame(() => {
      frameRef.current = null;
      const next = pendingWidthRef.current;
      const shell = document.querySelector<HTMLElement>(".sidebar-shell");
      const sidebar = shell?.querySelector<HTMLElement>(".sidebar");
      if (shell) shell.style.width = `${next}px`;
      sidebar?.style.setProperty("--sidebar-width", `${next}px`);
    });
  }, []);

  const finishDrag = useCallback((target: HTMLDivElement, pointerId: number) => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    setDragging(false);
    if (frameRef.current !== null) {
      cancelAnimationFrame(frameRef.current);
      frameRef.current = null;
    }
    previewWidth(pendingWidthRef.current);
    setSidebarWidth(pendingWidthRef.current);
    // 拖拽结束后恢复折叠/展开的 width 过渡（提交宽度与 DOM 一致，不会触发动画）
    document.querySelector<HTMLElement>(".sidebar-shell")?.style.removeProperty("transition");
    if (target.hasPointerCapture(pointerId)) target.releasePointerCapture(pointerId);
  }, [previewWidth, setSidebarWidth]);

  const onPointerDown = useCallback(
    (e: React.PointerEvent<HTMLDivElement>) => {
      e.preventDefault();
      draggingRef.current = true;
      pendingWidthRef.current = useAppStore.getState().sidebarWidth;
      setDragging(true);
      // 拖拽期间逐帧直写宽度，临时禁用 CSS width 过渡避免跟手延迟
      const shell = document.querySelector<HTMLElement>(".sidebar-shell");
      if (shell) shell.style.transition = "none";
      e.currentTarget.setPointerCapture(e.pointerId);
    },
    [],
  );

  const onPointerMove = useCallback(
    (e: React.PointerEvent<HTMLDivElement>) => {
      if (!draggingRef.current) return;
      previewWidth(e.clientX);
    },
    [previewWidth],
  );

  const onPointerUp = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    finishDrag(e.currentTarget, e.pointerId);
  }, [finishDrag]);

  const onPointerCancel = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    finishDrag(e.currentTarget, e.pointerId);
  }, [finishDrag]);

  const onKeyDown = useCallback((event: React.KeyboardEvent<HTMLDivElement>) => {
    const current = useAppStore.getState().sidebarWidth;
    const step = event.shiftKey ? 40 : 16;
    let next: number | null = null;
    if (event.key === "ArrowLeft") next = current - step;
    if (event.key === "ArrowRight") next = current + step;
    if (event.key === "Home") next = SIDEBAR_MIN_WIDTH;
    if (event.key === "End") next = SIDEBAR_MAX_WIDTH;
    if (next === null) return;
    event.preventDefault();
    setSidebarWidth(next);
  }, [setSidebarWidth]);

  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={t("resizeSidebar")}
      aria-valuemin={SIDEBAR_MIN_WIDTH}
      aria-valuemax={SIDEBAR_MAX_WIDTH}
      aria-valuenow={sidebarWidth}
      tabIndex={0}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerCancel}
      onKeyDown={onKeyDown}
      className={cn(
        "sidebar-resizer group relative z-20 w-2 shrink-0 cursor-col-resize touch-none select-none",
        dragging && "dragging",
      )}
    >
      {/* 视觉手柄：hover / 拖拽时亮起 */}
      <div
        className={cn(
          "absolute inset-y-0 left-1/2 w-px -translate-x-1/2 bg-transparent transition-colors",
          "group-hover:bg-primary/40",
          dragging && "bg-primary",
        )}
      />
    </div>
  );
}
