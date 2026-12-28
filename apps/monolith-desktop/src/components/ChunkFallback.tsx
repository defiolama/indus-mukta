// ChunkFallback — 懒加载 chunk 的紧凑加载态。
// 只在真实的模块加载窗口内出现（本地毫秒级），不渲染占位假内容。
import { Loader2 } from "lucide-react";
import { useLocale } from "../lib/i18n";

export function ChunkFallback() {
  const { t } = useLocale();
  return (
    <div className="chunk-fallback" role="status" aria-live="polite" aria-label={t("loading")}>
      <Loader2 size={14} className="animate-spin" aria-hidden="true" />
    </div>
  );
}
