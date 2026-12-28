// AutomationFeaturePage — 诚实空状态（优化.md §1.6）
//
// 后端目前没有任何 workflow/automation 存储或 IPC 命令（src-tauri 命令注册表
// 与 crates/** 均无对应能力）。此前页面渲染的“发布准备/设计评审/依赖审计”
// 工作流、运行时间线、待审批块与 900ms 模拟运行全部为静态演示数据，已删除。
// 在真实的工作流后端接入之前，本页只说明能力尚未开放，不提供任何
// 看起来可用的假交互（不放新建/模板/运行按钮）。

import { Workflow } from "lucide-react";
import { useLocale } from "../lib/i18n";

export function AutomationFeaturePage() {
  const { t } = useLocale();

  return (
    <div className="feature-page feature-page-workspace automation-page">
      <header className="feature-page-header">
        <div className="feature-heading-copy">
          <div className="feature-heading-icon"><Workflow size={20} /></div>
          <div>
            <h1>{t("automation")}</h1>
            <p>{t("automationDescription")}</p>
          </div>
        </div>
      </header>

      <div className="feature-page-content">
        <section className="feature-section-card">
          <div className="feature-empty">
            <div className="feature-empty-icon"><Workflow size={21} /></div>
            <h3>{t("automationUnavailableTitle")}</h3>
            <p>{t("automationUnavailableDescription")}</p>
          </div>
        </section>
      </div>
    </div>
  );
}
