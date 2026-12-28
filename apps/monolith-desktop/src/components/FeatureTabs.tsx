import { useRef, type ReactNode, type KeyboardEvent } from "react";
import { cn } from "../lib/utils";

export type FeatureTab = {
  id: string;
  label: ReactNode;
  count?: number;
};

type FeatureTabsProps = {
  tabs: FeatureTab[];
  active: string;
  onChange: (id: string) => void;
  ariaLabel?: string;
  className?: string;
  idPrefix?: string;
};

/**
 * A small, dependency-free roving-tab implementation shared by feature pages.
 * Arrow/Home/End move focus and selection together, while inactive tabs stay
 * out of the normal Tab order.
 */
export function FeatureTabs({ tabs, active, onChange, ariaLabel, className, idPrefix = "feature-tab" }: FeatureTabsProps) {
  const refs = useRef<Record<string, HTMLButtonElement | null>>({});

  const focusTab = (id: string) => {
    onChange(id);
    requestAnimationFrame(() => refs.current[id]?.focus());
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>, id: string) => {
    const index = tabs.findIndex((tab) => tab.id === id);
    if (index < 0 || tabs.length < 2) return;
    let nextIndex: number | null = null;
    if (event.key === "ArrowRight" || event.key === "ArrowDown") nextIndex = (index + 1) % tabs.length;
    if (event.key === "ArrowLeft" || event.key === "ArrowUp") nextIndex = (index - 1 + tabs.length) % tabs.length;
    if (event.key === "Home") nextIndex = 0;
    if (event.key === "End") nextIndex = tabs.length - 1;
    if (nextIndex === null) return;
    event.preventDefault();
    focusTab(tabs[nextIndex].id);
  };

  return (
    <div className={cn("feature-tabs", className)} role="tablist" aria-label={ariaLabel}>
      {tabs.map((tab) => (
        <button
          key={tab.id}
          id={`${idPrefix}-${tab.id}`}
          type="button"
          role="tab"
          aria-selected={active === tab.id}
          tabIndex={active === tab.id ? 0 : -1}
          ref={(element) => { refs.current[tab.id] = element; }}
          className={cn(active === tab.id && "is-active")}
          onClick={() => onChange(tab.id)}
          onKeyDown={(event) => handleKeyDown(event, tab.id)}
        >
          {tab.label}
          {tab.count !== undefined && <span>{tab.count}</span>}
        </button>
      ))}
    </div>
  );
}
