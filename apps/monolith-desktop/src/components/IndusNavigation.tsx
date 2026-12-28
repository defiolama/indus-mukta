import { Code2, FolderOpen, History, House, MessageSquarePlus, Network, Settings2, Terminal, Sun, Moon } from "lucide-react";
import { useAppStore } from "../store/app";

export function IndusNavigation() {
  const page = useAppStore(s => s.currentPage);
  const mode = useAppStore(s => s.agentMode);
  const sidebarCollapsed = useAppStore(s => s.sidebarCollapsed);
  const mobileSidebarOpen = useAppStore(s => s.mobileSidebarOpen);
  const theme = useAppStore(s => s.theme);
  const terminalOpen = useAppStore(s => s.bottomDockExpanded);
  const go = (agentMode: "daily" | "dev") => {
    const store = useAppStore.getState();
    if (store.agentMode !== agentMode) store.setAgentMode(agentMode);
    store.requestNewTask();
  };
  const toggleHistory = () => {
    const store = useAppStore.getState();
    if (window.matchMedia("(max-width: 980px)").matches) store.setMobileSidebarOpen(!store.mobileSidebarOpen);
    else store.toggleSidebar();
  };
  const terminal = () => {
    const store = useAppStore.getState();
    if (!["welcome", "session", "editor"].includes(store.currentPage)) store.setPage("welcome");
    if (store.bottomDockExpanded) store.setBottomDockExpanded(false);
    else store.setActiveBottomTab("terminal");
  };
  return <nav className="indus-nav" aria-label="IndusMukta navigation">
    <button type="button" className="indus-rail-logo" title="IndusMukta home" aria-label="IndusMukta home" onClick={() => go("daily")}><img src="/induspragna-mark.svg" alt="" /></button>
    <button type="button" className="indus-nav-new" title="New conversation" aria-label="New conversation" onClick={() => useAppStore.getState().requestNewTask()}><MessageSquarePlus size={19}/></button>
    <div className="indus-nav-main">
      <button type="button" title="Chat home" aria-label="Chat home" aria-pressed={page === "welcome" && mode === "daily"} onClick={() => go("daily")}><House size={19}/></button>
      <button type="button" title="Conversation history" aria-label="Conversation history" aria-pressed={!sidebarCollapsed || mobileSidebarOpen} onClick={toggleHistory}><History size={19}/></button>
      <button type="button" title="Coding agent" aria-label="Coding agent" aria-pressed={page === "welcome" && mode === "dev"} onClick={() => go("dev")}><Code2 size={20}/></button>
      <button type="button" title="Projects" aria-label="Projects" aria-pressed={page === "projects"} onClick={() => useAppStore.getState().setPage("projects")}><FolderOpen size={19}/></button>
      <button type="button" title="Terminal" aria-label="Terminal" aria-pressed={terminalOpen} onClick={terminal}><Terminal size={19}/></button>
    </div>
    <div className="indus-nav-bottom">
      <button type="button" title="Inference routes" aria-label="Inference routes" aria-pressed={page === "models"} onClick={() => useAppStore.getState().setPage("models")}><Network size={18}/></button>
      <button type="button" title="Settings" aria-label="Settings" aria-pressed={page === "settings"} onClick={() => useAppStore.getState().setPage("settings")}><Settings2 size={19}/></button>
      <button type="button" title="Switch appearance" aria-label="Switch appearance" onClick={() => useAppStore.getState().setTheme(theme === "dark" ? "light" : "dark")}>{theme === "dark" ? <Sun size={18}/> : <Moon size={18}/>}</button>
    </div>
  </nav>;
}
