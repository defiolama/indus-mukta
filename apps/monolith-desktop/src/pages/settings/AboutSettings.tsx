// 关于：logo + 版本 + 平台 + 检查更新（与 HelpDialogs 同一套诚实说明，无 updater）。

import { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import { APP_VERSION } from "../../components/HelpDialogs";
import { useLocale } from "../../lib/i18n";
import { SettingRow } from "./SettingsPrimitives";

const CHECK_SPINNER_MS = 800;

export function AboutSettings() {
  const { t } = useLocale();
  const [phase, setPhase] = useState<"idle" | "checking" | "result">("idle");

  useEffect(() => {
    if (phase !== "checking") return;
    const timer = window.setTimeout(() => setPhase("result"), CHECK_SPINNER_MS);
    return () => window.clearTimeout(timer);
  }, [phase]);

  return (
    <div className="settings-form-stack">
      <div className="settings-about-hero">
        <img src="/induspragna-mark.svg" alt="" aria-hidden="true" />
        <strong>IndusMukta</strong>
        <span>{t("version")} v{APP_VERSION}</span>
      </div>
      <SettingRow
        title={t("version")}
        control={<span className="settings-static-value">v{APP_VERSION}</span>}
      />
      <SettingRow
        title={t("platform")}
        control={<span className="settings-static-value">{navigator.platform || "unknown"}</span>}
      />
      <SettingRow
        title={t("checkUpdates")}
        description={phase === "result" ? t("updateChannelNotConnected", { version: APP_VERSION }) : undefined}
        control={
          <button
            type="button"
            className="feature-text-button"
            disabled={phase === "checking"}
            onClick={() => setPhase("checking")}
          >
            {phase === "checking" ? <><Loader2 size={13} className="spin" /> {t("checkingUpdates")}</> : t("checkUpdates")}
          </button>
        }
      />
    </div>
  );
}
