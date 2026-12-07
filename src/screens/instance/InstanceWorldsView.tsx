import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  Archive,
  Check,
  Copy,
  Database,
  Download,
  Files,
  FolderOpen,
  Globe,
  History,
  Loader2,
  Pencil,
  Play,
  RefreshCw,
  Trash2,
  Upload,
} from "lucide-react";
import { api } from "../../lib/api";
import type { InstanceSummary_Serialize, WorldSummary_Serialize } from "../../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../../lib/errors";
import { formatBytes, formatRelativeUtc, toImageDataUri } from "../../lib/format";
import { useWindowFocusRefresh } from "../../lib/useWindowFocusRefresh";
import { ErrorBanner } from "../../components/ErrorBanner";
import { RenameWorldModal } from "../../components/RenameWorldModal";
import { WorldBackupsModal } from "../../components/WorldBackupsModal";

interface InstanceWorldsViewProps {
  instance: InstanceSummary_Serialize;
  onQuickPlayWorld: (folderName: string) => void;
  onOpenDataPacks: (folderName: string) => void;
  onNotify: (
    title: string,
    msg?: string,
    options?: {
      onUndo?: () => void | Promise<void>;
      onCommit?: () => void | Promise<void>;
    },
  ) => void;
}

const GAME_MODE_LABELS: Record<WorldSummary_Serialize["gameMode"], string> = {
  survival: "Sobrevivência",
  creative: "Criativo",
  adventure: "Aventura",
  spectator: "Espectador",
  unknown: "Desconhecido",
};

export function InstanceWorldsView({
  instance,
  onQuickPlayWorld,
  onOpenDataPacks,
  onNotify,
}: InstanceWorldsViewProps) {
  const [worlds, setWorlds] = useState<WorldSummary_Serialize[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [busyFolder, setBusyFolder] = useState<string | null>(null);
  const [copiedSeed, setCopiedSeed] = useState<string | null>(null);
  const [duplicatingFolder, setDuplicatingFolder] = useState<string | null>(null);
  const [dupName, setDupName] = useState("");
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const [backupsModalOpen, setBackupsModalOpen] = useState(false);
  const [backupsFilterFolder, setBackupsFilterFolder] = useState<string | null>(null);
  const [renamingWorld, setRenamingWorld] = useState<WorldSummary_Serialize | null>(null);
  const isRunning = instance.runState === "running" || instance.runState === "preparing";
  const [failedIcons, setFailedIcons] = useState<Set<string>>(() => new Set());

  const loadWorlds = useCallback(
    async (options?: { silent?: boolean }) => {
      if (!options?.silent) {
        setLoading(true);
        setError(null);
      }
      try {
        const list = await api.worldList(instance.id);
        setWorlds(list);
      } catch (err) {
        if (!options?.silent) {
          setError(normalizeCoreError(err));
        }
      } finally {
        if (!options?.silent) {
          setLoading(false);
        }
      }
    },
    [instance.id],
  );

  useEffect(() => {
    loadWorlds();
  }, [loadWorlds]);

  useWindowFocusRefresh(() => {
    void loadWorlds({ silent: true });
  });

  async function handleBackup(world: WorldSummary_Serialize) {
    setBusyFolder(world.folderName);
    setError(null);
    try {
      await api.worldBackup(instance.id, world.folderName);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyFolder(null);
    }
  }

  async function handleImportZip() {
    if (importing || isRunning) return;
    setError(null);
    const zipPath = await api.pickWorldZipFile();
    if (!zipPath) return;
    setImporting(true);
    try {
      const res = await api.worldImportZip(instance.id, zipPath, null);
      await loadWorlds();
      onNotify("Mundo importado", `${res.world.name} · ${res.filesExtracted} arquivo(s)`);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setImporting(false);
    }
  }

  async function handleExportZip(world: WorldSummary_Serialize) {
    if (isRunning || busyFolder) return;
    setError(null);
    const outputPath = await api.pickSaveZipPath(world.folderName);
    if (!outputPath) return;
    setBusyFolder(world.folderName);
    try {
      const res = await api.worldExportZip(instance.id, world.folderName, outputPath);
      onNotify("Mundo exportado", `${res.folderName} · ${formatBytes(res.sizeBytes)}`);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyFolder(null);
    }
  }

  async function handleDuplicate(world: WorldSummary_Serialize) {
    const trimmed = dupName.trim();
    if (!trimmed) return;
    setBusyFolder(world.folderName);
    setError(null);
    try {
      await api.worldDuplicate(instance.id, world.folderName, trimmed);
      setDuplicatingFolder(null);
      setDupName("");
      await loadWorlds();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyFolder(null);
    }
  }

  async function handleDelete(world: WorldSummary_Serialize) {
    setError(null);
    setWorlds((prev) => prev.filter((w) => w.folderName !== world.folderName));
    setConfirmDelete(null);
    onNotify("Mundo removido", world.name, {
      onUndo: () => {
        setWorlds((prev) =>
          prev.some((w) => w.folderName === world.folderName) ? prev : [world, ...prev],
        );
      },
      onCommit: async () => {
        try {
          await api.worldDelete(instance.id, world.folderName, true);
        } catch (err) {
          setError(normalizeCoreError(err));
          loadWorlds();
        }
      },
    });
  }

  async function handleCopySeed(seed: string) {
    try {
      await navigator.clipboard.writeText(seed);
      setCopiedSeed(seed);
      window.setTimeout(() => setCopiedSeed(null), 1600);
    } catch {
      // Ignore
    }
  }

  return (
    <div className="mx-auto flex w-full max-w-6xl flex-col gap-4 p-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-sm font-semibold text-onyx-ink">Mundos Salvos</h2>
          <p className="text-xs text-onyx-muted">
            Metadados lidos de <span className="font-mono-tech">saves/*/level.dat</span>.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={importing || isRunning}
            onClick={handleImportZip}
            title={isRunning ? "Feche a instância para importar um mundo" : "Importar mapa .zip"}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-45"
          >
            {importing ? <Loader2 size={14} className="spin-fast" /> : <Upload size={14} />}
            <span>{importing ? "Importando..." : "Importar .zip"}</span>
          </button>
          <button
            type="button"
            onClick={() => {
              setBackupsFilterFolder(null);
              setBackupsModalOpen(true);
            }}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-ink hover:border-onyx-accent/50 hover:text-onyx-accent"
          >
            <History size={14} />
            <span>Restaurar / Backups</span>
          </button>
          <button
            type="button"
            onClick={() => loadWorlds()}
            disabled={loading}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
          >
            <RefreshCw size={14} className={loading ? "spin-fast" : ""} />
            <span>Atualizar</span>
          </button>
        </div>
      </div>

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {loading ? (
        <div className="flex h-48 items-center justify-center text-xs text-onyx-muted">
          <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
          Lendo mundos salvos...
        </div>
      ) : worlds.length === 0 ? (
        <div className="flex flex-col items-center justify-center gap-3 rounded-2xl border border-dashed border-onyx-border bg-onyx-surface/50 py-14 text-center">
          <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-onyx-border bg-onyx-surface text-onyx-accent">
            <Globe size={22} />
          </div>
          <div className="space-y-1">
            <p className="text-sm font-semibold text-onyx-ink">Nenhum mundo salvo ainda</p>
            <p className="text-xs text-onyx-muted">
              Crie um mundo no jogo ou importe um mapa .zip para começar.
            </p>
          </div>
          <button
            type="button"
            disabled={importing || isRunning}
            onClick={handleImportZip}
            className="anim-btn mt-1 inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-45"
          >
            {importing ? <Loader2 size={14} className="spin-fast" /> : <Upload size={14} />}
            <span>Importar .zip</span>
          </button>
        </div>
      ) : (
        <div className="space-y-3">
          {worlds.map((world, idx) => {
            const busy = busyFolder === world.folderName;
            const canQuickPlay = world.supportsQuickPlay && !world.corrupted && instance.runState === "idle";
            return (
              <div
                key={world.folderName}
                style={{ animationDelay: `${Math.min(idx, 8) * 20}ms` }}
                className="stagger-in onyx-facet rounded-xl border border-onyx-border bg-onyx-surface p-4"
              >
                <div className="flex flex-wrap items-center justify-between gap-4">
                  <div className="flex min-w-0 items-center gap-3.5">
                    {(() => {
                      const iconSrc = !failedIcons.has(world.folderName)
                        ? toImageDataUri(world.iconBase64)
                        : null;
                      return iconSrc ? (
                        <img
                          src={iconSrc}
                          alt={world.name}
                          onError={() =>
                            setFailedIcons((prev) => new Set(prev).add(world.folderName))
                          }
                          className="h-14 w-14 shrink-0 rounded-xl border border-onyx-border object-cover"
                        />
                      ) : (
                        <div className="flex h-14 w-14 shrink-0 items-center justify-center rounded-xl border border-onyx-border bg-onyx-canvas text-onyx-accent">
                          <Globe size={22} />
                        </div>
                      );
                    })()}

                    <div className="min-w-0 space-y-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate text-sm font-semibold text-onyx-ink">
                          {world.name}
                        </span>
                        <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                          {GAME_MODE_LABELS[world.gameMode]}
                        </span>
                        {world.hardcore ? (
                          <span className="font-mono-tech rounded border border-status-danger/45 bg-status-danger/12 px-1.5 py-0.5 text-[10px] font-semibold text-status-danger">
                            Hardcore
                          </span>
                        ) : null}
                        {world.corrupted ? (
                          <span className="inline-flex items-center gap-1 rounded border border-status-danger/45 bg-status-danger/12 px-1.5 py-0.5 text-[10px] font-semibold text-status-danger">
                            <AlertTriangle size={10} /> level.dat corrompido
                          </span>
                        ) : null}
                      </div>

                      <div className="font-mono-tech flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-onyx-muted">
                        <span>pasta: {world.folderName}</span>
                        {world.minecraftVersion ? <span>MC {world.minecraftVersion}</span> : null}
                        <span>{formatBytes(world.sizeBytes)}</span>
                        <span>{formatRelativeUtc(world.lastPlayedAtUtc)}</span>
                        {world.seed ? (
                          <button
                            type="button"
                            onClick={() => handleCopySeed(world.seed!)}
                            className="inline-flex cursor-pointer items-center gap-1 text-onyx-secondary hover:text-onyx-accent"
                            title="Copiar seed"
                          >
                            <span>seed: {world.seed}</span>
                            {copiedSeed === world.seed ? (
                              <Check size={11} className="text-onyx-accent" />
                            ) : (
                              <Copy size={11} />
                            )}
                          </button>
                        ) : null}
                      </div>
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => onOpenDataPacks(world.folderName)}
                      title="Gerenciar Data Packs deste mundo"
                      className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs font-medium text-onyx-secondary hover:border-onyx-accent/50 hover:text-onyx-accent"
                    >
                      <Database size={13} />
                      <span>Data Packs</span>
                    </button>

                    <button
                      type="button"
                      disabled={!canQuickPlay || busy}
                      onClick={() => onQuickPlayWorld(world.folderName)}
                      title={
                        !world.supportsQuickPlay
                          ? "QuickPlay disponível apenas no Minecraft 1.20+"
                          : world.corrupted
                            ? "Mundo com level.dat corrompido"
                            : "Abrir mundo direto"
                      }
                      className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:cursor-not-allowed disabled:opacity-40"
                    >
                      <Play size={12} fill="currentColor" strokeWidth={0} />
                      <span>Jogar</span>
                    </button>

                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => handleBackup(world)}
                      className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
                    >
                      <Archive size={13} />
                      <span>Backup</span>
                    </button>

                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => {
                        setDuplicatingFolder(
                          duplicatingFolder === world.folderName ? null : world.folderName,
                        );
                        setDupName(`${world.folderName}_copia`);
                      }}
                      className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
                    >
                      <Files size={13} />
                      <span>Duplicar</span>
                    </button>

                    <button
                      type="button"
                      disabled={busy || isRunning || world.corrupted}
                      onClick={() => setRenamingWorld(world)}
                      title={
                        isRunning
                          ? "Feche a instância para renomear este mundo"
                          : world.corrupted
                            ? "Mundo com level.dat corrompido"
                            : "Renomear mundo"
                      }
                      className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-onyx-accent/50 hover:text-onyx-accent disabled:opacity-45"
                    >
                      <Pencil size={13} />
                    </button>

                    <button
                      type="button"
                      disabled={busy || isRunning}
                      onClick={() => handleExportZip(world)}
                      title={
                        isRunning
                          ? "Feche a instância para exportar este mundo"
                          : "Exportar mundo (.zip)"
                      }
                      className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-onyx-accent/50 hover:text-onyx-accent disabled:opacity-45"
                    >
                      <Download size={13} />
                    </button>

                    <button
                      type="button"
                      onClick={() => {
                        setBackupsFilterFolder(world.folderName);
                        setBackupsModalOpen(true);
                      }}
                      title="Ver e restaurar backups deste mundo"
                      className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-onyx-accent/50 hover:text-onyx-accent"
                    >
                      <History size={13} />
                    </button>

                    <button
                      type="button"
                      onClick={() => api.worldOpenFolder(instance.id, world.folderName).catch(() => {})}
                      title="Abrir pasta do mundo"
                      className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
                    >
                      <FolderOpen size={13} />
                    </button>

                    <button
                      type="button"
                      disabled={busy}
                      onClick={() =>
                        setConfirmDelete(confirmDelete === world.folderName ? null : world.folderName)
                      }
                      title="Excluir mundo"
                      className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger disabled:opacity-45"
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                </div>

                {/* Inline Duplicate Prompt */}
                {duplicatingFolder === world.folderName ? (
                  <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-onyx-border pt-3">
                    <span className="text-xs text-onyx-secondary">Nova pasta:</span>
                    <input
                      type="text"
                      value={dupName}
                      onChange={(e) => setDupName(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") handleDuplicate(world);
                      }}
                      className="font-mono-tech h-8 w-56 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-ink focus:border-onyx-accent/60 focus:outline-none"
                    />
                    <button
                      type="button"
                      disabled={!dupName.trim() || busy}
                      onClick={() => handleDuplicate(world)}
                      className="anim-btn h-8 cursor-pointer rounded-lg bg-onyx-accent px-3 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-45"
                    >
                      Confirmar cópia
                    </button>
                    <button
                      type="button"
                      onClick={() => setDuplicatingFolder(null)}
                      className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border px-2.5 text-xs text-onyx-secondary hover:text-onyx-ink"
                    >
                      Cancelar
                    </button>
                  </div>
                ) : null}

                {/* Inline Delete Confirm */}
                {confirmDelete === world.folderName ? (
                  <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-status-danger/40 bg-status-danger/10 px-3 py-2">
                    <span className="text-xs text-onyx-ink">
                      Mover o mundo <span className="font-semibold">{world.name}</span> para a
                      Lixeira do Windows?
                    </span>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() => setConfirmDelete(null)}
                        className="anim-btn h-7 cursor-pointer rounded-md border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-secondary"
                      >
                        Cancelar
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => handleDelete(world)}
                        className="anim-btn h-7 cursor-pointer rounded-md bg-status-danger px-2.5 text-xs font-semibold text-white"
                      >
                        Mover para Lixeira
                      </button>
                    </div>
                  </div>
                ) : null}
              </div>
            );
          })}
        </div>
      )}

      <RenameWorldModal
        open={Boolean(renamingWorld)}
        instanceId={instance.id}
        world={renamingWorld}
        isRunning={isRunning}
        onClose={() => setRenamingWorld(null)}
        onRenamed={async (updated) => {
          await loadWorlds();
          onNotify("Mundo renomeado", `${updated.name} (saves/${updated.folderName})`);
        }}
      />

      <WorldBackupsModal
        open={backupsModalOpen}
        instanceId={instance.id}
        initialFolderName={backupsFilterFolder}
        isRunning={isRunning}
        onClose={() => setBackupsModalOpen(false)}
        onRestored={loadWorlds}
        onNotify={(title, msg) => onNotify(title, msg)}
      />
    </div>
  );
}
