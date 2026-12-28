import { useEffect, useMemo, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertCircle,
  Copy,
  DownloadCloud,
  Eye,
  EyeOff,
  KeyRound,
  LayoutGrid,
  Loader2,
  PencilLine,
  Plus,
  Star,
  Trash2,
  X,
  Zap,
} from "lucide-react";
import {
  cancelModelTests,
  cloneModel,
  createModel,
  createProvider,
  deleteModel,
  deleteProvider,
  getDefaultModel,
  getModelHealth,
  getModelTestBatch,
  listModels,
  listProviderBrands,
  listProviders,
  listRemoteModels,
  listRemoteModelsByConfig,
  revealProviderApiKey,
  setDefaultModel,
  testModelsBatch,
  testProvider,
  updateModel,
  updateProvider,
  type Model,
  type ModelTestBatchSnapshot,
  type Provider,
  type ProviderBrand,
  type RemoteModelSummary,
  type TestRunResult,
} from "../../lib/ipc";
import { cn } from "../../lib/utils";
import { useDialogFocus } from "../../lib/useDialogFocus";
import { useLocale } from "../../lib/i18n";
import { ModelIcon, resolveModelBrand } from "../ai/ModelIcon";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "../ui/select";

type ProtocolFilter = "all" | Provider["protocol"];
type DialogAction = "save" | "save-and-test";
/** Composer 哨兵，不是后端模型 id；模型库不得创建或展示该名称。 */
const AUTO_MODEL_SENTINEL = "__auto__";
/** Radix SelectItem 不接受空字符串值：空态（通用品牌 / 默认力度）用哨兵映射回 ""。 */
const GENERIC_BRAND_VALUE = "__generic-brand__";
const DEFAULT_EFFORT_VALUE = "__default-effort__";
type HealthKind = "healthy" | "degraded" | "open" | "unknown";
type HealthFetch = { health: Record<string, unknown> | null; error: boolean };

function isAutoSentinel(value: string | null | undefined) {
  return (value ?? "").trim() === AUTO_MODEL_SENTINEL;
}

function emptyFailedResult(message: string): TestRunResult {
  return {
    status: "failed",
    first_token_ms: null,
    total_ms: null,
    tokens_per_second: null,
    input_tokens: null,
    output_tokens: null,
    output_sample: null,
    error_message: message,
    http_status: null,
    failure_category: null,
    raw_response_summary: null,
  };
}

function asTestRunResult(value: unknown): TestRunResult | null {
  if (!value || typeof value !== "object") return null;
  const row = value as Record<string, unknown>;
  const nested = row.result && typeof row.result === "object" ? (row.result as Record<string, unknown>) : row;
  const status = nested.status === "success" || nested.status === "failed" ? nested.status : null;
  if (!status) {
    if (row.status === "failed") return emptyFailedResult(typeof row.error === "string" ? row.error : "");
    return null;
  }
  return {
    status,
    first_token_ms: typeof nested.first_token_ms === "number" ? nested.first_token_ms : null,
    total_ms: typeof nested.total_ms === "number" ? nested.total_ms : null,
    tokens_per_second: typeof nested.tokens_per_second === "number" ? nested.tokens_per_second : null,
    input_tokens: typeof nested.input_tokens === "number" ? nested.input_tokens : null,
    output_tokens: typeof nested.output_tokens === "number" ? nested.output_tokens : null,
    output_sample: typeof nested.output_sample === "string" ? nested.output_sample : null,
    error_message: typeof nested.error_message === "string" ? nested.error_message : (typeof row.error === "string" ? row.error : null),
    http_status: typeof nested.http_status === "number" ? nested.http_status : null,
    failure_category: typeof nested.failure_category === "string" ? nested.failure_category : null,
    raw_response_summary: typeof nested.raw_response_summary === "string" ? nested.raw_response_summary : null,
  };
}

function mapHealthKind(fetched: HealthFetch | undefined, test?: TestRunResult): HealthKind {
  if (fetched?.error) return "unknown";
  const health = fetched?.health;
  const circuit = typeof health?.circuit_state === "string" ? health.circuit_state : null;
  const failures = typeof health?.consecutive_failures === "number" ? health.consecutive_failures : null;
  const stale = health?.stale === true;
  if (circuit === "open") return "open";
  if (test?.status === "failed") return "degraded";
  if (test?.status === "success") return "healthy";
  if (!health) return "unknown";
  if (stale || (failures ?? 0) > 0) return "degraded";
  if (circuit === "closed") return "healthy";
  return "unknown";
}

function healthLabel(kind: HealthKind, translate: (key: string) => string) {
  if (kind === "healthy") return translate("ready");
  if (kind === "degraded") return translate("needsAttention");
  if (kind === "open") return translate("failed");
  return translate("unknown");
}

type ModelConfigurationDialogProps = {
  model?: Model;
  provider?: Provider;
  onClose: () => void;
  onSaved: () => void;
};

function defaultBaseUrl(protocol: Provider["protocol"]) {
  return protocol === "openai" ? "https://api.openai.com/v1" : "https://api.anthropic.com/v1";
}

function defaultEndpoint(protocol: Provider["protocol"]): Model["endpoint_mode"] {
  // 默认 chat_completions：OpenAI 官方与绝大多数兼容网关都支持；
  // responses 仅部分官方/新网关实现，作为默认会导致「保存成功但无法对话」。
  return protocol === "openai" ? "chat_completions" : "messages";
}

/** 协议 → 允许的 endpoint（§5.3 严格边界） */
function endpointOptionsFor(protocol: Provider["protocol"]): Model["endpoint_mode"][] {
  return protocol === "openai" ? ["responses", "chat_completions", "custom"] : ["messages", "custom"];
}

function endpointPath(mode: Model["endpoint_mode"]) {
  if (mode === "responses") return "/v1/responses";
  if (mode === "chat_completions") return "/v1/chat/completions";
  if (mode === "messages") return "/v1/messages";
  return "";
}

function normalizedJson(value: string, label: string): string {
  const trimmed = value.trim();
  if (!trimmed) return "{}";
  const parsed = JSON.parse(trimmed) as unknown;
  if (!parsed || Array.isArray(parsed) || typeof parsed !== "object") {
    throw new Error(`${label} must be a JSON object.`);
  }
  return JSON.stringify(parsed);
}

function providerLabel(protocol: Provider["protocol"]) {
  return protocol === "openai" ? "OpenAI" : "Anthropic";
}

/** OpenAI 官方六瓣旋结路径（lobe-icons），与后端受信品牌注册表 SVG_OPENAI 同源。 */
const OPENAI_MARK_PATH =
  "M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z";

/** Claude 星芒射线（角度, 外端 y）：不等角/不等长，向心汇聚，接近官方星芒观感。 */
const CLAUDE_MARK_RAYS = [
  [0, 2.6], [33, 5.0], [64, 3.0], [95, 5.4], [127, 2.8], [158, 4.6],
  [191, 3.2], [223, 5.2], [254, 2.7], [288, 4.8], [322, 3.4],
] as const;

/** 协议 SVG（对齐 byok 品牌观感）：OpenAI = 官方旋结（currentColor），Anthropic = Claude 星芒（品牌橙，深浅主题可辨）。 */
function ProviderProtocolIcon({ protocol, size = 16 }: { protocol: Provider["protocol"]; size?: number }) {
  if (protocol === "openai") {
    return (
      <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
        <path fillRule="evenodd" d={OPENAI_MARK_PATH} />
      </svg>
    );
  }
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true" className="protocol-icon-anthropic">
      {CLAUDE_MARK_RAYS.map(([angle, tip]) => (
        <line
          key={angle}
          transform={`rotate(${angle} 12 12)`}
          x1="12"
          y1={tip}
          x2="12"
          y2="10.4"
          stroke="#D97757"
          strokeWidth="2.3"
          strokeLinecap="round"
        />
      ))}
    </svg>
  );
}

/** 品牌 SVG：仅接受后端受信注册表内容；未识别品牌回退通用模型图标 */
function ProviderBrandIcon({ brand, fallbackId, fallbackName, size = 16 }: { brand: ProviderBrand | null; fallbackId: string; fallbackName?: string; size?: number }) {
  if (brand?.icon_svg) {
    return (
      <span
        className="model-config-brand-icon"
        style={{ width: size, height: size }}
        aria-hidden="true"
        dangerouslySetInnerHTML={{ __html: brand.icon_svg }}
      />
    );
  }
  return (
    <span className="model-config-brand-icon" style={{ width: size, height: size }} aria-hidden="true">
      <ModelIcon modelId={fallbackId} displayName={fallbackName} />
    </span>
  );
}

function useBrands(): ProviderBrand[] {
  const { data = [] } = useQuery({ queryKey: ["provider-brands"], queryFn: listProviderBrands, staleTime: 5 * 60_000, retry: false });
  return data;
}

/** 紧凑测试结果行：成功 =「可用 · 8.1 t/s · 2730 ms」，失败 = 单行错误摘要（完整文本放 title）。
    旧的指标网格 / 原始 JSON 样例区块已移除；IPC 返回字段保持不变。 */
export function testSummaryLine(result: TestRunResult, translate: (key: string) => string): string {
  if (result.status === "success") {
    const parts = [translate("connectionReady")];
    if (result.tokens_per_second != null) parts.push(`${result.tokens_per_second.toFixed(1)} t/s`);
    if (result.total_ms != null) parts.push(`${result.total_ms} ms`);
    return parts.join(" · ");
  }
  const reason = result.error_message?.trim();
  return reason ? `${translate("testFailed")} · ${reason}` : translate("testFailed");
}

/** 「保存并测试」的紧凑结果框：与模型卡测试框同形态的单行摘要，不再展开指标网格。 */
function TestResultSummary({ result }: { result: TestRunResult }) {
  const { t } = useLocale();
  return (
    <div className={cn("model-config-test-state", result.status === "success" ? "is-success" : "is-failed")}>
      <span>{t("testConnection")}</span>
      <strong title={result.status === "failed" ? result.error_message ?? undefined : undefined}>{testSummaryLine(result, t)}</strong>
    </div>
  );
}

/** 获取远程模型 → 勾选 → 确认创建 */
function RemoteModelPicker({ provider, existingKeys, onCreated }: { provider: Provider; existingKeys: Set<string>; onCreated: () => void }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [endpoint, setEndpoint] = useState<string | null>(null);
  const [models, setModels] = useState<RemoteModelSummary[]>([]);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [creating, setCreating] = useState(false);

  const fetchModels = async () => {
    setLoading(true);
    setError(null);
    try {
      const result = await listRemoteModels(provider.id);
      setModels(result.models.filter((model) => !isAutoSentinel(model.id)));
      setEndpoint(result.endpoint);
      setSelected(new Set());
      setOpen(true);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setLoading(false);
    }
  };

  const confirmCreate = async () => {
    if (!selected.size) return;
    setCreating(true);
    setError(null);
    try {
      for (const id of selected) {
        const remote = models.find((model) => model.id === id);
        if (!remote || isAutoSentinel(remote.id)) continue;
        await createModel({
          provider_id: provider.id,
          model_key: remote.id,
          display_name: remote.display_name || remote.id,
          endpoint_mode: defaultEndpoint(provider.protocol),
          endpoint_path: endpointPath(defaultEndpoint(provider.protocol)),
          // U6：端点若返回 context_length / max_completion_tokens 则一并落库
          context_window_tokens: remote.context_length ?? undefined,
          max_output_tokens: remote.max_completion_tokens ?? undefined,
        });
      }
      setOpen(false);
      onCreated();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setCreating(false);
    }
  };

  return (
    <section className="model-config-remote">
      <div className="model-config-remote-head">
        <button type="button" onClick={() => void fetchModels()} disabled={loading}>
          {loading ? <Loader2 size={13} className="spin" /> : <DownloadCloud size={13} />}
          {t("fetchModels")}
        </button>
        {endpoint && open && <code>{endpoint}</code>}
      </div>
      {error && <div className="model-config-error" role="alert"><AlertCircle size={14} /><span>{error}</span></div>}
      {open && (
        models.length === 0 ? (
          <p className="model-config-remote-empty">{t("noRemoteModels")}</p>
        ) : (
          <>
            <div className="model-config-remote-list">
              {models.map((model) => {
                const exists = existingKeys.has(model.id);
                return (
                  <label key={model.id} className={cn("model-config-remote-row", exists && "is-existing")}>
                    <input
                      type="checkbox"
                      disabled={exists}
                      checked={selected.has(model.id)}
                      onChange={(event) => {
                        setSelected((current) => {
                          const next = new Set(current);
                          if (event.target.checked) next.add(model.id);
                          else next.delete(model.id);
                          return next;
                        });
                      }}
                    />
                    <code>{model.id}</code>
                    <span>{model.owned_by}</span>
                    {exists && <em>{t("configuredState")}</em>}
                  </label>
                );
              })}
            </div>
            <div className="model-config-remote-actions">
              <button type="button" onClick={() => setOpen(false)}>{t("cancel")}</button>
              <button type="button" className="is-primary" disabled={!selected.size || creating} onClick={() => void confirmCreate()}>
                {creating ? t("creating") : t("addSelectedModels", { count: selected.size })}
              </button>
            </div>
          </>
        )
      )}
    </section>
  );
}

function ModelConfigurationDialog({ model, provider, onClose, onSaved }: ModelConfigurationDialogProps) {
  const { t } = useLocale();
  // 「保存并测试」在保存成功而测试失败时保持对话框打开；此处记录已保存的
  // Provider/Model，让后续重试走更新路径，避免每次点击都重复创建新配置。
  const [saved, setSaved] = useState<{ provider: Provider; model: Model } | null>(null);
  const effectiveProvider = saved?.provider ?? provider;
  const effectiveModel = saved?.model ?? model;
  const editing = Boolean(effectiveModel && effectiveProvider);
  const dialogRef = useDialogFocus(onClose);
  const brands = useBrands();
  const [protocol, setProtocol] = useState<Provider["protocol"]>(provider?.protocol ?? "openai");
  const [brandId, setBrandId] = useState<string>(provider?.brand_id ?? "");
  const [baseUrl, setBaseUrl] = useState(provider?.base_url ?? defaultBaseUrl("openai"));
  const [apiKey, setApiKey] = useState("");
  const [showKey, setShowKey] = useState(false);
  // 小眼睛回显存量密钥：revealingKey = 后端解密进行中（按钮短暂禁用）；
  // revealedKey = 回显的原值，保存时等值则跳过提交（与「留空保留」同义）。
  const [revealingKey, setRevealingKey] = useState(false);
  const [revealedKey, setRevealedKey] = useState<string | null>(null);
  const [displayName, setDisplayName] = useState(model?.display_name ?? "");
  const [modelKey, setModelKey] = useState(model?.model_key ?? "");
  // U2：留空=使用运行时默认；仅存量有值时回显
  const [contextWindow, setContextWindow] = useState(model?.context_window_tokens ? String(model.context_window_tokens) : "");
  const [reasoningEffort, setReasoningEffort] = useState(model?.reasoning_effort ?? "");
  const [maxOutput, setMaxOutput] = useState(model?.max_output_tokens ? String(model.max_output_tokens) : "");
  const [endpointMode, setEndpointMode] = useState<Model["endpoint_mode"]>(model?.endpoint_mode ?? defaultEndpoint(provider?.protocol ?? "openai"));
  const [customPath, setCustomPath] = useState(model?.endpoint_path ?? endpointPath(defaultEndpoint(provider?.protocol ?? "openai")));
  const [notes, setNotes] = useState(model?.notes ?? "");
  const [useOverrides, setUseOverrides] = useState(Boolean(model?.request_overrides_json && model.request_overrides_json !== "{}"));
  const [overrides, setOverrides] = useState(model?.request_overrides_json ?? "{}");
  const [useHeaders, setUseHeaders] = useState(Boolean(provider?.default_headers_json && provider.default_headers_json !== "{}"));
  const [headers, setHeaders] = useState(provider?.default_headers_json ?? "{}");
  const [useModelHeaders, setUseModelHeaders] = useState(Boolean(model?.request_headers_json && model.request_headers_json !== "{}"));
  const [modelHeaders, setModelHeaders] = useState(model?.request_headers_json ?? "{}");
  const [error, setError] = useState<string | null>(null);
  const [testResult, setTestResult] = useState<TestRunResult | null>(null);
  // U1：「模型标识」组合框的免保存拉取结果
  const [modelOptions, setModelOptions] = useState<RemoteModelSummary[]>([]);
  const [modelOptionsOpen, setModelOptionsOpen] = useState(false);
  const [fetchingModels, setFetchingModels] = useState(false);
  const [fetchModelsError, setFetchModelsError] = useState<string | null>(null);

  const endpointOptions = endpointOptionsFor(protocol);
  const brandOptions = brands.filter((brand) => brand.enabled);
  // U5：Anthropic 固定 /v1/messages，隐藏端点两字段；仅编辑存量 custom 模型时保留可改
  const hideEndpointFields = protocol === "anthropic" && model?.endpoint_mode !== "custom";
  // U1：填了地址且（有密钥输入 或 编辑态可沿用已存密钥）才允许拉取
  const canFetchModels = Boolean(baseUrl.trim() && (apiKey.trim() || editing));

  const fetchModelOptions = async () => {
    setFetchingModels(true);
    setFetchModelsError(null);
    try {
      // 编辑态且密钥输入框为空：沿用已存密钥走既有命令；否则按当前表单临时配置拉取
      const result = editing && effectiveProvider && !apiKey.trim()
        ? await listRemoteModels(effectiveProvider.id)
        : await listRemoteModelsByConfig({
            protocol,
            baseUrl: baseUrl.trim().replace(/\/$/, ""),
            apiKey: apiKey.trim(),
            defaultHeadersJson: useHeaders ? headers : undefined,
          });
      setModelOptions(result.models.filter((model) => !isAutoSentinel(model.id)));
      setModelOptionsOpen(true);
    } catch (cause) {
      setFetchModelsError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setFetchingModels(false);
    }
  };

  // U6：点选条目回填模型标识；上下文窗口/最大输出仅在用户未填时回填
  const selectModelOption = (remote: RemoteModelSummary) => {
    if (isAutoSentinel(remote.id)) return;
    setModelKey(remote.id);
    if (!contextWindow.trim() && remote.context_length) setContextWindow(String(remote.context_length));
    if (!maxOutput.trim() && remote.max_completion_tokens) setMaxOutput(String(remote.max_completion_tokens));
    setModelOptionsOpen(false);
  };

  // 小眼睛：字段为空且为编辑态（provider 已有存量密钥）→ 先经出站请求
  // 同一条解密路径回显明文再切换可见；字段已有输入 → 仅做明/密文切换。
  const toggleKeyVisibility = async () => {
    if (!showKey && !apiKey.trim() && editing && effectiveProvider) {
      setRevealingKey(true);
      try {
        const stored = await revealProviderApiKey(effectiveProvider.id);
        if (stored) {
          setApiKey(stored);
          setRevealedKey(stored);
        }
        setShowKey(true);
      } catch (cause) {
        setError(cause instanceof Error ? cause.message : String(cause));
      } finally {
        setRevealingKey(false);
      }
      return;
    }
    setShowKey((value) => !value);
  };

  const selectProtocol = (value: Provider["protocol"]) => {
    if (editing) return;
    setProtocol(value);
    setBaseUrl(defaultBaseUrl(value));
    const mode = defaultEndpoint(value);
    setEndpointMode(mode);
    setCustomPath(endpointPath(mode));
    // 品牌与协议解耦，但切换协议时若品牌默认协议不匹配则清空，避免误导。
    const brand = brands.find((item) => item.id === brandId);
    if (brand && brand.default_protocol !== value) setBrandId("");
  };

  const mutation = useMutation({
    mutationFn: async (action: DialogAction) => {
      setError(null);
      setTestResult(null);
      const nextDisplayName = displayName.trim();
      const nextModelKey = modelKey.trim();
      const nextBaseUrl = baseUrl.trim().replace(/\/$/, "");
      const nextApiKey = apiKey.trim();
      if (!nextDisplayName || !nextModelKey || !nextBaseUrl) throw new Error(t("completeRequiredFields"));
      if (isAutoSentinel(nextModelKey) || isAutoSentinel(nextDisplayName)) throw new Error(t("completeRequiredFields"));
      // 新建必须提供密钥；编辑可留空以保留已存密钥
      if (!editing && !nextApiKey) throw new Error(t("apiKeyRequired"));

      const requestOverrides = useOverrides ? normalizedJson(overrides, t("extraParameters")) : "{}";
      const defaultHeaders = useHeaders ? normalizedJson(headers, t("customHeaders")) : "{}";
      const requestHeaders = useModelHeaders ? normalizedJson(modelHeaders, t("modelHeaders")) : "{}";
      // U2：留空 = undefined（提交时省略字段，后端置空用默认）；非空必须为正数
      const contextTokens = contextWindow.trim() ? Number(contextWindow) : undefined;
      const outputTokens = maxOutput.trim() ? Number(maxOutput) : undefined;
      if ((contextTokens !== undefined && (!Number.isFinite(contextTokens) || contextTokens < 1)) ||
          (outputTokens !== undefined && (!Number.isFinite(outputTokens) || outputTokens < 1))) {
        throw new Error(t("tokenValueInvalid"));
      }
      // U5：Anthropic（非存量 custom）固定 messages 端点
      const submittedEndpointMode: Model["endpoint_mode"] = hideEndpointFields ? "messages" : endpointMode;
      const submittedEndpointPath = hideEndpointFields ? "/v1/messages" : customPath.trim() || endpointPath(endpointMode);

      let savedProvider: Provider;
      let savedModel: Model;
      if (editing && effectiveProvider && effectiveModel) {
        // 品牌字段只在用户真实改动选择器时提交：未改动发 undefined（后端保持
        // 现值，为空时做确定性自动关联）；显式改回「通用」发空字符串（后端
        // 清空且不再自动匹配）；选了具体品牌则提交该品牌。
        const baselineBrandId = effectiveProvider.brand_id ?? "";
        savedProvider = await updateProvider({
          id: effectiveProvider.id,
          base_url: nextBaseUrl,
          // 小眼睛回显后未修改就保存 = 与「留空保留」同义：等值密钥不重复提交
          api_key: nextApiKey && nextApiKey !== revealedKey ? nextApiKey : undefined,
          default_headers_json: defaultHeaders,
          brand_id: brandId === baselineBrandId ? undefined : brandId,
        });
        savedModel = await updateModel({
          id: effectiveModel.id,
          model_key: nextModelKey,
          display_name: nextDisplayName,
          endpoint_mode: submittedEndpointMode,
          endpoint_path: submittedEndpointPath,
          context_window_tokens: contextTokens,
          max_output_tokens: outputTokens,
          reasoning_effort: reasoningEffort || undefined,
          request_overrides_json: requestOverrides,
          request_headers_json: requestHeaders,
          // U4：更新路径空串=清空（与 request_headers_json 同模式）
          notes: notes.trim(),
        });
      } else {
        savedProvider = await createProvider({
          name: nextDisplayName,
          protocol,
          base_url: nextBaseUrl,
          api_key: nextApiKey || undefined,
          default_headers_json: defaultHeaders,
          timeout_ms: 30_000,
          max_retries: 2,
          brand_id: brandId || undefined,
        });
        try {
          savedModel = await createModel({
            provider_id: savedProvider.id,
            model_key: nextModelKey,
            display_name: nextDisplayName,
            endpoint_mode: submittedEndpointMode,
            endpoint_path: submittedEndpointPath,
            context_window_tokens: contextTokens,
            max_output_tokens: outputTokens,
            reasoning_effort: reasoningEffort || undefined,
            request_overrides_json: requestOverrides,
            request_headers_json: requestHeaders,
            notes: notes.trim() || undefined,
          });
        } catch (cause) {
          await deleteProvider(savedProvider.id).catch(() => undefined);
          throw cause;
        }
      }

      // 走到这里保存必定已成功：记录引用（重试改走更新路径）并刷新背后的
      // 列表，即使随后的连接测试失败，配置也真实存在、不会假装未保存。
      // brandId 同步为后端结果（可能是自动关联的品牌），避免「保存并测试」
      // 失败后重试时把自动关联误判成用户显式清空。
      setSaved({ provider: savedProvider, model: savedModel });
      setBrandId(savedProvider.brand_id ?? "");
      onSaved();

      if (action === "save-and-test") {
        let result: TestRunResult;
        try {
          result = await testProvider({
            provider_id: savedProvider.id,
            model_id: savedModel.id,
            prompt: "Reply with OK.",
          });
        } catch (cause) {
          // 测试命令在预检阶段直接报错（如密钥缺失/配置被禁用）时也要
          // 告知「配置已保存」，并透传后端的具体原因。
          const reason = cause instanceof Error ? cause.message : String(cause);
          throw new Error(t("savedButTestFailed", { reason }));
        }
        setTestResult(result);
        if (result.status !== "success") {
          throw new Error(t("savedButTestFailed", { reason: result.error_message ?? t("testFailed") }));
        }
      }
      return { savedProvider, savedModel };
    },
    onSuccess: () => {
      onSaved();
      onClose();
    },
    onError: (cause) => setError(cause instanceof Error ? cause.message : String(cause)),
  });

  return (
    <div className="model-config-dialog-backdrop" role="presentation" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <section ref={dialogRef} tabIndex={-1} className="model-config-dialog" role="dialog" aria-modal="true" aria-label={editing ? t("editModelConfig") : t("addModelConfig")}>
        <header className="model-config-dialog-head">
          <h2>{editing ? t("editModelConfig") : t("addModelConfig")}</h2>
          <button type="button" className="model-config-icon-button" onClick={onClose} aria-label={t("close")}><X size={18} /></button>
        </header>

        <div className="model-config-dialog-body">
          {/* 协议选择器：有且只有两个按钮 */}
          <div className="model-config-protocols" role="tablist" aria-label={t("providerType")}>
            {(["openai", "anthropic"] as const).map((value) => (
              <button key={value} type="button" role="tab" aria-selected={protocol === value} disabled={editing && protocol !== value} onClick={() => selectProtocol(value)}>
                <ProviderProtocolIcon protocol={value} />{value === "openai" ? t("openAiCompatible") : t("anthropicCompatible")}
              </button>
            ))}
          </div>

          <div className="model-config-form-grid">
            <label><span>{t("baseUrl")}</span><input value={baseUrl} onChange={(event) => setBaseUrl(event.target.value)} placeholder={defaultBaseUrl(protocol)} autoFocus /></label>
            <label><span>{t("accessKey")}</span><div className="model-config-secret"><input type={showKey ? "text" : "password"} value={apiKey} onChange={(event) => setApiKey(event.target.value)} placeholder={editing ? t("keepExistingKey") : t("apiKeyPlaceholder")} /><button type="button" onClick={() => void toggleKeyVisibility()} disabled={revealingKey} title={showKey ? t("hideKey") : t("showKey")} aria-label={showKey ? t("hideKey") : t("showKey")}>{revealingKey ? <Loader2 size={15} className="spin" /> : showKey ? <EyeOff size={15} /> : <Eye size={15} />}</button></div><small className="model-config-key-hint">{t("keyStorageHint")}</small></label>
            <label>
              <span>{t("providerBrand")}</span>
              <Select value={brandId || GENERIC_BRAND_VALUE} onValueChange={(value) => setBrandId(value === GENERIC_BRAND_VALUE ? "" : value)}>
                <SelectTrigger aria-label={t("providerBrand")}><SelectValue /></SelectTrigger>
                {/* z-[240] 盖过弹窗 backdrop(190)；Escape 只收起下拉，不连带关闭弹窗（useDialogFocus 在 document 冒泡段监听） */}
                <SelectContent className="z-[240]" onEscapeKeyDown={(event) => event.stopPropagation()}>
                  <SelectItem value={GENERIC_BRAND_VALUE}>{t("genericBrand")}</SelectItem>
                  {brandOptions.map((brand) => <SelectItem key={brand.id} value={brand.id}>{brand.display_name}</SelectItem>)}
                </SelectContent>
              </Select>
            </label>
            <label><span>{t("displayName")}</span><input value={displayName} onChange={(event) => setDisplayName(event.target.value)} placeholder={t("displayNamePlaceholder")} /></label>
            {/* U1：模型标识组合框 — 可手输 + 免保存「获取模型」拉取后点选回填 */}
            <label>
              <span>{t("modelKey")}</span>
              <div className="model-config-remote-head">
                <input value={modelKey} onChange={(event) => setModelKey(event.target.value)} placeholder={t("modelKeyPlaceholder")} />
                <button type="button" onClick={() => void fetchModelOptions()} disabled={fetchingModels || !canFetchModels}>
                  {fetchingModels ? <Loader2 size={13} className="spin" /> : <DownloadCloud size={13} />}
                  {t("fetchModels")}
                </button>
              </div>
              {fetchModelsError && <div className="model-config-error" role="alert"><AlertCircle size={14} /><span>{fetchModelsError}</span></div>}
              {modelOptionsOpen && (
                modelOptions.length === 0 ? (
                  <p className="model-config-remote-empty">{t("noRemoteModels")}</p>
                ) : (
                  <div className="model-config-remote-list" role="listbox" aria-label={t("modelKey")}>
                    {modelOptions.map((remote) => (
                      <button
                        key={remote.id}
                        type="button"
                        role="option"
                        aria-selected={modelKey === remote.id}
                        className="model-config-remote-row"
                        style={{ textAlign: "left" }}
                        onClick={() => selectModelOption(remote)}
                      >
                        <code>{remote.id}</code>
                        <span>{remote.owned_by}</span>
                      </button>
                    ))}
                  </div>
                )
              )}
            </label>
            <label><span>{t("contextWindow")}</span><input type="text" inputMode="numeric" value={contextWindow} onChange={(event) => setContextWindow(event.target.value)} placeholder={t("contextWindowPlaceholder")} /></label>
            <label>
              <span>{protocol === "openai" ? t("reasoningEffort") : t("anthropicThinking")}</span>
              <Select value={reasoningEffort || DEFAULT_EFFORT_VALUE} onValueChange={(value) => setReasoningEffort(value === DEFAULT_EFFORT_VALUE ? "" : value)}>
                <SelectTrigger aria-label={protocol === "openai" ? t("reasoningEffort") : t("anthropicThinking")}><SelectValue /></SelectTrigger>
                <SelectContent className="z-[240]" onEscapeKeyDown={(event) => event.stopPropagation()}>
                  <SelectItem value={DEFAULT_EFFORT_VALUE}>{t("defaultValue")}</SelectItem>
                  <SelectItem value="low">{t("lowEffort")}</SelectItem>
                  <SelectItem value="medium">{t("mediumEffort")}</SelectItem>
                  <SelectItem value="high">{t("highEffort")}</SelectItem>
                  <SelectItem value="xhigh">{t("xhighEffort")}</SelectItem>
                  <SelectItem value="max">{t("maxEffort")}</SelectItem>
                </SelectContent>
              </Select>
            </label>
            <label><span>{t("maxOutput")}</span><input type="text" inputMode="numeric" value={maxOutput} onChange={(event) => setMaxOutput(event.target.value)} placeholder={t("maxOutputPlaceholder")} /></label>
            {/* U5：Anthropic 固定 /v1/messages，不渲染端点两字段（存量 custom 模型编辑除外） */}
            {!hideEndpointFields && (
              <>
                <label>
                  <span>{t("endpoint")}</span>
                  <Select value={endpointMode} onValueChange={(value) => { const mode = value as Model["endpoint_mode"]; setEndpointMode(mode); setCustomPath(endpointPath(mode)); }}>
                    <SelectTrigger aria-label={t("endpoint")}><SelectValue /></SelectTrigger>
                    <SelectContent className="z-[240]" onEscapeKeyDown={(event) => event.stopPropagation()}>
                      {endpointOptions.map((option) => (
                        <SelectItem key={option} value={option}>
                          {option === "responses" ? t("responses") : option === "chat_completions" ? t("chatCompletions") : option === "messages" ? t("messages") : t("custom")}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </label>
                <label className="model-config-span-two"><span>{t("endpointPath")}</span><input value={customPath} onChange={(event) => setCustomPath(event.target.value)} placeholder={endpointPath(endpointMode)} /></label>
              </>
            )}
          </div>

          <ModelJsonSection title={t("extraParameters")} enabled={useOverrides} onToggle={setUseOverrides} value={overrides} onChange={setOverrides} />
          <ModelJsonSection title={t("customHeaders")} enabled={useHeaders} onToggle={setUseHeaders} value={headers} onChange={setHeaders} />
          <ModelJsonSection title={t("modelHeaders")} hint={t("protectedHeadersHint")} enabled={useModelHeaders} onToggle={setUseModelHeaders} value={modelHeaders} onChange={setModelHeaders} />

          {/* U4：备注（模型卡 hover 展示）；形态由 model-config.css 的 form-grid textarea 规则统一。 */}
          <div className="model-config-form-grid" style={{ marginTop: 14 }}>
            <label className="model-config-span-two">
              <span>{t("notesLabel")}</span>
              <textarea
                rows={3}
                value={notes}
                onChange={(event) => setNotes(event.target.value)}
                placeholder={t("notesPlaceholder")}
              />
            </label>
          </div>

          {editing && effectiveProvider && <RemoteModelPickerBoundary provider={effectiveProvider} onCreated={onSaved} />}

          {error && <div className="model-config-error" role="alert"><AlertCircle size={15} /><span>{error}</span></div>}
          {testResult && <TestResultSummary result={testResult} />}
        </div>

        <footer className="model-config-dialog-footer">
          <button type="button" onClick={onClose}>{t("cancel")}</button>
          <button type="button" disabled={mutation.isPending} onClick={() => mutation.mutate("save-and-test")}>{mutation.isPending && mutation.variables === "save-and-test" ? t("testing") : t("saveAndTest")}</button>
          <button type="button" className="is-primary" disabled={mutation.isPending} onClick={() => mutation.mutate("save")}>{mutation.isPending && mutation.variables === "save" ? t("saving") : t("save")}</button>
        </footer>
      </section>
    </div>
  );
}

/** 获取模型需要已有 Provider 及其已配置模型列表 */
function RemoteModelPickerBoundary({ provider, onCreated }: { provider: Provider; onCreated: () => void }) {
  const { data: siblingModels = [] } = useQuery({ queryKey: ["models", provider.id], queryFn: () => listModels(provider.id) });
  const existingKeys = useMemo(() => new Set(siblingModels.map((model) => model.model_key)), [siblingModels]);
  return <RemoteModelPicker provider={provider} existingKeys={existingKeys} onCreated={onCreated} />;
}

function ModelJsonSection({ title, hint, enabled, onToggle, value, onChange }: { title: string; hint?: string; enabled: boolean; onToggle: (enabled: boolean) => void; value: string; onChange: (value: string) => void }) {
  const { t } = useLocale();
  return (
    <section className={cn("model-config-json-section", enabled && "is-open")}>
      <button type="button" className="model-config-json-toggle" aria-expanded={enabled} onClick={() => onToggle(!enabled)}>
        <span><KeyRound size={15} />{title}</span>
        <em>{enabled ? t("enabled") : t("disabled")}</em>
      </button>
      {enabled && hint && <p className="model-config-json-hint">{hint}</p>}
      {enabled && <textarea value={value} onChange={(event) => onChange(event.target.value)} rows={4} spellCheck={false} aria-label={title} />}
    </section>
  );
}

function ModelConfigurationCard({ model, provider, brand, providerBrand, testResult, testing, healthKind, isDefault, onTest, onEdit, onClone, onDelete, onSetDefault, defaultPending }: { model: Model; provider: Provider; brand: ProviderBrand | null; providerBrand: ProviderBrand | null; testResult?: TestRunResult; testing: boolean; healthKind: HealthKind; isDefault: boolean; onTest: () => void; onEdit: () => void; onClone: () => void; onDelete: () => void; onSetDefault: () => void; defaultPending: boolean }) {
  const { t } = useLocale();
  const state = testing ? "testing" : testResult?.status === "success" ? "success" : testResult?.status === "failed" || healthKind === "open" ? "failed" : healthKind === "degraded" ? "stale" : testResult ? "idle" : "idle";
  const unhealthy = healthKind === "open" || healthKind === "degraded" || !model.enabled;
  const defaultHint = !model.enabled ? t("disabled") : healthKind === "open" || healthKind === "degraded" ? t("failed") : null;
  return (
    // U4：备注作为整卡 hover 提示（无备注时不设置 title）
    <article className="model-config-card" title={model.notes ?? undefined}>
      <div className="model-config-card-head">
        {/* §7.3：模型名称前=品牌 SVG（模型名匹配→Provider 品牌→字母块兜底）；
            右上徽章=Provider 品牌图+品牌名（无品牌时回退协议图标+协议名） */}
        <div className="model-config-title">
          <h3>
            <ProviderBrandIcon brand={brand} fallbackId={`${provider.name}-${model.model_key}`} fallbackName={model.display_name} size={16} />
            <span className="model-config-title-text">{model.display_name}</span>
          </h3>
          <code>{model.model_key}</code>
        </div>
        <div className="model-config-card-badges">
          {isDefault && <span className="model-config-default-badge"><Star size={11} /> {t("currentDefault")}</span>}
          <span className="model-config-provider">
            {providerBrand?.icon_svg
              ? <ProviderBrandIcon brand={providerBrand} fallbackId={provider.name} size={11} />
              : <ProviderProtocolIcon protocol={provider.protocol} size={11} />}
            {providerBrand ? providerBrand.display_name : providerLabel(provider.protocol)}
          </span>
        </div>
      </div>
      <div className={cn("model-config-health", `is-${healthKind}`)}>
        <span className="model-config-health-dot" aria-hidden="true" />
        <span>{healthLabel(healthKind, t)}</span>
      </div>
      {/* 尺寸恒定的测试框：测试前后均为单行结果（测试中 = 行内 spinner；失败 = 红字摘要，完整错误在 title） */}
      <div className={cn("model-config-test-state", `is-${state}`)}>
        <span>{t("testConnection")}</span>
        {testing ? (
          <strong><Loader2 size={12} className="spin" />{t("testing")}</strong>
        ) : testResult ? (
          <strong title={testResult.status === "failed" ? testResult.error_message ?? undefined : undefined}>{testSummaryLine(testResult, t)}</strong>
        ) : (
          <strong>{t("notTested")}</strong>
        )}
      </div>
      {unhealthy && defaultHint && <p className="model-config-default-hint">{isDefault ? t("currentDefault") : t("setDefault")} · {defaultHint}</p>}
      <div className="model-config-card-actions">
        <button type="button" onClick={onTest} disabled={testing} aria-label={t("testConnection")}>{testing ? <Loader2 size={14} className="spin" /> : <Zap size={14} />}<span>{t("testConnection")}</span></button>
        <button type="button" onClick={onEdit} aria-label={t("editModel")}><PencilLine size={14} /><span>{t("edit")}</span></button>
        <button type="button" onClick={onClone} aria-label={t("copy")}><Copy size={14} /><span>{t("copy")}</span></button>
        <button type="button" onClick={onSetDefault} disabled={isDefault || defaultPending} title={unhealthy && defaultHint ? `${t("setDefault")} · ${defaultHint}` : t("setDefault")} aria-label={t("setDefault")}><Star size={14} /><span>{isDefault ? t("currentDefault") : t("setDefault")}</span></button>
        <button type="button" className="is-danger" onClick={onDelete} aria-label={t("deleteModel")}><Trash2 size={14} /><span>{t("delete")}</span></button>
      </div>
    </article>
  );
}

export function CloudModelConfiguration({ compact = false, providerData, modelData, searchQuery, addOpen, onAddOpenChange }: { compact?: boolean; providerData?: Provider[]; modelData?: Model[]; searchQuery?: string; addOpen?: boolean; onAddOpenChange?: (open: boolean) => void }) {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [filter, setFilter] = useState<ProtocolFilter>("all");
  const [editing, setEditing] = useState<{ model: Model; provider: Provider } | null>(null);
  const [adding, setAdding] = useState(false);
  const [testResults, setTestResults] = useState<Record<string, TestRunResult>>({});
  const [testingIds, setTestingIds] = useState<Set<string>>(new Set());
  const [batch, setBatch] = useState<ModelTestBatchSnapshot | null>(null);
  const [batchOperationId, setBatchOperationId] = useState<string | null>(null);
  const brands = useBrands();
  const providerQuery = useQuery({ queryKey: ["providers"], queryFn: listProviders, enabled: providerData === undefined });
  const modelQuery = useQuery({ queryKey: ["models", "catalog"], queryFn: () => listModels(), enabled: modelData === undefined });
  const providers = providerData ?? providerQuery.data ?? [];
  const models = (modelData ?? modelQuery.data ?? []).filter((model) => !isAutoSentinel(model.model_key) && !isAutoSentinel(model.id));
  const providersLoading = providerData === undefined && providerQuery.isLoading;
  const modelsLoading = modelData === undefined && modelQuery.isLoading;
  const providersError = providerQuery.error;
  const modelsError = modelQuery.error;
  const providerById = useMemo(() => new Map(providers.map((provider) => [provider.id, provider])), [providers]);
  const { data: defaultModelId } = useQuery({ queryKey: ["default-model"], queryFn: getDefaultModel });
  const healthKey = models.map((model) => model.id).join(",");
  const { data: healthById = {} } = useQuery({
    queryKey: ["model-health", healthKey],
    queryFn: async () => {
      const entries = await Promise.all(models.map(async (model) => {
        try {
          return [model.id, { health: await getModelHealth(model.id), error: false }] as const;
        } catch {
          return [model.id, { health: null, error: true }] as const;
        }
      }));
      return Object.fromEntries(entries) as Record<string, HealthFetch>;
    },
    enabled: models.length > 0,
    staleTime: 15_000,
  });
  // 页级搜索（可选）：按显示名 / 模型标识 / Provider 名称 / Base URL 过滤
  const normalizedQuery = (searchQuery ?? "").trim().toLowerCase();
  const filtered = models.filter((model) => {
    const provider = providerById.get(model.provider_id);
    if (!provider || (filter !== "all" && provider.protocol !== filter)) return false;
    if (!normalizedQuery) return true;
    return `${model.display_name} ${model.model_key} ${provider.name} ${provider.base_url}`.toLowerCase().includes(normalizedQuery);
  });
  // 添加对话框可由页面头部的主操作按钮受控打开；未受控时使用内部按钮
  const externallyControlled = addOpen !== undefined;
  const openAddDialog = () => (externallyControlled ? onAddOpenChange?.(true) : setAdding(true));
  const showAddDialog = adding || addOpen === true;
  const providersEmpty = !providersLoading && providers.length === 0;
  const emptyProviderPrompted = useRef(false);
  useEffect(() => {
    // 受控模式由页面在 query 完成后再打开，避免 loading 时 [] 误弹对话框
    if (externallyControlled || !providersEmpty || emptyProviderPrompted.current) return;
    emptyProviderPrompted.current = true;
    setAdding(true);
  }, [externallyControlled, providersEmpty]);

  const refresh = () => {
    void queryClient.invalidateQueries({ queryKey: ["providers"] });
    void queryClient.invalidateQueries({ queryKey: ["models"] });
    void queryClient.invalidateQueries({ queryKey: ["default-model"] });
    void queryClient.invalidateQueries({ queryKey: ["model-health"] });
  };

  useEffect(() => {
    if (!batchOperationId) return;
    let disposed = false;
    let timer: number | undefined;
    const poll = async () => {
      try {
        const next = await getModelTestBatch(batchOperationId);
        if (disposed || !next) return;
        setBatch(next);
        const merged: Record<string, TestRunResult> = {};
        for (const row of next.results) {
          const modelId = typeof row.model_id === "string" ? row.model_id : null;
          const parsed = asTestRunResult(row);
          if (modelId && parsed) merged[modelId] = parsed;
        }
        if (Object.keys(merged).length) setTestResults((current) => ({ ...current, ...merged }));
        if (["running", "cancelling"].includes(next.status)) timer = window.setTimeout(() => void poll(), 500);
        else void queryClient.invalidateQueries({ queryKey: ["model-health"] });
      } catch {
        setBatchOperationId(null);
      }
    };
    void poll();
    return () => { disposed = true; if (timer) window.clearTimeout(timer); };
  }, [batchOperationId, queryClient]);

  const runOne = async (model: Model, provider: Provider) => {
    setTestingIds((current) => new Set(current).add(model.id));
    try {
      const result = await testProvider({ provider_id: provider.id, model_id: model.id, prompt: "Reply with OK." });
      setTestResults((current) => ({ ...current, [model.id]: result }));
    } catch (cause) {
      setTestResults((current) => ({ ...current, [model.id]: emptyFailedResult(cause instanceof Error ? cause.message : String(cause)) }));
    } finally {
      setTestingIds((current) => { const next = new Set(current); next.delete(model.id); return next; });
      void queryClient.invalidateQueries({ queryKey: ["model-health"] });
    }
  };

  const runBatch = async () => {
    if (!filtered.length) return;
    if (batch && ["running", "cancelling"].includes(batch.status) && batchOperationId) {
      await cancelModelTests(batchOperationId);
      setBatch((current) => current ? { ...current, status: "cancelling" } : current);
      return;
    }
    const next = await testModelsBatch({ model_ids: filtered.map((model) => model.id), prompt: "Reply with OK." });
    setBatch(next);
    setBatchOperationId(next.operation_id);
  };

  const cloneMutation = useMutation({ mutationFn: (modelId: string) => cloneModel(modelId), onSuccess: refresh });
  const defaultMutation = useMutation({ mutationFn: (modelId: string) => setDefaultModel(modelId), onSuccess: refresh });
  const deleteMutation = useMutation({
    mutationFn: async ({ model, provider }: { model: Model; provider: Provider }) => {
      const siblings = models.filter((item) => item.provider_id === provider.id);
      await deleteModel(model.id);
      if (siblings.length === 1) await deleteProvider(provider.id);
    },
    onSuccess: refresh,
  });

  return (
    <section className={cn("model-config-panel", compact && "is-compact")}>
      <header className="model-config-panel-head">
        <div><h2>{t("modelConfiguration")}</h2></div>
        <div className="model-config-head-actions">
          <button type="button" onClick={() => void runBatch()} disabled={!filtered.length}>{batch && ["running", "cancelling"].includes(batch.status) ? `${t("testing")} ${batch.completed}/${batch.total}` : t("testAll")}</button>
          {!externallyControlled && <button type="button" className="is-primary" onClick={openAddDialog}><Plus size={15} />{providersEmpty ? t("addProvider") : t("addModel")}</button>}
        </div>
      </header>

      <div className="model-config-filters" role="tablist" aria-label={t("providerType")}>
        {(["all", "openai", "anthropic"] as ProtocolFilter[]).map((value) => <button key={value} type="button" role="tab" aria-selected={filter === value} onClick={() => setFilter(value)}>{value === "all" ? <LayoutGrid size={14} strokeWidth={1.8} /> : <ProviderProtocolIcon protocol={value} size={14} />}{value === "all" ? t("all") : providerLabel(value)}</button>)}
      </div>

      {(providersError || modelsError) && <div className="model-config-error" role="alert"><AlertCircle size={15} /><span>{String(providersError ?? modelsError)}</span></div>}
      {(providersLoading || modelsLoading) && <div className="model-config-loading"><Loader2 size={16} className="spin" />{t("loading")}</div>}
      {!providersLoading && !modelsLoading && filtered.length === 0 && (
        <div className="model-config-empty">
          <KeyRound size={20} strokeWidth={1.4} />
          <strong>{providersEmpty ? t("setupRequired") : t("noModelsConfigured")}</strong>
          <button type="button" className={providersEmpty ? "is-primary" : undefined} onClick={openAddDialog}>
            {providersEmpty ? t("addProvider") : t("addModel")}
          </button>
        </div>
      )}
      {filtered.length > 0 && <div className="model-config-grid">{filtered.map((model) => {
        const provider = providerById.get(model.provider_id)!;
        // 标题图标：模型名匹配优先，其次 Provider 品牌；徽章用 Provider 品牌
        //（brand_id 缺失时按 Provider 名称词匹配注册表，避免协议齿轮兜底）
        const brand = resolveModelBrand(`${model.model_key} ${model.display_name}`, provider, brands);
        const providerBrand = resolveModelBrand(provider.name, provider, brands);
        const testResult = testResults[model.id];
        const healthKind = mapHealthKind(healthById[model.id], testResult);
        return <ModelConfigurationCard key={model.id} model={model} provider={provider} brand={brand} providerBrand={providerBrand} testResult={testResult} testing={testingIds.has(model.id)} healthKind={healthKind} isDefault={defaultModelId === model.id} onTest={() => void runOne(model, provider)} onEdit={() => setEditing({ model, provider })} onClone={() => cloneMutation.mutate(model.id)} onDelete={() => { if (window.confirm(t("deleteModelConfirm", { name: model.display_name }))) deleteMutation.mutate({ model, provider }); }} onSetDefault={() => defaultMutation.mutate(model.id)} defaultPending={defaultMutation.isPending} />;
      })}</div>}

      {(showAddDialog || editing) && <ModelConfigurationDialog model={editing?.model} provider={editing?.provider} onClose={() => { setAdding(false); setEditing(null); onAddOpenChange?.(false); }} onSaved={refresh} />}
    </section>
  );
}

export { ProviderBrandIcon, ProviderProtocolIcon };
