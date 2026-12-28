// 代理：真实 Agent 管理（list/create/update/delete），语义与原设置页一致。

import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Loader2, Plus, Trash2 } from "lucide-react";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "../../components/ui/select";
import { useLocale } from "../../lib/i18n";
import { createAgent, deleteAgent, listAgents, updateAgent, type Agent } from "../../lib/ipc";
import { SectionCard } from "./SettingsPrimitives";

export function AgentsSettings() {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [creating, setCreating] = useState(false);
  const [name, setName] = useState("");
  const [role, setRole] = useState("coder");
  const { data: agents = [], isLoading } = useQuery({ queryKey: ["agents"], queryFn: listAgents });
  const refresh = () => void queryClient.invalidateQueries({ queryKey: ["agents"] });
  const createMutation = useMutation({
    mutationFn: () => createAgent({ name: name.trim(), role }),
    onSuccess: () => { setCreating(false); setName(""); refresh(); },
  });
  const toggleMutation = useMutation({
    mutationFn: (agent: Agent) => updateAgent({ id: agent.id, enabled: !agent.enabled }),
    onSuccess: refresh,
  });
  const deleteMutation = useMutation({ mutationFn: (id: string) => deleteAgent(id), onSuccess: refresh });

  return (
    <div className="settings-form-stack">
      <SectionCard title={t("agentProfiles")} action={<button type="button" className="feature-text-button" onClick={() => setCreating((value) => !value)}><Plus size={13} /> {t("newAgent")}</button>}>
        {creating && (
          <div className="settings-agent-create">
            <input value={name} onChange={(event) => setName(event.target.value)} placeholder={t("agentNamePlaceholder")} autoFocus />
            <Select value={role} onValueChange={setRole}>
              <SelectTrigger className="w-40">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="coder">{t("roleCoder")}</SelectItem>
                <SelectItem value="orchestrator">{t("roleOrchestrator")}</SelectItem>
                <SelectItem value="reviewer">{t("roleReviewer")}</SelectItem>
                <SelectItem value="researcher">{t("roleResearcher")}</SelectItem>
                <SelectItem value="planner">{t("rolePlanner")}</SelectItem>
              </SelectContent>
            </Select>
            <button type="button" className="feature-button is-primary" disabled={!name.trim() || createMutation.isPending} onClick={() => createMutation.mutate()}>{createMutation.isPending ? t("creating") : t("create")}</button>
          </div>
        )}
        {isLoading && <div className="feature-inline-loading" role="status"><Loader2 size={15} className="spin" /> {t("loading")}</div>}
        {!isLoading && agents.length === 0 && !creating && <p className="settings-inline-empty">{t("noAgentsConfigured")}</p>}
        {agents.map((agent) => (
          <div key={agent.id} className="setting-row settings-agent-row">
            <div>
              <strong>{agent.name}</strong>
              <span>{agent.role}{agent.is_orchestrator ? ` · ${t("orchestrator")}` : ""}</span>
            </div>
            <div className="settings-agent-actions">
              <button type="button" className="feature-text-button" disabled={toggleMutation.isPending} onClick={() => toggleMutation.mutate(agent)}>{agent.enabled ? t("disableModel") : t("enableModel")}</button>
              <button type="button" className="feature-icon-button is-danger" aria-label={t("deleteAgent")} title={t("deleteAgent")} disabled={deleteMutation.isPending} onClick={() => { if (window.confirm(t("deleteAgentConfirm", { name: agent.name }))) deleteMutation.mutate(agent.id); }}><Trash2 size={14} /></button>
            </div>
          </div>
        ))}
      </SectionCard>
    </div>
  );
}
