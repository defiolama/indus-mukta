// TerminalView — xterm.js 终端组件 (P2-005)
//
// 使用 xterm.js 渲染，通过 Tauri IPC 与 Rust PTY 通信

import { useEffect, useRef, useState } from "react";
import { Terminal, type ITheme } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { isTauriRuntime, ptyCreate, ptyWrite, ptyResize, ptyKill, onPtyOutput, onPtyExit } from "../lib/ipc";
import { useAppStore } from "../store/app";
import { t } from "../lib/i18n";
import "@xterm/xterm/css/xterm.css";

// ── 终端配色（明暗双主题）────────────────────────────────────────
// xterm 不继承 CSS 变量：不给完整 ITheme（含 ANSI 16 色）就会落到内置的
// 深色调色板，浅色界面上 PSReadLine 的绿/黄输入几乎不可读。背景、前景、
// 光标、选区取应用 tokens（--surface/--foreground/--primary，随 .dark 与
// data-accent 变化）；ANSI 16 色按明暗各自固定为可读色值。

const HEX_COLOR_RE = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;

/** 白底（#ffffff）可读的 ANSI 16 色：普通 8 色对比度 ≥ 4.5:1（绿用深绿
 * #107c10 系），亮色 8 色 ≥ 3:1；white/brightWhite 按浅色主题惯例落灰，
 * 避免白上白不可见。 */
const LIGHT_ANSI: Partial<ITheme> = {
  black: "#1a1a1e",
  red: "#b42318",
  green: "#107c10",
  yellow: "#9a6700",
  blue: "#0550ae",
  magenta: "#a626a4",
  cyan: "#0e7490",
  white: "#56565e",
  brightBlack: "#71717a",
  brightRed: "#d13438",
  brightGreen: "#128a12",
  brightYellow: "#b58500",
  brightBlue: "#2563eb",
  brightMagenta: "#c026d3",
  brightCyan: "#0891b2",
  brightWhite: "#8c8c94",
};

/** 暗底（#121215）可读的 ANSI 16 色；black 按深色主题惯例贴近背景。 */
const DARK_ANSI: Partial<ITheme> = {
  black: "#26262a",
  red: "#e06c75",
  green: "#98c379",
  yellow: "#e5c07b",
  blue: "#61afef",
  magenta: "#c678dd",
  cyan: "#56b6c2",
  white: "#dcdcde",
  brightBlack: "#76767f",
  brightRed: "#f0888f",
  brightGreen: "#b0e096",
  brightYellow: "#f2d49b",
  brightBlue: "#8dc3f7",
  brightMagenta: "#d99aea",
  brightCyan: "#7fd1dc",
  brightWhite: "#f4f4f5",
};

/** 读 tokens 里的十六进制色；变量缺失或非 hex（jsdom、异常主题）时用兜底值。 */
function readCssColor(styles: CSSStyleDeclaration, name: string, fallback: string): string {
  const value = styles.getPropertyValue(name).trim();
  return HEX_COLOR_RE.test(value) ? value : fallback;
}

/** #rgb / #rrggbb 追加透明度通道（xterm 支持 #rrggbbaa）。 */
function withAlpha(hex: string, alphaHex: string): string {
  const full = hex.length === 4 ? `#${hex[1]}${hex[1]}${hex[2]}${hex[2]}${hex[3]}${hex[3]}` : hex;
  return `${full}${alphaHex}`;
}

/** 应用当前是否为暗色：以 <html class="dark"> 为准。store 的 "system" 最终
 * 也落到这个类（store/app.ts applyTheme），据此判断与界面实际渲染永远一致。 */
export function isAppThemeDark(): boolean {
  return document.documentElement.classList.contains("dark");
}

/** 组装 xterm 主题：浅色 = 深前景浅背景，深色 = 浅前景深背景；
 * 光标同前景，选区用半透明主色（不遮盖选中文字本色）。 */
export function buildTerminalTheme(isDark: boolean): ITheme {
  const styles = getComputedStyle(document.documentElement);
  const surface = readCssColor(styles, "--surface", isDark ? "#121215" : "#ffffff");
  const foreground = readCssColor(styles, "--foreground", isDark ? "#ededee" : "#111113");
  const primary = readCssColor(styles, "--primary", isDark ? "#d4af37" : "#b08d1e");
  return {
    background: surface,
    foreground,
    cursor: foreground,
    cursorAccent: surface,
    selectionBackground: withAlpha(primary, isDark ? "5c" : "4d"),
    ...(isDark ? DARK_ANSI : LIGHT_ANSI),
  };
}

let terminalCounter = 0;

export function TerminalView() {
  const containerRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const sessionIdRef = useRef<string>("");
  const previewLineRef = useRef("");
  // 后端解析出的真实 shell 与工作目录(pty_create 返回),用于工具栏标题。
  const [sessionTitle, setSessionTitle] = useState<string | null>(null);
  const workspacePath = useAppStore((s) => s.workspacePath);

  useEffect(() => {
    if (!containerRef.current) return;

    const id = `term-${++terminalCounter}`;
    sessionIdRef.current = id;

    const term = new Terminal({
      fontSize: 13,
      fontFamily: "JetBrains Mono, Menlo, monospace",
      lineHeight: 1.25,
      cursorBlink: true,
      scrollback: 3000,
      allowTransparency: true,
      theme: buildTerminalTheme(isAppThemeDark()),
    });

    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.loadAddon(new WebLinksAddon());
    term.open(containerRef.current);
    fitAddon.fit();
    term.focus();

    termRef.current = term;
    fitRef.current = fitAddon;

    const desktopRuntime = isTauriRuntime();
    const previewPrompt = () => `PS ${workspacePath ?? "E:\\Monolith"}> `;
    let unlistenOutput: Promise<() => void> | undefined;
    let unlistenExit: Promise<() => void> | undefined;

    if (desktopRuntime) {
      // 监听输出
      unlistenOutput = onPtyOutput(id, (data) => {
        term.write(data);
      });

      // 监听退出
      unlistenExit = onPtyExit(id, () => {
        term.writeln(`\r\n\x1b[33m[${t("terminalExited")}]\x1b[0m`);
      });
    } else {
      // 内部浏览器预览没有 Tauri PTY，但终端仍保持可聚焦、可输入，方便验收布局。
      // 桌面端则完全走上面的真实 PowerShell PTY，不使用这段预览行为。
      previewLineRef.current = "";
      term.write(previewPrompt());
    }

    // 监听输入：桌面端写入真实 PTY；浏览器预览提供最小的本地回显和提示符。
    const inputDisposable = term.onData((data) => {
      if (desktopRuntime) {
        ptyWrite(id, data).catch(() => {});
        return;
      }

      for (const char of data) {
        if (char === "\r" || char === "\n") {
          const command = previewLineRef.current.trim();
          term.write("\r\n");
          if (command === "clear" || command === "cls") {
            term.clear();
          } else if (command === "pwd" || command.toLowerCase() === "get-location") {
            term.writeln(workspacePath ?? "E:\\Monolith");
          } else if (command.toLowerCase().startsWith("echo ")) {
            term.writeln(command.slice(5));
          } else if (command) {
            term.writeln(`Preview: ${command}`);
          }
          previewLineRef.current = "";
          term.write(previewPrompt());
        } else if (char === "\u007f" || char === "\b") {
          if (previewLineRef.current.length > 0) {
            previewLineRef.current = previewLineRef.current.slice(0, -1);
            term.write("\b \b");
          }
        } else if (char >= " ") {
          previewLineRef.current += char;
          term.write(char);
        }
      }
    });

    // 监听 resize
    const resizeDisposable = term.onResize(({ cols, rows }) => {
      if (desktopRuntime) ptyResize(id, cols, rows).catch(() => {});
    });

    // 监听容器 resize
    const resizeObserver = new ResizeObserver(() => {
      // xterm may receive one final observer callback while the panel is being
      // removed or the browser viewport is changing. Ignore that stale tick.
      if (termRef.current !== term || !term.element || !containerRef.current?.isConnected) return;
      try {
        fitAddon.fit();
      } catch {
        // The terminal is already tearing down; there is nothing left to fit.
      }
    });
    resizeObserver.observe(containerRef.current);

    let disposed = false;
    if (desktopRuntime && unlistenOutput && unlistenExit) {
      // 先完成事件订阅，再创建 PTY，避免 PowerShell 首次提示符在订阅建立前丢失。
      void Promise.all([unlistenOutput, unlistenExit]).then(() =>
        ptyCreate(id, workspacePath ?? undefined, term.cols, term.rows)
          .then((info) => {
            if (!disposed) setSessionTitle(`${info.shell} — ${info.cwd}`);
          })
          .catch((cause) => {
            // shell 启动失败不弹窗：错误作为内联行写进终端。
            if (disposed) return;
            const detail = cause instanceof Error ? cause.message : String(cause);
            term.writeln(`\x1b[31m${t("terminalSpawnFailed")}: ${detail}\x1b[0m`);
          }),
      );
    }

    return () => {
      disposed = true;
      inputDisposable.dispose();
      resizeDisposable.dispose();
      resizeObserver.disconnect();
      termRef.current = null;
      fitRef.current = null;
      unlistenOutput?.then((f) => f());
      unlistenExit?.then((f) => f());
      if (desktopRuntime) ptyKill(id).catch(() => {});
      term.dispose();
    };
  }, [workspacePath]);

  // 主题/强调色切换即时换肤：监听 <html> 的 class（.dark）与 data-accent，
  // 只改 options.theme（xterm 5 运行时生效），不重建终端 —— PTY 会话与
  // 滚动缓冲区全部存活。主题不再进入上方挂载 effect 的依赖，正是为了避免
  // 切主题时销毁并重建正在运行的 shell。
  useEffect(() => {
    const observer = new MutationObserver(() => {
      const term = termRef.current;
      if (term) term.options.theme = buildTerminalTheme(isAppThemeDark());
    });
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "data-accent"] });
    return () => observer.disconnect();
  }, []);

  return (
    <div className="terminal-view-shell">
      <div className="terminal-view-toolbar">
        <div className="terminal-view-title">
          <strong>{sessionTitle ?? "PowerShell"}</strong>
        </div>
      </div>
      <div ref={containerRef} className="terminal-view-container" tabIndex={0} aria-label="Terminal input" />
    </div>
  );
}
