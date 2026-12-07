import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  Copy,
  Database,
  Download,
  FolderOpen,
  Globe,
  Loader2,
  RefreshCw,
  Search,
  Trash2,
  Upload,
} from "lucide-react";
import { api } from "../../lib/api";
import type {
  ContentQueueItem_Serialize,
  DataPackCopyResult,
  DataPackItem_Serialize,
  DataPackScope,
  InstanceSummary_Serialize,
  WorldSummary_Serialize,
} from "../../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../../lib/errors";
import { formatBytes, formatRelativeUtc, toImageDataUri } from "../../lib/format";
import { useWindowFocusRefresh } from "../../lib/useWindowFocusRefresh";
import { DownloadQueuePopover } from "../../components/DownloadQueuePopover";
import { ErrorBanner } from "../../components/ErrorBanner";
import { ModrinthBrowser } from "../../components/ModrinthBrowser";
import { ProviderBadge } from "../../components/ProviderBadge";

interface InstanceDataPacksViewProps {
  instance: InstanceSummary_Serialize;
  initialWorldFolder: string | null;
  browsing: boolean;
  onSetBrowsing: (v: boolean) => void;
  queueItems: ContentQueueItem_Serialize[];
  onCancelQueueItem: (taskId: string) => void;
  onClearFinishedQueue: (instanceId: string | null) => void;
  onNotify: (
    title: string,
    msg?: string,
    options?: {
      onUndo?: () => void | Promise<void>;
      onCommit?: () => void | Promise<void>;
    },
  ) => void;
}

export function InstanceDataPacksView({
  instance,
  initialWorldFolder,
  browsing,
  onSetBrowsing,
  queueItems,
  onCancelQueueItem,
  onClearFinishedQueue,
  onNotify,
}: InstanceDataPacksViewProps) {
  const [worlds, setWorlds] = useState<WorldSummary_Serialize[]>([]);
  const [scope, setScope] = useState<DataPackScope>(
    initialWorldFolder
      ? { kind: "world", worldFolder: initialWorldFolder }
      : { kind: "global" },
  );
  const [packs, setPacks] = useState<DataPackItem_Serialize[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [filter, setFilter] = useState("");
  const [busyFile, setBusyFile] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const [copying, setCopying] = useState(false);
  const [copyFeedback, setCopyFeedback] = useState<DataPackCopyResult | null>(null);
  const [syncTargetWorld, setSyncTargetWorld] = useState<string>("");
  const [failedIcons, setFailedIcons] = useState<Set<string>>(new Set());
  const prevCompletedRef = useRef(0);

  const isRunning = instance.runState === "running" || instance.runState === "preparing";

  // Sync scope if user navigates here from a specific world card
  useEffect(() => {
    if (initialWorldFolder) {
      setScope({ kind: "world", worldFolder: initialWorldFolder });
    }
  }, [initialWorldFolder]);

  const loadWorlds = useCallback(async () => {
    try {
      const list = await api.worldList(instance.id);
      setWorlds(list);
      setSyncTargetWorld((prev) => prev || (list[0]?.folderName ?? ""));
    } catch {
      // Ignore world list error
    }
  }, [instance.id]);

  // Load worlds list for scope selector and global->world sync
  useEffect(() => {
    void loadWorlds();
  }, [loadWorlds]);

  const loadPacks = useCallback(
    async (options?: { silent?: boolean }) => {
      if (!options?.silent) {
        setLoading(true);
        setError(null);
      }
      try {
        const list = await api.datapackList(instance.id, scope);
        setPacks(list);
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
    [instance.id, scope],
  );

  useEffect(() => {
    setCopyFeedback(null);
    loadPacks();
  }, [loadPacks]);

  useWindowFocusRefresh(() => {
    void loadWorlds();
    void loadPacks({ silent: true });
  }, !browsing);

  // Reload whenever a queued datapack finishes installing
  const completedQueueCount = useMemo(
    () =>
      queueItems.filter((q) => q.instanceId === instance.id && q.status === "installed").length,
    [queueItems, instance.id],
  );

  useEffect(() => {
    if (completedQueueCount > prevCompletedRef.current) {
      loadPacks();
    }
    prevCompletedRef.current = completedQueueCount;
  }, [completedQueueCount, loadPacks]);

  const installedVersionsByProject = useMemo(() => {
    const map = new Map<string, string | null>();
    for (const p of packs) {
      if (p.projectId) map.set(p.projectId, p.versionId);
    }
    return map;
  }, [packs]);

  async function handleToggle(pack: DataPackItem_Serialize) {
    if (isRunning || busyFile) return;
    setBusyFile(pack.fileName);
    setError(null);
    try {
      const updated = await api.datapackToggle(
        instance.id,
        scope,
        pack.fileName,
        !pack.enabled,
      );
      setPacks((prev) => prev.map((p) => (p.fileName === pack.fileName ? updated : p)));
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyFile(null);
    }
  }

  function handleRemove(pack: DataPackItem_Serialize) {
    if (isRunning) return;
    setPacks((prev) => prev.filter((p) => p.fileName !== pack.fileName));
    onNotify("Data Pack removido", pack.name, {
      onUndo: () => {
        setPacks((prev) =>
          prev.some((p) => p.fileName === pack.fileName) ? prev : [pack, ...prev],
        );
      },
      onCommit: async () => {
        try {
          await api.datapackRemove(instance.id, scope, pack.fileName, true);
        } catch (err) {
          setError(normalizeCoreError(err));
          loadPacks();
        }
      },
    });
  }

  async function handleImportZip() {
    if (isRunning || importing) return;
    setError(null);
    try {
      const picked = await api.pickDataPackFile();
      if (!picked) return;
      setImporting(true);
      await api.datapackImport(instance.id, scope, picked);
      await loadPacks();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setImporting(false);
    }
  }

  async function handleCopyGlobalToWorld(worldFolder: string) {
    if (isRunning || copying || !worldFolder) return;
    setCopying(true);
    setError(null);
    setCopyFeedback(null);
    try {
      const result = await api.datapackCopyGlobalToWorld(instance.id, worldFolder, null);
      setCopyFeedback(result);
      if (scope.kind === "world" && scope.worldFolder === worldFolder) {
        await loadPacks();
      }
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setCopying(false);
    }
  }

  const filtered = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return packs;
    return packs.filter(
      (p) =>
        p.name.toLowerCase().includes(q) ||
        p.fileName.toLowerCase().includes(q) ||
        (p.description ?? "").toLowerCase().includes(q),
    );
  }, [packs, filter]);

  const enabledCount = useMemo(() => packs.filter((p) => p.enabled).length, [packs]);
  const selectedWorldObj =
    scope.kind === "world" ? worlds.find((w) => w.folderName === scope.worldFolder) : null;

  if (browsing) {
    return (
      <ModrinthBrowser
        instance={instance}
        kind="datapack"
        dataPackScope={scope}
        installedVersionsByProject={installedVersionsByProject}
        installedItems={packs.map((p) => ({
          provider: p.provider,
          projectId: p.projectId,
          versionId: p.versionId,
          name: p.name,
          fileName: p.fileName,
        }))}
        queueItems={queueItems}
        onCancelQueueItem={onCancelQueueItem}
        onClearFinishedQueue={onClearFinishedQueue}
        onModsChanged={loadPacks}
        onNotify={(title, msg) => onNotify(title, msg)}
      />
    );
  }

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto flex w-full max-w-6xl flex-col gap-4 p-6">
      {/* Scope Selector Strip */}
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-onyx-border bg-onyx-surface px-4 py-2.5">
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => setScope({ kind: "global" })}
            className={`anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border px-3 text-xs font-medium ${
              scope.kind === "global"
                ? "border-onyx-accent/50 bg-onyx-accent/14 text-onyx-accent"
                : "border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
            }`}
          >
            <Database size={13} />
            Pasta Global
          </button>

          {worlds.length > 0 ? (
            <div className="flex items-center gap-1.5">
              <Globe
                size={13}
                className={scope.kind === "world" ? "text-onyx-accent" : "text-onyx-muted"}
              />
              <select
                aria-label="Selecionar mundo para Data Packs"
                value={scope.kind === "world" ? scope.worldFolder : ""}
                onChange={(e) => {
                  const val = e.target.value;
                  if (val) setScope({ kind: "world", worldFolder: val });
                  else setScope({ kind: "global" });
                }}
                className={`h-8 rounded-lg border px-2.5 text-xs focus:border-onyx-accent focus:outline-none ${
                  scope.kind === "world"
                    ? "border-onyx-accent/50 bg-onyx-accent/10 font-medium text-onyx-ink"
                    : "border-onyx-border bg-onyx-canvas text-onyx-secondary"
                }`}
              >
                <option value="" className="bg-onyx-dock">
                  Escolher mundo...
                </option>
                {worlds.map((w) => (
                  <option key={w.folderName} value={w.folderName} className="bg-onyx-dock">
                    Mundo: {w.name}
                  </option>
                ))}
              </select>
            </div>
          ) : (
            <span className="text-[11px] text-onyx-muted">
              Nenhum mundo em saves/ ainda.
            </span>
          )}
        </div>

        <span className="font-mono-tech text-[11px] text-onyx-muted">
          {scope.kind === "global"
            ? "Escopo: Pasta global da instância"
            : `Escopo: saves/${scope.worldFolder}/datapacks/`}
        </span>
      </div>

      {/* Main Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-2.5">
        <div className="flex min-w-[200px] flex-1 items-center gap-2.5">
          <div className="relative w-full max-w-xs">
            <Search
              size={14}
              className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-onyx-muted"
            />
            <input
              type="text"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder="Filtrar data packs..."
              className="h-9 w-full rounded-lg border border-onyx-border bg-onyx-surface pl-9 pr-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
            />
          </div>
          <span className="font-mono-tech shrink-0 text-xs text-onyx-muted">
            {enabledCount}/{packs.length} ativos
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {queueItems.some((q) => q.instanceId === instance.id) ? (
            <DownloadQueuePopover
              items={queueItems.filter((q) => q.instanceId === instance.id)}
              onCancelItem={onCancelQueueItem}
              onClearFinished={() => onClearFinishedQueue(instance.id)}
            />
          ) : null}

          {scope.kind === "world" ? (
            <button
              type="button"
              disabled={isRunning || copying}
              onClick={() => handleCopyGlobalToWorld(scope.worldFolder)}
              className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
            >
              {copying ? (
                <Loader2 size={13} className="spin-fast text-onyx-accent" />
              ) : (
                <Copy size={13} />
              )}
              <span>Copiar da Pasta Global</span>
            </button>
          ) : worlds.length > 0 && packs.length > 0 ? (
            <div className="inline-flex h-9 items-center overflow-hidden rounded-lg border border-onyx-border bg-onyx-surface">
              <select
                aria-label="Mundo destino para cópia"
                value={syncTargetWorld}
                onChange={(e) => setSyncTargetWorld(e.target.value)}
                className="h-full bg-transparent px-2 text-xs text-onyx-secondary focus:outline-none"
              >
                {worlds.map((w) => (
                  <option key={w.folderName} value={w.folderName} className="bg-onyx-dock">
                    {w.name}
                  </option>
                ))}
              </select>
              <button
                type="button"
                disabled={isRunning || copying || !syncTargetWorld}
                onClick={() => handleCopyGlobalToWorld(syncTargetWorld)}
                className="anim-btn inline-flex h-full cursor-pointer items-center gap-1.5 border-l border-onyx-border px-2.5 text-xs font-medium text-onyx-ink hover:bg-onyx-hover disabled:opacity-45"
              >
                {copying ? (
                  <Loader2 size={12} className="spin-fast text-onyx-accent" />
                ) : (
                  <Copy size={12} />
                )}
                <span>Copiar para Mundo</span>
              </button>
            </div>
          ) : null}

          <button
            type="button"
            disabled={isRunning || importing}
            onClick={handleImportZip}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
          >
            {importing ? (
              <Loader2 size={13} className="spin-fast text-onyx-accent" />
            ) : (
              <Upload size={13} />
            )}
            <span>Importar .zip</span>
          </button>

          <button
            type="button"
            onClick={() => loadPacks()}
            disabled={loading}
            aria-label="Atualizar lista"
            className="anim-btn inline-flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
          >
            <RefreshCw size={14} className={loading ? "spin-fast text-onyx-accent" : ""} />
          </button>

          <button
            type="button"
            onClick={() => api.datapackOpenFolder(instance.id, scope)}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
          >
            <FolderOpen size={14} />
            <span>Abrir Pasta</span>
          </button>

          <button
            type="button"
            onClick={() => onSetBrowsing(true)}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-45"
          >
            <Download size={14} />
            <span>Baixar Data Packs</span>
          </button>
        </div>
      </div>

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {copyFeedback ? (
        <div className="flex items-center justify-between gap-2 rounded-xl border border-onyx-accent/40 bg-onyx-accent/10 px-4 py-2.5 text-xs text-onyx-ink">
          <span className="inline-flex items-center gap-2">
            <Check size={14} className="text-onyx-accent" />
            <span>
              Sincronização com <strong className="font-mono-tech">{copyFeedback.worldFolder}</strong>:{" "}
              <span className="font-mono-tech font-semibold">{copyFeedback.copiedCount}</span>{" "}
              copiado(s)
              {copyFeedback.skippedExisting > 0
                ? `, ${copyFeedback.skippedExisting} já existente(s)`
                : ""}
              .
            </span>
          </span>
          <button
            type="button"
            onClick={() => setCopyFeedback(null)}
            className="cursor-pointer text-[11px] text-onyx-secondary hover:text-onyx-ink"
          >
            Fechar
          </button>
        </div>
      ) : null}

      {isRunning ? (
        <div className="rounded-xl border border-status-warn/35 bg-status-warn/10 px-4 py-3 text-xs text-onyx-ink">
          A instância está em execução. Feche o jogo para ativar, desativar, importar ou remover data packs.
        </div>
      ) : null}

      {/* Data Packs List */}
      {loading && packs.length === 0 ? (
        <div className="flex h-48 items-center justify-center text-xs text-onyx-muted">
          <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
          Carregando data packs...
        </div>
      ) : filtered.length === 0 ? (
        <div className="flex flex-col items-center justify-center gap-3 rounded-2xl border border-dashed border-onyx-border bg-onyx-surface/50 px-6 py-14 text-center">
          <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-onyx-border bg-onyx-surface text-onyx-accent">
            <Database size={22} />
          </div>
          <div className="space-y-1">
            <p className="text-sm font-semibold text-onyx-ink">
              {filter.trim()
                ? "Nenhum data pack corresponde à busca"
                : scope.kind === "global"
                  ? "Nenhum data pack global instalado"
                  : `Nenhum data pack em ${selectedWorldObj?.name ?? scope.worldFolder}`}
            </p>
            <p className="max-w-md text-xs text-onyx-muted">
              Baixe diretamente do Modrinth, importe um arquivo .zip local ou copie da Pasta Global.
            </p>
          </div>
          {packs.length === 0 ? (
            <button
              type="button"
              onClick={() => onSetBrowsing(true)}
              className="anim-btn mt-1 inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
            >
              <Download size={14} />
              <span>Baixar Data Packs</span>
            </button>
          ) : null}
        </div>
      ) : (
        <div className="space-y-2">
          {filtered.map((pack) => {
            const iconSrc = !failedIcons.has(pack.fileName)
              ? toImageDataUri(pack.iconBase64)
              : null;
            const busy = busyFile === pack.fileName;
            return (
              <div
                key={pack.fileName}
                className={`onyx-facet flex items-center justify-between gap-4 rounded-xl border px-4 py-3 transition-colors ${
                  pack.enabled
                    ? "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
                    : "border-onyx-border/60 bg-onyx-surface/50 opacity-75"
                }`}
              >
                <div className="flex min-w-0 flex-1 items-center gap-3">
                  {iconSrc ? (
                    <img
                      src={iconSrc}
                      alt=""
                      onError={() =>
                        setFailedIcons((prev) => new Set(prev).add(pack.fileName))
                      }
                      className="h-10 w-10 shrink-0 rounded-lg border border-onyx-border bg-onyx-raised object-cover"
                    />
                  ) : (
                    <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-onyx-accent">
                      <Database size={18} />
                    </span>
                  )}

                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="truncate text-sm font-semibold text-onyx-ink">
                        {pack.name}
                      </span>
                      {pack.version ? (
                        <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                          {pack.version}
                        </span>
                      ) : null}
                      <ProviderBadge provider={pack.provider} />
                      {pack.packFormat !== null ? (
                        <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-muted">
                          format {pack.packFormat}
                        </span>
                      ) : null}
                      {!pack.hasDataDir ? (
                        <span className="inline-flex items-center gap-1 rounded border border-status-warn/40 bg-status-warn/12 px-1.5 py-0.5 text-[10px] font-medium text-status-warn">
                          <AlertTriangle size={10} />
                          Sem pasta data/
                        </span>
                      ) : null}
                    </div>
                    {pack.description ? (
                      <p className="mt-0.5 truncate text-xs text-onyx-secondary">
                        {pack.description}
                      </p>
                    ) : null}
                    <div className="font-mono-tech mt-0.5 flex items-center gap-2 text-[11px] text-onyx-muted">
                      <span className="truncate">{pack.fileName}</span>
                      <span>· {formatBytes(pack.sizeBytes)}</span>
                      <span>· {formatRelativeUtc(pack.modifiedAtUtc)}</span>
                    </div>
                  </div>
                </div>

                <div className="flex shrink-0 items-center gap-2.5">
                  <button
                    type="button"
                    role="switch"
                    aria-checked={pack.enabled}
                    aria-label={pack.enabled ? `Desativar ${pack.name}` : `Ativar ${pack.name}`}
                    disabled={isRunning || busy}
                    onClick={() => handleToggle(pack)}
                    className={`relative inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full border transition-colors disabled:opacity-45 ${
                      pack.enabled
                        ? "border-onyx-accent/60 bg-onyx-accent"
                        : "border-onyx-border-strong bg-onyx-canvas"
                    }`}
                  >
                    <span
                      className={`inline-block h-3.5 w-3.5 rounded-full bg-onyx-on-accent transition-transform ${
                        pack.enabled ? "translate-x-4" : "translate-x-0.5 bg-onyx-muted"
                      }`}
                    />
                  </button>

                  <button
                    type="button"
                    disabled={isRunning || busy}
                    onClick={() => handleRemove(pack)}
                    aria-label={`Remover ${pack.name}`}
                    className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-canvas p-2 text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger disabled:opacity-45"
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
      </div>
    </div>
  );
}
