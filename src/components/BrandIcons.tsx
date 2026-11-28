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
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden="true"
      className="shrink-0"
    >
      <polygon
        points="12,2 20,7 20,17 12,22 4,17 4,7"
        stroke="#E0A958"
        strokeWidth="1.75"
        fill="rgba(224,169,88,0.10)"
      />
      <polygon
        points="12,5.5 16.5,8.5 16.5,15.5 12,18.5 7.5,15.5 7.5,8.5"
        fill="rgba(243,243,248,0.12)"
      />
      <polyline
        points="4,7 12,12 20,7"
        stroke="#F3F3F8"
        strokeWidth="1.4"
        strokeOpacity="0.85"
      />
      <line
        x1="12"
        y1="12"
        x2="12"
        y2="22"
        stroke="#E0A958"
        strokeWidth="1.4"
      />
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
