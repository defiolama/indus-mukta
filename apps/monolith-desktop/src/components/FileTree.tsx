// FileTree — 文件树组件 (P2-001)
//
// 显示工作区文件树，支持展开/折叠、点击打开文件。
// filter 为客户端实时过滤：只作用于已加载节点（不发起额外 IPC），
// 已加载子树中有命中的目录自动展开；命中目录自身的，其子树整体保留。
// 大目录渲染上限：每层默认渲染 RENDER_CAP 条，其余折叠为「显示更多」，
// 避免选中 Home 等巨型目录时一次性渲染上千 DOM 行造成界面卡顿。

import { useState, useEffect, useCallback, memo } from "react";
import { ChevronRight, ChevronDown, Copy, File, Folder, FolderOpen, GitCompare } from "lucide-react";
import { listDirectory, type DirEntry } from "../lib/ipc";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";
import {
  canRevealInExplorer,
  copyToClipboard,
  openInspectorFile,
  relativeToWorkspace,
  revealInExplorer,
} from "./panels/inspectorContextActions";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
  ContextMenuTrigger,
} from "./ui/context-menu";

const RENDER_CAP = 300;
const RENDER_CAP_STEP = 300;

interface TreeNode {
  name: string;
  path: string;
  is_dir: boolean;
}

interface FileTreeProps {
  rootPath: string;
  /** 客户端过滤词（空/空白 = 不过滤） */
  filter?: string;
}

type ChildrenMap = Record<string, DirEntry[] | undefined>;

// 已加载子树中是否存在名称命中；未加载目录不猜测内容（返回 false，等用户展开后再判定）
function subtreeHasMatch(childrenMap: ChildrenMap, query: string, path: string): boolean {
  const entries = childrenMap[path];
  if (!entries) return false;
  return entries.some(
    (entry) =>
      entry.name.toLowerCase().includes(query) ||
      (entry.is_dir && subtreeHasMatch(childrenMap, query, entry.path)),
  );
}

export function FileTree({ rootPath, filter }: FileTreeProps) {
  // 子树集中存放（而非各节点私有 state）：过滤时才能跨层判断“已加载子树是否有命中”。
  const [childrenMap, setChildrenMap] = useState<ChildrenMap>({});
  const [expandedMap, setExpandedMap] = useState<Record<string, boolean>>({ [rootPath]: true });
  const [renderCapMap, setRenderCapMap] = useState<Record<string, number>>({});
  const [rootState, setRootState] = useState<"loading" | "ready" | "failed">("loading");
  const { t } = useLocale();

  const loadChildren = useCallback(async (path: string) => {
    try {
      const entries = await listDirectory(path);
      setChildrenMap((map) => ({ ...map, [path]: entries }));
    } catch {
      setChildrenMap((map) => ({ ...map, [path]: [] }));
    }
  }, []);

  // 根目录加载放 effect（rootPath 变化时重置并重新拉取），不在渲染体内发副作用
  useEffect(() => {
    let disposed = false;
    setChildrenMap({});
    setExpandedMap({ [rootPath]: true });
    setRenderCapMap({});
    setRootState("loading");
    listDirectory(rootPath)
      .then((entries) => {
        if (disposed) return;
        setChildrenMap({ [rootPath]: entries });
        setRootState("ready");
      })
      .catch(() => {
        if (!disposed) setRootState("failed");
      });
    return () => {
      disposed = true;
    };
  }, [rootPath]);

  const toggleDir = useCallback(
    (path: string) => {
      if (childrenMap[path] === undefined) void loadChildren(path);
      setExpandedMap((map) => ({ ...map, [path]: !map[path] }));
    },
    [childrenMap, loadChildren],
  );

  const raiseRenderCap = useCallback((path: string) => {
    setRenderCapMap((map) => ({ ...map, [path]: (map[path] ?? RENDER_CAP) + RENDER_CAP_STEP }));
  }, []);

  if (rootState === "loading") {
    return <div className="p-2 text-xs text-text-muted">{t("loading")}</div>;
  }

  if (rootState === "failed") {
    return <div className="p-2 text-xs text-text-muted">{t("unableLoadDirectory")}</div>;
  }

  const rootNode: TreeNode = {
    name: rootPath.split(/[\\/]/).filter(Boolean).pop() ?? rootPath,
    path: rootPath,
    is_dir: true,
  };

  return (
    <div className="select-none">
      <TreeRootNode
        node={rootNode}
        depth={0}
        query={(filter ?? "").trim().toLowerCase()}
        ancestorMatched={false}
        workspacePath={rootPath}
        childrenMap={childrenMap}
        expandedMap={expandedMap}
        renderCapMap={renderCapMap}
        onToggleDir={toggleDir}
        onRaiseRenderCap={raiseRenderCap}
      />
    </div>
  );
}

interface TreeRowProps {
  node: TreeNode;
  depth: number;
  query: string;
  /** 祖先名称已命中 → 该子树整体可见，不再逐个过滤 */
  ancestorMatched: boolean;
  workspacePath: string;
  childrenMap: ChildrenMap;
  expandedMap: Record<string, boolean>;
  renderCapMap: Record<string, number>;
  onToggleDir: (path: string) => void;
  onRaiseRenderCap: (path: string) => void;
}

const TreeRootNode = memo(function TreeRootNode({ node, depth, query, ancestorMatched, workspacePath, childrenMap, expandedMap, renderCapMap, onToggleDir, onRaiseRenderCap }: TreeRowProps) {
  const { t } = useLocale();
  const showReveal = canRevealInExplorer();

  const children = node.is_dir ? childrenMap[node.path] : undefined;
  // 过滤态：已加载子树有命中的目录自动展开；其余沿用手动展开状态。
  const expanded =
    node.is_dir &&
    ((expandedMap[node.path] ?? false) ||
      (!!query && subtreeHasMatch(childrenMap, query, node.path)));

  const handleClick = useCallback(() => {
    if (node.is_dir) onToggleDir(node.path);
    else openInspectorFile(node.path, "files");
  }, [node, onToggleDir]);

  // 根节点自身不参与命中判断（工作区名与过滤词重合时不应让整棵树旁路过滤）
  const selfMatched = ancestorMatched || (depth > 0 && !!query && node.name.toLowerCase().includes(query));

  // 后端已按「目录优先 + 名称」定序，这里不再重复排序
  const matchedChildren = children
    ?.filter((c) => c.is_dir || !c.name.startsWith("."))
    .filter((c) => {
      if (!query || selfMatched) return true;
      return c.name.toLowerCase().includes(query) || (c.is_dir && subtreeHasMatch(childrenMap, query, c.path));
    });

  // 渲染上限：巨型目录（如 Home）不一次性渲染全部行
  const renderCap = renderCapMap[node.path] ?? RENDER_CAP;
  const visibleChildren = matchedChildren?.slice(0, renderCap);
  const hiddenCount = Math.max(0, (matchedChildren?.length ?? 0) - renderCap);

  return (
    <div>
      <ContextMenu>
        <ContextMenuTrigger asChild>
          <div
            onClick={handleClick}
            className={cn(
              "flex cursor-pointer items-center gap-1 rounded px-1 py-0.5 text-xs hover:bg-bg-hover",
              "text-text-secondary",
            )}
            style={{ paddingLeft: `${depth * 12 + 4}px` }}
          >
            {node.is_dir ? (
              <>
                {expanded ? (
                  <ChevronDown size={12} className="shrink-0 text-text-muted" />
                ) : (
                  <ChevronRight size={12} className="shrink-0 text-text-muted" />
                )}
                {expanded ? (
                  <FolderOpen size={13} className="shrink-0 text-primary" />
                ) : (
                  <Folder size={13} className="shrink-0 text-primary" />
                )}
              </>
            ) : (
              <>
                <span className="w-3 shrink-0" />
                <File size={13} className="shrink-0 text-text-muted" />
              </>
            )}
            <span className="truncate">{node.name}</span>
          </div>
        </ContextMenuTrigger>
        <ContextMenuContent>
          <ContextMenuItem onSelect={handleClick}>
            {node.is_dir ? <FolderOpen /> : <File />} {t("openItem")}
          </ContextMenuItem>
          {!node.is_dir && (
            <ContextMenuItem onSelect={() => openInspectorFile(node.path, "diff")}>
              <GitCompare /> {t("openInDiff")}
            </ContextMenuItem>
          )}
          <ContextMenuSeparator />
          <ContextMenuSub>
            <ContextMenuSubTrigger>
              <Copy /> {t("copy")}
            </ContextMenuSubTrigger>
            <ContextMenuSubContent>
              <ContextMenuItem onSelect={() => copyToClipboard(node.path)}>
                {t("copyPath")}
              </ContextMenuItem>
              <ContextMenuItem onSelect={() => copyToClipboard(relativeToWorkspace(node.path, workspacePath))}>
                {t("copyRelativePath")}
              </ContextMenuItem>
            </ContextMenuSubContent>
          </ContextMenuSub>
          {showReveal && (
            <>
              <ContextMenuSeparator />
              <ContextMenuItem onSelect={() => revealInExplorer(node.path)}>
                <FolderOpen /> {t("revealInExplorer")}
              </ContextMenuItem>
            </>
          )}
        </ContextMenuContent>
      </ContextMenu>

      {expanded && node.is_dir && (
        <div>
          {children === undefined && (
            <div className="py-0.5 text-xs text-text-muted" style={{ paddingLeft: `${(depth + 1) * 12 + 4}px` }}>
              {t("loading")}
            </div>
          )}
          {visibleChildren?.map((child) => (
            <TreeRootNode
              key={child.path}
              node={{
                name: child.name,
                path: child.path,
                is_dir: child.is_dir,
              }}
              depth={depth + 1}
              query={query}
              ancestorMatched={selfMatched}
              workspacePath={workspacePath}
              childrenMap={childrenMap}
              expandedMap={expandedMap}
              renderCapMap={renderCapMap}
              onToggleDir={onToggleDir}
              onRaiseRenderCap={onRaiseRenderCap}
            />
          ))}
          {hiddenCount > 0 && (
            <button
              type="button"
              className="flex w-full cursor-pointer items-center rounded px-1 py-0.5 text-left text-[12px] text-text-muted hover:bg-bg-hover"
              style={{ paddingLeft: `${(depth + 1) * 12 + 20}px` }}
              onClick={() => onRaiseRenderCap(node.path)}
            >
              {t("showMoreResults")} · {Math.min(hiddenCount, RENDER_CAP_STEP)}
            </button>
          )}
        </div>
      )}
    </div>
  );
});
