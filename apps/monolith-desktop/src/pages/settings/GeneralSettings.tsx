// 常规：语言（真实 locale store）+ 上次运行状态（getStartupHealth，只读）。
// 没有「启动时打开上次工作区」一类可写偏好，不编造开关。
// 一行一项、标签在左控件在右，不放重复的分组说明文字。

import { useQuery } from "@tanstack/react-query";
import { Info } from "lucide-react";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "../../components/ui/select";
import { useLocale, type Locale } from "../../lib/i18n";
import { getStartupHealth, isTauriRuntime } from "../../lib/ipc";
import { SettingRow } from "./SettingsPrimitives";

export function GeneralSettings() {
  const { t, locale, setLocale, locales, localeLabels } = useLocale();
  const tauri = isTauriRuntime();
  const { data: health } = useQuery({ queryKey: ["startup-health"], queryFn: getStartupHealth, enabled: tauri, retry: false });

  return (
    <div className="settings-form-stack">
      <SettingRow
        title={t("language")}
        control={
          <Select value={locale} onValueChange={(value) => setLocale(value as Locale)}>
            <SelectTrigger className="w-44" aria-label={t("language")}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>{locales.map((code) => <SelectItem key={code} value={code}>{localeLabels[code]}</SelectItem>)}</SelectContent>
          </Select>
        }
      />
      <SettingRow
        title={t("startupStatus")}
        description={tauri && health?.unclean_shutdown ? t("uncleanShutdownNotice") : undefined}
        control={<span className="settings-static-value">{tauri ? (health?.unclean_shutdown ? t("failed") : t("ready")) : "—"}</span>}
      />
      {!tauri && <p className="settings-inline-empty"><Info size={12} /> {t("desktopOnlyHint")}</p>}
    </div>
  );
}
