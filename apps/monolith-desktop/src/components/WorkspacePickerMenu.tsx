// WorkspacePickerMenu — Cursor 式「选择工作文件夹」弹窗（精修 §4）
//
// 从 Sidebar 的内联版抽出并增强，侧栏两个触发器与欢迎页 Chat 附属条 / Code
// 工作区 chip 复用同一组件：
//   1. Recents      — basename 主行 + 完整路径次行省略；当前工作区打勾。
//      数据 = localStorage 最近记录 ∪ 后端 workspaces，按最近使用去重排序。
//   2. 项目          — 已注册但未进 Recents 的 workspaces 行。
//   3. 底部操作      — 「打开文件夹」（系统目录选择器）；「添加项目」= 把当前
//      目录登记为后端 workspace（同一 register_workspace，Set Up Workspace 的
//      本轮语义）；无当前目录或已登记时禁用。不做 Connect SSH（无后端，隐藏）。
//
// 同时导出「选文件夹即注册 workspace」的共享链路（精修 §3.2.1）：所有打开
// 文件夹入口（侧栏 / 欢迎页 / 顶栏 / 原生菜单）拿到目录后统一走
// adoptWorkspacePath —— setWorkspacePath + register_workspace 落库 + 回填
// store.activeWorkspaceId；注册失败（如主目录被后端拒绝）toast 提示。

import { useState, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Check, Folder, FolderOpen, FolderPlus } from "lucide-react";
import { listWorkspaces, registerWorkspace } from "../lib/ipc";
import { listRecentFolders, useAppStore } from "../store/app";
import { t as translate, useLocale } from "../lib/i18n";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "./ui/dropdown-menu";

// 路径按 Windows 习惯大小写不敏感比较，忽略尾部分隔符（与 store/app Recents 一致）
function normalizeFolderKey(path: string): string {
  return path.replace(/[\\/]+$/, "").toLowerCase();
}

/** 目录末段（兼容 `\` 与 `/`）；无末段时回退完整路径。 */
export function folderBasename(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** 把路径注册为后端 workspace 并回填 store.activeWorkspaceId。
 * 失败（如主目录被后端拒绝）时 toast 后端错误并返回 null，不抛异常。 */
export async function registerWorkspacePath(path: string): Promise<string | null> {
  try {
    const workspace = await registerWorkspace(path);
    // 注册是异步的：期间用户可能已切换目录，仅在仍是当前目录时回填 id
    const { workspacePath, setActiveWorkspaceId } = useAppStore.getState();
    if (workspacePath && normalizeFolderKey(workspacePath) === normalizeFolderKey(path)) {
      setActiveWorkspaceId(workspace.id);
    }
    return workspace.id;
  } catch (cause) {
    const detail = cause instanceof Error ? cause.message : String(cause);
    useAppStore.getState().notify("error", detail.trim() ? detail : translate("failed"));
    return null;
  }
}

/** 所有「打开 / 选择文件夹」入口的共同链路：设为当前工作目录 + 注册 workspace。 */
export async function adoptWorkspacePath(path: string): Promise<void> {
  useAppStore.getState().setWorkspacePath(path);
  await registerWorkspacePath(path);
}

/** 系统目录选择器 → adoptWorkspacePath；取消选择 / 对话框不可用返回 null。 */
export async function pickWorkspaceFolder(): Promise<string | null> {
  let selected: unknown;
  try {
    selected = await openDialog({ directory: true, multiple: false });
  } catch {
    return null;
  }
  if (typeof selected !== "string") return null;
  await adoptWorkspacePath(selected);
  return selected;
}

/** 建会话 / 发任务前解析当前目录对应的已注册 workspace id：
 * 无当前目录 → null；已有 id 直接用；否则就地注册（upsert，覆盖仅从
 * localStorage 恢复路径的场景）。注册失败已 toast，返回 null 由调用方中止。 */
export async function resolveActiveWorkspaceId(): Promise<string | null> {
  const { workspacePath, activeWorkspaceId } = useAppStore.getState();
  if (!workspacePath) return null;
  if (activeWorkspaceId) return activeWorkspaceId;
  return registerWorkspacePath(workspacePath);
}

function WorkspaceMenuEntry({
  path,
  current,
  onPick,
}: {
  path: string;
  current: boolean;
  onPick: () => void;
}) {
  return (
    <DropdownMenuItem className="workspace-picker-item" title={path} onSelect={onPick}>
      <Folder className="size-4 shrink-0" aria-hidden="true" />
      <span className="workspace-picker-copy">
        <span className="workspace-picker-name">{folderBasename(path)}</span>
        <span className="workspace-picker-path">{path}</span>
      </span>
      {current && <Check className="size-4 shrink-0" aria-hidden="true" />}
    </DropdownMenuItem>
  );
}

export function WorkspacePickerMenu({
  trigger,
  onPicked,
  align = "end",
}: {
  /** 菜单触发器（asChild 透传，须为可接收 ref 的单个元素） */
  trigger: ReactNode;
  /** 文件夹选定并进入注册链路后的附加动作（如侧栏跳回欢迎页） */
  onPicked?: (path: string) => void;
  align?: "start" | "end";
}) {
  const { t } = useLocale();
  const workspacePath = useAppStore((state) => state.workspacePath);
  // localStorage 的最近记录不触发 React 更新：菜单每次打开时 bump 重新读取
  const [menuEpoch, setMenuEpoch] = useState(0);
  const { data: workspaces = [], refetch } = useQuery({
    queryKey: ["workspaces"],
    queryFn: listWorkspaces,
  });

  void menuEpoch;
  const workspaceByKey = new Map(workspaces.map((workspace) => [normalizeFolderKey(workspace.root_path), workspace] as const));
  const seen = new Set<string>();
  const merged: { path: string; lastUsedMs: number }[] = [];
  for (const entry of [
    ...listRecentFolders().map((folder) => ({ path: folder.path, lastUsedMs: folder.last_used_ms })),
    ...workspaces.map((workspace) => ({ path: workspace.root_path, lastUsedMs: workspace.last_used_at_ms })),
  ]) {
    const key = normalizeFolderKey(entry.path);
    if (!key || seen.has(key)) continue;
    seen.add(key);
    merged.push(entry);
  }
  merged.sort((a, b) => b.lastUsedMs - a.lastUsedMs);
  const recents = merged.slice(0, 8);
  // 已注册、且没进 Recents 的工作区单列一个分区（数据来自后端 workspaces）
  const recentKeys = new Set(recents.map((entry) => normalizeFolderKey(entry.path)));
  const otherWorkspaces = workspaces.filter((workspace) => !recentKeys.has(normalizeFolderKey(workspace.root_path)));
  const currentKey = workspacePath ? normalizeFolderKey(workspacePath) : null;
  const isCurrent = (path: string) => currentKey !== null && normalizeFolderKey(path) === currentKey;
  // 「添加项目」（Set Up Workspace 语义）：当前目录未登记时可把它登记为项目
  const currentRegistered = currentKey !== null && workspaceByKey.has(currentKey);

  const pick = (path: string) => {
    void adoptWorkspacePath(path).then(() => onPicked?.(path));
  };
  const openFolder = () => {
    void pickWorkspaceFolder().then((path) => {
      if (path) onPicked?.(path);
    });
  };
  const registerCurrent = () => {
    if (!workspacePath) return;
    pick(workspacePath);
  };

  return (
    // 打开菜单时刷新后端工作区并重读本地记录，Recents 始终反映最新排序
    <DropdownMenu onOpenChange={(open) => { if (open) { void refetch(); setMenuEpoch((epoch) => epoch + 1); } }}>
      <DropdownMenuTrigger asChild>{trigger}</DropdownMenuTrigger>
      <DropdownMenuContent align={align} sideOffset={6} className="sidebar-workspace-menu w-80">
        {recents.length > 0 && <>
          <DropdownMenuLabel>{t("recent")}</DropdownMenuLabel>
          {recents.map((entry) => (
            <WorkspaceMenuEntry key={entry.path} path={entry.path} current={isCurrent(entry.path)} onPick={() => pick(entry.path)} />
          ))}
        </>}
        {otherWorkspaces.length > 0 && <>
          {recents.length > 0 && <DropdownMenuSeparator />}
          <DropdownMenuLabel>{t("projects")}</DropdownMenuLabel>
          {otherWorkspaces.map((workspace) => (
            <WorkspaceMenuEntry key={workspace.id} path={workspace.root_path} current={isCurrent(workspace.root_path)} onPick={() => pick(workspace.root_path)} />
          ))}
        </>}
        {(recents.length > 0 || otherWorkspaces.length > 0) && <DropdownMenuSeparator />}
        <DropdownMenuItem onSelect={openFolder}>
          <FolderOpen className="size-4" aria-hidden="true" />
          <span>{t("openFolder")}</span>
        </DropdownMenuItem>
        <DropdownMenuItem
          disabled={!workspacePath || currentRegistered}
          title={workspacePath ?? undefined}
          onSelect={registerCurrent}
        >
          <FolderPlus className="size-4" aria-hidden="true" />
          <span>{t("newProject")}</span>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
