// ToastContainer — Toast 通知系统
//
// 顶部居中横幅（2026-08-13 右下角弹窗整改）：错误类通知专用，8 秒自动
// 消失，同屏最多 2 条（store.notify 裁剪）；成功/信息类反馈一律内联到
// 操作点，不再经过全局 toast。类型上仍兼容 success（个别页面沿用）。
// 展示收敛：紧凑单行卡片、文案两行截断（完整文本放 title 悬浮提示）、
// 重复拼接的错误文案渲染前去重。位置与入场动画见 index.css .toast* 区。

import { useAppStore } from "../store/app";
import { CheckCircle2, XCircle, X } from "lucide-react";
import { useLocale } from "../lib/i18n";

/** 同一句话以「: 」拼接重复出现（如 `A: A`）时收敛为一句：只做一次中点切分比较 */
function collapseRepeatedMessage(message: string): string {
  const mid = (message.length - 2) / 2;
  if (
    Number.isInteger(mid) && mid > 0
    && message.slice(mid, mid + 2) === ": "
    && message.slice(0, mid) === message.slice(mid + 2)
  ) {
    return message.slice(0, mid);
  }
  return message;
}

export function ToastContainer() {
  const { t } = useLocale();
  const { toasts, dismissToast } = useAppStore();

  if (toasts.length === 0) return null;

  return (
    <div className="toast-stack">
      {toasts.map((toast) => {
        const message = collapseRepeatedMessage(toast.message);
        return (
          <div key={toast.id} className={`toast ${toast.type}`}>
            {toast.type === "success" ? (
              <CheckCircle2 size={16} />
            ) : (
              <XCircle size={16} />
            )}
            <p title={message}>{message}</p>
            <button onClick={() => dismissToast(toast.id)} aria-label={t("dismiss")}>
              <X size={12} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
