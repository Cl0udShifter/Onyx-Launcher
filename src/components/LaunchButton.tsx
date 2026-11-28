import { Loader2, Play, RotateCcw, Square, X } from "lucide-react";
import type { InstanceRunState, TaskProgressEvent_Serialize } from "../lib/bindings";

interface LaunchButtonProps {
  runState: InstanceRunState;
  progress?: TaskProgressEvent_Serialize | null;
  compact?: boolean;
  onLaunch: () => void;
  onStop: () => void;
  onCancel?: () => void;
}

export function LaunchButton({
  runState,
  progress,
  compact = false,
  onLaunch,
  onStop,
  onCancel,
}: LaunchButtonProps) {
  const pad = compact ? "h-8 px-3 text-xs" : "h-9 px-4 text-[13px]";

  if (runState === "preparing") {
    const pct =
      progress && progress.total && progress.total > 0 && progress.current !== null
        ? Math.min(100, Math.max(8, Math.round((progress.current / progress.total) * 100)))
        : 35;

    return (
      <div className="inline-flex items-center gap-1">
        <div
          className={`relative inline-flex items-center gap-1.5 overflow-hidden rounded-lg border border-onyx-accent/50 bg-onyx-hover font-medium text-onyx-ink ${pad}`}
        >
          <span
            className="absolute inset-y-0 left-0 bg-onyx-accent/20 transition-transform duration-200"
            style={{
              width: "100%",
              transform: `translateX(${pct - 100}%)`,
            }}
            aria-hidden="true"
          />
          <Loader2 size={compact ? 13 : 14} className="spin-fast relative z-10 text-onyx-accent" />
          <span className="font-mono-tech relative z-10">{pct}%</span>
        </div>
        {onCancel ? (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onCancel();
            }}
            title="Cancelar preparacao"
            aria-label="Cancelar preparacao"
            className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger"
          >
            <X size={14} />
          </button>
        ) : null}
      </div>
    );
  }

  if (runState === "stopping") {
    return (
      <button
        type="button"
        disabled
        className={`inline-flex items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-hover font-medium text-onyx-secondary opacity-80 ${pad}`}
      >
        <Loader2 size={compact ? 13 : 14} className="spin-fast" />
        <span>Parando</span>
      </button>
    );
  }

  if (runState === "running") {
    return (
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          onStop();
        }}
        className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-status-danger/45 bg-status-danger/15 font-semibold text-status-danger hover:bg-status-danger/25 ${pad}`}
      >
        <Square size={compact ? 11 : 12} fill="currentColor" strokeWidth={0} />
        <span>Parar</span>
      </button>
    );
  }

  if (runState === "crashed") {
    return (
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          onLaunch();
        }}
        className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-accent/60 bg-onyx-accent font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover ${pad}`}
      >
        <RotateCcw size={compact ? 13 : 14} strokeWidth={2} />
        <span>Reiniciar</span>
      </button>
    );
  }

  return (
    <button
      type="button"
      onClick={(e) => {
        e.stopPropagation();
        onLaunch();
      }}
      className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover ${pad}`}
    >
      <Play size={compact ? 12 : 13} fill="currentColor" strokeWidth={0} />
      <span>Jogar</span>
    </button>
  );
}
