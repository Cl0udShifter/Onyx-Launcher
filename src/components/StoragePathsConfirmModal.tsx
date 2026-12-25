import { useEffect } from "react";
import {
  AlertTriangle,
  ArrowRight,
  FolderInput,
  FolderSync,
  Loader2,
  X,
} from "lucide-react";
import type {
  StorageCategoryKind,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import type { ParsedCoreError } from "../lib/errors";
import { formatBytes } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";

export interface StoragePathChangeItem {
  kind: StorageCategoryKind;
  label: string;
  fromPath: string;
  toPath: string;
}

interface StoragePathsConfirmModalProps {
  open: boolean;
  changes: StoragePathChangeItem[];
  moveExisting: boolean;
  onChangeMoveExisting: (value: boolean) => void;
  applying: boolean;
  progress: TaskProgressEvent_Serialize | null;
  error: ParsedCoreError | null;
  onDismissError: () => void;
  onCancel: () => void;
  onAbortMigration: () => void;
  onConfirm: () => void;
}

export function StoragePathsConfirmModal({
  open,
  changes,
  moveExisting,
  onChangeMoveExisting,
  applying,
  progress,
  error,
  onDismissError,
  onCancel,
  onAbortMigration,
  onConfirm,
}: StoragePathsConfirmModalProps) {
  useEffect(() => {
    if (!open || applying) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.preventDefault();
        onCancel();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, applying, onCancel]);

  if (!open) return null;

  const progressPct =
    progress && progress.total && progress.total > 0 && progress.current !== null
      ? Math.min(100, Math.max(0, Math.round((progress.current / progress.total) * 100)))
      : null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-xs"
      onClick={() => {
        if (!applying) onCancel();
      }}
    >
      <div
        className="onyx-facet modal-pop w-full max-w-xl overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-3 border-b border-onyx-border px-5 py-4">
          <div className="flex items-center gap-3">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
              <FolderSync size={18} />
            </div>
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-onyx-ink">
                Confirmar alteração de diretórios
              </h2>
              <p className="text-xs text-onyx-muted">
                {changes.length}{" "}
                {changes.length === 1 ? "diretório será alterado" : "diretórios serão alterados"}
              </p>
            </div>
          </div>
          <button
            type="button"
            disabled={applying}
            onClick={onCancel}
            aria-label="Fechar confirmação"
            className="cursor-pointer rounded-lg p-1 text-onyx-muted hover:bg-onyx-hover hover:text-onyx-ink disabled:cursor-not-allowed disabled:opacity-40"
          >
            <X size={15} />
          </button>
        </div>

        <div className="space-y-4 px-5 py-4">
          {error ? <ErrorBanner error={error} onDismiss={onDismissError} /> : null}

          {/* Summary of changed directories */}
          <div className="max-h-44 space-y-2 overflow-y-auto pr-1">
            {changes.map((item) => (
              <div
                key={item.kind}
                className="rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2"
              >
                <div className="text-[11px] font-semibold text-onyx-ink">{item.label}</div>
                <div className="font-mono-tech mt-1 flex flex-wrap items-center gap-1.5 text-[11px] leading-snug">
                  <span className="break-all text-onyx-muted">{item.fromPath}</span>
                  <ArrowRight size={11} className="shrink-0 text-onyx-accent" />
                  <span className="break-all text-onyx-ink">{item.toPath}</span>
                </div>
              </div>
            ))}
          </div>

          {/* Mode choice: Move existing vs Point only */}
          <div className="space-y-2">
            <div className="text-xs font-medium text-onyx-secondary">
              O que fazer com os arquivos atuais?
            </div>

            <label
              className={`flex cursor-pointer items-start gap-3 rounded-xl border px-3.5 py-3 transition-colors ${
                moveExisting
                  ? "border-onyx-accent/55 bg-onyx-accent/10"
                  : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
              } ${applying ? "pointer-events-none opacity-60" : ""}`}
            >
              <input
                type="radio"
                name="storageMoveMode"
                checked={moveExisting}
                disabled={applying}
                onChange={() => onChangeMoveExisting(true)}
                className="mt-0.5 shrink-0"
              />
              <div className="min-w-0 flex-1">
                <div className="text-xs font-semibold text-onyx-ink">
                  Mover arquivos existentes
                </div>
                <div className="mt-0.5 text-[11px] leading-relaxed text-onyx-secondary">
                  Transfere os arquivos atuais para o novo local (rename instantâneo no mesmo disco
                  ou cópia com progresso entre volumes). A pasta de destino deve estar vazia ou não
                  existir.
                </div>
              </div>
            </label>

            <label
              className={`flex cursor-pointer items-start gap-3 rounded-xl border px-3.5 py-3 transition-colors ${
                !moveExisting
                  ? "border-onyx-accent/55 bg-onyx-accent/10"
                  : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
              } ${applying ? "pointer-events-none opacity-60" : ""}`}
            >
              <input
                type="radio"
                name="storageMoveMode"
                checked={!moveExisting}
                disabled={applying}
                onChange={() => onChangeMoveExisting(false)}
                className="mt-0.5 shrink-0"
              />
              <div className="min-w-0 flex-1">
                <div className="text-xs font-semibold text-onyx-ink">
                  Apenas apontar para a nova pasta
                </div>
                <div className="mt-0.5 text-[11px] leading-relaxed text-onyx-secondary">
                  Altera os caminhos imediatamente sem mover arquivos. Útil para apontar para uma
                  pasta que já possui instâncias, bibliotecas ou assets.
                </div>
              </div>
            </label>
          </div>

          {!moveExisting && !applying ? (
            <div className="flex items-start gap-2 rounded-lg border border-status-warn/35 bg-status-warn/10 px-3 py-2 text-[11px] text-onyx-secondary">
              <AlertTriangle size={13} className="mt-0.5 shrink-0 text-status-warn" />
              <span>
                Os arquivos da pasta anterior permanecerão intactos no disco e não serão exibidos
                até que você os mova ou volte ao caminho anterior.
              </span>
            </div>
          ) : null}

          {/* Live progress bar during migration */}
          {applying ? (
            <div className="space-y-2 rounded-xl border border-onyx-border bg-onyx-canvas px-3.5 py-3">
              <div className="flex items-center justify-between gap-2 text-xs">
                <span className="flex min-w-0 items-center gap-2 text-onyx-ink">
                  <Loader2 size={13} className="spin-fast shrink-0 text-onyx-accent" />
                  <span className="truncate">
                    {progress?.message || "Aplicando diretórios de armazenamento..."}
                  </span>
                </span>
                <span className="font-mono-tech shrink-0 text-[11px] text-onyx-secondary tabular-nums">
                  {progressPct !== null ? `${progressPct}%` : "..."}
                  {progress?.bytesPerSec
                    ? ` · ${formatBytes(progress.bytesPerSec)}/s`
                    : ""}
                </span>
              </div>
              <div className="h-1.5 w-full overflow-hidden rounded-full bg-onyx-surface">
                <div
                  className="h-full bg-onyx-accent transition-transform duration-150"
                  style={{
                    width: "100%",
                    transform: `translateX(${(progressPct ?? 12) - 100}%)`,
                  }}
                />
              </div>
            </div>
          ) : null}
        </div>

        <div className="flex items-center justify-end gap-2 border-t border-onyx-border bg-onyx-canvas/50 px-5 py-3.5">
          {applying ? (
            <button
              type="button"
              onClick={onAbortMigration}
              className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-status-danger/45 bg-status-danger/12 px-3.5 text-xs font-medium text-status-danger hover:bg-status-danger/20"
            >
              <span>Cancelar migração</span>
            </button>
          ) : (
            <>
              <button
                type="button"
                onClick={onCancel}
                className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
              >
                Cancelar
              </button>
              <button
                type="button"
                onClick={onConfirm}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
              >
                <FolderInput size={13} />
                <span>{moveExisting ? "Mover e Aplicar" : "Aplicar caminhos"}</span>
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
