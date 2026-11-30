import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Download,
  FolderOpen,
  Loader2,
  Package,
  RefreshCw,
  Search,
  Trash2,
} from "lucide-react";
import { api } from "../../lib/api";
import type {
  ContentQueueItem_Serialize,
  InstalledMod_Serialize,
  InstanceSummary_Serialize,
} from "../../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../../lib/errors";
import { formatRelativeUtc, toImageDataUri } from "../../lib/format";
import { ErrorBanner } from "../../components/ErrorBanner";
import { ModrinthBrowser } from "../../components/ModrinthBrowser";

interface InstanceModsViewProps {
  instance: InstanceSummary_Serialize;
  browsingModrinth: boolean;
  onSetBrowsingModrinth: (open: boolean) => void;
  queueItems: ContentQueueItem_Serialize[];
  onCancelQueueItem: (taskId: string) => void;
  onClearFinishedQueue: (instanceId: string | null) => void;
  onNotify: (title: string, msg?: string) => void;
}

export function InstanceModsView({
  instance,
  browsingModrinth,
  onSetBrowsingModrinth,
  queueItems,
  onCancelQueueItem,
  onClearFinishedQueue,
  onNotify,
}: InstanceModsViewProps) {
  const [mods, setMods] = useState<InstalledMod_Serialize[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [search, setSearch] = useState("");
  const [busyId, setBusyId] = useState<string | null>(null);
  const [failedIcons, setFailedIcons] = useState<Set<string>>(() => new Set());

  const loadMods = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await api.contentListInstalledMods(instance.id);
      setMods(list);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoading(false);
    }
  }, [instance.id]);

  useEffect(() => {
    loadMods();
  }, [loadMods]);

  // Reload when returning from Modrinth browser
  const prevBrowsingRef = useRef(browsingModrinth);
  useEffect(() => {
    if (prevBrowsingRef.current && !browsingModrinth) {
      loadMods();
    }
    prevBrowsingRef.current = browsingModrinth;
  }, [browsingModrinth, loadMods]);

  // Refresh installed list whenever a queue item finishes for this instance
  const prevInstalledCountRef = useRef(0);
  const installedQueueCount = useMemo(
    () =>
      queueItems.filter((q) => q.instanceId === instance.id && q.status === "installed").length,
    [queueItems, instance.id],
  );
  useEffect(() => {
    if (installedQueueCount > prevInstalledCountRef.current) {
      loadMods();
    }
    prevInstalledCountRef.current = installedQueueCount;
  }, [installedQueueCount, loadMods]);

  async function handleToggle(mod: InstalledMod_Serialize) {
    setBusyId(mod.id);
    setError(null);
    try {
      const updated = await api.contentToggleMod(instance.id, mod.id, !mod.enabled);
      setMods((prev) => prev.map((m) => (m.id === mod.id ? updated : m)));
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleRemove(mod: InstalledMod_Serialize) {
    setBusyId(mod.id);
    setError(null);
    try {
      await api.contentRemoveMod(instance.id, mod.id);
      setMods((prev) => prev.filter((m) => m.id !== mod.id));
      onNotify("Mod removido", mod.name);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyId(null);
    }
  }

  async function handleOpenFolder() {
    try {
      await api.contentOpenFolder(instance.id, "mod");
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return mods;
    return mods.filter(
      (m) =>
        m.name.toLowerCase().includes(q) ||
        m.fileName.toLowerCase().includes(q) ||
        (m.version?.toLowerCase().includes(q) ?? false),
    );
  }, [mods, search]);

  const installedVersionsByProject = useMemo(() => {
    const map = new Map<string, string | null>();
    for (const m of mods) {
      if (m.projectId) {
        map.set(m.projectId, m.versionId ?? null);
      }
    }
    return map;
  }, [mods]);

  if (browsingModrinth) {
    return (
      <ModrinthBrowser
        instance={instance}
        kind="mod"
        installedVersionsByProject={installedVersionsByProject}
        queueItems={queueItems}
        onCancelQueueItem={onCancelQueueItem}
        onClearFinishedQueue={onClearFinishedQueue}
        onNotify={onNotify}
      />
    );
  }

  const enabledCount = mods.filter((m) => m.enabled).length;

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto flex w-full max-w-6xl flex-col gap-4 p-6">
      {/* Toolbar */}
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
              placeholder="Filtrar mods instalados..."
              className="h-9 w-64 rounded-lg border border-onyx-border bg-onyx-surface pl-9 pr-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
            />
          </div>
          <span className="font-mono-tech text-xs text-onyx-muted">
            {enabledCount}/{mods.length} ativos
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={loadMods}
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
            <span>Baixar no Modrinth</span>
          </button>
        </div>
      </div>

      {instance.loader === "vanilla" ? (
        <div className="rounded-xl border border-status-warn/35 bg-status-warn/10 px-4 py-3 text-xs text-onyx-ink">
          Esta instancia usa <span className="font-mono-tech font-semibold">Vanilla</span>. Para
          carregar mods, altere o loader (Fabric, NeoForge, Forge ou Quilt) na aba Configuracoes.
        </div>
      ) : null}

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {loading ? (
        <div className="flex h-48 items-center justify-center text-xs text-onyx-muted">
          <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
          Carregando mods...
        </div>
      ) : filtered.length === 0 ? (
        <div className="flex flex-col items-center justify-center gap-3 rounded-2xl border border-dashed border-onyx-border bg-onyx-surface/50 py-14 text-center">
          <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-onyx-border bg-onyx-surface text-onyx-accent">
            <Package size={22} />
          </div>
          <div className="space-y-1">
            <p className="text-sm font-semibold text-onyx-ink">
              {mods.length === 0 ? "Nenhum mod instalado" : "Nenhum mod encontrado"}
            </p>
            <p className="text-xs text-onyx-muted">
              {mods.length === 0
                ? "Baixe mods diretamente do Modrinth ou adicione arquivos .jar na pasta mods/."
                : "Tente outro termo de busca."}
            </p>
          </div>
          {mods.length === 0 ? (
            <button
              type="button"
              onClick={() => onSetBrowsingModrinth(true)}
              className="anim-btn mt-1 inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
            >
              <Download size={14} />
              <span>Explorar Modrinth</span>
            </button>
          ) : null}
        </div>
      ) : (
        <div className="space-y-2">
          {filtered.map((mod, idx) => (
            <div
              key={mod.id}
              style={{ animationDelay: `${Math.min(idx, 10) * 18}ms` }}
              className={`stagger-in onyx-facet flex items-center justify-between gap-4 rounded-xl border border-onyx-border bg-onyx-surface px-4 py-3 transition-opacity ${
                mod.enabled ? "opacity-100" : "opacity-60"
              }`}
            >
              <div className="flex min-w-0 items-center gap-3">
                {(() => {
                  const iconSrc = !failedIcons.has(mod.id) ? toImageDataUri(mod.iconBase64) : null;
                  return iconSrc ? (
                    <img
                      src={iconSrc}
                      alt={mod.name}
                      onError={() => setFailedIcons((prev) => new Set(prev).add(mod.id))}
                      className="h-9 w-9 shrink-0 rounded-lg border border-onyx-border object-cover"
                    />
                  ) : (
                    <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-accent">
                      <Package size={16} />
                    </div>
                  );
                })()}
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-[13px] font-semibold text-onyx-ink">
                      {mod.name}
                    </span>
                    {mod.version ? (
                      <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                        {mod.version}
                      </span>
                    ) : null}
                  </div>
                  <div className="font-mono-tech mt-0.5 flex items-center gap-2 truncate text-[11px] text-onyx-muted">
                    <span className="truncate">{mod.fileName}</span>
                    <span>·</span>
                    <span className="shrink-0">{formatRelativeUtc(mod.installedAtUtc)}</span>
                  </div>
                </div>
              </div>

              <div className="flex shrink-0 items-center gap-3">
                <button
                  type="button"
                  role="switch"
                  aria-checked={mod.enabled}
                  aria-label={`${mod.enabled ? "Desativar" : "Ativar"} ${mod.name}`}
                  disabled={busyId === mod.id}
                  onClick={() => handleToggle(mod)}
                  className={`relative h-5 w-9 cursor-pointer rounded-full border transition-colors ${
                    mod.enabled
                      ? "border-onyx-accent/60 bg-onyx-accent/30"
                      : "border-onyx-border bg-onyx-canvas"
                  }`}
                >
                  <span
                    className={`toggle-thumb block h-3.5 w-3.5 rounded-full ${
                      mod.enabled
                        ? "translate-x-4 bg-onyx-accent"
                        : "translate-x-0.5 bg-onyx-muted"
                    }`}
                  />
                </button>

                <button
                  type="button"
                  disabled={busyId === mod.id}
                  onClick={() => handleRemove(mod)}
                  title="Remover mod"
                  aria-label={`Remover ${mod.name}`}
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
    </div>
  );
}
