// HelpDialogs — 帮助菜单的居中小对话框（检查更新 / 键盘快捷键 / 关于）
//
// 2026-08 右下角弹窗整改：帮助菜单不再用 toast 弹自己的名字充数。
// - 检查更新：打开即转圈（≥600ms 防闪烁），随后诚实说明本应用当前没有
//   更新通道（无 updater 插件），显示「当前版本 v0.1.0 · 自动更新尚未接入」，
//   不伪造「已是最新」。
// - 快捷键：从 Topbar 的菜单定义数据（buildTopbarMenus）生成真实注册的
//   快捷键清单，不硬编码；菜单增删快捷键时此对话框自动同步。
// - 关于：logo + Monolith + 版本 + 平台。
// 关闭路径：Esc（useDialogFocus）/ 点遮罩 / 右上角关闭按钮。
// 样式：index.css 末尾的 .help-dialog* 规则块（与 DesktopFrame 关闭确认弹窗同风格）。

import { useEffect, useState } from "react";
import { Loader2, X } from "lucide-react";
import { useAppStore, type HelpDialogKind } from "../store/app";
import { useLocale } from "../lib/i18n";
import { useDialogFocus } from "../lib/useDialogFocus";
import { buildTopbarMenus } from "./Topbar";

/** package.json 的 version；应用无运行时版本查询通道，发版时同步维护。 */
export const APP_VERSION = "0.1.0";

/** 加载态最短展示时长（需求：≥600ms 避免闪烁） */
const CHECK_SPINNER_MS = 800;

export function HelpDialogHost() {
  const dialog = useAppStore((s) => s.helpDialog);
  if (!dialog) return null;
  return <HelpDialog kind={dialog} onClose={() => useAppStore.getState().setHelpDialog(null)} />;
}

function HelpDialog({ kind, onClose }: { kind: HelpDialogKind; onClose: () => void }) {
  const { t } = useLocale();
  const dialogRef = useDialogFocus<HTMLElement>(onClose);
  const title = kind === "checkUpdates" ? t("checkUpdates") : kind === "shortcuts" ? t("keyboardShortcuts") : t("aboutCor");
  return (
    <div
      className="help-dialog-backdrop"
      role="presentation"
      onPointerDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <section ref={dialogRef} tabIndex={-1} className="help-dialog" role="dialog" aria-modal="true" aria-label={title}>
        <header className="help-dialog-head">
          <h2>{title}</h2>
          <button type="button" className="help-dialog-close" aria-label={t("close")} onClick={onClose}>
            <X size={14} />
          </button>
        </header>
        <div className="help-dialog-body">
          {kind === "checkUpdates" && <CheckUpdatesBody />}
          {kind === "shortcuts" && <ShortcutsBody />}
          {kind === "about" && <AboutBody />}
        </div>
      </section>
    </div>
  );
}

function CheckUpdatesBody() {
  const { t } = useLocale();
  const [phase, setPhase] = useState<"checking" | "result">("checking");
  useEffect(() => {
    const timer = window.setTimeout(() => setPhase("result"), CHECK_SPINNER_MS);
    return () => window.clearTimeout(timer);
  }, []);
  if (phase === "checking") {
    return (
      <div className="help-dialog-status" role="status">
        <Loader2 size={14} className="animate-spin" aria-hidden="true" />
        <span>{t("checkingUpdates")}</span>
      </div>
    );
  }
  return (
    <div className="help-dialog-status is-result" role="status">
      <span>{t("updateChannelNotConnected", { version: APP_VERSION })}</span>
    </div>
  );
}

function ShortcutsBody() {
  const { t } = useLocale();
  const sections = buildTopbarMenus(t)
    .map((menu) => ({
      id: menu.id,
      label: menu.label,
      rows: menu.items.filter((item) => !item.separator && item.shortcut),
    }))
    .filter((section) => section.rows.length > 0);
  return (
    <>
      {sections.map((section) => (
        <section key={section.id} className="help-shortcut-section" aria-label={section.label}>
          <h3>{section.label}</h3>
          {section.rows.map((row) => (
            <div key={row.action} className="help-shortcut-row">
              <span>{row.label}</span>
              <kbd>{row.shortcut}</kbd>
            </div>
          ))}
        </section>
      ))}
    </>
  );
}

function AboutBody() {
  const { t } = useLocale();
  return (
    <div className="help-about">
      <img src="/induspragna-mark.svg" alt="" aria-hidden="true" />
      <strong>IndusMukta</strong>
      <div className="help-about-meta">
        <span>{t("version")} v{APP_VERSION}</span>
        <span>{t("platform")} · {navigator.platform || "unknown"}</span>
      </div>
    </div>
  );
}
