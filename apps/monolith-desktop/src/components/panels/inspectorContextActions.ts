// 右栏语境化右键菜单的路径 / 打开 / 剪贴板辅助。
// 文件树与 Git 文件行共用：绝对/相对路径、在编辑器或 Diff 中打开、资源管理器揭示。

import { open as openWithShell } from "@tauri-apps/plugin-shell";
import { isTauriRuntime, readFileContent } from "../../lib/ipc";
import { copyText } from "../../lib/utils";
import { useAppStore } from "../../store/app";

export function joinWorkspacePath(root: string, relative: string): string {
  const trimmed = relative.trim();
  if (/^[A-Za-z]:[\\/]/.test(trimmed) || trimmed.startsWith("/") || trimmed.startsWith("\\\\")) return trimmed;
  const sep = root.includes("\\") ? "\\" : "/";
  return `${root.replace(/[\\/]+$/, "")}${sep}${trimmed.replace(/^[\\/]+/, "")}`;
}

export function relativeToWorkspace(absPath: string, workspacePath: string | null): string {
  if (!workspacePath) return absPath;
  const norm = (value: string) => value.replace(/\\/g, "/").replace(/\/+$/, "");
  const absolute = norm(absPath);
  const root = norm(workspacePath);
  if (absolute.length >= root.length && absolute.slice(0, root.length).toLowerCase() === root.toLowerCase()) {
    const rest = absolute.slice(root.length).replace(/^\/+/, "");
    if (!rest) return ".";
    return absPath.includes("\\") ? rest.replace(/\//g, "\\") : rest;
  }
  return absPath;
}

export function parentDirectory(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const idx = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  if (idx <= 0) return trimmed;
  if (/^[A-Za-z]:$/.test(trimmed.slice(0, idx))) return trimmed.slice(0, idx + 1);
  return trimmed.slice(0, idx);
}

export function languageFromPath(path: string): string {
  const ext = (path.split(/[\\/]/).pop() ?? "").split(".").pop()?.toLowerCase() ?? "";
  switch (ext) {
    case "rs": return "rust";
    case "ts":
    case "tsx": return "typescript";
    case "js":
    case "jsx": return "javascript";
    case "json": return "json";
    case "toml": return "toml";
    case "py": return "python";
    case "go": return "go";
    case "md": return "markdown";
    case "css": return "css";
    case "html": return "html";
    case "yaml":
    case "yml": return "yaml";
    case "sql": return "sql";
    case "sh": return "shell";
    default: return "plaintext";
  }
}

export function copyToClipboard(value: string): void {
  void copyText(value).catch((cause) => {
    useAppStore.getState().notify("error", cause instanceof Error ? cause.message : String(cause));
  });
}

/** Tauri 桌面端才有 plugin-shell；浏览器预览隐藏「在资源管理器中显示」。 */
export function canRevealInExplorer(): boolean {
  return isTauriRuntime();
}

export function revealInExplorer(targetPath: string): void {
  const dir = parentDirectory(targetPath);
  void openWithShell(dir).catch((cause) => {
    useAppStore.getState().notify("error", cause instanceof Error ? cause.message : String(cause));
  });
}

/** files = 普通编辑器；diff = 右栏工作台 Monaco Diff（写类跳转同语义的文件侧）。 */
export function openInspectorFile(path: string, mode: "files" | "diff"): void {
  const store = useAppStore.getState();
  const name = path.split(/[\\/]/).pop() ?? path;
  store.setInspectorTab("files");
  if (mode === "diff") store.openDiffReview(path);
  else store.closeDiffReview();
  void readFileContent(path)
    .then((content) => {
      store.openTab({
        id: path,
        path,
        name,
        isDirty: false,
        content,
        originalContent: content,
        language: languageFromPath(path),
      });
    })
    .catch((cause) => {
      store.notify("error", cause instanceof Error ? cause.message : String(cause));
    });
}
