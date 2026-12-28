// Monolith IPC Client — 封装 Tauri Command 调用
//
// 前端只能通过此模块调用 Rust 核心，不直接持有 API Key

import { invoke } from "@tauri-apps/api/core";
import { routeModelDisplayName } from "./indusRoutes";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

// ── IPC DTO 类型（与 Rust monolith-protocol 对齐）────────

export interface Provider {
  id: string;
  name: string;
  protocol: "openai" | "anthropic";
  base_url: string;
  credential_id: string | null;
  default_headers_json: string | null;
  timeout_ms: number;
  max_retries: number;
  max_parallelism: number;
  requests_per_second: number;
  enabled: boolean;
  created_at_ms: number;
  updated_at_ms: number;
  /** 受控品牌注册表 ID（后端返回；未识别品牌为 null） */
  brand_id?: string | null;
}

/** 后端受控品牌注册表条目（icon_svg 已在 Rust 侧清洗，前端可信渲染） */
export interface ProviderBrand {
  id: string;
  display_name: string;
  default_protocol: "openai" | "anthropic";
  icon_svg: string;
  builtin: boolean;
  enabled: boolean;
}

export interface RemoteModelSummary {
  id: string;
  display_name: string;
  owned_by: string;
  created_at_ms: number;
  /** /v1/models 返回的上下文窗口（端点未提供时为 null/缺省），用于回填表单 */
  context_length?: number | null;
  /** /v1/models 返回的最大输出 Token（端点未提供时为 null/缺省），用于回填表单 */
  max_completion_tokens?: number | null;
}

export interface RemoteModelList {
  models: RemoteModelSummary[];
  endpoint: string;
  http_status: number;
}

export interface Model {
  id: string;
  provider_id: string;
  model_key: string;
  display_name: string;
  endpoint_mode: "responses" | "chat_completions" | "messages" | "custom";
  endpoint_path: string | null;
  context_window_tokens: number | null;
  max_output_tokens: number | null;
  reasoning_effort: string | null;
  request_overrides_json: string | null;
  max_parallelism: number;
  requests_per_second: number;
  enabled: boolean;
  created_at_ms: number;
  updated_at_ms: number;
  /** Model 级自定义请求头（JSON 对象字符串；受保护头由后端过滤） */
  request_headers_json?: string | null;
  /** 用户备注（模型卡 hover 展示；未填为 null） */
  notes?: string | null;
}

// ── Local model runtime DTOs ─────────────────────────

export type LocalSupportLevel = "full" | "partial" | "unsupported";
export type LocalRuntimeStatus = "missing" | "installing" | "ready" | "updating" | "error";
export type InstalledModelStatus = "verified" | "missing" | "corrupt";

export interface LocalGpuInfo {
  name: string;
  memory_bytes: number | null;
  driver: string | null;
  backend: string;
  compatible: boolean;
}

export interface LocalHardwareInfo {
  platform: string;
  os_version: string;
  cpu_model: string;
  cpu_threads: number;
  memory_bytes: number | null;
  gpus: LocalGpuInfo[];
  cuda_available: boolean;
  support: LocalSupportLevel;
  reason: string | null;
  checked_at_ms: number;
}

export interface LocalRuntimeInfo {
  status: LocalRuntimeStatus;
  version: string | null;
  executable: string | null;
  checked_at_ms: number;
  error: string | null;
}

export interface LocalStorageInfo {
  directory: string;
  total_bytes: number | null;
  used_bytes: number | null;
  free_bytes: number | null;
  model_bytes: number;
  migration_allowed: boolean;
}

export interface LocalQuantizationInfo {
  name: string;
  file_name: string;
  size_bytes: number;
  download_url: string;
  sha256: string | null;
}

export interface LocalCatalogModel {
  id: string;
  name: string;
  source: string;
  repo: string;
  architecture: string;
  parameter_count: string;
  license: string;
  context_tokens: number;
  capabilities: string[];
  gated: boolean;
  compatible_min_memory_bytes: number;
  quantizations: LocalQuantizationInfo[];
}

export interface LocalHubModelSummary {
  repo_id: string;
  name: string;
  downloads: number;
  likes: number;
  gated: boolean;
  last_modified: string | null;
  tags: string[];
  files: string[];
  quantizations: string[];
}

export interface LocalModelParameters {
  quantization: string;
  context_tokens: number;
  kv_cache_type: string;
  vision: boolean;
  mtp: boolean;
  chat_template: string | null;
}

export interface LocalInstalledModel {
  model_id: string;
  quantization: string;
  file_path: string;
  file_size_bytes: number;
  sha256: string | null;
  installed_at_ms: number;
  status: InstalledModelStatus;
  parameters: LocalModelParameters;
}

export interface LocalEstimateResult {
  model_id: string;
  quantization: string;
  context_tokens: number;
  estimated_memory_bytes: number;
  available_memory_bytes: number | null;
  fits_device: boolean;
  reason: string | null;
}

export interface LocalEndpointInfo {
  model_id: string;
  url: string;
  port: number;
  pid: number | null;
  started_at_ms: number;
  status: string;
  context_tokens: number;
  chat_model_id?: string | null;
  launch_args: string[];
}

export interface LocalModelActivity {
  kind: "download" | "runtime" | string;
  task_id: string;
  model_id: string | null;
  phase: string;
  downloaded_bytes: number;
  total_bytes: number | null;
  percentage: number | null;
  status: "queued" | "running" | "complete" | "error" | "cancelled" | "stale" | string;
  error: string | null;
  started_at_ms: number;
  updated_at_ms: number;
  resumable: boolean;
}

export interface LocalModelProgress {
  task_id: string;
  model_id?: string;
  phase: string;
  downloaded_bytes: number;
  total_bytes: number | null;
  percentage: number | null;
  status: string;
  error: string | null;
}

export interface LocalModelLogEntry {
  at_ms: number;
  level: string;
  message: string;
}

export interface ModelCapability {
  model_id: string;
  capability: string;
  support_level: "supported" | "unsupported" | "unknown";
  source: string;
  confidence: number | null;
  checked_at_ms: number;
  revision: number;
  stale: boolean;
}

export interface ModelTestRun {
  id: string;
  provider_id: string;
  model_id: string | null;
  status: "running" | "success" | "failed" | "cancelled" | "stale";
  first_token_ms: number | null;
  total_ms: number | null;
  tokens_per_second: number | null;
  input_tokens: number | null;
  output_tokens: number | null;
  output_sample: string | null;
  error_message: string | null;
  started_at_ms: number;
  completed_at_ms: number | null;
  test_kind: string;
  stale: boolean;
  config_fingerprint: string | null;
}

export interface CollaborationPoolRecord {
  pool: { id: string; name: string; description: string | null; mode: "single" | "parallel" | "pipeline" | "debate"; enabled: boolean; created_at_ms: number; updated_at_ms: number };
  members: Array<{ pool_id: string; agent_id: string; role: string; capability: string | null; priority: number; cost_weight: number; enabled: boolean }>;
  policy: { pool_id: string; max_depth: number; max_parallel_tasks: number; max_input_tokens: number | null; max_output_tokens: number | null; max_cost_micros: number | null; timeout_ms: number | null; requests_per_second: number; review_threshold: number; fallback_policy: string } | null;
}

export interface Agent {
  id: string;
  name: string;
  role: string;
  description: string | null;
  default_model_id: string | null;
  system_prompt: string | null;
  is_orchestrator: boolean;
  max_parallelism: number;
  max_turns: number;
  token_budget: number | null;
  enabled: boolean;
  config_json: string | null;
  created_at_ms: number;
  updated_at_ms: number;
}

export interface Session {
  id: string;
  workspace_id: string | null;
  /** 工作区根目录：仅 list_sessions 经 LEFT JOIN workspaces 带出（其余返回
   * Session 的命令不含该字段）；无工作区为 null。侧栏分组组名的回退来源
   *（取末段，workspace_name 缺失时用）。 */
  workspace_root_path?: string | null;
  /** 工作区显示名（workspaces.name，如 Home 工作区固定为 "Home"）：同样仅
   * list_sessions 带出，其余返回 Session 的命令运行时缺省；无工作区为 null。
   * 侧栏分组标签优先用它，空缺时回退 root_path 末段。 */
  workspace_name?: string | null;
  root_thread_id: string | null;
  title: string;
  preview: string | null;
  /** 会话所属模式：daily = Chat / dev = Code（历史数据迁移默认 daily）。 */
  mode: "daily" | "dev";
  status: "active" | "running" | "idle" | "completed" | "failed" | "error" | "waiting_approval" | "waiting_input" | "interrupted" | "cancelled";
  default_agent_id: string | null;
  is_pinned: boolean;
  is_archived: boolean;
  is_deleted: boolean;
  created_at_ms: number;
  updated_at_ms: number;
  recency_at_ms: number;
  archived_at_ms: number | null;
}

export interface Item {
  id: string;
  session_id: string;
  thread_id: string;
  turn_id: string;
  ordinal: number;
  kind: string;
  role: string | null;
  phase: string;
  status: string;
  content_json: string;
  created_at_ms: number;
  updated_at_ms: number;
}

export interface UsageOverviewSummary {
  total_input_tokens: number;
  total_output_tokens: number;
  total_calls: number;
  models: Array<{
    model_id: string;
    model_name: string;
    input_tokens: number;
    output_tokens: number;
    call_count: number;
  }>;
  daily: Array<{
    day: string;
    input_tokens: number;
    output_tokens: number;
  }>;
}

export type ContentPart =
  | { type: "text"; text: string }
  | { type: "image_url"; url: string; detail?: string | null }
  | { type: "image_base64"; mime_type: string; data: string }
  | { type: "audio_url"; url: string; mime_type?: string | null }
  | { type: "audio_base64"; mime_type: string; data: string }
  | { type: "artifact_ref"; artifact_id: string; mime_type?: string | null; filename?: string | null };

export interface TestRunResult {
  status: "success" | "failed";
  first_token_ms: number | null;
  total_ms: number | null;
  tokens_per_second: number | null;
  input_tokens: number | null;
  output_tokens: number | null;
  output_sample: string | null;
  error_message: string | null;
  /** HTTP 状态码（网络错误时为 null） */
  http_status?: number | null;
  /** 失败分类（auth / rate_limit / network / protocol 等，由后端给出） */
  failure_category?: string | null;
  /** 脱敏且限长的原始响应摘要 */
  raw_response_summary?: string | null;
}

export interface SessionEvent {
  type: string;
  session_id?: string;
  thread_id?: string;
  turn_id?: string;
  item_id?: string;
  task_id?: string;
  title?: string;
  assignee_agent_id?: string;
  result_item_id?: string | null;
  action?: "approved" | "rework_requested" | string;
  feedback?: string | null;
  alternative_agent_id?: string | null;
  model_call_id?: string;
  provider_id?: string | null;
  model_id?: string | null;
  status?: string;
  finish_reason?: string | null;
  scope?: string;
  direction?: string;
  content?: unknown;
  text?: string;
  usage?: {
    input_tokens: number;
    output_tokens: number;
    latency_ms: number | null;
  };
  error?: string;
  // 断流自动重连（turn_retrying）：第 attempt / max_attempts 次重试
  attempt?: number;
  max_attempts?: number;
  // 审批
  approval_id?: string;
  tool_name?: string;
  risk_level?: string;
  request_json?: string;
  // 思考事件（thinking_started / thinking_delta / thinking_completed）
  started_at_ms?: number;
  duration_ms?: number;
  truncated?: boolean;
  // 工具事件（tool_call / tool_result）
  tool_call_id?: string;
  arguments?: unknown;
  success?: boolean;
  output?: unknown;
}

// ── IPC 调用封装 ─────────────────────────────────────

export async function listProviders(): Promise<Provider[]> {
  return invoke("list_providers");
}

export async function createProvider(input: {
  name: string;
  protocol: string;
  base_url: string;
  api_key?: string;
  default_headers_json?: string;
  timeout_ms: number;
  max_retries: number;
  max_parallelism?: number;
  requests_per_second?: number;
  brand_id?: string;
}): Promise<Provider> {
  return invoke("create_provider", { input });
}

export async function updateProvider(input: {
  id: string;
  name?: string;
  base_url?: string;
  api_key?: string;
  default_headers_json?: string;
  timeout_ms?: number;
  max_retries?: number;
  enabled?: boolean;
  max_parallelism?: number;
  requests_per_second?: number;
  brand_id?: string;
}): Promise<Provider> {
  return invoke("update_provider", { input });
}

/** 后端受控品牌注册表；icon_svg 已清洗，可信渲染 */
export async function listProviderBrands(): Promise<ProviderBrand[]> {
  return invoke("list_provider_brands");
}

/** 从 Provider 端点拉取远程模型列表；不自动保存，由用户勾选确认 */
export async function listRemoteModels(providerId: string): Promise<RemoteModelList> {
  return invoke("list_remote_models", { providerId });
}

/** 按未落库的临时配置拉取远程模型列表（对话框「获取模型」，免保存即可用） */
export async function listRemoteModelsByConfig(input: {
  protocol: string;
  baseUrl: string;
  apiKey: string;
  defaultHeadersJson?: string;
}): Promise<RemoteModelList> {
  return invoke("list_remote_models_by_config", {
    protocol: input.protocol,
    baseUrl: input.baseUrl,
    apiKey: input.apiKey,
    defaultHeadersJson: input.defaultHeadersJson,
  });
}

export async function deleteProvider(id: string): Promise<void> {
  return invoke("delete_provider", { id });
}

export async function listModels(providerId?: string): Promise<Model[]> {
  const models = await invoke<Model[]>("list_models", { providerId });
  return models.map(model => ({ ...model, display_name: routeModelDisplayName(model.display_name) ?? model.display_name }));
}

export async function localModelHardware(): Promise<LocalHardwareInfo> {
  return invoke("local_model_hardware");
}

export async function localModelRuntime(): Promise<LocalRuntimeInfo> {
  return invoke("local_model_runtime");
}

export async function localModelInstallRuntime(options?: { url?: string; version?: string; force?: boolean }): Promise<string> {
  return invoke("local_model_install_runtime", {
    url: options?.url,
    version: options?.version,
    force: options?.force,
  });
}

export async function localModelCancelRuntime(taskId: string): Promise<void> {
  return invoke("local_model_cancel_runtime", { taskId });
}

export async function localModelStorage(): Promise<LocalStorageInfo> {
  return invoke("local_model_storage");
}

export async function localModelCatalog(): Promise<LocalCatalogModel[]> {
  return invoke("local_model_catalog");
}

export async function localModelBrowse(query?: string, limit = 20): Promise<LocalHubModelSummary[]> {
  return invoke("local_model_browse", { query, limit });
}

export async function localModelInstalled(): Promise<LocalInstalledModel[]> {
  return invoke("local_model_installed");
}

export async function localModelActivity(): Promise<LocalModelActivity[]> {
  return invoke("local_model_activity");
}

export async function localModelParameters(modelId: string): Promise<LocalModelParameters> {
  return invoke("local_model_parameters", { modelId });
}

export async function localModelSetParameters(modelId: string, parameters: LocalModelParameters): Promise<LocalEstimateResult> {
  return invoke("local_model_set_parameters", { modelId, parameters });
}

export async function localModelEstimate(modelId: string, parameters: LocalModelParameters): Promise<LocalEstimateResult> {
  return invoke("local_model_estimate", { modelId, parameters });
}

export async function localModelStart(modelId: string, port?: number): Promise<LocalEndpointInfo> {
  return invoke("local_model_start", { modelId, port });
}

export async function localModelStop(): Promise<void> {
  return invoke("local_model_stop");
}

export async function localModelEndpoint(): Promise<LocalEndpointInfo | null> {
  return invoke("local_model_endpoint");
}

export async function localModelDelete(modelId: string): Promise<void> {
  return invoke("local_model_delete", { modelId });
}

export async function localModelCanDelete(modelId: string): Promise<boolean> {
  return invoke("local_model_can_delete", { modelId });
}

export async function localModelLogs(modelId: string): Promise<LocalModelLogEntry[]> {
  return invoke("local_model_logs", { modelId });
}

export async function localModelDownload(modelId: string, quantization: string, url?: string, sha256?: string): Promise<string> {
  return invoke("local_model_download", { modelId, quantization, url, sha256 });
}

export async function localModelCancelDownload(taskId: string): Promise<void> {
  return invoke("local_model_cancel_download", { taskId });
}

export async function localModelMigrateStorage(destination: string): Promise<LocalStorageInfo> {
  return invoke("local_model_migrate_storage", { destination });
}

export function onLocalModelDownloadProgress(handler: (progress: LocalModelProgress) => void): Promise<UnlistenFn> {
  return listen<LocalModelProgress>("local-model-download-progress", (event) => handler(event.payload));
}

export function onLocalModelRuntimeProgress(handler: (progress: LocalModelProgress) => void): Promise<UnlistenFn> {
  return listen<LocalModelProgress>("local-model-runtime-progress", (event) => handler(event.payload));
}

export function onLocalModelStatus(handler: (payload: { model_id: string; status: string; endpoint?: LocalEndpointInfo }) => void): Promise<UnlistenFn> {
  return listen<{ model_id: string; status: string; endpoint?: LocalEndpointInfo }>("local-model-status", (event) => handler(event.payload));
}

export async function createModel(input: {
  provider_id: string;
  model_key: string;
  display_name: string;
  endpoint_mode: string;
  endpoint_path?: string;
  context_window_tokens?: number;
  max_output_tokens?: number;
  reasoning_effort?: string;
  request_overrides_json?: string;
  request_headers_json?: string;
  /** 用户备注（可选；不传等价未填写） */
  notes?: string;
  max_parallelism?: number;
  requests_per_second?: number;
  capabilities?: Array<{ capability: string; support_level: string; source?: string; confidence?: number }>;
}): Promise<Model> {
  return invoke("create_model", { input });
}

export async function deleteModel(id: string): Promise<void> {
  return invoke("delete_model", { id });
}

export async function updateModel(input: {
  id: string;
  model_key?: string;
  display_name?: string;
  endpoint_mode?: string;
  endpoint_path?: string;
  context_window_tokens?: number;
  max_output_tokens?: number;
  reasoning_effort?: string;
  request_overrides_json?: string;
  request_headers_json?: string;
  /** 用户备注：缺省=保持不变，空字符串=清空（与 request_headers_json 同模式） */
  notes?: string;
  enabled?: boolean;
  max_parallelism?: number;
  requests_per_second?: number;
}): Promise<Model> {
  return invoke("update_model", { input });
}

export async function cloneModel(modelId: string, displayName?: string): Promise<Model> {
  return invoke("clone_model", { modelId, displayName });
}

export async function setModelEnabled(modelId: string, enabled: boolean): Promise<void> {
  return invoke("set_model_enabled", { modelId, enabled });
}

export async function setDefaultModel(modelId: string | null): Promise<void> {
  return invoke("set_default_model", { modelId });
}

export async function getDefaultModel(): Promise<string | null> {
  return invoke("get_default_model");
}

export async function testProvider(input: {
  provider_id: string;
  model_id?: string;
  prompt: string;
}): Promise<TestRunResult> {
  return invoke("test_provider", { input });
}

export async function testModelsBatch(input: { provider_id?: string; model_ids: string[]; prompt: string }): Promise<ModelTestBatchSnapshot> {
  return invoke("test_models_batch", { input });
}

export interface ModelTestBatchSnapshot {
  operation_id: string;
  status: "running" | "cancelling" | "completed" | "cancelled";
  total: number;
  completed: number;
  results: Array<Record<string, unknown>>;
  updated_at_ms: number;
}

export async function getModelTestBatch(operationId: string): Promise<ModelTestBatchSnapshot | null> {
  return invoke("get_model_test_batch", { operationId });
}

export async function cancelModelTests(operationId: string): Promise<void> {
  return invoke("cancel_model_tests", { operationId });
}

export async function getModelHealth(modelId: string): Promise<Record<string, unknown> | null> {
  return invoke("get_model_health", { modelId });
}

export interface ModelProbeProfile {
  profile: string;
  capability: string;
  requires_media: boolean;
  max_sample_bytes: number;
}

export async function listModelProbeProfiles(): Promise<ModelProbeProfile[]> {
  return invoke("list_model_probe_profiles");
}

export async function probeModelCapabilities(modelId: string, artifactId?: string, profile?: string): Promise<ModelCapability[]> {
  return invoke("probe_model_capabilities", { modelId, artifactId, profile });
}

export async function listModelTests(input?: { provider_id?: string; model_id?: string; limit?: number }): Promise<ModelTestRun[]> {
  return invoke("list_model_tests", { providerId: input?.provider_id, modelId: input?.model_id, limit: input?.limit });
}

export async function markModelTestsStale(providerId?: string, modelId?: string): Promise<number> {
  return invoke("mark_model_tests_stale", { providerId, modelId });
}

export async function listAgents(): Promise<Agent[]> {
  return invoke("list_agents");
}

export async function createAgent(input: {
  name: string;
  role: string;
  default_model_id?: string;
  system_prompt?: string;
}): Promise<Agent> {
  return invoke("create_agent", { input });
}

export async function updateAgent(input: {
  id: string;
  name?: string;
  role?: string;
  description?: string;
  default_model_id?: string;
  system_prompt?: string;
  is_orchestrator?: boolean;
  max_parallelism?: number;
  max_turns?: number;
  token_budget?: number;
  enabled?: boolean;
}): Promise<Agent> {
  return invoke("update_agent", { input });
}

export async function deleteAgent(id: string): Promise<void> {
  return invoke("delete_agent", { id });
}

export async function listToolGrants(agentId: string): Promise<string[]> {
  return invoke("list_tool_grants", { agentId });
}

export async function grantTool(agentId: string, toolName: string): Promise<void> {
  return invoke("grant_tool", { agentId, toolName });
}

export async function revokeTool(agentId: string, toolName: string): Promise<void> {
  return invoke("revoke_tool", { agentId, toolName });
}

export interface AgentRoute {
  id: string;
  source_agent_id: string | null;
  capability: string;
  target_agent_id: string;
  priority: number;
  condition_json: string | null;
  fallback_policy: "fail" | "next_route" | "ask_user";
  max_attempts: number;
  timeout_ms: number | null;
  enabled: boolean;
  created_at_ms: number;
  updated_at_ms: number;
}

export async function listRoutes(sourceAgentId?: string): Promise<AgentRoute[]> {
  return invoke("list_routes", { sourceAgentId: sourceAgentId ?? null });
}

export async function createRoute(input: {
  source_agent_id?: string;
  capability: string;
  target_agent_id: string;
  priority?: number;
  fallback_policy?: string;
  max_attempts?: number;
  timeout_ms?: number;
}): Promise<AgentRoute> {
  return invoke("create_route", { input });
}

export async function deleteRoute(id: string): Promise<void> {
  return invoke("delete_route", { id });
}

export async function listSessions(limit?: number, offset?: number): Promise<Session[]> {
  return invoke("list_sessions", { limit: limit ?? 50, offset: offset ?? 0 });
}

/** 最近工作区条目（list_workspaces 返回）：last_used_at_ms 为该工作区内
 * 会话的最近活动时间（无会话时为 workspaces.updated_at_ms）。 */
export interface WorkspaceSummary {
  id: string;
  name: string;
  root_path: string;
  last_used_at_ms: number;
}

/** 只读列出最近工作区（按最近使用倒序，后端 LIMIT 10）；
 * 侧栏「项目」行「打开文件夹」菜单的 Recents 数据源。 */
export async function listWorkspaces(): Promise<WorkspaceSummary[]> {
  return invoke("list_workspaces");
}

/** 从侧栏移除工作区分组：其下会话解绑为「独立会话」（不删除），
 * 随后删除 workspaces 行本身。 */
export async function removeWorkspace(id: string): Promise<void> {
  return invoke("remove_workspace", { id });
}

/** register_workspace 返回体（后端 upsert 后的完整 workspaces 行；字段可选容错） */
export interface RegisteredWorkspace {
  id: string;
  name?: string | null;
  root_path?: string | null;
  last_used_at_ms?: number | null;
}

/** 选文件夹即注册 workspace（精修.md §3.2）：复用后端 upsert_workspace_by_root_path，
 * 不再等发首条消息才惰性落库；空文件夹也能立刻出现在侧栏树上。
 * 用户主目录会被后端拒绝——以 Promise reject（错误字符串）返回，调用方自行 catch。 */
export async function registerWorkspace(rootPath: string): Promise<RegisteredWorkspace> {
  return invoke("register_workspace", { rootPath });
}

export async function getUsageOverview(startMs?: number): Promise<UsageOverviewSummary> {
  return invoke("get_usage_overview", { startMs: startMs ?? null });
}

/** usage_daily 返回行：本地日期 × 模型 的用量聚合（用量页累计图数据源） */
export interface DailyModelUsage {
  day: string;
  model_id: string;
  model_name: string;
  input_tokens: number;
  output_tokens: number;
  call_count: number;
}

export async function getUsageDaily(startAtMs?: number): Promise<DailyModelUsage[]> {
  return invoke("usage_daily", { startAtMs: startAtMs ?? null });
}

/** 用量明细导出 CSV（UTF-8 BOM；path 来自 save 对话框）；返回写入的数据行数 */
export async function exportUsageCsv(path: string, startAtMs?: number): Promise<number> {
  return invoke("export_usage_csv", { path, startAtMs: startAtMs ?? null });
}

export async function createSession(input: {
  title?: string;
  agent_id?: string;
  /** 已知工作区内新建会话时传入；后端 CreateSessionInput 已支持。 */
  workspace_id?: string;
  /** 会话模式（Chat=daily / Code=dev）；后端 CreateSessionInput.mode 可选，缺省 daily。 */
  mode?: "daily" | "dev";
}): Promise<Session> {
  return invoke("create_session", { input });
}

export async function renameSession(id: string, title: string): Promise<void> {
  return invoke("rename_session", { id, title });
}

export async function togglePinnedSession(id: string, pinned: boolean): Promise<void> {
  return invoke("toggle_pinned_session", { id, pinned });
}

export async function archiveSession(id: string, archived: boolean): Promise<void> {
  return invoke("archive_session", { id, archived });
}

export async function deleteSession(id: string): Promise<void> {
  return invoke("delete_session", { id });
}

export async function listItems(threadId: string, limit?: number, offset?: number): Promise<Item[]> {
  return invoke("list_items", { threadId, limit: limit ?? 100, offset: offset ?? 0 });
}

/** 游标分页：读取最新 limit 条 Item（升序返回，含 ordinal） */
export async function listLatestItems(threadId: string, limit: number): Promise<Item[]> {
  return invoke("list_latest_items", { threadId, limit });
}

/** 游标分页：读取 ordinal < beforeOrdinal 的更早 limit 条 Item（升序返回） */
export async function listItemsBefore(threadId: string, beforeOrdinal: number, limit: number): Promise<Item[]> {
  return invoke("list_items_before", { threadId, beforeOrdinal, limit });
}

export async function sendMessage(input: {
  session_id: string;
  thread_id: string;
  content: string;
  model_id?: string;
  workspace_path?: string;
  parts?: ContentPart[];
  collaboration_pool_id?: string;
}): Promise<void> {
  return invoke("send_message", { input });
}

export async function ingestArtifact(input: { path: string; session_id?: string; retention_days?: number }): Promise<{
  id: string;
  mime_type: string;
  size_bytes: number;
  sha256: string;
  retention_until_ms?: number | null;
}> {
  return invoke("ingest_artifact", { input });
}

export async function deleteArtifact(artifactId: string): Promise<void> {
  return invoke("delete_artifact", { artifactId });
}

export async function exportArtifact(artifactId: string, destinationPath: string): Promise<{
  artifact_id: string;
  path: string;
  size_bytes: number;
  sha256: string;
}> {
  return invoke("export_artifact", { artifactId, destinationPath });
}

export async function setArtifactRetention(artifactId: string, retentionDays?: number): Promise<void> {
  return invoke("set_artifact_retention", { artifactId, retentionDays });
}

export async function cleanupExpiredArtifacts(): Promise<number> {
  return invoke("cleanup_expired_artifacts");
}

export async function setModelCapability(input: {
  model_id: string;
  capability: string;
  support_level: string;
  source?: string;
  confidence?: number;
}): Promise<void> {
  return invoke("set_model_capability", input);
}

export async function listModelCapabilities(modelId: string): Promise<unknown[]> {
  return invoke("list_model_capabilities", { modelId });
}

export async function listTypedModelCapabilities(modelId: string): Promise<ModelCapability[]> {
  return invoke("list_model_capabilities", { modelId });
}

export async function listCollaborationPools(): Promise<CollaborationPoolRecord[]> {
  return invoke("list_collaboration_pools");
}

export async function createCollaborationPool(input: { name: string; description?: string; mode?: string }): Promise<CollaborationPoolRecord["pool"]> {
  return invoke("create_collaboration_pool", { input });
}

export async function setCollaborationMember(input: Record<string, unknown>): Promise<void> {
  return invoke("set_collaboration_member", { input });
}

export async function setCollaborationPolicy(input: Record<string, unknown>): Promise<void> {
  return invoke("set_collaboration_policy", { input });
}

export async function planCollaboration(poolId: string, requiredCapabilities: string[]): Promise<Record<string, unknown>> {
  return invoke("plan_collaboration", { poolId, requiredCapabilities });
}

export async function interruptSession(sessionId: string): Promise<void> {
  return invoke("interrupt_session", { sessionId });
}

export async function getApiKeyMask(providerId: string): Promise<string> {
  return invoke("get_api_key_mask", { providerId });
}

/** 回显已保存的 API Key 明文（模型配置弹窗小眼睛）；无密钥返回空串。 */
export async function revealProviderApiKey(providerId: string): Promise<string> {
  return invoke("reveal_provider_api_key", { providerId });
}

// ── Turn 级用量（精修.md §8）──────────────────────────

/** list_turn_usages 返回项：turn 级真实 token 消耗（agent_runs JOIN usage_records）；
 * 并行 Rust 代理实现，字段用可选容错。 */
export interface TurnUsage {
  turn_id: string;
  input_tokens?: number | null;
  output_tokens?: number | null;
  completed_at_ms?: number | null;
  duration_ms?: number | null;
}

/** 历史消息的 turn 级用量：填充各 assistant turn 底部信息栏 */
export async function listTurnUsages(threadId: string): Promise<TurnUsage[]> {
  return invoke("list_turn_usages", { threadId });
}

// ── Skills（用户级 SKILL.md 闭环）─────────────────────

export interface SkillInfo {
  id: string;
  name: string;
  description: string;
  enabled: boolean;
  permission_risk: boolean;
  created_at_ms: number;
  updated_at_ms: number;
  heading?: string;
  body?: string;
  path?: string;
}

export async function skillList(): Promise<SkillInfo[]> {
  return invoke("skill_list");
}

export async function skillInstall(sourcePath: string): Promise<SkillInfo> {
  return invoke("skill_install", { sourcePath });
}

export async function skillSetEnabled(id: string, enabled: boolean): Promise<void> {
  return invoke("skill_set_enabled", { id, enabled });
}

export async function skillRemove(id: string): Promise<void> {
  return invoke("skill_remove", { id });
}

export async function skillGet(id: string): Promise<SkillInfo> {
  return invoke("skill_get", { id });
}

// ── Skills 扫描（精修.md §5.4 P5 契约：list_skills / set_skill_enabled）──
// 与上方 skill_* 闭环 API 并存：本组对应后端按 SKILL.md 目录扫描的发现列表
//（用户级 ~/.Monolith/skills 与工作区 .claude/skills、.monolith/skills），
// 以 name 为键启停；字段可选容错（并行 Rust 代理实现）。

export interface DiscoveredSkill {
  name: string;
  description?: string | null;
  enabled?: boolean;
  source?: string | null;
}

export async function listSkills(): Promise<DiscoveredSkill[]> {
  return invoke("list_skills");
}

export async function setSkillEnabled(name: string, enabled: boolean): Promise<void> {
  return invoke("set_skill_enabled", { name, enabled });
}

// ── 事件监听 ─────────────────────────────────────────

export function onSessionEvent(
  handler: (event: SessionEvent) => void,
): Promise<UnlistenFn> {
  return listen<SessionEvent>("session-event", (e) => {
    handler(e.payload);
  });
}

/**
 * 监听就绪信令（§17.2 第 2 条）：启动恢复扫描早于前端事件监听注册，
 * 后端把扫描发现的中断会话暂存；前端在事件监听器注册完成后调用本命令，
 * 后端一次性补发 `interrupted_session_detected` 事件（"session-event" 通道，
 * SessionChat 按会话消费并显示恢复横幅）。返回补发的事件数量；重复调用返回 0。
 */
export async function frontendListenersReady(): Promise<number> {
  return invoke("frontend_listeners_ready");
}

// ── 系统托盘 ─────────────────────────────────────────

export interface TrayStatus {
  available: boolean;
}

export interface TrayNavigatePayload {
  action: "open_session" | "new_chat" | "show_sessions";
  session_id?: string;
}

export async function refreshTrayMenu(): Promise<void> {
  return invoke("refresh_tray_menu");
}

export async function getTrayStatus(): Promise<TrayStatus> {
  return invoke("get_tray_status");
}

/** 关闭偏好规范值域（与后端一致；"ask" 表示每次询问） */
export type ClosePreference = "minimize_to_tray" | "quit" | "ask";

export interface ClosePreferenceState {
  preference: ClosePreference;
  tray_available: boolean;
}

/** 后端返回对象 { preference, tray_available } */
export async function getClosePreference(): Promise<ClosePreferenceState> {
  return invoke("get_close_preference");
}

/** 发送规范值；后端容错接受 null（等价 "ask"）与旧值 "tray" */
export async function setClosePreference(preference: ClosePreference | null): Promise<void> {
  return invoke("set_close_preference", { preference });
}

/** 托盘导航：open_session 打开对应会话；new_chat 进入新建对话入口 */
export function onTrayNavigate(
  handler: (payload: TrayNavigatePayload) => void,
): Promise<UnlistenFn> {
  return listen<TrayNavigatePayload>("monolith://tray-navigate", (e) => {
    handler(e.payload);
  });
}

// ── Tool ──────────────────────────────────────────────

/** list_tools 返回项：内置工具之外，已启动 MCP server 发现的工具由后端以
 * mcp__{server}__{tool} 命名并入同一列表；MCP 项字段可能缺省，用可选字段容错。 */
export interface ToolInfo {
  name: string;
  description?: string | null;
  /** read_only / low / medium / high / critical；缺省按 medium（MCP 默认审批档）处理 */
  risk_level?: string | null;
  parameters?: unknown;
}

export interface ToolResult {
  success: boolean;
  output: unknown;
  error: string | null;
}

export async function listTools(): Promise<ToolInfo[]> {
  return invoke("list_tools");
}

export async function executeTool(input: {
  tool_name: string;
  args: Record<string, unknown>;
  workspace_path?: string;
  session_id: string;
  thread_id: string;
}): Promise<ToolResult> {
  return invoke("execute_tool", input);
}

// ── Approval ──────────────────────────────────────────

export interface Approval {
  id: string;
  session_id: string;
  thread_id: string;
  turn_id: string;
  tool_call_id: string | null;
  approval_type: string;
  risk_level: string;
  request_json: string;
  status: "pending" | "approved" | "rejected" | "expired";
  decision_scope: "once" | "turn" | "session" | "workspace";
  decided_at_ms: number | null;
  created_at_ms: number;
  updated_at_ms: number;
}

export async function listPendingApprovals(sessionId: string): Promise<Approval[]> {
  return invoke("list_pending_approvals", { sessionId });
}

/** serverWide 仅对 `mcp__{server}__{tool}` 工具有意义：true = 决策适用于该 MCP
 * 服务器的全部工具（后端字段 `server_wide`，Option<bool>；缺省序列化时省略）。 */
export async function decideApproval(
  approvalId: string,
  approved: boolean,
  scope: string,
  serverWide?: boolean,
): Promise<void> {
  return invoke("decide_approval", { approvalId, approved, scope, serverWide });
}

// ── Route Simulation ─────────────────────────────────

export interface RouteRuleEvaluation {
  route_id: string;
  capability: string;
  target_agent_id: string;
  priority: number;
  max_attempts: number;
  timeout_ms: number | null;
  fallback_policy: "fail" | "next_route" | "ask_user";
  matched: boolean;
  reason: string;
}

export interface RouteCandidate {
  agent_id: string;
  agent_name: string;
  agent_role: string;
  model_display_name: string | null;
  supports_required: boolean;
  missing_capabilities: string[];
  route_id: string | null;
  priority: number | null;
}

export interface RouteEvaluation {
  required_capabilities: string[];
  decision:
    | { kind: "handle_directly" }
    | { kind: "delegate"; target_agent_id: string; capability: string; route_id: string }
    | { kind: "ask_user"; message: string };
  evaluated_rules: RouteRuleEvaluation[];
  candidates: RouteCandidate[];
  diagnostics: string[];
}

export async function simulateRoute(
  sourceAgentId: string | null,
  messages: Array<{ role: string; parts: Array<Record<string, unknown>> }>,
): Promise<RouteEvaluation> {
  return invoke("simulate_route", { sourceAgentId, messages });
}

// ── Subagent Delegation ──────────────────────────────

export async function delegateTask(
  sessionId: string,
  parentThreadId: string,
  parentTurnId: string,
  targetAgentId: string,
  taskContent: string,
): Promise<string> {
  return invoke("delegate_task", {
    sessionId,
    parentThreadId,
    parentTurnId,
    targetAgentId,
    taskContent,
  });
}

// ── Context ──────────────────────────────────────────

export interface BuiltContext {
  messages: unknown[];
  used_summary: boolean;
  summary_range: [number, number] | null;
  included_items: number;
  truncated_items: number;
  estimated_tokens: number;
  /** 逐类 token 估算（新后端提供；旧后端缺失，前端按 optional 回退） */
  breakdown?: {
    messages: number;
    system_tools: number;
    system_prompt: number;
    skills: number;
    project_context: number;
  } | null;
}

export async function compactContext(
  sessionId: string,
  threadId: string,
  keepRecent?: number,
): Promise<unknown> {
  return invoke("compact_context", { sessionId, threadId, keepRecent });
}

export async function getContextInfo(threadId: string): Promise<BuiltContext> {
  return invoke("get_context_info", { threadId });
}

// ── Fork ─────────────────────────────────────────────

export interface Thread {
  id: string;
  session_id: string;
  parent_thread_id: string | null;
  forked_from_thread_id: string | null;
  forked_from_item_id: string | null;
  agent_id: string | null;
  kind: string;
  status: string;
  cwd: string | null;
  worktree_path: string | null;
  git_branch: string | null;
  git_sha: string | null;
  history_mode: string;
  created_at_ms: number;
  updated_at_ms: number;
  recency_at_ms: number;
}

export async function forkSession(
  sessionId: string,
  sourceThreadId: string,
  forkFromItemId: string,
): Promise<Thread> {
  return invoke("fork_session", { sessionId, sourceThreadId, forkFromItemId });
}

export async function listThreads(sessionId: string): Promise<Thread[]> {
  return invoke("list_threads", { sessionId });
}

// ── Workspace / File System (P2-001) ─────────────────

export interface DirEntry {
  name: string;
  path: string;
  is_dir: boolean;
  size: number | null;
  extension: string | null;
  modified_ms: number | null;
}

export async function listDirectory(path: string): Promise<DirEntry[]> {
  return invoke("list_directory", { path });
}

export async function readFileContent(path: string): Promise<string> {
  return invoke("read_file_content", { path });
}

export async function writeFileContent(path: string, content: string): Promise<void> {
  return invoke("write_file_content", { path, content });
}

export async function getWorkspaceRoot(): Promise<string | null> {
  return invoke("get_workspace_root");
}

// ── Search (P2-006) ──────────────────────────────────

export interface FileSearchResult {
  name: string;
  path: string;
  is_dir: boolean;
  type: "filename";
}

export interface ContentSearchResult {
  file: string;
  line: number;
  text: string;
  type: "content";
}

export interface SearchOptions {
  glob?: string;
  exclude?: string[];
  regex?: boolean;
  caseSensitive?: boolean;
}

export async function searchFiles(rootPath: string, query: string, maxResults?: number, options?: SearchOptions): Promise<FileSearchResult[]> {
  return invoke("search_files", { rootPath, query, maxResults, options });
}

export async function searchContent(rootPath: string, query: string, maxResults?: number, options?: SearchOptions): Promise<ContentSearchResult[]> {
  return invoke("search_content", { rootPath, query, maxResults, options });
}

// ── PTY Terminal (P2-005) ────────────────────────────

export interface PtyCreateInfo {
  /** 实际启动的 shell 显示名(如 PowerShell / Windows PowerShell / bash) */
  shell: string;
  /** 实际启动的 shell 可执行文件完整路径(诊断用) */
  shell_path: string;
  /** 后端最终解析出的工作目录 */
  cwd: string;
}

export async function ptyCreate(id: string, cwd?: string, cols?: number, rows?: number): Promise<PtyCreateInfo> {
  return invoke("pty_create", { id, cwd, cols, rows });
}

export async function ptyWrite(id: string, data: string): Promise<void> {
  return invoke("pty_write", { id, data });
}

export async function ptyResize(id: string, cols: number, rows: number): Promise<void> {
  return invoke("pty_resize", { id, cols, rows });
}

export async function ptyKill(id: string): Promise<void> {
  return invoke("pty_kill", { id });
}

export function onPtyOutput(id: string, handler: (data: string) => void): Promise<UnlistenFn> {
  return listen<{ data: string }>(`pty-output-${id}`, (e) => {
    handler(e.payload.data);
  });
}

export function onPtyExit(id: string, handler: () => void): Promise<UnlistenFn> {
  return listen(`pty-exit-${id}`, () => handler());
}

// ── Git Operations (P2-010) ──────────────────────────

export interface GitFileStatus {
  path: string;
  status_code: string;
  staged: boolean;
  untracked: boolean;
  modified: boolean;
  added: boolean;
  deleted: boolean;
  renamed: boolean;
  /** 重命名/复制的原路径（porcelain -z 的第二字段） */
  orig_path?: string | null;
}

export interface GitStatus {
  root: string;
  branch: string;
  sha: string;
  /** 当前分支的上游（无上游为 null） */
  upstream?: string | null;
  /** 相对上游领先的提交数（可推送） */
  ahead?: number;
  /** 相对上游落后的提交数（可拉取） */
  behind?: number;
  files: GitFileStatus[];
}

export interface DiffHunk {
  file: string;
  old_start: number;
  old_count: number;
  new_start: number;
  new_count: number;
  lines: string[];
}

export interface GitDiff {
  raw: string;
  truncated?: boolean;
  total_bytes?: number;
  hunks: DiffHunk[];
}

export interface GitBranch {
  name: string;
  sha: string;
  current: boolean;
}

export interface GitCommit {
  sha: string;
  short_sha: string;
  author: string;
  email: string;
  timestamp: number;
  message: string;
}

export async function gitStatus(path: string): Promise<GitStatus> {
  return invoke("git_status", { path });
}

/**
 * file 省略 = 整仓 diff（staged ? --cached : HEAD，旧行为不变）。
 * file 提供 = 单文件 diff：staged=true 为 index vs HEAD，否则 worktree vs index；
 * 未跟踪文件由后端以真实文件内容合成全 + 差异。origFile 供重命名配对。
 */
export async function gitDiff(path: string, staged?: boolean, file?: string, origFile?: string | null): Promise<GitDiff> {
  return invoke("git_diff", { path, staged, file, origFile });
}

export async function gitShowFile(path: string, filePath: string, revision?: string): Promise<string> {
  return invoke("git_show_file", { path, filePath, revision });
}

export async function gitStage(path: string, files?: string[]): Promise<void> {
  return invoke("git_stage", { path, files });
}

export async function gitUnstage(path: string, files?: string[]): Promise<void> {
  return invoke("git_unstage", { path, files });
}

export async function gitDiscard(path: string, files: string[]): Promise<void> {
  return invoke("git_discard", { path, files });
}

export async function gitCommit(path: string, message: string): Promise<string> {
  return invoke("git_commit", { path, message });
}

export async function gitBranches(path: string): Promise<GitBranch[]> {
  return invoke("git_branches", { path });
}

export async function gitLog(path: string, maxCount?: number): Promise<GitCommit[]> {
  return invoke("git_log", { path, maxCount });
}

// ── Git 同步 / 分支 / 历史详情（源代码管理面板） ──────
// 成功返回 git 原始输出；失败 reject 的 message 即 git stderr 原文，
// 调用方应内联展示（凭据 / 冲突 / 无上游等场景不做二次包装）。

export async function gitPull(path: string): Promise<string> {
  return invoke("git_pull", { path });
}

export async function gitPush(path: string): Promise<string> {
  return invoke("git_push", { path });
}

export async function gitCheckoutBranch(path: string, name: string): Promise<string> {
  return invoke("git_checkout_branch", { path, name });
}

export async function gitCreateBranch(path: string, name: string): Promise<string> {
  return invoke("git_create_branch", { path, name });
}

/** 在尚未纳入版本控制的目录初始化 git 仓库 */
export async function gitInit(path: string): Promise<string> {
  return invoke("git_init", { path });
}

export interface GitCommitFile {
  status: string;
  path: string;
  orig_path?: string | null;
}

export interface GitCommitDetail {
  sha: string;
  body: string;
  files: GitCommitFile[];
}

/** 单个提交的完整说明与变更文件列表（历史面板详情） */
export async function gitCommitFiles(path: string, sha: string): Promise<GitCommitDetail> {
  return invoke("git_commit_files", { path, sha });
}

// ── GitHub CLI（源代码管理 → Pull Request）────────
// 成功返回 gh 的 JSON 字符串；失败 reject 的 message 即 stderr 原文
//（未安装 / 未认证 / 无 GitHub 远端）。调用方必须就地展示，不得伪造列表。

export type GhPrFilter = "all" | "mine" | "review";

export interface GhPrAuthor {
  login?: string;
  id?: string;
  name?: string;
}

export interface GhPrListItem {
  number: number;
  title: string;
  author?: GhPrAuthor | string | null;
  state?: string;
  isDraft?: boolean;
  updatedAt?: string;
  headRefName?: string;
  reviewDecision?: string | null;
}

export interface GhPrView {
  number: number;
  title: string;
  body?: string | null;
  author?: GhPrAuthor | string | null;
  state?: string;
  baseRefName?: string;
  headRefName?: string;
  additions?: number;
  deletions?: number;
  changedFiles?: number;
  url?: string;
  updatedAt?: string;
}

export async function ghPrList(root: string, filter: GhPrFilter = "all"): Promise<string> {
  return invoke("gh_pr_list", { root, filter });
}

export async function ghPrView(root: string, number: number): Promise<string> {
  return invoke("gh_pr_view", { root, number });
}

// ── Symbol Extraction (P2-007) ───────────────────────

export interface Symbol {
  kind: string;
  name: string;
  path: string;
  line: number;
}

export async function extractSymbols(path: string): Promise<Symbol[]> {
  return invoke("extract_symbols", { path });
}

// ── File Watch ───────────────────────────────────────

export function onFileChanged(watchId: string, handler: (path: string) => void): Promise<UnlistenFn> {
  return listen<{ path: string }>(`file-changed-${watchId}`, (e) => {
    handler(e.payload.path);
  });
}

export async function watchDirectory(path: string): Promise<string> {
  return invoke("watch_directory", { path });
}

// ── MCP Client (P2-013) ──────────────────────────────

export interface McpServerConfig {
  id: string;
  name: string;
  transport: { kind: "stdio" } | { kind: "http" };
  command: string | null;
  args: string[];
  env: Record<string, string>;
  url: string | null;
  enabled: boolean;
  timeout_ms: number;
}

export interface McpTool {
  name: string;
  description?: string | null;
  input_schema?: unknown;
  server_id: string;
  server_name?: string;
  display_name?: string;
}

export async function mcpAddServer(config: McpServerConfig): Promise<void> {
  return invoke("mcp_add_server", { config });
}

export async function mcpRemoveServer(id: string): Promise<void> {
  return invoke("mcp_remove_server", { id });
}

export async function mcpListServers(): Promise<McpServerConfig[]> {
  return invoke("mcp_list_servers");
}

export async function mcpStartServer(id: string): Promise<McpTool[]> {
  return invoke("mcp_start_server", { id });
}

export async function mcpListTools(): Promise<McpTool[]> {
  return invoke("mcp_list_tools");
}

export interface McpResource {
  server_id: string;
  server_name?: string;
  uri: string;
  name: string;
  title?: string | null;
  description?: string | null;
  mime_type?: string | null;
  size?: number | null;
}

export interface McpPromptArgument {
  name: string;
  title?: string | null;
  description?: string | null;
  required?: boolean | null;
}

export interface McpPrompt {
  server_id: string;
  server_name?: string;
  name: string;
  title?: string | null;
  description?: string | null;
  arguments?: McpPromptArgument[];
}

export async function mcpListResources(): Promise<McpResource[]> {
  return invoke("mcp_list_resources");
}

export async function mcpListPrompts(): Promise<McpPrompt[]> {
  return invoke("mcp_list_prompts");
}

export async function mcpCallTool(serverId: string, toolName: string, arguments_: unknown): Promise<unknown> {
  return invoke("mcp_call_tool", { serverId, toolName, arguments: arguments_ });
}

export async function mcpStopServer(id: string): Promise<void> {
  return invoke("mcp_stop_server", { id });
}

export async function mcpImportServers(config: unknown): Promise<{ imported: number; names: string[] }> {
  return invoke("mcp_import_servers", { config });
}

/** import_mcp_json 返回项：`.mcp.json` 扫描导入结果（imported=false 表示重名跳过等未导入情形） */
export interface ImportedMcpServer {
  name: string;
  transport: "stdio" | "http";
  source: "project" | "user";
  imported: boolean;
}

/** 扫描项目级 `{workspace}/.mcp.json` 与用户级 `~/.Monolith/mcp.json` 并导入（精修.md §5.3 第 8 步）。
 * 导入的服务器落库为未启用态，由用户在 MCP 列表中手动启用；workspacePath 缺省时仅扫描用户级。 */
export async function importMcpJson(workspacePath?: string): Promise<ImportedMcpServer[]> {
  return invoke("import_mcp_json", { workspacePath });
}

// ── P3: Multi-Agent Team ─────────────────────────────

export interface AgentTask {
  id: string;
  session_id: string;
  creator_thread_id: string;
  assignee_agent_id: string;
  pool_id?: string | null;
  assignee_thread_id: string | null;
  title: string;
  description: string;
  required_capability: string;
  status: string;
  priority: number;
  dependencies: string[];
  result_item_id: string | null;
  error: string | null;
  created_at_ms: number;
  started_at_ms: number | null;
  completed_at_ms: number | null;
  budget: { max_tokens: number | null; max_cost_micros: number | null; timeout_ms: number | null };
  usage: { input_tokens: number; output_tokens: number; cost_micros: number; elapsed_ms: number; provider_key?: string | null; model_key?: string | null; pool_key?: string | null };
}

export async function teamSnapshot(): Promise<AgentTask[]> {
  return invoke("team_snapshot");
}

export async function teamAddTask(task: AgentTask): Promise<void> {
  return invoke("team_add_task", { task });
}

export async function teamCancelTask(taskId: string): Promise<void> {
  return invoke("team_cancel_task", { taskId });
}

export async function teamPauseTask(taskId: string): Promise<void> {
  return invoke("team_pause_task", { taskId });
}

export async function teamResumeTask(taskId: string): Promise<void> {
  return invoke("team_resume_task", { taskId });
}

export async function teamTakeoverTask(taskId: string, agentId: string): Promise<void> {
  return invoke("team_takeover_task", { taskId, agentId });
}

export async function teamRetryTask(taskId: string): Promise<void> {
  return invoke("team_retry_task", { taskId });
}

export async function teamReviewTask(
  taskId: string,
  approved: boolean,
  feedback?: string,
  alternativeAgentId?: string,
): Promise<void> {
  return invoke("team_review_task", {
    taskId,
    approved,
    feedback: feedback ?? null,
    alternativeAgentId: alternativeAgentId ?? null,
  });
}

export async function getCollaborationExecutionPlan(planId: string): Promise<Record<string, unknown> | null> {
  return invoke("get_collaboration_execution_plan", { planId });
}

export async function executeCollaborationPlan(planId: string, sessionId: string, creatorThreadId: string): Promise<AgentTask[]> {
  return invoke("execute_collaboration_plan", { planId, sessionId, creatorThreadId });
}

export async function cancelCollaborationPlan(planId: string): Promise<number> {
  return invoke("cancel_collaboration_plan", { planId });
}

export async function teamGetBudget(): Promise<unknown> {
  return invoke("team_get_budget");
}

export async function teamBuildPlannerWorkerReviewer(template: {
  planner_agent_id: string;
  worker_agent_ids: string[];
  reviewer_agent_id: string;
  task_description: string;
}): Promise<AgentTask[]> {
  return invoke("team_build_planner_worker_reviewer", { template });
}

export async function teamBuildCrossValidation(template: {
  candidate_agent_ids: string[];
  reviewer_agent_id: string;
  task_description: string;
}): Promise<AgentTask[]> {
  return invoke("team_build_cross_validation", { template });
}

export async function teamValidateTaskPlan(plan: Record<string, unknown>): Promise<{
  valid: boolean;
  schema_version: number;
  plan_id: string;
  task_count: number;
}> {
  return invoke("team_validate_task_plan", { plan });
}

export async function teamMergeCrossValidation(candidates: Array<{
  candidate_id: string;
  answer: string;
  confidence?: number | null;
  evidence_ids?: string[];
}>): Promise<{
  selected_candidate_id: string | null;
  merged_answer: string;
  support_count: number;
  total_candidates: number;
  confidence: number;
  disagreements: string[];
}> {
  return invoke("team_merge_cross_validation", { candidates });
}

export async function teamDagTopologicalSort(): Promise<string[]> {
  return invoke("team_dag_topological_sort");
}

export async function teamDagHasCycle(): Promise<boolean> {
  return invoke("team_dag_has_cycle");
}

// ── P3: Worktree ─────────────────────────────────────

export interface WorktreeInfo {
  id: string;
  path: string;
  branch: string;
  agent_id: string;
  session_id: string;
  thread_id: string;
  created_at_ms: number;
  active: boolean;
}

export async function worktreeCreate(repoRoot: string, agentId: string, sessionId: string, threadId: string): Promise<WorktreeInfo> {
  return invoke("worktree_create", { repoRoot, agentId, sessionId, threadId });
}

export async function worktreeRemove(threadId: string, repoRoot: string): Promise<void> {
  return invoke("worktree_remove", { threadId, repoRoot });
}

export async function worktreeList(): Promise<WorktreeInfo[]> {
  return invoke("worktree_list");
}

// ── P3: File Ownership ───────────────────────────────

export interface OwnershipConflict {
  file_path: string;
  current_owners: string[];
}

export async function fileClaim(filePath: string, threadId: string): Promise<null | OwnershipConflict> {
  return invoke("file_claim", { filePath, threadId });
}

export async function fileRelease(filePath: string, threadId: string): Promise<void> {
  return invoke("file_release", { filePath, threadId });
}

export async function fileReleaseAll(threadId: string): Promise<void> {
  return invoke("file_release_all", { threadId });
}

export async function fileConflicts(): Promise<OwnershipConflict[]> {
  return invoke("file_conflicts");
}

export async function fileClaimedFiles(): Promise<{ file_path: string; owners: string[] }[]> {
  return invoke("file_claimed_files");
}

// ── P3: Session Tree ─────────────────────────────────

export interface SessionTreeNode {
  thread_id: string;
  session_id: string;
  kind: string;
  status: string;
  agent_id: string | null;
  agent_name: string | null;
  parent_thread_id: string | null;
  forked_from_thread_id: string | null;
  forked_from_item_id: string | null;
  children: SessionTreeNode[];
  item_count: number;
  created_at_ms: number;
}

export async function sessionTree(sessionId: string): Promise<SessionTreeNode[]> {
  return invoke("session_tree", { sessionId });
}

// ── P3: Route Fallback ───────────────────────────────

export async function classifyRouteError(error: string, currentRetry: number): Promise<{
  action: "retry" | "next_candidate" | "ask_user" | "give_up";
  delay_ms?: number;
}> {
  return invoke("classify_route_error", { error, currentRetry });
}

// ── P4: Session Search ───────────────────────────────

export async function searchSessionItems(query: string, sessionId?: string, limit?: number): Promise<Item[]> {
  return invoke("search_session_items", { query, sessionId, limit });
}

// ── P4: DB Maintenance ───────────────────────────────

export async function dbVacuum(): Promise<void> {
  return invoke("db_vacuum");
}

export async function dbIntegrityCheck(): Promise<string> {
  return invoke("db_integrity_check");
}

export async function dbBackup(destPath: string): Promise<void> {
  return invoke("db_backup", { destPath });
}

export async function dbStats(): Promise<{
  page_count: number;
  page_size: number;
  db_size_bytes: number;
  session_count: number;
  item_count: number;
}> {
  return invoke("db_stats");
}

// ── P4: Provider Preset ──────────────────────────────

export async function exportProviderPreset(providerId: string): Promise<unknown> {
  return invoke("export_provider_preset", { providerId });
}

export async function importProviderPreset(preset: unknown, apiKey?: string): Promise<Provider> {
  return invoke("import_provider_preset", { preset, apiKey });
}

// ── P4: Session Export ───────────────────────────────

export async function exportSession(sessionId: string, format: "json" | "markdown"): Promise<string> {
  return invoke("export_session", { sessionId, format });
}

// ── P4: Diagnostics ──────────────────────────────────

export async function exportDiagnostics(includeSessions?: boolean, includeLogs?: boolean): Promise<unknown> {
  return invoke("export_diagnostics", { includeSessions, includeLogs });
}

// ── P5: Workspace Trust ──────────────────────────────

export async function setWorkspaceTrust(workspacePath: string, trusted: boolean): Promise<void> {
  return invoke("set_workspace_trust", { workspacePath, trusted });
}

export async function getWorkspaceTrust(workspacePath: string): Promise<boolean> {
  return invoke("get_workspace_trust", { workspacePath });
}

// ── P5: Data Retention ───────────────────────────────

export async function cleanupOldData(maxAgeDays?: number): Promise<number> {
  return invoke("cleanup_old_data", { maxAgeDays });
}

// ── P5: Tool Whitelist ───────────────────────────────

export async function setToolWhitelist(workspacePath: string, tools: string[]): Promise<void> {
  return invoke("set_tool_whitelist", { workspacePath, tools });
}

export async function getToolWhitelist(workspacePath: string): Promise<string[]> {
  return invoke("get_tool_whitelist", { workspacePath });
}

// ── Local Gate / PIN（UI-031/033）─────────────────────
// 本地 PIN 登录门。Rust 侧命令在 src-tauri/src/commands.rs 并行实现中；
// 非 Tauri（浏览器 dev）环境使用内存 mock，保证登录门流程可独立预览。
// 盐方案权衡：Rust 契约只有 verifyLocalPin(hash)（无 getLocalPinSalt），
// 为保持与并行 Rust 代理的 4 命令契约同步，前端统一使用固定空盐 ""：
// setLocalPin(hashPin(pin, ""), "") / verifyLocalPin(hashPin(pin, ""))。
// 代价是同一 PIN 的哈希固定（可被离线彩虹表预计算），但本场景威胁模型是
// 防误触与轻度窥探（本地无账户体系、无网络同步），可接受；若需随机盐，
// 需另增 getLocalPinSalt() 命令并双端同步改动。

const GATE_REMEMBER_KEY = "monolith.gate.remember";

export function isTauriRuntime(): boolean {
  return "__TAURI_INTERNALS__" in window;
}

/** SHA-256(salt + ":" + pin)，输出 64 位 hex 小写 */
export async function hashPin(pin: string, salt: string): Promise<string> {
  const data = new TextEncoder().encode(`${salt}:${pin}`);
  const digest = await crypto.subtle.digest("SHA-256", data);
  return Array.from(new Uint8Array(digest))
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

/** 生成 16 字节随机盐（hex）。固定盐方案下由调用方决定是否传入 */
export async function randomSalt(): Promise<string> {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return Array.from(bytes)
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

/** 浏览器 dev 环境的 PIN 内存 mock（仅存哈希，不存明文） */
let mockPinHash: string | null = null;

export async function hasLocalPin(): Promise<boolean> {
  if (!isTauriRuntime()) return mockPinHash !== null;
  return invoke("has_local_pin");
}

export async function setLocalPin(hash: string, salt: string): Promise<void> {
  if (!isTauriRuntime()) {
    mockPinHash = hash;
    return;
  }
  await invoke("set_local_pin", { hash, salt });
}

export async function verifyLocalPin(hash: string): Promise<boolean> {
  if (!isTauriRuntime()) return mockPinHash !== null && mockPinHash === hash;
  return invoke("verify_local_pin", { hash });
}

export async function clearLocalPin(): Promise<void> {
  if (!isTauriRuntime()) {
    mockPinHash = null;
    return;
  }
  await invoke("clear_local_pin");
}

/** 记住解锁标记（localStorage），供 App 启动时直通判断 */
export function getGateRemembered(): boolean {
  try {
    return localStorage.getItem(GATE_REMEMBER_KEY) === "true";
  } catch {
    return false;
  }
}

// ── 用户本地配置文件 config.json（docs/用户配置文件.md §三/§五）────────
// <home>/.Monolith/config.json：管理数据存储位置与核心默认值。
// storage 三项为 null 时表示使用内置默认（由 effective 给出实际生效路径）。

/** defaults.permission_mode 值域（与 store 的 PermissionMode 对齐） */
export type UserConfigPermissionMode = "ask" | "auto_accept" | "plan" | "auto" | "bypass";

/** defaults.workspace_fallback：home=未选文件夹的会话归入 Home 工作区；none=保留独立会话 */
export type UserConfigWorkspaceFallback = "home" | "none";

/** config.json Schema v1（用户文件原文；null = 使用内置默认） */
export interface UserConfig {
  version: number;
  storage: {
    data_root: string | null;
    artifacts_dir: string | null;
    local_models_dir: string | null;
  };
  defaults: {
    permission_mode: UserConfigPermissionMode;
    workspace_fallback: UserConfigWorkspaceFallback;
  };
}

/** get_user_config 返回：config 原文 + 解析后的实际生效路径 */
export interface UserConfigSnapshot {
  config: UserConfig;
  effective: {
    config_path: string;
    data_root: string;
    artifacts_dir: string;
    local_models_dir: string;
  };
}

/** update_user_config 的浅合并补丁：只带要改的字段；字段置 null = 恢复内置默认 */
export interface UserConfigPatch {
  storage?: {
    data_root?: string | null;
    artifacts_dir?: string | null;
    local_models_dir?: string | null;
  };
  defaults?: {
    permission_mode?: UserConfigPermissionMode | null;
    workspace_fallback?: UserConfigWorkspaceFallback | null;
  };
}

export async function getUserConfig(): Promise<UserConfigSnapshot> {
  return invoke("get_user_config");
}

/** 返回合并后的完整 config；storage 改动重启后生效，defaults 见各字段说明 */
export async function updateUserConfig(patch: UserConfigPatch): Promise<UserConfig> {
  return invoke("update_user_config", { patch });
}

/** 用系统默认程序打开 config.json（便于手动编辑） */
export async function openConfigFile(): Promise<void> {
  return invoke("open_config_file");
}

// ── 启动健康（异常退出检测）───────────────────────────

/** 启动健康探针：unclean_shutdown=true 表示上一次运行未正常退出
 * （后端 running.marker 残留检测）。主工作台挂载后调用一次，
 * 用于诚实的恢复提示（仅 toast 一次，不做模态框）。 */
export async function getStartupHealth(): Promise<{ unclean_shutdown: boolean }> {
  return invoke("get_startup_health");
}


