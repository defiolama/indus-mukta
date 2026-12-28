import { useCallback, useEffect, useRef, useState } from "react";
import { AlertCircle, Check, ChevronDown, ChevronRight, FileJson, FileUp, Play, Plus, Server, Square, Trash2, Wrench, X } from "lucide-react";
import { importMcpJson, isTauriRuntime, mcpAddServer, mcpImportServers, mcpListServers, mcpListTools, mcpRemoveServer, mcpStartServer, mcpStopServer, type McpServerConfig, type McpTool } from "../lib/ipc";
import { cn } from "../lib/utils";
import { useLocale } from "../lib/i18n";
import { useDialogFocus } from "../lib/useDialogFocus";
import { useAppStore } from "../store/app";

type Draft = { name: string; transportKind: "stdio" | "http"; command: string; args: string; url: string; env: string; timeout: number };
type TestState = { status: "idle" | "testing" | "success" | "error"; message?: string };

const EMPTY_DRAFT: Draft = { name: "", transportKind: "stdio", command: "", args: "", url: "", env: "", timeout: 30000 };

function draftToConfig(draft: Draft, id = `mcp-${Date.now()}`): McpServerConfig {
  const env = Object.fromEntries(draft.env.split(/\r?\n/).map((line) => line.trim()).filter(Boolean).map((line) => {
    const index = line.indexOf("=");
    return index > 0 ? [line.slice(0, index).trim(), line.slice(index + 1)] : [line, ""];
  }));
  return { id, name: draft.name.trim(), transport: { kind: draft.transportKind }, command: draft.transportKind === "stdio" ? draft.command.trim() || null : null, args: draft.args.split(/\s+/).filter(Boolean), env, url: draft.transportKind === "http" ? draft.url.trim() || null : null, enabled: true, timeout_ms: draft.timeout };
}

function draftFromConfig(config: Partial<McpServerConfig>): Draft {
  return { name: config.name ?? "", transportKind: config.transport?.kind ?? "stdio", command: config.command ?? "", args: (config.args ?? []).join(" "), url: config.url ?? "", env: Object.entries(config.env ?? {}).map(([key, value]) => `${key}=${value}`).join("\n"), timeout: config.timeout_ms ?? 30000 };
}

export function McpPanel() {
  const [servers, setServers] = useState<McpServerConfig[]>([]);
  const [tools, setTools] = useState<McpTool[]>([]);
  const [showAdd, setShowAdd] = useState(false);
  const [step, setStep] = useState<1 | 2>(1);
  const [draft, setDraft] = useState<Draft>(EMPTY_DRAFT);
  const [runningServers, setRunningServers] = useState<Set<string>>(new Set());
  const [busyId, setBusyId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [test, setTest] = useState<TestState>({ status: "idle" });
  const [logs, setLogs] = useState<Record<string, string[]>>({});
  const importInput = useRef<HTMLInputElement>(null);
  const [importingJson, setImportingJson] = useState(false);
  // .mcp.json 导入结果的内联提示（替代成功 toast）：显示在错误条同一位置
  const [importNotice, setImportNotice] = useState<string | null>(null);
  const workspacePath = useAppStore((state) => state.workspacePath);
  const { t } = useLocale();

  const appendLog = useCallback((id: string, message: string) => setLogs((current) => ({ ...current, [id]: [...(current[id] ?? []), `${new Date().toLocaleTimeString()} ${message}`].slice(-20) })), []);
  const refresh = useCallback(async () => {
    if (!isTauriRuntime()) {
      setServers([]);
      setTools([]);
      setError(null);
      return;
    }
    try {
      const [nextServers, nextTools] = await Promise.all([mcpListServers(), mcpListTools()]);
      setServers(nextServers);
      setTools(nextTools);
      setError(null);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }, []);

  useEffect(() => { void refresh(); }, [refresh]);

  const handleStart = useCallback(async (id: string) => {
    setBusyId(id);
    try {
      await mcpStartServer(id);
      setRunningServers((current) => new Set(current).add(id));
      appendLog(id, t("serverStarted"));
      await refresh();
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      setError(message);
      appendLog(id, message);
    } finally {
      setBusyId(null);
    }
  }, [appendLog, refresh, t]);

  const handleStop = useCallback(async (id: string) => {
    setBusyId(id);
    try {
      await mcpStopServer(id);
      setRunningServers((current) => { const next = new Set(current); next.delete(id); return next; });
      appendLog(id, t("serverStopped"));
      await refresh();
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : String(cause);
      setError(message);
      appendLog(id, message);
    } finally {
      setBusyId(null);
    }
  }, [appendLog, refresh, t]);

  const handleRemove = useCallback(async (id: string) => {
    try {
      await mcpRemoveServer(id);
      setRunningServers((current) => { const next = new Set(current); next.delete(id); return next; });
      await refresh();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }, [refresh]);

  const testConnection = async () => {
    if (!draft.name.trim()) { setTest({ status: "error", message: t("serverNameRequired") }); return; }
    if (draft.transportKind === "stdio" && !draft.command.trim()) { setTest({ status: "error", message: t("commandRequired") }); return; }
    if (draft.transportKind === "http") {
      try { new URL(draft.url); } catch { setTest({ status: "error", message: t("invalidHttpUrl") }); return; }
    }
    setTest({ status: "testing" });
    const testId = `mcp-test-${Date.now()}`;
    const config = draftToConfig(draft, testId);
    try {
      // stdio 与 HTTP 走同一条真实探测链路：注册临时 server → start（成功即返回已发现工具）→ 清理。
      // HTTP 不再仅凭 URL 可解析就报成功；后端尚不支持该传输时，如实显示其返回的错误。
      await mcpAddServer(config);
      try {
        const discovered = await mcpStartServer(testId);
        setTest({ status: "success", message: `${t("connectionTestPassed")} ${t("toolCount", { count: discovered.length })}` });
      } finally {
        await mcpStopServer(testId).catch(() => undefined);
        await mcpRemoveServer(testId).catch(() => undefined);
      }
    } catch (cause) {
      setTest({ status: "error", message: cause instanceof Error ? cause.message : String(cause) });
    }
  };

  const addServer = async () => {
    if (!draft.name.trim()) { setError(t("serverNameRequired")); return; }
    try {
      await mcpAddServer(draftToConfig(draft));
      setShowAdd(false);
      setStep(1);
      setDraft(EMPTY_DRAFT);
      setTest({ status: "idle" });
      await refresh();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  };

  const importConfig = async (file: File | undefined) => {
    if (!file) return;
    try {
      const raw: unknown = JSON.parse(await file.text());
      const result = await mcpImportServers(raw);
      setShowAdd(false);
      setError(null);
      appendLog("import", `${t("importConfig")} · ${t("toolCount", { count: result.imported })}`);
      await refresh();
    } catch {
      setError(t("invalidMcpConfig"));
    } finally {
      if (importInput.current) importInput.current.value = "";
    }
  };

  // 扫描项目级 .mcp.json / 用户级 ~/.Monolith/mcp.json（精修.md §5.3 第 8 步）；
  // 导入结果为未启用态，用户在列表中手动启用。失败如实显示后端错误。
  const importFromMcpJson = async () => {
    setImportingJson(true);
    setImportNotice(null);
    try {
      const results = await importMcpJson(workspacePath ?? undefined);
      const importedCount = results.filter((server) => server.imported).length;
      setImportNotice(t("mcpJsonImported", { count: importedCount }));
      setError(null);
      await refresh();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setImportingJson(false);
    }
  };

  const startExample = () => {
    setDraft({ ...EMPTY_DRAFT, name: "Filesystem tools", command: "npx", args: "-y @modelcontextprotocol/server-filesystem ." });
    setShowAdd(true);
    setStep(2);
  };

  return <div className="management-page-panel mcp-panel">
    <header className="management-page-header"><div><h1>{t("mcpServers")}</h1><p>{t("mcpServersDescription")}</p></div><div className="flex items-center gap-1"><button type="button" onClick={() => void importFromMcpJson()} disabled={importingJson} className="management-page-icon-button" aria-label={t("importFromMcpJson")} title={t("importFromMcpJson")}><FileJson size={13} /></button><button type="button" onClick={() => importInput.current?.click()} className="management-page-icon-button" aria-label={t("importConfig")}><FileUp size={13} /></button><button type="button" onClick={() => { setShowAdd(true); setStep(1); }} className="management-page-icon-button" aria-label={t("addServer")}><Plus size={13} /></button></div></header>
    <div className="management-page-scroll">
      {error && <div className="search-error m-2" role="alert"><AlertCircle size={13} /> <span>{error}</span><button type="button" aria-label={t("dismiss")} onClick={() => setError(null)}><X size={12} /></button></div>}
      {importNotice && <div className="m-2 flex items-center gap-1.5 rounded-md border border-border px-2 py-1.5 text-xs text-text-secondary" role="status"><Check size={13} className="shrink-0 text-status-success" /> <span className="flex-1">{importNotice}</span><button type="button" className="rounded p-0.5 text-text-muted hover:bg-bg-hover" aria-label={t("dismiss")} onClick={() => setImportNotice(null)}><X size={12} /></button></div>}
      {servers.length === 0 && !showAdd && <div className="mcp-empty-state"><Server size={20} /><strong>{t("noMcpServers")}</strong><span>{t("mcpEmptyDescription")}</span><div><button type="button" className="btn-primary" onClick={() => { setShowAdd(true); setStep(1); }}><Plus size={12} /> {t("addServer")}</button><button type="button" className="btn-ghost" onClick={startExample}>{t("useExample")}</button><button type="button" className="btn-ghost" onClick={() => importInput.current?.click()}><FileUp size={12} /> {t("importConfig")}</button></div></div>}
      {servers.map((server) => <ServerRow key={server.id} server={server} running={runningServers.has(server.id)} busy={busyId === server.id} tools={tools.filter((tool) => tool.server_id === server.id)} logs={logs[server.id] ?? []} onStart={() => void handleStart(server.id)} onStop={() => void handleStop(server.id)} onRemove={() => void handleRemove(server.id)} />)}
      {showAdd && <AddServerWizard step={step} draft={draft} test={test} onChange={(next) => { setDraft((current) => ({ ...current, ...next })); setTest({ status: "idle" }); }} onNext={() => setStep(2)} onBack={() => setStep(1)} onTest={() => void testConnection()} onAdd={() => void addServer()} onCancel={() => { setShowAdd(false); setTest({ status: "idle" }); }} />}
      <input ref={importInput} hidden type="file" accept=".json,application/json" onChange={(event) => void importConfig(event.target.files?.[0])} />
    </div>
  </div>;
}

function ServerRow({ server, running, busy, tools, logs, onStart, onStop, onRemove }: { server: McpServerConfig; running: boolean; busy: boolean; tools: McpTool[]; logs: string[]; onStart: () => void; onStop: () => void; onRemove: () => void }) {
  const [expanded, setExpanded] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const { t } = useLocale();
  return <div className="border-b border-border"><div className="group flex items-center gap-1.5 px-2 py-1.5 hover:bg-bg-hover"><Server size={12} className={cn("shrink-0", running ? "text-status-success" : "text-text-muted")} /><span className="flex-1 truncate text-xs">{server.name}</span><span className="text-[11px] text-text-muted">{server.transport.kind === "stdio" ? t("transportStdio") : t("transportHttp")}</span>{running ? <button type="button" disabled={busy} onClick={onStop} className="rounded p-0.5 text-text-muted hover:bg-bg-hover" aria-label={t("stop")}><Square size={11} /></button> : <button type="button" disabled={busy} onClick={onStart} className="rounded p-0.5 text-text-muted hover:bg-bg-hover" aria-label={t("start")}><Play size={11} /></button>}{confirming ? <span className="inline-confirm"><span>{t("confirmDeleteServer")}</span><button type="button" onClick={() => setConfirming(false)}>{t("cancel")}</button><button type="button" className="is-danger" onClick={() => { setConfirming(false); onRemove(); }}>{t("confirm")}</button></span> : <button type="button" onClick={() => setConfirming(true)} className="rounded p-0.5 text-text-muted hover:bg-bg-hover" aria-label={`${t("delete")} ${server.name}`}><Trash2 size={11} /></button>}<button type="button" onClick={() => setExpanded((value) => !value)} className="rounded p-0.5 text-text-muted hover:bg-bg-hover" aria-label={t("details")} aria-expanded={expanded}>{expanded ? <ChevronDown size={11} /> : <ChevronRight size={11} />}</button></div>{expanded && <div className="mcp-server-detail-expanded px-2 pb-2"><div className="mcp-server-detail"><span>{server.transport.kind === "stdio" ? `${server.command ?? "stdio"} ${(server.args ?? []).join(" ")}` : server.url ?? "http"}</span><span>{Object.keys(server.env).length} {t("environmentVariables")}</span></div><div className="flex items-center gap-1 py-0.5 text-[11px] text-text-muted"><Wrench size={10} /> {t("toolCount", { count: tools.length })}</div><div className="ml-3">{tools.length ? tools.map((tool) => <div key={tool.name} className="py-0.5"><span className="font-mono text-[11px] text-text-secondary">{tool.display_name ?? `${server.name} / ${tool.name}`}</span>{tool.description && <span className="ml-1 text-[11px] text-text-muted">— {tool.description}</span>}</div>) : <span className="text-[11px] text-text-muted">{t("noToolsDiscovered")}</span>}</div><div className="mcp-log-list"><strong>{t("logs")}</strong>{logs.length ? logs.slice(-6).map((line) => <code key={line}>{line}</code>) : <span>{t("noLogs")}</span>}</div></div>}</div>;
}

function AddServerWizard({ step, draft, test, onChange, onNext, onBack, onTest, onAdd, onCancel }: { step: 1 | 2; draft: Draft; test: TestState; onChange: (next: Partial<Draft>) => void; onNext: () => void; onBack: () => void; onTest: () => void; onAdd: () => void; onCancel: () => void }) {
  const { t } = useLocale();
  const dialogRef = useDialogFocus(onCancel);
  return <section ref={dialogRef} tabIndex={-1} className="mcp-add-wizard" role="dialog" aria-modal="true" aria-label={t("addServer")}><div className="mcp-wizard-head"><div><h2>{step === 1 ? t("chooseTransport") : t("connectionDetails")}</h2></div><button type="button" className="feature-icon-button" aria-label={t("close")} onClick={onCancel}><X size={15} /></button></div><div className="mcp-wizard-steps"><span className={cn(step === 1 && "is-active")}>1 · {t("serverBasics")}</span><span className={cn(step === 2 && "is-active")}>2 · {t("configuration")}</span></div>{step === 1 ? <div className="mcp-wizard-grid"><label className="form-field"><span>{t("serverName")}</span><input value={draft.name} onChange={(event) => onChange({ name: event.target.value })} placeholder={t("serverName")} autoFocus /></label><div className="mcp-transport-choice"><button type="button" className={cn(draft.transportKind === "stdio" && "is-active")} onClick={() => onChange({ transportKind: "stdio" })}><strong>stdio</strong><span>{t("stdioDescription")}</span></button><button type="button" className={cn(draft.transportKind === "http" && "is-active")} onClick={() => onChange({ transportKind: "http" })}><strong>HTTP</strong><span>{t("httpDescription")}</span></button></div><div className="mcp-wizard-actions"><button type="button" className="feature-button is-secondary" onClick={onCancel}>{t("cancel")}</button><button type="button" className="feature-button is-primary" disabled={!draft.name.trim()} onClick={onNext}>{t("next")}</button></div></div> : <div className="mcp-wizard-grid"><div className="mcp-form-grid">{draft.transportKind === "stdio" ? <><label className="form-field"><span>{t("command")}</span><input value={draft.command} onChange={(event) => onChange({ command: event.target.value })} placeholder={t("commandPlaceholder")} autoFocus /></label><label className="form-field"><span>{t("arguments")}</span><input value={draft.args} onChange={(event) => onChange({ args: event.target.value })} placeholder={t("argumentsPlaceholder")} /></label></> : <label className="form-field"><span>{t("httpUrl")}</span><input value={draft.url} onChange={(event) => onChange({ url: event.target.value })} placeholder="https://example.com/mcp" autoFocus /></label>}<label className="form-field"><span>{t("environmentVariables")}</span><textarea value={draft.env} onChange={(event) => onChange({ env: event.target.value })} placeholder="KEY=value" /></label><label className="form-field"><span>{t("timeout")}</span><input type="number" min={1000} value={draft.timeout} onChange={(event) => onChange({ timeout: Number(event.target.value) || 30000 })} /></label></div>{test.status !== "idle" && <div className={cn("mcp-test-result", test.status === "success" && "is-success", test.status === "error" && "is-error")} role={test.status === "error" ? "alert" : "status"}>{test.status === "testing" ? <span className="spin">◌</span> : test.status === "success" ? <Check size={14} /> : <AlertCircle size={14} />}<span>{test.status === "testing" ? t("testing") : test.message}</span></div>}<div className="mcp-wizard-actions"><button type="button" className="feature-button is-secondary" onClick={onBack}>{t("back")}</button><button type="button" className="feature-button is-secondary" onClick={onTest} disabled={test.status === "testing"}>{t("testConnection")}</button><button type="button" className="feature-button is-primary" onClick={onAdd}>{t("save")}</button></div></div>}</section>;
}
