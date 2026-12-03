import type { LoaderKind } from "./bindings";

export function formatPlaytime(secs: number | null | undefined): string {
  if (!secs || secs <= 0) return "0m";
  const hours = Math.floor(secs / 3600);
  const mins = Math.floor((secs % 3600) / 60);
  if (hours > 0) return `${hours}h ${mins.toString().padStart(2, "0")}m`;
  return `${Math.max(1, mins)}m`;
}

export function formatDownloads(count: number | null | undefined): string {
  if (!count) return "0";
  if (count >= 1_000_000) return `${(count / 1_000_000).toFixed(1)}M`;
  if (count >= 1_000) return `${(count / 1_000).toFixed(1)}K`;
  return String(count);
}

export function formatBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let i = 0;
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024;
    i++;
  }
  return `${value >= 100 || i === 0 ? Math.round(value) : value.toFixed(1)} ${units[i]}`;
}

export function formatRelativeUtc(iso: string | null | undefined): string {
  if (!iso) return "Nunca iniciada";
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return iso;
  const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 60) return "Agora há pouco";
  if (diffSec < 3600) return `Há ${Math.floor(diffSec / 60)} min`;
  if (diffSec < 86400) return `Há ${Math.floor(diffSec / 3600)}h`;
  const days = Math.floor(diffSec / 86400);
  if (days === 1) return "Ontem";
  if (days < 30) return `Há ${days} dias`;
  return new Date(ts).toLocaleDateString("pt-BR", { day: "2-digit", month: "short" });
}

export function formatLogTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.slice(11, 19) || "00:00:00";
  return d.toTimeString().slice(0, 8);
}

export interface LoaderMeta {
  label: string;
  color: string;
  bg: string;
}

export function getLoaderMeta(loader: LoaderKind): LoaderMeta {
  switch (loader) {
    case "fabric":
      return { label: "Fabric", color: "#DBD0B4", bg: "rgba(219, 208, 180, 0.12)" };
    case "neoForge":
      return { label: "NeoForge", color: "#F97316", bg: "rgba(249, 115, 22, 0.14)" };
    case "forge":
      return { label: "Forge", color: "#60A5FA", bg: "rgba(96, 165, 250, 0.14)" };
    case "quilt":
      return { label: "Quilt", color: "#C084FC", bg: "rgba(192, 132, 252, 0.14)" };
    case "vanilla":
    default:
      return { label: "Vanilla", color: "#E4E4EE", bg: "rgba(228, 228, 238, 0.10)" };
  }
}

export function createTaskId(prefix = "task"): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) {
    return `${prefix}_${crypto.randomUUID().slice(0, 12)}`;
  }
  return `${prefix}_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

export function toImageDataUri(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith("data:") || trimmed.startsWith("http://") || trimmed.startsWith("https://")) {
    return trimmed;
  }
  return `data:image/png;base64,${trimmed}`;
}
