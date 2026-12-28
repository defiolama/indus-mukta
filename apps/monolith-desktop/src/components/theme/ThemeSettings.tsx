// 外观设置：明暗模式（light/dark/system）+ 强调色（5 色）
// 供 SettingsPage 的外观卡片使用；明暗切换带圆形展开动画

import { flushSync } from "react-dom";
import { Sun, Moon, Monitor } from "lucide-react";
import { useAppStore, type Theme } from "../../store/app";
import { useAccent } from "./use-accent";
import { ACCENTS } from "./theme-config";
import { applyThemeWithTransition } from "./theme-transition";
import { cn } from "../../lib/utils";
import { useLocale } from "../../lib/i18n";

const MODES = [
  { key: "light", icon: Sun },
  { key: "dark", icon: Moon },
  { key: "system", icon: Monitor },
] as const;

/** 解析当前实际明暗（system 跟随系统偏好） */
function resolveDark(theme: Theme): boolean {
  if (theme === "dark") return true;
  if (theme === "light") return false;
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

export function ThemeSettings() {
  const theme = useAppStore((s) => s.theme);
  const setTheme = useAppStore((s) => s.setTheme);
  const { accent, setAccent } = useAccent();
  const { t } = useLocale();

  /** 明暗不变时（如 dark -> system 且系统为暗）直接切换，否则走圆形过渡动画 */
  const changeTheme = (key: Theme, e: React.MouseEvent<HTMLButtonElement>) => {
    if (key === theme) return;
    const targetDark = resolveDark(key);
    if (resolveDark(theme) === targetDark) {
      setTheme(key);
      return;
    }
    // 用按钮中心作展开原点（键盘触发时 clientX/Y 为 0，取元素位置更可靠）
    const rect = e.currentTarget.getBoundingClientRect();
    applyThemeWithTransition(targetDark, () => flushSync(() => setTheme(key)), {
      x: rect.left + rect.width / 2,
      y: rect.top + rect.height / 2,
    });
  };

  return (
    <div className="space-y-4">
      {/* 明暗模式 */}
      <div>
        <p className="mb-1 text-xs text-text-muted">{t("themeMode")}</p>
        <div className="grid grid-cols-3 gap-2">
          {MODES.map(({ key, icon: Icon }) => (
            <button
              key={key}
              type="button"
              onClick={(e) => changeTheme(key, e)}
              className={cn(
                "flex flex-col items-center gap-1 rounded-md border py-2 text-xs capitalize transition-colors",
                theme === key
                  ? "border-primary bg-primary/10 text-primary"
                  : "border-border text-text-muted hover:bg-bg-hover hover:text-text",
              )}
            >
              <Icon className="h-4 w-4" />
              {t(key)}
            </button>
          ))}
        </div>
      </div>

      {/* 强调色 */}
      <div>
        <p className="mb-1 text-xs text-text-muted">{t("accentColor")}</p>
        <div className="flex items-center gap-3">
          {ACCENTS.map((a) => (
            <button
              key={a.key}
              type="button"
              onClick={() => setAccent(a.key)}
              title={a.label}
              aria-label={a.label}
              aria-pressed={accent === a.key}
              className={cn(
                "h-7 w-7 rounded-full border-2 transition-transform",
                accent === a.key
                  ? "scale-110 border-text"
                  : "border-transparent hover:scale-105",
              )}
              style={{ background: a.swatch }}
            />
          ))}
        </div>
      </div>
    </div>
  );
}
