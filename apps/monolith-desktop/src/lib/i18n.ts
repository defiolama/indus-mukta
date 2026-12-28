import { create } from "zustand";

/** Supported UI locales. Every locale has a stable dictionary and falls back to English. */
export type Locale = "zh-CN" | "en-US" | "zh-TW" | "en-GB" | "ja" | "ko" | "de" | "fr" | "es" | "it" | "pt";

export const SUPPORTED_LOCALES: Locale[] = ["zh-CN", "en-US", "zh-TW", "en-GB", "ja", "ko", "de", "fr", "es", "it", "pt"];
// 所有首批语言都可即时切换；缺失 key 按当前语言 -> English -> 简体中文 -> key 回退。
const COMPLETE_LOCALES: Locale[] = [...SUPPORTED_LOCALES];
const STORAGE_KEY = "monolith.locale";

const english: Record<string, string> = {
  language: "Language", chinese: "简体中文", english: "English", models: "Models", skills: "Skills", automation: "Automation", integrations: "Integrations", sourceControl: "Source Control", agents: "Agents", collaboration: "Collaboration", customAgent: "Custom agent", session: "Session", settings: "Settings", close: "Close", minimize: "Minimize", maximize: "Maximize or restore", send: "Send", stop: "Stop", attach: "Attach files", noInstalledModels: "No installed models", modelActions: "Model actions", closePrompt: "Close window", closeChoice: "When closing the window:", trayOption: "Minimize to system tray", trayOptionHint: "Indus Free keeps running in the background; reopen it from the tray", quitOption: "Quit the app", quitOptionHint: "Ends the app completely; nothing keeps running in the background", dontAskAgain: "Do not ask again", confirm: "Confirm", cancel: "Cancel",
  newChat: "New Chat", search: "Search", searchSessions: "Search sessions…", searchSettings: "Search settings…", backToApp: "Back to app", languageDescription: "Choose the language used by the interface", general: "General", all: "All", active: "Active", archived: "Archived", noMatchingSession: "No matching session", startSession: "Click New Chat to start", modelLibrary: "Model Library", searchFiles: "Search Files", gitStatus: "Git Status", openWorkspace: "Open workspace", noWorkspace: "No workspace open", files: "Files", editor: "Editor", terminal: "Terminal", context: "Context", sideChat: "Side chat", viewSessionPanel: "View session panel", browser: "Browser", diff: "Diff", tasks: "Tasks", subagents: "Sub-agents", theme: "Theme", light: "Light", dark: "Dark", system: "System", menu: "Application menu", closeMenu: "Close menu", mobileMenu: "Open menu", clearSearch: "Clear search", collapseSidebar: "Collapse sidebar", expandSidebar: "Expand sidebar", toggleSidebar: "Toggle sidebar", toggleInspector: "Toggle right panel", shortcuts: "Shortcuts", shortcutHint: "Shortcuts: Ctrl+N new session · Ctrl+W close · Ctrl+B sidebar · Ctrl+\\ right panel · Ctrl+` terminal · Ctrl+O view · Ctrl+, settings", savedChanges: "Changes saved", undoneChange: "Last change undone", redoneChange: "Last change redone", you: "You", noModel: "No model configured", noModels: "No models configured", approvalRequired: "Approval required", retry: "Retry", failed: "Failed", stopped: "Stopped", generating: "Generating…", queued: "Queued", disconnected: "Disconnected", ready: "Ready", workspace: "Workspace", languageChanged: "Language changed", sidebar: "Sidebar", inspectorQuickRail: "Right panel shortcuts", rename: "Rename", pin: "Pin", unpin: "Unpin", archive: "Archive", restore: "Restore", delete: "Delete", deleteSession: "Delete this session permanently?", providerRequired: "Configure a provider first", standalone: "Standalone", unknown: "Unknown", localUser: "Local User", about: "About", modelAndAgent: "Manage models and agents",
  welcomeEyebrow: "LOCAL-FIRST AGENT CLIENT", welcomeTitle: "Your local agent client", welcomeSubtitle: "Bring your own API key, coordinate agents in parallel, and resume local sessions.", configureProvider: "Configure provider", startUsing: "Start using", keyStoredLocally: "Keys stored locally", multiAgentCollaboration: "Multi-agent collaboration", resumableSessions: "Resumable sessions", newSession: "New session", startConversation: "Start a conversation", openFolder: "Open folder", openWorkspaceHint: "Open a workspace", providerConfigured: "{{count}} provider(s) configured", noProviderSetup: "No provider yet — click to configure", recentSessions: "Recent sessions", setupRequired: "Setup required", providerSetupHint: "Configure at least one API provider before starting a session.", addProvider: "Add provider", version: "Version", platform: "Platform", appearance: "Appearance", appearanceDescription: "Theme mode and accent color", openModelLibrary: "Open model library", permissions: "Permissions", permissionsDescription: "Permission mode, tool whitelist and workspace trust", data: "Data", dataDescription: "Database maintenance, cache and export", dataRetention: "Data retention", dataRetentionDescription: "Clean up old archived sessions", diagnostics: "Diagnostics", diagnosticsDescription: "Export a sanitized diagnostic package", databaseSize: "Database size", sessions: "Sessions", items: "Items", vacuum: "Vacuum", vacuuming: "Vacuuming…", checking: "Checking…", integrityCheck: "Integrity check", databaseHealthy: "Database is healthy", backup: "Backup", backupCreated: "Backup created", days: "days", cleanUp: "Clean up", cleaning: "Cleaning…", sessionsCleaned: "{{count}} session(s) cleaned up.", noWorkspaceOpen: "No workspace open.", trusted: "Trusted", notTrusted: "Not trusted", saveWhitelist: "Save whitelist", loading: "Loading…", unableLoadDirectory: "Unable to load directory", noProblems: "No problems detected.", noOutput: "No output yet.", noEvents: "No events logged.", collapse: "Collapse", expand: "Expand", closePanel: "Close panel", problems: "Problems", output: "Output", eventLog: "Event log", command: "Command", sessionCategory: "Session", agentCategory: "Agent", searchCommands: "Search commands, files, sessions…", noResults: "No results found.", searchFilesPlaceholder: "Search files…", searchContentPlaceholder: "Search in files…", searching: "Searching…", searchHint: "Type a query and press Enter to search.", openWorkspaceToSearch: "Open a workspace to start searching.", content: "Content", noAgent: "No agent", noWorkspaceLabel: "No workspace", transcriptViewMode: "Transcript view mode", permissionMode: "Permission mode", tokenCost: "Token cost", providerCount: "{{count}} providers", agentCount: "{{count}} agents", testConnection: "Test connection", addModel: "Add model", noProvidersConfigured: "No providers configured", providerSetupDescription: "Add a compatible endpoint to get started", newProvider: "New provider", protocol: "Protocol", baseUrl: "Base URL", apiKey: "API key", timeout: "Timeout (ms)", maxRetries: "Max retries", create: "Create", creating: "Creating…", storedInKeychain: "Stored securely and never written to logs", noModelsConfigured: "No models configured", deleteProvider: "Delete provider", deleteModel: "Delete model", testing: "Testing…", success: "Success", failedLower: "Failed", local: "Local", official: "Official", custom: "Custom", installed: "Installed", download: "Download", connect: "Connect", setDefault: "Set default", currentDefault: "Default", remove: "Remove", modelCount: "{{count}} models", modelCatalogDescription: "Choose models and combine agents to collaborate", connectModel: "Connect model",
  terminalExited: "process exited", terminalSpawnFailed: "Failed to start terminal",
};

const simplifiedChinese: Record<string, string> = {
  viewSessionPanel: "查看会话面板",
  language: "语言", chinese: "简体中文", english: "English", models: "模型", skills: "技能", automation: "自动化", integrations: "集成", sourceControl: "源代码管理", agents: "代理", collaboration: "协作", customAgent: "自定义代理", session: "会话", settings: "设置", close: "关闭", minimize: "最小化", maximize: "最大化或还原", send: "发送", stop: "停止", attach: "添加附件", noInstalledModels: "暂无已安装模型", modelActions: "模型操作", closePrompt: "关闭窗口", closeChoice: "点击关闭按钮时，你希望：", trayOption: "最小化到系统托盘", trayOptionHint: "程序继续在后台运行，可随时从托盘重新打开", quitOption: "直接退出", quitOptionHint: "完全退出程序，不保留任何后台进程", dontAskAgain: "不再提醒", confirm: "确定", cancel: "取消", newChat: "新建会话", search: "搜索", searchSessions: "搜索会话…", searchSettings: "搜索设置…", backToApp: "返回应用", languageDescription: "选择界面使用的语言", general: "常规", all: "全部", active: "进行中", archived: "已归档", noMatchingSession: "没有匹配的会话", startSession: "点击“新建会话”开始", modelLibrary: "模型库", searchFiles: "搜索文件", gitStatus: "Git 状态", openWorkspace: "打开工作区", noWorkspace: "尚未打开工作区", files: "文件", editor: "编辑器", terminal: "终端", context: "上下文", sideChat: "侧边会话", browser: "浏览器", diff: "变更", tasks: "任务", subagents: "子代理", theme: "主题", light: "浅色", dark: "深色", system: "跟随系统", menu: "应用菜单", closeMenu: "关闭菜单", mobileMenu: "打开菜单", clearSearch: "清除搜索", collapseSidebar: "折叠侧栏", expandSidebar: "展开侧栏", toggleSidebar: "切换侧栏", toggleInspector: "切换右侧面板", shortcuts: "快捷键", shortcutHint: "快捷键：Ctrl+N 新建会话 · Ctrl+W 关闭 · Ctrl+B 侧栏 · Ctrl+\\ 右侧面板 · Ctrl+` 终端 · Ctrl+O 视图 · Ctrl+, 设置", savedChanges: "已保存当前更改", undoneChange: "已撤销最近一次更改", redoneChange: "已重做最近一次更改", you: "你", noModel: "尚未配置模型", noModels: "尚未配置模型", approvalRequired: "需要审批", retry: "重试", failed: "失败", stopped: "已停止", generating: "生成中…", queued: "排队中", disconnected: "已断开", ready: "就绪", workspace: "工作区", languageChanged: "语言已切换", sidebar: "侧栏", inspectorQuickRail: "右侧面板快捷入口", rename: "重命名", pin: "固定", unpin: "取消固定", archive: "归档", restore: "恢复", delete: "删除", deleteSession: "确定永久删除该会话吗？", providerRequired: "请先配置 Provider", standalone: "独立会话", unknown: "未知", localUser: "本地用户", about: "关于", modelAndAgent: "管理模型与代理",
  welcomeEyebrow: "本地优先 Agent 客户端", welcomeTitle: "属于你的本地 Agent 客户端", welcomeSubtitle: "自带 API Key，多 Agent 并行协作，并可恢复本地会话。", configureProvider: "配置 Provider", startUsing: "开始使用", keyStoredLocally: "Key 本地保存", multiAgentCollaboration: "多 Agent 协作", resumableSessions: "可恢复会话", newSession: "新建会话", startConversation: "开始对话", openFolder: "打开文件夹", openWorkspaceHint: "打开一个工作区", providerConfigured: "已配置 {{count}} 个 Provider", noProviderSetup: "尚未配置 Provider，点击设置", recentSessions: "最近会话", setupRequired: "需要设置", providerSetupHint: "开始会话前，请至少配置一个 API Provider。", addProvider: "添加 Provider", version: "版本", platform: "平台", appearance: "外观", appearanceDescription: "主题模式与强调色", openModelLibrary: "打开模型库", permissions: "权限", permissionsDescription: "权限模式、工具白名单与工作区信任", data: "数据", dataDescription: "数据库维护、缓存与导出", dataRetention: "数据保留", dataRetentionDescription: "清理旧的归档会话", diagnostics: "诊断", diagnosticsDescription: "导出脱敏诊断包", databaseSize: "数据库大小", sessions: "会话", items: "条目", vacuum: "整理", vacuuming: "整理中…", checking: "检查中…", integrityCheck: "完整性检查", backup: "备份", backupCreated: "备份已创建", days: "天", cleanUp: "清理", cleaning: "清理中…", sessionsCleaned: "已清理 {{count}} 个会话。", noWorkspaceOpen: "尚未打开工作区。", trusted: "已信任", notTrusted: "未信任", saveWhitelist: "保存白名单", loading: "加载中…", unableLoadDirectory: "无法加载目录", noProblems: "未检测到问题。", noOutput: "暂无输出。", noEvents: "暂无事件记录。", collapse: "收起", expand: "展开", closePanel: "关闭面板", problems: "问题", output: "输出", eventLog: "事件日志", command: "命令", sessionCategory: "会话", agentCategory: "代理", searchCommands: "搜索命令、文件和会话…", noResults: "未找到结果。", searchFilesPlaceholder: "搜索文件…", searchContentPlaceholder: "在文件中搜索…", searching: "搜索中…", searchHint: "输入查询并按 Enter 搜索。", openWorkspaceToSearch: "打开工作区后开始搜索。", content: "内容", noAgent: "暂无代理", noWorkspaceLabel: "暂无工作区", transcriptViewMode: "转录视图模式", permissionMode: "权限模式", tokenCost: "Token 成本", providerCount: "{{count}} 个 Provider", agentCount: "{{count}} 个代理", testConnection: "测试连接", addModel: "添加模型", noProvidersConfigured: "尚未配置 Provider", providerSetupDescription: "添加兼容的接口后开始使用", newProvider: "新建 Provider", protocol: "协议", baseUrl: "Base URL", apiKey: "API Key", timeout: "超时（毫秒）", maxRetries: "最大重试", create: "创建", creating: "创建中…", storedInKeychain: "安全存储，不写入日志", noModelsConfigured: "尚未配置模型", deleteProvider: "删除 Provider", deleteModel: "删除模型", testing: "测试中…", success: "成功", failedLower: "失败", local: "本地", official: "官方", custom: "自定义", installed: "已安装", download: "下载", connect: "连接", setDefault: "设为默认", currentDefault: "当前默认", remove: "移除", modelCount: "{{count}} 个模型", modelCatalogDescription: "选择模型并组合代理协作完成任务", connectModel: "连接模型",
  terminalExited: "进程已退出", terminalSpawnFailed: "终端启动失败",
};

const localeOverrides: Partial<Record<Locale, Record<string, string>>> = {
  "zh-CN": { resizeBottomDock: "调整底部面板高度", refresh: "刷新", browserPreviewHint: "浏览器工作台已就绪，可在此接入页面与 Agent 控制状态。", browserEmptyHint: "输入网址以打开页面", presetCatalog: "预设模型", cloudCatalog: "云端模型", manageCatalog: "管理", providers: "Providers", team: "Team", addConfig: "添加配置", configuredState: "已配置", availableState: "可用", localRuntimeComingSoon: "本地运行时尚未安装；当前入口仅用于管理模型配置。", configureProviderAction: "配置 Provider", capabilities: "能力", statusLabel: "状态", modelManagementHint: "按协议查看、测试和维护已配置模型。", searchModels: "搜索模型、Provider 或地址", showDisabledModels: "显示已禁用模型", noModelsInProtocol: "此协议暂无匹配模型", addModelToProtocol: "请添加模型或调整搜索条件。", providerManagement: "Provider 管理", providerManagementHint: "Provider 凭据和连接参数仍由 Rust IPC 安全托管。", deleteProviderConfirm: "确定删除 Provider「{{name}}」吗？其模型也会被移除。", deleteModelConfirm: "确定删除模型「{{name}}」吗？", editModel: "编辑模型", enabled: "已启用", keyboardEditHint: "Enter 编辑", pausedStatus: "已暂停", pauseTask: "暂停任务", resumeTask: "恢复任务", takeoverTask: "接管任务" },
  "en-US": { resizeBottomDock: "Resize bottom dock", refresh: "Refresh", browserPreviewHint: "The browser workbench is ready for a page and Agent control state.", browserEmptyHint: "Enter an address to load a page", presetCatalog: "Preset models", cloudCatalog: "Cloud models", manageCatalog: "Manage", providers: "Providers", team: "Team", addConfig: "Add config", agents: "Agents", configuredState: "Configured", availableState: "Available", localRuntimeComingSoon: "The local runtime is not installed; this entry manages model configuration only.", configureProviderAction: "Configure provider", capabilities: "Capabilities", statusLabel: "Status", modelManagementHint: "Browse, test and maintain configured models by protocol.", searchModels: "Search models, providers or URLs", showDisabledModels: "Show disabled models", noModelsInProtocol: "No matching models for this protocol", addModelToProtocol: "Add a model or adjust the search filter.", providerManagement: "Provider management", providerManagementHint: "Provider credentials and connection parameters remain securely owned by Rust IPC.", deleteProviderConfirm: "Delete provider “{{name}}”? Its models will also be removed.", deleteModelConfirm: "Delete model “{{name}}”?", editModel: "Edit model", enabled: "Enabled", keyboardEditHint: "Enter to edit", pausedStatus: "Paused", pauseTask: "Pause task", resumeTask: "Resume task", takeoverTask: "Take over task" },
};
// 其余 9 种语言的全量词典位于 src/locales/<code>.ts，按需动态加载（见 localePackLoaders）。

const menuEnglish: Record<string, string> = {
  file: "File", edit: "Edit", view: "View", help: "Help",
  newWindow: "New Window", menuNewSession: "New Chat", menuOpenFolder: "Open Folder", menuClose: "Close", newSession: "New Chat", openWorkspace: "Open Folder", closeSession: "Close",
  logout: "Log Out", quitApp: "Quit Indus Free", save: "Save", undo: "Undo", redo: "Redo", cut: "Cut", copy: "Copy", paste: "Paste", delete: "Delete", selectAll: "Select All", preferences: "Settings",
  toggleSidebar: "Toggle Sidebar", toggleBottomPanel: "Toggle Bottom Panel", toggleSummary: "Toggle Top Summary", openTerminal: "Open Terminal", toggleFileTree: "Toggle File Tree", toggleReviewPanel: "Toggle Review Panel", browser: "Browser", find: "Find", previousChat: "Previous Chat", nextChat: "Next Chat", back: "Back", forward: "Forward", zoomIn: "Zoom In", zoomOut: "Zoom Out", actualSize: "Actual Size", fullScreen: "Toggle Full Screen",
  documents: "Documentation", shortcuts: "Show Keyboard Shortcuts", newFeatures: "What's New", troubleshooting: "Troubleshooting", systemStatus: "System Status", feedback: "Send Feedback", taskManager: "Task Manager", startTrace: "Start Performance Trace", checkUpdates: "Check for Updates…", aboutCor: "About Indus Free",
  togglePanel: "Toggle panel", commandPalette: "Command palette", menuSearch: "Search", agent: "Agent", chooseModel: "Choose model", manageModels: "Manage models and agents", configuredAgents: "Configured agents", noConfiguredAgents: "No agents configured", scope: "Scope", once: "Once", thisTurn: "This turn", thisSession: "This session", workspacePermanent: "Workspace (permanent)", approve: "Approve", reject: "Reject", removeAttachment: "Remove attachment", noActiveSession: "No active session", noFiles: "No files in context", noSymbols: "No symbols in context", noMentions: "No mentions", attachments: "Attachments", usage: "Usage", inputTokens: "Input tokens", outputTokens: "Output tokens", estimatedCost: "Estimated cost", filesChanged: "Files changed", noChanges: "No changes yet", backgroundTasks: "Background tasks", noActiveTasks: "No active tasks", noSubagents: "No sub-agents spawned", symbols: "Symbols", mentions: "@Mentions", sessionEmptyTitle: "Start your first session", sessionEmptySubtitle: "Choose an agent and model, then enter a task", thinking: "Thinking", thinkingEffort: "Effort", standard: "Standard", sendPlaceholder: "Type a message. Enter to send / Shift+Enter for a new line", compacted: "compacted", truncated: "truncated", hasErrors: "has errors — refresh", completed: "completed", tool: "tool", subagent: "Subagent", code: "Code", copied: "Copied", other: "Other", viewSessionPanel: "View session panel"
};
const menuChinese: Record<string, string> = {
  file: "文件", edit: "编辑", view: "视图", help: "帮助",
  newWindow: "新建窗口", menuNewSession: "新聊天", menuOpenFolder: "打开文件夹", menuClose: "关闭", newSession: "新建聊天", openWorkspace: "打开文件夹", closeSession: "关闭",
  logout: "注销", quitApp: "退出 Indus Free", save: "保存", undo: "撤销", redo: "重做", cut: "剪切", copy: "复制", paste: "粘贴", delete: "删除", selectAll: "全选", preferences: "设置",
  toggleSidebar: "切换侧栏", toggleBottomPanel: "切换底部面板", toggleSummary: "切换顶部摘要", openTerminal: "打开终端", toggleFileTree: "切换文件树", toggleReviewPanel: "切换审阅面板", browser: "浏览器", find: "查找", previousChat: "上一个聊天", nextChat: "下一个聊天", back: "后退", forward: "前进", zoomIn: "放大", zoomOut: "缩小", actualSize: "实际大小", fullScreen: "切换全屏",
  documents: "文档", shortcuts: "显示键盘快捷键", newFeatures: "新功能", troubleshooting: "故障排除", systemStatus: "系统状态", feedback: "发送反馈", taskManager: "任务管理器", startTrace: "开始性能跟踪", checkUpdates: "检查更新…", aboutCor: "关于 Indus Free",
  togglePanel: "切换面板", commandPalette: "命令面板", menuSearch: "搜索", agent: "代理", chooseModel: "选择模型", manageModels: "管理模型与代理", configuredAgents: "已配置代理", noConfiguredAgents: "尚未配置代理", scope: "授权范围", once: "仅本次", thisTurn: "当前轮次", thisSession: "当前会话", workspacePermanent: "工作区（永久）", approve: "批准", reject: "拒绝", removeAttachment: "移除附件", noActiveSession: "没有活动会话", noFiles: "上下文中没有文件", noSymbols: "上下文中没有符号", noMentions: "没有提及内容", attachments: "附件", usage: "用量", inputTokens: "输入 Token", outputTokens: "输出 Token", estimatedCost: "预计费用", filesChanged: "变更文件", noChanges: "暂无变更", backgroundTasks: "后台任务", noActiveTasks: "没有活动任务", noSubagents: "尚未生成子代理", symbols: "符号", mentions: "@提及", sessionEmptyTitle: "开始你的第一个会话", sessionEmptySubtitle: "选择代理与模型，然后输入任务", thinking: "思考", thinkingEffort: "推理能力", standard: "标准", sendPlaceholder: "输入消息，Enter 发送 / Shift+Enter 换行", compacted: "已压缩", truncated: "已截断", hasErrors: "存在错误 — 刷新", completed: "已完成", tool: "工具", subagent: "子代理", code: "代码", copied: "已复制", other: "其他"
};
const extraEnglish: Record<string, string> = {
  daily: "Chat", dev: "Code", agentMode: "Mode", skills: "Skills", pullRequests: "Pull Requests", extensions: "Extensions", projects: "Projects", chats: "Chats", recent: "Recent", noChats: "No chats", newProject: "Add project", organizeSidebar: "Organize sidebar", byProject: "By project", inOneList: "In one list", sortChatsBy: "Sort chats by", recentlyUpdated: "Recently updated", manualSort: "Manual sort", localLabel: "Local", officialLabel: "Official", customLabel: "Custom", more: "More", permissionAsk: "Ask", permissionAutoAccept: "Auto accept", permissionPlan: "Plan", permissionAuto: "Auto", permissionBypass: "Bypass", normalView: "Normal", verboseView: "Verbose", summaryView: "Summary", lowEffort: "Low", mediumEffort: "Medium", highEffort: "High", xhighEffort: "X-High", maxEffort: "Max",
  welcome: "Welcome to Indus Free", welcomeChat: "What are you thinking today?", welcomeCode: "What should we build?", welcomePrompt1: "What should we work on?", welcomePrompt2: "What would you like to create?", welcomePrompt3: "How can I help today?", welcomePrompt4: "Where should we begin?", createTask: "Create task", taskPlaceholder: "Type or create a task", chatTaskPlaceholder: "Ask anything", codeTaskPlaceholder: "Describe a task for your codebase", selectFolderOptional: "Select folder (optional)", selectProject: "Select project", workInProject: "Work in a project or folder", clearFolder: "Clear selected folder", connectPlugins: "Connect plugins", codeTaskTools: "Code task tools", manualMode: "Manual", usageActivity: "Usage activity", overview: "Overview", usageRange: "Usage range", usageSessions: "Sessions", usageMessages: "Messages", totalTokens: "Total tokens", usageActiveDays: "Active days", currentStreak: "Current streak", longestStreak: "Longest streak", peakHour: "Peak hour", favoriteModel: "Favorite model", daySuffix: "d", localUsageNote: "Calculated from local session history.", lastTwelveMonths: "Your work over the last 12 months", usageTasks: " tasks", activeDays: " active days", usageUnavailable: "Usage data is temporarily unavailable.", usageNoModelData: "No recorded model usage in this range.", mondayShort: "Mon", wednesdayShort: "Wed", fridayShort: "Fri", less: "Less", modelsDescription: "Choose models and combine agents to collaborate",
  filesMode: "Files", contentMode: "Content", searchFilesPlaceholder: "Search files…", searchContentPlaceholder: "Search in files…", searching: "Searching…", noResults: "No results found.", searchHint: "Type a query and press Enter to search.", openWorkspaceToSearch: "Open a workspace to start searching.", searchPageDescription: "Search files and content in the current workspace, then jump directly into context.", chooseFolder: "Choose folder", searchOptions: "Search options", resultsLabel: "results", currentFolder: "Current folder", globPattern: "Glob pattern", excludePatterns: "Exclude patterns", regexMode: "Regular expression", caseSensitive: "Case sensitive", searchAction: "Search", searchError: "Search failed.", folder: "Folder", lineLabel: "Line", openInEditor: "Open in editor", preview: "Preview", noPreview: "Preview unavailable", searchPreviewEmpty: "Select a result to preview", searchPreviewHint: "Matching lines and file context will appear here.",
  openWorkspaceToViewGit: "Open a workspace to view Git status.", changes: "Changes", branches: "Branches", history: "History", commitMessage: "Commit message…", commit: "Commit", stagedChanges: "Staged changes", untracked: "Untracked", noBranches: "No branches.", noCommits: "No commits.", noChangesShort: "No changes.",
  loading: "Loading…", unableLoadDirectory: "Unable to load directory", mcpServers: "MCP servers", noMcpServers: "No MCP servers configured. Click + to add one.", addServer: "Add server", serverName: "Server name", commandPlaceholder: "Command (e.g. npx)", argumentsPlaceholder: "Arguments (space-separated)", httpUrl: "HTTP URL", add: "Add", toolCount: "{{count}} tools", start: "Start", stop: "Stop", transportStdio: "stdio", transportHttp: "http",
  themeMode: "Theme mode", accentColor: "Accent color", viewSessionPanel: "View session panel", noFileOpen: "No file open. Use the file tree or Command Palette to open a file.", loadingDiff: "Loading diff…", addFileContext: "Add file context", addFolderContext: "Add folder context", addSymbolContext: "Add symbol context", addGitDiff: "Add git diff", addTerminalOutput: "Add terminal output", searchingShort: "Searching…", dismiss: "Dismiss", resizeInspector: "Resize right panel", resizeSidebar: "Resize sidebar", openCount: "{{count}} open", firstTokenLabel: "First token", totalLabel: "total", contextShort: "ctx", turns: "turns", parallel: "parallel", missingPrefix: "missing", unknownAgent: "Unknown", providerPlaceholder: "OpenAI", apiKeyPlaceholder: "sk-…", modelKeyPlaceholder: "gpt-4o", displayNamePlaceholder: "GPT-4o", agentNamePlaceholder: "Main Coder", systemPromptPlaceholder: "You are a helpful coding assistant…", backupPathPlaceholder: "C:\\backup\\Indus Free.sqlite3", whitelistPlaceholder: "file_read\\nfile_write",
  localCatalog: "Local", officialCatalog: "Official", customCatalog: "Custom", modelCount: "{{count}} models", installedState: "Installed", download: "Download", connect: "Connect", setDefault: "Set default", currentDefault: "Default", remove: "Remove", configureProviderFirst: "Configure a provider first.",
  catalogQwen35: "Local multimodal model for chat, vision input and tool calls.", catalogQwen36: "Stronger reasoning and coding for complex agent workflows.", catalogKimi: "Long-context model for coding agents.", catalogMinimax: "Useful for writing, planning and productivity tasks.", catalogDeepseek: "Large-context expert model for collaborative reasoning.", catalogGpt: "General-purpose agent model with complex tool support.", catalogAnthropic: "Fast, reliable coding and analysis model.", catalogGemini: "Long-context multimodal model for collaboration.",
  providerHint: "OpenAI / Anthropic compatible endpoints. Keys are encrypted and stored on this device.", addProvider: "Add provider", providerSetupDescription: "Add an OpenAI or Anthropic compatible endpoint to get started", newProvider: "New provider", name: "Name", protocol: "Protocol", openAiCompatible: "OpenAI compatible", anthropicCompatible: "Anthropic compatible", baseUrl: "Base URL", apiKey: "API key", storedKeychain: "Encrypted and stored on this device, never written to logs", timeoutMs: "Timeout (ms)", maxRetries: "Max retries", creating: "Creating…", deleteProvider: "Delete provider", testing: "Testing…", addModel: "Add model", adding: "Adding…", modelKey: "Model key", displayName: "Display name", endpoint: "Endpoint", chatCompletions: "Chat Completions", responses: "Responses", messages: "Messages", contextWindow: "Context window", maxOutput: "Max output", noModelsConfigured: "No models configured", configureAgentFirst: "Configure an agent before choosing a default model.", off: "off", disabled: "Disabled", firstToken: "First token", total: "total", tokPerSecond: "tok/s", outputSample: "Output sample", toolReadFile: "Read file contents", toolListDirectory: "List directory contents", toolSearchFiles: "Search files with ripgrep", toolWriteFiles: "Write or modify files", toolPatchFiles: "Apply targeted patches to files", toolShellExec: "Execute shell commands", toolGitStatus: "Read git repository status", toolGitCheckpoint: "Create git checkpoint/commit", toolGitDiff: "Show git diffs",
  newAgent: "New agent", createAgentHint: "Create an agent to customize its role, model and tools", role: "Role", roleOrchestrator: "Orchestrator", roleCoder: "Coder", roleVision: "Vision", roleReviewer: "Reviewer", roleResearcher: "Researcher", rolePlanner: "Planner", roleCustom: "Custom", systemPrompt: "System prompt", profile: "Profile", tools: "Tools", routes: "Routes", maxTurns: "Max turns", maxParallelism: "Max parallelism", tokenBudget: "Token budget (0 = unlimited)", budget: "budget", toolGrantHint: "Grant or revoke tool access. Higher-risk tools require approval before execution.", routeHint: "Delegate capabilities this agent lacks to another agent.", chooseAgent: "Select agent", sourceAgent: "Source agent", autoNoSource: "Auto (no source)", exampleTask: "Example task", routeExamplePlaceholder: "e.g. Analyze this screenshot and fix the bug", containsImageInput: "Contains image input (triggers vision routing)", fail: "Fail", askUser: "Ask user", saveChanges: "Save changes", saving: "Saving…", reset: "Reset", editAgent: "Edit agent", deleteAgent: "Delete agent", orchestrator: "orchestrator", noAgentsConfigured: "No agents configured", noRoutesConfigured: "No routes configured", addRoute: "Add route", capability: "Capability", targetAgent: "Target agent", priority: "Priority", fallback: "Fallback", nextRoute: "Next route", routeSimulator: "Route simulator", routeSimulatorHint: "Test how tasks get routed", inputMessage: "Input message", simulate: "Simulate route", simulating: "Simulating…", required: "Required", decision: "Decision", handleDirectly: "Handle directly", delegate: "Delegate", rulesEvaluated: "Rules evaluated", candidates: "Candidates", missing: "missing", dependsOn: "Depends on", errorLabel: "Error", pendingStatus: "Pending", waitingDeps: "Waiting deps", running: "Running", queued: "Queued", completedStatus: "Completed", failedStatus: "Failed", cancelledStatus: "Cancelled", skippedStatus: "Skipped", unknownLabel: "Unknown", noActiveTasksLabel: "No active tasks", cancelTask: "Cancel task", retryTask: "Retry task",
  uncleanShutdownNotice: "The previous run didn't exit cleanly. Your sessions have been restored.",
};
const extraChinese: Record<string, string> = {
  localLabel: "本地", officialLabel: "官方", customLabel: "自定义", more: "更多", permissionAsk: "询问", permissionAutoAccept: "自动接受", permissionPlan: "计划", permissionAuto: "自动", permissionBypass: "绕过",
  daily: "Chat", dev: "Code", agentMode: "模式", skills: "技能", pullRequests: "拉取请求", extensions: "插件", projects: "项目", chats: "会话", recent: "最近", noChats: "无聊天", newProject: "添加项目", organizeSidebar: "整理侧边栏", byProject: "按项目", inOneList: "在一个列表中", sortChatsBy: "整理会话", recentlyUpdated: "最近更新", manualSort: "手动排序", normalView: "普通", verboseView: "详细", summaryView: "摘要", lowEffort: "低", mediumEffort: "中", highEffort: "高", xhighEffort: "极高", maxEffort: "最高", welcome: "欢迎使用 Indus Free", welcomeChat: "你今天在想些什么？", welcomeCode: "我们该做什么？", welcomePrompt1: "我们该做什么？", welcomePrompt2: "今天想创造些什么？", welcomePrompt3: "我能为你做些什么？", welcomePrompt4: "我们从哪里开始？", createTask: "创建任务", taskPlaceholder: "输入或创建任务", chatTaskPlaceholder: "问点什么", codeTaskPlaceholder: "描述你的代码任务", selectFolderOptional: "选择文件夹（可选）", selectProject: "选择项目", workInProject: "在项目或文件夹中工作", clearFolder: "清除已选文件夹", connectPlugins: "连接插件", codeTaskTools: "代码任务工具", manualMode: "手动", usageActivity: "使用量", overview: "概览", usageRange: "使用范围", usageSessions: "会话", usageMessages: "消息", totalTokens: "总 Token", usageActiveDays: "活跃日", currentStreak: "当前连续", longestStreak: "最长连续", peakHour: "高峰时段", favoriteModel: "常用模型", daySuffix: "天", localUsageNote: "依据本地会话记录计算。", lastTwelveMonths: "过去 12 个月的任务活动", usageTasks: " 个任务", activeDays: " 个活跃日", usageUnavailable: "暂时无法读取使用量数据。", usageNoModelData: "当前范围没有模型用量记录。", mondayShort: "周一", wednesdayShort: "周三", fridayShort: "周五", less: "较少", modelsDescription: "选择模型，组合多个代理协作完成任务",
  filesMode: "文件", contentMode: "内容", searchFilesPlaceholder: "搜索文件…", searchContentPlaceholder: "在文件中搜索…", searching: "搜索中…", noResults: "未找到结果。", searchHint: "输入查询并按 Enter 搜索。", openWorkspaceToSearch: "打开工作区后开始搜索。", searchPageDescription: "在当前工作区搜索文件与内容，并直接跳转到匹配上下文。", chooseFolder: "选择文件夹", searchOptions: "搜索选项", resultsLabel: "条结果", currentFolder: "当前文件夹", globPattern: "Glob 匹配", excludePatterns: "排除目录", regexMode: "正则表达式", caseSensitive: "区分大小写", searchAction: "搜索", searchError: "搜索失败。", folder: "文件夹", lineLabel: "第", openInEditor: "在编辑器中打开", preview: "预览", noPreview: "无法预览", searchPreviewEmpty: "选择结果以查看预览", searchPreviewHint: "匹配行与文件上下文会显示在这里。", openWorkspaceToViewGit: "打开工作区后查看 Git 状态。", changes: "变更", branches: "分支", history: "历史", commitMessage: "提交信息…", commit: "提交", stagedChanges: "已暂存", untracked: "未跟踪", noBranches: "暂无分支。", noCommits: "暂无提交。", noChangesShort: "暂无变更。",
  loading: "加载中…", unableLoadDirectory: "无法加载目录", mcpServers: "MCP 服务器", noMcpServers: "尚未配置 MCP 服务器，点击 + 添加。", addServer: "添加服务器", serverName: "服务器名称", commandPlaceholder: "命令（例如 npx）", argumentsPlaceholder: "参数（空格分隔）", httpUrl: "HTTP 地址", add: "添加", toolCount: "{{count}} 个工具", start: "启动", stop: "停止", transportStdio: "stdio", transportHttp: "http", themeMode: "主题模式", accentColor: "强调色", viewSessionPanel: "查看会话面板", noFileOpen: "暂无打开的文件。请从文件树或命令面板打开文件。", loadingDiff: "正在加载变更…", addFileContext: "添加文件上下文", addFolderContext: "添加文件夹上下文", addSymbolContext: "添加符号上下文", addGitDiff: "添加 Git 变更", addTerminalOutput: "添加终端输出", searchingShort: "搜索中…", dismiss: "关闭提示", resizeInspector: "调整右侧面板宽度", resizeSidebar: "调整侧栏宽度", openCount: "已打开 {{count}} 项", firstTokenLabel: "首 Token", totalLabel: "总计", contextShort: "上下文", turns: "轮次", parallel: "并行", missingPrefix: "缺少", unknownAgent: "未知", providerPlaceholder: "OpenAI", apiKeyPlaceholder: "sk-…", modelKeyPlaceholder: "gpt-4o", displayNamePlaceholder: "GPT-4o", agentNamePlaceholder: "主编码代理", systemPromptPlaceholder: "你是一个有帮助的编码助手…", backupPathPlaceholder: "C:\\backup\\Indus Free.sqlite3", whitelistPlaceholder: "file_read\\nfile_write",
  localCatalog: "本地", officialCatalog: "官方", customCatalog: "自定义", modelCount: "{{count}} 个模型", installedState: "已安装", download: "下载", connect: "连接", setDefault: "设为默认", currentDefault: "当前默认", remove: "移除", configureProviderFirst: "请先配置 Provider。", catalogQwen35: "本地多模态模型，适合通用对话、视觉输入与工具调用。", catalogQwen36: "更强的推理与代码能力，适合复杂代理工作流。", catalogKimi: "面向代码代理的长上下文模型。", catalogMinimax: "适合写作、规划与生产力任务。", catalogDeepseek: "大上下文专家模型，可作为协作代理的推理核心。", catalogGpt: "通用高质量代理模型，支持复杂工具链。", catalogAnthropic: "快速、稳健的代码与分析模型。", catalogGemini: "长上下文与多模态协作模型。",
  providerHint: "兼容 OpenAI / Anthropic 的接口，密钥加密保存在本机。", addProvider: "添加 Provider", providerSetupDescription: "添加兼容接口后开始使用", newProvider: "新建 Provider", name: "名称", protocol: "协议", openAiCompatible: "OpenAI 兼容", anthropicCompatible: "Anthropic 兼容", baseUrl: "Base URL", apiKey: "API Key", storedKeychain: "加密保存在本机，不写入日志", timeoutMs: "超时（毫秒）", maxRetries: "最大重试", creating: "创建中…", deleteProvider: "删除 Provider", testing: "测试中…", addModel: "添加模型", adding: "添加中…", modelKey: "模型标识", displayName: "显示名称", endpoint: "端点", chatCompletions: "Chat Completions", responses: "Responses", messages: "Messages", contextWindow: "上下文窗口", maxOutput: "最大输出", noModelsConfigured: "尚未配置模型", configureAgentFirst: "请先配置代理，再选择默认模型。", off: "关闭", disabled: "已禁用", firstToken: "首 Token", total: "总计", tokPerSecond: "Token/秒", outputSample: "输出样例", toolReadFile: "读取文件内容", toolListDirectory: "列出目录内容", toolSearchFiles: "使用 ripgrep 搜索文件", toolWriteFiles: "写入或修改文件", toolPatchFiles: "对文件应用定向补丁", toolShellExec: "执行 Shell 命令", toolGitStatus: "读取 Git 仓库状态", toolGitCheckpoint: "创建 Git 检查点/提交", toolGitDiff: "显示 Git 变更",
  newAgent: "新建代理", createAgentHint: "创建代理并自定义角色、模型与工具", role: "角色", roleOrchestrator: "编排器", roleCoder: "编码", roleVision: "视觉", roleReviewer: "审查", roleResearcher: "研究", rolePlanner: "规划", roleCustom: "自定义", systemPrompt: "系统提示词", profile: "档案", tools: "工具", routes: "路由", maxTurns: "最大轮次", maxParallelism: "最大并行数", tokenBudget: "Token 预算（0 = 不限）", budget: "预算", toolGrantHint: "授予或撤销工具权限，高风险工具执行前需要审批。", routeHint: "将代理缺少的能力委派给其他代理。", chooseAgent: "选择代理", sourceAgent: "源代理", autoNoSource: "自动（无源代理）", exampleTask: "示例任务", routeExamplePlaceholder: "例如：分析截图并修复问题", containsImageInput: "包含图片输入（触发视觉路由）", fail: "失败", askUser: "询问用户", saveChanges: "保存更改", saving: "保存中…", reset: "重置", editAgent: "编辑代理", deleteAgent: "删除代理", orchestrator: "编排器", noAgentsConfigured: "尚未配置代理", noRoutesConfigured: "尚未配置路由", addRoute: "添加路由", capability: "能力", targetAgent: "目标代理", priority: "优先级", fallback: "回退策略", nextRoute: "下一路由", routeSimulator: "路由模拟器", routeSimulatorHint: "测试任务如何分发", inputMessage: "输入消息", simulate: "模拟路由", simulating: "模拟中…", required: "所需能力", decision: "决策", handleDirectly: "直接处理", delegate: "委派", rulesEvaluated: "已评估规则", candidates: "候选代理", missing: "缺少", dependsOn: "依赖", errorLabel: "错误", pendingStatus: "待处理", waitingDeps: "等待依赖", running: "运行中", queued: "排队中", completedStatus: "已完成", failedStatus: "失败", cancelledStatus: "已取消", skippedStatus: "已跳过", unknownLabel: "未知", noActiveTasksLabel: "没有活动任务", cancelTask: "取消任务", retryTask: "重试任务",
  uncleanShutdownNotice: "上次运行未正常退出，会话已恢复",
};
const gateEnglish: Record<string, string> = {
  loginSettings: "Login settings", account: "Account", accountPlaceholder: "Username/Email/Phone", password: "Password", passwordPlaceholder: "Enter password", signIn: "Sign in", unlockCor: "Unlock Indus Free", keepSignedIn: "Keep me signed in", autoSignIn: "Auto sign-in", forgotPin: "Forgot PIN", createAccount: "Create account", continueGuest: "Continue as guest", enterAccount: "Enter your account", pinLength: "PIN must be 4-8 digits", setupFailed: "Setup failed, try again", incorrectAccount: "Incorrect account", enterPin: "Enter a 4-8 digit PIN", lockout: "{{count}} failed attempts. Locked for {{seconds}}s", incorrectPin: "Incorrect PIN. {{count}} attempts left", unlockFailed: "Unlock failed, try again", locked: "Locked. Try again in {{seconds}}s", skipPinNextLaunch: "Skip PIN on next launch", forgotPinInfo: "Forgot PIN information", pinCannotRecover: "PIN cannot be recovered", pinSecurityNote: "The PIN is stored locally as a secure hash and cannot be recovered. Your chats and settings are protected; reset app data from Settings after entering the app.", finishPinSetup: "Finish PIN setup to continue", gotIt: "Got it",
};
const gateChinese: Record<string, string> = {
  loginSettings: "登录设置", account: "账号", accountPlaceholder: "用户名/邮箱/手机号", password: "密码", passwordPlaceholder: "输入密码", signIn: "登录", unlockCor: "解锁 Indus Free", keepSignedIn: "保持登录", autoSignIn: "自动登录", forgotPin: "找回密码", createAccount: "注册账号", continueGuest: "以游客模式继续", enterAccount: "请输入账号", pinLength: "PIN 需为 4-8 位数字", setupFailed: "设置失败，请重试", incorrectAccount: "账号不正确", enterPin: "请输入 4-8 位 PIN", lockout: "连续失败 {{count}} 次，已锁定 {{seconds}} 秒", incorrectPin: "PIN 不正确，剩余 {{count}} 次尝试", unlockFailed: "解锁失败，请重试", locked: "已锁定，{{seconds}} 秒后可重试", skipPinNextLaunch: "勾选后，下次启动无需输入 PIN 直接进入", forgotPinInfo: "忘记 PIN 说明", pinCannotRecover: "无法找回 PIN", pinSecurityNote: "PIN 仅以加密哈希形式保存在本机，Indus Free 无法代为找回或重置。你的聊天、会话与配置数据受 PIN 保护；如需重置，请在进入应用后在设置中清除应用数据。", finishPinSetup: "请完成 PIN 设置后再继续", gotIt: "知道了",
};
const featureEnglish: Record<string, string> = {
  searchPageDescription: "Search files and content in the current workspace, then jump directly into context.", chooseFolder: "Choose folder", searchOptions: "Search options", resultsLabel: "results", currentFolder: "Current folder", globPattern: "Glob pattern", excludePatterns: "Exclude patterns", regexMode: "Regular expression", caseSensitive: "Case sensitive", searchAction: "Search", searchError: "Search failed.", folder: "Folder", lineLabel: "Line", openInEditor: "Open in editor", preview: "Preview", noPreview: "Preview unavailable", searchPreviewEmpty: "Select a result to preview", searchPreviewHint: "Matching lines and file context will appear here.",
  sourceControlDescription: "Local changes, staging and commits", gitUnavailable: "Git is unavailable", workingTreeClean: "The working tree is clean.", stage: "Stage", unstage: "Unstage", discard: "Discard", diffEmptyDescription: "Select a changed file to inspect its diff.",
  integrationsDescription: "MCP servers and workspace services", integrationsReady: "Workspace is ready for integrations", integrationsHealthDescription: "External services stay local and require explicit configuration.", mcpServersDescription: "Servers are stored locally and start on demand.", details: "Details", automationDescription: "Workflow automation.", newWorkflow: "New workflow", noWorkflows: "No workflows yet", workflows: "Workflows", filterWorkflows: "Filter workflows", steps: "steps", startFromTemplate: "Start from a template", browseWorkflowTemplates: "Browse proven workflows", edit: "Edit", cancelRun: "Cancel run", runWorkflow: "Run workflow", statusLabel: "Status", needsAttention: "Needs attention", owner: "Owner", lastUpdated: "Last updated", timeline: "Timeline", timelineDescription: "The current run stays inspectable from start to finish.", runs: "Runs", runsDescription: "Keep the latest run outcomes available after leaving the workflow.", noRuns: "No runs yet. Run this workflow to create a history.", pendingApprovals: "Pending approvals", approvalDescription: "Approval is explicit and can be handled without leaving the workflow.", reviewGeneratedSummary: "Review generated release summary", approvalSummary: "Indus Free found changed files and potential breaking changes.", openSummary: "Open summary",
};
const featureChinese: Record<string, string> = {
  searchPageDescription: "在当前工作区搜索文件与内容，并直接跳转到匹配上下文。", chooseFolder: "选择文件夹", searchOptions: "搜索选项", resultsLabel: "条结果", currentFolder: "当前文件夹", globPattern: "Glob 匹配", excludePatterns: "排除目录", regexMode: "正则表达式", caseSensitive: "区分大小写", searchAction: "搜索", searchError: "搜索失败。", folder: "文件夹", lineLabel: "第", openInEditor: "在编辑器中打开", preview: "预览", noPreview: "无法预览", searchPreviewEmpty: "选择结果以查看预览", searchPreviewHint: "匹配行与文件上下文会显示在这里。",
  sourceControlDescription: "本地变更、暂存与提交", gitUnavailable: "Git 不可用", workingTreeClean: "工作区干净。", stage: "暂存", unstage: "取消暂存", discard: "丢弃", diffEmptyDescription: "选择变更文件以查看差异。",
  integrationsDescription: "MCP 服务器与工作区服务", integrationsReady: "工作区已准备好接入集成", integrationsHealthDescription: "外部服务保存在本地，需明确配置。", mcpServersDescription: "服务器配置保存在本地，需手动启动。", details: "详情", automationDescription: "工作流自动化。", newWorkflow: "新建工作流", noWorkflows: "暂无工作流", workflows: "工作流", filterWorkflows: "筛选工作流", steps: "步骤", startFromTemplate: "从模板开始", browseWorkflowTemplates: "浏览成熟工作流", edit: "编辑", cancelRun: "取消运行", runWorkflow: "运行工作流", statusLabel: "状态", needsAttention: "需要关注", owner: "所有者", lastUpdated: "最近更新", timeline: "时间线", timelineDescription: "整个运行过程都可以检查。", runs: "运行记录", runsDescription: "离开工作流后仍保留最近的运行结果。", noRuns: "暂无运行记录。运行一次工作流后会在这里显示。", pendingApprovals: "待审批", approvalDescription: "审批明确可见，无需离开工作流即可处理。", reviewGeneratedSummary: "审核生成的发布摘要", approvalSummary: "Indus Free 发现变更文件和潜在破坏性变更。", openSummary: "打开摘要",
};
Object.assign(featureEnglish, {
  workflowsEyebrow: "WORKFLOWS",
  workflowEyebrow: "WORKFLOW",
  workspaceSnapshot: "Workspace snapshot",
  filesAndBranchCaptured: "Files and branch state captured",
  runValidationChecks: "Run validation checks",
  checksCompleted: "checks completed",
  reviewReleaseSummary: "Review the generated release summary",
  publishSummary: "Publish summary",
  waitingForApproval: "Waiting for approval",
  runStarted: "Run started",
  localWorkflowActive: "Local workflow is active",
  runCompletedLocally: "Run completed locally",
  runCancelled: "Run cancelled",
  cancelledByUser: "Cancelled by user",
  approvedByUser: "Approved by user",
});
Object.assign(featureChinese, {
  workflowsEyebrow: "工作流",
  workflowEyebrow: "工作流",
  workspaceSnapshot: "工作区快照",
  filesAndBranchCaptured: "已记录文件与分支状态",
  runValidationChecks: "执行校验检查",
  checksCompleted: "项检查已完成",
  reviewReleaseSummary: "查看生成的发布摘要",
  publishSummary: "发布摘要",
  waitingForApproval: "等待审批",
  runStarted: "运行已开始",
  localWorkflowActive: "本地工作流正在运行",
  runCompletedLocally: "已在本地完成运行",
  runCancelled: "运行已取消",
  cancelledByUser: "已由用户取消",
  approvedByUser: "已由用户批准",
});
Object.assign(featureEnglish, {
  clearFilters: "Clear filters",
  logs: "Logs",
  environmentVariables: "environment variables",
  noToolsDiscovered: "No tools discovered",
  noLogs: "No logs yet",
  chooseTransport: "Choose transport",
  connectionDetails: "Connection details",
  serverBasics: "Server basics",
  configuration: "Configuration",
  next: "Next",
  arguments: "Arguments",
  serverNameRequired: "Enter a server name.",
  commandRequired: "Enter a command for the stdio server.",
  invalidHttpUrl: "Enter a valid HTTP URL.",
  httpConfigValid: "HTTP configuration looks valid.",
  connectionTestPassed: "Connection test passed.",
  invalidMcpConfig: "The MCP configuration is invalid.",
  serverStarted: "Server started",
  serverStopped: "Server stopped",
  stdioDescription: "Run a local command over stdio.",
  httpDescription: "Connect to a remote MCP endpoint.",
  eventDetails: "Event details",
  eventRecordedAt: "Recorded at",
  confirmDeleteWorkflow: "Delete this workflow?",
  workflowEditor: "Workflow editor",
  editWorkflow: "Edit workflow",
  newWorkflowLabel: "New workflow",
  name: "Name",
  workflowNamePlaceholder: "e.g. Release readiness",
  description: "Description",
  workflowDescriptionPlaceholder: "What should this workflow do?",
  saveWorkflow: "Save workflow",
  eventDone: "Done",
  eventActive: "Active",
  eventWaiting: "Waiting",
  eventPending: "Pending",
  releaseReadiness: "Release readiness",
  releaseReadinessDescription: "Review changes, run checks and draft a release summary.",
  designReview: "Design review",
  designReviewDescription: "Inspect UI work against product requirements and accessibility rules.",
  dependencyAudit: "Dependency audit",
  dependencyAuditDescription: "Scan the workspace and propose safe dependency updates.",
  updated2MinAgo: "2 min ago",
  updatedYesterday: "Yesterday",
  updated3DaysAgo: "3 days ago",
  teamLabel: "Team",
  previewHardwareHint: "Hardware detection is available in the Tauri desktop runtime.",
  capabilityCode: "Code",
  capabilityTools: "Tools",
  capabilityReasoning: "Reasoning",
  capabilityText: "Text",
  capabilityFast: "Fast",
  capabilityVision: "Vision",
});
Object.assign(featureChinese, {
  clearFilters: "清除筛选",
  logs: "日志",
  environmentVariables: "个环境变量",
  noToolsDiscovered: "尚未发现工具",
  noLogs: "暂无日志",
  chooseTransport: "选择传输方式",
  connectionDetails: "连接详情",
  serverBasics: "服务器基础信息",
  configuration: "配置",
  next: "下一步",
  arguments: "参数",
  serverNameRequired: "请输入服务器名称。",
  commandRequired: "请输入 stdio 服务器的命令。",
  invalidHttpUrl: "请输入有效的 HTTP URL。",
  httpConfigValid: "HTTP 配置有效。",
  connectionTestPassed: "连接测试通过。",
  invalidMcpConfig: "MCP 配置无效。",
  serverStarted: "服务器已启动",
  serverStopped: "服务器已停止",
  stdioDescription: "通过 stdio 运行本地命令。",
  httpDescription: "连接远程 MCP 端点。",
  eventDetails: "事件详情",
  eventRecordedAt: "记录于",
  confirmDeleteWorkflow: "确定删除这个工作流吗？",
  workflowEditor: "工作流编辑器",
  editWorkflow: "编辑工作流",
  newWorkflowLabel: "新建工作流",
  name: "名称",
  workflowNamePlaceholder: "例如：发布准备检查",
  description: "描述",
  workflowDescriptionPlaceholder: "这个工作流要完成什么？",
  saveWorkflow: "保存工作流",
  eventDone: "已完成",
  eventActive: "进行中",
  eventWaiting: "等待中",
  eventPending: "待处理",
  releaseReadiness: "发布准备",
  releaseReadinessDescription: "检查变更、运行校验并起草发布摘要。",
  designReview: "设计评审",
  designReviewDescription: "根据产品要求和无障碍规则检查界面工作。",
  dependencyAudit: "依赖审计",
  dependencyAuditDescription: "扫描工作区并提出安全的依赖更新建议。",
  updated2MinAgo: "2 分钟前",
  updatedYesterday: "昨天",
  updated3DaysAgo: "3 天前",
  teamLabel: "团队",
  previewHardwareHint: "硬件检测功能可在 Tauri 桌面运行时中使用。",
  capabilityCode: "代码",
  capabilityTools: "工具",
  capabilityReasoning: "推理",
  capabilityText: "文本",
  capabilityFast: "快速",
  capabilityVision: "视觉",
});
Object.assign(featureEnglish, {
  providersAndKeys: "Providers & keys",
  searchLocalModels: "Search local models…",
  searchCloudModels: "Search cloud models…",
  unableBrowseHub: "Unable to browse Hugging Face",
  hubNetworkRetry: "Check the network connection and try the search again.",
  noRepositoriesFound: "No repositories found",
  broaderModelSearch: "Try a broader model name or search for a family such as Qwen, Llama or Phi.",
  gated: "Gated",
  public: "Public",
  downloads: "downloads",
  likes: "likes",
  ggufFiles: "GGUF",
  inspect: "Inspect",
  moveModelStorage: "Move the local model storage to this directory? The current model files will be removed only after a successful copy.",
});
Object.assign(featureChinese, {
  providersAndKeys: "Provider 与密钥",
  searchLocalModels: "搜索本地模型…",
  searchCloudModels: "搜索云端模型…",
  unableBrowseHub: "无法浏览 Hugging Face",
  hubNetworkRetry: "请检查网络连接后重试搜索。",
  noRepositoriesFound: "未找到仓库",
  broaderModelSearch: "尝试更宽泛的模型名称，或搜索 Qwen、Llama、Phi 等系列。",
  gated: "受限",
  public: "公开",
  downloads: "次下载",
  likes: "个赞",
  ggufFiles: "个 GGUF",
  inspect: "查看",
  moveModelStorage: "要将本地模型存储移动到此目录吗？只有成功复制后才会删除当前模型文件。",
});
Object.assign(featureEnglish, { editorEmptyTitle: "No file open", editorEmptyDescription: "Open a workspace or choose a file to start editing with full context.", newFile: "New file", breadcrumb: "Editor breadcrumb", saveFile: "Save file", unsaved: "Unsaved" });
Object.assign(featureEnglish, { confirmGitAction: "Confirm this Git file operation?" });
Object.assign(featureEnglish, { mcpEmptyDescription: "Add a server, import a local configuration, or start from a safe example.", useExample: "Use example", importConfig: "Import config", confirmDeleteServer: "Remove this server?" });
Object.assign(featureChinese, { editorEmptyTitle: "暂无打开的文件", editorEmptyDescription: "打开工作区或选择文件，以完整上下文开始编辑。", newFile: "新建文件", breadcrumb: "编辑器路径", saveFile: "保存文件", unsaved: "未保存", confirmGitAction: "确认执行这项 Git 文件操作吗？", mcpEmptyDescription: "添加服务器、导入本地配置，或从安全示例开始。", useExample: "使用示例", importConfig: "导入配置", confirmDeleteServer: "移除这个服务器吗？" });
Object.assign(featureEnglish, {
  settingsSectionPrivacy: "Privacy & data",
  settingsPrivacyDescription: "Workspace trust, tool whitelist and local data",
  settingsSectionUsage: "Usage",
  settingsUsageDescription: "Token usage on this device",
  settingsDesktopDescription: "Tray, close behavior and workspace",
  workspaceTrust: "Workspace trust",
  toolWhitelist: "Tool whitelist",
  toolWhitelistDescription: "One tool name per line",
  dataRetentionRowDescription: "Removes archived sessions older than the limit",
  diagnosticsRowDescription: "Copies a sanitized report to the clipboard",
  noUsageYet: "No usage in this range.",
  usageCalls: "calls",
  systemTray: "System tray",
  systemTrayDescription: "Keeps Indus Free running in the tray on close",
  systemTrayUnavailable: "Tray unavailable; closing quits the app",
  closeBehavior: "When closing the window",
  closeBehaviorDescription: "Default action for the window close button",
  askEveryTime: "Ask every time",
  desktopOnlyHint: "Available in the desktop app.",
  deleteAgentConfirm: "Delete agent “{{name}}”?",
});
Object.assign(featureChinese, {
  settingsSectionPrivacy: "隐私与数据",
  settingsPrivacyDescription: "工作区信任、工具白名单与本地数据",
  settingsSectionUsage: "用量",
  settingsUsageDescription: "本机 Token 用量",
  settingsDesktopDescription: "托盘、关闭行为与工作区",
  workspaceTrust: "工作区信任",
  toolWhitelist: "工具白名单",
  toolWhitelistDescription: "每行一个工具名",
  dataRetentionRowDescription: "清理超过期限的归档会话",
  diagnosticsRowDescription: "复制脱敏诊断报告到剪贴板",
  noUsageYet: "当前范围暂无用量。",
  usageCalls: "次调用",
  systemTray: "系统托盘",
  systemTrayDescription: "关闭窗口时保留在系统托盘运行",
  systemTrayUnavailable: "托盘不可用，关闭窗口将直接退出",
  closeBehavior: "关闭窗口时",
  closeBehaviorDescription: "点击关闭按钮后执行的默认动作",
  askEveryTime: "每次询问",
  desktopOnlyHint: "桌面应用中可用。",
  deleteAgentConfirm: "确定删除代理「{{name}}」吗？",
});
Object.assign(featureEnglish, {
  backToWorkspace: "Back to workspace", settingsPreferences: "Indus Free preferences", searchSettings: "Search settings…", allChangesSaved: "All changes saved", noMatchingSettings: "No matching settings", desktopApp: "Desktop app", customize: "Customize", settingsSectionGeneral: "General", settingsSectionProviders: "Providers & keys", settingsSectionAgents: "Agents", settingsSectionWorkspace: "Workspace", settingsSectionLogs: "Logs",
  settingsGeneralDescription: "Appearance and language", settingsProvidersDescription: "Cloud connections and API credentials", settingsAgentsDescription: "Agent profiles and availability", settingsWorkspaceDescription: "Default folder and file behavior", settingsLogsDescription: "Diagnostics for models and integrations", themeDescription: "Choose how Indus Free follows your device.",
  behavior: "Behavior", behaviorDescription: "Defaults for new sessions and task execution.", openLastWorkspace: "Open last workspace on launch", openLastWorkspaceDescription: "Restore the workspace you were using before closing.", confirmDestructive: "Ask before destructive actions", confirmDestructiveDescription: "Require confirmation before delete or discard.",
  cloudProviders: "Cloud providers", cloudProvidersDescription: "Keys stay local and are never shown in full.", noProvidersConnected: "No providers connected", connectProviderDescription: "Connect OpenAI, Anthropic or a compatible endpoint to use cloud models.", security: "Security", securityDescription: "Control how credentials are stored.", maskApiKeys: "Mask API keys in the interface", maskApiKeysDescription: "Only the last four characters remain visible.",
  agentProfiles: "Agent profiles", agentProfilesDescription: "Profiles define the model, tools and behavior used by workflows.", defaultCodingAgent: "Default coding agent", defaultCodingAgentDescription: "Uses the selected local model and workspace tools", createAgentProfile: "Create an agent profile", createAgentProfileDescription: "Start from a safe, read-only default",
  activeWorkspace: "Active workspace", activeWorkspaceDescription: "The workspace is used by Search, Editor and local model tools.", gitRepository: "Git repository · 4 changed files", change: "Change", editorDefaults: "Editor defaults", autoSave: "Auto-save files", autoSaveDescription: "Save changes after a short idle period.", confirmCloseDirty: "Confirm when closing dirty files", confirmCloseDirtyDescription: "Keep unsaved edits visible before closing a tab.",
  recentEventNeedsAttention: "1 recent event needs attention", browserToolsNotConfigured: "Browser Tools has not been configured yet", runtimeCheckCompleted: "Runtime check completed", runtimeCheckSummary: "llama.cpp v1.1.0 · CUDA available", openLog: "Open log", todayAt: "Today 09:42", settingsHelp: "Open settings help"
});
Object.assign(featureChinese, {
  backToWorkspace: "返回工作区", settingsPreferences: "Indus Free 偏好设置", searchSettings: "搜索设置…", allChangesSaved: "所有更改已保存", noMatchingSettings: "没有匹配的设置", desktopApp: "桌面应用", customize: "自定义", settingsSectionGeneral: "通用", settingsSectionProviders: "Provider 与密钥", settingsSectionAgents: "代理", settingsSectionWorkspace: "工作区", settingsSectionLogs: "日志",
  settingsGeneralDescription: "外观与语言", settingsProvidersDescription: "云端连接与 API 凭据", settingsAgentsDescription: "代理档案与启停", settingsWorkspaceDescription: "默认文件夹与文件行为", settingsLogsDescription: "模型与集成的诊断信息", themeDescription: "选择 Indus Free 如何跟随你的设备。",
  behavior: "行为", behaviorDescription: "新会话与任务执行的默认行为。", openLastWorkspace: "启动时打开上次工作区", openLastWorkspaceDescription: "恢复关闭应用前使用的工作区。", confirmDestructive: "危险操作前询问", confirmDestructiveDescription: "删除或丢弃前要求确认。",
  cloudProviders: "云端 Provider", cloudProvidersDescription: "Key 保存在本地，界面不会显示完整内容。", noProvidersConnected: "尚未连接 Provider", connectProviderDescription: "连接 OpenAI、Anthropic 或兼容接口后即可使用云端模型。", security: "安全", securityDescription: "控制凭据的保存方式。", maskApiKeys: "在界面中隐藏 API Key", maskApiKeysDescription: "仅显示末尾四位字符。",
  agentProfiles: "代理档案", agentProfilesDescription: "档案定义工作流使用的模型、工具与行为。", defaultCodingAgent: "默认编码代理", defaultCodingAgentDescription: "使用选定的本地模型与工作区工具", createAgentProfile: "创建代理档案", createAgentProfileDescription: "从安全的只读默认配置开始",
  activeWorkspace: "当前工作区", activeWorkspaceDescription: "工作区供搜索、编辑器和本地模型工具使用。", gitRepository: "Git 仓库 · 4 个变更文件", change: "更改", editorDefaults: "编辑器默认设置", autoSave: "自动保存文件", autoSaveDescription: "空闲片刻后保存更改。", confirmCloseDirty: "关闭未保存文件时确认", confirmCloseDirtyDescription: "关闭标签页前保留未保存的编辑内容。",
  recentEventNeedsAttention: "有 1 条最近事件需要处理", browserToolsNotConfigured: "Browser Tools 尚未配置", runtimeCheckCompleted: "运行时检查已完成", runtimeCheckSummary: "llama.cpp v1.1.0 · CUDA 可用", openLog: "打开日志", todayAt: "今天 09:42", settingsHelp: "打开设置帮助"
});
// 设置页「配置文件」分区（config.json，docs/用户配置文件.md）；仅维护 en/zh，其余语言回退英文
Object.assign(featureEnglish, {
  configFile: "Config file", configFileDescription: "config.json stores data locations and session defaults; edit it directly or from here.", openConfigFile: "Open config file", openConfigFolder: "Open containing folder",
  storageDataRoot: "Data root directory", storageArtifactsDir: "Artifacts directory", storageModelsDir: "Local models directory", chooseDirectory: "Choose directory", resetToDefault: "Reset to default", restartToApply: "Takes effect after restart",
  workspaceFallbackLabel: "Assign folderless chats to Home", workspaceFallbackHint: "On: chats without a folder join the Home workspace; off: they stay standalone. Applies immediately.", defaultPermissionMode: "Default permission mode", nextLaunchApply: "Takes effect on next launch",
});
Object.assign(featureChinese, {
  configFile: "配置文件", configFileDescription: "config.json 保存数据存储位置与会话默认值，可直接手动编辑，也可在此调整。", openConfigFile: "打开配置文件", openConfigFolder: "打开所在文件夹",
  storageDataRoot: "数据根目录", storageArtifactsDir: "产物目录", storageModelsDir: "本地模型目录", chooseDirectory: "选择目录", resetToDefault: "恢复默认", restartToApply: "重启后生效",
  workspaceFallbackLabel: "未选文件夹的会话归入 Home", workspaceFallbackHint: "开启后未选择文件夹的新会话归入 Home 工作区；关闭则保留为独立会话。即时生效。", defaultPermissionMode: "默认权限模式", nextLaunchApply: "下次启动生效",
});
Object.assign(featureEnglish, { workspaceTools: "WORKSPACE TOOLS", allAudiences: "All audiences", engineering: "Engineering", design: "Design", product: "Product", skillsDescription: "Workspace skills.", marketplace: "Marketplace", searchSkills: "Search skills…", results: "results", installs: "installs", uploaded: "Uploaded", enabled: "Enabled", disabled: "Disabled", installing: "Installing", updating: "Updating", installSkill: "Install skill", updateSkill: "Update skill", enableSkill: "Enable skill", disableSkill: "Disable skill", uninstall: "Uninstall", confirmUninstall: "Remove this skill and its local files?", uploadSkill: "Upload skill", editSkill: "Edit skill", openDetails: "Open details", noSkillsMatch: "No skills match this filter", skillFilterHint: "Try a broader search or switch back to Marketplace.", source: "Source", userUpload: "User upload", requiredTools: "Required tools", installedVersion: "installed", skillPermissionHint: "Review permissions before enabling a skill. User-uploaded skills are validated before import.", skillFileRequired: "Select a file named SKILL.md.", skillParserError: "Parser error: SKILL.md must contain a markdown heading and content.", skillPermissionRisk: "This skill contains commands that may access the network, execute a shell or read environment secrets. Review it before enabling.", uploadedSkillDescription: "User-uploaded workspace skill.", displayName: "Display name", description: "Description", skillUploadHint: "Uploaded skills are stored locally and remain disabled until you enable them.", validateAndImport: "Validate and import", showMoreResults: "Show more results", diffTruncated: "Diff preview is limited to 2 MiB; open the file in the editor for the complete content." });
Object.assign(featureChinese, { workspaceTools: "工作区工具", allAudiences: "全部受众", engineering: "工程", design: "设计", product: "产品", skillsDescription: "工作区技能。", marketplace: "技能市场", searchSkills: "搜索技能…", results: "条结果", installs: "次安装", uploaded: "已上传", enabled: "已启用", disabled: "已停用", installing: "安装中", updating: "更新中", installSkill: "安装技能", updateSkill: "更新技能", enableSkill: "启用技能", disableSkill: "停用技能", uninstall: "卸载", confirmUninstall: "移除这个技能及其本地文件吗？", uploadSkill: "上传技能", editSkill: "编辑技能", openDetails: "打开详情", noSkillsMatch: "没有匹配的技能", skillFilterHint: "尝试更宽泛的搜索，或切换回技能市场。", source: "来源", userUpload: "用户上传", requiredTools: "所需工具", installedVersion: "已安装", skillPermissionHint: "启用技能前请检查权限。用户上传的技能会在导入前校验。", skillFileRequired: "请选择名为 SKILL.md 的文件。", skillParserError: "解析失败：SKILL.md 必须包含 Markdown 标题和正文。", skillPermissionRisk: "该技能包含可能访问网络、执行 Shell 或读取环境密钥的命令，请在启用前检查。", uploadedSkillDescription: "用户上传的工作区技能。", displayName: "显示名称", description: "描述", skillUploadHint: "上传的技能保存在本地，启用前保持停用。", validateAndImport: "校验并导入", showMoreResults: "加载更多结果", diffTruncated: "变更预览已限制为 2 MiB；可在编辑器中打开文件查看完整内容。" });
Object.assign(featureEnglish, { controlPlane: "CONTROL PLANE", modelsDescription: "Local models and cloud provider connections", localModels: "Local models", cloudModels: "Cloud models", downloadedFacts: "Downloaded facts and hardware compatibility", connectedCapabilities: "Connected providers and capabilities", recommended: "Recommended", browse: "Browse", connected: "Connected", allModels: "All models", allCapabilities: "All capabilities", sortRecommended: "Sort: Recommended", modelResults: "results", runtimeTitle: "Runtime", runtimeDescription: "The local runtime powers downloaded models on this device.", installRuntime: "Install runtime", updateRedetect: "Update / re-detect", notInstalled: "Not installed", previewRuntimeHint: "Preview mode: run the Tauri desktop application to inspect the local runtime.", openModelFolder: "Open model folder", changeLocation: "Change location", loadingLocalFacts: "Loading local model facts…", searchingHub: "Searching Hugging Face…", browseDesktopOnly: "Browse is available in the desktop app", hubBrowseHint: "The Tauri runtime queries Hugging Face for current repositories, GGUF files and gated status.", modelActivity: "Activity", modelActivityDescription: "Long-running model tasks stay visible when you move between pages.", noInstalledModelsYet: "No installed models yet. Install one above to keep its activity visible here.", noModelsInView: "No local models in this view", browseModelsHint: "Install a recommended model or switch to Browse to see the full catalog.", browseModels: "Browse models", noConnectedCloudModels: "No connected cloud models", connectProviderHint: "Connect a provider in Settings to make cloud models available here.", configureProvider: "Configure provider", manifestVerified: "Integrity verified · local manifest confirmed", compatible: "Compatible", fitsDevice: "Fits detected device", memoryWarning: "May exceed detected memory", contextTokens: "Context tokens", configuredContext: "Configured context", memoryEstimate: "Memory estimate", architecture: "Architecture", parameters: "Parameters", quantization: "Quantization", license: "License", capabilities: "Capabilities", modelSource: "Source", kvCache: "KV cache", visionInput: "Vision input", mtp: "Multi-token prediction", chatTemplate: "Chat template", estimateHint: "The estimate updates with context length, KV cache and quantization.", cpuThreads: "CPU threads", free: "free", cudaAvailable: "CUDA available", cpuMode: "CPU mode", taskLabel: "Task", confirmDeleteModelFiles: "Delete downloaded model files?", close: "Close", installModel: "Install model", saveParameters: "Save parameters", parametersSaved: "Parameters saved for this model.", providerConnection: "Provider connection", notConnected: "Not connected", connectedLabel: "Connected", run: "Run", stop: "Stop", details: "Details", defaultModel: "Default", installedModel: "Installed", availableModel: "Available", downloadingModel: "Downloading", runningModel: "Running", incompatibleModel: "Incompatible", errorModel: "Error", events: "events", downloadPhase: "download", enableModel: "Enable model", disableModel: "Disable model" });
Object.assign(featureChinese, { controlPlane: "控制中心", modelsDescription: "本地模型与云端 Provider 连接", localModels: "本地模型", cloudModels: "云端模型", downloadedFacts: "下载事实与硬件兼容性", connectedCapabilities: "已连接的 Provider 与能力", recommended: "推荐", browse: "浏览", connected: "已连接", allModels: "全部模型", allCapabilities: "全部能力", sortRecommended: "排序：推荐", modelResults: "条结果", runtimeTitle: "运行时", runtimeDescription: "本地运行时负责在此设备上加载已下载的模型。", installRuntime: "安装运行时", updateRedetect: "更新 / 重新检测", notInstalled: "未安装", previewRuntimeHint: "预览模式：请在 Tauri 桌面应用中查看真实运行时状态。", openModelFolder: "打开模型目录", changeLocation: "更改位置", loadingLocalFacts: "正在加载本地模型信息…", searchingHub: "正在搜索 Hugging Face…", browseDesktopOnly: "浏览功能仅在桌面应用中可用", hubBrowseHint: "桌面运行时会从 Hugging Face 查询当前仓库、GGUF 文件和 gated 状态。", modelActivity: "活动", modelActivityDescription: "离开页面后，长时间运行的模型任务仍会显示。", noInstalledModelsYet: "暂无已安装模型。安装一个模型后，活动会显示在这里。", noModelsInView: "当前视图没有本地模型", browseModelsHint: "安装推荐模型，或切换到浏览查看完整目录。", browseModels: "浏览模型", noConnectedCloudModels: "没有已连接的云端模型", connectProviderHint: "在设置中连接 Provider 后，云端模型会显示在这里。", configureProvider: "配置 Provider", manifestVerified: "完整性已验证 · 已确认本地清单", compatible: "兼容", fitsDevice: "适配当前设备", memoryWarning: "可能超过检测到的内存", contextTokens: "上下文 Token", configuredContext: "已配置上下文", memoryEstimate: "内存估算", architecture: "架构", parameters: "参数量", quantization: "量化", license: "许可", capabilities: "能力", modelSource: "来源", kvCache: "KV 缓存", visionInput: "视觉输入", mtp: "多 Token 预测", chatTemplate: "聊天模板", estimateHint: "估算会随上下文长度、KV 缓存和量化设置更新。", cpuThreads: "CPU 线程", free: "可用", cudaAvailable: "CUDA 可用", cpuMode: "CPU 模式", taskLabel: "任务", confirmDeleteModelFiles: "删除已下载的模型文件吗？", close: "关闭", installModel: "安装模型", saveParameters: "保存参数", parametersSaved: "已保存此模型的参数。", providerConnection: "Provider 连接", notConnected: "未连接", connectedLabel: "已连接", run: "运行", stop: "停止", details: "详情", defaultModel: "默认", installedModel: "已安装", availableModel: "可用", downloadingModel: "下载中", runningModel: "运行中", incompatibleModel: "不兼容", errorModel: "错误", events: "个事件", downloadPhase: "下载" });
Object.assign(featureEnglish, {
  batchModelTest: "Batch model test",
  batchModelTestDescription: "Run the same bounded prompt against the filtered configured models and retain each result.",
  runBatchTest: "Run batch test",
  notRun: "Not run",
});
Object.assign(featureChinese, {
  batchModelTest: "批量模型测试",
  batchModelTestDescription: "对筛选出的已配置模型执行同一受控提示，并保留每个结果。",
  runBatchTest: "运行批量测试",
  notRun: "尚未运行",
  enableModel: "启用模型",
  disableModel: "停用模型",
});
Object.assign(featureEnglish, {
  fetchModels: "Fetch models",
  noRemoteModels: "No models returned by this endpoint.",
  addSelectedModels: "Add {{count}} model(s)",
  providerBrand: "Brand",
  genericBrand: "Generic",
  modelHeaders: "Model request headers JSON",
  protectedHeadersHint: "Authorization, x-api-key, anthropic-version, Content-Type, Content-Length and Host cannot be overridden.",
  anthropicThinking: "Thinking budget",
});
Object.assign(featureChinese, {
  fetchModels: "获取模型",
  noRemoteModels: "该端点未返回模型。",
  addSelectedModels: "添加 {{count}} 个模型",
  providerBrand: "品牌",
  genericBrand: "通用",
  modelHeaders: "Model 级请求头 JSON",
  protectedHeadersHint: "Authorization、x-api-key、anthropic-version、Content-Type、Content-Length、Host 不可覆盖。",
  anthropicThinking: "思考预算",
});
Object.assign(featureEnglish, {
  modelConfiguration: "Model configuration",
  modelConfigurationHint: "Manage compatible endpoints and models.",
  addModelConfig: "Add model configuration",
  editModelConfig: "Edit model configuration",
  providerType: "Provider type",
  accessKey: "Access key",
  keepExistingKey: "Leave blank to keep the current key",
  apiKeyRequired: "Enter an API key before saving a new provider.",
  showKey: "Show key",
  hideKey: "Hide key",
  reasoningEffort: "Reasoning effort",
  defaultValue: "Default",
  endpointPath: "Endpoint path",
  extraParameters: "Extra parameters JSON",
  customHeaders: "Custom request headers JSON",
  completeRequiredFields: "Complete the interface URL, display name and model key.",
  tokenValueInvalid: "Token values must be positive numbers.",
  saveAndTest: "Save & test",
  connectionReady: "Available",
  testFailed: "Failed",
  notTested: "Not tested",
  testAll: "Test all",
  savedButTestFailed: "Configuration saved, but the connection test failed: {{reason}}",
  keyStorageHint: "The key is encrypted and stored on this device only; it never appears in logs or exports.",
  contextWindowPlaceholder: "e.g. 200000 (leave blank for the default)",
  maxOutputPlaceholder: "e.g. 65536 (leave blank for the default)",
  notesLabel: "Notes",
  notesPlaceholder: "e.g. For everyday code completion and Q&A",
});
Object.assign(featureChinese, {
  modelConfiguration: "模型配置",
  modelConfigurationHint: "管理兼容接口与模型。",
  addModelConfig: "新增模型配置",
  editModelConfig: "编辑模型配置",
  providerType: "Provider 类型",
  accessKey: "访问密钥",
  keepExistingKey: "留空以保留当前密钥",
  apiKeyRequired: "新建配置时必须填写 API Key。",
  showKey: "显示密钥",
  hideKey: "隐藏密钥",
  reasoningEffort: "推理强度",
  defaultValue: "默认",
  endpointPath: "接口端点",
  extraParameters: "额外参数 JSON",
  customHeaders: "自定义请求头 JSON",
  completeRequiredFields: "请填写接口地址、显示名称和模型标识。",
  tokenValueInvalid: "Token 数值必须是正数。",
  saveAndTest: "保存并测试",
  connectionReady: "可用",
  testFailed: "失败",
  notTested: "未测试",
  testAll: "测试全部",
  savedButTestFailed: "配置已保存，但连接测试失败：{{reason}}",
  keyStorageHint: "密钥仅加密保存在本机，不会出现在日志或导出中。",
  contextWindowPlaceholder: "例如：200000（留空用默认值）",
  maxOutputPlaceholder: "例如：65536（留空用默认值）",
  notesLabel: "备注",
  notesPlaceholder: "例如：用于日常代码补全与问答",
});
// ── 会话时间线（思考块 / 工具行 / 子代理块 / 错误行） ──
Object.assign(featureEnglish, {
  thinkingLive: "Thinking · {{seconds}}s",
  thoughtForSeconds: "Thought for {{seconds}}s",
  thinkingInterrupted: "Thinking interrupted",
  responseInterrupted: "Response interrupted",
  backToBottom: "Back to latest",
  loadingEarlier: "Loading earlier messages…",
  subagentTask: "Subtask",
  tokensInOut: "{{input}} in · {{output}} out",
  toolVerbRead: "Read",
  toolVerbEdit: "Edit",
  toolVerbRun: "Run",
  toolVerbSearch: "Search",
  toolVerbList: "List",
  noResultRecorded: "No result recorded",
  toolBriefLines: "{{count}} lines",
  toolBriefMatches: "{{count}} matches",
  toolBriefUpdated: "Updated",
  toolBriefItems: "{{count}} items",
  toolBriefExit: "exit {{code}}",
  editedFile: "Edited",
  workingLive: "Working · {{seconds}}s",
  messageActions: "Message actions",
  forkChat: "Fork Chat",
  copyMessage: "Copy Message",
  forkFailed: "Fork failed",
});
Object.assign(featureChinese, {
  thinkingLive: "正在思考 · {{seconds}}s",
  thoughtForSeconds: "已思考 {{seconds}} 秒",
  thinkingInterrupted: "思考已中断",
  responseInterrupted: "响应已中断",
  backToBottom: "回到底部",
  loadingEarlier: "加载更早消息…",
  subagentTask: "子任务",
  tokensInOut: "输入 {{input}} · 输出 {{output}}",
  toolVerbRead: "读取",
  toolVerbEdit: "编辑",
  toolVerbRun: "运行",
  toolVerbSearch: "搜索",
  toolVerbList: "列出",
  noResultRecorded: "无结果记录",
  toolBriefLines: "{{count}} 行",
  toolBriefMatches: "{{count}} 处匹配",
  toolBriefUpdated: "已更新",
  toolBriefItems: "{{count}} 项",
  toolBriefExit: "exit {{code}}",
  editedFile: "已编辑",
  workingLive: "处理中 · {{seconds}}s",
  messageActions: "消息操作",
  forkChat: "分叉会话",
  copyMessage: "复制消息",
  forkFailed: "分叉失败",
});
Object.assign(featureEnglish, {
  newTask: "New task",
  sessionsShowUpHere: "Sessions you start will show up here",
  artifacts: "Artifacts",
  addArtifact: "Add artifact",
  searchProjects: "Search projects…",
  searchArtifacts: "Search artifacts…",
  noProjects: "No projects yet",
  noProjectsHint: "Open a folder to start a project.",
  noArtifacts: "No artifacts yet",
  noArtifactsHint: "Files used in conversations will appear here.",
  openProject: "Open project",
  currentProject: "Current project",
  projectSessions: "sessions",
  artifactSource: "From",
  prepareArtifact: "Prepare artifact",
});
// ── 自动化/技能页诚实空状态（§1.6：后端无对应能力，不渲染演示内容） ──
Object.assign(featureEnglish, {
  automationUnavailableTitle: "Automation isn't available yet",
  automationUnavailableDescription: "Indus Free can't create or run workflows yet. This page will unlock once real workflow support ships.",
  skillsUnavailableTitle: "Skills aren't available yet",
  skillsUnavailableDescription: "Indus Free can't install or enable skills yet. This page will unlock once real skill support ships.",
});
Object.assign(featureChinese, {
  automationUnavailableTitle: "自动化能力尚未开放",
  automationUnavailableDescription: "Indus Free 尚不支持创建或运行工作流，能力就绪后会在这里开放。",
  skillsUnavailableTitle: "技能能力尚未开放",
  skillsUnavailableDescription: "Indus Free 尚不支持安装或启用技能，能力就绪后会在这里开放。",
});
Object.assign(featureChinese, {
  newTask: "新建任务",
  sessionsShowUpHere: "你开始的会话会显示在这里",
  artifacts: "产物",
  addArtifact: "添加产物",
  searchProjects: "搜索项目…",
  searchArtifacts: "搜索产物…",
  noProjects: "暂无项目",
  noProjectsHint: "打开一个文件夹即可开始项目。",
  noArtifacts: "暂无产物",
  noArtifactsHint: "对话中使用的文件会显示在这里。",
  openProject: "打开项目",
  currentProject: "当前项目",
  projectSessions: "个会话",
  artifactSource: "来自",
  prepareArtifact: "准备产物",
});
// ── 精修 P2/P3/P5：重连提示 / 多任务悬浮窗 / 文件夹必选 / 技能页（两前端代理共用键） ──
Object.assign(featureEnglish, {
  reconnectingAttempt: "Reconnecting {{attempt}}/{{max}}",
  selectFolderFirst: "Select or open a folder first",
  working: "Working",
  queued: "Queued",
  sendFollowUp: "Send follow-up",
  tasksRunning: "{{count}} working",
  noSkillsFound: "No skills discovered",
  noSkillsFoundHint: "Put folders containing SKILL.md under ~/.Indus Free/skills or the workspace .monolith/skills, then reopen this page.",
});
Object.assign(featureChinese, {
  reconnectingAttempt: "正在重新连接 {{attempt}}/{{max}}",
  selectFolderFirst: "请先选择或打开一个文件夹",
  working: "进行中",
  queued: "排队中",
  sendFollowUp: "发送后续消息",
  tasksRunning: "{{count}} 个进行中",
  noSkillsFound: "尚未发现技能",
  noSkillsFoundHint: "将包含 SKILL.md 的技能目录放入 ~/.Indus Free/skills 或工作区 .monolith/skills 后重新打开本页。",
});
// MCP 深度功能入口（精修.md §5.3）：.mcp.json 扫描导入 + MCP 工具 server-wide 审批
Object.assign(featureEnglish, {
  importFromMcpJson: "Import from .mcp.json",
  mcpJsonImported: "Imported {{count}} MCP servers",
  allowAllServerTools: "Allow all tools from this MCP server",
});
Object.assign(featureChinese, {
  importFromMcpJson: "从 .mcp.json 导入",
  mcpJsonImported: "已导入 {{count}} 个 MCP 服务器",
  allowAllServerTools: "允许该 MCP 服务器的所有工具",
});
// 模型信息面板（Composer 芯片主体点击；能力档位复用 lowEffort/mediumEffort/highEffort，
// 小节标题复用 contextWindow，弹出提示复用 compacted）
Object.assign(featureEnglish, {
  provider: "Provider",
  model: "Model",
  modelInfo: "Model details",
  effortOff: "Off",
  estimatedBreakdown: "Estimated breakdown",
  messagesTokens: "Messages",
  systemToolsTokens: "System tools",
  systemPromptTokens: "System prompt",
  skillsTokens: "Skills",
  projectContextTokens: "Project context",
  freeSpace: "Free space",
  compactContextAction: "Compact context",
  compactedSummary: "Compacted summary",
  truncatedItems: "{{count}} truncated",
});
Object.assign(featureChinese, {
  provider: "Provider",
  model: "模型",
  modelInfo: "模型详情",
  effortOff: "关闭",
  estimatedBreakdown: "估算明细",
  messagesTokens: "消息",
  systemToolsTokens: "系统工具",
  systemPromptTokens: "系统提示词",
  skillsTokens: "技能",
  projectContextTokens: "项目上下文",
  freeSpace: "剩余空间",
  compactContextAction: "压缩上下文",
  compactedSummary: "已压缩摘要",
  truncatedItems: "已截断 {{count}} 条",
});
// ── 右下角弹窗整改（2026-08）：帮助菜单对话框 + Composer 排队内联提示 ──
Object.assign(featureEnglish, {
  checkingUpdates: "Checking for updates…",
  updateChannelNotConnected: "Current version v{{version}} · automatic updates aren't wired up yet",
  keyboardShortcuts: "Keyboard shortcuts",
  queuedFollowUps: "{{count}} follow-up(s) queued",
});
Object.assign(featureChinese, {
  checkingUpdates: "正在检查更新…",
  updateChannelNotConnected: "当前版本 v{{version}} · 自动更新尚未接入",
  keyboardShortcuts: "键盘快捷键",
  queuedFollowUps: "已排队 {{count}} 条后续消息",
});
// ── 设置面板改版（2026-08）：细分导航 + 数据/权限/快捷键/关于 ──
Object.assign(featureEnglish, {
  settingsSectionPermissions: "Permissions & security",
  settingsPermissionsDescription: "Workspace trust, tool whitelist and default permission mode",
  settingsSectionData: "Data & storage",
  settingsDataDescription: "Database status, backup, vacuum and integrity check",
  settingsSectionDesktop: "Desktop",
  settingsShortcutsDescription: "Shortcuts registered in the application menu",
  settingsAboutDescription: "Version, platform and updates",
  settingsGeneralDescription: "Language and last-run status",
  accentColorDescription: "Highlight color used across the interface",
  lastBackup: "Last backup",
  lastBackupNever: "No backup recorded on this device",
  lastBackupAt: "{{time}}",
  databaseOverview: "Database",
  storageLocations: "Storage locations",
  maintenance: "Maintenance",
  maintenanceDescription: "Compact, verify and back up the local database",
  vacuumRowDescription: "Rebuilds the database file to reclaim unused space",
  integrityRowDescription: "Checks the SQLite file and shows the result inline",
  vacuumDone: "Vacuum completed",
  startupStatus: "Last run",
  startupStatusDescription: "Whether the previous session exited cleanly",
  startupClean: "The previous run exited normally",
  checkUpdatesRowDescription: "This build has no updater channel",
  noMenuShortcuts: "No shortcuts are registered in the current menus",
  pageCount: "Pages",
  pageSizeLabel: "{{count}} pages · {{size}} bytes each",
});
Object.assign(featureChinese, {
  settingsSectionPermissions: "权限与安全",
  settingsPermissionsDescription: "工作区信任、工具白名单与默认权限模式",
  settingsSectionData: "数据与存储",
  settingsDataDescription: "数据库状态、备份、整理与完整性校验",
  settingsSectionDesktop: "桌面",
  settingsShortcutsDescription: "应用菜单中已注册的快捷键",
  settingsAboutDescription: "版本、平台与更新",
  settingsGeneralDescription: "语言与上次运行状态",
  accentColorDescription: "界面使用的强调色",
  lastBackup: "上次备份",
  lastBackupNever: "此设备尚未记录备份",
  lastBackupAt: "{{time}}",
  databaseOverview: "数据库",
  storageLocations: "存储位置",
  maintenance: "维护",
  maintenanceDescription: "整理、校验并备份本地数据库",
  vacuumRowDescription: "重建数据库文件以回收未使用空间",
  integrityRowDescription: "检查 SQLite 文件并在本行显示结果",
  vacuumDone: "整理完成",
  startupStatus: "上次运行",
  startupStatusDescription: "上次会话是否正常退出",
  startupClean: "上次运行已正常退出",
  checkUpdatesRowDescription: "当前构建尚未接入更新通道",
  noMenuShortcuts: "当前菜单没有已注册的快捷键",
  pageCount: "页数",
  pageSizeLabel: "{{count}} 页 · 每页 {{size}} 字节",
});
// ── 右栏语境化右键菜单 ──
Object.assign(featureEnglish, {
  openItem: "Open",
  openInDiff: "Open in Diff",
  copyPath: "Copy Path",
  copyRelativePath: "Copy Relative Path",
  revealInExplorer: "Show in Explorer",
  copyAsMarkdown: "Copy as Markdown",
  copySelection: "Copy Selection",
  clearTerminal: "Clear",
});
Object.assign(featureChinese, {
  openItem: "打开",
  openInDiff: "在 Diff 中打开",
  copyPath: "复制路径",
  copyRelativePath: "复制相对路径",
  revealInExplorer: "在资源管理器中显示",
  copyAsMarkdown: "复制为 Markdown",
  copySelection: "复制选中",
  clearTerminal: "清屏",
});
// ── 源代码管理页重构：本地 SCM + Pull Request ──
Object.assign(featureEnglish, {
  scmPull: "Pull",
  scmPush: "Push",
  scmStageAll: "Stage All",
  scmUnstageAll: "Unstage All",
  scmDiscardConfirm: "Discard changes in {{path}}? This cannot be recovered.",
  scmNotGitRepository: "This folder is not a Git repository.",
  scmPrReviewing: "Reviewing",
  scmPrCreatedByMe: "Created by me",
  scmSearchPullRequest: "Search Pull Request",
  scmNoPullRequests: "No Pull Requests found",
  scmSelectPullRequest: "Select a Pull Request to view",
  scmOpenInBrowser: "Open in browser",
  scmPrDraft: "Draft",
  scmPrOpen: "Open",
  scmPrMerged: "Merged",
  scmPrClosed: "Closed",
  scmDiffLineTruncated: "Diff truncated after 2000 lines.",
  scmFilterPullRequests: "Filter pull requests",
  scmStagedCount: "{{count}} staged",
  scmSwitchBranch: "Switch branch",
});
Object.assign(featureChinese, {
  scmPull: "拉取",
  scmPush: "推送",
  scmStageAll: "全部暂存",
  scmUnstageAll: "全部取消暂存",
  scmDiscardConfirm: "丢弃 {{path}} 的变更？此操作不可恢复。",
  scmNotGitRepository: "当前文件夹不是 Git 仓库。",
  scmPrReviewing: "正在审查",
  scmPrCreatedByMe: "由我创建",
  scmSearchPullRequest: "搜索 Pull Request",
  scmNoPullRequests: "未找到 Pull Request",
  scmSelectPullRequest: "选择要查看的 Pull Request",
  scmOpenInBrowser: "在浏览器中打开",
  scmPrDraft: "草稿",
  scmPrOpen: "开启",
  scmPrMerged: "已合并",
  scmPrClosed: "已关闭",
  scmDiffLineTruncated: "差异超过 2000 行，已截断。",
  scmFilterPullRequests: "筛选 Pull Request",
  scmStagedCount: "{{count}} 已暂存",
  scmSwitchBranch: "切换分支",
});

const sidebarLocaleOverrides: Partial<Record<Locale, Record<string, string>>> = {
  "zh-CN": {
    sidebar: "侧栏", agentMode: "模式", daily: "对话", dev: "代码", models: "模型", skills: "技能", automation: "自动化", integrations: "集成", sourceControl: "源代码管理",
    projects: "项目", recent: "最近", repositories: "项目库", newProject: "添加项目", organizeSidebar: "整理侧栏", byProject: "按项目", inOneList: "合并为列表", sortChatsBy: "整理会话", priority: "优先级", recentlyUpdated: "最近更新", manualSort: "手动排序", collapseAll: "全部折叠", newChat: "新建会话", searchSessions: "搜索会话…", clearSearch: "清除搜索", close: "关闭", noChats: "暂无会话", standalone: "独立会话",
    rename: "重命名", copyTitle: "复制标题", pin: "固定", unpin: "取消固定", archive: "归档", restore: "恢复", delete: "删除", deleteSession: "确定永久删除该会话吗？", generating: "生成中…", approvalRequired: "需要审批", failed: "失败", stopped: "已停止", ready: "就绪", unknown: "未知",
    archiveAllInGroup: "全部归档", removeFromSidebar: "从侧栏移除", confirmArchiveAllInGroup: "确定归档「{{name}}」中的全部会话吗？归档后可在「已归档」区还原。", confirmRemoveFromSidebar: "确定将「{{name}}」从侧栏移除吗？会话不会被删除，将移入「独立会话」。",
    settings: "设置", language: "语言", theme: "主题", light: "浅色", dark: "深色", system: "跟随系统", localUser: "本地用户", resizeSidebar: "调整侧栏宽度",
  },
  "en-US": {
    sidebar: "Sidebar", agentMode: "Mode", daily: "Chat", dev: "Code", models: "Models", skills: "Skills", automation: "Automation", integrations: "Integrations", sourceControl: "Source Control",
    projects: "Projects", recent: "Recent", repositories: "Repositories", newProject: "Add project", organizeSidebar: "Organize sidebar", byProject: "By project", inOneList: "In one list", sortChatsBy: "Sort chats by", priority: "Priority", recentlyUpdated: "Recently updated", manualSort: "Manual sort", collapseAll: "Collapse all", newChat: "New Chat", searchSessions: "Search sessions…", clearSearch: "Clear search", close: "Close", noChats: "No chats", standalone: "Standalone",
    rename: "Rename", copyTitle: "Copy title", pin: "Pin", unpin: "Unpin", archive: "Archive", restore: "Restore", delete: "Delete", deleteSession: "Delete this session permanently?", generating: "Generating…", approvalRequired: "Approval required", failed: "Failed", stopped: "Stopped", ready: "Ready", unknown: "Unknown",
    archiveAllInGroup: "Archive All", removeFromSidebar: "Remove from Sidebar", confirmArchiveAllInGroup: "Archive all sessions in “{{name}}”? You can restore them from the Archived section.", confirmRemoveFromSidebar: "Remove “{{name}}” from the sidebar? Sessions won’t be deleted — they’ll move to Standalone.",
    settings: "Settings", language: "Language", theme: "Theme", light: "Light", dark: "Dark", system: "System", localUser: "Local User", resizeSidebar: "Resize sidebar",
  },
};
const workspaceShellLocaleOverrides: Partial<Record<Locale, Record<string, string>>> = {
  "zh-CN": { localLabel: "本地", more: "更多", workspaceCurrentTask: "当前任务", workspaceProject: "项目工作区", workspaceNewTask: "新建任务" },
  "en-US": { localLabel: "Local", more: "More", workspaceCurrentTask: "Current task", workspaceProject: "Project workspace", workspaceNewTask: "New task" },
};
// ── 词典装配 ─────────────────────────────────────────
// zh-CN / en-US 为静态全量词典（主包）；其余 9 种语言的全量词典位于
// src/locales/<code>.ts，按需动态 import（vite 代码分割），加载完成后即时生效。
// 回退链不变：当前语言 → English → 简体中文 → key。
const STATIC_LOCALES = ["zh-CN", "en-US"] as const;
type StaticLocale = (typeof STATIC_LOCALES)[number];

function isStaticLocale(code: Locale): code is StaticLocale {
  return code === "zh-CN" || code === "en-US";
}

const dictionaries = Object.fromEntries(STATIC_LOCALES.map((code) => [code, { ...menuEnglish, ...(code === "zh-CN" ? menuChinese : {}), ...english, ...(code === "zh-CN" ? simplifiedChinese : {}), ...extraEnglish, ...(code === "zh-CN" ? extraChinese : {}), ...gateEnglish, ...(code === "zh-CN" ? gateChinese : {}), ...featureEnglish, ...(code === "zh-CN" ? featureChinese : {}), ...(localeOverrides[code] ?? {}), ...(sidebarLocaleOverrides[code] ?? {}), ...(workspaceShellLocaleOverrides[code] ?? {}) }])) as Record<StaticLocale, Record<string, string>>;

/** en-GB 为 en-US + 拼写差异 delta；装配后与权威键集一致 */
const localePackLoaders: Record<Exclude<Locale, StaticLocale>, () => Promise<Record<string, string>>> = {
  "zh-TW": () => import("../locales/zh-TW").then((module) => module.default),
  "en-GB": () => import("../locales/en-GB").then((module) => ({ ...dictionaries["en-US"], ...module.default })),
  ja: () => import("../locales/ja").then((module) => module.default),
  ko: () => import("../locales/ko").then((module) => module.default),
  de: () => import("../locales/de").then((module) => module.default),
  fr: () => import("../locales/fr").then((module) => module.default),
  es: () => import("../locales/es").then((module) => module.default),
  it: () => import("../locales/it").then((module) => module.default),
  pt: () => import("../locales/pt").then((module) => module.default),
};

const loadedPacks: Partial<Record<Locale, Record<string, string>>> = {};

/** 返回装配后的完整词典（动态语言会等待其 chunk 加载）。测试与工具使用。 */
export async function loadLocaleDictionary(locale: Locale): Promise<Record<string, string>> {
  if (isStaticLocale(locale)) return dictionaries[locale];
  if (!loadedPacks[locale]) loadedPacks[locale] = await localePackLoaders[locale]();
  return loadedPacks[locale]!;
}

/** 后台加载语言包；完成后 bump revision 让所有订阅界面即时刷新 */
function ensurePackLoaded(locale: Locale): Promise<void> {
  if (isStaticLocale(locale) || loadedPacks[locale]) return Promise.resolve();
  return localePackLoaders[locale]().then((pack) => {
    loadedPacks[locale] = pack;
    useLocaleStore.setState((state) => ({ revision: state.revision + 1 }));
  }).catch(() => undefined);
}

/**
 * 应用空闲时预加载全部非默认语言包（优化.md §17.2）：
 * 语言 chunk 提前进入内存后，切换语言不再出现英文回退帧。
 * 每个空闲时间片只加载一个语言包，不与启动关键路径争抢主线程；
 * requestIdleCallback 不可用时以 setTimeout 降级。加载失败不阻塞
 * 后续语言，真正切换到该语言时仍会通过 setLocale 重试。
 */
export function preloadLocalePacksOnIdle(): void {
  const queue = (Object.keys(localePackLoaders) as Exclude<Locale, StaticLocale>[]).filter((code) => !loadedPacks[code]);
  if (queue.length === 0) return;
  const schedule: (task: () => void) => void =
    typeof requestIdleCallback === "function"
      ? (task) => requestIdleCallback(() => task(), { timeout: 3000 })
      : (task) => window.setTimeout(task, 800);
  const loadNext = () => {
    const next = queue.shift();
    if (!next) return;
    void ensurePackLoaded(next).finally(() => schedule(loadNext));
  };
  schedule(loadNext);
}

export const LOCALE_LABELS: Record<Locale, string> = { "zh-CN": "简体中文", "en-US": "English (US)", "zh-TW": "繁體中文", "en-GB": "English (UK)", ja: "日本語", ko: "한국어", de: "Deutsch", fr: "Français", es: "Español", it: "Italiano", pt: "Português" };

function readLocale(): Locale {
  const value = localStorage.getItem(STORAGE_KEY) as Locale | null;
  return value && COMPLETE_LOCALES.includes(value) ? value : "en-US";
}

interface LocaleState {
  locale: Locale;
  /** 语言包异步加载完成后自增，驱动订阅组件重渲染 */
  revision: number;
  setLocale: (next: Locale) => void;
}

/** Runtime locale store. Keeping the locale in Zustand makes every surface update immediately. */
export const useLocaleStore = create<LocaleState>((set) => ({
  locale: readLocale(),
  revision: 0,
  setLocale: (next) => {
    const normalized = COMPLETE_LOCALES.includes(next) ? next : "zh-CN";
    localStorage.setItem(STORAGE_KEY, normalized);
    document.documentElement.lang = normalized;
    set({ locale: normalized });
    void ensurePackLoaded(normalized);
  },
}));

// 启动时若持久化语言为动态语言包，立即加载对应 chunk。
void ensurePackLoaded(readLocale());

/** 测试与工具用：返回装配后的完整词典（不含运行时回退链） */
export function dictionaryFor(locale: Locale): Record<string, string> {
  if (isStaticLocale(locale)) return dictionaries[locale];
  return loadedPacks[locale] ?? {};
}

export function getLocale() { return useLocaleStore.getState().locale; }
export function setLocale(next: Locale) { useLocaleStore.getState().setLocale(next); }
export function getLocaleLabel(code: Locale) { return LOCALE_LABELS[code]; }
export function t(key: string, values?: Record<string, string | number>) {
  const locale = getLocale();
  const pack = isStaticLocale(locale) ? dictionaries[locale] : loadedPacks[locale];
  let value = pack?.[key] ?? dictionaries["en-US"][key] ?? dictionaries["zh-CN"][key] ?? key;
  value = value.replace(/~\/\.(?:Indus Free|Monolith)\b/g, "~/.IndusFree").replace(/\b(?:Indus Free|Monolith)\b/g, "IndusMukta");
  if (values) for (const [name, replacement] of Object.entries(values)) value = value.replaceAll(`{{${name}}}`, String(replacement));
  return value;
}
export function useLocale() {
  const current = useLocaleStore((state) => state.locale);
  const updateLocale = useLocaleStore((state) => state.setLocale);
  // revision：语言包 chunk 加载完成后触发重渲染（值本身不直接使用）
  useLocaleStore((state) => state.revision);
  return { locale: current, setLocale: updateLocale, t, locales: COMPLETE_LOCALES, localeLabels: LOCALE_LABELS };
}

document.documentElement.lang = getLocale();
