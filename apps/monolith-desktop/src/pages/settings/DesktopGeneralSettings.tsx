// 桌面常规：托盘可用性、关闭行为、当前工作区、无文件夹会话回退。

import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { FolderOpen, Info } from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Switch } from "../../components/ui/switch";
import { useAppStore } from "../../store/app";
import { cn } from "../../lib/utils";
import { useLocale } from "../../lib/i18n";
import { cacheCloseBehavior, getCloseBehavior } from "../../lib/window";
import { getClosePreference, getTrayStatus, isTauriRuntime, setClosePreference, type ClosePreference } from "../../lib/ipc";
import { SettingRow, SettingsGroup } from "./SettingsPrimitives";
import { useUserConfig } from "./useUserConfig";

export function DesktopGeneralSettings() {
  const { t } = useLocale();
  const tauri = isTauriRuntime();
  const setWorkspacePath = useAppStore((state) => state.setWorkspacePath);
  const workspacePath = useAppStore((state) => state.workspacePath);
  const notify = useAppStore((state) => state.notify);
  const [closeBehavior, setCloseBehaviorState] = useState<ClosePreference>(() => getCloseBehavior() ?? "ask");
  const { data: trayStatus } = useQuery({ queryKey: ["tray-status"], queryFn: getTrayStatus, enabled: tauri, retry: false });
  const { data: closeState } = useQuery({ queryKey: ["close-preference"], queryFn: getClosePreference, enabled: tauri, retry: false });
  const { config, updateMutation, controlsDisabled } = useUserConfig();

  useEffect(() => {
    if (!closeState) return;
    setCloseBehaviorState(closeState.preference);
    cacheCloseBehavior(closeState.preference === "ask" ? null : closeState.preference);
  }, [closeState]);

  const trayAvailable = closeState?.tray_available ?? trayStatus?.available ?? false;

  const applyCloseBehavior = (value: ClosePreference) => {
    const previous = closeBehavior;
    setCloseBehaviorState(value);
    if (!tauri) return;
    void setClosePreference(value)
      .then(() => cacheCloseBehavior(value === "ask" ? null : value))
      .catch((cause) => {
        console.error("Failed to persist close preference", cause);
        setCloseBehaviorState(previous);
        notify("error", t("failed"));
      });
  };

  const changeWorkspace = async () => {
    try {
      const selected = await openDialog({ directory: true, multiple: false });
      if (typeof selected === "string") setWorkspacePath(selected);
    } catch { /* cancelled */ }
  };

  return (
    <div className="settings-form-stack">
      <SettingRow
        title={t("systemTray")}
        description={trayAvailable ? undefined : t("systemTrayUnavailable")}
        control={<span className={cn("settings-static-value", !trayAvailable && "is-muted")}>{trayAvailable ? t("ready") : "—"}</span>}
      />
      <SettingRow
        title={t("closeBehavior")}
        control={
          <div className="settings-range-segment" role="radiogroup" aria-label={t("closeBehavior")}>
            {([
              { value: "minimize_to_tray", label: t("trayOption"), disabled: !trayAvailable },
              { value: "quit", label: t("quitOption"), disabled: false },
              { value: "ask", label: t("askEveryTime"), disabled: false },
            ] as Array<{ value: ClosePreference; label: string; disabled: boolean }>).map((option) => (
              <button
                key={option.value}
                type="button"
                role="radio"
                aria-checked={closeBehavior === option.value}
                disabled={option.disabled}
                title={option.disabled ? t("systemTrayUnavailable") : undefined}
                className={cn(closeBehavior === option.value && "is-active")}
                onClick={() => { if (closeBehavior !== option.value) applyCloseBehavior(option.value); }}
              >
                {option.label}
              </button>
            ))}
          </div>
        }
      />
      <SettingsGroup title={t("workspace")} />
      <SettingRow
        title={t("activeWorkspace")}
        description={workspacePath ?? t("noWorkspaceOpen")}
        control={<button type="button" className="feature-text-button" onClick={() => void changeWorkspace()}><FolderOpen size={13} /> {t("change")}</button>}
      />
      <SettingRow
        title={t("workspaceFallbackLabel")}
        description={t("workspaceFallbackHint")}
        control={
          <Switch
            checked={(config?.defaults.workspace_fallback ?? "home") === "home"}
            disabled={controlsDisabled}
            aria-label={t("workspaceFallbackLabel")}
            onCheckedChange={(checked) => updateMutation.mutate({ defaults: { workspace_fallback: checked ? "home" : "none" } })}
          />
        }
      />
      {!tauri && <p className="settings-inline-empty"><Info size={12} /> {t("desktopOnlyHint")}</p>}
    </div>
  );
}
