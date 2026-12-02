import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Download,
  HelpCircle,
  History,
  Loader2,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  LocalPackItem_Serialize,
  LocalPackVersionsResponse_Serialize,
  ModVersionSummary_Serialize,
  SwitchPackVersionResult_Serialize,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { createTaskId, formatBytes, formatRelativeUtc } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";
import { MarkdownBody } from "./MarkdownBody";

interface PackVersionSwitchModalProps {
  open: boolean;
  instanceId: string;
  kind: "resourcepack" | "shader";
  pack: LocalPackItem_Serialize | null;
  isRunning: boolean;
  onClose: () => void;
  onSwitched: (result: SwitchPackVersionResult_Serialize) => void;
}

export function PackVersionSwitchModal({
  open,
  instanceId,
  kind,
  pack,
  isRunning,
  onClose,
  onSwitched,
}: PackVersionSwitchModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [loading, setLoading] = useState(false);
  const [data, setData] = useState<LocalPackVersionsResponse_Serialize | null>(null);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [expandedIds, setExpandedIds] = useState<Set<string>>(() => new Set());
  const [switchingId, setSwitchingId] = useState<string | null>(null);
  const [taskId, setTaskId] = useState<string | null>(null);
  const [progress, setProgress] = useState<TaskProgressEvent_Serialize | null>(null);

  const loadVersions = useCallback(async () => {
    if (!pack) return;
    setLoading(true);
    setError(null);
    setData(null);
    setExpandedIds(new Set());
    try {
      const res = await api.contentListLocalPackVersions(instanceId, kind, pack.fileName);
      setData(res);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoading(false);
    }
  }, [instanceId, kind, pack]);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && pack) {
      if (!dialog.open) dialog.showModal();
      loadVersions();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open, pack, loadVersions]);

  const currentVersionId = data?.packItem.versionId ?? pack?.versionId ?? null;

  const progressPct = useMemo(() => {
    if (!progress || !progress.total || progress.total <= 0) return null;
    const cur = progress.current ?? 0;
    return Math.min(100, Math.max(0, Math.round((cur / progress.total) * 100)));
  }, [progress]);

  function toggleChangelog(versionId: string) {
    setExpandedIds((prev) => {
      const next = new Set(prev);
      if (next.has(versionId)) next.delete(versionId);
      else next.add(versionId);
      return next;
    });
  }

  async function handleSwitch(ver: ModVersionSummary_Serialize) {
    if (!pack || switchingId || isRunning) return;
    const id = createTaskId("pack-switch");
    setSwitchingId(ver.versionId);
    setTaskId(id);
    setError(null);
    setProgress({
      taskId: id,
      kind: "pack_switch",
      step: "download",
      state: "running",
      current: 0,
      total: 1,
      bytesPerSec: null,
      message: `Baixando ${ver.versionNumber}...`,
    });
    try {
      const res = await api.contentSwitchPackVersion(
        instanceId,
        kind,
        pack.fileName,
        ver.versionId,
        id,
        (ev) => setProgress(ev),
      );
      onSwitched(res);
      onClose();
    } catch (err) {
      const parsed = normalizeCoreError(err);
      if (parsed.code !== "CANCELLED") {
        setError(parsed);
      }
    } finally {
      setSwitchingId(null);
      setTaskId(null);
      setProgress(null);
    }
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    if (switchingId) return;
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

  return (
    <dialog
      ref={dialogRef}
      onCancel={(e) => {
        if (switchingId) {
          e.preventDefault();
          return;
        }
        onClose();
      }}
      onClick={handleBackdropClick}
      aria-labelledby="pack-version-switch-title"
      className="m-0 mx-auto my-auto w-[min(700px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet relative flex max-h-[82vh] flex-col overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between gap-3 border-b border-onyx-border px-5 py-3.5">
          <div className="flex min-w-0 items-center gap-2.5">
            <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
              <History size={15} />
            </span>
            <div className="min-w-0">
              <h2
                id="pack-version-switch-title"
                className="truncate text-sm font-semibold text-onyx-ink"
              >
                Versoes de {pack?.name ?? ""}
              </h2>
              <p className="font-mono-tech truncate text-[11px] text-onyx-muted">
                {pack?.fileName}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            disabled={Boolean(switchingId)}
            aria-label="Fechar"
            className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink disabled:opacity-40"
          >
            <X size={16} />
          </button>
        </div>

        {error ? (
          <div className="px-5 pt-4">
            <ErrorBanner error={error} onDismiss={() => setError(null)} />
          </div>
        ) : null}

        {switchingId && progress ? (
          <div className="border-b border-onyx-border bg-onyx-surface/70 px-5 py-3">
            <div className="flex items-center justify-between gap-2 text-xs">
              <span className="truncate text-onyx-secondary">{progress.message}</span>
              <div className="flex items-center gap-3">
                <span className="font-mono-tech text-onyx-accent">
                  {progressPct !== null ? `${progressPct}%` : "..."}
                </span>
                {taskId ? (
                  <button
                    type="button"
                    onClick={() => api.taskCancel(taskId)}
                    className="cursor-pointer text-[11px] text-status-danger hover:underline"
                  >
                    Cancelar
                  </button>
                ) : null}
              </div>
            </div>
            <div className="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-onyx-canvas">
              <div
                className="h-full rounded-full bg-onyx-accent transition-transform duration-150"
                style={{
                  transformOrigin: "left",
                  transform: `scaleX(${(progressPct ?? 15) / 100})`,
                }}
              />
            </div>
          </div>
        ) : null}

        {/* Body */}
        <div className="flex-1 space-y-2.5 overflow-y-auto p-5">
          {loading ? (
            <div className="flex h-44 items-center justify-center text-xs text-onyx-muted">
              <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
              Buscando versoes compativeis no Modrinth...
            </div>
          ) : data && !data.recognized ? (
            <div className="flex flex-col items-center justify-center gap-2 rounded-xl border border-onyx-border bg-onyx-surface/60 py-10 text-center">
              <HelpCircle size={22} className="text-onyx-muted" />
              <p className="text-xs font-semibold text-onyx-ink">
                Arquivo nao encontrado no Modrinth
              </p>
              <p className="max-w-sm text-xs text-onyx-muted">
                O hash SHA-512 deste pacote nao corresponde a nenhuma versao publicada no Modrinth.
              </p>
            </div>
          ) : data && data.versions.length === 0 ? (
            <div className="flex h-40 items-center justify-center text-xs text-onyx-muted">
              Nenhuma versao compativel encontrada para esta versao do Minecraft.
            </div>
          ) : (
            (data?.versions ?? []).map((ver) => {
              const isCurrent = currentVersionId === ver.versionId;
              const expanded = expandedIds.has(ver.versionId);
              const isSwitchingThis = switchingId === ver.versionId;
              return (
                <div
                  key={ver.versionId}
                  className={`rounded-xl border ${
                    isCurrent
                      ? "border-onyx-accent/50 bg-onyx-accent/8"
                      : "border-onyx-border bg-onyx-surface"
                  }`}
                >
                  <div className="flex items-center justify-between gap-3 px-4 py-3">
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate text-xs font-semibold text-onyx-ink">
                          {ver.versionNumber}
                        </span>
                        <span
                          className={`font-mono-tech rounded border px-1.5 py-0.5 text-[10px] uppercase ${
                            ver.releaseType === "release"
                              ? "border-onyx-border bg-onyx-canvas text-onyx-secondary"
                              : ver.releaseType === "beta"
                                ? "border-status-warn/40 bg-status-warn/10 text-status-warn"
                                : "border-status-danger/40 bg-status-danger/10 text-status-danger"
                          }`}
                        >
                          {ver.releaseType}
                        </span>
                        {isCurrent ? (
                          <span className="inline-flex items-center gap-1 rounded border border-onyx-accent/40 bg-onyx-accent/15 px-1.5 py-0.5 text-[10px] font-medium text-onyx-accent">
                            <Check size={10} /> Atual
                          </span>
                        ) : null}
                      </div>
                      <div className="font-mono-tech mt-0.5 flex flex-wrap items-center gap-2 text-[11px] text-onyx-muted">
                        <span className="truncate">{ver.fileName}</span>
                        <span>· {formatBytes(ver.fileSize)}</span>
                        <span>· {formatRelativeUtc(ver.datePublishedUtc)}</span>
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-2">
                      {ver.changelog ? (
                        <button
                          type="button"
                          onClick={() => toggleChangelog(ver.versionId)}
                          className="inline-flex cursor-pointer items-center gap-1 rounded-md border border-onyx-border bg-onyx-canvas px-2 py-1 text-[11px] text-onyx-secondary hover:text-onyx-ink"
                        >
                          {expanded ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
                          Changelog
                        </button>
                      ) : null}

                      {!isCurrent ? (
                        <button
                          type="button"
                          disabled={Boolean(switchingId) || isRunning}
                          onClick={() => handleSwitch(ver)}
                          className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs font-medium text-onyx-ink hover:border-onyx-accent/60 hover:text-onyx-accent disabled:opacity-45"
                        >
                          {isSwitchingThis ? (
                            <Loader2 size={12} className="spin-fast text-onyx-accent" />
                          ) : (
                            <Download size={12} />
                          )}
                          <span>Instalar</span>
                        </button>
                      ) : null}
                    </div>
                  </div>

                  {expanded && ver.changelog ? (
                    <div className="border-t border-onyx-border/70 px-4 py-3 text-xs">
                      <MarkdownBody markdown={ver.changelog} />
                    </div>
                  ) : null}
                </div>
              );
            })
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
          <span className="text-[11px] text-onyx-muted">
            {isRunning ? "Feche a instancia para trocar a versao." : ""}
          </span>
          <button
            type="button"
            onClick={onClose}
            disabled={Boolean(switchingId)}
            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink disabled:opacity-50"
          >
            Fechar
          </button>
        </div>
      </div>
    </dialog>
  );
}
