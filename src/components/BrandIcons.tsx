import {
  Blocks,
  Cog,
  Compass,
  Flame,
  Gem,
  Shield,
  Sparkles,
  Swords,
} from "lucide-react";
import type { LoaderKind } from "../lib/bindings";
import { getLoaderMeta } from "../lib/format";

export const INSTANCE_ICON_KEYS = [
  "crystal",
  "gear",
  "sword",
  "spark",
  "blocks",
  "compass",
  "flame",
  "shield",
] as const;

export type InstanceIconKey = (typeof INSTANCE_ICON_KEYS)[number];

export function OnyxCrystalLogo({ size = 22 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="18 18 92 92"
      fill="none"
      aria-hidden="true"
      className="shrink-0"
    >
      <polygon points="61,22 22,61 61,61" fill="#F3F3F8" />
      <polygon points="67,22 106,61 67,61" fill="#E0A958" />
      <polygon points="22,67 61,67 61,106" fill="#2A2A3A" />
      <polygon points="67,67 106,67 67,106" fill="#6B512F" />
      <polygon points="69,69 101.2,69 69,101.2" fill="#191924" />
    </svg>
  );
}

export function OnyxPixelWordmark({ className = "" }: { className?: string }) {
  return (
    <span
      className={`select-none tracking-wider text-onyx-ink ${className}`}
      style={{ fontFamily: "var(--font-pixel)", fontSize: "13px", lineHeight: 1 }}
    >
      ONYX
    </span>
  );
}

export function InstanceCrestIcon({
  iconKey,
  size = 18,
  className = "",
}: {
  iconKey: string;
  size?: number;
  className?: string;
}) {
  const props = { size, strokeWidth: 1.75, className: `shrink-0 ${className}` };
  switch (iconKey) {
    case "gear":
      return <Cog {...props} />;
    case "sword":
      return <Swords {...props} />;
    case "spark":
      return <Sparkles {...props} />;
    case "blocks":
      return <Blocks {...props} />;
    case "compass":
      return <Compass {...props} />;
    case "flame":
      return <Flame {...props} />;
    case "shield":
      return <Shield {...props} />;
    case "crystal":
    default:
      return <Gem {...props} />;
  }
}

export function LoaderBadge({
  loader,
  version,
  compact = false,
}: {
  loader: LoaderKind;
  version?: string | null;
  compact?: boolean;
}) {
  const meta = getLoaderMeta(loader);
  return (
    <span
      className="font-mono-tech inline-flex items-center gap-1.5 rounded-md border px-1.5 py-0.5 text-[11px] leading-none"
      style={{
        color: meta.color,
        backgroundColor: meta.bg,
        borderColor: "rgba(255,255,255,0.08)",
      }}
    >
      <span
        className="h-1.5 w-1.5 shrink-0 rounded-[2px]"
        style={{ backgroundColor: meta.color }}
        aria-hidden="true"
      />
      <span>{meta.label}</span>
      {!compact && version ? (
        <span className="opacity-80">{version}</span>
      ) : null}
    </span>
  );
}
