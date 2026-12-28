// StatusBar — 底部信息栏
//
// 状态项使用药丸样式：工作区 · Git 分支 · Agent · Model · 视图模式 · 权限模式 · Token 成本

import type { ReactNode } from "react";
import { useAppStore } from "../store/app";
import {
  GitBranch,
  Bot,
  Cpu,
  Gauge,
  Shield,
  DollarSign,
  FolderOpen,
} from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { getUsageOverview, gitStatus, listAgents, listProviders, listModels } from "../lib/ipc";
import { useLocale } from "../lib/i18n";

const AUTO_MODEL_ID = "__auto__";

export function StatusBar() {
  const { workspacePath, permissionMode, transcriptView, selectedModelId } = useAppStore();
  const { t } = useLocale();

  const { data: agents = [] } = useQuery({ queryKey: ["agents"], queryFn: listAgents });
  const { data: providers = [] } = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const { data: models = [] } = useQuery({ queryKey: ["models"], queryFn: () => listModels() });
  const { data: git, isError: gitError } = useQuery({
    queryKey: ["status-git", workspacePath],
    queryFn: () => gitStatus(workspacePath!),
    enabled: Boolean(workspacePath),
    retry: false,
    staleTime: 15_000,
  });
  const { data: usage } = useQuery({
    queryKey: ["status-usage"],
    queryFn: () => getUsageOverview(),
    retry: false,
    staleTime: 30_000,
  });

  const isAutoModel = selectedModelId === AUTO_MODEL_ID;
  const currentModel = isAutoModel ? undefined : models.find((model) => model.id === selectedModelId);
  const currentAgent = currentModel
    ? (agents.find((agent) => agent.default_model_id === currentModel.id) ?? agents[0])
    : agents[0];
  const gitLabel = !workspacePath || gitError ? "—" : (git?.branch || "—");
  const modelLabel = isAutoModel ? t("permissionAuto") : (currentModel?.display_name ?? t("noModel"));
  const tokenLabel = usage
    ? `${usage.total_input_tokens.toLocaleString()} / ${usage.total_output_tokens.toLocaleString()}`
    : "—";

  const pills: { icon: ReactNode; label: string; title?: string; className?: string }[] = [
    {
      icon: <FolderOpen size={10} />,
      label: workspacePath ? workspacePath.split(/[\\/]/).pop()! : t("noWorkspaceLabel"),
      title: workspacePath ?? undefined,
    },
    { icon: <GitBranch size={10} />, label: gitLabel, title: t("gitStatus") },
    { icon: <Bot size={10} />, label: currentAgent?.name ?? t("noAgent") },
    { icon: <Cpu size={10} />, label: modelLabel, title: t("chooseModel") },
    { icon: <Gauge size={10} />, label: transcriptView, title: t("transcriptViewMode") },
    // 权限盾牌随模式着色（与 Composer 权限菜单同一套 is-<mode> 语义色）
    { icon: <Shield size={10} />, label: permissionMode.replace("_", " "), title: t("permissionMode"), className: `is-${permissionMode}` },
    { icon: <DollarSign size={10} />, label: tokenLabel, title: `${t("tokenCost")}: ${tokenLabel}` },
  ];

  return (
    <div className="status-bar">
      <span className="status-bar-version">IndusMukta v0.1.0</span>
      <span className="status-bar-sep">|</span>

      {pills.map((pill, i) => (
        <div key={i} title={pill.title} className={`status-pill ${pill.className ?? ""}`.trim()}>
          {pill.icon}
          <span>{pill.label}</span>
        </div>
      ))}

      <div className="status-bar-spacer" />

      <span className="flex-none" style={{ color: "var(--muted)" }}>
        {t("agentCount", { count: agents.length })} · {t("providerCount", { count: providers.length })}
      </span>
    </div>
  );
}
