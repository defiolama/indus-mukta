// Monolith Desktop — 窗口控制 API
//
// 封装 Tauri 窗口操作，提供窗口控制接口。
// 前端组件只调用此模块，不直接 invoke Tauri 命令。

import { invoke as tauriInvoke } from "@tauri-apps/api/core";

export type WindowAction = "drag" | "minimize" | "toggle-maximize" | "close" | "quit";
export type WindowMode = "login" | "main";
/** 与后端一致的规范值域；本地缓存中 null 表示“每次询问” */
export type CloseBehavior = "minimize_to_tray" | "quit";

const STORAGE_KEY = "monolith.close-behavior.v1";

function isTauri(): boolean {
  return "__TAURI_INTERNALS__" in window;
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  return tauriInvoke<T>(command, args);
}

// ── 窗口动作 ──

export async function runWindowAction(action: WindowAction): Promise<void> {
  if (!isTauri()) return;
  // 不向上抛错（窗口动作失败不应中断 UI 流程），但必须留下可诊断的痕迹：
  // 打包版一旦 IPC 报错（权限/命令缺失），静默吞掉会让"拖不动窗口"这类
  // 故障完全无法定位。
  await invoke("window_action", { action }).catch((cause) => {
    console.error(`window_action(${action}) failed`, cause);
  });
}

export async function setWindowMode(mode: WindowMode): Promise<void> {
  if (!isTauri()) return;
  await invoke("set_window_mode", { mode }).catch(() => undefined);
}

export async function setWindowFlightMode(active: boolean): Promise<void> {
  if (!isTauri()) return;
  await invoke("set_window_flight_mode", { active }).catch(() => undefined);
}

export async function quitApp(): Promise<void> {
  if (!isTauri()) return;
  await invoke("quit_app").catch(() => undefined);
}

// ── 关闭行为持久化 ──
//
// 单一事实源是后端 app_settings（set_close_preference / get_close_preference）。
// localStorage 只是只读缓存：
// - 启动时由 App.tsx 从后端读取后经 cacheCloseBehavior 写入；
// - 偏好变更只走后端 IPC，成功后才更新缓存（setCloseBehavior）；
// - 读取（getCloseBehavior）只做规范化映射，不产生任何偏好写入。

export function getCloseBehavior(): CloseBehavior | null {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    if (value === "minimize_to_tray" || value === "quit") return value;
    // 缓存内规范化（与后端容错映射一致）：旧值 "tray" 映射为规范值；
    // 其他垃圾值（如 "[object Object]"）清除回“每次询问”。只影响缓存表示，
    // 不构成偏好写入；后端 hydration 会以事实源覆盖。
    if (value === "tray") {
      localStorage.setItem(STORAGE_KEY, "minimize_to_tray");
      return "minimize_to_tray";
    }
    if (value !== null) localStorage.removeItem(STORAGE_KEY);
    return null;
  } catch {
    return null;
  }
}

/**
 * 只更新本地只读缓存，不触发任何后端写入。
 * 仅两类调用方可用：启动时从后端读取偏好后回填；后端 IPC 写入成功后同步。
 */
export function cacheCloseBehavior(behavior: CloseBehavior | null): void {
  try {
    if (behavior) localStorage.setItem(STORAGE_KEY, behavior);
    else localStorage.removeItem(STORAGE_KEY);
  } catch {
    /* ignore */
  }
}

/**
 * 持久化关闭偏好。唯一写路径是后端 app_settings（单一事实源）：
 * 先走 set_close_preference IPC，成功后才更新本地缓存；失败时缓存保持旧值，
 * 与后端不产生分叉。非 Tauri 环境（浏览器 dev）退化为仅缓存。
 */
export function setCloseBehavior(behavior: CloseBehavior | null): void {
  if (!isTauri()) {
    cacheCloseBehavior(behavior);
    return;
  }
  void invoke("set_close_preference", { preference: behavior ?? "ask" })
    .then(() => cacheCloseBehavior(behavior))
    .catch(() => undefined);
}
