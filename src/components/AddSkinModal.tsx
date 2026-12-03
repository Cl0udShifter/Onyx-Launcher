import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { Check, FolderOpen, Loader2, Shirt, Upload, X } from "lucide-react";
import { api, isTauriRuntime } from "../lib/api";
import type {
  Account_Serialize,
  LocalSkinEntry,
  SkinPreview,
  SkinVariant,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { toImageDataUri } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";

interface AddSkinModalProps {
  open: boolean;
  account: Account_Serialize | null;
  onClose: () => void;
  onAdded: (entry: LocalSkinEntry, applied: boolean) => void;
}

export function AddSkinModal({
  open,
  account,
  onClose,
  onAdded,
}: AddSkinModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [sourcePath, setSourcePath] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [variant, setVariant] = useState<SkinVariant>("classic");
  const [preview, setPreview] = useState<SkinPreview | null>(null);
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [saving, setSaving] = useState<"library" | "apply" | null>(null);
  const [dragHover, setDragHover] = useState(false);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      setError(null);
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open]);

  const loadPreview = useCallback(async (path: string, nextVariant: SkinVariant) => {
    setError(null);
    setLoadingPreview(true);
    try {
      const res = await api.skinPreviewFile(path, nextVariant);
      setPreview(res);
      setSourcePath(path);
      const fileName = path.split(/[\\/]/).pop() ?? "";
      const baseName = fileName.replace(/\.png$/i, "");
      setName((prev) => (prev.trim() ? prev : baseName));
    } catch (err) {
      setError(normalizeCoreError(err));
      setPreview(null);
      setSourcePath(null);
    } finally {
      setLoadingPreview(false);
    }
  }, []);

  // Re-generate 2D preview when variant changes
  useEffect(() => {
    if (!open || !sourcePath) return;
    let active = true;
    api
      .skinPreviewFile(sourcePath, variant)
      .then((res) => {
        if (active) setPreview(res);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [open, sourcePath, variant]);

  // Native Tauri drag-and-drop for .png
  useEffect(() => {
    if (!open || !isTauriRuntime()) return;
    let unlisten: (() => void) | null = null;
    let active = true;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (!active) return;
        if (event.payload.type === "over" || event.payload.type === "enter") {
          setDragHover(true);
        } else if (event.payload.type === "leave") {
          setDragHover(false);
        } else if (event.payload.type === "drop") {
          setDragHover(false);
          const png = event.payload.paths.find((p) => p.toLowerCase().endsWith(".png"));
          if (png) {
            loadPreview(png, variant);
          } else {
            setError({
              code: "VALIDATION",
              title: "Arquivo inválido",
              message: "Selecione ou arraste uma imagem PNG de skin (64x64 ou 64x32).",
            });
          }
        }
      })
      .then((fn) => {
        if (!active) fn();
        else unlisten = fn;
      })
      .catch(() => {});

    return () => {
      active = false;
      if (unlisten) unlisten();
      setDragHover(false);
    };
  }, [open, variant, loadPreview]);

  async function handlePickPng() {
    if (saving || loadingPreview) return;
    setError(null);
    try {
      const picked = await api.pickSkinFile();
      if (picked) {
        setName("");
        await loadPreview(picked, variant);
      }
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  async function handleSave(applyNow: boolean) {
    if (!sourcePath || !name.trim() || saving) return;
    setError(null);
    setSaving(applyNow ? "apply" : "library");
    try {
      const entry = await api.skinLibraryAdd(name.trim(), sourcePath, variant);
      let applied = false;
      if (applyNow && account) {
        if (account.kind === "msa") {
          await api.accountUploadSkin(account.id, entry.filePath, variant);
        } else {
          await api.accountSetOfflineSkin(account.id, entry.filePath, variant);
        }
        applied = true;
      }
      setSourcePath(null);
      setPreview(null);
      setName("");
      onAdded(entry, applied);
      onClose();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setSaving(null);
    }
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    if (saving) return;
    const dialog = dialogRef.current;
    if (!dialog) return;
    const rect = dialog.getBoundingClientRect();
    const inside =
      e.clientX >= rect.left &&
      e.clientX <= rect.right &&
      e.clientY >= rect.top &&
      e.clientY <= rect.bottom;
    if (!inside) onClose();
  }

  const avatarSrc = toImageDataUri(preview?.avatarBase64);
  const frontSrc = toImageDataUri(preview?.previewFrontBase64);

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="add-skin-title"
      onCancel={(e) => {
        if (saving) e.preventDefault();
      }}
      onClose={() => {
        if (!saving) onClose();
      }}
      onClick={handleBackdropClick}
      className="m-0 mx-auto my-auto w-[min(640px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span className="flex h-8 w-8 items-center justify-center rounded-lg border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
              <Shirt size={16} />
            </span>
            <div>
              <h1 id="add-skin-title" className="text-sm font-semibold text-onyx-ink">
                Adicionar Skin
              </h1>
              <p className="text-xs text-onyx-muted">
                PNG 64x64 ou 64x32 (conversao automatica) com pre-visualizacao 2D
              </p>
            </div>
          </div>
          <button
            type="button"
            disabled={Boolean(saving)}
            onClick={onClose}
            aria-label="Fechar"
            className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink disabled:opacity-40"
          >
            <X size={16} />
          </button>
        </div>

        <div className="space-y-4 p-5">
          {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

          {!preview ? (
            <div
              onClick={handlePickPng}
              role="button"
              tabIndex={0}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  handlePickPng();
                }
              }}
              className={`flex cursor-pointer flex-col items-center justify-center rounded-xl border border-dashed px-6 py-10 text-center transition-colors ${
                dragHover
                  ? "border-onyx-accent bg-onyx-accent/10"
                  : "border-onyx-border-strong bg-onyx-surface/60 hover:border-onyx-accent/60 hover:bg-onyx-hover/60"
              }`}
            >
              <span className="mb-3 flex h-12 w-12 items-center justify-center rounded-xl border border-onyx-border-strong bg-onyx-raised text-onyx-accent">
                {loadingPreview ? (
                  <Loader2 size={22} className="spin-fast" />
                ) : (
                  <Upload size={22} />
                )}
              </span>
              <p className="text-sm font-semibold text-onyx-ink">
                {loadingPreview
                  ? "Validando PNG..."
                  : dragHover
                    ? "Solte o arquivo PNG aqui"
                    : "Arraste um arquivo .png ou clique para escolher"}
              </p>
              <p className="mt-1 text-xs text-onyx-muted">
                Skins antigas 64x32 são convertidas automaticamente para 64x64.
              </p>
              <span className="mt-4 inline-flex items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-dock px-3 py-1.5 text-xs font-medium text-onyx-ink">
                <FolderOpen size={13} />
                Selecionar PNG
              </span>
            </div>
          ) : (
            <div className="grid grid-cols-1 gap-5 sm:grid-cols-12">
              {/* 2D Preview Column */}
              <div className="flex flex-col items-center justify-between rounded-xl border border-onyx-border bg-onyx-canvas/70 p-4 sm:col-span-5">
                <div className="flex w-full items-center justify-between">
                  <span className="text-[11px] font-medium text-onyx-muted">
                    Pré-visualização 2D
                  </span>
                  {avatarSrc ? (
                    <img
                      src={avatarSrc}
                      alt="Rosto 2D"
                      style={{ imageRendering: "pixelated" }}
                      className="h-7 w-7 rounded border border-onyx-border bg-onyx-surface"
                    />
                  ) : null}
                </div>

                {frontSrc ? (
                  <img
                    src={frontSrc}
                    alt="Corpo frontal 2D"
                    style={{ imageRendering: "pixelated" }}
                    className="my-3 h-40 w-auto object-contain"
                  />
                ) : null}

                <div className="flex w-full items-center justify-between gap-2">
                  {preview.convertedFromLegacy ? (
                    <span className="font-mono-tech rounded border border-onyx-accent/45 bg-onyx-accent/14 px-1.5 py-0.5 text-[10px] text-onyx-accent">
                      64x32 -&gt; 64x64
                    </span>
                  ) : (
                    <span className="font-mono-tech text-[10px] text-onyx-muted">64x64 PNG</span>
                  )}
                  <button
                    type="button"
                    onClick={handlePickPng}
                    className="cursor-pointer text-[11px] text-onyx-secondary hover:text-onyx-accent"
                  >
                    Trocar PNG
                  </button>
                </div>
              </div>

              {/* Metadata Column */}
              <div className="flex flex-col justify-center space-y-4 sm:col-span-7">
                <label className="block space-y-1.5">
                  <span className="text-xs font-medium text-onyx-secondary">Nome da skin</span>
                  <input
                    type="text"
                    required
                    autoFocus
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    placeholder="Ex.: Onyx Knight"
                    className="w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-[13px] text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                  />
                </label>

                <div className="space-y-1.5">
                  <span className="text-xs font-medium text-onyx-secondary">
                    Modelo dos bracos
                  </span>
                  <div className="grid grid-cols-2 gap-2">
                    {(
                      [
                        { id: "classic", label: "Classic (Steve)", sub: "Bracos 4px" },
                        { id: "slim", label: "Slim (Alex)", sub: "Bracos 3px" },
                      ] as const
                    ).map((opt) => {
                      const active = variant === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => setVariant(opt.id)}
                          className={`anim-btn cursor-pointer rounded-lg border px-3 py-2 text-left ${
                            active
                              ? "border-onyx-accent bg-onyx-accent/14 text-onyx-ink"
                              : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong"
                          }`}
                        >
                          <div className="text-xs font-semibold">{opt.label}</div>
                          <div className="font-mono-tech text-[10px] text-onyx-muted">
                            {opt.sub}
                          </div>
                        </button>
                      );
                    })}
                  </div>
                </div>
              </div>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex flex-wrap items-center justify-end gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
          <button
            type="button"
            disabled={Boolean(saving)}
            onClick={onClose}
            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink disabled:opacity-50"
          >
            Cancelar
          </button>
          <button
            type="button"
            disabled={!preview || !name.trim() || Boolean(saving)}
            onClick={() => handleSave(false)}
            className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-ink hover:border-onyx-border-strong disabled:opacity-50"
          >
            {saving === "library" ? (
              <Loader2 size={13} className="spin-fast" />
            ) : (
              <Check size={13} />
            )}
            Salvar na Biblioteca
          </button>
          {account ? (
            <button
              type="button"
              disabled={!preview || !name.trim() || Boolean(saving)}
              onClick={() => handleSave(true)}
              className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
            >
              {saving === "apply" ? (
                <Loader2 size={13} className="spin-fast" />
              ) : (
                <Upload size={13} />
              )}
              Salvar e Aplicar Agora
            </button>
          ) : null}
        </div>
      </div>
    </dialog>
  );
}
