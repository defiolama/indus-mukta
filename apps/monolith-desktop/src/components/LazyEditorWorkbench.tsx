// LazyEditorWorkbench — EditorWorkbench（含 Monaco 全部依赖）的懒加载入口。
// Monaco 本地打包后体积很大，必须与主包分离；所有使用编辑器的地方
// 一律引用本包装组件，禁止再静态 import "./EditorWorkbench"
//（vite.config.ts 对混合静态/动态导入是硬失败）。
import { lazy, Suspense } from "react";
import { ChunkFallback } from "./ChunkFallback";

const EditorWorkbenchChunk = lazy(() =>
  import("./EditorWorkbench").then((module) => ({ default: module.EditorWorkbench })),
);

export function LazyEditorWorkbench() {
  return (
    <Suspense fallback={<ChunkFallback />}>
      <EditorWorkbenchChunk />
    </Suspense>
  );
}
