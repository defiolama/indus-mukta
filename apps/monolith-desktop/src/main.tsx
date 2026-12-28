import React from "react";
import ReactDOM from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import App from "./App";
import { installGlobalContextMenuGuard } from "./components/AppContextMenu";
import { applyAccent, readAccent } from "./components/theme/use-accent";
import { APP_BUILD_HASH } from "./lib/build";
import { migrateLegacyStorage } from "./lib/legacyStorage";
import { preloadLocalePacksOnIdle } from "./lib/i18n";
import "./index.css";
import "./styles/index.css";
import "./styles/indus-glass.css";

document.documentElement.dataset.buildHash = APP_BUILD_HASH;
migrateLegacyStorage();

// 初始化强调色（<html data-accent>），后续切换由 useAccent 负责
applyAccent(readAccent());

// 右键菜单接管（任何环境，含 tauri dev）：document 冒泡阶段统一屏蔽 WebView2
// 默认菜单（后退/刷新/另存为/打印等），可编辑元素改弹应用内剪贴板菜单
// （<AppContextMenu>，挂在 App 根部）；应用内 Radix ContextMenu 已 preventDefault
// 的事件直接放行。分派规则与 Radix 兼容性细节见 components/AppContextMenu.tsx
// 顶部注释；误触刷新的兜底另见 lib/gateSession.ts。
installGlobalContextMenuGuard();

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: 1,
      refetchOnWindowFocus: false,
    },
  },
});

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <QueryClientProvider client={queryClient}>
      <App />
    </QueryClientProvider>
  </React.StrictMode>,
);

// 空闲时预加载全部非默认语言包，消除切换语言瞬间的英文回退帧（优化.md §17.2）。
preloadLocalePacksOnIdle();
