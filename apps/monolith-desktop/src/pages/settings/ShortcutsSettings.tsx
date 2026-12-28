// 快捷键：与 HelpDialogs 相同，从 buildTopbarMenus 生成，只读、不硬编码。

import { buildTopbarMenus } from "../../components/Topbar";
import { useLocale } from "../../lib/i18n";
import { SettingsGroup } from "./SettingsPrimitives";

export function ShortcutsSettings() {
  const { t } = useLocale();
  const sections = buildTopbarMenus(t)
    .map((menu) => ({
      id: menu.id,
      label: menu.label,
      rows: menu.items.filter((item) => !item.separator && item.shortcut),
    }))
    .filter((section) => section.rows.length > 0);

  if (sections.length === 0) {
    return <p className="settings-inline-empty">{t("noMenuShortcuts")}</p>;
  }

  return (
    <div className="settings-form-stack">
      {sections.map((section) => (
        <section key={section.id} className="settings-shortcut-section" aria-label={section.label}>
          <SettingsGroup title={section.label} />
          {section.rows.map((row) => (
            <div key={row.action} className="settings-shortcut-row">
              <span>{row.label}</span>
              <kbd>{row.shortcut}</kbd>
            </div>
          ))}
        </section>
      ))}
    </div>
  );
}
