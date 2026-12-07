import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  ArrowUpCircle,
  Download,
  FolderOpen,
  History,
  Loader2,
  Palette,
  RefreshCw,
  Search,
  Sparkles,
  Trash2,
} from "lucide-react";
import { api } from "../../lib/api";
import type {
  ContentQueueItem_Serialize,
  InstanceSummary_Serialize,
  LocalPackItem_Serialize,
} from "../../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../../lib/errors";
import { formatBytes, formatRelativeUtc, toImageDataUri } from "../../lib/format";
import { useWindowFocusRefresh } from "../../lib/useWindowFocusRefresh";
import { DownloadQueuePopover } from "../../components/DownloadQueuePopover";
import { ErrorBanner } from "../../components/ErrorBanner";
import { ModrinthBrowser } from "../../components/ModrinthBrowser";
import { PackUpdatesModal } from "../../components/PackUpdatesModal";
import { PackVersionSwitchModal } from "../../components/PackVersionSwitchModal";
import { ProviderBadge } from "../../components/ProviderBadge";

interface InstancePacksViewProps {
  instance: InstanceSummary_Serialize;
  kind: "resourcepack" | "shader";
  browsingModrinth: boolean;
  onSetBrowsingModrinth: (open: boolean) => void;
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

type PackSortKey = "name" | "installedAt" | "status";
type SortDir = "asc" | "desc";
interface PackSortState {
  key: PackSortKey;
  dir: SortDir;
}

const PACK_SORT_STORAGE_KEY = "onyx.packs.sort";
const DEFAULT_SORT_DIR: Record<PackSortKey, SortDir> = {
  name: "asc",
  installedAt: "desc",
  status: "desc",
};

function loadPackSortState(): PackSortState {
  try {
    const raw = window.localStorage.getItem(PACK_SORT_STORAGE_KEY);
    if (!raw) return { key: "name", dir: "asc" };
    const parsed = JSON.parse(raw) as Partial<PackSortState>;
    if (
      (parsed.key === "name" || parsed.key === "installedAt" || parsed.key === "status") &&
      (parsed.dir === "asc" || parsed.dir === "desc")
    ) {
      return { key: parsed.key, dir: parsed.dir };
    }
  } catch {
    // ignore
  }
  return { key: "name", dir: "asc" };
}

function parseUtcMs(raw: string): number {
  const ms = Date.parse(raw);
  return Number.isNaN(ms) ? 0 : ms;
}

export function InstancePacksView({
  instance,
  kind,
  browsingModrinth,
  onSetBrowsingModrinth,
  queueItems,
  onCancelQueueItem,
  onClearFinishedQueue,
  onNotify,
}: InstancePacksViewProps) {
  const [packs, setPacks] = useState<LocalPackItem_Serialize[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [search, setSearch] = useState("");
  const [busyFile, setBusyFile] = useState<string | null>(null);
  const [failedIcons, setFailedIcons] = useState<Set<string>>(() => new Set());
  const [projectIconUrls, setProjectIconUrls] = useState<Record<string, string | null>>({});
  const [updatesOpen, setUpdatesOpen] = useState(false);
  const [versionSwitchPack, setVersionSwitchPack] = useState<LocalPackItem_Serialize | null>(null);
  const [sortState, setSortState] = useState<PackSortState>(loadPackSortState);
  const hydratedPackKeysRef = useRef<Set<string>>(new Set());
  const requestedIconProjectsRef = useRef<Set<string>>(new Set());

  const isRunning = instance.runState === "running" || instance.runState === "preparing";
  const isShader = kind === "shader";
  const labelPlural = isShader ? "Shaders" : "Resourcepacks";
  const folderHint = isShader ? "shaderpacks/" : "resourcepacks/";
  const EmptyIcon = isShader ? Sparkles : Palette;

  const loadPacks = useCallback(
    async (options?: { silent?: boolean }) => {
      if (!options?.silent) {
        setLoading(true);
        setError(null);
      }
      try {
        const list = await api.contentListLocalPacks(instance.id, kind);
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
    [instance.id, kind],
  );

  useEffect(() => {
    loadPacks();
  }, [loadPacks]);

  useWindowFocusRefresh(() => {
    void loadPacks({ silent: true });
  }, !browsingModrinth);

  const prevBrowsingRef = useRef(browsingModrinth);
  useEffect(() => {
    if (prevBrowsingRef.current && !browsingModrinth) {
      loadPacks();
    }
    prevBrowsingRef.current = browsingModrinth;
  }, [browsingModrinth, loadPacks]);

  const prevInstalledCountRef = useRef(0);
  const instanceQueueItems = useMemo(
    () => queueItems.filter((q) => q.instanceId === instance.id),
    [queueItems, instance.id],
  );
  const installedQueueCount = useMemo(
    () => instanceQueueItems.filter((q) => q.status === "installed").length,
    [instanceQueueItems],
  );
  useEffect(() => {
    if (installedQueueCount > prevInstalledCountRef.current) {
      loadPacks();
    }
    prevInstalledCountRef.current = installedQueueCount;
  }, [installedQueueCount, loadPacks]);

  // Hydrate unlinked local/imported .zip packs so Modrinth projectId & icons load
  useEffect(() => {
    if (loading) return;
    const unhydratedFiles = packs
      .filter(
        (p) =>
          !p.iconBase64 &&
          !p.projectId &&
          !p.isDirectory &&
          !hydratedPackKeysRef.current.has(`${instance.id}:${kind}:${p.fileName.toLowerCase()}`),
      )
      .map((p) => p.fileName);
    if (unhydratedFiles.length === 0) return;
    for (const fileName of unhydratedFiles) {
      hydratedPackKeysRef.current.add(`${instance.id}:${kind}:${fileName.toLowerCase()}`);
    }
    let active = true;
    api
      .contentCheckPackUpdates(instance.id, kind, unhydratedFiles, "release", null)
      .then(() => {
        if (active) loadPacks({ silent: true });
      })
      .catch(() => {
        // Non-fatal if offline
      });
    return () => {
      active = false;
    };
  }, [loading, instance.id, kind, packs, loadPacks]);

  // Fetch Modrinth project iconUrl for shaders/packs that have no embedded pack.png
  useEffect(() => {
    const missingProjectIds = Array.from(
      new Set(
        packs
          .filter(
            (p) =>
              !p.iconBase64 &&
              p.projectId &&
              !requestedIconProjectsRef.current.has(p.projectId),
          )
          .map((p) => p.projectId!),
      ),
    );
    if (missingProjectIds.length === 0) return;
    missingProjectIds.forEach((id) => requestedIconProjectsRef.current.add(id));

    let active = true;
    Promise.allSettled(
      missingProjectIds.map(async (projectId) => {
        const detail = await api.contentGetProject(projectId);
        return { projectId, iconUrl: detail.iconUrl ?? null };
      }),
    ).then((results) => {
      if (!active) return;
      const updates: Record<string, string | null> = {};
      for (const r of results) {
        if (r.status === "fulfilled") {
          updates[r.value.projectId] = r.value.iconUrl;
        }
      }
      if (Object.keys(updates).length > 0) {
        setProjectIconUrls((prev) => ({ ...prev, ...updates }));
      }
    });
    return () => {
      active = false;
    };
  }, [packs]);

  const handleSortClick = useCallback((key: PackSortKey) => {
    setSortState((prev) => {
      const next: PackSortState =
        prev.key === key
          ? { key, dir: prev.dir === "asc" ? "desc" : "asc" }
          : { key, dir: DEFAULT_SORT_DIR[key] };
      try {
        window.localStorage.setItem(PACK_SORT_STORAGE_KEY, JSON.stringify(next));
      } catch {
        // ignore
      }
      return next;
    });
  }, []);

  async function handleToggle(pack: LocalPackItem_Serialize) {
    setBusyFile(pack.fileName);
    setError(null);
    try {
      const updated = await api.contentToggleLocalPack(
        instance.id,
        kind,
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

  async function handleRemove(pack: LocalPackItem_Serialize) {
    setError(null);
    setPacks((prev) => prev.filter((p) => p.fileName !== pack.fileName));
    onNotify(`${isShader ? "Shader" : "Resourcepack"} removido`, pack.name, {
      onUndo: () => {
        setPacks((prev) =>
          prev.some((p) => p.fileName === pack.fileName) ? prev : [pack, ...prev],
        );
      },
      onCommit: async () => {
        try {
          await api.contentRemoveLocalPack(instance.id, kind, pack.fileName, true);
        } catch (err) {
          setError(normalizeCoreError(err));
          loadPacks();
        }
      },
    });
  }

  async function handleOpenFolder() {
    try {
      await api.contentOpenFolder(instance.id, kind);
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const list = !q
      ? [...packs]
      : packs.filter(
          (p) =>
            p.name.toLowerCase().includes(q) ||
            p.fileName.toLowerCase().includes(q) ||
            (p.description?.toLowerCase().includes(q) ?? false),
        );

    const factor = sortState.dir === "asc" ? 1 : -1;
    list.sort((a, b) => {
      const byName = () => a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
      if (sortState.key === "name") {
        return byName() * factor;
      }
      if (sortState.key === "installedAt") {
        const diff = parseUtcMs(a.modifiedAtUtc) - parseUtcMs(b.modifiedAtUtc);
        return diff !== 0 ? diff * factor : byName();
      }
      const diff = Number(a.enabled) - Number(b.enabled);
      return diff !== 0 ? diff * factor : byName();
    });
    return list;
  }, [packs, search, sortState]);

  const installedVersionsByProject = useMemo(() => {
    const map = new Map<string, string | null>();
    for (const p of packs) {
      if (p.projectId) {
        map.set(p.projectId, p.versionId ?? null);
      }
    }
    return map;
  }, [packs]);

  if (browsingModrinth) {
    return (
      <ModrinthBrowser
        instance={instance}
        kind={kind}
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
        onNotify={onNotify}
      />
    );
  }

  const enabledCount = packs.filter((p) => p.enabled).length;

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto flex w-full max-w-6xl flex-col gap-4 p-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-3">
          <div className="relative">
            <Search
              size={14}
              className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-onyx-muted"
            />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={`Filtrar ${labelPlural.toLowerCase()}...`}
              className="h-9 w-64 rounded-lg border border-onyx-border bg-onyx-surface pl-9 pr-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
            />
          </div>
          <span className="font-mono-tech text-xs text-onyx-muted">
            {enabledCount}/{packs.length} ativos
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {instanceQueueItems.length > 0 ? (
            <DownloadQueuePopover
              items={instanceQueueItems}
              onCancelItem={onCancelQueueItem}
              onClearFinished={() => onClearFinishedQueue(instance.id)}
            />
          ) : null}
          <button
            type="button"
            disabled={loading || packs.length === 0}
            onClick={() => setUpdatesOpen(true)}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-accent/50 hover:text-onyx-accent disabled:opacity-45"
          >
            <ArrowUpCircle size={14} />
            <span>Verificar atualizações</span>
          </button>
          <button
            type="button"
            onClick={() => loadPacks()}
            disabled={loading}
            className="anim-btn inline-flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
            title="Atualizar lista"
          >
            <RefreshCw size={14} className={loading ? "spin-fast" : ""} />
          </button>
          <button
            type="button"
            onClick={handleOpenFolder}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
          >
            <FolderOpen size={14} />
            <span>Abrir Pasta</span>
          </button>
          <button
            type="button"
            onClick={() => onSetBrowsingModrinth(true)}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
          >
            <Download size={14} />
            <span>Baixar {labelPlural}</span>
          </button>
        </div>
      </div>

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {loading ? (
        <div className="flex h-48 items-center justify-center text-xs text-onyx-muted">
          <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
          Carregando {labelPlural.toLowerCase()}...
        </div>
      ) : filtered.length === 0 ? (
        <div className="flex flex-col items-center justify-center gap-3 rounded-2xl border border-dashed border-onyx-border bg-onyx-surface/50 py-14 text-center">
          <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-onyx-border bg-onyx-surface text-onyx-accent">
            <EmptyIcon size={22} />
          </div>
          <div className="space-y-1">
            <p className="text-sm font-semibold text-onyx-ink">
              {packs.length === 0
                ? `Nenhum ${isShader ? "shader" : "resourcepack"} instalado`
                : "Nenhum item encontrado"}
            </p>
            <p className="text-xs text-onyx-muted">
              Baixe diretamente do Modrinth ou coloque arquivos .zip na pasta{" "}
              <span className="font-mono-tech">{folderHint}</span>.
            </p>
          </div>
          {packs.length === 0 ? (
            <button
              type="button"
              onClick={() => onSetBrowsingModrinth(true)}
              className="anim-btn mt-1 inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
            >
              <Download size={14} />
              <span>Baixar {labelPlural}</span>
            </button>
          ) : null}
        </div>
      ) : (
        <div className="space-y-2.5 select-none">
          <div
            role="group"
            aria-label={`Ordenar ${labelPlural.toLowerCase()}`}
            className="flex items-center justify-between border-b border-onyx-border/50 px-4 pb-2 text-[11px] font-medium"
          >
            <div className="flex items-center gap-5">
              <button
                type="button"
                onClick={() => handleSortClick("name")}
                aria-pressed={sortState.key === "name"}
                className={`inline-flex cursor-pointer items-center gap-1 transition-colors ${
                  sortState.key === "name"
                    ? "text-onyx-accent"
                    : "text-onyx-muted hover:text-onyx-secondary"
                }`}
                title={
                  sortState.key === "name"
                    ? sortState.dir === "asc"
                      ? "Ordenado A-Z (clique para Z-A)"
                      : "Ordenado Z-A (clique para A-Z)"
                    : "Ordenar por nome"
                }
              >
                <span>Nome</span>
                {sortState.key === "name" ? (
                  sortState.dir === "asc" ? (
                    <ArrowUp size={11} aria-hidden="true" />
                  ) : (
                    <ArrowDown size={11} aria-hidden="true" />
                  )
                ) : null}
              </button>

              <button
                type="button"
                onClick={() => handleSortClick("installedAt")}
                aria-pressed={sortState.key === "installedAt"}
                className={`inline-flex cursor-pointer items-center gap-1 transition-colors ${
                  sortState.key === "installedAt"
                    ? "text-onyx-accent"
                    : "text-onyx-muted hover:text-onyx-secondary"
                }`}
                title={
                  sortState.key === "installedAt"
                    ? sortState.dir === "desc"
                      ? "Mais recentes primeiro (clique para mais antigos)"
                      : "Mais antigos primeiro (clique para mais recentes)"
                    : "Ordenar por último instalado"
                }
              >
                <span>Último instalado</span>
                {sortState.key === "installedAt" ? (
                  sortState.dir === "asc" ? (
                    <ArrowUp size={11} aria-hidden="true" />
                  ) : (
                    <ArrowDown size={11} aria-hidden="true" />
                  )
                ) : null}
              </button>
            </div>

            <button
              type="button"
              onClick={() => handleSortClick("status")}
              aria-pressed={sortState.key === "status"}
              className={`mr-10 inline-flex cursor-pointer items-center gap-1 transition-colors ${
                sortState.key === "status"
                  ? "text-onyx-accent"
                  : "text-onyx-muted hover:text-onyx-secondary"
              }`}
              title={
                sortState.key === "status"
                  ? sortState.dir === "desc"
                    ? "Ativos primeiro (clique para desativados primeiro)"
                    : "Desativados primeiro (clique para ativos primeiro)"
                  : "Ordenar por ativados/desativados"
              }
            >
              <span>Status</span>
              {sortState.key === "status" ? (
                sortState.dir === "asc" ? (
                  <ArrowUp size={11} aria-hidden="true" />
                ) : (
                  <ArrowDown size={11} aria-hidden="true" />
                )
              ) : null}
            </button>
          </div>

          {filtered.map((pack, idx) => (
            <div
              key={pack.fileName}
              style={{ animationDelay: `${Math.min(idx, 10) * 18}ms` }}
              className={`stagger-in onyx-facet flex items-center justify-between gap-4 rounded-xl border border-onyx-border bg-onyx-surface px-4 py-3 transition-opacity ${
                pack.enabled ? "opacity-100" : "opacity-60"
              }`}
            >
              <div className="flex min-w-0 items-center gap-3.5">
                {(() => {
                  const iconSrc = !failedIcons.has(pack.fileName)
                    ? (toImageDataUri(pack.iconBase64) ??
                      (pack.projectId ? (projectIconUrls[pack.projectId] ?? null) : null))
                    : null;
                  return iconSrc ? (
                    <img
                      src={iconSrc}
                      alt={pack.name}
                      onError={() =>
                        setFailedIcons((prev) => new Set(prev).add(pack.fileName))
                      }
                      className="h-11 w-11 shrink-0 rounded-lg border border-onyx-border object-cover"
                    />
                  ) : (
                    <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-accent">
                      <EmptyIcon size={18} />
                    </div>
                  );
                })()}

                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="truncate text-[13px] font-semibold text-onyx-ink">
                      {pack.name}
                    </span>
                    <ProviderBadge provider={pack.provider} />
                    {pack.packFormat !== null ? (
                      <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                        format {pack.packFormat}
                      </span>
                    ) : null}
                    {pack.isDirectory ? (
                      <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-muted">
                        pasta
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
                    <span>·</span>
                    <span>{formatBytes(pack.sizeBytes)}</span>
                    <span>·</span>
                    <span>{formatRelativeUtc(pack.modifiedAtUtc)}</span>
                  </div>
                </div>
              </div>

              <div className="flex shrink-0 items-center gap-2.5">
                {!pack.isDirectory ? (
                  <button
                    type="button"
                    disabled={busyFile === pack.fileName}
                    onClick={() => setVersionSwitchPack(pack)}
                    title="Trocar versão"
                    className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-onyx-accent/50 hover:text-onyx-accent disabled:opacity-45"
                  >
                    <History size={14} />
                  </button>
                ) : null}

                <button
                  type="button"
                  role="switch"
                  aria-checked={pack.enabled}
                  aria-label={`${pack.enabled ? "Desativar" : "Ativar"} ${pack.name}`}
                  disabled={busyFile === pack.fileName}
                  onClick={() => handleToggle(pack)}
                  className={`relative h-5 w-9 cursor-pointer rounded-full border transition-colors ${
                    pack.enabled
                      ? "border-onyx-accent/60 bg-onyx-accent/30"
                      : "border-onyx-border bg-onyx-canvas"
                  }`}
                >
                  <span
                    className={`toggle-thumb block h-3.5 w-3.5 rounded-full ${
                      pack.enabled
                        ? "translate-x-4 bg-onyx-accent"
                        : "translate-x-0.5 bg-onyx-muted"
                    }`}
                  />
                </button>

                <button
                  type="button"
                  disabled={busyFile === pack.fileName}
                  onClick={() => handleRemove(pack)}
                  title="Remover"
                  className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger disabled:opacity-45"
                >
                  <Trash2 size={14} />
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
      </div>

      <PackUpdatesModal
        open={updatesOpen}
        instanceId={instance.id}
        kind={kind}
        isRunning={isRunning}
        onClose={() => setUpdatesOpen(false)}
        onEnqueued={(count) => {
          onNotify(
            "Atualizações na fila",
            `${count} ${isShader ? "shader(s)" : "resourcepack(s)"} enfileirado(s) para atualizar.`,
          );
        }}
      />

      <PackVersionSwitchModal
        open={Boolean(versionSwitchPack)}
        instanceId={instance.id}
        kind={kind}
        pack={versionSwitchPack}
        isRunning={isRunning}
        onClose={() => setVersionSwitchPack(null)}
        onSwitched={(res) => {
          loadPacks();
          onNotify(
            "Versão alterada",
            res.shaderConfigPreserved
              ? `${res.packItem.name} · Configurações .txt preservadas`
              : res.packItem.name,
          );
        }}
      />
    </div>
  );
}
