import { useCallback, useEffect, useRef, useState } from "react";
import {
  Archive,
  History,
  Loader2,
  RotateCcw,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  WorldBackupEntry,
  WorldRestoreMode,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { formatBytes, formatRelativeUtc } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";

interface WorldBackupsModalProps {
  open: boolean;
  instanceId: string;
  initialFolderName: string | null;
  isRunning: boolean;
  onClose: () => void;
  onRestored: () => void;
  onNotify: (title: string, msg?: string) => void;
}

export function WorldBackupsModal({
  open,
  instanceId,
  initialFolderName,
  isRunning,
  onClose,
  onRestored,
  onNotify,
}: WorldBackupsModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);

  const [filterFolder, setFilterFolder] = useState<string | null>(initialFolderName);
  const [backups, setBackups] = useState<WorldBackupEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [creating, setCreating] = useState(false);
  const [busyFile, setBusyFile] = useState<string | null>(null);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  const [restoreTarget, setRestoreTarget] = useState<string | null>(null);
  const [restoreMode, setRestoreMode] = useState<WorldRestoreMode>("overwrite");
  const [targetFolderName, setTargetFolderName] = useState("");

  const loadBackups = useCallback(
    async (folder: string | null) => {
      setLoading(true);
      setError(null);
      try {
        const list = await api.worldListBackups(instanceId, folder);
        setBackups(list);
      } catch (err) {
        setError(normalizeCoreError(err));
      } finally {
        setLoading(false);
      }
    },
    [instanceId],
  );

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      setFilterFolder(initialFolderName);
      setRestoreTarget(null);
      setError(null);
      if (!dialog.open) dialog.showModal();
      loadBackups(initialFolderName);
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open, initialFolderName, loadBackups]);

  async function handleCreateForFilteredWorld() {
    if (!filterFolder || creating) return;
    setCreating(true);
    setError(null);
    try {
      const res = await api.worldBackup(instanceId, filterFolder);
      await loadBackups(filterFolder);
      onNotify("Backup criado", `${filterFolder} · ${formatBytes(res.sizeBytes)}`);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setCreating(false);
    }
  }

  async function handleRestore(entry: WorldBackupEntry) {
    if (busyFile || isRunning) return;
    setBusyFile(entry.fileName);
    setError(null);
    try {
      const res = await api.worldRestoreBackup(instanceId, {
        backupFileName: entry.fileName,
        mode: restoreMode,
        targetFolderName: restoreMode === "newFolder" ? targetFolderName.trim() || null : null,
      });
      setRestoreTarget(null);
      onRestored();
      onNotify(
        "Mundo restaurado",
        res.mode === "newFolder"
          ? `Restaurado em ${res.world.folderName}`
          : `${res.world.name} restaurado com sucesso`,
      );
      onClose();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyFile(null);
    }
  }

  async function handleDelete(entry: WorldBackupEntry) {
    if (busyFile) return;
    setBusyFile(entry.fileName);
    setError(null);
    try {
      await api.worldDeleteBackup(instanceId, entry.fileName, true);
      setBackups((prev) => prev.filter((b) => b.fileName !== entry.fileName));
      if (restoreTarget === entry.fileName) setRestoreTarget(null);
      onNotify("Backup de mundo removido", entry.fileName);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyFile(null);
    }
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    if (busyFile || creating) return;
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
        if (busyFile || creating) {
          e.preventDefault();
          return;
        }
        onClose();
      }}
      onClick={handleBackdropClick}
      aria-labelledby="world-backups-title"
      className="m-0 mx-auto my-auto w-[min(700px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet relative flex max-h-[82vh] flex-col overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
              <History size={16} />
            </span>
            <div>
              <h2 id="world-backups-title" className="text-sm font-semibold text-onyx-ink">
                Backups de Mundos
              </h2>
              <p className="text-xs text-onyx-muted">
                {filterFolder ? `Filtrado: ${filterFolder}` : "Todos os mundos desta instancia"}
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            {filterFolder ? (
              <>
                <button
                  type="button"
                  disabled={creating || Boolean(busyFile)}
                  onClick={() => {
                    setFilterFolder(null);
                    loadBackups(null);
                  }}
                  className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-[11px] font-medium text-onyx-secondary hover:text-onyx-ink disabled:opacity-45"
                >
                  Ver todos
                </button>
                <button
                  type="button"
                  disabled={creating || Boolean(busyFile)}
                  onClick={handleCreateForFilteredWorld}
                  className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                >
                  {creating ? <Loader2 size={12} className="spin-fast" /> : <Archive size={12} />}
                  <span>Novo Backup</span>
                </button>
              </>
            ) : null}

            <button
              type="button"
              onClick={onClose}
              disabled={Boolean(busyFile) || creating}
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

        {isRunning ? (
          <div className="border-b border-onyx-border bg-status-warn/10 px-5 py-2 text-xs text-status-warn">
            Feche a instancia antes de restaurar um backup de mundo.
          </div>
        ) : null}

        {/* Backups List */}
        <div className="flex-1 space-y-2.5 overflow-y-auto p-5">
          {loading ? (
            <div className="flex h-40 items-center justify-center text-xs text-onyx-muted">
              <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
              Carregando backups...
            </div>
          ) : backups.length === 0 ? (
            <div className="flex h-40 flex-col items-center justify-center gap-2 text-center text-xs text-onyx-muted">
              <Archive size={22} className="text-onyx-muted/60" />
              <span>Nenhum backup de mundo encontrado.</span>
            </div>
          ) : (
            backups.map((b) => {
              const restoring = restoreTarget === b.fileName;
              const isRowBusy = busyFile === b.fileName;
              return (
                <div
                  key={b.fileName}
                  className="rounded-xl border border-onyx-border bg-onyx-surface p-3.5"
                >
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate text-xs font-semibold text-onyx-ink">
                          {b.folderName}
                        </span>
                        <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                          {formatBytes(b.sizeBytes)}
                        </span>
                      </div>
                      <div className="font-mono-tech mt-0.5 flex flex-wrap items-center gap-2 text-[11px] text-onyx-muted">
                        <span className="truncate">{b.fileName}</span>
                        <span>· {formatRelativeUtc(b.createdAtUtc)}</span>
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-2">
                      <button
                        type="button"
                        disabled={Boolean(busyFile) || isRunning}
                        onClick={() => {
                          if (restoring) {
                            setRestoreTarget(null);
                          } else {
                            setRestoreTarget(b.fileName);
                            setRestoreMode("overwrite");
                            setTargetFolderName(`${b.folderName}_restored`);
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
                        disabled={Boolean(busyFile)}
                        onClick={() => handleDelete(b)}
                        title="Excluir backup"
                        className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger disabled:opacity-45"
                      >
                        {isRowBusy ? (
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
                          onClick={() => setRestoreMode("overwrite")}
                          className={`cursor-pointer rounded-lg border px-2.5 py-1.5 text-xs font-medium ${
                            restoreMode === "overwrite"
                              ? "border-onyx-accent bg-onyx-accent/14 text-onyx-accent"
                              : "border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
                          }`}
                        >
                          Sobrescrever mundo ({b.folderName})
                        </button>
                        <button
                          type="button"
                          onClick={() => setRestoreMode("newFolder")}
                          className={`cursor-pointer rounded-lg border px-2.5 py-1.5 text-xs font-medium ${
                            restoreMode === "newFolder"
                              ? "border-onyx-accent bg-onyx-accent/14 text-onyx-accent"
                              : "border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
                          }`}
                        >
                          Restaurar em nova pasta
                        </button>
                      </div>

                      {restoreMode === "newFolder" ? (
                        <input
                          type="text"
                          value={targetFolderName}
                          onChange={(e) => setTargetFolderName(e.target.value)}
                          placeholder="Nome da nova pasta em saves/"
                          className="font-mono-tech h-8 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                        />
                      ) : (
                        <p className="text-[11px] text-onyx-muted">
                          Substitui o conteudo atual de saves/{b.folderName}/ por este backup.
                        </p>
                      )}

                      <div className="flex items-center justify-end gap-2">
                        <button
                          type="button"
                          onClick={() => setRestoreTarget(null)}
                          className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-secondary hover:text-onyx-ink"
                        >
                          Cancelar
                        </button>
                        <button
                          type="button"
                          disabled={
                            Boolean(busyFile) ||
                            isRunning ||
                            (restoreMode === "newFolder" && !targetFolderName.trim())
                          }
                          onClick={() => handleRestore(b)}
                          className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                        >
                          {isRowBusy ? <Loader2 size={12} className="spin-fast" /> : null}
                          <span>Confirmar restauracao</span>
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
            {backups.length} backup(s)
          </span>
          <button
            type="button"
            onClick={onClose}
            disabled={Boolean(busyFile) || creating}
            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink disabled:opacity-50"
          >
            Fechar
          </button>
        </div>
      </div>
    </dialog>
  );
}
