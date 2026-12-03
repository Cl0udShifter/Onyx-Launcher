import { useCallback, useEffect, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  Check,
  ChevronLeft,
  ChevronRight,
  Copy,
  Edit3,
  ExternalLink,
  FolderOpen,
  Image as ImageIcon,
  Loader2,
  RefreshCw,
  Trash2,
  X,
} from "lucide-react";
import { api, isTauriRuntime } from "../../lib/api";
import type { InstanceSummary_Serialize, ScreenshotEntry_Serialize } from "../../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../../lib/errors";
import { formatBytes, formatRelativeUtc } from "../../lib/format";
import { ErrorBanner } from "../../components/ErrorBanner";

interface InstanceScreenshotsViewProps {
  instance: InstanceSummary_Serialize;
  onNotify: (
    title: string,
    msg?: string,
    options?: {
      onUndo?: () => void | Promise<void>;
      onCommit?: () => void | Promise<void>;
    },
  ) => void;
}

function getScreenshotSrc(entry: ScreenshotEntry_Serialize): string {
  if (entry.path.startsWith("data:") || entry.path.startsWith("http")) {
    return entry.path;
  }
  return isTauriRuntime() ? convertFileSrc(entry.path) : entry.path;
}

export function InstanceScreenshotsView({
  instance,
  onNotify,
}: InstanceScreenshotsViewProps) {
  const [items, setItems] = useState<ScreenshotEntry_Serialize[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [lightboxIdx, setLightboxIdx] = useState<number | null>(null);
  const [renamingFile, setRenamingFile] = useState<string | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [busyFile, setBusyFile] = useState<string | null>(null);

  const loadScreenshots = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await api.screenshotList(instance.id);
      setItems(list);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoading(false);
    }
  }, [instance.id]);

  useEffect(() => {
    loadScreenshots();
  }, [loadScreenshots]);

  // Lightbox keyboard navigation
  useEffect(() => {
    if (lightboxIdx === null) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setLightboxIdx(null);
      } else if (e.key === "ArrowRight") {
        setLightboxIdx((prev) =>
          prev === null || items.length === 0 ? null : (prev + 1) % items.length,
        );
      } else if (e.key === "ArrowLeft") {
        setLightboxIdx((prev) =>
          prev === null || items.length === 0 ? null : (prev - 1 + items.length) % items.length,
        );
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [lightboxIdx, items.length]);

  async function handleCopy(entry: ScreenshotEntry_Serialize) {
    setBusyFile(entry.fileName);
    setError(null);
    try {
      await api.screenshotCopyToClipboard(instance.id, entry.fileName);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyFile(null);
    }
  }

  async function handleRename(entry: ScreenshotEntry_Serialize) {
    const trimmed = renameValue.trim();
    if (!trimmed || trimmed === entry.fileName) {
      setRenamingFile(null);
      return;
    }
    setBusyFile(entry.fileName);
    setError(null);
    try {
      const updated = await api.screenshotRename(instance.id, entry.fileName, trimmed);
      setItems((prev) => prev.map((s) => (s.fileName === entry.fileName ? updated : s)));
      setRenamingFile(null);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyFile(null);
    }
  }

  async function handleDelete(entry: ScreenshotEntry_Serialize) {
    setError(null);
    setItems((prev) => {
      const next = prev.filter((s) => s.fileName !== entry.fileName);
      if (lightboxIdx !== null) {
        if (next.length === 0) setLightboxIdx(null);
        else if (lightboxIdx >= next.length) setLightboxIdx(next.length - 1);
      }
      return next;
    });
    onNotify("Captura removida", entry.fileName, {
      onUndo: () => {
        setItems((prev) =>
          prev.some((s) => s.fileName === entry.fileName) ? prev : [entry, ...prev],
        );
      },
      onCommit: async () => {
        try {
          await api.screenshotDelete(instance.id, entry.fileName, true);
        } catch (err) {
          setError(normalizeCoreError(err));
          loadScreenshots();
        }
      },
    });
  }

  const activeLightbox = lightboxIdx !== null ? items[lightboxIdx] ?? null : null;

  return (
    <div className="mx-auto flex w-full max-w-6xl flex-col gap-4 p-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-sm font-semibold text-onyx-ink">Capturas de Tela</h2>
          <p className="text-xs text-onyx-muted">
            Galeria local de <span className="font-mono-tech">screenshots/</span> ({items.length}{" "}
            imagens).
          </p>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={loadScreenshots}
            disabled={loading}
            className="anim-btn inline-flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
            title="Atualizar galeria"
          >
            <RefreshCw size={14} className={loading ? "spin-fast" : ""} />
          </button>
          <button
            type="button"
            onClick={() => api.screenshotOpenFolder(instance.id).catch(() => {})}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
          >
            <FolderOpen size={14} />
            <span>Abrir Pasta</span>
          </button>
        </div>
      </div>

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {loading ? (
        <div className="flex h-48 items-center justify-center text-xs text-onyx-muted">
          <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
          Carregando capturas...
        </div>
      ) : items.length === 0 ? (
        <div className="flex flex-col items-center justify-center gap-3 rounded-2xl border border-dashed border-onyx-border bg-onyx-surface/50 py-14 text-center">
          <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-onyx-border bg-onyx-surface text-onyx-accent">
            <ImageIcon size={22} />
          </div>
          <div className="space-y-1">
            <p className="text-sm font-semibold text-onyx-ink">Nenhuma captura de tela</p>
            <p className="text-xs text-onyx-muted">
              Pressione F2 dentro do Minecraft para registrar capturas nesta instância.
            </p>
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
          {items.map((entry, idx) => (
            <div
              key={entry.fileName}
              style={{ animationDelay: `${Math.min(idx, 9) * 20}ms` }}
              className="stagger-in onyx-card onyx-facet group overflow-hidden rounded-xl border border-onyx-border bg-onyx-surface"
            >
              <button
                type="button"
                onClick={() => setLightboxIdx(idx)}
                className="relative block aspect-video w-full cursor-pointer overflow-hidden bg-onyx-canvas"
              >
                <img
                  src={getScreenshotSrc(entry)}
                  alt={entry.fileName}
                  loading="lazy"
                  className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.03]"
                />
                {entry.width && entry.height ? (
                  <span className="font-mono-tech absolute bottom-2 right-2 rounded-md border border-onyx-border bg-onyx-canvas/85 px-1.5 py-0.5 text-[10px] text-onyx-ink">
                    {entry.width}x{entry.height}
                  </span>
                ) : null}
              </button>

              <div className="space-y-2 p-3">
                {renamingFile === entry.fileName ? (
                  <div className="flex items-center gap-1.5">
                    <input
                      type="text"
                      value={renameValue}
                      onChange={(e) => setRenameValue(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") handleRename(entry);
                        if (e.key === "Escape") setRenamingFile(null);
                      }}
                      autoFocus
                      className="font-mono-tech h-7 min-w-0 flex-1 rounded-md border border-onyx-accent/60 bg-onyx-canvas px-2 text-[11px] text-onyx-ink focus:outline-none"
                    />
                    <button
                      type="button"
                      onClick={() => handleRename(entry)}
                      className="inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md bg-onyx-accent text-onyx-on-accent"
                    >
                      <Check size={12} />
                    </button>
                    <button
                      type="button"
                      onClick={() => setRenamingFile(null)}
                      className="inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-onyx-border text-onyx-secondary"
                    >
                      <X size={12} />
                    </button>
                  </div>
                ) : (
                  <div className="font-mono-tech truncate text-xs font-medium text-onyx-ink">
                    {entry.fileName}
                  </div>
                )}

                <div className="flex items-center justify-between gap-2">
                  <span className="font-mono-tech text-[11px] text-onyx-muted">
                    {formatBytes(entry.sizeBytes)} · {formatRelativeUtc(entry.modifiedAtUtc)}
                  </span>
                  <div className="flex items-center gap-1">
                    <button
                      type="button"
                      disabled={busyFile === entry.fileName}
                      onClick={() => handleCopy(entry)}
                      title="Copiar para area de transferencia"
                      className="anim-btn inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-accent"
                    >
                      <Copy size={12} />
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setRenamingFile(entry.fileName);
                        setRenameValue(entry.fileName);
                      }}
                      title="Renomear"
                      className="anim-btn inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
                    >
                      <Edit3 size={12} />
                    </button>
                    <button
                      type="button"
                      onClick={() => api.screenshotOpenFile(instance.id, entry.fileName).catch(() => {})}
                      title="Abrir no visualizador do sistema"
                      className="anim-btn inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
                    >
                      <ExternalLink size={12} />
                    </button>
                    <button
                      type="button"
                      disabled={busyFile === entry.fileName}
                      onClick={() => handleDelete(entry)}
                      title="Excluir captura"
                      className="anim-btn inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger"
                    >
                      <Trash2 size={12} />
                    </button>
                  </div>
                </div>
              </div>
            </div>
          ))}
        </div>
      )}

      {/* Lightbox Overlay */}
      {activeLightbox ? (
        <div
          role="dialog"
          aria-modal="true"
          aria-label={activeLightbox.fileName}
          onClick={() => setLightboxIdx(null)}
          className="fixed inset-0 z-50 flex flex-col items-center justify-center bg-black/85 p-6 backdrop-blur-sm"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="modal-pop relative flex max-h-[90vh] max-w-[92vw] flex-col overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl"
          >
            <div className="flex items-center justify-between gap-4 border-b border-onyx-border px-4 py-2.5">
              <div className="min-w-0">
                <span className="font-mono-tech truncate text-xs font-semibold text-onyx-ink">
                  {activeLightbox.fileName}
                </span>
                {activeLightbox.width && activeLightbox.height ? (
                  <span className="font-mono-tech ml-2 text-[11px] text-onyx-muted">
                    {activeLightbox.width}x{activeLightbox.height} ·{" "}
                    {formatBytes(activeLightbox.sizeBytes)}
                  </span>
                ) : null}
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => handleCopy(activeLightbox)}
                  className="anim-btn inline-flex h-7 cursor-pointer items-center gap-1 rounded-md border border-onyx-border bg-onyx-surface px-2.5 text-xs text-onyx-secondary hover:text-onyx-accent"
                >
                  <Copy size={12} />
                  <span>Copiar</span>
                </button>
                <button
                  type="button"
                  onClick={() => setLightboxIdx(null)}
                  className="anim-btn inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-onyx-border bg-onyx-surface text-onyx-secondary hover:text-onyx-ink"
                >
                  <X size={14} />
                </button>
              </div>
            </div>

            <div className="relative flex min-h-0 flex-1 items-center justify-center bg-black p-2">
              <img
                src={getScreenshotSrc(activeLightbox)}
                alt={activeLightbox.fileName}
                className="max-h-[75vh] max-w-[86vw] object-contain"
              />
              {items.length > 1 ? (
                <>
                  <button
                    type="button"
                    onClick={() =>
                      setLightboxIdx((prev) =>
                        prev === null ? 0 : (prev - 1 + items.length) % items.length,
                      )
                    }
                    aria-label="Anterior"
                    className="anim-btn absolute left-3 top-1/2 -translate-y-1/2 cursor-pointer rounded-xl border border-onyx-border bg-onyx-dock/90 p-2 text-onyx-ink hover:border-onyx-accent/60 hover:text-onyx-accent"
                  >
                    <ChevronLeft size={18} />
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      setLightboxIdx((prev) => (prev === null ? 0 : (prev + 1) % items.length))
                    }
                    aria-label="Próxima"
                    className="anim-btn absolute right-3 top-1/2 -translate-y-1/2 cursor-pointer rounded-xl border border-onyx-border bg-onyx-dock/90 p-2 text-onyx-ink hover:border-onyx-accent/60 hover:text-onyx-accent"
                  >
                    <ChevronRight size={18} />
                  </button>
                </>
              ) : null}
            </div>
          </div>
        </div>
      ) : null}
    </div>
  );
}
