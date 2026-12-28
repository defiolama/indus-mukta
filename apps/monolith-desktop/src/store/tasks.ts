// Tasks Store — 全局运行集与 follow-up 队列（精修.md §7 P3）
//
// runningTurns：sessionId → 正在运行的 turn。TaskDock 的全局 session-event
// 监听维护全应用状态；SessionChat 对当前会话冗余写入，保证 Dock 未挂载时
// 当前会话的运行态也正确。
// followUpQueue：同会话流式期间暂存的后续消息；turn_completed 后由
// SessionChat 自动出队发送，避免并发 send_message 触发后端 "busy"。

import { create } from "zustand";

export interface RunningTurn {
  turnId: string;
  title: string;
  startedAt: number;
}

export interface QueuedFollowUp {
  id: string;
  sessionId: string;
  content: string;
  modelId: string | null;
}

interface TasksState {
  runningTurns: Record<string, RunningTurn>;
  followUpQueue: QueuedFollowUp[];
  addRunning: (sessionId: string, turn: RunningTurn) => void;
  removeRunning: (sessionId: string) => void;
  /** 入队并返回队列项 id */
  enqueue: (item: { sessionId: string; content: string; modelId: string | null }) => string;
  /** 取出该会话最早的一条（同时从队列移除）；无则返回 undefined */
  dequeue: (sessionId: string) => QueuedFollowUp | undefined;
  removeQueued: (id: string) => void;
  updateQueued: (id: string, content: string) => void;
}

export const useTasksStore = create<TasksState>((set, get) => ({
  runningTurns: {},
  followUpQueue: [],
  addRunning: (sessionId, turn) =>
    set((state) => ({ runningTurns: { ...state.runningTurns, [sessionId]: turn } })),
  removeRunning: (sessionId) =>
    set((state) => {
      if (!state.runningTurns[sessionId]) return state;
      const next = { ...state.runningTurns };
      delete next[sessionId];
      return { runningTurns: next };
    }),
  enqueue: (item) => {
    const id = crypto.randomUUID();
    set((state) => ({ followUpQueue: [...state.followUpQueue, { ...item, id }] }));
    return id;
  },
  dequeue: (sessionId) => {
    const queue = get().followUpQueue;
    const index = queue.findIndex((entry) => entry.sessionId === sessionId);
    if (index === -1) return undefined;
    const entry = queue[index];
    set({ followUpQueue: queue.filter((_, position) => position !== index) });
    return entry;
  },
  removeQueued: (id) =>
    set((state) => ({ followUpQueue: state.followUpQueue.filter((entry) => entry.id !== id) })),
  updateQueued: (id, content) =>
    set((state) => ({
      followUpQueue: state.followUpQueue.map((entry) => (entry.id === id ? { ...entry, content } : entry)),
    })),
}));

// ── 组件外 / 事件回调中的便捷操作函数（等价于 getState() 上的方法） ──

export function addRunning(sessionId: string, turn: RunningTurn): void {
  useTasksStore.getState().addRunning(sessionId, turn);
}

export function removeRunning(sessionId: string): void {
  useTasksStore.getState().removeRunning(sessionId);
}

export function enqueue(item: { sessionId: string; content: string; modelId: string | null }): string {
  return useTasksStore.getState().enqueue(item);
}

export function dequeue(sessionId: string): QueuedFollowUp | undefined {
  return useTasksStore.getState().dequeue(sessionId);
}

export function removeQueued(id: string): void {
  useTasksStore.getState().removeQueued(id);
}

export function updateQueued(id: string, content: string): void {
  useTasksStore.getState().updateQueued(id, content);
}
