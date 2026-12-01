import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  Download,
  Layers,
  Loader2,
  Package,
  PowerOff,
  Sparkles,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  ModConflictDirection,
  ModInstallAnalysis_Serialize,
  ResolvedDependencyItem_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { ErrorBanner } from "./ErrorBanner";

interface ModInstallReviewModalProps {
  open: boolean;
  instanceId: string;
  instanceRunning: boolean;
  analysis: ModInstallAnalysis_Serialize | null;
  onClose: () => void;
  onConfirm: (selectedOptionals: ResolvedDependencyItem_Serialize[]) => void | Promise<void>;
  onModsChanged: () => void;
}

const DIRECTION_LABELS: Record<ModConflictDirection, string> = {
  incomingDeclaresIncompatible: "Este mod declara incompatibilidade",
  installedDeclaresIncompatible: "Mod instalado declara incompatibilidade",
  mutual: "Incompatibilidade mutua",
};

export function ModInstallReviewModal({
  open,
  instanceId,
  instanceRunning,
  analysis,
  onClose,
  onConfirm,
  onModsChanged,
}: ModInstallReviewModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [selectedOptionalIds, setSelectedOptionalIds] = useState<Set<string>>(new Set());
  const [disabledContentIds, setDisabledContentIds] = useState<Set<string>>(new Set());
  const [busyConflictId, setBusyConflictId] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      setError(null);
      setSelectedOptionalIds(new Set());
      setDisabledContentIds(new Set());
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open, analysis?.versionId]);

  const installableOptionals = useMemo(
    () => (analysis?.optionalDependencies ?? []).filter((d) => !d.alreadyInstalled),
    [analysis?.optionalDependencies],
  );

  const pendingRequired = useMemo(
    () =>
      (analysis?.requiredDependencies ?? []).filter(
        (d) => !d.alreadyInstalled || d.disabledInInstance,
      ),
    [analysis?.requiredDependencies],
  );

  const unresolvedConflicts = useMemo(() => {
    if (!analysis) return [];
    return analysis.conflicts.filter((c) => {
      if (!c.targetEnabled) return false;
      if (c.targetContentId && disabledContentIds.has(c.targetContentId)) return false;
      return true;
    });
  }, [analysis, disabledContentIds]);

  async function handleDisableConflict(contentId: string) {
    if (instanceRunning || busyConflictId) return;
    setBusyConflictId(contentId);
    setError(null);
    try {
      await api.contentToggleMod(instanceId, contentId, false);
      setDisabledContentIds((prev) => new Set(prev).add(contentId));
      onModsChanged();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyConflictId(null);
    }
  }

  function toggleOptional(projectId: string) {
    setSelectedOptionalIds((prev) => {
      const next = new Set(prev);
      if (next.has(projectId)) next.delete(projectId);
      else next.add(projectId);
      return next;
    });
  }

  async function handleConfirm() {
    if (!analysis || confirming) return;
    setConfirming(true);
    setError(null);
    try {
      const chosen = installableOptionals.filter((d) => selectedOptionalIds.has(d.projectId));
      await onConfirm(chosen);
      onClose();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setConfirming(false);
    }
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    if (confirming) return;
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

  const hasUnresolvedConflicts = unresolvedConflicts.length > 0;

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="install-review-title"
      onCancel={(e) => {
        if (confirming) e.preventDefault();
      }}
      onClose={() => {
        if (!confirming) onClose();
      }}
      onClick={handleBackdropClick}
      className="m-0 mx-auto my-auto w-[min(620px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span
              className={`flex h-8 w-8 items-center justify-center rounded-lg border ${
                hasUnresolvedConflicts
                  ? "border-status-danger/45 bg-status-danger/14 text-status-danger"
                  : "border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent"
              }`}
            >
              {hasUnresolvedConflicts ? <AlertTriangle size={16} /> : <Layers size={16} />}
            </span>
            <div className="min-w-0">
              <h1
                id="install-review-title"
                className="truncate text-sm font-semibold text-onyx-ink"
              >
                Revisar instalacao: {analysis?.title ?? ""}
              </h1>
              {analysis ? (
                <p className="font-mono-tech text-[11px] text-onyx-muted">
                  v{analysis.versionNumber}
                </p>
              ) : null}
            </div>
          </div>
          <button
            type="button"
            disabled={confirming}
            onClick={onClose}
            aria-label="Fechar"
            className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink disabled:opacity-40"
          >
            <X size={16} />
          </button>
        </div>

        {/* Body */}
        <div className="max-h-[64vh] space-y-4 overflow-y-auto p-5">
          {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

          {/* Conflicts Section */}
          {analysis && analysis.conflicts.length > 0 ? (
            <section className="space-y-2">
              <div className="flex items-center justify-between">
                <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-status-danger">
                  <AlertTriangle size={13} />
                  Conflitos incompativeis ({unresolvedConflicts.length} ativo
                  {unresolvedConflicts.length === 1 ? "" : "s"})
                </span>
              </div>
              <div className="space-y-2">
                {analysis.conflicts.map((conflict) => {
                  const isDisabledNow =
                    !conflict.targetEnabled ||
                    Boolean(
                      conflict.targetContentId &&
                        disabledContentIds.has(conflict.targetContentId),
                    );
                  const isBusy =
                    Boolean(conflict.targetContentId) &&
                    busyConflictId === conflict.targetContentId;
                  return (
                    <div
                      key={`${conflict.sourceProjectId}:${conflict.targetProjectId}`}
                      className={`flex flex-wrap items-center justify-between gap-2 rounded-xl border px-3.5 py-2.5 ${
                        isDisabledNow
                          ? "border-onyx-border bg-onyx-surface/60"
                          : "border-status-danger/40 bg-status-danger/10"
                      }`}
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2 text-xs font-semibold text-onyx-ink">
                          <span className="truncate">{conflict.targetName}</span>
                          {isDisabledNow ? (
                            <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-muted">
                              Desativado
                            </span>
                          ) : null}
                        </div>
                        <p className="mt-0.5 text-[11px] text-onyx-secondary">
                          {DIRECTION_LABELS[conflict.direction]}
                        </p>
                      </div>

                      {!isDisabledNow && conflict.targetContentId ? (
                        <button
                          type="button"
                          disabled={instanceRunning || Boolean(busyConflictId)}
                          onClick={() => handleDisableConflict(conflict.targetContentId!)}
                          className="anim-btn inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-status-danger/50 bg-status-danger/15 px-2.5 py-1.5 text-[11px] font-semibold text-status-danger hover:bg-status-danger/25 disabled:opacity-50"
                        >
                          {isBusy ? (
                            <Loader2 size={11} className="spin-fast" />
                          ) : (
                            <PowerOff size={11} />
                          )}
                          Desativar conflitante
                        </button>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            </section>
          ) : null}

          {/* Pending Required Dependencies */}
          {pendingRequired.length > 0 ? (
            <section className="space-y-2">
              <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-onyx-ink">
                <Package size={13} className="text-onyx-accent" />
                Dependencias obrigatorias incluidas ({pendingRequired.length})
              </div>
              <div className="space-y-1.5">
                {pendingRequired.map((dep) => (
                  <div
                    key={dep.projectId}
                    className="flex items-center justify-between gap-2 rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-xs"
                  >
                    <div className="flex min-w-0 items-center gap-2.5">
                      {dep.iconUrl ? (
                        <img
                          src={dep.iconUrl}
                          alt=""
                          className="h-7 w-7 shrink-0 rounded-md border border-onyx-border bg-onyx-raised object-cover"
                        />
                      ) : (
                        <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-onyx-border bg-onyx-raised text-onyx-muted">
                          <Package size={13} />
                        </span>
                      )}
                      <div className="min-w-0">
                        <div className="truncate font-medium text-onyx-ink">{dep.title}</div>
                        {dep.versionNumber ? (
                          <div className="font-mono-tech text-[10px] text-onyx-muted">
                            {dep.versionNumber}
                          </div>
                        ) : null}
                      </div>
                    </div>
                    <span className="font-mono-tech shrink-0 rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                      {dep.disabledInInstance ? "Desativada" : "Auto-instalar"}
                    </span>
                  </div>
                ))}
              </div>
            </section>
          ) : null}

          {/* Optional Dependencies Recommendations */}
          {installableOptionals.length > 0 ? (
            <section className="space-y-2">
              <div className="flex items-center justify-between">
                <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-onyx-ink">
                  <Sparkles size={13} className="text-onyx-accent" />
                  Dependencias opcionais recomendadas ({installableOptionals.length})
                </span>
                <span className="text-[11px] text-onyx-muted">Opcional</span>
              </div>
              <div className="space-y-1.5">
                {installableOptionals.map((dep) => {
                  const checked = selectedOptionalIds.has(dep.projectId);
                  return (
                    <label
                      key={dep.projectId}
                      className={`flex cursor-pointer items-center justify-between gap-3 rounded-xl border px-3 py-2.5 transition-colors ${
                        checked
                          ? "border-onyx-accent/55 bg-onyx-accent/10"
                          : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
                      }`}
                    >
                      <span className="flex min-w-0 items-center gap-2.5">
                        <span
                          className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${
                            checked
                              ? "border-onyx-accent bg-onyx-accent text-onyx-on-accent"
                              : "border-onyx-border-strong bg-onyx-canvas"
                          }`}
                        >
                          {checked ? <Check size={11} strokeWidth={2.5} /> : null}
                        </span>
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={() => toggleOptional(dep.projectId)}
                          className="sr-only"
                        />
                        {dep.iconUrl ? (
                          <img
                            src={dep.iconUrl}
                            alt=""
                            className="h-8 w-8 shrink-0 rounded-lg border border-onyx-border bg-onyx-raised object-cover"
                          />
                        ) : (
                          <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-onyx-muted">
                            <Package size={14} />
                          </span>
                        )}
                        <span className="min-w-0">
                          <span className="block truncate text-xs font-semibold text-onyx-ink">
                            {dep.title}
                          </span>
                          <span className="block truncate text-[11px] text-onyx-secondary">
                            {dep.description}
                          </span>
                        </span>
                      </span>
                      {dep.versionNumber ? (
                        <span className="font-mono-tech shrink-0 text-[10px] text-onyx-muted">
                          {dep.versionNumber}
                        </span>
                      ) : null}
                    </label>
                  );
                })}
              </div>
            </section>
          ) : null}
        </div>

        {/* Footer */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
          <span className="text-[11px] text-onyx-muted">
            {selectedOptionalIds.size > 0
              ? `+${selectedOptionalIds.size} opcional(is) selecionada(s)`
              : hasUnresolvedConflicts
                ? "Desative os conflitantes acima ou instale por sua conta."
                : "Pronto para baixar na fila."}
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={confirming}
              onClick={onClose}
              className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink disabled:opacity-50"
            >
              Cancelar
            </button>
            <button
              type="button"
              disabled={confirming}
              onClick={handleConfirm}
              className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-4 py-2 text-xs font-semibold disabled:opacity-50 ${
                hasUnresolvedConflicts
                  ? "border border-status-warn/50 bg-status-warn/20 text-status-warn hover:bg-status-warn/30"
                  : "bg-onyx-accent text-onyx-on-accent hover:bg-onyx-accent-hover"
              }`}
            >
              {confirming ? (
                <Loader2 size={13} className="spin-fast" />
              ) : hasUnresolvedConflicts ? (
                <AlertTriangle size={13} />
              ) : (
                <Download size={13} />
              )}
              {hasUnresolvedConflicts ? "Instalar mesmo assim" : "Confirmar e Baixar"}
            </button>
          </div>
        </div>
      </div>
    </dialog>
  );
}
