// useMenuEvents — 监听 Tauri 原生菜单事件 (UI-005b)
//
// 菜单项点击 → 发送到前端 → 路由到对应行为

import { useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { useAppStore } from "../store/app";
import { createSession } from "./ipc";
import { t } from "./i18n";
import { pickWorkspaceFolder, resolveActiveWorkspaceId } from "../components/WorkspacePickerMenu";
import { useQueryClient } from "@tanstack/react-query";

export function useMenuEvents() {
  const queryClient = useQueryClient();

  useEffect(() => {
    let unlisten: (() => void) | undefined;

    const setup = async () => {
      const isDesktop = "__TAURI_INTERNALS__" in window;
      if (!isDesktop) return;

      unlisten = await listen<string>("menu-event", (event) => {
        const id = event.payload;
        const store = useAppStore.getState();

        switch (id) {
          case "new_session":
            // P1：无当前文件夹先引导选文件夹（与欢迎页一致），避免建出无归属会话
            if (!store.workspacePath) {
              store.notify("error", t("selectFolderFirst"));
              store.requestNewTask();
              break;
            }
            // 目录未注册（如仅从 localStorage 恢复）时就地注册；失败已 toast，中止
            void resolveActiveWorkspaceId().then((workspaceId) => {
              if (!workspaceId) return;
              return createSession({ title: "New Chat", mode: store.agentMode, workspace_id: workspaceId }).then((session) => {
                queryClient.invalidateQueries({ queryKey: ["sessions"] });
                store.setActiveSession(session.id);
              });
            });
            break;
          case "close_session":
            store.setActiveSession(null);
            break;
          case "open_folder":
            // 与侧栏/顶栏一致：选完文件夹注册 workspace（P1）并落在对话
            // Composer 欢迎页，取消无动作
            void pickWorkspaceFolder().then((path) => {
              if (path) store.setPage("welcome");
            });
            break;
          case "quit_app":
            void invoke("quit_app");
            break;
          case "find":
            // 聚焦侧边栏搜索框 — 通过自定义事件触发
            window.dispatchEvent(new KeyboardEvent("keydown", { ctrlKey: true, key: "f" }));
            break;
          case "preferences":
            store.setPage("settings");
            break;
          case "toggle_sidebar":
            store.toggleSidebar();
            break;
          case "toggle_inspector":
            store.toggleInspector();
            break;
          case "toggle_terminal":
            store.toggleBottomPanel();
            break;
          case "normal_view":
            store.setTranscriptView("normal");
            break;
          case "verbose_view":
            store.setTranscriptView("verbose");
            break;
          case "summary_view":
            store.setTranscriptView("summary");
            break;
          case "cmd_palette":
            store.setCommandPaletteOpen(true);
            break;
        }
      });
    };

    setup();

    return () => {
      unlisten?.();
    };
  }, [queryClient]);
}
