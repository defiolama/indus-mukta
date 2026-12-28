// ModelInfoPopover — 模型芯片主体点击弹出的信息面板（对照 OpenCode 模型弹窗版式）
//
// - 上三行设置项：Provider / 模型（两行都进入模型选择菜单）/ 思考能力（行内展开四档，不做二级弹层）
// - 上下文窗口区：常驻渲染；未传 contextUsage（欢迎页 / 会话尚未产生用量）时全部显示 0，
//   进度条常驻（窗口大小未知 / 用量为 0 时为空条），windowTokens 缺失时标题行只显示
//   用量数字，不伪造「x / y · z%」百分比
// - 估算明细恒为五类（Messages / System tools / System prompt / Skills / Project context），
//   后端缺 breakdown 时 Messages 回退 usedTokens、其余四类显示 0
// - 「压缩上下文」常驻；未传 onCompactContext（无会话可压缩）时置灰禁用
// - 复用 dropdown-menu 基建承载自定义内容（项目 ui/ 下无独立 popover 原语）

import { memo, useMemo, useState, type ReactNode } from "react";
import { Check, ChevronDown, ChevronRight, ChevronUp, Minimize2 } from "lucide-react";
import { useLocale } from "../lib/i18n";
import { useAppStore } from "../store/app";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "./ui/dropdown-menu";

/** 逐类 token 估算（get_context_info 的 breakdown 字段；旧后端缺失时为空） */
export interface ContextTokenBreakdown {
  messages: number;
  system_tools: number;
  system_prompt: number;
  skills: number;
  project_context: number;
}

export interface ComposerContextUsage {
  usedTokens: number;
  windowTokens: number | null;
  usedSummary?: boolean;
  truncatedItems?: number;
  breakdown?: ContextTokenBreakdown | null;
}

/** 553000 → "553k"、1048576 → "1m"、23400 → "23.4k"：紧凑 token 计数（1 位小数内） */
export function formatTokensCompact(value: number): string {
  const scaled = (amount: number, suffix: string) => {
    const rounded = Math.round(amount * 10) / 10;
    return `${Number.isInteger(rounded) ? rounded.toFixed(0) : rounded.toFixed(1)}${suffix}`;
  };
  if (value >= 1_000_000) return scaled(value / 1_000_000, "m");
  if (value >= 1_000) return scaled(value / 1_000, "k");
  return String(Math.max(0, Math.round(value)));
}

const EFFORTS = ["low", "medium", "high"] as const;

/** 未传 contextUsage 时的兜底（全 0）：保证面板结构完整而非整段消失 */
const EMPTY_CONTEXT_USAGE: ComposerContextUsage = { usedTokens: 0, windowTokens: null, breakdown: null };

export const ModelInfoPopover = memo(function ModelInfoPopover({
  open,
  onOpenChange,
  trigger,
  providerName,
  providerIcon,
  modelName,
  onOpenModelMenu,
  contextUsage,
  onCompactContext,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** 芯片主体按钮（asChild 触发器） */
  trigger: ReactNode;
  providerName: string;
  providerIcon?: ReactNode;
  modelName: string;
  /** Provider / 模型行共用：由装配方关闭本面板并打开模型选择菜单 */
  onOpenModelMenu: () => void;
  contextUsage?: ComposerContextUsage;
  onCompactContext?: () => void;
}) {
  const { t } = useLocale();
  const thinkingEnabled = useAppStore((s) => s.thinkingEnabled);
  const thinkingEffort = useAppStore((s) => s.thinkingEffort);
  const setThinkingEnabled = useAppStore((s) => s.setThinkingEnabled);
  const setThinkingEffort = useAppStore((s) => s.setThinkingEffort);
  const [effortExpanded, setEffortExpanded] = useState(false);

  const effortValue = thinkingEnabled ? t(`${thinkingEffort}Effort`) : t("effortOff");

  return (
    // modal=false：点击芯片尾部箭头等外部控件时一次手势即可切换弹层
    <DropdownMenu open={open} onOpenChange={onOpenChange} modal={false}>
      <DropdownMenuTrigger asChild>{trigger}</DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        className="monolith-composer-menu monolith-model-popover"
        onCloseAutoFocus={(event) => event.preventDefault()}
      >
        <button type="button" className="monolith-model-popover-row" onClick={onOpenModelMenu}>
          <span className="monolith-model-popover-row-label">{t("provider")}</span>
          <span className="monolith-model-popover-row-value">
            {providerIcon}
            <span>{providerName}</span>
          </span>
          <ChevronRight size={13} aria-hidden="true" />
        </button>
        <button type="button" className="monolith-model-popover-row" onClick={onOpenModelMenu}>
          <span className="monolith-model-popover-row-label">{t("model")}</span>
          <span className="monolith-model-popover-row-value">
            <span>{modelName}</span>
          </span>
          <ChevronRight size={13} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="monolith-model-popover-row"
          onClick={() => setEffortExpanded((value) => !value)}
          aria-expanded={effortExpanded}
        >
          <span className="monolith-model-popover-row-label">{t("thinkingEffort")}</span>
          <span className="monolith-model-popover-row-value">
            <span>{effortValue}</span>
          </span>
          {effortExpanded ? <ChevronDown size={13} aria-hidden="true" /> : <ChevronRight size={13} aria-hidden="true" />}
        </button>
        {effortExpanded && (
          <div className="monolith-model-popover-effort-list">
            <button type="button" className="monolith-model-popover-effort-item" onClick={() => setThinkingEnabled(false)}>
              <span>{t("effortOff")}</span>
              {!thinkingEnabled && <Check size={13} aria-hidden="true" />}
            </button>
            {EFFORTS.map((effort) => (
              <button
                key={effort}
                type="button"
                className="monolith-model-popover-effort-item"
                onClick={() => {
                  setThinkingEnabled(true);
                  setThinkingEffort(effort);
                }}
              >
                <span>{t(`${effort}Effort`)}</span>
                {thinkingEnabled && thinkingEffort === effort && <Check size={13} aria-hidden="true" />}
              </button>
            ))}
          </div>
        )}
        <DropdownMenuSeparator />
        <ContextWindowSection usage={contextUsage ?? EMPTY_CONTEXT_USAGE} />
        <DropdownMenuSeparator />
        <button
          type="button"
          className="monolith-model-popover-action"
          disabled={!onCompactContext}
          onClick={() => {
            if (!onCompactContext) return;
            onOpenChange(false);
            onCompactContext();
          }}
        >
          <Minimize2 size={14} aria-hidden="true" />
          <span>{t("compactContextAction")}</span>
        </button>
      </DropdownMenuContent>
    </DropdownMenu>
  );
});

/** 上下文窗口小节：标题行（可折叠，默认展开）+ 进度条 + 估算明细 */
const ContextWindowSection = memo(function ContextWindowSection({ usage }: { usage: ComposerContextUsage }) {
  const { t } = useLocale();
  const [expanded, setExpanded] = useState(true);
  const { usedTokens, windowTokens, usedSummary, truncatedItems, breakdown } = usage;
  const windowSize = windowTokens != null && windowTokens > 0 ? windowTokens : null;
  const percent = windowSize ? Math.min(100, (usedTokens / windowSize) * 100) : null;

  const headline = windowSize
    ? `${formatTokensCompact(usedTokens)} / ${formatTokensCompact(windowSize)} · ${Math.round(percent ?? 0)}%`
    : formatTokensCompact(usedTokens);

  // 估算明细恒为五类逐行渲染（0 值行照常显示，对照参考图）；
  // 后端缺 breakdown 时 Messages 回退 usedTokens（估算总量）、其余四类为 0。
  const rows = useMemo(() => {
    const source: ContextTokenBreakdown = breakdown ?? {
      messages: usedTokens,
      system_tools: 0,
      system_prompt: 0,
      skills: 0,
      project_context: 0,
    };
    const list: Array<{ id: string; label: string; tokens: number; color: string }> = [
      { id: "messages", label: t("messagesTokens"), tokens: source.messages, color: "#3b82f6" },
      { id: "system-tools", label: t("systemToolsTokens"), tokens: source.system_tools, color: "#06b6d4" },
      { id: "system-prompt", label: t("systemPromptTokens"), tokens: source.system_prompt, color: "#8b5cf6" },
      { id: "skills", label: t("skillsTokens"), tokens: source.skills, color: "#10b981" },
      { id: "project-context", label: t("projectContextTokens"), tokens: source.project_context, color: "#f59e0b" },
    ];
    if (windowSize) {
      const consumed =
        source.messages + source.system_tools + source.system_prompt + source.skills + source.project_context;
      list.push({ id: "free", label: t("freeSpace"), tokens: Math.max(0, windowSize - consumed), color: "var(--line-strong)" });
    }
    return list;
  }, [breakdown, t, usedTokens, windowSize]);

  return (
    <div className="monolith-model-popover-context">
      <button
        type="button"
        className="monolith-model-popover-context-head"
        onClick={() => setExpanded((value) => !value)}
        aria-expanded={expanded}
      >
        <span>{t("contextWindow")}</span>
        <span className="monolith-model-popover-context-value">{headline}</span>
        {expanded ? <ChevronUp size={13} aria-hidden="true" /> : <ChevronDown size={13} aria-hidden="true" />}
      </button>
      {/* 进度条常驻（对照参考图）：窗口大小未知或用量为 0 时显示空条，不伪造填充比例 */}
      <div className="monolith-model-popover-progress" role="presentation">
        <i style={{ width: `${percent ?? 0}%` }} />
      </div>
      {expanded && (
        <>
          <div className="monolith-model-popover-breakdown-title">{t("estimatedBreakdown")}</div>
          {rows.map((row) => (
            <div key={row.id} className="monolith-model-popover-breakdown-row">
              <span className="monolith-model-popover-breakdown-dot" style={{ background: row.color }} aria-hidden="true" />
              <span className="monolith-model-popover-breakdown-label">{row.label}</span>
              <em>{formatTokensCompact(row.tokens)}</em>
              {windowSize != null && <i>{((row.tokens / windowSize) * 100).toFixed(1)}%</i>}
            </div>
          ))}
          {usedSummary && <div className="monolith-model-popover-note">{t("compactedSummary")}</div>}
          {!!truncatedItems && truncatedItems > 0 && (
            <div className="monolith-model-popover-note is-warning">{t("truncatedItems", { count: truncatedItems })}</div>
          )}
        </>
      )}
    </div>
  );
});
