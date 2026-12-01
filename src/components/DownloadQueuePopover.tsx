import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  Loader2,
  Trash2,
  X,
  XCircle,
} from "lucide-react";
import type { ContentQueueItem_Serialize } from "../lib/bindings";

interface DownloadQueuePopoverProps {
  items: ContentQueueItem_Serialize[];
  onCancelItem: (taskId: string) => void;
  onClearFinished: () => void;
}

interface PopoverCoords {
  top: number;
  left: number;
  width: number;
  maxBodyHeight: number;
}

export function DownloadQueuePopover({
  items,
  onCancelItem,
  onClearFinished,
}: DownloadQueuePopoverProps) {
  const [open, setOpen] = useState(false);
  const [coords, setCoords] = useState<PopoverCoords | null>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const popoverRef = useRef<HTMLDivElement>(null);

  const activeItems = items.filter(
    (i) => i.status === "queued" || i.status === "resolving" || i.status === "downloading",
  );
  const finishedCount = items.length - activeItems.length;

  const updatePosition = useCallback(() => {
    const btn = buttonRef.current;
    if (!btn) return;
    const rect = btn.getBoundingClientRect();
    const minLeft = 76; // 64px Kinetic Dock + 12px margin
    const rightMargin = 16;
    const width = Math.min(390, Math.max(260, window.innerWidth - minLeft - rightMargin));
    const preferRightAligned = rect.right - width;
    const left =
      preferRightAligned >= minLeft
        ? Math.min(preferRightAligned, window.innerWidth - rightMargin - width)
        : Math.max(minLeft, Math.min(rect.left, window.innerWidth - rightMargin - width));
    const top = rect.bottom + 8;
    const maxBodyHeight = Math.min(320, Math.max(140, window.innerHeight - top - 68));
    setCoords({ top, left, width, maxBodyHeight });
  }, []);

  useLayoutEffect(() => {
    if (!open) return;
    updatePosition();
    window.addEventListener("resize", updatePosition);
    window.addEventListener("scroll", updatePosition, true);
    return () => {
      window.removeEventListener("resize", updatePosition);
      window.removeEventListener("scroll", updatePosition, true);
    };
  }, [open, updatePosition]);

  useEffect(() => {
    if (!open) return;
    function onPointerDown(e: MouseEvent) {
      const target = e.target as Node;
      if (
        buttonRef.current &&
        !buttonRef.current.contains(target) &&
        popoverRef.current &&
        !popoverRef.current.contains(target)
      ) {
        setOpen(false);
      }
    }
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setOpen(false);
      }
    }
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  return (
    <div className="relative">
      <button
        ref={buttonRef}
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className={`anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 text-xs font-medium ${
          activeItems.length > 0
            ? "border-onyx-accent/50 bg-onyx-accent/14 text-onyx-accent"
            : "border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
        }`}
      >
        {activeItems.length > 0 ? (
          <Loader2 size={13} className="spin-fast text-onyx-accent" />
        ) : (
          <Download size={13} />
        )}
        <span>Fila</span>
        <span className="font-mono-tech rounded bg-onyx-surface px-1.5 py-0.5 text-[10px] text-onyx-ink">
          {activeItems.length > 0 ? activeItems.length : items.length}
        </span>
      </button>

      {open && coords
        ? createPortal(
            <div
              ref={popoverRef}
              role="region"
              aria-label="Fila de downloads de mods"
              style={{
                top: `${coords.top}px`,
                left: `${coords.left}px`,
                width: `${coords.width}px`,
              }}
              className="modal-pop onyx-facet fixed z-50 overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock text-onyx-ink shadow-2xl"
            >
              <div className="flex items-center justify-between border-b border-onyx-border px-4 py-3">
                <div className="flex items-center gap-2">
                  <Download size={14} className="text-onyx-accent" />
                  <span className="text-xs font-semibold text-onyx-ink">
                    Fila de Downloads ({items.length})
                  </span>
                </div>
                <div className="flex items-center gap-1.5">
                  {finishedCount > 0 ? (
                    <button
                      type="button"
                      onClick={onClearFinished}
                      className="anim-btn inline-flex cursor-pointer items-center gap-1 rounded-md border border-onyx-border bg-onyx-surface px-2 py-1 text-[11px] text-onyx-secondary hover:text-onyx-ink"
                    >
                      <Trash2 size={11} />
                      Limpar
                    </button>
                  ) : null}
                  <button
                    type="button"
                    onClick={() => setOpen(false)}
                    aria-label="Fechar fila"
                    className="cursor-pointer rounded p-1 text-onyx-muted hover:text-onyx-ink"
                  >
                    <X size={14} />
                  </button>
                </div>
              </div>

              <div
                style={{ maxHeight: `${coords.maxBodyHeight}px` }}
                className="space-y-2 overflow-y-auto p-3"
              >
                {items.length === 0 ? (
                  <div className="py-8 text-center text-xs text-onyx-muted">
                    Nenhum download na fila. Clique em baixar ou pressione Enter em um mod.
                  </div>
                ) : (
                  items.map((item) => {
                    const isBusy =
                      item.status === "queued" ||
                      item.status === "resolving" ||
                      item.status === "downloading";
                    const pct =
                      item.total && item.total > 0 && item.current !== null
                        ? Math.min(100, Math.round((item.current / item.total) * 100))
                        : item.status === "installed"
                          ? 100
                          : 12;

                    return (
                      <div
                        key={item.taskId}
                        className="space-y-1.5 rounded-xl border border-onyx-border bg-onyx-surface p-3"
                      >
                        <div className="flex items-start justify-between gap-2">
                          <div className="min-w-0">
                            <div className="flex items-center gap-1.5">
                              {isBusy ? (
                                <Loader2 size={12} className="spin-fast shrink-0 text-onyx-accent" />
                              ) : item.status === "installed" ? (
                                <CheckCircle2 size={12} className="shrink-0 text-onyx-accent" />
                              ) : item.status === "failed" ? (
                                <AlertTriangle size={12} className="shrink-0 text-status-danger" />
                              ) : (
                                <XCircle size={12} className="shrink-0 text-onyx-muted" />
                              )}
                              <span className="truncate text-xs font-semibold text-onyx-ink">
                                {item.title}
                              </span>
                            </div>
                            <div className="font-mono-tech mt-0.5 flex flex-wrap items-center gap-2 text-[10px] text-onyx-muted">
                              <span className="uppercase">{item.status}</span>
                              {item.dependenciesCount > 0 ? (
                                <span>+{item.dependenciesCount} dep</span>
                              ) : null}
                              {isBusy ? <span>{pct}%</span> : null}
                            </div>
                          </div>
                          {isBusy ? (
                            <button
                              type="button"
                              onClick={() => onCancelItem(item.taskId)}
                              title="Cancelar download"
                              aria-label={`Cancelar ${item.title}`}
                              className="anim-btn cursor-pointer rounded-md p-1 text-onyx-muted hover:text-status-danger"
                            >
                              <X size={13} />
                            </button>
                          ) : null}
                        </div>

                        {isBusy ? (
                          <div className="h-1 overflow-hidden rounded-full bg-onyx-canvas">
                            <div
                              className="h-full bg-onyx-accent transition-transform duration-200"
                              style={{ width: "100%", transform: `translateX(${pct - 100}%)` }}
                            />
                          </div>
                        ) : null}

                        {item.error ? (
                          <p className="text-[11px] text-status-danger">{item.error}</p>
                        ) : null}
                      </div>
                    );
                  })
                )}
              </div>
            </div>,
            document.body,
          )
        : null}
    </div>
  );
}
