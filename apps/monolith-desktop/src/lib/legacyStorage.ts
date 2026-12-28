/**
 * Copy legacy `cor.*` UI state into the Monolith namespace without deleting
 * the source keys. Keeping the source makes downgrade and interrupted
 * upgrades recoverable; all current writers use the new keys.
 */
const KEY_MIGRATIONS: ReadonlyArray<readonly [string, string]> = [
  ["cor.gate.remember", "monolith.gate.remember"],
  ["cor.gate.account", "monolith.gate.account"],
  ["cor.workspacePath", "monolith.workspacePath"],
  ["cor.theme", "monolith.theme"],
  ["cor.agentMode", "monolith.agentMode"],
  ["cor.thinkingEnabled", "monolith.thinkingEnabled"],
  ["cor.thinkingEffort", "monolith.thinkingEffort"],
  ["cor.selectedModelId", "monolith.selectedModelId"],
  ["cor.local.defaultModel", "monolith.local.defaultModel"],
  ["cor.models.catalogFilter", "monolith.models.catalogFilter"],
  ["cor.accent", "monolith.accent"],
  ["cor.locale", "monolith.locale"],
  ["cor.close-behavior.v1", "monolith.close-behavior.v1"],
];

export function migrateLegacyStorage(): void {
  try {
    for (const [legacyKey, currentKey] of KEY_MIGRATIONS) {
      if (localStorage.getItem(currentKey) === null) {
        const legacyValue = localStorage.getItem(legacyKey);
        if (legacyValue !== null) localStorage.setItem(currentKey, legacyValue);
      }
    }
    localStorage.setItem("monolith.storage.migration.v1", "complete");
  } catch {
    // Private browsing or a blocked storage backend must not prevent startup.
  }
}
