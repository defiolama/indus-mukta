// 数据与存储：库容量卡片、备份/压缩/校验、config.json 存储路径。
// 上次备份时间在本机记录（db_backup 成功后写入），不编造后端没有的字段。

import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertCircle, CheckCircle2, FileText, FolderOpen } from "lucide-react";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { open as openExternal } from "@tauri-apps/plugin-shell";
import { useAppStore } from "../../store/app";
import { cn } from "../../lib/utils";
import { useLocale } from "../../lib/i18n";
import { cleanupOldData, dbBackup, dbIntegrityCheck, dbStats, dbVacuum, exportDiagnostics, isTauriRuntime, openConfigFile, type UserConfigPatch } from "../../lib/ipc";
import { SettingRow, SettingsGroup } from "./SettingsPrimitives";
import { readLastBackupMs, writeLastBackupMs } from "./lastBackup";
import { useUserConfig } from "./useUserConfig";

type UserConfigStorageField = "data_root" | "artifacts_dir" | "local_models_dir";

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(2)} MB`;
}

export function DataStorageSettings() {
  const { t, locale } = useLocale();
  const queryClient = useQueryClient();
  const notify = useAppStore((state) => state.notify);
  const [backupPath, setBackupPath] = useState("");
  const [integrityResult, setIntegrityResult] = useState<string | null>(null);
  const [cleanupDays, setCleanupDays] = useState(90);
  const [lastBackupMs, setLastBackupMs] = useState<number | null>(() => readLastBackupMs());
  const tauri = isTauriRuntime();
  const { snapshot, config, effective, updateMutation, controlsDisabled } = useUserConfig();

  const { data: stats } = useQuery({ queryKey: ["db-stats"], queryFn: dbStats, enabled: tauri });
  const vacuumMutation = useMutation({ mutationFn: dbVacuum, onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["db-stats"] }) });
  const integrityMutation = useMutation({ mutationFn: dbIntegrityCheck, onSuccess: (result) => setIntegrityResult(result) });
  const backupMutation = useMutation({
    mutationFn: () => dbBackup(backupPath),
    onSuccess: () => {
      const now = Date.now();
      writeLastBackupMs(now);
      setLastBackupMs(now);
    },
  });
  const cleanupMutation = useMutation({ mutationFn: () => cleanupOldData(cleanupDays) });
  const diagnosticsMutation = useMutation({
    mutationFn: async () => {
      const payload = await exportDiagnostics(true, false);
      await navigator.clipboard?.writeText(JSON.stringify(payload, null, 2));
    },
  });

  const openFile = async () => {
    if (!tauri) return;
    try { await openConfigFile(); } catch { notify("error", t("failed")); }
  };
  const openFolder = async () => {
    const dir = effective?.config_path.replace(/[\\/][^\\/]*$/, "");
    if (!tauri || !dir) return;
    try { await openExternal(dir); } catch { notify("error", t("failed")); }
  };
  const patchStorage = (field: UserConfigStorageField, value: string | null) => {
    const storage: NonNullable<UserConfigPatch["storage"]> = {};
    storage[field] = value;
    updateMutation.mutate({ storage });
  };
  const chooseStorageDirectory = async (field: UserConfigStorageField) => {
    if (!tauri) return;
    try {
      const selected = await openDialog({ directory: true, multiple: false });
      if (typeof selected === "string") patchStorage(field, selected);
    } catch { /* 用户取消选择 */ }
  };
  const chooseBackupFile = async () => {
    if (!tauri) return;
    try {
      const selected = await saveDialog({
        defaultPath: backupPath || "Monolith.sqlite3",
        filters: [{ name: "SQLite", extensions: ["sqlite3", "db"] }],
      });
      if (typeof selected === "string") setBackupPath(selected);
    } catch { /* 用户取消选择 */ }
  };

  const storageRows: Array<{ field: UserConfigStorageField; label: string; effectivePath: string | undefined; customized: boolean }> = [
    { field: "data_root", label: t("storageDataRoot"), effectivePath: effective?.data_root, customized: Boolean(config?.storage.data_root) },
    { field: "artifacts_dir", label: t("storageArtifactsDir"), effectivePath: effective?.artifacts_dir, customized: Boolean(config?.storage.artifacts_dir) },
    { field: "local_models_dir", label: t("storageModelsDir"), effectivePath: effective?.local_models_dir, customized: Boolean(config?.storage.local_models_dir) },
  ];
  const lastBackupLabel = lastBackupMs
    ? t("lastBackupAt", { time: new Date(lastBackupMs).toLocaleString(locale) })
    : t("lastBackupNever");

  return (
    <div className="settings-form-stack">
      <SettingsGroup title={t("databaseOverview")} />
      <div className="settings-stat-grid">
        <div className="settings-stat-card">
          <span>{t("databaseSize")}</span>
          <strong>{stats ? formatBytes(stats.db_size_bytes) : "—"}</strong>
        </div>
        <div className="settings-stat-card">
          <span>{t("sessions")}</span>
          <strong>{stats ? stats.session_count.toLocaleString(locale) : "—"}</strong>
        </div>
        <div className="settings-stat-card">
          <span>{t("items")}</span>
          <strong>{stats ? stats.item_count.toLocaleString(locale) : "—"}</strong>
        </div>
        <div className="settings-stat-card">
          <span>{t("lastBackup")}</span>
          <strong className={cn(!lastBackupMs && "is-muted")}>{lastBackupMs ? new Date(lastBackupMs).toLocaleDateString(locale) : "—"}</strong>
        </div>
      </div>
      <SettingsGroup title={t("maintenance")} />
      <SettingRow
        title={t("vacuum")}
        control={
          <div className="settings-inline-actions">
            <button type="button" className="feature-text-button" disabled={!tauri || vacuumMutation.isPending} onClick={() => vacuumMutation.mutate()}>{vacuumMutation.isPending ? t("vacuuming") : t("vacuum")}</button>
            {vacuumMutation.isSuccess && <span className="settings-check-result is-ok"><CheckCircle2 size={12} />{t("vacuumDone")}</span>}
          </div>
        }
      />
      <SettingRow
        title={t("integrityCheck")}
        control={
          <div className="settings-inline-actions">
            <button type="button" className="feature-text-button" disabled={!tauri || integrityMutation.isPending} onClick={() => integrityMutation.mutate()}>{integrityMutation.isPending ? t("checking") : t("integrityCheck")}</button>
            {integrityResult && <span className={cn("settings-check-result", integrityResult === "ok" ? "is-ok" : "is-bad")}>{integrityResult === "ok" ? <CheckCircle2 size={12} /> : <AlertCircle size={12} />}{integrityResult === "ok" ? t("databaseHealthy") : integrityResult}</span>}
          </div>
        }
      />
      <SettingRow
        title={t("backup")}
        description={lastBackupLabel}
        control={
          <div className="settings-inline-actions">
            <input value={backupPath} onChange={(event) => setBackupPath(event.target.value)} placeholder={t("backupPathPlaceholder")} aria-label={t("backup")} />
            <button type="button" className="feature-text-button" disabled={!tauri} onClick={() => void chooseBackupFile()}>{t("chooseDirectory")}</button>
            <button type="button" className="feature-text-button" disabled={!backupPath || backupMutation.isPending} onClick={() => backupMutation.mutate()}>{backupMutation.isPending ? "…" : t("backup")}</button>
            {backupMutation.isSuccess && <span className="settings-check-result is-ok"><CheckCircle2 size={12} />{t("backupCreated")}</span>}
          </div>
        }
      />

      <SettingRow
        title={t("dataRetention")}
        control={
          <div className="settings-inline-actions">
            <input type="number" min={1} max={3650} value={cleanupDays} onChange={(event) => setCleanupDays(parseInt(event.target.value) || 90)} className="settings-number-input" aria-label={t("days")} />
            <span className="settings-static-value">{t("days")}</span>
            <button type="button" className="feature-text-button" disabled={cleanupMutation.isPending} onClick={() => cleanupMutation.mutate()}>{cleanupMutation.isPending ? t("cleaning") : t("cleanUp")}</button>
            {cleanupMutation.data !== undefined && <span className="settings-check-result is-ok"><CheckCircle2 size={12} />{t("sessionsCleaned", { count: cleanupMutation.data })}</span>}
          </div>
        }
      />

      <SettingRow
        title={t("diagnostics")}
        description={t("diagnosticsRowDescription")}
        control={<button type="button" className="feature-text-button" disabled={diagnosticsMutation.isPending} onClick={() => diagnosticsMutation.mutate()}>{diagnosticsMutation.isPending ? "…" : diagnosticsMutation.isSuccess ? t("copied") : t("copy")}</button>}
      />

      <SettingsGroup title={t("storageLocations")} />
      <SettingRow
        title="config.json"
        description={<span className="settings-path-text">{effective?.config_path ?? "—"}</span>}
        control={
          <div className="settings-inline-actions">
            <button type="button" className="feature-text-button" disabled={!tauri || !effective} onClick={() => void openFile()}><FileText size={13} /> {t("openConfigFile")}</button>
            <button type="button" className="feature-text-button" disabled={!tauri || !effective} onClick={() => void openFolder()}><FolderOpen size={13} /> {t("openConfigFolder")}</button>
          </div>
        }
      />
      {storageRows.map((row) => (
        <SettingRow
          key={row.field}
          title={row.label}
          description={<>
            <span className="settings-path-text">{row.effectivePath ?? "—"}</span>
            <span className="settings-path-hint">{t("restartToApply")}</span>
          </>}
          control={
            <div className="settings-inline-actions">
              {row.customized && <button type="button" className="feature-text-button" disabled={controlsDisabled} onClick={() => patchStorage(row.field, null)}>{t("resetToDefault")}</button>}
              <button type="button" className="feature-text-button" disabled={controlsDisabled} onClick={() => void chooseStorageDirectory(row.field)}><FolderOpen size={13} /> {t("chooseDirectory")}</button>
            </div>
          }
        />
      ))}
      {!tauri && !snapshot && <p className="settings-inline-empty">{t("desktopOnlyHint")}</p>}
    </div>
  );
}
