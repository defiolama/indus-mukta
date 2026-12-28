// Accent 强调色 — 基于 localStorage 的外部 store
// 用 useSyncExternalStore 订阅，避免 effect 里 setState 的额外渲染

import { useSyncExternalStore } from "react";
import {
  ACCENT_STORAGE_KEY,
  DEFAULT_ACCENT,
  isAccentKey,
  type AccentKey,
} from "./theme-config";

const listeners = new Set<() => void>();

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function readAccent(): AccentKey {
  const stored = window.localStorage.getItem(ACCENT_STORAGE_KEY);
  return isAccentKey(stored) ? stored : DEFAULT_ACCENT;
}

function mixHex(hex: string, target: number, amount: number): string {
  const value = hex.replace("#", "");
  const channels = [0, 2, 4].map((offset) => parseInt(value.slice(offset, offset + 2), 16));
  const mixed = channels.map((channel) => Math.round(channel + (target - channel) * amount));
  return `#${mixed.map((channel) => channel.toString(16).padStart(2, "0")).join("")}`;
}

function customForeground(hex: string): string {
  const value = hex.replace("#", "");
  const [r, g, b] = [0, 2, 4].map((offset) => parseInt(value.slice(offset, offset + 2), 16));
  const luminance = (r * 299 + g * 587 + b * 114) / 1000;
  return luminance > 160 ? "#111113" : "#ffffff";
}

function applyCustomAccent() {
  const custom = window.localStorage.getItem("monolith.customAccent");
  if (!custom || !/^#[0-9a-f]{6}$/i.test(custom)) return false;
  document.documentElement.style.setProperty("--primary", custom);
  document.documentElement.style.setProperty("--primary-hover", mixHex(custom, 0, 0.14));
  document.documentElement.style.setProperty("--primary-soft", mixHex(custom, 255, 0.92));
  document.documentElement.style.setProperty("--ring", custom);
  document.documentElement.style.setProperty("--sidebar-primary", custom);
  document.documentElement.style.setProperty("--primary-foreground", customForeground(custom));
  return true;
}

/** 写入 <html data-accent>（只改外部 DOM，不触发 React 渲染） */
export function applyAccent(accent: AccentKey) {
  document.documentElement.dataset.accent = accent;
  if (accent === "custom") {
    if (applyCustomAccent()) return;
  }
  document.documentElement.style.removeProperty("--primary");
  document.documentElement.style.removeProperty("--primary-hover");
  document.documentElement.style.removeProperty("--primary-soft");
  document.documentElement.style.removeProperty("--ring");
  document.documentElement.style.removeProperty("--sidebar-primary");
  document.documentElement.style.removeProperty("--primary-foreground");
}

/** 读取/设置强调色（持久化 + 写 DOM + 通知订阅者） */
export function useAccent() {
  const accent = useSyncExternalStore(
    subscribe,
    readAccent,
    () => DEFAULT_ACCENT,
  );
  const setAccent = (next: AccentKey) => {
    window.localStorage.setItem(ACCENT_STORAGE_KEY, next);
    applyAccent(next);
    listeners.forEach((l) => l());
  };
  const setCustomAccent = (next: string) => {
    if (!/^#[0-9a-f]{6}$/i.test(next)) return;
    window.localStorage.setItem("monolith.customAccent", next);
    setAccent("custom");
  };
  return { accent, setAccent, setCustomAccent };
}
