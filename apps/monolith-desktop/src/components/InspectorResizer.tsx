// 拖拽期间用 rAF 合并 pointermove，只更新 CSS 变量；释放时才提交全局状态，
// 主工作区通过共享布局树实时跟随，不逐像素触发 React 重渲染。

import { useCallback, useRef, useState } from "react";
import {
  INSPECTOR_DEFAULT_WIDTH,
  INSPECTOR_MAX_WIDTH,
  INSPECTOR_MIN_WIDTH,
  clampInspectorWidth,
  useAppStore,
} from "../store/app";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";

export function InspectorResizer() {
  const { t } = useLocale();
  const setInspectorWidth = useAppStore((state) => state.setInspectorWidth);
  const inspectorWidth = useAppStore((state) => state.inspectorWidth);
  const setBodyResizing = (resizing: boolean) => document.body.classList.toggle("is-resizing", resizing);
  const [dragging, setDragging] = useState(false);
  const draggingRef = useRef(false);
  const pendingWidthRef = useRef(inspectorWidth);
  const frameRef = useRef<number | null>(null);

  const previewWidth = useCallback((width: number) => {
    // 所有标签共用同一 min/max（§3.7）：拖拽钳制与标签无关。
    pendingWidthRef.current = clampInspectorWidth(width);
    if (frameRef.current !== null) return;
    frameRef.current = requestAnimationFrame(() => {
      frameRef.current = null;
      const next = pendingWidthRef.current;
      document.querySelector<HTMLElement>(".inspector-shell")?.style.setProperty("--inspector-width", `${next}px`);
      document.querySelector<HTMLElement>(".workspace")?.style.setProperty("--open-inspector-width", `${next}px`);
    });
  }, []);

  const onPointerDown = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    draggingRef.current = true;
    pendingWidthRef.current = useAppStore.getState().inspectorWidth;
    setDragging(true);
    setBodyResizing(true);
  }, []);

  const onPointerMove = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) return;
    previewWidth(window.innerWidth - event.clientX);
  }, [previewWidth]);

  const onPointerUp = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    setDragging(false);
    setBodyResizing(false);
    if (frameRef.current !== null) {
      cancelAnimationFrame(frameRef.current);
      frameRef.current = null;
    }
    setInspectorWidth(pendingWidthRef.current);
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
  }, [setInspectorWidth]);

  const onKeyDown = useCallback((event: React.KeyboardEvent<HTMLDivElement>) => {
    const current = useAppStore.getState().inspectorWidth;
    const step = event.shiftKey ? 40 : 16;
    let next: number | null = null;
    if (event.key === "ArrowLeft") next = current + step;
    if (event.key === "ArrowRight") next = current - step;
    if (event.key === "Home") next = INSPECTOR_MAX_WIDTH;
    if (event.key === "End") next = INSPECTOR_MIN_WIDTH;
    if (next === null) return;
    event.preventDefault();
    setInspectorWidth(clampInspectorWidth(next));
  }, [setInspectorWidth]);

  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={t("resizeInspector")}
      aria-valuemin={INSPECTOR_MIN_WIDTH}
      aria-valuemax={INSPECTOR_MAX_WIDTH}
      aria-valuenow={inspectorWidth}
      tabIndex={0}
      className={cn("inspector-resizer", dragging && "dragging")}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onKeyDown={onKeyDown}
      onDoubleClick={() => setInspectorWidth(INSPECTOR_DEFAULT_WIDTH)}
    />
  );
}
