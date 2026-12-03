import { useEffect, useRef, useState } from "react";
import { AlertTriangle, Check, Package, PowerOff, Trash2, X } from "lucide-react";
import type { ModDependentsImpact_Serialize } from "../lib/bindings";
import { toImageDataUri } from "../lib/format";

interface ModDependentsModalProps {
  open: boolean;
  impact: ModDependentsImpact_Serialize | null;
  iconByContentId: Map<string, string | null>;
  onClose: () => void;
  onConfirmOnlyTargets: () => void;
  onConfirmWithDependents: (selectedDependentIds: string[]) => void;
}

export function ModDependentsModal({
  open,
  impact,
  iconByContentId,
  onClose,
  onConfirmOnlyTargets,
  onConfirmWithDependents,
}: ModDependentsModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [selectedDepIds, setSelectedDepIds] = useState<Set<string>>(new Set());

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && impact) {
      setSelectedDepIds(new Set(impact.dependents.map((d) => d.contentId)));
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open, impact]);

  function toggleDep(contentId: string) {
    setSelectedDepIds((prev) => {
      const next = new Set(prev);
      if (next.has(contentId)) next.delete(contentId);
      else next.add(contentId);
      return next;
    });
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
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

  if (!impact) {
    return <dialog ref={dialogRef} className="hidden" />;
  }

  const isRemove = impact.action === "remove";
  const verb = isRemove ? "Remover" : "Desativar";
  const targetLabel =
    impact.targetNames.length === 1
      ? impact.targetNames[0]
      : `${impact.targetNames.length} mods selecionados`;
  const totalSelectedCount = impact.targetContentIds.length + selectedDepIds.size;

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="mod-dependents-title"
      onClose={onClose}
      onClick={handleBackdropClick}
      className="m-0 mx-auto my-auto w-[min(580px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span
              className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border ${
                isRemove
                  ? "border-status-danger/45 bg-status-danger/14 text-status-danger"
                  : "border-status-warn/45 bg-status-warn/14 text-status-warn"
              }`}
            >
              <AlertTriangle size={16} />
            </span>
            <div className="min-w-0">
              <h1
                id="mod-dependents-title"
                className="truncate text-sm font-semibold text-onyx-ink"
              >
                {verb} mod com dependentes
              </h1>
              <p className="truncate text-xs text-onyx-muted">
                Outros mods precisam de <span className="text-onyx-secondary">{targetLabel}</span> para funcionar.
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Fechar"
            className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink"
          >
            <X size={16} />
          </button>
        </div>

        {/* Body */}
        <div className="max-h-[58vh] space-y-3 overflow-y-auto p-5">
          <div className="flex items-center justify-between text-xs">
            <span className="font-medium text-onyx-secondary">
              Dependentes afetados ({impact.dependents.length})
            </span>
            <div className="flex items-center gap-3 text-[11px]">
              <button
                type="button"
                onClick={() =>
                  setSelectedDepIds(new Set(impact.dependents.map((d) => d.contentId)))
                }
                className="cursor-pointer text-onyx-secondary hover:text-onyx-accent"
              >
                Marcar todos
              </button>
              <button
                type="button"
                onClick={() => setSelectedDepIds(new Set())}
                className="cursor-pointer text-onyx-secondary hover:text-onyx-accent"
              >
                Desmarcar todos
              </button>
            </div>
          </div>

          <div className="space-y-1.5">
            {impact.dependents.map((dep) => {
              const checked = selectedDepIds.has(dep.contentId);
              const iconSrc = toImageDataUri(
                dep.iconBase64 ?? iconByContentId.get(dep.contentId) ?? null,
              );
              return (
                <label
                  key={dep.contentId}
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
                      onChange={() => toggleDep(dep.contentId)}
                      className="sr-only"
                    />
                    {iconSrc ? (
                      <img
                        src={iconSrc}
                        alt=""
                        className="h-8 w-8 shrink-0 rounded-lg border border-onyx-border bg-onyx-raised object-cover"
                      />
                    ) : (
                      <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-onyx-muted">
                        <Package size={14} />
                      </span>
                    )}
                    <span className="min-w-0">
                      <span className="flex items-center gap-1.5">
                        <span className="truncate text-xs font-semibold text-onyx-ink">
                          {dep.name}
                        </span>
                        {!dep.enabled ? (
                          <span className="font-mono-tech shrink-0 rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-muted">
                            Desativado
                          </span>
                        ) : null}
                      </span>
                      <span className="block truncate text-[11px] text-onyx-secondary">
                        {dep.direct
                          ? `Depende diretamente de ${dep.viaName}`
                          : `Dependência indireta via ${dep.viaName}`}
                      </span>
                    </span>
                  </span>

                  <span
                    className={`font-mono-tech shrink-0 rounded border px-1.5 py-0.5 text-[10px] ${
                      dep.direct
                        ? "border-onyx-accent/40 bg-onyx-accent/12 text-onyx-accent"
                        : "border-onyx-border bg-onyx-canvas text-onyx-muted"
                    }`}
                  >
                    {dep.direct ? "Direta" : "Indireta"}
                  </span>
                </label>
              );
            })}
          </div>
        </div>

        {/* Footer */}
        <div className="flex flex-wrap items-center justify-end gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
          <button
            type="button"
            onClick={onClose}
            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink"
          >
            Cancelar
          </button>
          <button
            type="button"
            onClick={onConfirmOnlyTargets}
            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-xs font-medium text-onyx-ink hover:border-onyx-border-strong"
          >
            {impact.targetNames.length === 1
              ? `Apenas ${impact.targetNames[0]}`
              : `Apenas os selecionados (${impact.targetContentIds.length})`}
          </button>
          <button
            type="button"
            disabled={selectedDepIds.size === 0}
            onClick={() => onConfirmWithDependents(Array.from(selectedDepIds))}
            className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3.5 py-2 text-xs font-semibold disabled:opacity-45 ${
              isRemove
                ? "bg-status-danger text-white hover:bg-status-danger/90"
                : "bg-onyx-accent text-onyx-on-accent hover:bg-onyx-accent-hover"
            }`}
          >
            {isRemove ? <Trash2 size={13} /> : <PowerOff size={13} />}
            {`${verb} tudo (${totalSelectedCount})`}
          </button>
        </div>
      </div>
    </dialog>
  );
}
