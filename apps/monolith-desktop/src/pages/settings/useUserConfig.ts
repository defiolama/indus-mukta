// 用户 config.json 读写：权限默认值、存储路径、工作区回退共用同一份 IPC。

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useAppStore } from "../../store/app";
import { useLocale } from "../../lib/i18n";
import { getUserConfig, isTauriRuntime, updateUserConfig, type UserConfigPatch } from "../../lib/ipc";

export function useUserConfig() {
  const { t } = useLocale();
  const tauri = isTauriRuntime();
  const queryClient = useQueryClient();
  const notify = useAppStore((state) => state.notify);
  const { data: snapshot } = useQuery({ queryKey: ["user-config"], queryFn: getUserConfig, enabled: tauri, retry: false });
  const updateMutation = useMutation({
    mutationFn: (patch: UserConfigPatch) => updateUserConfig(patch),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["user-config"] }),
    onError: () => notify("error", t("failed")),
  });
  return {
    tauri,
    snapshot,
    config: snapshot?.config,
    effective: snapshot?.effective,
    updateMutation,
    controlsDisabled: !tauri || !snapshot || updateMutation.isPending,
  };
}
