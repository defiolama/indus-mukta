// 终端右键：不改 TerminalView（无对外 imperative handle），走 xterm 已挂到 DOM
// 的辅助 textarea / 选区层。拿不到节点时调用方应置灰对应项。

export function findXtermHelper(root: HTMLElement | null): HTMLTextAreaElement | null {
  if (!root) return null;
  return root.querySelector("textarea.xterm-helper-textarea");
}

export function xtermHasSelection(root: HTMLElement | null): boolean {
  if (!root) return false;
  const box = root.querySelector(".xterm-selection div");
  if (!(box instanceof HTMLElement)) return false;
  return box.getBoundingClientRect().width > 0 || box.offsetWidth > 0;
}

/** 聚焦 helper 后 execCommand("copy")：xterm 的 copy 监听会把选区写入剪贴板。 */
export function copyXtermSelection(root: HTMLElement | null): boolean {
  const helper = findXtermHelper(root);
  if (!helper) return false;
  helper.focus();
  try {
    return document.execCommand("copy");
  } catch {
    return false;
  }
}

/** 把系统剪贴板文本派发为 paste，走 xterm 已有的 textarea paste → PTY 通道。 */
export async function pasteIntoXterm(root: HTMLElement | null): Promise<boolean> {
  const helper = findXtermHelper(root);
  if (!helper) return false;
  let text = "";
  try {
    text = await navigator.clipboard.readText();
  } catch {
    return false;
  }
  if (!text) return true;
  helper.focus();
  try {
    const data = new DataTransfer();
    data.setData("text/plain", text);
    helper.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }));
    return true;
  } catch {
    try {
      return document.execCommand("insertText", false, text);
    } catch {
      return false;
    }
  }
}

/** 清屏：TerminalView 未暴露 term.clear()；向 helper 发 Ctrl+L（多数 shell 清屏）。 */
export function clearXterm(root: HTMLElement | null): boolean {
  const helper = findXtermHelper(root);
  if (!helper) return false;
  helper.focus();
  return helper.dispatchEvent(
    new KeyboardEvent("keydown", { key: "l", code: "KeyL", ctrlKey: true, bubbles: true, cancelable: true }),
  );
}
