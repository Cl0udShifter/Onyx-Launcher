import { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ExternalLink,
  FolderSearch,
  Loader2,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  CurseforgeBlockedFile_Serialize,
  CurseforgeWatchResult_Serialize,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { createTaskId } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";

interface CurseforgeBlockedFilesModalProps {
  open: boolean;
  instanceId: string;
  blockedFiles: CurseforgeBlockedFile_Serialize[];
  onClose: () => void;
  onResolved: (result: CurseforgeWatchResult_Serialize) => void;
}

export function CurseforgeBlockedFilesModal({
  open,
  instanceId,
  blockedFiles,
  onClose,
  onResolved,
}: CurseforgeBlockedFilesModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const taskIdRef = useRef<string | null>(null);

  const [watching, setWatching] = useState(false);
  const [progress, setProgress] = useState<TaskProgressEvent_Serialize | null>(null);
  const [result, setResult] = useState<CurseforgeWatchResult_Serialize | null>(null);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [openedIds, setOpenedIds] = useState<Set<string>>(() => new Set());

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;

    if (!open || blockedFiles.length === 0) {
      if (dialog.open) dialog.close();
      return;
    }

    if (!dialog.open) dialog.showModal();
    setError(null);
    setResult(null);
    setOpenedIds(new Set());

    const taskId = createTaskId("cf-watch");
    taskIdRef.current = taskId;
    setWatching(true);
    setProgress({
      taskId,
      kind: "curseforge_watch",
      step: "watch",
      state: "running",
      current: 0,
      total: blockedFiles.length,
      bytesPerSec: null,
      message: "Monitorando pasta Downloads automaticamente...",
    });

    let active = true;
    api
      .curseforgeWatchManualDownloads(
        instanceId,
        blockedFiles.map((f) => ({
          modId: f.modId,
          fileId: f.fileId,
          fileName: f.fileName,
          downloadPageUrl: f.downloadPageUrl,
          expectedSha1: f.expectedSha1,
          expectedMd5: f.expectedMd5,
          targetSubdir: f.targetSubdir,
        })),
        null,
        taskId,
        (ev) => {
          if (active) setProgress(ev);
        },
      )
      .then((res) => {
        if (!active) return;
        setResult(res);
        setWatching(false);
        onResolved(res);
      })
      .catch((err) => {
        if (!active) return;
        const parsed = normalizeCoreError(err);
        if (parsed.code !== "CANCELLED") {
          setError(parsed);
        }
        setWatching(false);
      });

    return () => {
      active = false;
      if (taskIdRef.current) {
        api.taskCancel(taskIdRef.current).catch(() => {});
        taskIdRef.current = null;
      }
    };
  }, [open, instanceId, blockedFiles, onResolved]);

  function handleOpenSingle(file: CurseforgeBlockedFile_Serialize) {
    const key = `${file.modId}:${file.fileId}`;
    setOpenedIds((prev) => new Set(prev).add(key));
    api.openExternalUrl(file.downloadPageUrl).catch(() => {});
  }

  function handleOpenAll() {
    const next = new Set(openedIds);
    for (const f of blockedFiles) {
      next.add(`${f.modId}:${f.fileId}`);
      api.openExternalUrl(f.downloadPageUrl).catch(() => {});
    }
    setOpenedIds(next);
  }

  async function handleSkipOrClose() {
    if (taskIdRef.current) {
      await api.taskCancel(taskIdRef.current).catch(() => {});
      taskIdRef.current = null;
    }
    setWatching(false);
    onClose();
  }

  const resolvedSet = new Set((result?.resolvedFiles ?? []).map((f) => f.toLowerCase()));
  const resolvedCount = progress?.current ?? result?.resolvedFiles.length ?? 0;
  const totalCount = blockedFiles.length;
  const allDone = result !== null && result.remainingBlocked.length === 0;

  return (
    <dialog
      ref={dialogRef}
      onCancel={(e) => {
        e.preventDefault();
        handleSkipOrClose();
      }}
      aria-labelledby="cf-blocked-title"
      className="m-0 mx-auto my-auto w-[min(680px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet relative flex max-h-[82vh] flex-col overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between gap-3 border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-status-warn/40 bg-status-warn/12 text-status-warn">
              {allDone ? (
                <CheckCircle2 size={16} className="text-onyx-accent" />
              ) : (
                <AlertTriangle size={16} />
              )}
            </span>
            <div>
              <h2 id="cf-blocked-title" className="text-sm font-semibold text-onyx-ink">
                Downloads Manuais (CurseForge)
              </h2>
              <p className="text-xs text-onyx-muted">
                {allDone
                  ? "Todos os arquivos foram detectados e instalados na instância."
                  : "Estes arquivos bloqueiam download direto. Baixe pelo navegador e o Onyx move automaticamente."}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={handleSkipOrClose}
            aria-label="Fechar"
            className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink"
          >
            <X size={16} />
          </button>
        </div>

        {error ? (
          <div className="px-5 pt-4">
            <ErrorBanner error={error} onDismiss={() => setError(null)} />
          </div>
        ) : null}

        {/* Watcher status bar */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-onyx-border bg-onyx-surface/70 px-5 py-2.5">
          <div className="flex items-center gap-2 text-xs text-onyx-secondary">
            {watching ? (
              <Loader2 size={13} className="spin-fast text-onyx-accent" />
            ) : allDone ? (
              <CheckCircle2 size={13} className="text-onyx-accent" />
            ) : (
              <FolderSearch size={13} className="text-onyx-muted" />
            )}
            <span>
              {allDone
                ? "Todos os downloads manuais concluídos"
                : progress?.message ?? "Monitorando pasta Downloads..."}
            </span>
          </div>

          <div className="flex items-center gap-3">
            <span className="font-mono-tech text-xs font-semibold text-onyx-accent">
              {resolvedCount}/{totalCount}
            </span>
            {!allDone ? (
              <button
                type="button"
                onClick={handleOpenAll}
                className="anim-btn inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-accent/45 bg-onyx-accent/14 px-2.5 text-[11px] font-medium text-onyx-accent hover:bg-onyx-accent/22"
              >
                <ExternalLink size={11} />
                <span>Abrir todos ({totalCount})</span>
              </button>
            ) : null}
          </div>
        </div>

        {/* File list */}
        <div className="flex-1 space-y-2 overflow-y-auto p-5">
          {blockedFiles.map((file) => {
            const key = `${file.modId}:${file.fileId}`;
            const isResolved = resolvedSet.has(file.fileName.toLowerCase());
            const isOpened = openedIds.has(key);
            return (
              <div
                key={key}
                className={`flex items-center justify-between gap-3 rounded-xl border px-3.5 py-2.5 ${
                  isResolved
                    ? "border-onyx-accent/40 bg-onyx-accent/8"
                    : "border-onyx-border bg-onyx-surface"
                }`}
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span className="font-mono-tech truncate text-xs font-medium text-onyx-ink">
                      {file.fileName}
                    </span>
                    <span className="font-mono-tech shrink-0 rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-muted">
                      {file.targetSubdir}/
                    </span>
                  </div>
                  <p className="font-mono-tech mt-0.5 truncate text-[10px] text-onyx-muted">
                    Mod #{file.modId} · File #{file.fileId}
                  </p>
                </div>

                {isResolved ? (
                  <span className="inline-flex shrink-0 items-center gap-1 rounded-md border border-onyx-accent/40 bg-onyx-accent/15 px-2.5 py-1 text-[11px] font-medium text-onyx-accent">
                    <CheckCircle2 size={12} />
                    Instalado
                  </span>
                ) : (
                  <button
                    type="button"
                    onClick={() => handleOpenSingle(file)}
                    className={`anim-btn inline-flex h-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border px-3 text-xs font-medium ${
                      isOpened
                        ? "border-onyx-border bg-onyx-canvas text-onyx-muted hover:text-onyx-ink"
                        : "border-onyx-border-strong bg-onyx-canvas text-onyx-ink hover:border-onyx-accent/60 hover:text-onyx-accent"
                    }`}
                  >
                    <ExternalLink size={12} />
                    <span>{isOpened ? "Abrir novamente" : "Abrir página"}</span>
                  </button>
                )}
              </div>
            );
          })}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-end gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
          {allDone ? (
            <button
              type="button"
              onClick={onClose}
              className="anim-btn cursor-pointer rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
            >
              Concluir
            </button>
          ) : (
            <button
              type="button"
              onClick={handleSkipOrClose}
              className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink"
            >
              Pular restantes
            </button>
          )}
        </div>
      </div>
    </dialog>
  );
}
