import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Archive,
  Check,
  History,
  Loader2,
  Plus,
  RotateCcw,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  InstanceBackupEntry_Serialize,
  InstanceBackupReason,
  InstanceManifest_Serialize,
  InstanceRestoreMode,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { createTaskId, formatBytes, formatRelativeUtc } from "../lib/format";
import { LoaderBadge } from "./BrandIcons";
import { ErrorBanner } from "./ErrorBanner";

interface InstanceBackupsModalProps {
  open: boolean;
  instanceId: string;
  instanceName: string;
  isRunning: boolean;
  onClose: () => void;
  onUpdated: () => void;
  onOpenRestored?: (manifest: InstanceManifest_Serialize) => void;
  onNotify: (title: string, msg?: string) => void;
}

function getReasonLabel(reason: InstanceBackupReason): string {
  switch (reason) {
    case "manual":
      return "Manual";
    case "beforeModpackUpdate":
      return "Pre-Update";
    case "beforeVersionChange":
      return "Pre-Versão";
  }
}

export function InstanceBackupsModal({
  open,
  instanceId,
  instanceName,
  isRunning,
  onClose,
  onUpdated,
  onOpenRestored,
  onNotify,
}: InstanceBackupsModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);

  const [snapshots, setSnapshots] = useState<InstanceBackupEntry_Serialize[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  // Create snapshot controls
  const [note, setNote] = useState("");
  const [includeSaves, setIncludeSaves] = useState(true);
  const [includeScreenshots, setIncludeScreenshots] = useState(false);

  // Active task (create or restore)
  const [taskId, setTaskId] = useState<string | null>(null);
  const [progress, setProgress] = useState<TaskProgressEvent_Serialize | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [pruning, setPruning] = useState(false);
  const [deletingId, setDeletingId] = useState<string | null>(null);

  // Inline restore panel state
  const [restoreTargetId, setRestoreTargetId] = useState<string | null>(null);
  const [restoreMode, setRestoreMode] = useState<InstanceRestoreMode>("inPlace");
  const [restoreNewName, setRestoreNewName] = useState("");

  const isBusy = taskId !== null || pruning;

  const loadSnapshots = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await api.instanceBackupList(instanceId);
      setSnapshots(list);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoading(false);
    }
  }, [instanceId]);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      setError(null);
      setRestoreTargetId(null);
      if (!dialog.open) dialog.showModal();
      loadSnapshots();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open, loadSnapshots]);

  const progressPct = useMemo(() => {
    if (!progress || !progress.total || progress.total <= 0) return null;
    const cur = progress.current ?? 0;
    return Math.min(100, Math.max(0, Math.round((cur / progress.total) * 100)));
  }, [progress]);

  async function handleCreateSnapshot() {
    if (isBusy || isRunning) return;
    setError(null);
    const id = createTaskId("inst-backup");
    setTaskId(id);
    setProgress({
      taskId: id,
      kind: "instance_backup",
      step: "pack",
      state: "running",
      current: 0,
      total: 1,
      bytesPerSec: null,
      message: "Criando snapshot da instância...",
    });
    try {
      const created = await api.instanceBackupCreate(
        instanceId,
        {
          note: note.trim() || null,
          includeSaves,
          includeScreenshots,
        },
        id,
        (ev) => setProgress(ev),
      );
      setNote("");
      await loadSnapshots();
      onNotify(
        "Snapshot criado",
        `${created.filesCount} arquivo(s) · ${formatBytes(created.sizeBytes)}`,
      );
    } catch (err) {
      const parsed = normalizeCoreError(err);
      if (parsed.code !== "CANCELLED") setError(parsed);
    } finally {
      setTaskId(null);
      setProgress(null);
      setCancelling(false);
    }
  }

  async function handleRestore(entry: InstanceBackupEntry_Serialize) {
    if (isBusy) return;
    if (restoreMode === "inPlace" && isRunning) return;
    setError(null);
    const id = createTaskId("inst-restore");
    setTaskId(id);
    setProgress({
      taskId: id,
      kind: "instance_restore",
      step: "restore",
      state: "running",
      current: 0,
      total: 1,
      bytesPerSec: null,
      message: "Restaurando snapshot...",
    });
    try {
      const res = await api.instanceBackupRestore(
        instanceId,
        {
          backupId: entry.id,
          mode: restoreMode,
          newName: restoreMode === "asNewInstance" ? restoreNewName.trim() || null : null,
          groupId: null,
        },
        id,
        (ev) => setProgress(ev),
      );
      setRestoreTargetId(null);
      onUpdated();
      if (res.mode === "asNewInstance") {
        onNotify("Snapshot restaurado como nova instância", res.manifest.name);
        onOpenRestored?.(res.manifest);
        onClose();
      } else {
        onNotify("Instância restaurada", `${res.filesRestored} arquivo(s) restaurado(s).`);
      }
    } catch (err) {
      const parsed = normalizeCoreError(err);
      if (parsed.code !== "CANCELLED") setError(parsed);
    } finally {
      setTaskId(null);
      setProgress(null);
      setCancelling(false);
    }
  }

  async function handleDelete(entry: InstanceBackupEntry_Serialize) {
    if (isBusy || deletingId) return;
    setDeletingId(entry.id);
    setError(null);
    try {
      await api.instanceBackupDelete(instanceId, entry.id, true);
      setSnapshots((prev) => prev.filter((s) => s.id !== entry.id));
      if (restoreTargetId === entry.id) setRestoreTargetId(null);
      onNotify("Snapshot removido", entry.fileName);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setDeletingId(null);
    }
  }

  async function handlePrune() {
    if (isBusy) return;
    setPruning(true);
    setError(null);
    try {
      const res = await api.instanceBackupPrune(instanceId);
      await loadSnapshots();
      onNotify(
        "Limpeza de backups",
        res.removedSnapshots > 0
          ? `${res.removedSnapshots} snapshot(s) removido(s) · ${formatBytes(res.freedBytes)} liberado(s)`
          : "Nenhum snapshot excedente para remover.",
      );
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setPruning(false);
    }
  }

  async function handleCancelTask() {
    if (!taskId || cancelling) return;
    setCancelling(true);
    try {
      await api.taskCancel(taskId);
    } catch {
      // ignore
    }
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    if (isBusy) return;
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
        if (isBusy) {
          e.preventDefault();
          return;
        }
        onClose();
      }}
      onClick={handleBackdropClick}
      aria-labelledby="instance-backups-title"
      className="m-0 mx-auto my-auto w-[min(760px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet relative flex max-h-[84vh] flex-col overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between gap-3 border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
              <Archive size={16} />
            </span>
            <div>
              <h2 id="instance-backups-title" className="text-sm font-semibold text-onyx-ink">
                Backups da Instância
              </h2>
              <p className="text-xs text-onyx-muted">{instanceName}</p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={isBusy || snapshots.length === 0}
              onClick={handlePrune}
              className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-[11px] font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
            >
              {pruning ? <Loader2 size={12} className="spin-fast" /> : <Trash2 size={12} />}
              <span>Limpar antigos</span>
            </button>
            <button
              type="button"
              onClick={onClose}
              disabled={isBusy}
              aria-label="Fechar"
              className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink disabled:opacity-40"
            >
              <X size={16} />
            </button>
          </div>
        </div>

        {error ? (
          <div className="px-5 pt-4">
            <ErrorBanner error={error} onDismiss={() => setError(null)} />
          </div>
        ) : null}

        {/* Create Snapshot Bar */}
        <div className="border-b border-onyx-border bg-onyx-surface/60 px-5 py-3.5">
          <div className="flex flex-wrap items-center gap-2.5">
            <input
              type="text"
              value={note}
              disabled={isBusy}
              onChange={(e) => setNote(e.target.value)}
              placeholder="Nota do snapshot (opcional, ex.: antes de testar mods)"
              className="h-9 min-w-52 flex-1 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none disabled:opacity-50"
            />
            <button
              type="button"
              disabled={isBusy || isRunning}
              onClick={handleCreateSnapshot}
              className="anim-btn inline-flex h-9 shrink-0 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
            >
              <Plus size={14} />
              <span>Criar Snapshot</span>
            </button>
          </div>

          <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2 text-[11px] text-onyx-secondary">
            <div className="flex flex-wrap items-center gap-4">
              <label className="inline-flex cursor-pointer items-center gap-2">
                <span
                  className={`flex h-3.5 w-3.5 items-center justify-center rounded border ${
                    includeSaves
                      ? "border-onyx-accent bg-onyx-accent text-onyx-on-accent"
                      : "border-onyx-border-strong bg-onyx-canvas"
                  }`}
                >
                  {includeSaves ? <Check size={10} strokeWidth={2.8} /> : null}
                </span>
                <input
                  type="checkbox"
                  checked={includeSaves}
                  disabled={isBusy}
                  onChange={(e) => setIncludeSaves(e.target.checked)}
                  className="sr-only"
                />
                <span>Incluir mundos (saves/)</span>
              </label>

              <label className="inline-flex cursor-pointer items-center gap-2">
                <span
                  className={`flex h-3.5 w-3.5 items-center justify-center rounded border ${
                    includeScreenshots
                      ? "border-onyx-accent bg-onyx-accent text-onyx-on-accent"
                      : "border-onyx-border-strong bg-onyx-canvas"
                  }`}
                >
                  {includeScreenshots ? <Check size={10} strokeWidth={2.8} /> : null}
                </span>
                <input
                  type="checkbox"
                  checked={includeScreenshots}
                  disabled={isBusy}
                  onChange={(e) => setIncludeScreenshots(e.target.checked)}
                  className="sr-only"
                />
                <span>Incluir capturas</span>
              </label>
            </div>

            {isRunning ? (
              <span className="text-status-warn">
                Feche a instância para criar snapshot ou restaurar no local.
              </span>
            ) : null}
          </div>

          {taskId && progress ? (
            <div className="mt-3 rounded-lg border border-onyx-border bg-onyx-canvas/80 p-3">
              <div className="flex items-center justify-between gap-2 text-xs">
                <span className="truncate text-onyx-secondary">{progress.message}</span>
                <div className="flex items-center gap-3">
                  <span className="font-mono-tech text-onyx-accent">
                    {progressPct !== null ? `${progressPct}%` : "..."}
                  </span>
                  <button
                    type="button"
                    disabled={cancelling}
                    onClick={handleCancelTask}
                    className="cursor-pointer text-[11px] text-status-danger hover:underline disabled:opacity-50"
                  >
                    {cancelling ? "Cancelando..." : "Cancelar"}
                  </button>
                </div>
              </div>
              <div className="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-onyx-surface">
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
        </div>

        {/* Snapshots List */}
        <div className="flex-1 space-y-2.5 overflow-y-auto p-5">
          {loading ? (
            <div className="flex h-40 items-center justify-center text-xs text-onyx-muted">
              <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
              Carregando snapshots...
            </div>
          ) : snapshots.length === 0 ? (
            <div className="flex h-40 flex-col items-center justify-center gap-2 text-center text-xs text-onyx-muted">
              <History size={22} className="text-onyx-muted/60" />
              <span>Nenhum snapshot criado para esta instância.</span>
            </div>
          ) : (
            snapshots.map((snap) => {
              const restoring = restoreTargetId === snap.id;
              return (
                <div
                  key={snap.id}
                  className="rounded-xl border border-onyx-border bg-onyx-surface p-3.5"
                >
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-mono-tech rounded border border-onyx-accent/40 bg-onyx-accent/12 px-1.5 py-0.5 text-[10px] font-medium text-onyx-accent">
                          {getReasonLabel(snap.reason)}
                        </span>
                        <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-ink">
                          MC {snap.minecraftVersion}
                        </span>
                        <LoaderBadge loader={snap.loader} />
                        {snap.includesSaves ? (
                          <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                            Mundos
                          </span>
                        ) : null}
                        {snap.includesScreenshots ? (
                          <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                            Capturas
                          </span>
                        ) : null}
                      </div>

                      {snap.note ? (
                        <p className="mt-1.5 text-xs text-onyx-ink">{snap.note}</p>
                      ) : null}

                      <div className="font-mono-tech mt-1 flex flex-wrap items-center gap-2 text-[11px] text-onyx-muted">
                        <span>{snap.filesCount} arquivo(s)</span>
                        <span>· {formatBytes(snap.sizeBytes)}</span>
                        <span>· {formatRelativeUtc(snap.createdAtUtc)}</span>
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-2">
                      <button
                        type="button"
                        disabled={isBusy}
                        onClick={() => {
                          if (restoring) {
                            setRestoreTargetId(null);
                          } else {
                            setRestoreTargetId(snap.id);
                            setRestoreMode(isRunning ? "asNewInstance" : "inPlace");
                            setRestoreNewName(`${instanceName} (Restaurada)`);
                          }
                        }}
                        className={`anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 text-xs font-medium disabled:opacity-45 ${
                          restoring
                            ? "border-onyx-accent bg-onyx-accent/15 text-onyx-accent"
                            : "border-onyx-border bg-onyx-canvas text-onyx-ink hover:border-onyx-accent/60 hover:text-onyx-accent"
                        }`}
                      >
                        <RotateCcw size={12} />
                        <span>Restaurar</span>
                      </button>

                      <button
                        type="button"
                        disabled={isBusy || deletingId === snap.id}
                        onClick={() => handleDelete(snap)}
                        title="Excluir snapshot"
                        className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger disabled:opacity-45"
                      >
                        {deletingId === snap.id ? (
                          <Loader2 size={13} className="spin-fast" />
                        ) : (
                          <Trash2 size={13} />
                        )}
                      </button>
                    </div>
                  </div>

                  {restoring ? (
                    <div className="mt-3 space-y-2.5 border-t border-onyx-border pt-3">
                      <div className="flex flex-wrap items-center gap-2">
                        <button
                          type="button"
                          disabled={isRunning}
                          onClick={() => setRestoreMode("inPlace")}
                          className={`cursor-pointer rounded-lg border px-2.5 py-1.5 text-xs font-medium disabled:opacity-45 ${
                            restoreMode === "inPlace"
                              ? "border-onyx-accent bg-onyx-accent/14 text-onyx-accent"
                              : "border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
                          }`}
                        >
                          Restaurar no local
                        </button>
                        <button
                          type="button"
                          onClick={() => setRestoreMode("asNewInstance")}
                          className={`cursor-pointer rounded-lg border px-2.5 py-1.5 text-xs font-medium ${
                            restoreMode === "asNewInstance"
                              ? "border-onyx-accent bg-onyx-accent/14 text-onyx-accent"
                              : "border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
                          }`}
                        >
                          Restaurar como nova instância
                        </button>
                      </div>

                      {restoreMode === "asNewInstance" ? (
                        <input
                          type="text"
                          value={restoreNewName}
                          onChange={(e) => setRestoreNewName(e.target.value)}
                          placeholder="Nome da nova instância"
                          className="h-8 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                        />
                      ) : (
                        <p className="text-[11px] text-onyx-muted">
                          Substitui os arquivos da instância atual pelo estado salvo neste snapshot.
                        </p>
                      )}

                      <div className="flex items-center justify-end gap-2">
                        <button
                          type="button"
                          onClick={() => setRestoreTargetId(null)}
                          className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-secondary hover:text-onyx-ink"
                        >
                          Cancelar
                        </button>
                        <button
                          type="button"
                          disabled={
                            isBusy ||
                            (restoreMode === "inPlace" && isRunning) ||
                            (restoreMode === "asNewInstance" && !restoreNewName.trim())
                          }
                          onClick={() => handleRestore(snap)}
                          className="anim-btn h-8 cursor-pointer rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                        >
                          Confirmar restauração
                        </button>
                      </div>
                    </div>
                  ) : null}
                </div>
              );
            })
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
          <span className="font-mono-tech text-[11px] text-onyx-muted">
            {snapshots.length} snapshot(s)
          </span>
          <button
            type="button"
            onClick={onClose}
            disabled={isBusy}
            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink disabled:opacity-50"
          >
            Fechar
          </button>
        </div>
      </div>
    </dialog>
  );
}
