// Approval Card — 工具审批卡片
//
// 显示具体命令、目标文件、网络目标、风险和授权范围

import { useMutation, useQueryClient } from "@tanstack/react-query";
import { decideApproval, type Approval } from "../lib/ipc";
import { Check, X, ShieldAlert, Clock } from "lucide-react";
import { cn, formatRelativeTime } from "../lib/utils";
import { useState } from "react";
import { useLocale } from "../lib/i18n";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "./ui/select";

interface Props {
  approval: Approval;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  return value as Record<string, unknown>;
}

function stringField(...values: unknown[]): string | null {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value;
  }
  return null;
}

function collectPaths(sources: Array<Record<string, unknown> | null>, exclude: string | null): string[] {
  const seen = new Set<string>();
  const add = (value: unknown) => {
    if (typeof value !== "string") return;
    const path = value.trim();
    if (path && path !== exclude) seen.add(path);
  };
  for (const source of sources) {
    if (!source) continue;
    add(source.path);
    add(source.file);
    add(source.file_path);
    for (const key of ["files", "paths", "file_paths"] as const) {
      const list = source[key];
      if (Array.isArray(list)) list.forEach(add);
    }
  }
  return [...seen];
}

export function ApprovalCard({ approval }: Props) {
  const { t } = useLocale();
  const queryClient = useQueryClient();
  const [scope, setScope] = useState("once");
  // MCP 工具（mcp__{server}__{tool}）可选把决策放大到整个服务器（后端 server_wide）
  const [serverWide, setServerWide] = useState(false);

  let request: Record<string, unknown> = {};
  try {
    request = JSON.parse(approval.request_json);
  } catch {
    // ignore
  }
  const args = asRecord(request.arguments);
  const toolName = stringField(request.tool_name, args?.tool_name);
  const summary = stringField(request.summary, args?.summary);
  const command = stringField(request.command, args?.command);
  const path = stringField(request.path, args?.path);
  const files = collectPaths([request, args], path);
  const isMcpTool = toolName?.startsWith("mcp__") ?? false;

  const decideMutation = useMutation({
    mutationFn: (approved: boolean) =>
      decideApproval(approval.id, approved, scope, isMcpTool && serverWide ? true : undefined),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["pending-approvals", approval.session_id] });
    },
  });
  const pending = decideMutation.isPending;

  // 轻量单层卡：细边 + 12px 圆角，正文用排版分层，不再嵌套底色块。
  return (
    <div className="approval-card">
      {/* 头部 */}
      <div className="approval-head">
        <ShieldAlert size={13} aria-hidden="true" />
        <strong>{t("approvalRequired")}</strong>
        <span className={cn("approval-risk", `is-${approval.risk_level}`)}>{approval.risk_level}</span>
        <span className="approval-time">
          <Clock size={11} aria-hidden="true" /> {formatRelativeTime(approval.created_at_ms)}
        </span>
      </div>

      {/* 请求详情：优先展示 command / path / files，字段来自 request_json 及其 arguments */}
      <div className="approval-body">
        <code>{approval.approval_type}</code>
        {toolName && (
          <code className="approval-tool">{toolName}</code>
        )}
        {summary && (
          <p className="approval-summary">{summary}</p>
        )}
        {command && (
          <code className="approval-command">$ {command}</code>
        )}
        {path && (
          <p className="approval-path">{path}</p>
        )}
        {files.length > 0 && (
          <ul className="approval-files">
            {files.map((file) => (
              <li key={file} className="approval-path">{file}</li>
            ))}
          </ul>
        )}
      </div>

      {/* 授权范围 + 操作（真实交互语义不变）；默认 once */}
      <div className="approval-actions">
        <div className="approval-scope-field">
          <span>{t("scope")}</span>
          <Select value={scope} onValueChange={setScope} disabled={pending}>
            <SelectTrigger className="approval-scope w-40" aria-label={t("scope")}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="once">{t("once")}</SelectItem>
              <SelectItem value="turn">{t("thisTurn")}</SelectItem>
              <SelectItem value="session">{t("thisSession")}</SelectItem>
              <SelectItem value="workspace">{t("workspacePermanent")}</SelectItem>
            </SelectContent>
          </Select>
        </div>
        {isMcpTool && (
          <label className="approval-scope-field">
            <input
              type="checkbox"
              checked={serverWide}
              onChange={(e) => setServerWide(e.target.checked)}
              disabled={pending}
            />
            <span>{t("allowAllServerTools")}</span>
          </label>
        )}
        <div className="approval-actions-buttons">
          <button
            type="button"
            onClick={() => decideMutation.mutate(true)}
            disabled={pending}
            className="approval-approve"
          >
            <Check size={12} /> {t("approve")}
          </button>
          <button
            type="button"
            onClick={() => decideMutation.mutate(false)}
            disabled={pending}
            className="approval-reject"
          >
            <X size={12} /> {t("reject")}
          </button>
        </div>
      </div>
    </div>
  );
}
