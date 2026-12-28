// 全局自定义右键菜单（含 WebView2 默认菜单屏蔽）
//
// installGlobalContextMenuGuard()：在 document 冒泡阶段统一接管 contextmenu，
// 任何环境（含 tauri dev）都不再出现 WebView2 默认菜单（后退/刷新/另存为/打印等）。
// 分派规则：
// - event.defaultPrevented 为 true → 直接放行：应用内 Radix ContextMenu（如侧栏
//   会话行）挂在 React 合成事件（#root）上，先于本 document 监听触发并已
//   preventDefault。也因此这里必须用冒泡而非 capture 阶段——提前 preventDefault
//   会让 Radix 的 composeEventHandlers 因 defaultPrevented 跳过打开逻辑。
// - 可编辑元素（input / textarea / contenteditable）→ 屏蔽默认菜单后派发
//   OPEN_EVENT，由 <AppContextMenu>（App.tsx 根部常驻）在光标处弹出
//   剪切/复制/粘贴/全选菜单。
// - 其余区域 → 仅屏蔽，不弹任何菜单（对齐 Cursor：空白处右键无反应）。
//   DEV 下「右键检查元素」随之不可用，调试请用快捷键打开 DevTools。

import { ClipboardPaste, Copy, Scissors, TextSelect } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useLocale } from "../lib/i18n";
import { copyText } from "../lib/utils";

/** 可编辑目标：原生输入控件，或 contenteditable 区域 */
type EditableElement = HTMLInputElement | HTMLTextAreaElement | HTMLElement;

interface OpenDetail {
  x: number;
  y: number;
  /** 可编辑目标；右栏空白兜底时为 null，仅复制当前选区。 */
  target: EditableElement | null;
}

const OPEN_EVENT = "monolith-editable-contextmenu";

/** 视口边缘留白（菜单贴边时与窗口边的最小间距） */
const EDGE_GAP = 4;

function isNativeField(el: EditableElement): el is HTMLInputElement | HTMLTextAreaElement {
  return el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement;
}

/** 可编辑目标：input / textarea / contenteditable（含 disabled 控件返回 null） */
export function isEditableContextTarget(raw: EventTarget | null): boolean {
  return resolveEditable(raw) !== null;
}

/** 在光标处打开全局剪贴板菜单；target 不可编辑时仅复制选区可用。 */
export function openClipboardContextMenu(x: number, y: number, rawTarget: EventTarget | null): void {
  window.dispatchEvent(
    new CustomEvent<OpenDetail>(OPEN_EVENT, {
      detail: { x, y, target: resolveEditable(rawTarget) },
    }),
  );
}

/** 从 contextmenu 事件目标解析可编辑元素；不可编辑（含 disabled 控件）返回 null */
function resolveEditable(raw: EventTarget | null): EditableElement | null {
  if (!(raw instanceof HTMLElement)) return null;
  const field = raw.closest("input, textarea");
  if (field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement) {
    return field.disabled ? null : field;
  }
  // isContentEditable 含祖先链继承语义（可命中 contenteditable 区域内的子元素）
  return raw.isContentEditable ? raw : null;
}

/** 目标内当前是否存在非空选区（决定剪切/复制是否可用） */
function hasSelectedText(el: EditableElement): boolean {
  if (isNativeField(el)) {
    // number / email 等类型访问 selectionStart 会抛 InvalidStateError → 视为无选区
    try {
      return el.selectionStart !== null && el.selectionStart !== el.selectionEnd;
    } catch {
      return false;
    }
  }
  const selection = window.getSelection();
  return selection !== null && !selection.isCollapsed;
}

/** 由 main.tsx 在应用启动时调用一次（早于 React 挂载，保证全程无默认菜单） */
export function installGlobalContextMenuGuard(): void {
  document.addEventListener("contextmenu", (event) => {
    if (event.defaultPrevented) return; // 应用内 Radix 菜单已接管
    event.preventDefault();
    const target = resolveEditable(event.target);
    if (!target) return; // 非可编辑区域：只屏蔽，不弹菜单
    window.dispatchEvent(
      new CustomEvent<OpenDetail>(OPEN_EVENT, {
        detail: { x: event.clientX, y: event.clientY, target },
      }),
    );
  });
}

interface MenuState extends OpenDetail {
  canCut: boolean;
  canCopy: boolean;
  canPaste: boolean;
}

// ── 剪贴板右键菜单 ────────────────────────────────────
// 结构沿用 .top-popover 按钮行；观感由 .app-context-menu 对齐 Radix ContextMenu
// （30px 行 / 13px 字 / 14px 图标槽 / 200–230px / popover token，见 index.css）。

export function AppContextMenu() {
  const { t } = useLocale();
  const [menu, setMenu] = useState<MenuState | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);

  // 打开：接收全局守卫或右栏兜底派发的事件，按目标状态计算各项可用性
  useEffect(() => {
    const onOpen = (event: Event) => {
      const { x, y, target } = (event as CustomEvent<OpenDetail>).detail;
      if (!target) {
        const selection = window.getSelection();
        const selected = selection !== null && !selection.isCollapsed;
        setMenu({ x, y, target: null, canCut: false, canCopy: selected, canPaste: false });
        return;
      }
      const readOnly = isNativeField(target) && target.readOnly;
      const selected = hasSelectedText(target);
      setMenu({ x, y, target, canCut: selected && !readOnly, canCopy: selected, canPaste: !readOnly });
    };
    window.addEventListener(OPEN_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_EVENT, onOpen);
  }, []);

  // 关闭：外部按下（含右键，随后守卫可能在新位置重开）、Escape、滚动、窗口变化、失焦
  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(null);
    const onPointerDown = (event: PointerEvent) => {
      if (!menuRef.current?.contains(event.target as Node)) close();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation(); // 只关本菜单，不透传给底下的弹层/编辑器
      close();
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    document.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    window.addEventListener("blur", close);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      document.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
      window.removeEventListener("blur", close);
    };
  }, [menu]);

  // 视口边缘处理：右/下放不下时翻转到光标另一侧，仍越界则贴边收敛（绘制前完成，无闪跳）
  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!menu || !el) return;
    const rect = el.getBoundingClientRect();
    let x = menu.x;
    let y = menu.y;
    if (x + rect.width > window.innerWidth - EDGE_GAP) x = menu.x - rect.width;
    if (y + rect.height > window.innerHeight - EDGE_GAP) y = menu.y - rect.height;
    x = Math.max(EDGE_GAP, Math.min(x, window.innerWidth - rect.width - EDGE_GAP));
    y = Math.max(EDGE_GAP, Math.min(y, window.innerHeight - rect.height - EDGE_GAP));
    if (x !== menu.x || y !== menu.y) setMenu({ ...menu, x, y });
  }, [menu]);

  if (!menu) return null;
  const { target } = menu;

  // 各操作前提：菜单按下不夺焦（容器 onPointerDown preventDefault），目标的焦点与
  // 选区在点击菜单项时仍保持原样；defensive focus() 兜底右键未聚焦的场景。
  const runCut = () => {
    setMenu(null);
    if (!target?.isConnected) return;
    target.focus();
    document.execCommand("cut"); // 派发 input 事件，React 受控输入随之同步
  };
  const runCopy = () => {
    setMenu(null);
    if (target) {
      if (!target.isConnected) return;
      target.focus();
      document.execCommand("copy");
      return;
    }
    const selection = window.getSelection();
    if (selection && !selection.isCollapsed) {
      void copyText(selection.toString()).catch(() => undefined);
    }
  };
  const runPaste = () => {
    setMenu(null);
    if (!target) return;
    void navigator.clipboard
      .readText()
      .then((text) => {
        if (!text || !target.isConnected) return;
        target.focus();
        // execCommand("insertText") 替换选区并派发 input 事件（React state 同步）；
        // 个别控件返回 false 时兜底：setRangeText + 手动派发 input
        if (!document.execCommand("insertText", false, text) && isNativeField(target)) {
          const start = target.selectionStart ?? target.value.length;
          const end = target.selectionEnd ?? start;
          target.setRangeText(text, start, end, "end");
          target.dispatchEvent(new InputEvent("input", { bubbles: true, data: text, inputType: "insertText" }));
        }
      })
      .catch(() => undefined); // 剪贴板不可读（权限拒绝/非文本内容）：静默放弃
  };
  const runSelectAll = () => {
    setMenu(null);
    if (!target?.isConnected) return;
    target.focus();
    if (isNativeField(target)) {
      try {
        target.select();
      } catch {
        /* 个别 input 类型不支持全选：忽略 */
      }
    } else {
      document.execCommand("selectAll"); // 焦点在 contenteditable 内时只选中该区域
    }
  };

  return createPortal(
    <div
      ref={menuRef}
      role="menu"
      className="top-popover app-context-menu"
      style={{ left: menu.x, top: menu.y }}
      onPointerDown={(event) => event.preventDefault()}
    >
      <button type="button" role="menuitem" disabled={!menu.canCut} onClick={runCut}>
        <Scissors aria-hidden="true" />
        {t("cut")}
      </button>
      <button type="button" role="menuitem" disabled={!menu.canCopy} onClick={runCopy}>
        <Copy aria-hidden="true" />
        {t("copy")}
      </button>
      <button type="button" role="menuitem" disabled={!menu.canPaste} onClick={runPaste}>
        <ClipboardPaste aria-hidden="true" />
        {t("paste")}
      </button>
      <div className="top-popover-sep" />
      <button type="button" role="menuitem" disabled={!target} onClick={runSelectAll}>
        <TextSelect aria-hidden="true" />
        {t("selectAll")}
      </button>
    </div>,
    document.body,
  );
}
