// SettingsPage — 设置入口（委托到统一的设置大模态）
//
// 设置 UI 的唯一实现是 FeatureSettingsPage（大模态：左列导航 + 搜索过滤 +
// 右侧行式内容区，全部分区由真实 IPC 支撑）。本文件保留原导出名，
// 避免两套设置实现分叉；旧的卡片网格与占位内容已移除。

import { FeatureSettingsPage } from "./FeaturePages";

export function SettingsPage() {
  return <FeatureSettingsPage />;
}
