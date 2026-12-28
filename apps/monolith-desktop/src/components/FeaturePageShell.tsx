import type { ReactNode } from "react";
import { cn } from "../lib/utils";

export type FeaturePageShellVariant =
  | "catalog"
  | "operational"
  | "master-detail"
  | "settings"
  | "focused"
  | "workspace";

type FeaturePageShellProps = {
  variant: FeaturePageShellVariant;
  children: ReactNode;
};

/** Shared layout primitive for feature pages. Page-specific content owns its inner layout. */
export function FeaturePageShell({ variant, children }: FeaturePageShellProps) {
  return (
    <div className={cn("feature-page-shell", `feature-page-shell-${variant}`)} data-page-shell={variant}>
      {children}
    </div>
  );
}
