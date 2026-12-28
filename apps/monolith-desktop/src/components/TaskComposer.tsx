import { routeDisplayName } from "../lib/indusRoutes";
﻿// TaskComposer — Chat / Code / Session 共享的任务输入组件
//
// - mode="chat" | "code" 控制外壳形态；variant="welcome" | "session" 控制停靠布局
// - 欢迎形态为「输入行在上、控件行在下」的双行结构（对照 Claude Code 参考稿）
// - Session 停靠形态默认收敛为紧凑单行 [+][输入][模型][发送]（对照 Cursor follow-up 输入条）；
//   聚焦 / 内容非空 / 有附件时加 .is-expanded 还原双行并露出次级控件（权限 / 思考 / 上下文圆环 / 附件行）
// - Enter 发送 / Shift+Enter 换行 / IME 组合输入期间不误发
// - Shift+Tab（或点击计划胶囊）在 plan/ask 权限模式间切换（仅装配方传入回调时生效）
// - 发送按钮圆形，流式期间原位切换为停止按钮
// - 模型选择器显示后端品牌 SVG（受信注册表）+ 显示名；未识别品牌回退通用模型图标
// - Code 欢迎形态：headerRow（作用域 chips）在卡片上方，leading/trailing 控件在卡片下方
// - Chat 欢迎形态：attachedRow 为卡片连体附属条（卡内底部、分隔线之下）
// - 行首 `/` 弹出真实 slash 命令；`@` 补全 file/folder/symbol
//   （控件行原有的协作 / MCP / Skills 三枚芯片已按用户反馈移除，/skill、/mcp 命令不受影响）

import { memo, useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { ArrowUp, Check, ChevronDown, Code, FileText, Folder, Paperclip, Plus, Square, X } from "lucide-react";
import {
  extractSymbols,
  listProviderBrands,
  searchFiles,
  type Provider,
  type ProviderBrand,
  type Symbol as SymbolInfo,
} from "../lib/ipc";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";
import { useAppStore } from "../store/app";
import { ModelIcon, resolveModelBrand } from "./ai/ModelIcon";
import { ModelInfoPopover, type ComposerContextUsage } from "./ModelInfoPopover";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "./ui/dropdown-menu";

export interface ComposerModelOption {
  id: string;
  display_name: string;
  provider_id?: string;
  model_key?: string;
  /** 模型上下文窗口（tokens）；欢迎页无会话用量时用它渲染「0 / N · 0%」兜底 */
  context_window_tokens?: number | null;
}

/** 品牌 SVG 来自后端受信注册表（Rust 侧已清洗），才允许 innerHTML 渲染 */
export function BrandIcon({ brand, fallbackId, fallbackName, size = 15, className }: {
  brand: ProviderBrand | null | undefined;
  fallbackId: string;
  fallbackName?: string;
  size?: number;
  className?: string;
}) {
  if (brand?.icon_svg) {
    return (
      <span
        className={cn("composer-brand-icon", className)}
        style={{ width: size, height: size }}
        aria-hidden="true"
        dangerouslySetInnerHTML={{ __html: brand.icon_svg }}
      />
    );
  }
  return (
    <span className={cn("composer-brand-icon", className)} style={{ width: size, height: size }} aria-hidden="true">
      <ModelIcon modelId={fallbackId} displayName={fallbackName} />
    </span>
  );
}

/** 「自动」路由的图标槽：文字徽标 Auto，替代品牌图标兜底的「--」（用户反馈） */
function AutoGlyph() {
  return <span className="composer-auto-glyph" aria-hidden="true">Auto</span>;
}

export function useProviderBrands(): ProviderBrand[] {
  const { data = [] } = useQuery({
    queryKey: ["provider-brands"],
    queryFn: listProviderBrands,
    staleTime: 5 * 60_000,
    retry: false,
  });
  return data;
}

export function brandForProvider(provider: Provider | undefined, brands: ProviderBrand[]): ProviderBrand | null {
  if (!provider?.brand_id) return null;
  return brands.find((brand) => brand.id === provider.brand_id) ?? null;
}

/** 前端哨兵：不是后端模型 id。选中后由发送方省略 model_id。 */
export const AUTO_MODEL_ID = "__auto__";

type MentionKind = "file" | "folder" | "symbol";

type MentionHit =
  | { id: string; kind: "file" | "folder"; name: string; path: string }
  | { id: string; kind: "symbol"; name: string; path: string; line: number; symbolKind: string };

const SLASH_COMMANDS = [
  { id: "plan", insert: "/plan", labelKey: "permissionPlan", page: null },
  { id: "skill", insert: "/skill", labelKey: "skills", page: "skills" as const },
  { id: "mcp", insert: "/mcp", labelKey: "mcpServers", page: "integrations" as const },
  { id: "fork", insert: "/fork", labelKey: "forkChat", page: null },
  { id: "compact", insert: "/compact", labelKey: "compacted", page: null },
] as const;

function slashAtCursor(value: string, cursor: number): { start: number; query: string } | null {
  const before = value.slice(0, cursor);
  const match = before.match(/(?:^|\n)(\/[^\s]*)$/);
  if (!match) return null;
  return { start: before.length - match[1].length, query: match[1].slice(1) };
}

function mentionAtCursor(value: string, cursor: number): {
  start: number;
  query: string;
  explicitKind: MentionKind | null;
  tokenLength: number;
} | null {
  const before = value.slice(0, cursor);
  const match = before.match(/(?:^|[\s])(@(?:file|folder|symbol)(?:[:\s][^\n]*)?|@[^\s]*)$/i);
  if (!match) return null;
  const token = match[1];
  const start = before.length - token.length;
  const raw = token.slice(1);
  const exact = /^(file|folder|symbol)$/i.exec(raw);
  if (exact) {
    return { start, query: "", explicitKind: exact[1].toLowerCase() as MentionKind, tokenLength: token.length };
  }
  const prefixed = /^(file|folder|symbol)[:\s](.*)$/i.exec(raw);
  if (prefixed) {
    return {
      start,
      query: prefixed[2],
      explicitKind: prefixed[1].toLowerCase() as MentionKind,
      tokenLength: token.length,
    };
  }
  return { start, query: raw, explicitKind: null, tokenLength: token.length };
}

/** 模型选择器：品牌 SVG + 显示名，按 Provider 分组；顶部固定 Auto。
 *  open/onOpenChange 传入后为受控弹层（芯片分区与信息面板共用同一打开入口）；
 *  trigger 可替换默认触发按钮（分区芯片的尾部箭头）。 */
export function ModelSelectMenu({
  models,
  providers,
  selectedModelId,
  onSelect,
  onConfigure,
  triggerClassName,
  open,
  onOpenChange,
  trigger,
}: {
  models: ComposerModelOption[];
  providers: Provider[];
  selectedModelId: string | null;
  onSelect: (id: string) => void;
  onConfigure?: () => void;
  triggerClassName?: string;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  trigger?: ReactNode;
}) {
  const { t } = useLocale();
  const brands = useProviderBrands();
  const providerById = new Map(providers.map((provider) => [provider.id, provider]));
  const groups = new Map<string, ComposerModelOption[]>();
  for (const model of models) {
    const key = model.provider_id ?? "other";
    groups.set(key, [...(groups.get(key) ?? []), model]);
  }
  const isAutoSelected = false;
  const autoLabel = t("permissionAuto");
  const selected = isAutoSelected ? undefined : (models.find((model) => model.id === selectedModelId) ?? models[0]);
  const selectedProvider = selected?.provider_id ? providerById.get(selected.provider_id) : undefined;
  const checkedId = isAutoSelected ? AUTO_MODEL_ID : (selectedModelId ?? models[0]?.id);

  return (
    <DropdownMenu open={open} onOpenChange={onOpenChange}>
      <DropdownMenuTrigger asChild>
        {trigger ?? (
          <button type="button" className={cn("monolith-model-chip", triggerClassName)} aria-label={t("chooseModel")}>
            {isAutoSelected ? <AutoGlyph /> : (
              <BrandIcon
                brand={selected ? resolveModelBrand(`${selected.model_key ?? selected.id} ${selected.display_name}`, selectedProvider, brands) : null}
                fallbackId={selected ? `${selectedProvider?.name ?? ""}-${selected.model_key ?? selected.id}` : AUTO_MODEL_ID}
                fallbackName={selected?.display_name}
              />
            )}
            <span>{isAutoSelected ? autoLabel : (selected?.display_name ?? t("noModel"))}</span>
            <ChevronDown size={12} />
          </button>
        )}
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="monolith-composer-menu max-h-72 w-64 overflow-auto">
        {groups.size === 0 ? (
          onConfigure ? (
            <>
              <DropdownMenuSeparator />
              <DropdownMenuItem className="monolith-composer-menu-item" onSelect={onConfigure}>
                {t("modelConfiguration")}
              </DropdownMenuItem>
            </>
          ) : null
        ) : (
          [...groups.entries()].map(([providerId, group]) => {
            const provider = providerById.get(providerId);
            return (
              <div key={providerId}>
                <DropdownMenuSeparator />
                <DropdownMenuLabel className="monolith-composer-menu-label">
                  {routeDisplayName(provider?.name) ?? t("other")}
                </DropdownMenuLabel>
                {group.map((model) => (
                  <DropdownMenuItem key={model.id} className="monolith-composer-menu-item" onSelect={() => onSelect(model.id)}>
                    <BrandIcon
                      brand={resolveModelBrand(`${model.model_key ?? model.id} ${model.display_name}`, provider, brands)}
                      fallbackId={`${provider?.name ?? ""}-${model.model_key ?? model.id}`}
                      fallbackName={model.display_name}
                      size={14}
                    />
                    <span className="truncate">{model.display_name}</span>
                    {model.id === checkedId && <Check size={13} className="ml-auto" />}
                  </DropdownMenuItem>
                ))}
              </div>
            );
          })
        )}
        {groups.size > 0 && onConfigure && <><DropdownMenuSeparator /><DropdownMenuItem onSelect={onConfigure}>Configure routes</DropdownMenuItem></>}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** 分区模型芯片（参考 OpenCode 触发器形态）：
 *  主体（图标 + 模型名 + 灰色能力后缀）→ 信息面板；尾部箭头 → 模型选择菜单。
 *  两个按钮在同一视觉芯片内、可分别聚焦；memo 化避免会话页流式期间重渲染。 */
const ComposerModelChip = memo(function ComposerModelChip({
  models,
  providers,
  selectedModelId,
  onSelectModel,
  onConfigureModels,
  variantClassName,
  contextUsage,
  onCompactContext,
}: {
  models: ComposerModelOption[];
  providers: Provider[];
  selectedModelId: string | null;
  onSelectModel: (id: string) => void;
  onConfigureModels?: () => void;
  variantClassName?: string;
  contextUsage?: ComposerContextUsage;
  onCompactContext?: () => void;
}) {
  const { t } = useLocale();
  const brands = useProviderBrands();
  const thinkingEnabled = useAppStore((state) => state.thinkingEnabled);
  const thinkingEffort = useAppStore((state) => state.thinkingEffort);
  const [infoOpen, setInfoOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);

  const providerById = useMemo(() => new Map(providers.map((provider) => [provider.id, provider])), [providers]);
  const isAutoSelected = false;
  const autoLabel = t("permissionAuto");
  const selected = isAutoSelected ? undefined : (models.find((model) => model.id === selectedModelId) ?? models[0]);
  const selectedProvider = selected?.provider_id ? providerById.get(selected.provider_id) : undefined;
  const displayName = isAutoSelected ? autoLabel : (selected?.display_name ?? t("noModel"));
  const brand = selected ? resolveModelBrand(`${selected.model_key ?? selected.id} ${selected.display_name}`, selectedProvider, brands) : null;

  // 信息面板的模型/Provider 行 → 关面板后下一拍再开模型菜单，避免两个弹层争抢焦点
  const openModelMenu = useCallback(() => {
    setInfoOpen(false);
    window.setTimeout(() => setMenuOpen(true), 0);
  }, []);

  // 未传 contextUsage（欢迎页 / 会话首条消息前）时兜底全 0 用量：
  // 分母取所选模型的 context_window_tokens，保证面板始终显示完整的上下文窗口分段。
  const effectiveContextUsage = useMemo<ComposerContextUsage>(
    () => contextUsage ?? { usedTokens: 0, windowTokens: selected?.context_window_tokens ?? null, breakdown: null },
    [contextUsage, selected],
  );

  return (
    <div className={cn("monolith-model-chip", "monolith-model-chip-split", variantClassName)}>
      <ModelInfoPopover
        open={infoOpen}
        onOpenChange={setInfoOpen}
        providerName={routeDisplayName(selectedProvider?.name) ?? (isAutoSelected ? autoLabel : t("other"))}
        providerIcon={
          isAutoSelected ? <AutoGlyph /> : (
            <BrandIcon
              brand={brand}
              fallbackId={selected ? `${selectedProvider?.name ?? ""}-${selected.model_key ?? selected.id}` : AUTO_MODEL_ID}
              fallbackName={selected?.display_name}
              size={14}
            />
          )
        }
        modelName={displayName}
        onOpenModelMenu={openModelMenu}
        contextUsage={effectiveContextUsage}
        onCompactContext={onCompactContext}
        trigger={
          <button type="button" className="monolith-model-chip-main" aria-label={t("modelInfo")} title={t("modelInfo")}>
            {isAutoSelected ? <AutoGlyph /> : (
              <BrandIcon
                brand={brand}
                fallbackId={selected ? `${selectedProvider?.name ?? ""}-${selected.model_key ?? selected.id}` : AUTO_MODEL_ID}
                fallbackName={selected?.display_name}
              />
            )}
            <span className="monolith-model-chip-name">{displayName}</span>
            {thinkingEnabled && <span className="monolith-model-chip-effort">{t(`${thinkingEffort}Effort`)}</span>}
          </button>
        }
      />
      <ModelSelectMenu
        models={models}
        providers={providers}
        selectedModelId={selectedModelId}
        onSelect={onSelectModel}
        onConfigure={onConfigureModels}
        open={menuOpen}
        onOpenChange={setMenuOpen}
        trigger={
          <button type="button" className="monolith-model-chip-arrow" aria-label={t("chooseModel")} title={t("chooseModel")}>
            <ChevronDown size={12} />
          </button>
        }
      />
    </div>
  );
});

export interface TaskComposerProps {
  mode: "chat" | "code";
  variant: "welcome" | "session";
  value: string;
  onValueChange: (value: string) => void;
  onSend: () => void;
  onStop?: () => void;
  isStreaming?: boolean;
  disabled?: boolean;
  canSend: boolean;
  /** 发送被禁用的原因提示（如「请先选择或打开一个文件夹」，P1 无文件夹禁发）；
   * 仅在按钮不可用时替换 title/aria 文案，不改变禁用逻辑本身 */
  sendDisabledReason?: string;
  placeholder: string;
  autoFocus?: boolean;
  attachments: { id: string; label: string }[];
  onRemoveAttachment: (id: string) => void;
  onAttach: () => void;
  models: ComposerModelOption[];
  providers: Provider[];
  selectedModelId: string | null;
  onSelectModel: (id: string) => void;
  onConfigureModels?: () => void;
  /** 模型信息面板的上下文窗口数据（Session 页传入；缺省时面板只显示三行设置项） */
  contextUsage?: ComposerContextUsage;
  /** 信息面板底部「压缩上下文」动作；缺省时隐藏该行 */
  onCompactContext?: () => void;
  /** 作用域行（Code 欢迎形态的工作区 / 分支 / Local chips），渲染在卡片上方 */
  headerRow?: ReactNode;
  /** Composer 上方的上下文条（Session 的 token 信息） */
  contextBar?: ReactNode;
  /** 控件行左侧附加控件（如权限模式菜单；Code 欢迎形态移到卡片下方一行） */
  leadingControls?: ReactNode;
  /** 控件行右侧附加控件（如思考力度菜单；Code 欢迎形态移到卡片下方一行） */
  trailingControls?: ReactNode;
  /** Chat 欢迎形态的附属行（“在项目或文件夹中工作”），渲染为卡片连体底条 */
  attachedRow?: ReactNode;
  /** 当前是否处于 plan 权限模式（计划胶囊高亮） */
  planModeActive?: boolean;
  /** 传入后启用「计划模式 ⇧Tab」胶囊与 textarea 内 Shift+Tab 切换 */
  onTogglePlanMode?: () => void;
}

export function TaskComposer({
  mode,
  variant,
  value,
  onValueChange,
  onSend,
  onStop,
  isStreaming = false,
  disabled = false,
  canSend,
  sendDisabledReason,
  placeholder,
  autoFocus,
  attachments,
  onRemoveAttachment,
  onAttach,
  models,
  providers,
  selectedModelId,
  onSelectModel,
  onConfigureModels,
  contextUsage,
  onCompactContext,
  headerRow,
  contextBar,
  leadingControls,
  trailingControls,
  attachedRow,
  planModeActive = false,
  onTogglePlanMode,
}: TaskComposerProps) {
  const { t } = useLocale();
  const composingRef = useRef(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const addAttachment = useAppStore((state) => state.addAttachment);
  const workspacePath = useAppStore((state) => state.workspacePath);
  const setPage = useAppStore((state) => state.setPage);
  const setPermissionMode = useAppStore((state) => state.setPermissionMode);
  const [slash, setSlash] = useState<{ start: number; query: string } | null>(null);
  const [slashDismissed, setSlashDismissed] = useState(false);
  const [slashIndex, setSlashIndex] = useState(0);
  const [mention, setMention] = useState<{
    start: number;
    query: string;
    explicitKind: MentionKind | null;
    tokenLength: number;
  } | null>(null);
  const [mentionKind, setMentionKind] = useState<MentionKind>("file");
  const [mentionDismissed, setMentionDismissed] = useState(false);
  const [mentionResults, setMentionResults] = useState<MentionHit[]>([]);
  const [mentionIndex, setMentionIndex] = useState(0);
  const [mentionLoading, setMentionLoading] = useState(false);

  const slashCommands = useMemo(() => {
    const query = slash?.query.toLowerCase() ?? "";
    return SLASH_COMMANDS.filter((command) => command.id.startsWith(query));
  }, [slash?.query]);

  const slashOpen = Boolean(slash && !slashDismissed);
  const mentionOpen = Boolean(mention && workspacePath && !mentionDismissed && !slashOpen);

  const syncTriggers = useCallback((nextValue: string, cursor: number) => {
    const nextSlash = slashAtCursor(nextValue, cursor);
    setSlash((prev) => {
      if (prev?.start === nextSlash?.start && prev?.query === nextSlash?.query) return prev;
      return nextSlash;
    });
    if (nextSlash) {
      setMention(null);
      return;
    }
    const nextMention = mentionAtCursor(nextValue, cursor);
    setMention((prev) => {
      if (
        prev?.start === nextMention?.start
        && prev?.query === nextMention?.query
        && prev?.explicitKind === nextMention?.explicitKind
        && prev?.tokenLength === nextMention?.tokenLength
      ) return prev;
      return nextMention;
    });
  }, []);

  useEffect(() => {
    setSlashDismissed(false);
    setSlashIndex(0);
  }, [slash?.start]);

  useEffect(() => {
    setSlashIndex(0);
  }, [slash?.query]);

  useEffect(() => {
    setMentionDismissed(false);
    setMentionKind(mention?.explicitKind ?? "file");
  }, [mention?.start]);

  useEffect(() => {
    if (mention?.explicitKind) setMentionKind(mention.explicitKind);
  }, [mention?.explicitKind]);

  // ── Session 停靠形态：紧凑单行 ⇄ 展开（.is-expanded）──
  // 展开条件：输入框聚焦 / 内容非空 / 有附件；已展开后，焦点只要仍留在 Composer 内
  // （含权限 / 思考 / 模型等 Radix 弹层——portal 事件沿 React 树冒泡回本节点）就维持展开，
  // 避免次级菜单交互到一半因 textarea 失焦被收起。紧凑态下点开模型芯片不触发展开（无粘性）。
  const isSessionVariant = variant === "session";
  const [sessionInputFocused, setSessionInputFocused] = useState(false);
  const [sessionFocusWithin, setSessionFocusWithin] = useState(false);
  const sessionBlurTimerRef = useRef<number | null>(null);
  const sessionStickyRef = useRef(false);
  const sessionExpanded = isSessionVariant && (
    value.length > 0
    || attachments.length > 0
    || sessionInputFocused
    || (sessionStickyRef.current && sessionFocusWithin)
  );
  useEffect(() => {
    sessionStickyRef.current = sessionExpanded;
  });
  useEffect(() => () => {
    if (sessionBlurTimerRef.current !== null) window.clearTimeout(sessionBlurTimerRef.current);
  }, []);

  const handleSessionShellFocus = useCallback(() => {
    if (sessionBlurTimerRef.current !== null) {
      window.clearTimeout(sessionBlurTimerRef.current);
      sessionBlurTimerRef.current = null;
    }
    setSessionFocusWithin(true);
  }, []);

  // Radix 弹层开合存在「先 focusout、下一拍才 focusin」的空窗，延迟一拍再判定焦点真正离开
  const handleSessionShellBlur = useCallback(() => {
    if (sessionBlurTimerRef.current !== null) window.clearTimeout(sessionBlurTimerRef.current);
    sessionBlurTimerRef.current = window.setTimeout(() => {
      sessionBlurTimerRef.current = null;
      setSessionFocusWithin(false);
    }, 120);
  }, []);

  // 点击卡片空白处等同聚焦输入框；阻止默认避免焦点落到不可聚焦节点触发误收起
  const handleSessionShellMouseDown = useCallback((event: MouseEvent<HTMLElement>) => {
    // Portaled menus bubble through React, but aren't composer background clicks.
    // Do not steal their focus or cancel the menu item's native mouse action.
    if (!(event.target instanceof Element) || !event.currentTarget.contains(event.target) ||
        event.target.closest("textarea, button, input, select, a, [role='menuitem'], [role='option']")) return;
    event.preventDefault();
    textareaRef.current?.focus();
  }, []);

  // 单行起步、随内容自动增高的形态（Session 与 Chat 欢迎；仅视觉行为）。
  // sessionExpanded 入依赖：紧凑 / 展开两态的 padding 不同，切换后需按新盒模型重测高度。
  const isAutoGrowLayout = variant === "session" || (mode === "chat" && variant === "welcome");
  useEffect(() => {
    if (!isAutoGrowLayout) return;
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 180)}px`;
  }, [value, isAutoGrowLayout, sessionExpanded]);

  useEffect(() => {
    if (!mentionOpen || !mention || !workspacePath) {
      setMentionResults([]);
      setMentionLoading(false);
      return;
    }
    let cancelled = false;
    setMentionLoading(true);
    const timer = window.setTimeout(async () => {
      try {
        const files = await searchFiles(workspacePath, mention.query, 20);
        if (cancelled) return;
        if (mentionKind === "folder") {
          setMentionResults(
            files.filter((item) => item.is_dir).map((item) => ({
              id: `folder:${item.path}`,
              kind: "folder" as const,
              name: item.name,
              path: item.path,
            })),
          );
        } else if (mentionKind === "symbol") {
          const symbols: SymbolInfo[] = [];
          for (const file of files.filter((item) => !item.is_dir).slice(0, 3)) {
            try {
              const extracted = await extractSymbols(file.path);
              const needle = mention.query.toLowerCase();
              symbols.push(...extracted.filter((symbol) => !needle || symbol.name.toLowerCase().includes(needle)));
            } catch {
              /* 单文件解析失败不影响其余结果 */
            }
          }
          if (cancelled) return;
          setMentionResults(symbols.slice(0, 20).map((symbol) => ({
            id: `symbol:${symbol.path}:${symbol.line}:${symbol.name}`,
            kind: "symbol" as const,
            name: symbol.name,
            path: symbol.path,
            line: symbol.line,
            symbolKind: symbol.kind,
          })));
        } else {
          setMentionResults(
            files.filter((item) => !item.is_dir).map((item) => ({
              id: `file:${item.path}`,
              kind: "file" as const,
              name: item.name,
              path: item.path,
            })),
          );
        }
        setMentionIndex(0);
      } catch {
        if (!cancelled) setMentionResults([]);
      } finally {
        if (!cancelled) setMentionLoading(false);
      }
    }, 200);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [mentionOpen, mention?.query, mention?.start, mentionKind, workspacePath]);

  const focusAt = useCallback((offset: number) => {
    requestAnimationFrame(() => {
      const el = textareaRef.current;
      if (!el) return;
      el.focus();
      el.setSelectionRange(offset, offset);
    });
  }, []);

  const pickSlash = useCallback((command: (typeof SLASH_COMMANDS)[number]) => {
    if (!slash) return;
    const end = slash.start + 1 + slash.query.length;
    if (command.page) {
      onValueChange(`${value.slice(0, slash.start)}${value.slice(end)}`);
      setPage(command.page);
      focusAt(slash.start);
    } else {
      onValueChange(`${value.slice(0, slash.start)}${command.insert}${value.slice(end)}`);
      if (command.id === "plan") setPermissionMode("plan");
      focusAt(slash.start + command.insert.length);
    }
    setSlash(null);
    setSlashDismissed(true);
  }, [focusAt, onValueChange, setPage, setPermissionMode, slash, value]);

  const pickMention = useCallback((hit: MentionHit) => {
    if (!mention) return;
    if (hit.kind === "symbol") {
      addAttachment({
        id: hit.id,
        type: "symbol",
        label: `${hit.name} (${hit.symbolKind})`,
        path: hit.path,
        lineRange: [hit.line, hit.line],
      });
    } else {
      addAttachment({
        id: hit.id,
        type: hit.kind,
        label: hit.name,
        path: hit.path,
      });
    }
    const end = mention.start + mention.tokenLength;
    onValueChange(`${value.slice(0, mention.start)}${value.slice(end)}`);
    setMention(null);
    setMentionDismissed(true);
    setMentionResults([]);
    focusAt(mention.start);
  }, [addAttachment, focusAt, mention, onValueChange, value]);

  const handleKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    // IME 组合输入（拼音等）期间按键只服务于候选词，不触发发送 / 模式切换。
    if (composingRef.current || event.nativeEvent.isComposing) return;
    if (slashOpen) {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        setSlashIndex((index) => (slashCommands.length === 0 ? 0 : (index + 1) % slashCommands.length));
        return;
      }
      if (event.key === "ArrowUp") {
        event.preventDefault();
        setSlashIndex((index) => (slashCommands.length === 0 ? 0 : (index - 1 + slashCommands.length) % slashCommands.length));
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        setSlashDismissed(true);
        return;
      }
      if (event.key === "Enter" && !event.shiftKey && slashCommands[slashIndex]) {
        event.preventDefault();
        pickSlash(slashCommands[slashIndex]);
        return;
      }
    }
    if (mentionOpen) {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        setMentionIndex((index) => (mentionResults.length === 0 ? 0 : (index + 1) % mentionResults.length));
        return;
      }
      if (event.key === "ArrowUp") {
        event.preventDefault();
        setMentionIndex((index) => (mentionResults.length === 0 ? 0 : (index - 1 + mentionResults.length) % mentionResults.length));
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        setMentionDismissed(true);
        return;
      }
      if (event.key === "Enter" && !event.shiftKey && mentionResults[mentionIndex]) {
        event.preventDefault();
        pickMention(mentionResults[mentionIndex]);
        return;
      }
    }
    if (event.key === "Tab" && event.shiftKey && onTogglePlanMode) {
      // 阻止默认 Tab 行为，避免焦点跳出输入框。
      event.preventDefault();
      onTogglePlanMode();
      return;
    }
    if (event.key === "Backspace" && value.length === 0 && attachments.length > 0) {
      // 输入框已空时按 Backspace：移除最后一个附件（对齐常见聊天输入的习惯）
      event.preventDefault();
      onRemoveAttachment(attachments[attachments.length - 1].id);
      return;
    }
    if (event.key !== "Enter" || event.shiftKey) return;
    event.preventDefault();
    if (canSend && !isStreaming) onSend();
  };

  const textareaEl = (
    <textarea
      ref={textareaRef}
      value={value}
      onChange={(event) => {
        onValueChange(event.target.value);
        syncTriggers(event.target.value, event.target.selectionStart ?? event.target.value.length);
      }}
      onKeyUp={(event) => {
        syncTriggers(event.currentTarget.value, event.currentTarget.selectionStart ?? event.currentTarget.value.length);
      }}
      onClick={(event) => {
        syncTriggers(event.currentTarget.value, event.currentTarget.selectionStart ?? event.currentTarget.value.length);
      }}
      onKeyDown={handleKeyDown}
      onCompositionStart={() => { composingRef.current = true; }}
      onCompositionEnd={() => { composingRef.current = false; }}
      onFocus={isSessionVariant ? () => setSessionInputFocused(true) : undefined}
      onBlur={isSessionVariant ? () => setSessionInputFocused(false) : undefined}
      placeholder={placeholder}
      rows={1}
      autoFocus={autoFocus}
      disabled={disabled}
    />
  );

  const mentionLabelKey = mentionKind === "folder"
    ? "addFolderContext"
    : mentionKind === "symbol"
      ? "addSymbolContext"
      : "addFileContext";

  const slashPicker = slashOpen && (
    <div className="monolith-mention-picker" role="listbox" aria-label={t("command")}>
      <div className="monolith-mention-picker-label">{t("command")}</div>
      {slashCommands.length === 0 && (
        <div className="monolith-mention-empty">{t("noResults")}</div>
      )}
      {slashCommands.map((command, index) => (
        <button
          key={command.id}
          type="button"
          role="option"
          aria-selected={index === slashIndex}
          className={cn("monolith-mention-item monolith-slash-item", index === slashIndex && "is-active")}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => pickSlash(command)}
        >
          <span className="monolith-slash-cmd">{command.insert}</span>
          <span className="monolith-slash-hint">{t(command.labelKey)}</span>
        </button>
      ))}
    </div>
  );

  const mentionPicker = mentionOpen && (
    <div className="monolith-mention-picker" role="listbox" aria-label={t(mentionLabelKey)}>
      <div className="monolith-mention-picker-label">{t(mentionLabelKey)}</div>
      <div className="monolith-mention-types">
        {(["file", "folder", "symbol"] as const).map((kind) => (
          <button
            key={kind}
            type="button"
            className={cn("monolith-mention-type", mentionKind === kind && "is-active")}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => { setMentionKind(kind); setMentionIndex(0); }}
          >
            {kind === "file" ? t("files") : kind === "folder" ? t("folder") : t("symbols")}
          </button>
        ))}
      </div>
      {mentionLoading && <div className="monolith-mention-empty">{t("searchingShort")}</div>}
      {!mentionLoading && mentionResults.length === 0 && (
        <div className="monolith-mention-empty">{t("noResults")}</div>
      )}
      {!mentionLoading && mentionResults.map((hit, index) => (
        <button
          key={hit.id}
          type="button"
          role="option"
          aria-selected={index === mentionIndex}
          className={cn("monolith-mention-item", index === mentionIndex && "is-active")}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => pickMention(hit)}
        >
          {hit.kind === "folder" ? <Folder size={12} /> : hit.kind === "symbol" ? <Code size={12} /> : <FileText size={12} />}
          <span>{hit.kind === "symbol" ? `${hit.name} (${hit.symbolKind})` : hit.name}</span>
        </button>
      ))}
    </div>
  );

  const attachmentsRow = attachments.length > 0 && (
    <div className="monolith-composer-attachments">
      {attachments.map((attachment) => (
        <span key={attachment.id} className="monolith-composer-attachment">
          <Paperclip size={12} />
          <span>{attachment.label}</span>
          <button
            type="button"
            onClick={() => onRemoveAttachment(attachment.id)}
            aria-label={`${t("removeAttachment")}: ${attachment.label}`}
          >
            <X size={12} />
          </button>
        </span>
      ))}
    </div>
  );

  const modelTriggerClass = mode === "chat" && variant === "welcome" ? undefined : "monolith-code-model-action";
  const modelChip = (
    <ComposerModelChip
      models={models}
      providers={providers}
      selectedModelId={selectedModelId}
      onSelectModel={onSelectModel}
      onConfigureModels={onConfigureModels}
      variantClassName={modelTriggerClass}
      contextUsage={contextUsage}
      onCompactContext={onCompactContext}
    />
  );

  const sendOrStop = isStreaming ? (
    <button
      type="button"
      className={cn("monolith-send-button monolith-stop-button", mode === "code" || variant === "session" ? "monolith-code-send" : undefined)}
      onClick={onStop}
      aria-label={t("stop")}
      title={t("stop")}
    >
      <Square size={mode === "chat" && variant === "welcome" ? 14 : 13} fill="currentColor" />
    </button>
  ) : (
    <button
      type="button"
      className={cn("monolith-send-button", mode === "code" || variant === "session" ? "monolith-code-send" : undefined)}
      onClick={onSend}
      aria-label={(!canSend || disabled) && sendDisabledReason ? sendDisabledReason : t("send")}
      title={(!canSend || disabled) && sendDisabledReason ? sendDisabledReason : t("send")}
      disabled={!canSend || disabled}
    >
      <ArrowUp size={mode === "chat" && variant === "welcome" ? 18 : 17} strokeWidth={2.3} />
    </button>
  );

  const attachButton = (
    <button
      type="button"
      className={mode === "chat" && variant === "welcome" ? "monolith-icon-button" : "monolith-code-round-action"}
      aria-label={t("attach")}
      title={t("attach")}
      onClick={onAttach}
      disabled={disabled}
    >
      <Plus size={mode === "chat" && variant === "welcome" ? 20 : 18} />
    </button>
  );

  // 「计划模式 ⇧Tab」胶囊：真实切换 plan/ask，plan 生效时高亮（Code 欢迎形态）。
  const planPill = onTogglePlanMode ? (
    <button
      type="button"
      className={cn("monolith-plan-pill", planModeActive && "is-active")}
      onClick={onTogglePlanMode}
      aria-pressed={planModeActive}
      title={`${t("permissionPlan")} ⇧Tab`}
    >
      <span>{t("permissionPlan")}</span>
      <kbd>⇧Tab</kbd>
    </button>
  ) : null;

  const box = (
    <section
      className={cn(
        "monolith-task-composer",
        mode === "chat" ? "monolith-chat-composer" : "monolith-code-composer",
        variant === "session" && "monolith-session-composer is-session-compact",
        isSessionVariant && sessionExpanded && "is-expanded",
      )}
      aria-label={t("createTask")}
      onFocus={isSessionVariant ? handleSessionShellFocus : undefined}
      onBlur={isSessionVariant ? handleSessionShellBlur : undefined}
      onMouseDown={isSessionVariant ? handleSessionShellMouseDown : undefined}
    >
      {mode === "chat" && variant === "welcome" ? (
        <>
          {/* Chat 欢迎形态：双行大卡 —— 上行输入，下行控件（+ 左；模型 / 发送右）；
              「在项目或文件夹中工作」为卡内底部连体附属条。 */}
          {attachmentsRow}
          {textareaEl}
          {slashPicker}
          {mentionPicker}
          <div className="monolith-chat-card-controls">
            <div className="monolith-chat-card-group">
              {leadingControls}
              {attachButton}
            </div>
            <div className="monolith-chat-card-group">
              {modelChip}
              {trailingControls}
              {sendOrStop}
            </div>
          </div>
          {attachedRow && <div className="monolith-chat-attached-strip">{attachedRow}</div>}
        </>
      ) : variant === "session" ? (
        <>
          {/* 会话停靠形态：紧凑单行 ⇄ 展开双行，两态共用同一 DOM（textarea 不换父级、不丢焦点）。
              紧凑 = CSS grid + display:contents 把控件行拍平成 [+][输入][模型][发送]，
              次级槽位 .monolith-session-slot（权限 / 努力度）隐藏；
              展开 = 双行 —— 上行输入，下行控件（权限 / + 左；模型 / 努力度 / 发送右）。 */}
          {attachmentsRow}
          {textareaEl}
          {slashPicker}
          {mentionPicker}
          <div className="monolith-session-controls">
            <div className="monolith-session-controls-group">
              {leadingControls && <span className="monolith-session-slot">{leadingControls}</span>}
              {attachButton}
            </div>
            <div className="monolith-session-controls-group">
              {modelChip}
              {trailingControls && <span className="monolith-session-slot">{trailingControls}</span>}
              {sendOrStop}
            </div>
          </div>
        </>
      ) : (
        <>
          {/* Code 欢迎形态：框内只有输入 + 底行（+ / 模型左；发送右），
              作用域 chips 与权限 / 努力度菜单在框外（见下方装配）。 */}
          {textareaEl}
          {slashPicker}
          {mentionPicker}
          {attachmentsRow}
          <div className="monolith-code-composer-footer">
            <div className="monolith-code-footer-group">
              {attachButton}
              {modelChip}
            </div>
            <div className="monolith-code-footer-group">
              {sendOrStop}
            </div>
          </div>
        </>
      )}
    </section>
  );

  if (mode === "chat" && variant === "welcome") {
    return (
      <div className="monolith-chat-welcome-stack">
        {contextBar}
        <div className="monolith-chat-composer-shell">{box}</div>
      </div>
    );
  }

  if (variant === "session") {
    // 参考稿：token 等次要信息以弱化状态行显示在卡片下方；紧凑态属次级信息，仅展开时渲染。
    return (
      <div className="monolith-composer-stack monolith-session-composer-stack">
        {box}
        {sessionExpanded && contextBar}
        {attachedRow}
      </div>
    );
  }

  // Code 欢迎形态：作用域行在卡片上方，权限（左）/ 努力度（右）与计划胶囊在卡片下方。
  return (
    <div className="monolith-composer-stack">
      {contextBar}
      {headerRow && <div className="monolith-composer-scope-row monolith-code-scope-row">{headerRow}</div>}
      {box}
      {(leadingControls || trailingControls || planPill) && (
        <div className="monolith-code-below-row">
          <div className="monolith-code-below-group">
            {leadingControls}
            {planPill}
          </div>
          <div className="monolith-code-below-group">
            {trailingControls}
          </div>
        </div>
      )}
      {attachedRow}
    </div>
  );
}
