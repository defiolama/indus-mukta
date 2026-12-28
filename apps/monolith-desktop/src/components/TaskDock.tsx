// TaskDock — 全局运行集监听器（无 UI）
//
// 2026-08-13 按用户反馈移除右下角「N 个进行中 / N 排队中」悬浮窗展示；
// 组件保留为 headless 监听器，恒返回 null：
// - 自身建立不按会话过滤的全局 session-event 监听：turn_started → addRunning，
//   turn_completed / turn_failed → removeRunning（与 SessionChat 的当前会话
//   冗余写入幂等叠加，键为 sessionId）。
// - 保留原因：侧栏会话行/分组的运行 spinner 以 store/tasks.runningTurns 全局
//   运行集为数据源，SessionChat 只冗余维护当前会话，非活跃会话的运行态全靠
//   这里维护。组件由 App.tsx 装配，此处只导出。
// - turn 收口时同时 invalidate ["sessions"]：后端在 turn 完成后会后台自动总结
//   会话标题（runtime 的标题生成路径），侧栏与顶栏读同一 sessions 查询即可
//   刷新；turn_completed 再排一个 ~4s 的延迟二次 invalidate 吸收生成时差。
// - session_updated：标题总结落库后的即时推送，收到直接 invalidate ["sessions"]
//   （4s 延迟兜底保留，覆盖旧后端/事件丢失场景）。

import { useEffect, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { onSessionEvent } from "../lib/ipc";
import { addRunning, removeRunning } from "../store/tasks";

export function TaskDock() {
  const queryClient = useQueryClient();
  // ── 全局事件监听：维护全应用运行集（不看 event.session_id 是否为当前会话） ──
  const unlistenRef = useRef<(() => void) | null>(null);
  useEffect(() => {
    let disposed = false;
    const titleRefreshTimers = new Set<ReturnType<typeof setTimeout>>();
    void onSessionEvent((event) => {
      if (!event.session_id) return;
      switch (event.type) {
        case "turn_started":
          addRunning(event.session_id, { turnId: event.turn_id ?? "", title: event.title ?? "", startedAt: Date.now() });
          break;
        case "session_updated":
          // 后台标题总结完成：即时刷新会话列表（标题/更新时间已变）
          void queryClient.invalidateQueries({ queryKey: ["sessions"] });
          break;
        case "turn_completed":
        case "turn_failed":
          removeRunning(event.session_id);
          // 标题/preview/recency 等会话元数据在收口时可能已变化
          void queryClient.invalidateQueries({ queryKey: ["sessions"] });
          if (event.type === "turn_completed") {
            // 后台标题总结是异步小模型请求，~4s 后二次刷新兜底
            const timer = setTimeout(() => {
              titleRefreshTimers.delete(timer);
              void queryClient.invalidateQueries({ queryKey: ["sessions"] });
            }, 4000);
            titleRefreshTimers.add(timer);
          }
          break;
      }
    }).then((unlisten) => {
      if (disposed) unlisten();
      else unlistenRef.current = unlisten;
    }).catch(() => undefined);
    return () => {
      disposed = true;
      for (const timer of titleRefreshTimers) clearTimeout(timer);
      titleRefreshTimers.clear();
      unlistenRef.current?.();
      unlistenRef.current = null;
    };
  }, [queryClient]);

  return null;
}

// App.tsx 以默认导入装配；命名导出同时保留
export default TaskDock;
