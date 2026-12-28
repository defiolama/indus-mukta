import { PanelBottom, PanelRight } from "lucide-react";
import { useAppStore } from "../../store/app";
import { useLocale } from "../../lib/i18n";

export function CollapsedToolLauncher() {
  const { t } = useLocale();
  const setActiveBottomTab = useAppStore((state) => state.setActiveBottomTab);
  const toggleBottomPanel = useAppStore((state) => state.toggleBottomPanel);
  const toggleInspector = useAppStore((state) => state.toggleInspector);
  const inspectorCollapsed = useAppStore((state) => state.inspectorCollapsed);
  const bottomDockExpanded = useAppStore((state) => state.bottomDockExpanded);

  const toggleTerminal = () => {
    if (bottomDockExpanded) {
      toggleBottomPanel();
    } else {
      setActiveBottomTab("terminal");
    }
  };

  return (
    <aside className="collapsed-tool-launcher" aria-label={t("terminal")}>
      <div className="collapsed-tool-launcher-controls">
        <button
          type="button"
          className="collapsed-tool-terminal-button"
          title={t("terminal")}
          aria-label={t("terminal")}
          aria-pressed={bottomDockExpanded}
          onClick={toggleTerminal}
        >
          <PanelBottom size={18} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="collapsed-tool-launcher-button"
          aria-label={t("toggleInspector")}
          title={t("toggleInspector")}
          aria-pressed={!inspectorCollapsed}
          onClick={toggleInspector}
        >
          <PanelRight size={18} />
        </button>
      </div>
    </aside>
  );
}
