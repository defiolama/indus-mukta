// 主题配置 — 强调色（accent）预设
// 明暗模式由 store/app.ts 的 theme 状态 + .dark class 管理
// 强调色由 <html data-accent> 属性管理，CSS 变量定义在 index.css

export const ACCENT_STORAGE_KEY = "monolith.accent";

export type AccentKey =
  | "white" | "brown" | "red" | "coral" | "orange" | "green" | "teal"
  | "blue" | "purple" | "pink" | "gray" | "custom"
  | "gold" | "rose";

export interface AccentPreset {
  key: AccentKey;
  /** 显示名 */
  label: string;
  /** 取色器色块（代表色） */
  swatch: string;
}

export const ACCENTS: AccentPreset[] = [
  { key: "white", label: "White", swatch: "#f5f5f5" },
  { key: "brown", label: "Brown", swatch: "#9a6647" },
  { key: "red", label: "Red", swatch: "#ef4444" },
  { key: "coral", label: "Coral", swatch: "#ff4d00" },
  { key: "orange", label: "Orange", swatch: "#f59e0b" },
  { key: "green", label: "Green", swatch: "#22c55e" },
  { key: "teal", label: "Teal", swatch: "#14b8a6" },
  { key: "blue", label: "Blue", swatch: "#2563eb" },
  { key: "purple", label: "Purple", swatch: "#7c3aed" },
  { key: "pink", label: "Pink", swatch: "#ec4899" },
  { key: "gray", label: "Gray", swatch: "#64748b" },
  { key: "custom", label: "Custom color", swatch: "rainbow" },
];

export const DEFAULT_ACCENT: AccentKey = "green";

export const isAccentKey = (v: unknown): v is AccentKey =>
  typeof v === "string" && (
    ACCENTS.some((a) => a.key === v) ||
    v === "gold" ||
    v === "rose"
  );
