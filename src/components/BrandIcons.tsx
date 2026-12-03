import {
  Anchor,
  Blocks,
  BookOpen,
  Castle,
  Cog,
  Compass,
  Cpu,
  Crown,
  Flame,
  FlaskConical,
  Gamepad2,
  Hammer,
  Leaf,
  Map as MapIcon,
  Mountain,
  Pickaxe,
  Rocket,
  Server,
  Skull,
  Sparkles,
  Swords,
  Tent,
  Trees,
  Wand2,
} from "lucide-react";
import type { LoaderKind } from "../lib/bindings";
import { getLoaderMeta } from "../lib/format";

export const INSTANCE_ICON_KEYS = [
  "blocks",
  "pickaxe",
  "sword",
  "compass",
  "map",
  "flame",
  "wand",
  "gear",
  "cpu",
  "trees",
  "castle",
  "tent",
  "skull",
  "crown",
  "flask",
  "book",
  "hammer",
  "rocket",
  "gamepad",
  "server",
  "leaf",
  "sparkles",
  "anchor",
  "mountain",
] as const;

export type InstanceIconKey = (typeof INSTANCE_ICON_KEYS)[number];

export const INSTANCE_ICON_LABELS: Record<InstanceIconKey, string> = {
  blocks: "Blocos / Vanilla",
  pickaxe: "Picareta / Sobrevivência",
  sword: "Espada / PvP",
  compass: "Bússola / Exploração",
  map: "Mapa / Aventura",
  flame: "Chama / Nether",
  wand: "Varinha / Magia",
  gear: "Engrenagem / Tech",
  cpu: "Redstone / Performance",
  trees: "Árvores / Biomas",
  castle: "Castelo / Medieval",
  tent: "Acampamento / Survival",
  skull: "Caveira / Hardcore",
  crown: "Coroa / SMP",
  flask: "Poção / Alquimia",
  book: "Livro / Quests",
  hammer: "Martelo / Forja",
  rocket: "Foguete / Sci-Fi",
  gamepad: "Controle / Minigames",
  server: "Servidor / Multiplayer",
  leaf: "Folha / Cozy",
  sparkles: "Brilho / Shaders",
  anchor: "Âncora / Oceano",
  mountain: "Montanha / Terreno",
};

export function OnyxCrystalLogo({
  size = 22,
  colors,
}: {
  size?: number;
  colors?: {
    ink?: string;
    accent?: string;
    mid?: string;
    rim?: string;
    deep?: string;
  };
}) {
  const ink = colors?.ink ?? "var(--color-onyx-ink)";
  const accent = colors?.accent ?? "var(--color-onyx-accent)";
  const mid = colors?.mid ?? "var(--color-onyx-logo-mid)";
  const rim = colors?.rim ?? "var(--color-onyx-logo-rim)";
  const deep = colors?.deep ?? "var(--color-onyx-logo-deep)";

  return (
    <svg
      width={size}
      height={size}
      viewBox="18 18 92 92"
      fill="none"
      aria-hidden="true"
      className="shrink-0"
    >
      <polygon points="61,22 22,61 61,61" fill={ink} />
      <polygon points="67,22 106,61 67,61" fill={accent} />
      <polygon points="22,67 61,67 61,106" fill={mid} />
      <polygon points="67,67 106,67 67,106" fill={rim} />
      <polygon points="69,69 101.2,69 69,101.2" fill={deep} />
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
    case "pickaxe":
    case "crystal":
      return <Pickaxe {...props} />;
    case "sword":
      return <Swords {...props} />;
    case "compass":
      return <Compass {...props} />;
    case "map":
      return <MapIcon {...props} />;
    case "flame":
      return <Flame {...props} />;
    case "wand":
      return <Wand2 {...props} />;
    case "gear":
      return <Cog {...props} />;
    case "cpu":
      return <Cpu {...props} />;
    case "trees":
      return <Trees {...props} />;
    case "castle":
    case "shield":
      return <Castle {...props} />;
    case "tent":
      return <Tent {...props} />;
    case "skull":
      return <Skull {...props} />;
    case "crown":
      return <Crown {...props} />;
    case "flask":
      return <FlaskConical {...props} />;
    case "book":
      return <BookOpen {...props} />;
    case "hammer":
      return <Hammer {...props} />;
    case "rocket":
      return <Rocket {...props} />;
    case "gamepad":
      return <Gamepad2 {...props} />;
    case "server":
      return <Server {...props} />;
    case "leaf":
      return <Leaf {...props} />;
    case "sparkles":
    case "spark":
      return <Sparkles {...props} />;
    case "anchor":
      return <Anchor {...props} />;
    case "mountain":
      return <Mountain {...props} />;
    case "blocks":
    case "default":
    default:
      return <Blocks {...props} />;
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
        borderColor: `${meta.color}33`,
      }}
    >
      <span className="h-1.5 w-1.5 rounded-full" style={{ backgroundColor: meta.color }} />
      <span>{meta.label}</span>
      {!compact && version ? <span className="opacity-75">{version}</span> : null}
    </span>
  );
}
