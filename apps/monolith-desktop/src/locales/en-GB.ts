// English (UK) — delta overlay on en-US（装配时与完整 en-US 词典合并）
// 仅覆盖英式拼写差异（-ise / -our / licence / analyse / sanitise 等）；
// HTTP 头名（Authorization 等）为协议标识，不做拼写替换。

const enGB: Record<string, string> = {
  minimize: "Minimise",
  maximize: "Maximise or restore",
  trayOption: "Minimise to system tray",
  customize: "Customise",
  organizeSidebar: "Organise sidebar",
  favoriteModel: "Favourite model",
  license: "Licence",
  routeExamplePlaceholder: "e.g. Analyse this screenshot and fix the bug",
  diagnosticsDescription: "Export a sanitised diagnostic package",
  diagnosticsRowDescription: "Copies a sanitised report to the clipboard",
  settingsDesktopDescription: "Tray, close behaviour and workspace",
  settingsWorkspaceDescription: "Default folder and file behaviour",
  behavior: "Behaviour",
  behaviorDescription: "Defaults for new sessions and task execution.",
  systemTrayDescription: "Keeps Monolith running in the tray on close",
  newChat: "New chat",
  localUser: "Local user",
  accentColorDescription: "Highlight colour used across the interface",
};

export default enGB;
