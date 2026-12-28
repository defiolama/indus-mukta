import { useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Activity,
  AlertCircle,
  Check,
  Copy,
  ChevronDown,
  CircleDot,
  Cpu,
  Database,
  Download,
  HardDrive,
  Info,
  KeyRound,
  Loader2,
  MoreHorizontal,
  Package,
  PencilLine,
  Play,
  Plus,
  RefreshCw,
  Search,
  Square,
  Star,
  Trash2,
  X,
  Zap,
} from "lucide-react";
import { useAppStore } from "../../store/app";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "../../components/ui/select";
import { open as openExternal } from "@tauri-apps/plugin-shell";
import { open as chooseDirectory } from "@tauri-apps/plugin-dialog";
import {
  isTauriRuntime,
  cloneModel,
  cancelModelTests,
  deleteModel,
  getModelTestBatch,
  getDefaultModel,
  listModels,
  listProviders,
  localModelCanDelete,
  localModelBrowse,
  localModelCatalog,
  localModelCancelDownload,
  localModelActivity,
  localModelDelete,
  localModelDownload,
  localModelEndpoint,
  localModelEstimate,
  localModelHardware,
  localModelInstallRuntime,
  localModelCancelRuntime,
  localModelInstalled,
  localModelLogs,
  localModelParameters,
  localModelRuntime,
  localModelSetParameters,
  localModelStart,
  localModelStop,
  localModelStorage,
  localModelMigrateStorage,
  onLocalModelDownloadProgress,
  onLocalModelRuntimeProgress,
  onLocalModelStatus,
  setDefaultModel,
  setModelEnabled,
  testModelsBatch,
  testProvider,
  updateModel,
  type LocalCatalogModel,
  type LocalEndpointInfo,
  type LocalHardwareInfo,
  type LocalHubModelSummary,
  type LocalInstalledModel,
  type LocalModelLogEntry,
  type LocalModelParameters,
  type LocalModelProgress,
  type LocalRuntimeInfo,
  type LocalStorageInfo,
  type Model,
  type ModelTestBatchSnapshot,
  type Provider,
  type TestRunResult,
} from "../../lib/ipc";
import { cn, copyText } from "../../lib/utils";
import { useDialogFocus } from "../../lib/useDialogFocus";
import { useLocale } from "../../lib/i18n";
import { FeatureTabs } from "../../components/FeatureTabs";
import { ModelIcon, resolveModelBrand } from "../../components/ai/ModelIcon";
import { CloudModelConfiguration, ProviderBrandIcon } from "../../components/models/CloudModelConfiguration";
import { useProviderBrands } from "../../components/TaskComposer";

type Status = "ready" | "running" | "warning" | "error" | "neutral";
type ModelState = "available" | "ready" | "default" | "downloading" | "running" | "incompatible" | "error";
type ProtocolFilter = "all" | Provider["protocol"];

function formatBytes(value: number | null | undefined): string {
  if (!value) return "—";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let amount = value;
  let index = 0;
  while (amount >= 1024 && index < units.length - 1) { amount /= 1024; index += 1; }
  return `${amount >= 10 || index === 0 ? Math.round(amount) : amount.toFixed(1)} ${units[index]}`;
}

function formatContext(value: number): string {
  return value >= 1024 ? `${Math.round(value / 1024)}k` : String(value);
}

function quantOf(model: LocalCatalogModel) {
  return model.quantizations[0];
}

function localizedCapability(value: string, translate: (key: string) => string): string {
  const keys: Record<string, string> = { code: "capabilityCode", tools: "capabilityTools", reasoning: "capabilityReasoning", text: "capabilityText", fast: "capabilityFast", vision: "capabilityVision" };
  return value.split(" · ").map((part) => translate(keys[part.toLowerCase()] ?? part)).join(" · ");
}

function StatusChip({ status, label }: { status: Status; label: string }) {
  return <span className={cn("feature-status", `is-${status}`)}><CircleDot size={11} />{label}</span>;
}

export function ModelStateChip({ state }: { state: ModelState }) {
  const { t } = useLocale();
  const copy: Record<ModelState, [string, string]> = {
    available: [t("availableModel"), "neutral"], ready: [t("installedModel"), "ready"], default: [t("defaultModel"), "default"], downloading: [t("downloadingModel"), "downloading"], running: [t("runningModel"), "running"], incompatible: [t("incompatibleModel"), "warning"], error: [t("errorModel"), "error"],
  };
  const [label, tone] = copy[state];
  return <span className={cn("feature-status", `is-${tone}`)}><CircleDot size={11} />{label}</span>;
}

export function PageHeader({ primaryAction }: { primaryAction?: ReactNode }) {
  const { t } = useLocale();
  return <header className="feature-page-header"><div className="feature-heading-copy"><div className="feature-heading-icon"><Database size={20} /></div><div><h1>{t("models")}</h1><p>{t("modelsDescription")}</p></div></div><div className="feature-header-actions">{primaryAction}</div></header>;
}

export function TabBar({ tabs, active, onChange }: { tabs: { id: string; label: string; count?: number }[]; active: string; onChange: (id: string) => void }) {
  return <FeatureTabs tabs={tabs} active={active} onChange={onChange} />;
}

function FilterBar({ query, onQuery, placeholder, resultCount }: { query: string; onQuery: (value: string) => void; placeholder: string; resultCount: number }) {
  const { t } = useLocale();
  return <div className="feature-filterbar"><label className="feature-search"><Search size={15} /><input value={query} onChange={(event) => onQuery(event.target.value)} placeholder={placeholder} /><kbd>Ctrl K</kbd></label><span className="feature-result-count">{resultCount} {t("modelResults")}</span></div>;
}

function SectionCard({ title, description, action, children }: { title: string; description?: string; action?: ReactNode; children: ReactNode }) {
  return <section className="feature-section-card"><div className="feature-section-heading"><div><h2>{title}</h2>{description && <p>{description}</p>}</div>{action}</div>{children}</section>;
}

function ActionButton({ children, onClick, variant = "primary", disabled, icon: Icon }: { children: ReactNode; onClick?: () => void; variant?: "primary" | "secondary" | "quiet" | "danger"; disabled?: boolean; icon?: typeof Download }) {
  return <button type="button" disabled={disabled} className={cn("feature-button", `is-${variant}`)} onClick={onClick}>{Icon && <Icon size={14} />}{children}</button>;
}

export function EmptyState({ title, description, action }: { title: string; description: string; action?: ReactNode }) {
  return <div className="feature-empty"><div className="feature-empty-icon"><Package size={21} /></div><h3>{title}</h3><p>{description}</p><div className="feature-empty-actions">{action}</div></div>;
}

function DetailDialog({ title, onClose, children, footer }: { title: string; onClose: () => void; children: ReactNode; footer?: ReactNode }) {
  const dialogRef = useDialogFocus(onClose);
  const { t } = useLocale();
  return <div className="feature-dialog-backdrop" role="presentation" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}><section ref={dialogRef} tabIndex={-1} className="feature-dialog" role="dialog" aria-modal="true" aria-label={title}><header><div><h2>{title}</h2></div><button type="button" className="feature-icon-button" onClick={onClose} aria-label={t("close")}><X size={17} /></button></header><div className="feature-dialog-body">{children}</div>{footer && <footer>{footer}</footer>}</section></div>;
}

export function FeatureModelsPage() {
  const { t } = useLocale();
  const notify = useAppStore((state) => state.notify);
  const queryClient = useQueryClient();
  const tauri = isTauriRuntime();
  const [tab, setTab] = useState<"local" | "cloud">("cloud");
  const [localView, setLocalView] = useState<"recommended" | "installed" | "browse">("recommended");
  const [cloudView, setCloudView] = useState<"all" | "connected">("all");
  const [cloudProtocol, setCloudProtocol] = useState<ProtocolFilter>(() => {
    const stored = localStorage.getItem("monolith.models.protocolTab");
    return stored === "openai" || stored === "anthropic" ? stored : "all";
  });
  const [query, setQuery] = useState("");
  const [showRuntime, setShowRuntime] = useState(false);
  const [addModelOpen, setAddModelOpen] = useState(false);
  const emptyAddOpened = useRef(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [defaultModelId, setDefaultModelId] = useState<string | null>(() => localStorage.getItem("monolith.local.defaultModel"));
  const [downloadProgress, setDownloadProgress] = useState<LocalModelProgress | null>(null);
  const [runtimeProgress, setRuntimeProgress] = useState<LocalModelProgress | null>(null);
  const [runtimeTaskId, setRuntimeTaskId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // 错误横幅复制按钮的短暂「已复制」内联反馈（替代 success toast）
  const [errorCopied, setErrorCopied] = useState(false);
  const { data: catalogData = [], isLoading: catalogLoading } = useQuery({ queryKey: ["local-model-catalog"], queryFn: localModelCatalog, enabled: tauri });
  const { data: browseData = [], isLoading: browseLoading, isError: browseError } = useQuery({ queryKey: ["local-model-browse", query], queryFn: () => localModelBrowse(query, 20), enabled: tauri && localView === "browse", staleTime: 30_000 });
  const { data: installedData = [], isLoading: installedLoading } = useQuery({ queryKey: ["local-model-installed"], queryFn: localModelInstalled, enabled: tauri });
  const { data: activityData = [] } = useQuery({ queryKey: ["local-model-activity"], queryFn: localModelActivity, enabled: tauri, refetchInterval: tauri ? 5000 : false });
  const { data: runtimeData } = useQuery({ queryKey: ["local-model-runtime"], queryFn: localModelRuntime, enabled: tauri, refetchInterval: tauri ? 5000 : false });
  const { data: hardwareData } = useQuery({ queryKey: ["local-model-hardware"], queryFn: localModelHardware, enabled: tauri, staleTime: 30_000 });
  const { data: storageData } = useQuery({ queryKey: ["local-model-storage"], queryFn: localModelStorage, enabled: tauri, refetchInterval: tauri ? 10_000 : false });
  const { data: endpointData } = useQuery({ queryKey: ["local-model-endpoint"], queryFn: localModelEndpoint, enabled: tauri, refetchInterval: tauri ? 3000 : false });
  const { data: providers = [], isFetched: providersFetched } = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const { data: listedModels = [], isLoading: configuredModelsLoading } = useQuery({ queryKey: ["models", "catalog"], queryFn: () => listModels() });
  const configuredModels = listedModels.filter((model) => model.model_key !== "__auto__" && model.id !== "__auto__");
  const { data: defaultConfiguredModelId } = useQuery({ queryKey: ["default-model"], queryFn: getDefaultModel });
  const [batchSnapshot, setBatchSnapshot] = useState<ModelTestBatchSnapshot | null>(null);
  const [batchOperationId, setBatchOperationId] = useState<string | null>(null);
  const catalog = catalogData;
  const installedModels = installedData;
  const installedIds = new Set(installedModels.filter((item) => item.status === "verified").map((item) => item.model_id));
  const runtime = runtimeData ?? ({ status: "missing", version: null, executable: null, checked_at_ms: 0, error: tauri ? null : t("previewRuntimeHint") } satisfies LocalRuntimeInfo);
  const hardware = hardwareData ?? ({ platform: "preview", os_version: "Preview", cpu_model: "Unavailable", cpu_threads: 0, memory_bytes: null, gpus: [], cuda_available: false, support: "unsupported", reason: t("previewHardwareHint"), checked_at_ms: 0 } satisfies LocalHardwareInfo);
  const storage = storageData ?? ({ directory: "—", total_bytes: null, used_bytes: null, free_bytes: null, model_bytes: 0, migration_allowed: false } satisfies LocalStorageInfo);
  const endpoint = endpointData ?? null;
  const selectedLocal = catalog.find((model) => model.id === selectedId);
  const filteredLocal = useMemo(() => catalog.filter((model) => `${model.name} ${model.repo} ${model.capabilities.join(" ")}`.toLowerCase().includes(query.toLowerCase()) && (localView !== "installed" || installedIds.has(model.id))), [catalog, installedIds, localView, query]);
  const providerById = new Map(providers.map((provider) => [provider.id, provider]));
  const filteredConfiguredModels = configuredModels.filter((model) => {
    const provider = providerById.get(model.provider_id);
    if (!provider || (cloudProtocol !== "all" && provider.protocol !== cloudProtocol)) return false;
    if (cloudView === "connected" && !provider.enabled) return false;
    return `${model.display_name} ${model.model_key} ${provider.name} ${provider.base_url}`.toLowerCase().includes(query.toLowerCase());
  });
  const batchModels = filteredConfiguredModels.filter((model) => providerById.has(model.provider_id));
  const selectCloudProtocol = (next: ProtocolFilter) => {
    setCloudProtocol(next);
    localStorage.setItem("monolith.models.protocolTab", next);
  };
  const browseResults = tauri ? browseData : [];

  useEffect(() => {
    if (!providersFetched || emptyAddOpened.current || providers.length > 0) return;
    emptyAddOpened.current = true;
    setAddModelOpen(true);
  }, [providersFetched, providers.length]);

  useEffect(() => {
    if (!tauri || !batchOperationId) return;
    let disposed = false;
    const poll = async () => {
      try {
        const next = await getModelTestBatch(batchOperationId);
        if (disposed || !next) return;
        setBatchSnapshot(next);
        if (next.status === "running" || next.status === "cancelling") {
          window.setTimeout(() => void poll(), 500);
        }
      } catch (reason) {
        if (!disposed) notify("error", String(reason));
      }
    };
    void poll();
    return () => {
      disposed = true;
    };
  }, [batchOperationId, notify, tauri]);

  const startBatchTest = async () => {
    if (!tauri || !batchModels.length || batchSnapshot?.status === "running" || batchSnapshot?.status === "cancelling") return;
    try {
      const snapshot = await testModelsBatch({ model_ids: batchModels.map((model) => model.id), prompt: "Say hello in one word." });
      setBatchOperationId(snapshot.operation_id);
      setBatchSnapshot(snapshot);
    } catch (reason) {
      notify("error", String(reason));
    }
  };

  const cancelBatchTest = async () => {
    if (!batchOperationId || !["running", "cancelling"].includes(batchSnapshot?.status ?? "")) return;
    try {
      await cancelModelTests(batchOperationId);
      setBatchSnapshot((current) => current ? { ...current, status: "cancelling" } : current);
    } catch (reason) {
      notify("error", String(reason));
    }
  };

  useEffect(() => {
    if (!tauri) return;
    let disposed = false;
    let unlistenDownload: (() => void) | undefined;
    let unlistenRuntime: (() => void) | undefined;
    let unlistenStatus: (() => void) | undefined;
    void onLocalModelDownloadProgress((progress) => { if (!disposed) { setDownloadProgress(progress); if (["complete", "error", "cancelled", "stale"].includes(progress.status)) { void queryClient.invalidateQueries({ queryKey: ["local-model-installed"] }); void queryClient.invalidateQueries({ queryKey: ["local-model-storage"] }); void queryClient.invalidateQueries({ queryKey: ["local-model-activity"] }); } } }).then((unlisten) => { unlistenDownload = unlisten; });
    void onLocalModelRuntimeProgress((progress) => { if (!disposed) { setRuntimeProgress(progress); if (["complete", "error", "cancelled", "stale"].includes(progress.status)) { setRuntimeTaskId(null); void queryClient.invalidateQueries({ queryKey: ["local-model-runtime"] }); void queryClient.invalidateQueries({ queryKey: ["local-model-activity"] }); } } }).then((unlisten) => { unlistenRuntime = unlisten; });
    void onLocalModelStatus(() => { if (!disposed) void queryClient.invalidateQueries({ queryKey: ["local-model-endpoint"] }); }).then((unlisten) => { unlistenStatus = unlisten; });
    return () => { disposed = true; unlistenDownload?.(); unlistenRuntime?.(); unlistenStatus?.(); };
  }, [queryClient, tauri]);

  useEffect(() => {
    if (!tauri || !activityData.length) return;
    const latestDownload = activityData.find((item) => item.kind === "download" && ["queued", "running", "error", "cancelled", "stale"].includes(item.status));
    const latestRuntime = activityData.find((item) => item.kind === "runtime" && ["queued", "running", "error", "cancelled", "stale"].includes(item.status));
    if (latestDownload) {
      setDownloadProgress({
        task_id: latestDownload.task_id,
        model_id: latestDownload.model_id ?? undefined,
        phase: latestDownload.phase,
        downloaded_bytes: latestDownload.downloaded_bytes,
        total_bytes: latestDownload.total_bytes,
        percentage: latestDownload.percentage,
        status: latestDownload.status,
        error: latestDownload.error,
      });
    }
    if (latestRuntime) {
      setRuntimeProgress({
        task_id: latestRuntime.task_id,
        phase: latestRuntime.phase,
        downloaded_bytes: latestRuntime.downloaded_bytes,
        total_bytes: latestRuntime.total_bytes,
        percentage: latestRuntime.percentage,
        status: latestRuntime.status,
        error: latestRuntime.error,
      });
      setRuntimeTaskId(["queued", "running"].includes(latestRuntime.status) ? latestRuntime.task_id : null);
    }
  }, [activityData, tauri]);

  const downloadMutation = useMutation({ mutationFn: (model: LocalCatalogModel) => { const quant = quantOf(model); return localModelDownload(model.id, quant.name, quant.download_url, quant.sha256 ?? undefined); }, onSuccess: (taskId, model) => { setError(null); setDownloadProgress({ task_id: taskId, model_id: model.id, phase: "queued", downloaded_bytes: 0, total_bytes: quantOf(model).size_bytes, percentage: 0, status: "queued", error: null }); }, onError: (reason) => setError(reason instanceof Error ? reason.message : String(reason)) });
  const startMutation = useMutation({ mutationFn: (modelId: string) => localModelStart(modelId, 4317), onSuccess: () => { setError(null); void queryClient.invalidateQueries({ queryKey: ["local-model-endpoint"] }); }, onError: (reason) => setError(reason instanceof Error ? reason.message : String(reason)) });
  const stopMutation = useMutation({ mutationFn: localModelStop, onSuccess: () => { setError(null); void queryClient.invalidateQueries({ queryKey: ["local-model-endpoint"] }); }, onError: (reason) => setError(reason instanceof Error ? reason.message : String(reason)) });
  const deleteMutation = useMutation({ mutationFn: async (modelId: string) => { if (!(await localModelCanDelete(modelId))) throw new Error("Model is busy. Stop it and finish downloads before deleting."); return localModelDelete(modelId); }, onSuccess: () => { setError(null); void queryClient.invalidateQueries({ queryKey: ["local-model-installed"] }); void queryClient.invalidateQueries({ queryKey: ["local-model-storage"] }); }, onError: (reason) => setError(reason instanceof Error ? reason.message : String(reason)) });
  const cancelDownload = async () => {
    if (!tauri || !downloadProgress?.task_id || !["queued", "running"].includes(downloadProgress.status)) return;
    try {
      await localModelCancelDownload(downloadProgress.task_id);
      setDownloadProgress((current) => current ? { ...current, phase: "cancelled", status: "error", error: "Download cancelled; the partial file is retained for resume." } : current);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };
  const retryDownload = () => {
    const model = catalog.find((item) => item.id === downloadProgress?.model_id);
    if (model) install(model);
  };

  const modelState = (model: LocalCatalogModel): ModelState => {
    if (downloadProgress?.model_id === model.id && ["queued", "running"].includes(downloadProgress.status)) return "downloading";
    if (downloadProgress?.model_id === model.id && ["error", "cancelled", "stale"].includes(downloadProgress.status)) return "error";
    if (endpoint?.model_id === model.id && endpoint.status === "running") return "running";
    const installed = installedModels.find((item) => item.model_id === model.id);
    if (installed?.status === "corrupt" || installed?.status === "missing") return "error";
    if (hardware.memory_bytes && model.compatible_min_memory_bytes > hardware.memory_bytes * 0.9) return "incompatible";
    if (!installed) return "available";
    return defaultModelId === model.id ? "default" : "ready";
  };
  const install = (model: LocalCatalogModel) => {
    setError(null);
    if (!tauri) return;
    downloadMutation.mutate(model);
  };
  const remove = (modelId: string) => { if (tauri) deleteMutation.mutate(modelId); };
  const setDefault = (modelId: string) => { localStorage.setItem("monolith.local.defaultModel", modelId); setDefaultModelId(modelId); };
  const installRuntime = async (force = false) => { if (!tauri) return; try { setError(null); const taskId = await localModelInstallRuntime({ force }); setRuntimeTaskId(taskId); } catch (reason) { setError(reason instanceof Error ? reason.message : String(reason)); } };
  const openModelDirectory = async () => { if (!tauri || !storage.directory || storage.directory === "—") return; try { await openExternal(storage.directory); } catch (reason) { setError(reason instanceof Error ? reason.message : String(reason)); } };
  const migrateModelDirectory = async () => { if (!tauri || !storage.migration_allowed) return; try { const selected = await chooseDirectory({ directory: true, multiple: false }); if (typeof selected !== "string" || selected === storage.directory) return; if (!window.confirm(t("moveModelStorage"))) return; await localModelMigrateStorage(selected); await queryClient.invalidateQueries({ queryKey: ["local-model-storage"] }); await queryClient.invalidateQueries({ queryKey: ["local-model-installed"] }); } catch (reason) { setError(reason instanceof Error ? reason.message : String(reason)); } };

  return <div className="feature-page feature-page-wide models-page">
    <PageHeader primaryAction={tab === "local"
      ? <><ActionButton icon={Cpu} variant="quiet" onClick={() => setShowRuntime((value) => !value)}>{t("runtimeTitle")}</ActionButton><ActionButton icon={Search} onClick={() => setLocalView("browse")}>{t("browseModels")}</ActionButton></>
      : <ActionButton icon={Plus} variant={providersFetched && providers.length === 0 ? "primary" : undefined} onClick={() => setAddModelOpen(true)}>{providersFetched && providers.length === 0 ? t("addProvider") : t("addModel")}</ActionButton>} />
    <div className="feature-page-content">
      <FilterBar query={query} onQuery={setQuery} placeholder={tab === "cloud" ? t("searchCloudModels") : t("searchLocalModels")} resultCount={tab === "cloud" ? filteredConfiguredModels.length : filteredLocal.length} />
      <div className="feature-toolbar-row"><TabBar tabs={[{ id: "cloud", label: t("cloudModels"), count: configuredModels.length }, { id: "local", label: t("localModels"), count: catalog.length }]} active={tab} onChange={(value) => setTab(value as "local" | "cloud")} /></div>
      {tab === "cloud" && providersFetched && providers.length === 0 && (
        <div className="feature-info-bar" role="status">
          <Info size={15} />
          <span>{t("setupRequired")} · {t("providerSetupHint")}</span>
          <button type="button" className="feature-text-button" onClick={() => setAddModelOpen(true)}>{t("addProvider")}</button>
        </div>
      )}
      {tab === "cloud" ? <CloudModelConfiguration providerData={providers} modelData={configuredModels} searchQuery={query} addOpen={addModelOpen} onAddOpenChange={setAddModelOpen} /> : <>
        {error && <div className="feature-error" role="alert"><AlertCircle size={15} /><span>{error}</span><button type="button" onClick={() => void copyText(error).then(() => { setErrorCopied(true); window.setTimeout(() => setErrorCopied(false), 1200); }).catch(() => notify("error", t("failed")))} aria-label={errorCopied ? t("copied") : t("copy")} title={errorCopied ? t("copied") : t("copy")}>{errorCopied ? <Check size={13} /> : <Copy size={13} />}</button><button type="button" onClick={() => setError(null)} aria-label={t("dismiss")}><X size={14} /></button></div>}
        {runtime.status === "missing" && !showRuntime && <div className="feature-info-bar" role="status"><Info size={15} /><span>{t("localRuntimeComingSoon")}</span><button type="button" className="feature-text-button" onClick={() => setShowRuntime(true)}>{t("installRuntime")}</button></div>}
        {showRuntime && <RuntimePanel runtime={runtime} hardware={hardware} storage={storage} installedCount={installedIds.size} preview={!tauri} progress={runtimeProgress} taskId={runtimeTaskId} onInstall={() => installRuntime(runtime.status === "ready")} onCancel={async () => { if (runtimeTaskId) { await localModelCancelRuntime(runtimeTaskId); setRuntimeTaskId(null); } }} onOpenDirectory={openModelDirectory} onMigrate={migrateModelDirectory} />}
        <div className="feature-subtabs"><TabBar tabs={[{ id: "recommended", label: t("recommended") }, { id: "installed", label: t("installedModel"), count: installedIds.size }, { id: "browse", label: t("browse") }]} active={localView} onChange={(value) => setLocalView(value as typeof localView)} /></div>
        {tauri && (catalogLoading || installedLoading) ? <div className="feature-inline-loading" role="status"><Loader2 size={15} className="spin" /> {t("loadingLocalFacts")}</div> : localView === "browse" ? <HubBrowseGrid results={browseResults} loading={browseLoading} error={browseError} preview={!tauri} /> : filteredLocal.length ? <div className="model-grid model-grid-local">{filteredLocal.map((model) => { const installedModel = installedModels.find((item) => item.model_id === model.id); return <LocalModelCard key={model.id} model={model} installedModel={installedModel} installed={installedIds.has(model.id)} state={modelState(model)} onInstall={() => install(model)} onDelete={() => remove(model.id)} onRun={() => tauri ? startMutation.mutate(model.id) : undefined} onStop={() => tauri ? stopMutation.mutate() : undefined} onSetDefault={() => setDefault(model.id)} onOpenFolder={openModelDirectory} onViewLogs={() => setSelectedId(model.id)} onDetail={() => setSelectedId(model.id)} />; })}</div> : <EmptyState title={t("noModelsInView")} description={t("browseModelsHint")} action={<ActionButton variant="secondary" onClick={() => setLocalView("browse")}>{t("browseModels")}</ActionButton>} />}
        {(downloadProgress || installedIds.size > 0) && <SectionCard title={t("modelActivity")}>{downloadProgress ? <div className="progress-row"><div className="progress-leading"><div className={cn("progress-icon", ["error", "cancelled", "stale"].includes(downloadProgress.status) ? "is-error" : "is-running")}>{["error", "cancelled", "stale"].includes(downloadProgress.status) ? <AlertCircle size={14} /> : <Loader2 size={14} className="spin" />}</div><div><strong>{catalog.find((model) => model.id === downloadProgress.model_id)?.name}</strong><span>{downloadProgress.error ?? `${downloadProgress.phase || t("downloadPhase")} · ${downloadProgress.percentage != null ? `${Math.round(downloadProgress.percentage)}%` : t("queued")}`}</span></div></div><div className="progress-row-actions">{["error", "cancelled", "stale"].includes(downloadProgress.status) && <ActionButton variant="quiet" onClick={retryDownload}>{t("retry")}</ActionButton>}{["queued", "running"].includes(downloadProgress.status) && <ActionButton variant="quiet" onClick={() => void cancelDownload()}>{t("cancel")}</ActionButton>}<ActionButton variant="quiet" onClick={() => setDownloadProgress(null)}>{t("dismiss")}</ActionButton></div></div> : <div className="progress-row"><div className="progress-leading"><div className="progress-icon is-done"><Check size={14} /></div><div><strong>{catalog.find((model) => installedIds.has(model.id))?.name}</strong><span>{t("manifestVerified")}</span></div></div></div>}</SectionCard>}
      </>}
    </div>
    {selectedLocal && <LocalModelDetail model={selectedLocal} tauri={tauri} onClose={() => setSelectedId(null)} onInstall={() => install(selectedLocal)} installed={installedIds.has(selectedLocal.id)} />}
  </div>;
}

function HubBrowseGrid({ results, loading, error, preview }: { results: LocalHubModelSummary[]; loading: boolean; error: boolean; preview: boolean }) {
  const { t } = useLocale();
  if (preview) return <EmptyState title={t("browseDesktopOnly")} description={t("hubBrowseHint")} />;
  if (loading) return <div className="feature-inline-loading" role="status"><Loader2 size={15} className="spin" /> {t("searchingHub")}</div>;
  if (error) return <EmptyState title={t("unableBrowseHub")} description={t("hubNetworkRetry")} action={<ActionButton variant="secondary" onClick={() => window.location.reload()}>{t("retry")}</ActionButton>} />;
  if (!results.length) return <EmptyState title={t("noRepositoriesFound")} description={t("broaderModelSearch")} />;
  return <div className="model-grid model-grid-cloud">{results.map((result) => <article key={result.repo_id} className="resource-card model-card"><div className="resource-card-top"><div className="model-avatar"><Search size={18} /></div><StatusChip status={result.gated ? "warning" : "neutral"} label={result.gated ? t("gated") : t("public")} /></div><div className="resource-card-title"><h3>{result.name}</h3></div><p className="resource-card-description">{result.repo_id}</p><div className="model-facts"><span>{result.downloads.toLocaleString()} {t("downloads")}</span><span>{result.likes.toLocaleString()} {t("likes")}</span><span>{result.quantizations.length} {t("ggufFiles")}</span></div><div className="model-card-footer"><span className="compatibility"><HardDrive size={13} /> {result.files.length} {t("files")}</span><button type="button" className="feature-text-button" onClick={() => undefined}>{t("inspect")} <ChevronDown size={13} /></button></div>{result.quantizations.length > 0 && <div className="hub-quant-list">{result.quantizations.slice(0, 3).map((file) => <code key={file}>{file}</code>)}</div>}</article>)}</div>;
}

export function RuntimePanel({ runtime, hardware, storage, installedCount, preview, progress, taskId, onInstall, onCancel, onOpenDirectory, onMigrate }: { runtime: LocalRuntimeInfo; hardware: LocalHardwareInfo; storage: LocalStorageInfo; installedCount: number; preview: boolean; progress: LocalModelProgress | null; taskId: string | null; onInstall: () => void; onCancel: () => void | Promise<void>; onOpenDirectory: () => void | Promise<void>; onMigrate: () => void | Promise<void> }) {
  const { t } = useLocale();
  const state: Status = runtime.status === "ready" ? "ready" : runtime.status === "error" ? "error" : runtime.status === "installing" ? "running" : "warning";
  const label = runtime.status === "ready" ? `${t("ready")}${runtime.version ? ` · ${runtime.version}` : ""}` : runtime.status === "installing" ? t("installing") : runtime.status === "error" ? t("needsAttention") : t("notInstalled");
  const detail = runtime.error ?? (preview ? t("previewRuntimeHint") : hardware.reason ?? `${hardware.os_version} · ${hardware.cpu_threads} ${t("cpuThreads")}`);
  return <SectionCard title={t("runtimeTitle")} description={t("runtimeDescription")} action={<button type="button" className="feature-text-button" onClick={onInstall} disabled={preview || runtime.status === "installing"}><RefreshCw size={13} /> {runtime.status === "ready" ? t("updateRedetect") : t("installRuntime")}</button>}>
    <div className="runtime-card"><div className="runtime-main"><div className="runtime-icon"><Cpu size={21} /></div><div><div className="runtime-title-row"><strong>llama.cpp</strong><StatusChip status={state} label={label} /></div><p>{detail}</p></div></div><div className="runtime-stats"><span><HardDrive size={14} /> {formatBytes(storage.free_bytes)} {t("free")}</span><span><Database size={14} /> {installedCount} {t("installedModel")}</span><span><Activity size={14} /> {hardware.cuda_available ? t("cudaAvailable") : t("cpuMode")}</span></div><div className="runtime-storage-actions"><button type="button" className="feature-text-button" disabled={preview || storage.directory === "—"} onClick={onOpenDirectory}>{t("openModelFolder")}</button><button type="button" className="feature-text-button" disabled={preview || !storage.migration_allowed} onClick={onMigrate}>{t("changeLocation")}</button></div>{progress && <div className="runtime-progress"><div><span>{progress.phase}</span><strong>{progress.percentage != null ? `${Math.round(progress.percentage)}%` : "—"}</strong></div><div className="progress-track"><span style={{ width: `${Math.max(0, Math.min(100, progress.percentage ?? 0))}%` }} /></div>{taskId && <div className="runtime-progress-actions"><small>{t("taskLabel")} {taskId.slice(0, 8)}</small><button type="button" className="feature-text-button" onClick={onCancel}>{t("cancel")}</button></div>}</div>}</div>
  </SectionCard>;
}

export function LocalModelCard({ model, installedModel, installed, state, onInstall, onDelete, onRun, onStop, onSetDefault, onOpenFolder, onViewLogs, onDetail }: { model: LocalCatalogModel; installedModel?: LocalInstalledModel; installed: boolean; state: ModelState; onInstall: () => void; onDelete: () => void; onRun: () => void; onStop: () => void; onSetDefault: () => void; onOpenFolder: () => void | Promise<void>; onViewLogs: () => void; onDetail: () => void }) {
  const { t } = useLocale();
  const quant = model.quantizations.find((item) => item.name === installedModel?.parameters.quantization) ?? quantOf(model);
  const contextTokens = installedModel?.parameters.context_tokens ?? model.context_tokens;
  const activateDetails = (event: ReactKeyboardEvent<HTMLElement>) => {
    if (event.target !== event.currentTarget || !["Enter", " "].includes(event.key)) return;
    event.preventDefault();
    onDetail();
  };
  return <article className="resource-card model-card" tabIndex={0} aria-label={`${model.name} · ${t("details")}`} onKeyDown={activateDetails}><div className="resource-card-top"><div className="model-card-heading"><div className="model-avatar"><ModelIcon modelId={model.id} displayName={model.name} /></div><div className="resource-card-title"><h3>{model.name}</h3><ModelStateChip state={state} /></div></div><ModelActionMenu installed={installed} running={state === "running"} onDelete={onDelete} onSetDefault={onSetDefault} onOpenFolder={onOpenFolder} onViewLogs={onViewLogs} /></div><p className="resource-card-description">{model.capabilities.map((capability) => localizedCapability(capability, t)).join(" · ")}</p><code>{model.repo}</code><div className="model-facts"><span>{quant.name}</span><span>{formatBytes(quant.size_bytes)}</span><span>{formatContext(contextTokens)} {t("contextShort")}</span></div><div className="model-card-footer"><span className={cn("compatibility", state === "incompatible" && "is-warning")}><Check size={13} /> {state === "incompatible" ? t("memoryWarning") : `${t("compatible")} · ~${formatBytes(model.compatible_min_memory_bytes)}`}</span><div><ActionButton variant="quiet" onClick={onDetail}>{t("details")}</ActionButton>{state === "running" ? <ActionButton icon={Square} onClick={onStop}>{t("stop")}</ActionButton> : installed ? <ActionButton icon={Play} onClick={onRun}>{t("run")}</ActionButton> : <ActionButton icon={Download} onClick={onInstall}>{t("installModel")}</ActionButton>}</div></div></article>;
}

function ModelActionMenu({ installed, running, onDelete, onSetDefault, onOpenFolder, onViewLogs }: { installed: boolean; running: boolean; onDelete: () => void; onSetDefault: () => void; onOpenFolder: () => void | Promise<void>; onViewLogs: () => void }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const closeOnPointerDown = (event: PointerEvent) => {
      if (menuRef.current && !menuRef.current.contains(event.target as Node)) setOpen(false);
    };
    const closeOnKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setOpen(false);
        triggerRef.current?.focus();
      }
    };
    document.addEventListener("pointerdown", closeOnPointerDown);
    document.addEventListener("keydown", closeOnKeyDown);
    return () => {
      document.removeEventListener("pointerdown", closeOnPointerDown);
      document.removeEventListener("keydown", closeOnKeyDown);
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const frame = requestAnimationFrame(() => {
      menuRef.current?.querySelector<HTMLButtonElement>('[role="menuitem"]:not([disabled])')?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [open]);

  const moveMenuFocus = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const items = Array.from(menuRef.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not([disabled])') ?? []);
    if (!items.length || !["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const current = items.indexOf(document.activeElement as HTMLButtonElement);
    const next = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 : (current + (event.key === "ArrowUp" ? -1 : 1) + items.length) % items.length;
    items[next]?.focus();
  };

  return <div ref={menuRef} className="model-action-wrap"><button ref={triggerRef} type="button" className="feature-icon-button" aria-label={t("modelActions")} aria-expanded={open} aria-haspopup="menu" onClick={() => setOpen((value) => !value)}><MoreHorizontal size={16} /></button>{open && <div className="model-action-menu" role="menu" aria-label={t("modelActions")} onKeyDown={moveMenuFocus}><button type="button" disabled={!installed || running} role="menuitem" onClick={() => { onSetDefault(); setOpen(false); }}>{t("setDefault")}</button><button type="button" disabled={!installed} role="menuitem" onClick={() => { void onOpenFolder(); setOpen(false); }}>{t("openModelFolder")}</button><button type="button" role="menuitem" onClick={() => { onViewLogs(); setOpen(false); }}>{t("logs")}</button>{installed && !confirming && <button type="button" className="is-danger" role="menuitem" onClick={() => setConfirming(true)}><Trash2 size={13} /> {t("deleteModel")}</button>}{confirming && <div className="model-delete-confirm"><span>{t("confirmDeleteModelFiles")}</span><div><button type="button" onClick={() => setConfirming(false)}>{t("cancel")}</button><button type="button" className="is-danger" onClick={() => { onDelete(); setConfirming(false); setOpen(false); }}>{t("delete")}</button></div></div>}</div>}</div>;
}

function ConfiguredCloudModelCard({ model, provider, isDefault, onRefresh }: { model: Model; provider: Provider; isDefault: boolean; onRefresh: () => void }) {
  const { t } = useLocale();
  const [editing, setEditing] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<TestRunResult | null>(null);
  const toggleMutation = useMutation({ mutationFn: () => setModelEnabled(model.id, !model.enabled), onSuccess: onRefresh });
  const cloneMutation = useMutation({ mutationFn: () => cloneModel(model.id), onSuccess: onRefresh });
  const defaultMutation = useMutation({ mutationFn: () => setDefaultModel(model.id), onSuccess: onRefresh });
  const deleteMutation = useMutation({ mutationFn: () => deleteModel(model.id), onSuccess: onRefresh });
  const runTest = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      setTestResult(await testProvider({ provider_id: provider.id, model_id: model.id, prompt: "Say hello in one word." }));
    } catch (reason) {
      setTestResult({ status: "failed", first_token_ms: null, total_ms: null, tokens_per_second: null, input_tokens: null, output_tokens: null, output_sample: null, error_message: String(reason) });
    } finally {
      setTesting(false);
    }
  };
  const status = provider.enabled && model.enabled ? "ready" : "neutral";
  const protocolLabel = provider.protocol === "openai" ? "OpenAI" : "Anthropic";
  // 图标链路与设置页模型卡一致：模型名匹配品牌 → Provider 品牌 → ModelIcon 兜底
  const brands = useProviderBrands();
  const brand = resolveModelBrand(`${model.model_key} ${model.display_name}`, provider, brands);
  return (
    <article className="resource-card model-card configured-cloud-model-card" tabIndex={0} aria-label={`${model.display_name} · ${t("editModel")}`} onKeyDown={(event) => { if (event.target === event.currentTarget && ["Enter", " "].includes(event.key)) { event.preventDefault(); setEditing(true); } }}>
      <div className="resource-card-top">
        <div className="model-card-heading"><div className="model-avatar"><ProviderBrandIcon brand={brand} fallbackId={`${provider.name}-${model.model_key}`} fallbackName={model.display_name} size={22} /></div><div className="resource-card-title"><h3>{model.display_name}</h3><span className="model-protocol-badge">{protocolLabel}</span></div></div>
        <div className="model-card-statuses"><StatusChip status={status} label={provider.enabled && model.enabled ? t("configuredState") : t("disabled")} />{isDefault && <span className="model-default-badge"><Star size={11} /> {t("currentDefault")}</span>}</div>
      </div>
      <p className="resource-card-description">{model.model_key}</p>
      <div className="model-facts"><span>{provider.name}</span><span>{endpointLabelForFeature(model.endpoint_mode, t)}</span><span>{model.context_window_tokens ? `${Math.round(model.context_window_tokens / 1024)}k ${t("contextShort")}` : "—"}</span></div>
      <div className="model-card-footer"><span className="compatibility"><KeyRound size={13} /> {provider.base_url}</span><div className="configured-model-actions"><button type="button" className="feature-icon-button" onClick={() => setEditing(true)} title={t("editModel")} aria-label={t("editModel")}><PencilLine size={13} /></button><button type="button" className="feature-icon-button" onClick={() => void runTest()} disabled={testing} title={t("testConnection")} aria-label={t("testConnection")}>{testing ? <Loader2 size={13} className="spin" /> : <Zap size={13} />}</button><button type="button" className="feature-icon-button" onClick={() => cloneMutation.mutate()} disabled={cloneMutation.isPending} title={t("copy")} aria-label={t("copy")}><Copy size={13} /></button><button type="button" className="feature-icon-button" onClick={() => defaultMutation.mutate()} disabled={isDefault || defaultMutation.isPending} title={t("setDefault")} aria-label={t("setDefault")}><Star size={13} /></button><button type="button" className="feature-icon-button is-danger" onClick={() => { if (window.confirm(t("deleteModelConfirm", { name: model.display_name }))) deleteMutation.mutate(); }} disabled={deleteMutation.isPending} title={t("deleteModel")} aria-label={t("deleteModel")}><Trash2 size={13} /></button></div></div>
      <div className="configured-model-status"><span className={cn("feature-status", testResult?.status === "success" ? "is-ready" : testResult?.status === "failed" ? "is-error" : "is-neutral")}>{testResult ? (testResult.status === "success" ? t("success") : t("failedLower")) : model.enabled ? t("enabled") : t("disabled")}</span><button type="button" className="feature-text-button" onClick={() => toggleMutation.mutate()} disabled={toggleMutation.isPending}>{model.enabled ? t("disabled") : t("enabled")}</button>{testResult?.output_sample && <span className="configured-model-test-sample">{testResult.output_sample}</span>}</div>
      {editing && <ConfiguredModelEditForm model={model} onClose={() => setEditing(false)} onSuccess={() => { setEditing(false); onRefresh(); }} />}
    </article>
  );
}

function ConfiguredModelEditForm({ model, onClose, onSuccess }: { model: Model; onClose: () => void; onSuccess: () => void }) {
  const { t } = useLocale();
  const [modelKey, setModelKey] = useState(model.model_key);
  const [displayName, setDisplayName] = useState(model.display_name);
  const [endpointMode, setEndpointMode] = useState(model.endpoint_mode);
  const [contextWindow, setContextWindow] = useState(model.context_window_tokens ?? 128000);
  const [maxOutput, setMaxOutput] = useState(model.max_output_tokens ?? 4096);
  const mutation = useMutation({ mutationFn: () => updateModel({ id: model.id, model_key: modelKey.trim(), display_name: displayName.trim() || modelKey.trim(), endpoint_mode: endpointMode, context_window_tokens: contextWindow, max_output_tokens: maxOutput }), onSuccess });
  return <div className="configured-model-edit" onClick={(event) => event.stopPropagation()}><div className="form-stack"><label><span>{t("modelKey")}</span><input value={modelKey} onChange={(event) => setModelKey(event.target.value)} /></label><label><span>{t("displayName")}</span><input value={displayName} onChange={(event) => setDisplayName(event.target.value)} /></label><label><span>{t("endpoint")}</span><Select value={endpointMode} onValueChange={(value) => setEndpointMode(value as Model["endpoint_mode"])}><SelectTrigger><SelectValue /></SelectTrigger><SelectContent><SelectItem value="chat_completions">{t("chatCompletions")}</SelectItem><SelectItem value="responses">{t("responses")}</SelectItem><SelectItem value="messages">{t("messages")}</SelectItem><SelectItem value="custom">{t("custom")}</SelectItem></SelectContent></Select></label><label><span>{t("contextWindow")}</span><input type="number" min={1} value={contextWindow} onChange={(event) => setContextWindow(Number(event.target.value))} /></label><label><span>{t("maxOutput")}</span><input type="number" min={1} value={maxOutput} onChange={(event) => setMaxOutput(Number(event.target.value))} /></label></div><div className="configured-model-edit-actions"><button type="button" className="feature-button is-secondary" onClick={onClose}>{t("cancel")}</button><button type="button" className="feature-button is-primary" onClick={() => mutation.mutate()} disabled={!modelKey.trim() || mutation.isPending}>{mutation.isPending ? t("saving") : t("saveChanges")}</button></div>{mutation.error && <p className="feature-error">{String(mutation.error)}</p>}</div>;
}

function endpointLabelForFeature(mode: Model["endpoint_mode"], translate: (key: string) => string): string {
  if (mode === "chat_completions") return translate("chatCompletions");
  if (mode === "responses") return translate("responses");
  if (mode === "messages") return translate("messages");
  return mode;
}

function LocalModelDetail({ model, tauri, installed, onInstall, onClose }: { model: LocalCatalogModel; tauri: boolean; installed: boolean; onInstall: () => void; onClose: () => void }) {
  const { t } = useLocale();
  const quant = quantOf(model);
  const [parameters, setParameters] = useState<LocalModelParameters>({ quantization: quant.name, context_tokens: model.context_tokens, kv_cache_type: "f16", vision: false, mtp: false, chat_template: null });
  const [saved, setSaved] = useState(false);
  const { data: storedParameters } = useQuery({ queryKey: ["local-model-parameters", model.id], queryFn: () => localModelParameters(model.id), enabled: tauri });
  const { data: estimate } = useQuery({ queryKey: ["local-model-estimate", model.id, parameters], queryFn: () => localModelEstimate(model.id, parameters), enabled: tauri });
  const { data: logs = [] } = useQuery({ queryKey: ["local-model-logs", model.id], queryFn: () => localModelLogs(model.id), enabled: tauri && installed });
  const saveMutation = useMutation({ mutationFn: () => localModelSetParameters(model.id, parameters), onSuccess: () => setSaved(true) });
  useEffect(() => { if (storedParameters) setParameters(storedParameters); }, [storedParameters]);
  return <DetailDialog title={model.name} onClose={onClose} footer={<><ActionButton variant="secondary" onClick={onClose}>{t("close")}</ActionButton>{installed ? <ActionButton onClick={() => saveMutation.mutate()} disabled={!tauri}>{t("saveParameters")}</ActionButton> : <ActionButton icon={Download} onClick={onInstall}>{t("installModel")}</ActionButton>}</>}>
    <div className="detail-overview"><div className="model-avatar"><ModelIcon modelId={model.id} displayName={model.name} /></div><div><h3>{model.name}</h3><p>{model.repo} · {model.source}</p></div></div>
    <div className="detail-stat-grid"><div><span>{t("architecture")}</span><strong>{model.architecture}</strong></div><div><span>{t("parameters")}</span><strong>{model.parameter_count}</strong></div><div><span>{t("configuredContext")}</span><strong>{formatContext(parameters.context_tokens)}</strong></div><div><span>{t("license")}</span><strong>{model.license}</strong></div></div>
    <div className="form-stack"><label><span>{t("quantization")}</span><Select value={parameters.quantization} onValueChange={(value) => setParameters((current) => ({ ...current, quantization: value }))}><SelectTrigger><SelectValue /></SelectTrigger><SelectContent>{model.quantizations.map((item) => <SelectItem key={item.name} value={item.name}>{item.name} · {formatBytes(item.size_bytes)}</SelectItem>)}</SelectContent></Select></label><label><span>{t("contextTokens")}</span><input type="number" min={512} max={model.context_tokens} step={512} value={parameters.context_tokens} onChange={(event) => setParameters((current) => ({ ...current, context_tokens: Number(event.target.value) }))} /></label><label><span>{t("kvCache")}</span><Select value={parameters.kv_cache_type} onValueChange={(value) => setParameters((current) => ({ ...current, kv_cache_type: value }))}><SelectTrigger><SelectValue /></SelectTrigger><SelectContent><SelectItem value="f16">F16</SelectItem><SelectItem value="q8">Q8</SelectItem></SelectContent></Select></label><label className="form-checkbox"><input type="checkbox" checked={parameters.vision} onChange={(event) => setParameters((current) => ({ ...current, vision: event.target.checked }))} /><span>{t("visionInput")}</span></label><label className="form-checkbox"><input type="checkbox" checked={parameters.mtp} onChange={(event) => setParameters((current) => ({ ...current, mtp: event.target.checked }))} /><span>{t("mtp")}</span></label><label><span>{t("chatTemplate")}</span><input value={parameters.chat_template ?? ""} placeholder="Auto" onChange={(event) => setParameters((current) => ({ ...current, chat_template: event.target.value || null }))} /></label></div>
    <div className="detail-callout"><Info size={15} /><span>{estimate ? `${estimate.fits_device ? t("fitsDevice") : t("memoryWarning")} · ${t("memoryEstimate")} ${formatBytes(estimate.estimated_memory_bytes)}${estimate.available_memory_bytes ? ` / ${formatBytes(estimate.available_memory_bytes)}` : ""}` : t("estimateHint")}</span></div>{saved && <p className="text-xs text-status-success">{t("parametersSaved")}</p>}{logs.length > 0 && <div className="detail-list"><strong>{t("logs")}</strong>{logs.slice(-4).map((log: LocalModelLogEntry) => <div key={`${log.at_ms}-${log.message}`}><span>{new Date(log.at_ms).toLocaleTimeString()}</span><strong>{log.message}</strong></div>)}</div>}
  </DetailDialog>;
}
