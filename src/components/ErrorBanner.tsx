import { AlertTriangle, X } from "lucide-react";
import type { ParsedCoreError, RecoveryAction } from "../lib/errors";

interface ErrorBannerProps {
  error: ParsedCoreError;
  onDismiss?: () => void;
  onRecover?: (action: RecoveryAction) => void;
}

export function ErrorBanner({ error, onDismiss, onRecover }: ErrorBannerProps) {
  return (
    <div
      role="alert"
      className="stagger-in flex items-start justify-between gap-3 rounded-xl border border-status-danger/40 bg-status-danger/10 p-3.5 text-onyx-ink"
    >
      <div className="flex items-start gap-2.5 min-w-0">
        <div className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-status-danger/15 text-status-danger">
          <AlertTriangle size={15} strokeWidth={1.8} />
        </div>
        <div className="min-w-0 space-y-0.5">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-[13px] font-semibold">{error.title}</span>
            <span className="font-mono-tech rounded border border-status-danger/35 bg-onyx-canvas/70 px-1.5 py-0.5 text-[10px] text-status-danger">
              {error.code}
            </span>
          </div>
          <p className="text-xs text-onyx-secondary">{error.message}</p>
          {error.detail ? (
            <p className="font-mono-tech text-[11px] text-onyx-muted">{error.detail}</p>
          ) : null}
          {error.recovery && onRecover ? (
            <div className="pt-1.5">
              <button
                type="button"
                onClick={() => onRecover(error.recovery!)}
                className="anim-btn inline-flex cursor-pointer items-center rounded-md border border-onyx-accent/50 bg-onyx-accent/15 px-2.5 py-1 text-xs font-semibold text-onyx-accent hover:bg-onyx-accent/25"
              >
                {error.recovery.label}
              </button>
            </div>
          ) : null}
        </div>
      </div>
      {onDismiss ? (
        <button
          type="button"
          onClick={onDismiss}
          aria-label="Fechar aviso de erro"
          className="anim-btn shrink-0 cursor-pointer rounded-md p-1 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink"
        >
          <X size={14} />
        </button>
      ) : null}
    </div>
  );
}
