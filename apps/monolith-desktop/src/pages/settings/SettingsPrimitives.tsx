// 设置行式原语：分组小标题 + 左文案/右控件行。视觉由 settings.css 接管。

import type { ReactNode } from "react";
import { cn } from "../../lib/utils";

export function SettingsGroup({ title, description }: { title: string; description?: string }) {
  return (
    <div className="settings-group-head">
      <h3 className="settings-group-label">{title}</h3>
      {description && <p className="settings-group-copy">{description}</p>}
    </div>
  );
}

export function SectionCard({ title, description, action, children, className }: { title: string; description?: string; action?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={cn("feature-section-card", className)}>
      <div className="feature-section-heading">
        <div>
          <h2>{title}</h2>
          {description && <p>{description}</p>}
        </div>
        {action}
      </div>
      {children}
    </section>
  );
}

export function SettingRow({ title, description, control }: { title: string; description?: ReactNode; control: ReactNode }) {
  return (
    <div className="setting-row">
      <div>
        <strong>{title}</strong>
        {description && <span>{description}</span>}
      </div>
      {control}
    </div>
  );
}
