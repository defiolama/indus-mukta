// LazyTerminalView — TerminalView（含 @xterm/xterm 及插件）的懒加载入口。
// 终端只有在用户真正打开底部面板/右侧终端时才需要 xterm；所有使用终端的
// 地方一律引用本包装组件，禁止再静态 import "./TerminalView"
//（vite.config.ts 对混合静态/动态导入是硬失败）。
import { lazy, Suspense } from "react";
import { ChunkFallback } from "./ChunkFallback";

const TerminalViewChunk = lazy(() =>
  import("./TerminalView").then((module) => ({ default: module.TerminalView })),
);

export function LazyTerminalView() {
  return (
    <Suspense fallback={<ChunkFallback />}>
      <TerminalViewChunk />
    </Suspense>
  );
}
