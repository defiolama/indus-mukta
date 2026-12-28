-- MCP 服务器级通配授权（精修 §5.1）：审批决策可选按 mcp__{server}__* 记录
-- grant。server_wide 由 decide_approval 命令写入，runtime 轮询审批行读出后
-- 决定 PermissionGate grant 的 key 用精确工具名还是服务器级通配名。
ALTER TABLE approvals ADD COLUMN server_wide INTEGER NOT NULL DEFAULT 0;
