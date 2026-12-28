import { Link2 } from "lucide-react";
import { McpPanel } from "../components/McpPanel";
import { useLocale } from "../lib/i18n";

export function IntegrationsFeaturePage() {
  const { t } = useLocale();

  return (
    <div className="feature-page feature-page-catalog integrations-page">
      <header className="feature-page-header">
        <div className="feature-heading-copy">
          <div className="feature-heading-icon"><Link2 size={20} /></div>
          <div>
            <h1>{t("integrations")}</h1>
            <p>{t("integrationsDescription")}</p>
          </div>
        </div>
      </header>

      <div className="feature-page-content">
        <section className="integrations-mcp-card">
          <McpPanel />
        </section>
      </div>
    </div>
  );
}
