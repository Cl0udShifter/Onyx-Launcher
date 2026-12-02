import { Flame, Package } from "lucide-react";

interface ProviderBadgeProps {
  provider: string | null | undefined;
}

export function ProviderBadge({ provider }: ProviderBadgeProps) {
  const normalized = provider?.toLowerCase();
  if (normalized === "modrinth") {
    return (
      <span
        title="Origem: Modrinth"
        className="font-mono-tech inline-flex shrink-0 items-center gap-1 rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary"
      >
        <Package size={10} className="text-onyx-accent" />
        <span>Modrinth</span>
      </span>
    );
  }
  if (normalized === "curseforge") {
    return (
      <span
        title="Origem: CurseForge"
        className="font-mono-tech inline-flex shrink-0 items-center gap-1 rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary"
      >
        <Flame size={10} className="text-status-warn" />
        <span>CurseForge</span>
      </span>
    );
  }
  return null;
}
