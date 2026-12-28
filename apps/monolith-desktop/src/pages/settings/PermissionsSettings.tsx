// 权限与安全：工作区信任、工具白名单、默认权限模式（原隐私区 + UserConfig 下拉）。

import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "../../components/ui/select";
import { Switch } from "../../components/ui/switch";
import { useAppStore } from "../../store/app";
import { useLocale } from "../../lib/i18n";
import { getToolWhitelist, getWorkspaceTrust, isTauriRuntime, setToolWhitelist, setWorkspaceTrust, type UserConfigPermissionMode } from "../../lib/ipc";
import { SettingRow } from "./SettingsPrimitives";
import { useUserConfig } from "./useUserConfig";

export function PermissionsSettings() {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const workspacePath = useAppStore((state) => state.workspacePath);
  const [tools, setTools] = useState<string | null>(null);
  const tauri = isTauriRuntime();
  const { config, updateMutation, controlsDisabled } = useUserConfig();

  const { data: trusted } = useQuery({
    queryKey: ["workspace-trust", workspacePath],
    queryFn: () => getWorkspaceTrust(workspacePath ?? ""),
    enabled: tauri && !!workspacePath,
  });
  const { data: currentTools = [] } = useQuery({
    queryKey: ["tool-whitelist", workspacePath],
    queryFn: () => getToolWhitelist(workspacePath ?? ""),
    enabled: tauri && !!workspacePath,
  });

  const trustMutation = useMutation({
    mutationFn: (value: boolean) => setWorkspaceTrust(workspacePath!, value),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["workspace-trust", workspacePath] }),
  });
  const whitelistMutation = useMutation({
    mutationFn: () => setToolWhitelist(workspacePath!, (tools ?? currentTools.join("\n")).split("\n").map((line) => line.trim()).filter(Boolean)),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["tool-whitelist", workspacePath] }),
  });

  const permissionOptions: Array<{ value: UserConfigPermissionMode; label: string }> = [
    { value: "ask", label: t("permissionAsk") },
    { value: "auto_accept", label: t("permissionAutoAccept") },
    { value: "plan", label: t("permissionPlan") },
    { value: "auto", label: t("permissionAuto") },
    { value: "bypass", label: t("permissionBypass") },
  ];

  return (
    <div className="settings-form-stack">
      {!workspacePath ? <p className="settings-inline-empty">{t("noWorkspaceOpen")}</p> : (
        <div className="settings-grouped-card">
          <SettingRow
            title={t("workspaceTrust")}
            description={workspacePath}
            control={
              <Switch
                checked={Boolean(trusted)}
                disabled={!tauri || trustMutation.isPending}
                aria-label={t("workspaceTrust")}
                onCheckedChange={(checked) => trustMutation.mutate(checked)}
              />
            }
          />
          <div className="settings-whitelist">
            <SettingRow title={t("toolWhitelist")} control={<button type="button" className="feature-text-button" disabled={whitelistMutation.isPending} onClick={() => whitelistMutation.mutate()}>{t("saveWhitelist")}</button>} />
            <textarea value={tools ?? currentTools.join("\n")} onChange={(event) => setTools(event.target.value)} rows={3} spellCheck={false} placeholder={t("whitelistPlaceholder")} aria-label={t("toolWhitelist")} />
          </div>
        </div>
      )}
      <SettingRow
        title={t("defaultPermissionMode")}
        description={t("nextLaunchApply")}
        control={
          <Select
            value={config?.defaults.permission_mode ?? "ask"}
            disabled={controlsDisabled}
            onValueChange={(value) => updateMutation.mutate({ defaults: { permission_mode: value as UserConfigPermissionMode } })}
          >
            <SelectTrigger className="w-40" aria-label={t("defaultPermissionMode")}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {permissionOptions.map((option) => <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>)}
            </SelectContent>
          </Select>
        }
      />
    </div>
  );
}
