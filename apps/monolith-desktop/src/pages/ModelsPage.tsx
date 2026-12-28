// ModelsPage — 模型 / 智能体 / 协作 控制面板
//
// 三个页签：
// - Models：Provider 与模型管理（连接测试、模型增删）
// - Agents：智能体档案（角色 / 模型 / Prompt / 预算 / 工具权限 / 能力路由）
// - Team：多智能体协作任务（运行中 / 排队 / 完成 / 失败，取消与重试）

import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import {
  Package,
  Plus,
  Trash2,
  Pencil,
  X,
  Zap,
  CheckCircle2,
  XCircle,
  Key,
  ChevronDown,
  ChevronRight,
  Bot,
  Shield,
  Route as RouteIcon,
  Square,
  Loader2,
  Clock,
  AlertCircle,
  RotateCcw,
  Save,
  Server,
  Play,
  Search,
  PencilLine,
  Star,
} from "lucide-react";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";
import { useAppStore } from "../store/app";
import { ModelIcon, resolveModelBrand } from "../components/ai/ModelIcon";
import { ProviderBrandIcon, testSummaryLine } from "../components/models/CloudModelConfiguration";
import { useProviderBrands } from "../components/TaskComposer";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "../components/ui/select";
import {
  listProviders,
  createProvider,
  deleteProvider,
  listModels,
  getModelHealth,
  createModel,
  deleteModel,
  testProvider,
  getApiKeyMask,
  listAgents,
  createAgent,
  updateAgent,
  deleteAgent,
  listToolGrants,
  grantTool,
  revokeTool,
  listTools,
  listRoutes,
  createRoute,
  deleteRoute,
  simulateRoute,
  teamSnapshot,
  teamCancelTask,
  teamPauseTask,
  teamResumeTask,
  teamTakeoverTask,
  teamRetryTask,
  teamGetBudget,
  listCollaborationPools,
  setDefaultModel,
  getDefaultModel,
  updateModel,
  setModelEnabled,
  cloneModel,
  type Provider,
  type Model,
  type Agent,
  type AgentRoute,
  type RouteEvaluation,
  type TestRunResult,
  type AgentTask,
  type CollaborationPoolRecord,
} from "../lib/ipc";

type Tab = "models" | "agents" | "team";
type CatalogTab = "local" | "official" | "custom";
type ProtocolFilter = "all" | Provider["protocol"];
type CatalogModel = { id: string; name: string; descriptionKey: string; accent: string; badge?: string; context: string; capabilities: string };

const TAB_KEY = "models.activeTab";
const CATALOG_KEY = "models.catalogTab";
const PROTOCOL_KEY = "monolith.models.protocolTab";
const TAB_ICONS: Record<Tab, React.ReactNode> = { models: <Server size={15} />, agents: <Bot size={15} />, team: <Play size={15} /> };

const CATALOG: Record<Exclude<CatalogTab, "custom">, CatalogModel[]> = {
  local: [
    { id: "qwen3.5", name: "qwen3.5", descriptionKey: "catalogQwen35", accent: "#4d78ff", badge: "Preset", context: "128k ctx", capabilities: "Vision · Tools" },
    { id: "qwen3.6", name: "qwen3.6", descriptionKey: "catalogQwen36", accent: "#4d78ff", badge: "Preset", context: "128k ctx", capabilities: "Reasoning · Tools" },
    { id: "kimi-k2.7-code", name: "kimi-k2.7-code", descriptionKey: "catalogKimi", accent: "#3f4148", badge: "Preset", context: "256k ctx", capabilities: "Code · Tools" },
    { id: "minimax-m2.7", name: "minimax-m2.7", descriptionKey: "catalogMinimax", accent: "#f04c87", badge: "Preset", context: "128k ctx", capabilities: "Planning · Text" },
    { id: "deepseek-v4-pro", name: "DeepSeek–V4–Pro", descriptionKey: "catalogDeepseek", accent: "#5669ff", badge: "Preset", context: "128k ctx", capabilities: "Reasoning · Code" },
  ],
  official: [
    { id: "gpt-4.1", name: "GPT-4.1", descriptionKey: "catalogGpt", accent: "#111113", badge: "Cloud", context: "128k ctx", capabilities: "Tools · Vision" },
    { id: "anthropic-sonnet-4", name: "Anthropic Sonnet 4", descriptionKey: "catalogAnthropic", accent: "#c27b50", badge: "Cloud", context: "200k ctx", capabilities: "Code · Vision" },
    { id: "gemini-2.5-pro", name: "Gemini 2.5 Pro", descriptionKey: "catalogGemini", accent: "#4d78ff", badge: "Cloud", context: "1m ctx", capabilities: "Vision · Tools" },
  ],
};

const STANDARD_TOOLS = [
  { name: "agent.delegate", descriptionKey: "toolShellExec", risk: "medium" },
  { name: "file.read", descriptionKey: "toolReadFile", risk: "read_only" },
  { name: "file.list", descriptionKey: "toolListDirectory", risk: "read_only" },
  { name: "file.search", descriptionKey: "toolSearchFiles", risk: "read_only" },
  { name: "file.write", descriptionKey: "toolWriteFiles", risk: "medium" },
  { name: "file.patch", descriptionKey: "toolPatchFiles", risk: "medium" },
  { name: "shell.exec", descriptionKey: "toolShellExec", risk: "high" },
  { name: "git.status", descriptionKey: "toolGitStatus", risk: "read_only" },
  { name: "git.checkpoint", descriptionKey: "toolGitCheckpoint", risk: "low" },
  { name: "git.diff", descriptionKey: "toolGitDiff", risk: "read_only" },
];

const CAPABILITIES = ["vision.input", "tool.call", "json.schema", "reasoning.effort"];

/** Radix SelectItem 不接受空字符串值：空选项（未选模型/代理等）用哨兵映射回 ""。 */
const EMPTY_SELECT_VALUE = "__none__";
/** 表单内 Select 触发器与 .zinput 输入框的观感对齐（高度 36 / 圆角 8 / 同底色同描边）。 */
const ZFORM_SELECT_TRIGGER = "h-9 rounded-lg border-border-strong bg-surface";

function roleLabel(role: string, translate: (key: string) => string): string {
  const key = `role${role.charAt(0).toUpperCase()}${role.slice(1)}`;
  const value = translate(key);
  return value === key ? role : value;
}

function endpointLabel(mode: string, translate: (key: string) => string): string {
  if (mode === "chat_completions") return translate("chatCompletions");
  if (mode === "responses") return translate("responses");
  if (mode === "messages") return translate("messages");
  return mode;
}

const TASK_STATUS: Record<string, { labelKey: string; dot: string }> = {
  pending: { labelKey: "pendingStatus", dot: "var(--muted-2)" },
  queued: { labelKey: "queued", dot: "#d97706" },
  running: { labelKey: "running", dot: "#3b82f6" },
  waiting_deps: { labelKey: "waitingDeps", dot: "#d97706" },
  completed: { labelKey: "completedStatus", dot: "#30a46c" },
  failed: { labelKey: "failedStatus", dot: "var(--danger)" },
  cancelled: { labelKey: "cancelledStatus", dot: "var(--muted-2)" },
  paused: { labelKey: "pausedStatus", dot: "#8b5cf6" },
  skipped: { labelKey: "skippedStatus", dot: "var(--muted-2)" },
};

export function ModelsPage() {
  const { t } = useLocale();
  const [tab, setTab] = useState<Tab>(() => {
    const v = localStorage.getItem(TAB_KEY);
    return v === "models" || v === "agents" || v === "team" ? v : "models";
  });
  const [catalogTab, setCatalogTab] = useState<CatalogTab>(() => {
    const v = localStorage.getItem(CATALOG_KEY);
    return v === "local" || v === "official" || v === "custom" ? v : "local";
  });
  const selectTab = (t: Tab) => {
    localStorage.setItem(TAB_KEY, t);
    setTab(t);
  };
  const selectCatalog = (t: CatalogTab) => {
    localStorage.setItem(CATALOG_KEY, t);
    setCatalogTab(t);
  };

  return (
    <div className="models-page models-catalog-page">
       <header className="models-catalog-head"><div><h1>{t("models")}</h1><p>{t("modelsDescription")}</p></div><button className="models-manage-button" onClick={() => selectCatalog("custom")}><Bot size={14} /> {t("manageCatalog")}</button></header>
       <div className="models-catalog-tabs" role="tablist">
         {(["local", "official", "custom"] as CatalogTab[]).map((item) => <button key={item} role="tab" aria-selected={catalogTab === item} className={cn(catalogTab === item && "active")} onClick={() => selectCatalog(item)}>{item === "local" ? t("presetCatalog") : item === "official" ? t("cloudCatalog") : t("manageCatalog")}</button>)}
       </div>
       {catalogTab !== "custom" ? <ModelCatalog tab={catalogTab} /> : <div className="models-custom-workspace"><div className="models-tabs" role="tablist">{(["models", "agents", "team"] as Tab[]).map((item) => <button key={item} role="tab" aria-selected={tab === item} onClick={() => selectTab(item)} className={cn("models-tab", tab === item && "active")}>{TAB_ICONS[item]}<span>{item === "models" ? t("providers") : item === "agents" ? t("agents") : t("team")}</span></button>)}</div><div className="models-body">{tab === "models" && <ModelsTab />}{tab === "agents" && <AgentsTab />}{tab === "team" && <TeamTab />}</div></div>}
    </div>
  );
}

function ModelCatalog({ tab }: { tab: Exclude<CatalogTab, "custom"> }) {
  const { t } = useLocale();
  const setPage = useAppStore((state) => state.setPage);
  const selectedModelId = useAppStore((state) => state.selectedModelId);
  const setSelectedModelId = useAppStore((state) => state.setSelectedModelId);
  const queryClient = useQueryClient();
  const { data: configuredModels = [], isLoading: modelsLoading } = useQuery({ queryKey: ["models", "catalog"], queryFn: () => listModels() });
  const { data: providers = [] } = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const { data: agents = [] } = useQuery({ queryKey: ["agents"], queryFn: listAgents });
  const [filter, setFilter] = useState<"all" | "installed">(() => localStorage.getItem("monolith.models.catalogFilter") === "installed" ? "installed" : "all");
  const [menuId, setMenuId] = useState<string | null>(null);
  const [detailId, setDetailId] = useState<string | null>(null);
  const [catalogError, setCatalogError] = useState("");
  const models = CATALOG[tab];
  const configuredIds = new Set(configuredModels.map((model) => model.model_key));
  const isInstalled = (id: string) => configuredIds.has(id);
  const installedModel = (id: string) => configuredModels.find((model) => model.model_key === id);
  const selectedModel = selectedModelId ? configuredModels.find((model) => model.id === selectedModelId) : undefined;
  const defaultModel = selectedModel?.model_key ?? "";
  const installMutation = useMutation({
    mutationFn: async () => { throw new Error(t("configureProviderFirst")); },
    onSuccess: () => { setCatalogError(""); void queryClient.invalidateQueries({ queryKey: ["models"] }); },
    onError: (error: unknown) => setCatalogError(error instanceof Error ? error.message : String(error)),
  });
  const removeMutation = useMutation({
    mutationFn: async (id: string) => {
      const model = installedModel(id);
      if (!model) throw new Error(t("noModelsConfigured"));
      return deleteModel(model.id);
    },
    onSuccess: () => { setCatalogError(""); void queryClient.invalidateQueries({ queryKey: ["models"] }); },
    onError: (error: unknown) => setCatalogError(error instanceof Error ? error.message : String(error)),
  });
  const defaultMutation = useMutation({
    mutationFn: async (id: string) => {
      const model = installedModel(id);
      if (!model) throw new Error(t("noModelsConfigured"));
      const defaultAgent = agents.find((agent) => agent.is_orchestrator) ?? agents[0];
      await setDefaultModel(model.id);
      return defaultAgent ? updateAgent({ id: defaultAgent.id, default_model_id: model.id }) : null;
    },
    onSuccess: () => {
      setCatalogError("");
      queryClient.invalidateQueries({ queryKey: ["agents"] });
      setMenuId(null);
    },
    onError: (error: unknown) => setCatalogError(error instanceof Error ? error.message : String(error)),
  });
  const toggleInstall = (id: string) => {
    if (isInstalled(id)) removeMutation.mutate(id);
    else setPage("settings");
  };
  const setAsDefault = (id: string) => {
    const model = installedModel(id);
    if (!model) return;
    setSelectedModelId(model.id);
    defaultMutation.mutate(id);
  };
  const selectFilter = (next: "all" | "installed") => {
    setFilter(next);
    localStorage.setItem("monolith.models.catalogFilter", next);
  };
  const visibleModels = models.filter((model) => filter === "all" || isInstalled(model.id));
  const labels = { all: t("all"), installed: t("configuredState"), count: (n: number) => t("modelCount", { count: n }), installedState: t("configuredState"), addConfig: t("addConfig"), connect: t("connect"), default: t("setDefault"), current: t("currentDefault"), remove: t("remove"), set: t("setDefault") };
  return (
    <div className="models-catalog-content" onClick={() => menuId && setMenuId(null)}>
      <div className="models-catalog-filters">
        <button className={cn(filter === "all" && "active")} onClick={() => selectFilter("all")}>{labels.all}</button>
        <button className={cn(filter === "installed" && "active")} onClick={() => selectFilter("installed")}>{labels.installed}</button>
        <span>{labels.count(visibleModels.length)}</span>
      </div>
      {catalogError && <p className="models-catalog-error" role="alert">{catalogError}</p>}
      {providers.length === 0 && (
        <div className="models-catalog-notice" role="status">
          <span>{tab === "local" ? t("localRuntimeComingSoon") : t("providerSetupDescription")}</span>
          <button type="button" onClick={() => setPage("settings")}>{t("configureProviderAction")}</button>
        </div>
      )}
      <div className="models-card-grid">
        {modelsLoading && <div className="models-catalog-empty"><Package size={22} /><span>{t("loading")}</span></div>}
        {!modelsLoading && visibleModels.length === 0 && <div className="models-catalog-empty"><Package size={22} /><span>{t("noInstalledModels")}</span></div>}
        {visibleModels.map((model) => (
          <article
            key={model.id}
            className="model-catalog-card"
            role="group"
            aria-label={model.name}
            tabIndex={0}
            onClick={() => setDetailId(model.id)}
            onKeyDown={(event) => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); setDetailId(model.id); } }}
          >
            <div className="model-card-top">
              <div className="model-glyph" style={{ color: model.accent, borderColor: `${model.accent}55` }}><ModelIcon modelId={model.id} displayName={model.name} /></div>
              <strong>{model.name}</strong>
              <div className="model-card-actions">
                <button
                  className={cn("model-install-button", isInstalled(model.id) && "installed")}
                  onClick={(event) => { event.stopPropagation(); toggleInstall(model.id); }}
                  disabled={installMutation.isPending || removeMutation.isPending || (!isInstalled(model.id) && providers.length === 0)}
                >
                  {isInstalled(model.id) ? labels.installedState : tab === "local" ? labels.addConfig : labels.connect}
                </button>
                <button
                  className="model-menu-trigger"
                  aria-label={t("modelActions")}
                  onClick={(event) => { event.stopPropagation(); setMenuId(menuId === model.id ? null : model.id); }}
                >
                  <ChevronDown size={12} />
                </button>
                {menuId === model.id && (
                  <div className="model-action-menu" onClick={(event) => event.stopPropagation()}>
                     <button onClick={() => toggleInstall(model.id)}>{isInstalled(model.id) ? labels.remove : (tab === "local" ? labels.addConfig : labels.connect)}</button>
                     <button disabled={!isInstalled(model.id)} onClick={() => setAsDefault(model.id)}>{defaultModel === model.id ? labels.current : labels.set}</button>
                  </div>
                )}
              </div>
            </div>
            <p>{t(model.descriptionKey)}</p>
            <div className="model-card-meta">{model.context} · {model.capabilities}</div>
            <footer>
              <span className="model-badge">{tab === "local" ? t("presetCatalog") : t("cloudCatalog")}</span>
              {defaultModel === model.id ? <span className="model-default-badge">{labels.current}</span> : <span className="model-state-label">{isInstalled(model.id) ? labels.installedState : t("availableState")}</span>}
            </footer>
          </article>
        ))}
      </div>
      {detailId && <ModelDetailDialog model={models.find((item) => item.id === detailId) ?? null} configured={installedModel(detailId)} onClose={() => setDetailId(null)} />}
    </div>
  );
}

function ModelDetailDialog({ model, configured, onClose }: { model: CatalogModel | null; configured?: { display_name: string; model_key: string; provider_id: string } | null; onClose: () => void }) {
  const { t } = useLocale();
  if (!model) return null;
  return (
    <div className="model-detail-backdrop" role="presentation" onClick={onClose}>
      <section className="model-detail-dialog" role="dialog" aria-modal="true" aria-labelledby="model-detail-title" onClick={(event) => event.stopPropagation()}>
        <div className="model-detail-head"><div className="model-glyph" style={{ color: model.accent, borderColor: `${model.accent}55` }}><ModelIcon modelId={model.id} displayName={model.name} /></div><div><h2 id="model-detail-title">{model.name}</h2><p>{t(model.descriptionKey)}</p></div><button type="button" onClick={onClose} aria-label={t("close")}>×</button></div>
        <div className="model-detail-grid"><span>{t("contextWindow")}</span><strong>{model.context}</strong><span>{t("capabilities")}</span><strong>{model.capabilities}</strong><span>{t("statusLabel")}</span><strong>{configured ? t("configuredState") : t("availableState")}</strong></div>
      </section>
    </div>
  );
}

// ══════════════════════════════════════════════════════
// Models 页签 — Provider 与模型
// ══════════════════════════════════════════════════════

function ModelsTab() {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [showForm, setShowForm] = useState(false);
  const [protocol, setProtocol] = useState<ProtocolFilter>(() => {
    const value = localStorage.getItem(PROTOCOL_KEY);
    return value === "openai" || value === "anthropic" ? value : "all";
  });
  const [search, setSearch] = useState("");
  const [showDisabled, setShowDisabled] = useState(false);
  const { data: providers = [] } = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const { data: models = [], isLoading: modelsLoading } = useQuery({
    queryKey: ["models", "management"],
    queryFn: () => listModels(),
  });
  const { data: defaultModelId } = useQuery({ queryKey: ["default-model"], queryFn: getDefaultModel });

  const deleteMutation = useMutation({
    mutationFn: (id: string) => deleteProvider(id),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["providers"] });
      void queryClient.invalidateQueries({ queryKey: ["models"] });
    },
  });

  const providerById = new Map(providers.map((provider) => [provider.id, provider]));
  const normalizedSearch = search.trim().toLocaleLowerCase();
  const visibleModels = models.filter((model) => {
    const provider = providerById.get(model.provider_id);
    if (!provider || (protocol !== "all" && provider.protocol !== protocol)) return false;
    if (!showDisabled && !model.enabled) return false;
    if (!normalizedSearch) return true;
    return [model.display_name, model.model_key, provider.name, provider.base_url]
      .join(" ")
      .toLocaleLowerCase()
      .includes(normalizedSearch);
  });

  const refreshModels = () => {
    void queryClient.invalidateQueries({ queryKey: ["models"] });
    void queryClient.invalidateQueries({ queryKey: ["default-model"] });
  };
  const selectProtocol = (next: ProtocolFilter) => {
    setProtocol(next);
    localStorage.setItem(PROTOCOL_KEY, next);
  };
  const moveProtocol = (event: React.KeyboardEvent<HTMLButtonElement>, current: ProtocolFilter) => {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    const tabs: ProtocolFilter[] = ["all", "openai", "anthropic"];
    const index = tabs.indexOf(current);
    const next = tabs[(index + (event.key === "ArrowRight" ? 1 : -1) + tabs.length) % tabs.length];
    selectProtocol(next);
    event.currentTarget.parentElement?.querySelector<HTMLButtonElement>(`[data-protocol="${next}"]`)?.focus();
  };

  return (
    <div className="models-management space-y-4">
      <div className="models-management-head">
        <div>
          <p className="models-hint">{t("providerHint")}</p>
          <p className="models-management-caption">{t("modelManagementHint")}</p>
        </div>
        <button className="zbtn" onClick={() => setShowForm(!showForm)}>
          <Plus size={14} /> {t("addProvider")}
        </button>
      </div>

      {showForm && (
        <ProviderForm
          onClose={() => setShowForm(false)}
          onSuccess={() => {
            setShowForm(false);
            queryClient.invalidateQueries({ queryKey: ["providers"] });
          }}
        />
      )}

      <div className="models-protocol-tabs" role="tablist" aria-label={t("protocol")}> 
        {(["all", "openai", "anthropic"] as ProtocolFilter[]).map((item) => (
          <button
            key={item}
            type="button"
            role="tab"
            data-protocol={item}
            aria-selected={protocol === item}
            className={cn(protocol === item && "active")}
            onClick={() => selectProtocol(item)}
            onKeyDown={(event) => moveProtocol(event, item)}
          >
            {item === "all" ? t("all") : item === "openai" ? "OpenAI" : "Anthropic"}
          </button>
        ))}
      </div>

      <div className="models-management-toolbar">
        <label className="models-search-field">
          <Search size={14} aria-hidden="true" />
          <span className="sr-only">{t("searchModels")}</span>
          <input
            type="search"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            placeholder={t("searchModels")}
            aria-label={t("searchModels")}
          />
        </label>
        <label className="models-enabled-filter">
          <input type="checkbox" checked={showDisabled} onChange={(event) => setShowDisabled(event.target.checked)} />
          {t("showDisabledModels")}
        </label>
        <span className="models-result-count">{t("modelCount", { count: visibleModels.length })}</span>
      </div>

      {modelsLoading && <div className="models-management-empty" role="status"><Loader2 size={16} className="animate-spin" /> {t("loading")}</div>}
      {!modelsLoading && visibleModels.length === 0 && (
        <div className="models-management-empty" role="status">
          <Package size={22} />
          <div>
            <strong>{t("noModelsInProtocol")}</strong>
            <p>{providers.length === 0 ? t("noProvidersConfigured") : t("addModelToProtocol")}</p>
          </div>
          <button type="button" className="zbtn-outline zbtn-sm" onClick={() => setShowForm(true)}>{t("addProvider")}</button>
        </div>
      )}

      <div className="models-management-grid" role="list" aria-label={t("models")}>
        {visibleModels.map((model) => (
          <ManagedModelCard
            key={model.id}
            model={model}
            provider={providerById.get(model.provider_id)!}
            isDefault={defaultModelId === model.id}
            onRefresh={refreshModels}
          />
        ))}
      </div>

      <div className="models-provider-management">
        <div className="models-provider-management-head">
          <div>
            <h3>{t("providerManagement")}</h3>
            <p>{t("providerManagementHint")}</p>
          </div>
          <span className="zbadge">{t("providerCount", { count: providers.length })}</span>
        </div>

        {providers.length === 0 && !showForm && (
          <div className="zempty">
            <Server size={26} />
            <p className="mt-2 text-sm font-medium">{t("noProvidersConfigured")}</p>
            <p className="mt-0.5 text-xs">{t("providerSetupDescription")}</p>
          </div>
        )}

        {providers.map((provider) => (
          <ProviderCard
            key={provider.id}
            provider={provider}
            onDelete={() => {
              if (window.confirm(t("deleteProviderConfirm", { name: provider.name }))) deleteMutation.mutate(provider.id);
            }}
          />
        ))}
      </div>
    </div>
  );
}

function ManagedModelCard({
  model,
  provider,
  isDefault,
  onRefresh,
}: {
  model: Model;
  provider: Provider;
  isDefault: boolean;
  onRefresh: () => void;
}) {
  const { t } = useLocale();
  const brands = useProviderBrands();
  const [editing, setEditing] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<TestRunResult | null>(null);
  const queryClient = useQueryClient();
  const toggleMutation = useMutation({
    mutationFn: () => setModelEnabled(model.id, !model.enabled),
    onSuccess: onRefresh,
  });
  const cloneMutation = useMutation({
    mutationFn: () => cloneModel(model.id),
    onSuccess: onRefresh,
  });
  const defaultMutation = useMutation({
    mutationFn: () => setDefaultModel(model.id),
    onSuccess: onRefresh,
  });
  const deleteMutation = useMutation({
    mutationFn: () => deleteModel(model.id),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["models"] });
      onRefresh();
    },
  });

  const runTest = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      setTestResult(await testProvider({ provider_id: provider.id, model_id: model.id, prompt: "Say hello in one word." }));
    } catch (error) {
      setTestResult({ status: "failed", first_token_ms: null, total_ms: null, tokens_per_second: null, input_tokens: null, output_tokens: null, output_sample: null, error_message: String(error) });
    } finally {
      setTesting(false);
    }
  };

  return (
    <article className={cn("managed-model-card", !model.enabled && "is-disabled")} role="listitem" tabIndex={0} onKeyDown={(event) => {
      if ((event.key === "Enter" || event.key === " ") && event.target === event.currentTarget) {
        event.preventDefault();
        setEditing(true);
      }
    }}>
      <div className="managed-model-card-head">
        {/* 图标链路与设置页模型卡一致：模型名匹配品牌 → Provider 品牌 → ModelIcon 兜底 */}
        <div className="model-glyph"><ProviderBrandIcon brand={resolveModelBrand(`${model.model_key} ${model.display_name}`, provider, brands)} fallbackId={`${provider.name}-${model.model_key}`} fallbackName={model.display_name} size={20} /></div>
        <div className="min-w-0 flex-1">
          <h3 className="truncate">{model.display_name}</h3>
          <p className="truncate">{model.model_key}</p>
        </div>
        {isDefault && <span className="model-default-badge"><Star size={11} /> {t("currentDefault")}</span>}
      </div>
      <div className="managed-model-card-meta">
        <span>{provider.name}</span>
        <span>{endpointLabel(model.endpoint_mode, t)}</span>
        {model.context_window_tokens && <span>{model.context_window_tokens.toLocaleString()} ctx</span>}
      </div>
      <div className="managed-model-card-status">
        <span className={cn("zbadge", model.enabled ? "zbadge-green" : "zbadge-red")}>{model.enabled ? t("enabled") : t("disabled")}</span>
        {testResult && <span className={cn("text-xs", testResult.status === "success" ? "text-[#30a46c]" : "text-[var(--danger)]")}>{testResult.status === "success" ? t("success") : t("failedLower")}</span>}
        <span className="ml-auto text-xs text-[var(--muted-2)]">{t("keyboardEditHint")}</span>
      </div>
      {testResult?.error_message && <p className="managed-model-error">{testResult.error_message}</p>}
      <div className="managed-model-card-actions">
        <button type="button" className="zicon-btn" onClick={() => setEditing(true)} title={t("editModel")} aria-label={t("editModel")}><PencilLine size={13} /></button>
        <button type="button" className="zicon-btn" onClick={() => void runTest()} disabled={testing} title={t("testConnection")} aria-label={t("testConnection")}>{testing ? <Loader2 size={13} className="animate-spin" /> : <Zap size={13} />}</button>
        <button type="button" className="zicon-btn" onClick={() => toggleMutation.mutate()} disabled={toggleMutation.isPending} title={model.enabled ? t("disableModel") : t("enableModel")} aria-label={model.enabled ? t("disableModel") : t("enableModel")}>{model.enabled ? <Square size={13} /> : <Play size={13} />}</button>
        <button type="button" className="zicon-btn" onClick={() => cloneMutation.mutate()} disabled={cloneMutation.isPending} title={t("copy")} aria-label={t("copy")}>＋</button>
        <button type="button" className="zicon-btn" onClick={() => defaultMutation.mutate()} disabled={isDefault || defaultMutation.isPending} title={t("setDefault")} aria-label={t("setDefault")}><Star size={13} /></button>
        <button type="button" className="zicon-btn zicon-danger" onClick={() => { if (window.confirm(t("deleteModelConfirm", { name: model.display_name }))) deleteMutation.mutate(); }} disabled={deleteMutation.isPending} title={t("deleteModel")} aria-label={t("deleteModel")}><Trash2 size={13} /></button>
      </div>
      {editing && <ModelEditForm model={model} onClose={() => setEditing(false)} onSuccess={() => { setEditing(false); onRefresh(); }} />}
    </article>
  );
}

function ModelEditForm({ model, onClose, onSuccess }: { model: Model; onClose: () => void; onSuccess: () => void }) {
  const { t } = useLocale();
  const [modelKey, setModelKey] = useState(model.model_key);
  const [displayName, setDisplayName] = useState(model.display_name);
  const [endpointMode, setEndpointMode] = useState(model.endpoint_mode);
  const [contextWindow, setContextWindow] = useState(model.context_window_tokens ?? 128000);
  const [maxOutput, setMaxOutput] = useState(model.max_output_tokens ?? 4096);
  const mutation = useMutation({
    mutationFn: () => updateModel({ id: model.id, model_key: modelKey.trim(), display_name: displayName.trim() || modelKey.trim(), endpoint_mode: endpointMode, context_window_tokens: contextWindow, max_output_tokens: maxOutput }),
    onSuccess,
  });
  return (
    <div className="managed-model-edit" onClick={(event) => event.stopPropagation()}>
      <div className="zform-grid">
        <label className="zfield"><span>{t("modelKey")}</span><input className="zinput" value={modelKey} onChange={(event) => setModelKey(event.target.value)} /></label>
        <label className="zfield"><span>{t("displayName")}</span><input className="zinput" value={displayName} onChange={(event) => setDisplayName(event.target.value)} /></label>
        <label className="zfield"><span>{t("endpoint")}</span>
          <Select value={endpointMode} onValueChange={(value) => setEndpointMode(value as Model["endpoint_mode"])}>
            <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("endpoint")}><SelectValue /></SelectTrigger>
            <SelectContent className="z-[240]">
              <SelectItem value="chat_completions">{t("chatCompletions")}</SelectItem>
              <SelectItem value="responses">{t("responses")}</SelectItem>
              <SelectItem value="messages">{t("messages")}</SelectItem>
              <SelectItem value="custom">{t("custom")}</SelectItem>
            </SelectContent>
          </Select>
        </label>
        <label className="zfield"><span>{t("contextWindow")}</span><input className="zinput" type="number" min={1} value={contextWindow} onChange={(event) => setContextWindow(Number(event.target.value))} /></label>
        <label className="zfield"><span>{t("maxOutput")}</span><input className="zinput" type="number" min={1} value={maxOutput} onChange={(event) => setMaxOutput(Number(event.target.value))} /></label>
      </div>
      <div className="managed-model-edit-actions"><button type="button" className="zbtn-outline zbtn-sm" onClick={onClose}>{t("cancel")}</button><button type="button" className="zbtn zbtn-sm" onClick={() => mutation.mutate()} disabled={!modelKey.trim() || mutation.isPending}>{mutation.isPending ? t("saving") : t("saveChanges")}</button></div>
      {mutation.error && <p className="managed-model-error">{String(mutation.error)}</p>}
    </div>
  );
}

function ProviderForm({
  onClose,
  onSuccess,
}: {
  onClose: () => void;
  onSuccess: () => void;
}) {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [name, setName] = useState("");
  const [protocol, setProtocol] = useState("openai");
  const [baseUrl, setBaseUrl] = useState("https://api.openai.com");
  const [apiKey, setApiKey] = useState("");
  const [timeoutMs, setTimeoutMs] = useState(30000);
  const [maxRetries, setMaxRetries] = useState(2);
  const [error, setError] = useState("");

  const mutation = useMutation({
    mutationFn: () =>
      createProvider({
        name,
        protocol,
        base_url: baseUrl,
        api_key: apiKey || undefined,
        timeout_ms: timeoutMs,
        max_retries: maxRetries,
      }),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["providers"] });
      onSuccess();
    },
    onError: (e: unknown) => setError(String(e)),
  });

  return (
    <div className="zcard p-4">
      <h3 className="mb-3 text-sm font-semibold">{t("newProvider")}</h3>
      <div className="zform-grid">
        <label className="zfield">
          <span>{t("name")}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder={t("providerPlaceholder")} className="zinput" />
        </label>
        <label className="zfield">
          <span>{t("protocol")}</span>
          <Select value={protocol} onValueChange={setProtocol}>
            <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("protocol")}><SelectValue /></SelectTrigger>
            <SelectContent className="z-[240]">
              <SelectItem value="openai">{t("openAiCompatible")}</SelectItem>
              <SelectItem value="anthropic">{t("anthropicCompatible")}</SelectItem>
            </SelectContent>
          </Select>
        </label>
        <label className="zfield zfield-span2">
          <span>{t("baseUrl")}</span>
          <input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} className="zinput" />
        </label>
        <label className="zfield zfield-span2">
          <span>{t("apiKey")}</span>
          <input type="password" value={apiKey} onChange={(e) => setApiKey(e.target.value)} placeholder={t("apiKeyPlaceholder")} className="zinput" />
          <small className="zhint">{t("storedKeychain")}</small>
        </label>
        <label className="zfield">
          <span>{t("timeoutMs")}</span>
          <input type="number" value={timeoutMs} onChange={(e) => setTimeoutMs(Number(e.target.value))} className="zinput" />
        </label>
        <label className="zfield">
          <span>{t("maxRetries")}</span>
          <input type="number" value={maxRetries} onChange={(e) => setMaxRetries(Number(e.target.value))} className="zinput" />
        </label>
      </div>

      {error && <p className="mt-2 text-xs text-[var(--danger)]">{error}</p>}

      <div className="mt-3 flex justify-end gap-2">
        <button className="zbtn-outline" onClick={onClose}>{t("cancel")}</button>
        <button className="zbtn" onClick={() => mutation.mutate()} disabled={!name || !baseUrl || mutation.isPending}>
          {mutation.isPending ? t("creating") : t("create")}
        </button>
      </div>
    </div>
  );
}

function ProviderCard({
  provider,
  onDelete,
}: {
  provider: Provider;
  onDelete: () => void;
}) {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [expanded, setExpanded] = useState(true);
  const [showModelForm, setShowModelForm] = useState(false);
  const [testResult, setTestResult] = useState<TestRunResult | null>(null);
  const [testing, setTesting] = useState(false);

  const { data: models = [] } = useQuery({
    queryKey: ["models", provider.id],
    queryFn: () => listModels(provider.id),
  });

  const { data: keyMask } = useQuery({
    queryKey: ["key-mask", provider.id],
    queryFn: () => getApiKeyMask(provider.id),
  });

  const deleteModelMutation = useMutation({
    mutationFn: (id: string) => deleteModel(id),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["models", provider.id] }),
  });
  const toggleModelMutation = useMutation({
    mutationFn: ({ id, enabled }: { id: string; enabled: boolean }) => setModelEnabled(id, enabled),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["models", provider.id] }),
  });
  const cloneModelMutation = useMutation({
    mutationFn: (id: string) => cloneModel(id),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["models", provider.id] }),
  });

  const handleTest = async () => {
    if (models.length === 0) return;
    setTesting(true);
    setTestResult(null);
    try {
      const result = await testProvider({
        provider_id: provider.id,
        model_id: models[0].id,
        prompt: "Say hello in one word.",
      });
      setTestResult(result);
    } catch (e) {
      setTestResult({
        status: "failed",
        first_token_ms: null,
        total_ms: null,
        tokens_per_second: null,
        input_tokens: null,
        output_tokens: null,
        output_sample: null,
        error_message: String(e),
      });
    }
    setTesting(false);
  };

  return (
    <div className="zcard overflow-hidden">
      <div className="zcard-head" onClick={() => setExpanded(!expanded)}>
        {expanded ? <ChevronDown size={15} className="text-[var(--muted)]" /> : <ChevronRight size={15} className="text-[var(--muted)]" />}
        <div className="zcard-title-wrap">
          <div className="flex items-center gap-2">
            <span className="text-sm font-semibold">{provider.name}</span>
            <span className={cn("zbadge", provider.protocol === "openai" ? "zbadge-gold" : "zbadge-orange")}>
              {provider.protocol}
            </span>
            {!provider.enabled && <span className="zbadge zbadge-red">{t("disabled")}</span>}
          </div>
          <p className="zcard-sub">{provider.base_url}</p>
        </div>
        <div className="flex items-center gap-2">
          {keyMask && (
            <span className="flex items-center gap-1 text-[12px] text-[var(--muted)]">
              <Key size={11} /> {keyMask}
            </span>
          )}
          <button className="zicon-btn zicon-danger" onClick={(e) => { e.stopPropagation(); onDelete(); }} title={t("deleteProvider")}>
            <Trash2 size={13} />
          </button>
        </div>
      </div>

      {expanded && (
        <div className="zcard-body">
          <div className="flex items-center gap-2">
            <button className="zbtn-outline zbtn-sm" onClick={handleTest} disabled={testing || models.length === 0}>
              <Zap size={13} /> {testing ? t("testing") : t("testConnection")}
            </button>
            <button className="zbtn-outline zbtn-sm" onClick={() => setShowModelForm(!showModelForm)}>
              <Plus size={13} /> {t("addModel")}
            </button>
          </div>

          {/* 紧凑单行结果：状态 + t/s + 延迟；失败为红字截断摘要（完整错误放 title）。指标多行与输出样例区块已移除。 */}
          {testResult && (
            <div className={cn("ztest-box flex items-center gap-1.5", testResult.status === "success" ? "ztest-ok" : "ztest-fail")}>
              {testResult.status === "success"
                ? <CheckCircle2 size={13} className="shrink-0 text-[#30a46c]" />
                : <XCircle size={13} className="shrink-0 text-[var(--danger)]" />}
              <span
                className={cn("min-w-0 truncate text-xs font-medium", testResult.status === "failed" && "text-[var(--danger)]")}
                title={testResult.status === "failed" ? testResult.error_message ?? undefined : undefined}
              >
                {testSummaryLine(testResult, t)}
              </span>
            </div>
          )}

          {showModelForm && (
            <ModelForm
              providerId={provider.id}
              protocol={provider.protocol}
              onClose={() => setShowModelForm(false)}
              onSuccess={() => {
                setShowModelForm(false);
                queryClient.invalidateQueries({ queryKey: ["models", provider.id] });
              }}
            />
          )}

          <div className="zmodel-list">
            {models.length === 0 && !showModelForm && (
              <p className="py-3 text-center text-xs text-[var(--muted)]">{t("noModelsConfigured")}</p>
            )}
            {models.map((model) => (
              <div key={model.id} className="zmodel-row">
                <div className="min-w-0 flex-1">
                  <p className="truncate text-[13px] font-medium">{model.display_name}</p>
                  <p className="truncate text-[12px] text-[var(--muted)]">
                    {model.model_key} · {endpointLabel(model.endpoint_mode, t)}
                    {model.context_window_tokens ? ` · ${model.context_window_tokens} ${t("contextShort")}` : ""}
                  </p>
                </div>
                {!model.enabled && <span className="zbadge zbadge-red">{t("off")}</span>}
                <button className="zicon-btn" onClick={() => toggleModelMutation.mutate({ id: model.id, enabled: !model.enabled })} title={t("off")}>{model.enabled ? "○" : "●"}</button>
                <button className="zicon-btn" onClick={() => cloneModelMutation.mutate(model.id)} title={t("copy")}>＋</button>
                <button className="zicon-btn zicon-danger" onClick={() => deleteModelMutation.mutate(model.id)} title={t("deleteModel")}>
                  <Trash2 size={12} />
                </button>
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

function ModelForm({
  providerId,
  protocol,
  onClose,
  onSuccess,
}: {
  providerId: string;
  protocol: string;
  onClose: () => void;
  onSuccess: () => void;
}) {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [modelKey, setModelKey] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [endpointMode, setEndpointMode] = useState(
    protocol === "openai" ? "chat_completions" : "messages",
  );
  const [contextWindow, setContextWindow] = useState(128000);
  const [maxOutput, setMaxOutput] = useState(4096);

  const mutation = useMutation({
    mutationFn: () =>
      createModel({
        provider_id: providerId,
        model_key: modelKey,
        display_name: displayName || modelKey,
        endpoint_mode: endpointMode,
        context_window_tokens: contextWindow,
        max_output_tokens: maxOutput,
      }),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["models", providerId] });
      onSuccess();
    },
  });

  return (
    <div className="zsubform">
      <div className="zform-grid">
        <label className="zfield">
          <span>{t("modelKey")}</span>
          <input value={modelKey} onChange={(e) => setModelKey(e.target.value)} placeholder={t("modelKeyPlaceholder")} className="zinput" />
        </label>
        <label className="zfield">
          <span>{t("displayName")}</span>
          <input value={displayName} onChange={(e) => setDisplayName(e.target.value)} placeholder={t("displayNamePlaceholder")} className="zinput" />
        </label>
        <label className="zfield">
          <span>{t("endpoint")}</span>
          <Select value={endpointMode} onValueChange={setEndpointMode}>
            <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("endpoint")}><SelectValue /></SelectTrigger>
            <SelectContent className="z-[240]">
              {protocol === "openai" && (
                <>
                  <SelectItem value="chat_completions">{t("chatCompletions")}</SelectItem>
                  <SelectItem value="responses">{t("responses")}</SelectItem>
                </>
              )}
              {protocol === "anthropic" && <SelectItem value="messages">{t("messages")}</SelectItem>}
            </SelectContent>
          </Select>
        </label>
        <label className="zfield">
          <span>{t("contextWindow")}</span>
          <input type="number" value={contextWindow} onChange={(e) => setContextWindow(Number(e.target.value))} className="zinput" />
        </label>
        <label className="zfield">
          <span>{t("maxOutput")}</span>
          <input type="number" value={maxOutput} onChange={(e) => setMaxOutput(Number(e.target.value))} className="zinput" />
        </label>
      </div>
      <div className="mt-2 flex justify-end gap-2">
        <button className="zbtn-outline zbtn-sm" onClick={onClose}>{t("cancel")}</button>
        <button className="zbtn zbtn-sm" onClick={() => mutation.mutate()} disabled={!modelKey || mutation.isPending}>
          {mutation.isPending ? t("adding") : t("add")}
        </button>
      </div>
    </div>
  );
}

// ══════════════════════════════════════════════════════
// Agents 页签 — 智能体档案
// ══════════════════════════════════════════════════════

function AgentsTab() {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [showForm, setShowForm] = useState(false);
  const [editing, setEditing] = useState<Agent | null>(null);

  const { data: agents = [] } = useQuery({ queryKey: ["agents"], queryFn: listAgents });
  const { data: models = [] } = useQuery({ queryKey: ["models"], queryFn: () => listModels() });

  const deleteMutation = useMutation({
    mutationFn: (id: string) => deleteAgent(id),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["agents"] }),
  });

  const modelName = (id: string | null) => models.find((m) => m.id === id)?.display_name;

  return (
    <div className="space-y-3">
      <div className="flex items-center justify-between">
        <p className="models-hint">{t("createAgentHint")}</p>
        <button className="zbtn" onClick={() => setShowForm(!showForm)}>
          <Plus size={14} /> {t("newAgent")}
        </button>
      </div>

      {showForm && (
        <AgentForm
          onClose={() => setShowForm(false)}
          onSuccess={() => {
            setShowForm(false);
            queryClient.invalidateQueries({ queryKey: ["agents"] });
          }}
        />
      )}

      {agents.length === 0 && !showForm && (
        <div className="zempty">
          <Bot size={26} />
          <p className="mt-2 text-sm font-medium">{t("noAgentsConfigured")}</p>
          <p className="mt-0.5 text-xs">{t("createAgentHint")}</p>
        </div>
      )}

      <div className="zagent-grid">
        {agents.map((agent) => (
          <div key={agent.id} className="zcard zcard-hover flex flex-col p-4">
            <div className="flex items-center gap-2.5">
              <span className="zagent-avatar">
                <Bot size={15} />
              </span>
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5">
                  <span className="truncate text-sm font-semibold">{agent.name}</span>
                  {agent.is_orchestrator && <span className="zbadge zbadge-gold">{t("orchestrator")}</span>}
                  {!agent.enabled && <span className="zbadge zbadge-red">{t("off")}</span>}
                </div>
                <p className="truncate text-[12px] text-[var(--muted)]">
                  {roleLabel(agent.role, t)} · {modelName(agent.default_model_id) ?? t("noModel")}
                </p>
              </div>
            </div>
            {agent.description && (
              <p className="mt-2 line-clamp-2 min-h-[2rem] text-xs leading-relaxed text-[var(--muted)]">{agent.description}</p>
            )}
            <div className="mt-2 flex items-center gap-3 text-[12px] text-[var(--muted)]">
                  <span>{agent.max_turns} {t("turns")}</span>
              <span>{agent.max_parallelism} {t("parallel")}</span>
              {agent.token_budget ? <span>${agent.token_budget} {t("budget")}</span> : null}
              <span className="ml-auto flex gap-1">
                <button className="zicon-btn" onClick={() => setEditing(agent)} title={t("editAgent")}>
                  <Pencil size={13} />
                </button>
                <button className="zicon-btn zicon-danger" onClick={() => deleteMutation.mutate(agent.id)} title={t("deleteAgent")}>
                  <Trash2 size={13} />
                </button>
              </span>
            </div>
          </div>
        ))}
      </div>

      <RouteSimulator agents={agents} />

      {editing && (
        <AgentEditPanel
          agent={editing}
          onClose={() => setEditing(null)}
          onUpdate={() => queryClient.invalidateQueries({ queryKey: ["agents"] })}
        />
      )}
    </div>
  );
}

function AgentForm({
  onClose,
  onSuccess,
}: {
  onClose: () => void;
  onSuccess: () => void;
}) {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [name, setName] = useState("");
  const [role, setRole] = useState("coder");
  const [modelId, setModelId] = useState("");
  const [systemPrompt, setSystemPrompt] = useState("");

  const { data: models = [] } = useQuery({ queryKey: ["models"], queryFn: () => listModels() });

  const mutation = useMutation({
    mutationFn: () =>
      createAgent({
        name,
        role,
        default_model_id: modelId || undefined,
        system_prompt: systemPrompt || undefined,
      }),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["agents"] });
      onSuccess();
    },
  });

  return (
    <div className="zcard p-4">
      <h3 className="mb-3 text-sm font-semibold">{t("newAgent")}</h3>
      <div className="zform-grid">
        <label className="zfield">
          <span>{t("name")}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder={t("agentNamePlaceholder")} className="zinput" />
        </label>
        <label className="zfield">
          <span>{t("role")}</span>
          <Select value={role} onValueChange={setRole}>
            <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("role")}><SelectValue /></SelectTrigger>
            <SelectContent className="z-[240]">
              {["orchestrator", "coder", "vision", "reviewer", "researcher", "planner", "custom"].map((r) => (
                <SelectItem key={r} value={r}>{roleLabel(r, t)}</SelectItem>
              ))}
            </SelectContent>
          </Select>
        </label>
        <label className="zfield zfield-span2">
          <span>{t("currentDefault")}</span>
          <Select value={modelId || EMPTY_SELECT_VALUE} onValueChange={(value) => setModelId(value === EMPTY_SELECT_VALUE ? "" : value)}>
            <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("currentDefault")}><SelectValue /></SelectTrigger>
            <SelectContent className="z-[240]">
              <SelectItem value={EMPTY_SELECT_VALUE}>— {t("chooseModel")} —</SelectItem>
              {models.map((m) => (
                <SelectItem key={m.id} value={m.id}>{m.display_name}</SelectItem>
              ))}
            </SelectContent>
          </Select>
        </label>
        <label className="zfield zfield-span2">
          <span>{t("systemPrompt")}</span>
          <textarea
            value={systemPrompt}
            onChange={(e) => setSystemPrompt(e.target.value)}
            rows={3}
            placeholder={t("systemPromptPlaceholder")}
            className="zinput ztextarea"
          />
        </label>
      </div>
      <div className="mt-3 flex justify-end gap-2">
        <button className="zbtn-outline" onClick={onClose}>{t("cancel")}</button>
        <button className="zbtn" onClick={() => mutation.mutate()} disabled={!name || mutation.isPending}>
          {mutation.isPending ? t("creating") : t("create")}
        </button>
      </div>
    </div>
  );
}

// ── Agent 编辑面板（Profile / Tools / Routes）──

function AgentEditPanel({
  agent,
  onClose,
  onUpdate,
}: {
  agent: Agent;
  onClose: () => void;
  onUpdate: () => void;
}) {
  const { t } = useLocale();
  const [tab, setTab] = useState<"profile" | "tools" | "routes">("profile");

  return (
    <div className="zedit-overlay" onClick={onClose}>
      <div className="zedit-panel" onClick={(e) => e.stopPropagation()}>
        <div className="flex items-center justify-between border-b border-[var(--border)] px-5 py-3.5">
          <div className="flex items-center gap-2">
            <span className="zagent-avatar"><Bot size={14} /></span>
            <h2 className="text-sm font-semibold">{t("editAgent")} — {agent.name}</h2>
          </div>
          <button className="zicon-btn" onClick={onClose}>
            <X size={15} />
          </button>
        </div>

        <div className="flex gap-1 border-b border-[var(--border)] px-5 pt-2">
          <EditTab active={tab === "profile"} onClick={() => setTab("profile")} icon={<Bot size={13} />}>{t("profile")}</EditTab>
          <EditTab active={tab === "tools"} onClick={() => setTab("tools")} icon={<Shield size={13} />}>{t("tools")}</EditTab>
          <EditTab active={tab === "routes"} onClick={() => setTab("routes")} icon={<RouteIcon size={13} />}>{t("routes")}</EditTab>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto p-5">
          {tab === "profile" && <ProfileForm agent={agent} onUpdate={onUpdate} />}
          {tab === "tools" && <ToolGrantsPanel agentId={agent.id} />}
          {tab === "routes" && <RoutesPanel agentId={agent.id} />}
        </div>
      </div>
    </div>
  );
}

function EditTab({
  active,
  onClick,
  icon,
  children,
}: {
  active: boolean;
  onClick: () => void;
  icon: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      className={cn(
        "mb-[-1px] flex items-center gap-1.5 border-b-2 px-3 py-2 text-xs font-medium transition-colors",
        active
          ? "border-[var(--accent)] text-[var(--foreground)]"
          : "border-transparent text-[var(--muted)] hover:text-[var(--foreground)]",
      )}
    >
      {icon} {children}
    </button>
  );
}

function ProfileForm({ agent, onUpdate }: { agent: Agent; onUpdate: () => void }) {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [name, setName] = useState(agent.name);
  const [role, setRole] = useState(agent.role);
  const [modelId, setModelId] = useState(agent.default_model_id ?? "");
  const [systemPrompt, setSystemPrompt] = useState(agent.system_prompt ?? "");
  const [maxTurns, setMaxTurns] = useState(agent.max_turns);
  const [maxParallelism, setMaxParallelism] = useState(agent.max_parallelism);
  const [tokenBudget, setTokenBudget] = useState(agent.token_budget ?? 0);

  const { data: models = [] } = useQuery({ queryKey: ["models"], queryFn: () => listModels() });

  const updateMutation = useMutation({
    mutationFn: () =>
      updateAgent({
        id: agent.id,
        name,
        role,
        default_model_id: modelId || undefined,
        system_prompt: systemPrompt || undefined,
        max_turns: maxTurns,
        max_parallelism: maxParallelism,
        token_budget: tokenBudget || undefined,
      }),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["agents"] });
      onUpdate();
    },
  });

  return (
    <div>
      <div className="zform-grid">
        <label className="zfield">
          <span>{t("name")}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} className="zinput" />
        </label>
        <label className="zfield">
          <span>{t("role")}</span>
          <Select value={role} onValueChange={setRole}>
            <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("role")}><SelectValue /></SelectTrigger>
            <SelectContent className="z-[240]">
              {["orchestrator", "coder", "vision", "reviewer", "researcher", "planner", "custom"].map((r) => (
                <SelectItem key={r} value={r}>{roleLabel(r, t)}</SelectItem>
              ))}
            </SelectContent>
          </Select>
        </label>
        <label className="zfield zfield-span2">
          <span>{t("currentDefault")}</span>
          <Select value={modelId || EMPTY_SELECT_VALUE} onValueChange={(value) => setModelId(value === EMPTY_SELECT_VALUE ? "" : value)}>
            <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("currentDefault")}><SelectValue /></SelectTrigger>
            <SelectContent className="z-[240]">
              <SelectItem value={EMPTY_SELECT_VALUE}>— {t("chooseModel")} —</SelectItem>
              {models.map((m) => (
                <SelectItem key={m.id} value={m.id}>{m.display_name}</SelectItem>
              ))}
            </SelectContent>
          </Select>
        </label>
        <label className="zfield zfield-span2">
          <span>{t("systemPrompt")}</span>
          <textarea value={systemPrompt} onChange={(e) => setSystemPrompt(e.target.value)} rows={5} className="zinput ztextarea" />
        </label>
        <label className="zfield">
          <span>{t("maxTurns")}</span>
          <input type="number" value={maxTurns} onChange={(e) => setMaxTurns(Number(e.target.value))} className="zinput" />
        </label>
        <label className="zfield">
          <span>{t("maxParallelism")}</span>
          <input type="number" value={maxParallelism} onChange={(e) => setMaxParallelism(Number(e.target.value))} className="zinput" />
        </label>
        <label className="zfield">
          <span>{t("tokenBudget")}</span>
          <input type="number" value={tokenBudget} onChange={(e) => setTokenBudget(Number(e.target.value))} className="zinput" />
        </label>
      </div>
      <div className="mt-4 flex justify-end gap-2">
        <button className="zbtn-outline" onClick={() => onUpdate()}>{t("reset")}</button>
        <button className="zbtn" onClick={() => updateMutation.mutate()} disabled={updateMutation.isPending}>
          <Save size={13} /> {updateMutation.isPending ? t("saving") : t("saveChanges")}
        </button>
      </div>
    </div>
  );
}

// ── 工具权限 ──

function ToolGrantsPanel({ agentId }: { agentId: string }) {
  const { t } = useLocale();
  const queryClient = useQueryClient();

  const { data: grants = [] } = useQuery({
    queryKey: ["tool-grants", agentId],
    queryFn: () => listToolGrants(agentId),
  });

  // list_tools 汇总内置工具与已启动 MCP server 发现的 mcp__{server}__{tool} 工具；
  // 失败（如 MCP 未就绪）时仅展示内置列表，不阻塞授权面板。
  const { data: registeredTools = [] } = useQuery({
    queryKey: ["grantable-tools"],
    queryFn: listTools,
  });

  const grantMutation = useMutation({
    mutationFn: ({ tool, grant }: { tool: string; grant: boolean }) =>
      grant ? grantTool(agentId, tool) : revokeTool(agentId, tool),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["tool-grants", agentId] }),
  });

  const riskBadge = (risk: string) =>
    risk === "read_only" ? "zbadge-green"
    : risk === "low" ? "zbadge-blue"
    : risk === "medium" ? "zbadge-orange"
    : "zbadge-red";

  // 内置工具保持原有展示；mcp__* 动态工具按名称去重后追加，风险缺省按 medium（MCP 默认审批档）
  const seen = new Set(STANDARD_TOOLS.map((tool) => tool.name));
  const mcpTools: Array<{ name: string; description: string; risk: string }> = [];
  for (const tool of registeredTools) {
    if (!tool.name.startsWith("mcp__") || seen.has(tool.name)) continue;
    seen.add(tool.name);
    mcpTools.push({ name: tool.name, description: tool.description ?? "", risk: tool.risk_level ?? "medium" });
  }
  const grantableTools = [
    ...STANDARD_TOOLS.map((tool) => ({ name: tool.name, description: t(tool.descriptionKey), risk: tool.risk })),
    ...mcpTools,
  ];

  return (
    <div>
      <p className="mb-3 text-xs text-[var(--muted)]">
        {t("toolGrantHint")}
      </p>
      <div className="space-y-1.5">
        {grantableTools.map((tool) => {
          const granted = grants.includes(tool.name);
          return (
            <div key={tool.name} className="ztool-row">
              <div className="min-w-0 flex-1">
                <p className="font-mono text-xs font-medium">{tool.name}</p>
                <p className="truncate text-[12px] text-[var(--muted)]">{tool.description}</p>
              </div>
              <span className={cn("zbadge", riskBadge(tool.risk))}>{tool.risk}</span>
              <button
                onClick={() => grantMutation.mutate({ tool: tool.name, grant: !granted })}
                className={cn("zswitch", granted && "on")}
                aria-pressed={granted}
              >
                <span />
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
}

// ── 能力路由 ──

function RoutesPanel({ agentId }: { agentId: string }) {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [showForm, setShowForm] = useState(false);
  const [capability, setCapability] = useState(CAPABILITIES[0]);
  const [targetAgentId, setTargetAgentId] = useState("");
  const [priority, setPriority] = useState(0);
  const [fallback, setFallback] = useState("ask_user");

  const { data: allAgents = [] } = useQuery({ queryKey: ["agents"], queryFn: listAgents });
  const { data: routes = [] } = useQuery({
    queryKey: ["routes", agentId],
    queryFn: () => listRoutes(agentId),
  });

  const createMutation = useMutation({
    mutationFn: () =>
      createRoute({
        source_agent_id: agentId,
        capability,
        target_agent_id: targetAgentId,
        priority,
        fallback_policy: fallback,
      }),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["routes", agentId] });
      setShowForm(false);
      setTargetAgentId("");
    },
  });

  const deleteMutation = useMutation({
    mutationFn: (id: string) => deleteRoute(id),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["routes", agentId] }),
  });

  return (
    <div>
      <div className="mb-3 flex items-center justify-between">
        <p className="text-xs text-[var(--muted)]">
          {t("routeHint")}
        </p>
        <button className="zbtn-outline zbtn-sm" onClick={() => setShowForm(!showForm)}>
          <Plus size={12} /> {t("addRoute")}
        </button>
      </div>

      {showForm && (
        <div className="zsubform">
          <div className="zform-grid">
            <label className="zfield">
              <span>{t("capability")}</span>
              <Select value={capability} onValueChange={setCapability}>
                <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("capability")}><SelectValue /></SelectTrigger>
                <SelectContent className="z-[240]">
                  {CAPABILITIES.map((c) => (
                    <SelectItem key={c} value={c}>{c}</SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </label>
            <label className="zfield">
              <span>{t("targetAgent")}</span>
              <Select value={targetAgentId || EMPTY_SELECT_VALUE} onValueChange={(value) => setTargetAgentId(value === EMPTY_SELECT_VALUE ? "" : value)}>
                <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("targetAgent")}><SelectValue /></SelectTrigger>
                <SelectContent className="z-[240]">
                  <SelectItem value={EMPTY_SELECT_VALUE}>— {t("chooseAgent")} —</SelectItem>
                  {allAgents.filter((a) => a.id !== agentId).map((a) => (
                    <SelectItem key={a.id} value={a.id}>{a.name}</SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </label>
            <label className="zfield">
              <span>{t("priority")}</span>
              <input type="number" value={priority} onChange={(e) => setPriority(Number(e.target.value))} className="zinput" />
            </label>
            <label className="zfield">
              <span>{t("fallback")}</span>
              <Select value={fallback} onValueChange={setFallback}>
                <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("fallback")}><SelectValue /></SelectTrigger>
                <SelectContent className="z-[240]">
                  <SelectItem value="fail">{t("fail")}</SelectItem>
                  <SelectItem value="next_route">{t("nextRoute")}</SelectItem>
                  <SelectItem value="ask_user">{t("askUser")}</SelectItem>
                </SelectContent>
              </Select>
            </label>
          </div>
          <div className="mt-2 flex justify-end">
            <button className="zbtn zbtn-sm" onClick={() => createMutation.mutate()} disabled={!targetAgentId || createMutation.isPending}>
              {t("add")}
            </button>
          </div>
        </div>
      )}

      <div className="space-y-1.5">
        {routes.length === 0 && !showForm && (
          <p className="py-4 text-center text-xs text-[var(--muted)]">{t("noRoutesConfigured")}</p>
        )}
        {routes.map((route: AgentRoute) => {
          const target = allAgents.find((a) => a.id === route.target_agent_id);
          return (
            <div key={route.id} className="zroute-row">
              <span className="zroute-cap">{route.capability}</span>
              <ChevronRight size={13} className="shrink-0 text-[var(--muted)]" />
              <span className="min-w-0 flex-1 truncate text-xs font-medium">{target?.name ?? route.target_agent_id}</span>
              <span className="text-[12px] text-[var(--muted)]">P{route.priority}</span>
              <span className="text-[12px] text-[var(--muted)]">{route.fallback_policy}</span>
              <button className="zicon-btn zicon-danger" onClick={() => deleteMutation.mutate(route.id)}>
                <Trash2 size={12} />
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
}

// ── 路由模拟器 ──

function RouteSimulator({ agents }: { agents: Agent[] }) {
  const { t } = useLocale();
  const [sourceAgentId, setSourceAgentId] = useState<string>("");
  const [inputText, setInputText] = useState("");
  const [hasImage, setHasImage] = useState(false);
  const [evaluation, setEvaluation] = useState<RouteEvaluation | null>(null);
  const [open, setOpen] = useState(false);

  const simulateMutation = useMutation({
    mutationFn: async () => {
      const parts: Array<Record<string, unknown>> = [{ type: "text", text: inputText }];
      if (hasImage) {
        parts.push({ type: "image_base64", mime_type: "image/png", data: "simulated" });
      }
      return simulateRoute(sourceAgentId || null, [{ role: "user", parts }]);
    },
    onSuccess: (data) => setEvaluation(data),
  });

  return (
    <div className="zcard overflow-hidden">
      <button className="zcard-head w-full" onClick={() => setOpen(!open)}>
        {open ? <ChevronDown size={15} className="text-[var(--muted)]" /> : <ChevronRight size={15} className="text-[var(--muted)]" />}
        <RouteIcon size={15} className="text-[var(--accent)]" />
        <span className="text-sm font-semibold">{t("routeSimulator")}</span>
        <span className="ml-1 text-xs text-[var(--muted)]">— {t("routeSimulatorHint")}</span>
      </button>

      {open && (
        <div className="zcard-body space-y-3">
          <label className="zfield">
            <span>{t("sourceAgent")}</span>
            <Select value={sourceAgentId || EMPTY_SELECT_VALUE} onValueChange={(value) => setSourceAgentId(value === EMPTY_SELECT_VALUE ? "" : value)}>
              <SelectTrigger className={ZFORM_SELECT_TRIGGER} aria-label={t("sourceAgent")}><SelectValue /></SelectTrigger>
              <SelectContent className="z-[240]">
                <SelectItem value={EMPTY_SELECT_VALUE}>{t("autoNoSource")}</SelectItem>
                {agents.map((a) => (
                  <SelectItem key={a.id} value={a.id}>{a.name}</SelectItem>
                ))}
              </SelectContent>
            </Select>
          </label>
          <label className="zfield">
            <span>{t("exampleTask")}</span>
            <textarea
              value={inputText}
              onChange={(e) => setInputText(e.target.value)}
              placeholder={t("routeExamplePlaceholder")}
              className="zinput ztextarea"
            />
          </label>
          <label className="flex items-center gap-2 text-xs">
            <input type="checkbox" checked={hasImage} onChange={(e) => setHasImage(e.target.checked)} className="zcheckbox" />
            {t("containsImageInput")}
          </label>
          <button className="zbtn" onClick={() => simulateMutation.mutate()} disabled={!inputText || simulateMutation.isPending}>
            {simulateMutation.isPending ? t("simulating") : t("simulate")}
          </button>

          {evaluation && (
            <div className="zsim-result">
              <p>
                <span className="text-xs font-medium text-[var(--muted)]">{t("required")}: </span>
                {evaluation.required_capabilities.map((cap) => (
                  <span key={cap} className="zbadge zbadge-gold ml-1 font-mono">{cap}</span>
                ))}
              </p>
              <div className="rounded-md bg-[var(--surface)] px-2.5 py-1.5">
                <span className="text-xs font-medium">{t("decision")}: </span>
                <span className="font-mono text-xs">
                  {evaluation.decision.kind === "handle_directly" && t("handleDirectly")}
                  {evaluation.decision.kind === "delegate" && `${t("delegate")} → ${evaluation.decision.capability}`}
                  {evaluation.decision.kind === "ask_user" && `${t("askUser")}: ${evaluation.decision.message}`}
                </span>
              </div>
              {evaluation.evaluated_rules.length > 0 && (
                <div>
                  <p className="text-xs font-medium text-[var(--muted)]">{t("rulesEvaluated")}:</p>
                  <div className="mt-1 space-y-0.5">
                    {evaluation.evaluated_rules.map((rule) => (
                      <p key={rule.route_id} className="text-[12px]">
                        <span className={rule.matched ? "text-[#30a46c]" : "text-[var(--muted)]"}>{rule.matched ? "✓" : "✗"}</span>{" "}
                        <span className="font-mono">{rule.capability}</span>{" "}
                        <span className="text-[var(--muted)]">P{rule.priority} · {rule.reason}</span>
                      </p>
                    ))}
                  </div>
                </div>
              )}
              {evaluation.candidates.length > 0 && (
                <div>
                  <p className="text-xs font-medium text-[var(--muted)]">{t("candidates")}:</p>
                  <div className="mt-1 space-y-0.5">
                    {evaluation.candidates.map((c) => (
                      <p key={c.agent_id} className="text-[12px]">
                        <span className={c.supports_required ? "text-[#30a46c]" : "text-[var(--danger)]"}>{c.supports_required ? "✓" : "✗"}</span>{" "}
                        <span className="font-medium">{c.agent_name}</span>{" "}
                        <span className="text-[var(--muted)]">{c.agent_role}</span>
                        {c.model_display_name && <span className="text-[var(--muted)]"> ({c.model_display_name})</span>}
                        {c.missing_capabilities.length > 0 && (
                          <span className="text-[var(--danger)]"> {t("missingPrefix")}: {c.missing_capabilities.join(", ")}</span>
                        )}
                      </p>
                    ))}
                  </div>
                </div>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

// ══════════════════════════════════════════════════════
// Team 页签 — 多智能体协作
// ══════════════════════════════════════════════════════

function TeamTab() {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const { data: tasks = [] } = useQuery({
    queryKey: ["team-tasks"],
    queryFn: teamSnapshot,
    refetchInterval: 2000,
  });
  const { data: agents = [] } = useQuery({ queryKey: ["agents"], queryFn: listAgents });
  const { data: collaborationPools = [] } = useQuery({
    queryKey: ["collaboration-pools"],
    queryFn: listCollaborationPools,
    refetchInterval: 5000,
  });
  const { data: models = [] } = useQuery({
    queryKey: ["team-models"],
    queryFn: () => listModels(),
    refetchInterval: 5000,
  });
  const { data: modelHealth = [] } = useQuery({
    queryKey: ["team-model-health", models.map((model) => model.id).join(",")],
    queryFn: async () => Promise.all(models.map(async (model) => ({ model, health: await getModelHealth(model.id) }))),
    enabled: models.length > 0,
    refetchInterval: 5000,
  });
  const { data: budget } = useQuery({
    queryKey: ["team-budget"],
    queryFn: teamGetBudget,
    refetchInterval: 3000,
  });

  const cancelMutation = useMutation({
    mutationFn: (taskId: string) => teamCancelTask(taskId),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["team-tasks"] }),
  });
  const retryMutation = useMutation({
    mutationFn: (taskId: string) => teamRetryTask(taskId),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["team-tasks"] }),
  });
  const pauseMutation = useMutation({
    mutationFn: (taskId: string) => teamPauseTask(taskId),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["team-tasks"] }),
  });
  const resumeMutation = useMutation({
    mutationFn: (taskId: string) => teamResumeTask(taskId),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["team-tasks"] }),
  });
  const takeoverMutation = useMutation({
    mutationFn: ({ taskId, agentId }: { taskId: string; agentId: string }) => teamTakeoverTask(taskId, agentId),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["team-tasks"] }),
  });
  const takeoverAgent = agents.find((agent) => agent.is_orchestrator && agent.enabled) ?? agents.find((agent) => agent.enabled);

  const counts = {
    running: tasks.filter((t) => t.status === "running").length,
    queued: tasks.filter((t) => t.status === "queued" || t.status === "pending").length,
    completed: tasks.filter((t) => t.status === "completed").length,
    failed: tasks.filter((t) => t.status === "failed").length,
  };

  return (
    <div className="space-y-3">
      <div className="zstat-grid">
        <StatCard label={t("running")} count={counts.running} dot="#3b82f6" />
        <StatCard label={t("queued")} count={counts.queued} dot="#d97706" />
        <StatCard label={t("completedStatus")} count={counts.completed} dot="#30a46c" />
        <StatCard label={t("failedStatus")} count={counts.failed} dot="var(--danger)" />
      </div>

      <div className="zcard p-4">
        <div className="mb-2 flex items-center justify-between">
          <div>
            <p className="text-sm font-semibold">Collaboration pools</p>
            <p className="text-[12px] text-[var(--muted)]">Role-bound models, fallback policy and execution limits.</p>
          </div>
          <span className="zbadge">{collaborationPools.length} configured</span>
        </div>
        {collaborationPools.length === 0 ? (
          <p className="text-xs text-[var(--muted)]">No durable pools configured yet.</p>
        ) : (
          <div className="grid gap-2 md:grid-cols-2">
            {collaborationPools.map((record: CollaborationPoolRecord) => (
              <div key={record.pool.id} className="rounded border border-[var(--border)] bg-[var(--surface-soft)] px-3 py-2">
                <div className="flex items-center justify-between"><span className="text-[13px] font-medium">{record.pool.name}</span><span className="text-xs text-[var(--muted)]">{record.pool.mode}</span></div>
                <div className="mt-1 text-xs text-[var(--muted)]">{record.members.length} members · max {record.policy?.max_parallel_tasks ?? 4} parallel · {record.policy?.requests_per_second ?? 10} req/s · fallback {record.policy?.fallback_policy ?? "next_route"}</div>
                <div className="mt-1 flex flex-wrap gap-1">{record.members.map((member) => <span key={`${member.agent_id}-${member.role}`} className="zbadge">{member.role}{member.capability ? ` · ${member.capability}` : ""}</span>)}</div>
              </div>
            ))}
          </div>
        )}
      </div>

      <div className="grid gap-3 md:grid-cols-2">
        <div className="zcard p-4">
          <div className="mb-2 flex items-center justify-between"><p className="text-sm font-semibold">Model health</p><span className="text-xs text-[var(--muted)]">live</span></div>
          {modelHealth.length === 0 ? <p className="text-xs text-[var(--muted)]">No configured model health yet.</p> : <div className="space-y-1.5">{modelHealth.map(({ model, health }) => <div key={model.id} className="flex items-center justify-between text-xs"><span className="truncate">{model.display_name}</span><span className={cn("zbadge", health?.circuit_state === "open" ? "text-[var(--danger)]" : "")}>{health ? `${Math.round(Number(health.score ?? 0) * 100)}% · ${String(health.circuit_state ?? "unknown")}` : "unknown"}</span></div>)}</div>}
        </div>
        <div className="zcard p-4">
          <div className="mb-2 flex items-center justify-between"><p className="text-sm font-semibold">Budget and alerts</p><span className="text-xs text-[var(--muted)]">runtime ledger</span></div>
          <div className="text-xs text-[var(--muted)]">Team tokens: {Number((budget as { team_usage?: { input_tokens?: number; output_tokens?: number } } | undefined)?.team_usage?.input_tokens ?? 0) + Number((budget as { team_usage?: { input_tokens?: number; output_tokens?: number } } | undefined)?.team_usage?.output_tokens ?? 0)}</div>
          <div className="mt-1 text-xs text-[var(--muted)]">Alerts: {Array.isArray((budget as { alerts?: unknown[] } | undefined)?.alerts) ? (budget as { alerts: unknown[] }).alerts.length : 0}</div>
        </div>
      </div>

      <div className="zcard divide-y divide-[var(--border)]">
        {tasks.length === 0 && (
          <p className="py-10 text-center text-sm text-[var(--muted)]">
            {t("noActiveTasksLabel")}
          </p>
        )}
        {tasks.map((task) => (
          <TaskRow
            key={task.id}
            task={task}
            agentName={agents.find((a) => a.id === task.assignee_agent_id)?.name ?? t("unknownAgent")}
            onCancel={() => cancelMutation.mutate(task.id)}
            onRetry={() => retryMutation.mutate(task.id)}
            onPause={() => pauseMutation.mutate(task.id)}
            onResume={() => resumeMutation.mutate(task.id)}
            onTakeover={() => takeoverAgent && takeoverMutation.mutate({ taskId: task.id, agentId: takeoverAgent.id })}
          />
        ))}
      </div>
    </div>
  );
}

function StatCard({ label, count, dot }: { label: string; count: number; dot: string }) {
  return (
    <div className="zcard px-4 py-3">
      <p className="flex items-center gap-1.5 text-xs uppercase tracking-wide text-[var(--muted)]">
        <span className="size-1.5 rounded-full" style={{ background: dot }} />
        {label}
      </p>
      <p className="mt-1 text-xl font-bold tabular-nums">{count}</p>
    </div>
  );
}

function TaskRow({
  task,
  agentName,
  onCancel,
  onRetry,
  onPause,
  onResume,
  onTakeover,
}: {
  task: AgentTask;
  agentName: string;
  onCancel: () => void;
  onRetry: () => void;
  onPause: () => void;
  onResume: () => void;
  onTakeover: () => void;
}) {
  const { t } = useLocale();
  const [expanded, setExpanded] = useState(false);
  const st = TASK_STATUS[task.status] ?? { labelKey: task.status, dot: "var(--muted-2)" };
  const running = task.status === "running";
  const pausable = ["running", "queued", "pending", "waiting_deps"].includes(task.status);
  const terminal = ["completed", "failed", "cancelled", "skipped"].includes(task.status);

  return (
    <div>
      <div
        className="flex cursor-pointer items-center gap-2.5 px-4 py-2.5 transition-colors hover:bg-[var(--surface-soft)]"
        onClick={() => setExpanded(!expanded)}
      >
        <span className="shrink-0">
          {running ? (
            <Loader2 size={13} className="animate-spin text-[#3b82f6]" />
          ) : (
            <span className="size-2 shrink-0 rounded-full" style={{ background: st.dot }} />
          )}
        </span>
        <Bot size={13} className="shrink-0 text-[var(--accent)]" />
        <span className="min-w-0 flex-1 truncate text-[13px] font-medium">{task.title}</span>
        <span className="shrink-0 text-xs text-[var(--muted)]">{agentName}</span>
        <span
          className="zbadge shrink-0"
          style={{
            background: "var(--surface-soft)",
            color: st.dot === "var(--muted-2)" ? "var(--muted)" : st.dot,
          }}
        >
          {t(st.labelKey)}
        </span>
        {running && (
          <button className="zicon-btn zicon-danger" onClick={(e) => { e.stopPropagation(); onCancel(); }} title={t("cancelTask")}>
            <X size={12} />
          </button>
        )}
        {(task.status === "failed" || task.status === "cancelled") && (
          <button className="zicon-btn" onClick={(e) => { e.stopPropagation(); onRetry(); }} title={t("retryTask")}>
            <RotateCcw size={12} />
          </button>
        )}
        {pausable && <button className="zicon-btn" onClick={(e) => { e.stopPropagation(); onPause(); }} title={t("pauseTask")} aria-label={t("pauseTask")}>Ⅱ</button>}
        {task.status === "paused" && <button className="zicon-btn" onClick={(e) => { e.stopPropagation(); onResume(); }} title={t("resumeTask")} aria-label={t("resumeTask")}>▶</button>}
        {!terminal && <button className="zicon-btn" onClick={(e) => { e.stopPropagation(); onTakeover(); }} title={t("takeoverTask")} aria-label={t("takeoverTask")}><Bot size={12} /></button>}
      </div>

      {expanded && (
        <div className="border-t border-[var(--border)] bg-[var(--surface-soft)]/50 px-4 py-2.5 text-xs text-[var(--muted)]">
          <p className="mb-1">{task.description}</p>
          {task.dependencies.length > 0 && (
            <p className="mb-1 text-xs">{t("dependsOn")}: {task.dependencies.join(", ")}</p>
          )}
          {task.error && <p className="mb-1 text-xs text-[var(--danger)]">{t("errorLabel")}: {task.error}</p>}
          <div className="flex gap-4 text-xs">
            <span>Tokens: {task.usage.input_tokens + task.usage.output_tokens}</span>
            <span>Cost: ${(task.usage.cost_micros / 1_000_000).toFixed(4)}</span>
            <span>Time: {(task.usage.elapsed_ms / 1000).toFixed(1)}s</span>
          </div>
          {(task.usage.model_key || task.usage.pool_key || task.result_item_id) && <div className="mt-1 flex flex-wrap gap-3 text-xs"><span>Model: {task.usage.model_key ?? "—"}</span><span>Pool: {task.usage.pool_key ?? task.pool_id ?? "—"}</span><span>Artifact/item: {task.result_item_id ?? "—"}</span></div>}
        </div>
      )}
    </div>
  );
}
