// Monolith DesktopFrame — 窗口壳
//
// 特征：
// - 自定义标题栏（38px），品牌区 + 窗口控制按钮
// - 标题栏可拖拽移动窗口，双击最大化
// - 登录态（signedIn）切换标题栏模式：
//   未登录：显示品牌 + 登录窗口控制按钮
//   已登录：标题栏透明覆盖（pointer-events: none），窗口控制浮动右上角
// - 关闭行为对话框（最小化到托盘 / 退出，可勾选不再提醒）

import {
  useCallback,
  useEffect,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type PropsWithChildren,
} from "react";
import { Minus, Settings, Square, X } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import {
  getCloseBehavior,
  runWindowAction,
  setCloseBehavior,
  type CloseBehavior,
} from "../lib/window";
import { getTrayStatus, isTauriRuntime } from "../lib/ipc";
import { useDialogFocus } from "../lib/useDialogFocus";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";
import { Topbar } from "./Topbar";

export function DesktopFrame({ children, signedIn: signedInProp }: PropsWithChildren<{ signedIn?: boolean }>) {
  const { t } = useLocale();
  const [signedIn, setSignedIn] = useState(
    () => signedInProp ?? document.documentElement.dataset.monolithSignedIn === "true",
  );
  const [closeDialogOpen, setCloseDialogOpen] = useState(false);
  // 托盘可用性只在启动时确定（后端 tray 初始化失败即 available=false），
  // 挂载时读取一次，弹窗据此禁用托盘选项并给出说明。
  const [trayAvailable, setTrayAvailable] = useState(false);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    void getTrayStatus()
      .then((status) => setTrayAvailable(status.available))
      .catch(() => undefined);
  }, []);

  // ── 关闭请求处理 ──

  const requestClose = useCallback(() => {
    // 未登录直接退出
    if (!signedIn) {
      void runWindowAction("quit");
      return;
    }
    // 已保存偏好则直接执行
    const saved = getCloseBehavior();
    if (saved === "minimize_to_tray" || saved === "quit") {
      void runWindowAction(saved === "minimize_to_tray" ? "close" : "quit");
      return;
    }
    // 弹出对话框
    setCloseDialogOpen(true);
  }, [signedIn]);

  // 唯一持久化路径：setCloseBehavior 先走 set_close_preference IPC，
  // 成功后才更新只读缓存（window.ts 契约）；不再额外直调 setClosePreference。
  const confirmClose = useCallback((behavior: CloseBehavior, remember: boolean) => {
    setCloseBehavior(remember ? behavior : null);
    setCloseDialogOpen(false);
    void runWindowAction(behavior === "minimize_to_tray" ? "close" : "quit");
  }, []);

  // ── 监听 signedIn 属性变化 ──

  useEffect(() => {
    const root = document.documentElement;
    if (signedInProp !== undefined) {
      setSignedIn(signedInProp);
      return;
    }
    const sync = () => setSignedIn(root.dataset.monolithSignedIn === "true");
    const observer = new MutationObserver(sync);
    observer.observe(root, { attributes: true, attributeFilter: ["data-monolith-signed-in"] });
    sync();
    return () => observer.disconnect();
  }, [signedInProp]);

  // ── 监听 Tauri 关闭请求事件 ──

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let dispose: (() => void) | undefined;
    void listen("desktop-close-requested", requestClose)
      .then((unlisten) => { dispose = unlisten; })
      .catch(() => undefined);
    return () => dispose?.();
  }, [requestClose]);

  // ── 拖拽窗口 ──
  //
  // 单通道：header 捕获阶段的 mousedown 统一处理拖动与双击最大化，
  // 全部走 window_action IPC（与最小化/关闭按钮同一条已验证的通路）。
  // 必须用捕获阶段：已登录时 Topbar 铺满整个标题栏且在冒泡阶段
  // stopPropagation()，冒泡监听永远收不到事件（这正是旧实现拖不动的根因）；
  // 捕获阶段先于子元素执行，不受影响。命中按钮/菜单等交互元素时不拖动，
  // 由 e.detail 区分单击（拖动）与双击（最大化），与 Tauri 官方自绘
  // 标题栏范式一致——双击的第二次按下不再触发拖动，避免两个动作打架。

  const isInteractiveTarget = (target: EventTarget | null): boolean =>
    target instanceof Element &&
    Boolean(target.closest("button, a, input, select, textarea, [role='menu'], [role='menuitem'], [role='dialog']"));

  const onTitlebarMouseDown = (e: ReactMouseEvent<HTMLElement>) => {
    // React portals bubble through the component tree, even when their DOM
    // lives outside this header. Never start native dragging from a portal.
    if (e.button !== 0 || !(e.target instanceof Node) ||
        !e.currentTarget.contains(e.target) || isInteractiveTarget(e.target)) return;
    if (e.detail === 2) {
      // 登录窗口固定尺寸，不响应双击最大化（与窗口 resizable=false 一致）
      if (signedIn) void runWindowAction("toggle-maximize");
      return;
    }
    void runWindowAction("drag");
  };

  return (
    <div className="desktop-window-frame">
      <header
        className="desktop-titlebar"
        onMouseDownCapture={onTitlebarMouseDown}
      >
        {/* 未登录时显示品牌 */}
        {!signedIn && (
          <div className="desktop-titlebar-brand">
            <img className="indus-mark" src="/induspragna-mark.svg" alt="" />
            <span className="text-base font-brand tracking-tight">IndusMukta</span>
          </div>
        )}

        {signedIn && (
          <div className="desktop-titlebar-menu">
            <Topbar />
          </div>
        )}

        {/* 已登录：窗口控制按钮浮动在右上角 */}
        {signedIn ? (
          <div
            className="desktop-window-actions desktop-main-window-actions"
            onPointerDown={(e) => e.stopPropagation()}
          >
            <button
              type="button"
              aria-label={t("minimize")}
              title={t("minimize")}
              onClick={() => void runWindowAction("minimize")}
            >
              <Minus size={12} strokeWidth={1.8} />
            </button>
            <button
              type="button"
              className="desktop-maximize-button"
              aria-label={t("maximize")}
              title={t("maximize")}
              onClick={() => void runWindowAction("toggle-maximize")}
            >
              <Square size={9} strokeWidth={1.7} />
            </button>
            <button
              type="button"
              className="desktop-close-button"
              aria-label={t("close")}
              title={t("close")}
              onClick={requestClose}
            >
              <X size={13} strokeWidth={1.8} />
            </button>
          </div>
        ) : (
          /* 未登录：登录窗口的控制按钮 */
          <div
            className="desktop-window-actions desktop-login-window-actions"
            onPointerDown={(e) => e.stopPropagation()}
          >
            <button
              type="button"
              aria-label={t("settings")}
              title={t("settings")}
              onClick={() => window.dispatchEvent(new Event("monolith-login-settings"))}
            >
              <Settings size={14} strokeWidth={1.6} />
            </button>
            <button
              type="button"
              className="desktop-close-button"
              aria-label={t("close")}
              title={t("close")}
              onClick={requestClose}
            >
              <X size={15} strokeWidth={1.55} />
            </button>
          </div>
        )}
      </header>

      <div className="desktop-app-content">{children}</div>

      {/* 关闭行为对话框 */}
      {closeDialogOpen && (
        <CloseBehaviorDialog
          trayAvailable={trayAvailable}
          onConfirm={confirmClose}
          onCancel={() => setCloseDialogOpen(false)}
        />
      )}
    </div>
  );
}

// ── 关闭行为确认弹窗 ──
//
// 应用风格的轻量模态：语义 token 配色（深浅主题自适应）、卡片式单选行、
// useDialogFocus 提供焦点陷阱 + Esc 取消 + 焦点还原；Enter 在非按钮元素上
// 直接确认；托盘不可用时禁用托盘选项并给出说明（回退语义与后端一致）。
// 进场动画在 reduced-motion 下由 index.css 关闭。
function CloseBehaviorDialog({
  trayAvailable,
  onConfirm,
  onCancel,
}: {
  trayAvailable: boolean;
  onConfirm: (behavior: CloseBehavior, remember: boolean) => void;
  onCancel: () => void;
}) {
  const { t } = useLocale();
  const [behavior, setBehavior] = useState<CloseBehavior>("quit");
  const [remember, setRemember] = useState(true);
  const dialogRef = useDialogFocus<HTMLElement>(onCancel);

  const options: Array<{ value: CloseBehavior; label: string; hint: string; disabled: boolean }> = [
    {
      value: "minimize_to_tray",
      label: t("trayOption"),
      hint: trayAvailable ? t("trayOptionHint") : t("systemTrayUnavailable"),
      disabled: !trayAvailable,
    },
    { value: "quit", label: t("quitOption"), hint: t("quitOptionHint"), disabled: false },
  ];

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLElement>) => {
    if (event.key !== "Enter") return;
    // 焦点在按钮上时交给原生激活（避免取消按钮上的 Enter 变成确认）
    if (event.target instanceof HTMLElement && event.target.closest("button")) return;
    event.preventDefault();
    onConfirm(behavior, remember);
  };

  return (
    <div
      className="desktop-close-backdrop"
      role="presentation"
      onPointerDown={(e) => {
        if (e.target === e.currentTarget) onCancel();
      }}
    >
      <section
        ref={dialogRef}
        tabIndex={-1}
        className="desktop-close-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="desktop-close-title"
        aria-describedby="desktop-close-description"
        onKeyDown={handleKeyDown}
      >
        <header className="desktop-close-head">
          <h2 id="desktop-close-title">{t("closePrompt")}</h2>
          <p id="desktop-close-description">{t("closeChoice")}</p>
        </header>

        <div className="desktop-close-options" role="radiogroup" aria-label={t("closeChoice")}>
          {options.map((option) => (
            <label
              key={option.value}
              className={cn(
                "desktop-close-option",
                behavior === option.value && "is-selected",
                option.disabled && "is-disabled",
              )}
            >
              <input
                type="radio"
                name="desktop-close-behavior"
                value={option.value}
                checked={behavior === option.value}
                disabled={option.disabled}
                onChange={() => setBehavior(option.value)}
              />
              <span className="desktop-close-option-copy">
                <strong>{option.label}</strong>
                <small>{option.hint}</small>
              </span>
            </label>
          ))}
        </div>

        <footer className="desktop-close-foot">
          <label className="desktop-close-remember">
            <input
              type="checkbox"
              checked={remember}
              onChange={(e) => setRemember(e.target.checked)}
            />
            <span>{t("dontAskAgain")}</span>
          </label>
          <div className="desktop-close-actions">
            <button type="button" className="desktop-close-cancel" onClick={onCancel}>
              {t("cancel")}
            </button>
            <button type="button" className="desktop-close-confirm" onClick={() => onConfirm(behavior, remember)}>
              {t("confirm")}
            </button>
          </div>
        </footer>
      </section>
    </div>
  );
}


