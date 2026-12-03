import { useEffect } from "react";
import { AlertTriangle, Play, SlidersHorizontal, X } from "lucide-react";
import type { SystemMemoryCheck_Serialize } from "../lib/bindings";

interface LowMemoryConfirmModalProps {
  open: boolean;
  instanceName: string;
  check: SystemMemoryCheck_Serialize | null;
  onCancel: () => void;
  onAdjustMemory: () => void;
  onProceed: () => void;
}

function formatMb(mb: number | null): string {
  if (mb == null) return "N/D";
  return `${mb.toLocaleString("pt-BR")} MB`;
}

export function LowMemoryConfirmModal({
  open,
  instanceName,
  check,
  onCancel,
  onAdjustMemory,
  onProceed,
}: LowMemoryConfirmModalProps) {
  useEffect(() => {
    if (!open) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        e.preventDefault();
        onCancel();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onCancel]);

  if (!open || !check) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-xs"
      onClick={onCancel}
    >
      <div
        className="onyx-facet w-full max-w-md overflow-hidden rounded-2xl border border-status-warn/45 bg-onyx-dock shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-3 border-b border-onyx-border px-5 py-4">
          <div className="flex items-center gap-3">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-status-warn/40 bg-status-warn/14 text-status-warn">
              <AlertTriangle size={18} />
            </div>
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-onyx-ink">
                Memoria disponivel baixa
              </h2>
              <p className="truncate text-xs text-onyx-muted">{instanceName}</p>
            </div>
          </div>
          <button
            type="button"
            onClick={onCancel}
            aria-label="Fechar aviso"
            className="cursor-pointer rounded-lg p-1 text-onyx-muted hover:bg-onyx-hover hover:text-onyx-ink"
          >
            <X size={15} />
          </button>
        </div>

        <div className="space-y-4 px-5 py-4">
          <div className="grid grid-cols-3 gap-2">
            <div className="rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2">
              <div className="text-[10px] text-onyx-muted">Configurada</div>
              <div className="font-mono-tech mt-0.5 text-xs font-semibold text-onyx-ink tabular-nums">
                {check.configuredMinMb} - {check.configuredMaxMb} MB
              </div>
            </div>
            <div className="rounded-lg border border-status-warn/35 bg-status-warn/10 px-3 py-2">
              <div className="text-[10px] text-status-warn">Disponivel</div>
              <div className="font-mono-tech mt-0.5 text-xs font-semibold text-status-warn tabular-nums">
                {formatMb(check.availableSystemMb)}
              </div>
            </div>
            <div className="rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2">
              <div className="text-[10px] text-onyx-muted">Total RAM</div>
              <div className="font-mono-tech mt-0.5 text-xs font-semibold text-onyx-secondary tabular-nums">
                {formatMb(check.totalSystemMb)}
              </div>
            </div>
          </div>

          <div className="rounded-xl border border-status-warn/30 bg-status-warn/8 px-3.5 py-2.5 text-xs leading-relaxed text-onyx-secondary">
            {check.message ??
              `A memoria maxima configurada (${check.configuredMaxMb} MB) esta acima do limite seguro para a RAM livre atual.`}
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-onyx-border bg-onyx-canvas/50 px-5 py-3.5">
          <button
            type="button"
            onClick={onAdjustMemory}
            className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-accent/50 hover:text-onyx-accent"
          >
            <SlidersHorizontal size={13} />
            <span>Ajustar memoria</span>
          </button>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onCancel}
              className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
            >
              Cancelar
            </button>
            <button
              type="button"
              onClick={onProceed}
              className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
            >
              <Play size={12} fill="currentColor" strokeWidth={0} />
              <span>Iniciar mesmo assim</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
