import { AlertTriangle, CheckCircle2, Info, RotateCcw, X } from "lucide-react";
import type { RecoveryAction } from "../lib/errors";

export interface ToastItem {
  id: string;
  tone: "info" | "success" | "warn" | "error";
  title: string;
  message?: string;
  recovery?: RecoveryAction;
  undoLabel?: string;
  onUndo?: () => void | Promise<void>;
}

interface ToastHostProps {
  toasts: ToastItem[];
  onDismiss: (id: string) => void;
  onUndo: (id: string) => void;
  onRecover: (action: RecoveryAction) => void;
}

export function ToastHost({ toasts, onDismiss, onUndo, onRecover }: ToastHostProps) {
  if (toasts.length === 0) return null;

  return (
    <div
      aria-live="polite"
      className="pointer-events-none fixed bottom-4 right-4 z-50 flex w-[min(360px,90vw)] flex-col gap-2"
    >
      {toasts.map((toast) => (
        <div
          key={toast.id}
          className={`stagger-in onyx-facet pointer-events-auto flex items-start justify-between gap-2.5 rounded-xl border p-3 shadow-2xl ${
            toast.tone === "error"
              ? "border-status-danger/45 bg-onyx-dock"
              : toast.tone === "warn"
                ? "border-status-warn/45 bg-onyx-dock"
                : toast.tone === "success"
                  ? "border-onyx-accent/45 bg-onyx-dock"
                  : "border-onyx-border-strong bg-onyx-dock"
          }`}
        >
          <div className="flex min-w-0 items-start gap-2.5">
            {toast.tone === "error" ? (
              <AlertTriangle size={16} className="mt-0.5 shrink-0 text-status-danger" />
            ) : toast.tone === "warn" ? (
              <AlertTriangle size={16} className="mt-0.5 shrink-0 text-status-warn" />
            ) : toast.tone === "success" ? (
              <CheckCircle2 size={16} className="mt-0.5 shrink-0 text-onyx-accent" />
            ) : (
              <Info size={16} className="mt-0.5 shrink-0 text-status-running" />
            )}
            <div className="min-w-0 space-y-0.5">
              <div className="text-xs font-semibold text-onyx-ink">{toast.title}</div>
              {toast.message ? (
                <div className="text-[11px] text-onyx-secondary">{toast.message}</div>
              ) : null}
              <div className="flex flex-wrap items-center gap-2 pt-0.5">
                {toast.onUndo ? (
                  <button
                    type="button"
                    onClick={() => onUndo(toast.id)}
                    className="anim-btn mt-1 inline-flex cursor-pointer items-center gap-1 rounded-md border border-onyx-accent/45 bg-onyx-accent/14 px-2 py-0.5 text-[11px] font-semibold text-onyx-accent hover:bg-onyx-accent/25"
                  >
                    <RotateCcw size={11} />
                    <span>{toast.undoLabel ?? "Reverter"}</span>
                  </button>
                ) : null}
                {toast.recovery ? (
                  <button
                    type="button"
                    onClick={() => {
                      onRecover(toast.recovery!);
                      onDismiss(toast.id);
                    }}
                    className="mt-1 cursor-pointer text-[11px] font-semibold text-onyx-accent hover:underline"
                  >
                    {toast.recovery.label}
                  </button>
                ) : null}
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={() => onDismiss(toast.id)}
            aria-label="Fechar notificação"
            className="cursor-pointer rounded p-0.5 text-onyx-muted hover:text-onyx-ink"
          >
            <X size={13} />
          </button>
        </div>
      ))}
    </div>
  );
}
