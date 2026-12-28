// Monaco 本地打包配置（P0）
//
// @monaco-editor/react 默认在运行时从 CDN（jsdelivr）加载 monaco-editor；
// 打包后的桌面应用 CSP 为 script-src 'self'，离线环境下编辑器会加载失败。
// 这里改为使用随应用打包的 monaco-editor 实例 + vite `?worker` 本地 worker，
// 编辑器不再发起任何网络加载。
//
// 注意：本模块只允许被懒加载的 EditorWorkbench 引用，确保 Monaco 全量代码
// 位于懒加载 chunk 而不是主包（vite.config.ts 对混合静态/动态导入是硬失败）。
import * as monaco from "monaco-editor";
import { loader } from "@monaco-editor/react";
import EditorWorker from "monaco-editor/esm/vs/editor/editor.worker?worker";
import JsonWorker from "monaco-editor/esm/vs/language/json/json.worker?worker";
import CssWorker from "monaco-editor/esm/vs/language/css/css.worker?worker";
import HtmlWorker from "monaco-editor/esm/vs/language/html/html.worker?worker";
import TsWorker from "monaco-editor/esm/vs/language/typescript/ts.worker?worker";

// EditorWorkbench 打开的是工作区任意源码文件：ts/js 需要 IntelliSense，
// json/css/html 需要各自语言服务；其余语言（含 Diff 的 plaintext）由基础
// editor worker 承担。语法高亮本身在主线程，worker 只负责语言服务。
self.MonacoEnvironment = {
  getWorker(_workerId: string, label: string): Worker {
    switch (label) {
      case "json":
        return new JsonWorker();
      case "css":
      case "scss":
      case "less":
        return new CssWorker();
      case "html":
      case "handlebars":
      case "razor":
        return new HtmlWorker();
      case "typescript":
      case "javascript":
        return new TsWorker();
      default:
        return new EditorWorker();
    }
  },
};

// 直接把打包内的 monaco 实例交给 @monaco-editor/react，跳过其 CDN loader。
loader.config({ monaco });
