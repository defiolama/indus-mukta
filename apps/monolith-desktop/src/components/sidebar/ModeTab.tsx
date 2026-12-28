// ModeTab — 侧栏模式切换（daily 日常 / dev 开发者）
// 纯 CSS 两列布局在拖拽侧栏时不会等待 DOM 重新测量。
// 激活态背景是独立的滑块元素（.mode-tab-indicator，absolute 定位），
// 切换时仅用 transform 平移（合成器属性），位置由容器 data-mode 驱动。

import { Code2, Lightbulb } from "lucide-react";
import { useAppStore, type AgentMode } from "../../store/app";
import { cn } from "../../lib/utils";
import { useLocale } from "../../lib/i18n";

const MODES: { id: AgentMode; icon: React.ReactNode }[] = [
  { id: "daily", icon: <Lightbulb className="size-4" /> },
  { id: "dev", icon: <Code2 className="size-4" /> },
];

export function ModeTab() {
  const agentMode = useAppStore((s) => s.agentMode);
  const setAgentMode = useAppStore((s) => s.setAgentMode);
  const activeSessionId = useAppStore((s) => s.activeSessionId);
  const setPage = useAppStore((s) => s.setPage);
  const { t } = useLocale();

  return (
    <div className="mode-tab" role="tablist" aria-label={t("agentMode")} data-mode={agentMode}>
      <span className="mode-tab-indicator" aria-hidden="true" />
      {MODES.map((m) => {
        const isActive = agentMode === m.id;
        // setAgentMode 已负责清空会话并回欢迎页（模式隔离），这里不再 setPage
        return (
          <button
            key={m.id}
            type="button"
            role="tab"
            aria-selected={isActive}
            onClick={() => setAgentMode(m.id)}
            className={cn(
              "mode-tab-button",
              isActive && "is-active",
            )}
          >
            <span aria-hidden="true">{m.icon}</span>
            <span>{t(m.id)}</span>
          </button>
        );
      })}
    </div>
  );
}
