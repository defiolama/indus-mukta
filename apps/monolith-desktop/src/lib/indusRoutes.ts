// Keep the persisted provider identity unchanged: Rust uses it to enforce
// the keyless free route. Only the customer-facing label changes.
export const FREE_ROUTE_IDENTITY = "Indus Free";
export const FREE_ROUTE_LABEL = "Indus Varna";
export const FREE_MODEL_LABEL = "IndusVarna - Free model";

export function isFreeRouteName(name: string | null | undefined): boolean {
  return name === FREE_ROUTE_IDENTITY || Boolean(name?.startsWith(FREE_ROUTE_IDENTITY + " · "));
}

export function routeDisplayName(name: string): string;
export function routeDisplayName(name: string | null | undefined): string | undefined;
export function routeDisplayName(name: string | null | undefined): string | undefined {
  if (isFreeRouteName(name)) return FREE_ROUTE_LABEL;
  return name ?? undefined;
}

export function routeModelDisplayName(name: string | null | undefined): string | undefined {
  if (isFreeRouteName(name) || name?.startsWith("Indus Varna")) return FREE_MODEL_LABEL;
  return name ?? undefined;
}
