// Monolith 登录门（Local Gate）— UI-031 / UI-034
//
// 双模式：
// - setup  （首次启动）：Georgia serif 34px 标题「配置本地安全锁」，设置 4-8 位数字 PIN，
//   两次一致后 hashPin(pin, "") + setLocalPin 落库，随后 onUnlocked；可「跳过」直通（无锁）。
// - unlock （已设置 PIN）：品牌 hero + compact-login-field PIN 输入 + 圆形箭头提交，
//   5 次连续失败锁定 30 秒（前端倒计时）；底部「记住解锁」+「忘记 PIN？」说明弹层。
//
// 盐方案：固定空盐 ""（与 Rust 侧 4 命令契约同步，见 lib/ipc.ts 顶部注释的权衡说明）。

import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  ArrowRight,
  CheckCircle2,
  CircleAlert,
  LockKeyhole,
  Moon,
  RefreshCw,
  Sun,
} from "lucide-react";
import { getGateRemembered, hashPin, setLocalPin, verifyLocalPin } from "../lib/ipc";
import { setWindowFlightMode } from "../lib/window";
import { useAppStore } from "../store/app";
import { useLocale } from "../lib/i18n";

export type GateMode = "setup" | "unlock";

const REMEMBER_KEY = "monolith.gate.remember";
const MAX_ATTEMPTS = 5;
const LOCKOUT_SECONDS = 30;
const LOGO_URL = "/induspragna-mark.svg";
const ACCOUNT_KEY = "monolith.gate.account";

function continueWithFlight(onUnlocked: () => void) {
  onUnlocked();
}

// ── 登录门外壳 ────────────────────────────────────────

export function LoginGate({ mode, onUnlocked }: { mode: GateMode; onUnlocked: () => void }) {
  const theme = useAppStore((s) => s.theme);
  const setTheme = useAppStore((s) => s.setTheme);
  const dark = theme === "dark";
  const { locale, setLocale, locales, localeLabels, t } = useLocale();
  const nextLocale = locales[(locales.indexOf(locale) + 1) % locales.length];
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [successTransition, setSuccessTransition] = useState(false);
  const [flightPath, setFlightPath] = useState<string | null>(null);
  const [flightPlane, setFlightPlane] = useState<{ width: number; height: number; initialScale: number; peakScale: number; midRotation: number; finalRotation: number } | null>(null);
  const brandPlaneRef = useRef<HTMLImageElement | null>(null);
  const flightTargetRef = useRef<HTMLElement | null>(null);
  const mobileFlightTargetRef = useRef<HTMLDivElement | null>(null);
  const successTimerRef = useRef<number | null>(null);
  const revealTimerRef = useRef<number | null>(null);
  const flightStartedRef = useRef(false);
  const flightFinishedRef = useRef(false);

  useEffect(() => {
    const openSettings = () => setSettingsOpen((value) => !value);
    window.addEventListener("monolith-login-settings", openSettings);
    return () => window.removeEventListener("monolith-login-settings", openSettings);
  }, []);

  useEffect(() => () => {
    if (successTimerRef.current !== null) window.clearTimeout(successTimerRef.current);
    if (revealTimerRef.current !== null) window.clearTimeout(revealTimerRef.current);
    flightStartedRef.current = false;
    const root = document.documentElement;
    root.removeAttribute("data-monolith-flight-active");
    root.removeAttribute("data-monolith-flight-preparing");
    // stage="revealing" 是发给 MainShell 的挂载信号：本组件的卸载 cleanup 与
    // MainShell 的挂载 effect 在同一次提交中先后执行（先 cleanup 后 mount），
    // 此处若无条件移除，MainShell 将永远读不到该信号、入场 reveal 被跳过。
    // 其余 stage（preparing/flying/landing）是登录页私有状态，正常清除。
    if (root.dataset.monolithFlightStage !== "revealing") {
      root.removeAttribute("data-monolith-flight-stage");
    }
    root.style.removeProperty("--desktop-flight-duration");
    void setWindowFlightMode(false);
  }, []);

  const beginFlight = async () => {
    if (successTransition || flightStartedRef.current) return;
    flightStartedRef.current = true;
    const root = document.documentElement;
    root.dataset.monolithFlightStage = "preparing";
    root.dataset.monolithFlightPreparing = "true";
    // 窗口透明放大：登录壳由 CSS 固定在 680×520 居中（与放大前逐像素对齐），
    // 新增区域透明，纸飞机直接飞在真实桌面上。
    await setWindowFlightMode(true);
    // 原生 resize 到 webview 布局（innerWidth）的传播是异步的：不等它生效
    // 就取 innerWidth 计算路径，飞行会被压在旧的 680×520 区域里并贴着
    // 窗口边缘裁剪。放大目标为 1280 逻辑宽，这里等到 ≥1100（容差 DPI 取整），
    // 上限 600ms 兜底（浏览器预览 / 平铺窗口管理器等不放大的环境不阻塞）。
    if ("__TAURI_INTERNALS__" in window) {
      const deadline = performance.now() + 600;
      while (window.innerWidth < 1100 && performance.now() < deadline) {
        await new Promise<void>((resolve) => window.requestAnimationFrame(() => resolve()));
      }
    }
    await document.fonts?.ready.catch(() => undefined);
    await Promise.all([
      brandPlaneRef.current?.decode().catch(() => undefined),
      flightTargetRef.current?.querySelector<HTMLImageElement>(".brand-mark img")?.decode().catch(() => undefined),
      mobileFlightTargetRef.current?.querySelector<HTMLImageElement>("img")?.decode().catch(() => undefined),
    ]);
    await new Promise<void>((resolve) => window.requestAnimationFrame(() => window.requestAnimationFrame(() => resolve())));

    const planeRect = brandPlaneRef.current?.getBoundingClientRect();
    const desktopTarget = window.innerWidth > 980;
    const desktopTargetRect = flightTargetRef.current?.querySelector<HTMLImageElement>(".brand-mark img")?.getBoundingClientRect();
    const mobileTargetRect = mobileFlightTargetRef.current?.querySelector<HTMLImageElement>("img")?.getBoundingClientRect();
    const targetRect = desktopTarget ? desktopTargetRect : mobileTargetRect;
    if (!planeRect || !targetRect || targetRect.width <= 0) {
      root.removeAttribute("data-monolith-flight-preparing");
      root.removeAttribute("data-monolith-flight-stage");
      flightStartedRef.current = false;
      await setWindowFlightMode(false);
      onUnlocked();
      return;
    }

    const width = window.innerWidth;
    const height = window.innerHeight;
    const startX = planeRect.left + planeRect.width / 2;
    const startY = planeRect.top + planeRect.height / 2;
    const endX = targetRect.left + targetRect.width / 2;
    const endY = targetRect.top + targetRect.height / 2;
    const basePlaneRadius = Math.max(planeRect.width, planeRect.height) * Math.SQRT2 / 2;
    const viewportHalf = Math.min(width, height) / 2;
    const peakScale = Math.min(6, Math.max(3.6, (viewportHalf - 28) / basePlaneRadius));
    const maxPlaneRadius = basePlaneRadius * peakScale + 16;
    const safeMargin = Math.min(Math.max(24, maxPlaneRadius), viewportHalf - 12);
    const safeX = (ratio: number) => Math.min(width - safeMargin, Math.max(safeMargin, width * ratio));
    const safeY = (ratio: number) => Math.min(height - safeMargin, Math.max(safeMargin, height * ratio));
    const finalControlX = desktopTarget ? safeX(.22) : safeX(.18);
    const finalControlY = desktopTarget ? safeY(.24) : safeY(.28);
    const finalTangent = Math.atan2(endY - finalControlY, endX - finalControlX) * 180 / Math.PI;
    const finalRotation = -(finalTangent + 30);
    // 全部控制点经 safeX/safeY 钳制在窗口安全区内（safeMargin 已计入峰值缩放后的
    // 飞机半径）：窗口外无法绘制，越界必然被裁剪。环绕感来自放大后的窗口空间。
    const path = desktopTarget
      ? `M ${startX} ${startY} C ${safeX(.42)} ${safeY(.3)}, ${safeX(.32)} ${safeY(.4)}, ${safeX(.38)} ${safeY(.52)} C ${safeX(.44)} ${safeY(.68)}, ${safeX(.62)} ${safeY(.7)}, ${safeX(.7)} ${safeY(.55)} C ${safeX(.8)} ${safeY(.4)}, ${safeX(.76)} ${safeY(.32)}, ${safeX(.56)} ${safeY(.3)} C ${safeX(.4)} ${safeY(.28)}, ${finalControlX} ${finalControlY}, ${endX} ${endY}`
      : `M ${startX} ${startY} C ${width * .2} ${startY + height * .05}, ${width * .06} ${height * .36}, ${width * .07} ${height * .63} C ${width * .08} ${height * .88}, ${width * .72} ${height * .94}, ${width * .92} ${height * .68} C ${width * .98} ${height * .48}, ${width * .87} ${height * .17}, ${width * .55} ${height * .1} C ${width * .25} ${height * .04}, ${width * .18} ${height * .28}, ${endX} ${endY}`;
    const duration = window.matchMedia("(prefers-reduced-motion: reduce)").matches ? .22 : 5.2;
    const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

    if (reducedMotion) {
      root.dataset.monolithFlightStage = "revealing";
      root.dataset.monolithFlightActive = "true";
      root.removeAttribute("data-monolith-flight-preparing");
      setSuccessTransition(true);
      revealTimerRef.current = window.setTimeout(() => {
        root.removeAttribute("data-monolith-flight-active");
        root.removeAttribute("data-monolith-flight-stage");
        onUnlocked();
      }, 220);
      return;
    }

    setFlightPlane({ width: targetRect.width, height: targetRect.height, initialScale: planeRect.width / targetRect.width, peakScale, midRotation: finalRotation * .5, finalRotation });
    setFlightPath(path);
    // origin vars 供 MainShell 的 app-entry-radial 从落点展开使用，此处只设不清；
    // reveal 结束后由 MainShell 统一移除。
    root.style.setProperty("--app-entry-workspace-origin-x", `${desktopTarget ? endX - 276 : endX}px`);
    root.style.setProperty("--app-entry-workspace-origin-y", `${endY}px`);
    root.dataset.monolithFlightActive = "true";
    root.style.setProperty("--desktop-flight-duration", `${duration}s`);
    root.removeAttribute("data-monolith-flight-preparing");
    setSuccessTransition(true);
    window.requestAnimationFrame(() => { root.dataset.monolithFlightStage = "flying"; });
    // 兜底超时：正常由飞行动画的 animationend（login-plane-distance）驱动落地；
    // 事件丢失（元素被移除/隐藏页签节流等）时以 duration+600ms 收尾，保证必达。
    successTimerRef.current = window.setTimeout(finishFlight, duration * 1000 + 600);
  };

  // 落地序列：飞机（fill:forwards）静置在落点 90ms 后再卸载登录页、挂载主界面，
  // 主界面挂载的渲染峰值不与飞行帧竞争（挂载期间落点上始终有飞机覆盖）。
  const finishFlight = () => {
    if (flightFinishedRef.current) return;
    flightFinishedRef.current = true;
    if (successTimerRef.current !== null) {
      window.clearTimeout(successTimerRef.current);
      successTimerRef.current = null;
    }
    const root = document.documentElement;
    root.dataset.monolithFlightStage = "landing";
    revealTimerRef.current = window.setTimeout(() => {
      root.dataset.monolithFlightStage = "revealing";
      root.removeAttribute("data-monolith-flight-active");
      root.style.removeProperty("--desktop-flight-duration");
      onUnlocked();
    }, 90);
  };

  return (
    <div className={`login-page ${successTransition ? "auth-transitioning" : ""}`}>
      {settingsOpen && (
        <div className="login-settings-popover" role="dialog" aria-label={t("loginSettings")}>
          <button type="button" onClick={() => setLocale(nextLocale)}>
            {localeLabels[nextLocale]}
          </button>
          <button type="button" onClick={() => setTheme(dark ? "light" : "dark")}>
            {dark ? <Sun size={14} /> : <Moon size={14} />} {dark ? t("light") : t("dark")}
          </button>
        </div>
      )}

      <aside ref={flightTargetRef} className="sidebar login-flight-target" aria-hidden="true">
        <div className="brand-row"><div className="brand-mark"><img src={LOGO_URL} alt="" /></div><span>IndusMukta</span></div>
      </aside>
      <div ref={mobileFlightTargetRef} className="login-mobile-flight-target" aria-hidden="true">
        <img src={LOGO_URL} alt="" />
      </div>
      {successTransition && flightPath && flightPlane && (
        <div
          className="login-plane-motion"
          aria-hidden="true"
          onAnimationEnd={(event) => {
            // 轨迹动画（login-plane-distance）结束即到位；子元素 login-plane-body
            // 的结束事件会冒泡到此，按动画名过滤。
            if (event.animationName === "login-plane-distance") finishFlight();
          }}
          style={{ width: flightPlane.width, height: flightPlane.height, offsetPath: `path('${flightPath}')`, "--flight-initial-scale": flightPlane.initialScale, "--flight-peak-scale": flightPlane.peakScale, "--flight-mid-rotation": `${flightPlane.midRotation}deg`, "--flight-final-rotation": `${flightPlane.finalRotation}deg` } as React.CSSProperties}
        >
          <div className="login-plane-body"><img className="login-plane-svg-image" src={LOGO_URL} alt="" /></div>
        </div>
      )}
      <section className="login-card">
        {mode === "setup" ? <SetupForm onUnlocked={beginFlight} brandPlaneRef={brandPlaneRef} /> : <UnlockForm onUnlocked={beginFlight} brandPlaneRef={brandPlaneRef} />}
      </section>
    </div>
  );
}

// ── setup：首次启动设置 PIN ───────────────────────────

function SetupForm({ onUnlocked, brandPlaneRef }: { onUnlocked: () => void; brandPlaneRef: React.RefObject<HTMLImageElement | null> }) {
  const { t } = useLocale();
  const [account, setAccount] = useState("");
  const [pin, setPin] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");

  // Strength hint: 4-7 digits is "Weak", 8 digits is "Fair"
  const strength: "Weak" | "Fair" | null =
    pin.length === 0
      ? null
      : pin.length < 8
        ? "Weak"
        : "Fair";

  const handlePinChange = (value: string) => {
    setPin(value.replace(/\D/g, "").slice(0, 8));
    setError("");
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setError("");
    setNotice("");

    if (!account.trim()) {
      setError(t("enterAccount"));
      return;
    }
    if (!/^\d{4,8}$/.test(pin)) {
      setError(t("pinLength"));
      return;
    }
    setSubmitting(true);
    try {
      // 固定空盐方案：见 lib/ipc.ts 顶部注释的权衡说明（保持与 Rust 4 命令契约同步）。
      const hash = await hashPin(pin, "");
      await setLocalPin(hash, "");
      localStorage.setItem(ACCOUNT_KEY, account.trim());
      onUnlocked();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : t("setupFailed"));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <>
      <div className="login-brand-hero">
        <img ref={brandPlaneRef} src={LOGO_URL} alt="" />
        <span>IndusMukta</span>
      </div>
      <form className="login-form login-form-setup" onSubmit={submit}>
        <div className="compact-login-fields">
        <label className="compact-login-field">
          <input
            type="text"
            autoComplete="username"
            placeholder={t("accountPlaceholder")}
            aria-label={t("account")}
            value={account}
            onChange={(event) => { setAccount(event.target.value); setError(""); }}
            disabled={submitting}
            autoFocus
          />
        </label>
        <label className="compact-login-field compact-login-password">
          <input
            type="password"
            inputMode="numeric"
            maxLength={8}
            autoComplete="new-password"
            placeholder={t("passwordPlaceholder")}
            aria-label={t("password")}
            value={pin}
            onChange={(event) => handlePinChange(event.target.value)}
            disabled={submitting}
          />
          <button className="login-arrow-submit" type="submit" disabled={submitting || !account.trim() || pin.length < 4} aria-label={t("signIn")}>
            {submitting ? <RefreshCw className="spin" size={18} /> : <ArrowRight size={20} />}
          </button>
        </label>
        </div>
        <div className="login-feedback-slot">
          {error ? (
            <div className="login-error">
              <CircleAlert size={14} />
              {error}
            </div>
          ) : notice ? (
            <div className="login-notice">
              <CheckCircle2 size={14} />
              {notice}
            </div>
          ) : null}
        </div>
      </form>
      <div className="login-bottom-options login-bottom-setup">
        <div className="login-bottom-checks">
          <label><input type="checkbox" defaultChecked /> <span>{t("keepSignedIn")}</span></label>
          <label><input type="checkbox" /> <span>{t("autoSignIn")}</span></label>
        </div>
        <div className="login-bottom-links">
          <button type="button" onClick={() => setNotice(t("finishPinSetup"))}>{t("forgotPin")}</button>
          <button type="button" onClick={() => continueWithFlight(onUnlocked)}>{t("createAccount")}</button>
        </div>
        <button type="button" className="login-guest-link" onClick={() => continueWithFlight(onUnlocked)}>
          <LockKeyhole size={15} /> {t("continueGuest")}
        </button>
      </div>
    </>
  );
}

// ── unlock：输入 PIN 解锁 ─────────────────────────────

function UnlockForm({ onUnlocked, brandPlaneRef }: { onUnlocked: () => void; brandPlaneRef: React.RefObject<HTMLImageElement | null> }) {
  const { t } = useLocale();
  const [account, setAccount] = useState(() => localStorage.getItem(ACCOUNT_KEY) || "");
  const [pin, setPin] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [remember, setRemember] = useState(() => getGateRemembered());
  const [attempts, setAttempts] = useState(0);
  const [lockedUntil, setLockedUntil] = useState<number | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const [forgotOpen, setForgotOpen] = useState(false);

  const remaining = lockedUntil ? Math.max(0, Math.ceil((lockedUntil - now) / 1000)) : 0;
  const locked = remaining > 0;

  // 锁定倒计时
  useEffect(() => {
    if (!lockedUntil) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [lockedUntil]);

  // 锁定到期后复位
  useEffect(() => {
    if (lockedUntil && now >= lockedUntil) {
      setLockedUntil(null);
      setAttempts(0);
    }
  }, [lockedUntil, now]);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setError("");
    setNotice("");
    if (locked) return;
    if (!account.trim()) {
      setError(t("enterAccount"));
      return;
    }
    const savedAccount = localStorage.getItem(ACCOUNT_KEY);
    if (savedAccount && savedAccount !== account.trim()) {
      setError(t("incorrectAccount"));
      return;
    }
    if (!/^\d{4,8}$/.test(pin)) {
      setError(t("enterPin"));
      return;
    }

    setSubmitting(true);
    try {
      // 固定空盐方案：见 lib/ipc.ts 顶部注释。
      const ok = await verifyLocalPin(await hashPin(pin, ""));
      if (ok) {
        if (remember) {
          try {
            localStorage.setItem(REMEMBER_KEY, "true");
          } catch {
            /* ignore */
          }
        }
        onUnlocked();
        return;
      }

      const next = attempts + 1;
      setAttempts(next);
      if (next >= MAX_ATTEMPTS) {
        setLockedUntil(Date.now() + LOCKOUT_SECONDS * 1000);
        setError(t("lockout", { count: MAX_ATTEMPTS, seconds: LOCKOUT_SECONDS }));
      } else {
        setError(t("incorrectPin", { count: MAX_ATTEMPTS - next }));
      }
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : t("unlockFailed"));
    } finally {
      setSubmitting(false);
      setPin("");
    }
  };

  return (
    <>
      <div className="login-brand-hero">
        <img ref={brandPlaneRef} src={LOGO_URL} alt="" />
        <span>IndusMukta</span>
      </div>

      <form className="login-form login-form-unlock" onSubmit={submit}>
        <div className="compact-login-fields">
          <label className="compact-login-field">
            <input type="text" value={account} onChange={(event) => { setAccount(event.target.value); setError(""); }} placeholder={t("accountPlaceholder")} aria-label={t("account")} />
          </label>
          <label className="compact-login-field compact-login-password">
            <input
              type="password"
              inputMode="numeric"
              maxLength={8}
              autoComplete="current-password"
              placeholder={t("passwordPlaceholder")}
              aria-label={t("password")}
              value={pin}
              onChange={(event) => {
                setPin(event.target.value.replace(/\D/g, "").slice(0, 8));
                setError("");
              }}
              disabled={locked || submitting}
              autoFocus
            />
            <button
              className="login-arrow-submit"
              type="submit"
              disabled={!account.trim() || !pin || locked || submitting}
              aria-label={t("unlockCor")}
              title={t("unlockCor")}
            >
              {submitting ? <RefreshCw className="spin" size={16} /> : <ArrowRight size={18} />}
            </button>
          </label>
        </div>

        <div className="login-feedback-slot">
          {error ? (
            <div className="login-error">
              <CircleAlert size={14} />
              {error}
            </div>
          ) : notice ? (
            <div className="login-notice">
              <CheckCircle2 size={14} />
              {notice}
            </div>
          ) : null}
        </div>

        {locked && (
          <div className="login-lockout">
            <LockKeyhole size={13} />
            {t("locked", { seconds: remaining })}
          </div>
        )}
      </form>

      <div className="login-bottom-options">
        <div className="login-bottom-checks">
          <label title={t("skipPinNextLaunch")}>
            <input
              type="checkbox"
              checked={remember}
              onChange={(event) => {
                setRemember(event.target.checked);
                if (!event.target.checked) {
                  try {
                    localStorage.removeItem(REMEMBER_KEY);
                  } catch {
                    /* ignore */
                  }
                }
              }}
            />
            <span>{t("keepSignedIn")}</span>
          </label>
          <label><input type="checkbox" /> <span>{t("autoSignIn")}</span></label>
        </div>
        <div className="login-bottom-links">
          <button type="button" onClick={() => setForgotOpen((value) => !value)}>
            {t("forgotPin")}
          </button>
          <button type="button" onClick={() => setForgotOpen(true)}>
            {t("createAccount")}
          </button>
        </div>
        <button type="button" className="login-guest-link" onClick={() => continueWithFlight(onUnlocked)}>
          <LockKeyhole size={15} /> {t("continueGuest")}
        </button>
      </div>

      {forgotOpen && (
        <div className="login-forgot-popover" role="dialog" aria-label={t("forgotPinInfo")}>
          <strong>{t("pinCannotRecover")}</strong>
          <p>
            {t("pinSecurityNote")}
          </p>
          <button type="button" className="login-forgot-close" onClick={() => setForgotOpen(false)}>
            {t("gotIt")}
          </button>
        </div>
      )}
    </>
  );
}


