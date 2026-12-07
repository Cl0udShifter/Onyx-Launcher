import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowDown,
  ArrowRightLeft,
  ArrowUp,
  ArrowUpCircle,
  CheckSquare,
  Download,
  FolderOpen,
  Loader2,
  Package,
  Power,
  PowerOff,
  RefreshCw,
  Search,
  ShieldAlert,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../../lib/api";
import type {
  ContentQueueItem_Serialize,
  InstalledMod_Serialize,
  InstanceSummary_Serialize,
  ModDependentsImpact_Serialize,
  ModUpdateApplyInput,
  ModUpdateCheckResponse_Serialize,
  ReleaseChannel,
} from "../../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../../lib/errors";
import { formatRelativeUtc, toImageDataUri } from "../../lib/format";
import { useWindowFocusRefresh } from "../../lib/useWindowFocusRefresh";
import { DownloadQueuePopover } from "../../components/DownloadQueuePopover";
import { ErrorBanner } from "../../components/ErrorBanner";
import { ModConflictsModal } from "../../components/ModConflictsModal";
import { ModDependentsModal } from "../../components/ModDependentsModal";
import { ModrinthBrowser } from "../../components/ModrinthBrowser";
import { ModUpdatesModal } from "../../components/ModUpdatesModal";
import { ModVersionSwitchModal } from "../../components/ModVersionSwitchModal";
import { ProviderBadge } from "../../components/ProviderBadge";

type ModSortKey = "name" | "installedAt" | "status";
type SortDir = "asc" | "desc";

interface ModSortState {
  key: ModSortKey;
  dir: SortDir;
}

const MOD_SORT_STORAGE_KEY = "onyx.mods.sort";

const DEFAULT_SORT_DIR: Record<ModSortKey, SortDir> = {
  name: "asc",
  installedAt: "desc",
  status: "desc",
};

function loadModSortState(): ModSortState {
  try {
    const raw = window.localStorage.getItem(MOD_SORT_STORAGE_KEY);
    if (!raw) return { key: "name", dir: "asc" };
    const parsed = JSON.parse(raw) as Partial<ModSortState>;
    const validKey =
      parsed.key === "name" || parsed.key === "installedAt" || parsed.key === "status";
    const validDir = parsed.dir === "asc" || parsed.dir === "desc";
    if (validKey && validDir) {
      return { key: parsed.key as ModSortKey, dir: parsed.dir as SortDir };
    }
  } catch {
    // Ignore malformed storage values
  }
  return { key: "name", dir: "asc" };
}

function parseUtcMs(value: string): number {
  const ms = Date.parse(value);
  return Number.isFinite(ms) ? ms : 0;
}

interface InstanceModsViewProps {
  instance: InstanceSummary_Serialize;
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
  const [batchBusy, setBatchBusy] = useState(false);
  const [failedIcons, setFailedIcons] = useState<Set<string>>(() => new Set());

  // Desktop multi-selection state (Click, Ctrl+Click, Shift+Click, Ctrl+A, Esc)
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const anchorIdRef = useRef<string | null>(null);
  const pendingRemovedIdsRef = useRef<Set<string>>(new Set());

  // Version switch modal state
  const [switchModalMod, setSwitchModalMod] = useState<InstalledMod_Serialize | null>(null);

  // Update check modal state
  const [updatesOpen, setUpdatesOpen] = useState(false);
  const [conflictsOpen, setConflictsOpen] = useState(false);
  const [pendingImpact, setPendingImpact] = useState<ModDependentsImpact_Serialize | null>(null);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [applyingUpdates, setApplyingUpdates] = useState(false);
  const [updateChannel, setUpdateChannel] = useState<ReleaseChannel>("release");
  const [updateScopeIds, setUpdateScopeIds] = useState<string[] | null>(null);
  const [updateResult, setUpdateResult] = useState<ModUpdateCheckResponse_Serialize | null>(null);
  const [updateError, setUpdateError] = useState<ParsedCoreError | null>(null);

  const isRunning =
    instance.runState === "running" ||
    instance.runState === "preparing" ||
    instance.runState === "stopping";

  const loadMods = useCallback(
    async (options?: { silent?: boolean }) => {
      if (!options?.silent) {
        setLoading(true);
        setError(null);
      }
      try {
        const list = await api.contentListInstalledMods(instance.id);
        const pending = pendingRemovedIdsRef.current;
        const visible = pending.size > 0 ? list.filter((m) => !pending.has(m.id)) : list;
        setMods(visible);
        setSelectedIds((prev) => {
          if (prev.size === 0) return prev;
          const valid = new Set(visible.map((m) => m.id));
          const next = new Set<string>();
          for (const id of prev) {
            if (valid.has(id)) next.add(id);
          }
          return next.size === prev.size ? prev : next;
        });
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
    setSelectedIds(new Set());
    anchorIdRef.current = null;
    loadMods();
  }, [loadMods]);

  useWindowFocusRefresh(() => {
    void loadMods({ silent: true });
  }, !browsingModrinth);

  // Reload when returning from Modrinth browser
  const prevBrowsingRef = useRef(browsingModrinth);
  const hydratedUnlinkedRef = useRef<string | null>(null);
  useEffect(() => {
    if (prevBrowsingRef.current && !browsingModrinth) {
      loadMods();
    }
    prevBrowsingRef.current = browsingModrinth;
  }, [browsingModrinth, loadMods]);

  // If entering Modrinth with unlinked local/imported JARs (projectId === null),
  // resolve their SHA-512 against Modrinth in background once per instance so
  // already-installed mods show as installed and avoid duplicate downloads.
  useEffect(() => {
    if (!browsingModrinth || loading) return;
    if (hydratedUnlinkedRef.current === instance.id) return;
    if (!mods.some((m) => !m.projectId)) return;
    hydratedUnlinkedRef.current = instance.id;
    let active = true;
    api
      .contentCheckModUpdates(instance.id, null, "release")
      .then(() => {
        if (active) loadMods();
      })
      .catch(() => {
        // Non-fatal if offline
      });
    return () => {
      active = false;
    };
  }, [browsingModrinth, loading, instance.id, mods, loadMods]);

  // Refresh installed list whenever a queue item finishes for this instance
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
      loadMods();
    }
    prevInstalledCountRef.current = installedQueueCount;
  }, [installedQueueCount, loadMods]);

  const [sortState, setSortState] = useState<ModSortState>(loadModSortState);

  const handleSortClick = useCallback((key: ModSortKey) => {
    setSortState((prev) => {
      const next: ModSortState =
        prev.key === key
          ? { key, dir: prev.dir === "asc" ? "desc" : "asc" }
          : { key, dir: DEFAULT_SORT_DIR[key] };
      try {
        window.localStorage.setItem(MOD_SORT_STORAGE_KEY, JSON.stringify(next));
      } catch {
        // Ignore storage quota / privacy mode errors
      }
      return next;
    });
  }, []);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const list = !q
      ? [...mods]
      : mods.filter(
          (m) =>
            m.name.toLowerCase().includes(q) ||
            m.fileName.toLowerCase().includes(q) ||
            (m.version?.toLowerCase().includes(q) ?? false),
        );

    const factor = sortState.dir === "asc" ? 1 : -1;
    list.sort((a, b) => {
      const byName = () => a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
      if (sortState.key === "name") {
        return byName() * factor;
      }
      if (sortState.key === "installedAt") {
        const diff = parseUtcMs(a.installedAtUtc) - parseUtcMs(b.installedAtUtc);
        return diff !== 0 ? diff * factor : byName();
      }
      const statusDiff = Number(a.enabled) - Number(b.enabled);
      return statusDiff !== 0 ? statusDiff * factor : byName();
    });
    return list;
  }, [mods, search, sortState]);

  // Keyboard shortcuts for desktop multi-selection (Ctrl+A / Escape)
  useEffect(() => {
    if (browsingModrinth || switchModalMod || updatesOpen) return;
    function onKeyDown(e: KeyboardEvent) {
      const tag = (e.target as HTMLElement | null)?.tagName;
      const inInput = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a" && !inInput) {
        if (filtered.length > 0) {
          e.preventDefault();
          setSelectedIds(new Set(filtered.map((m) => m.id)));
        }
      } else if (e.key === "Escape" && selectedIds.size > 0 && !inInput) {
        e.preventDefault();
        setSelectedIds(new Set());
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [browsingModrinth, switchModalMod, updatesOpen, filtered, selectedIds.size]);

  function handleRowClick(e: React.MouseEvent, mod: InstalledMod_Serialize, index: number) {
    const isCtrl = e.ctrlKey || e.metaKey;
    const isShift = e.shiftKey;

    if (isShift && filtered.length > 0) {
      const anchorId = anchorIdRef.current;
      const anchorIdx = anchorId ? filtered.findIndex((m) => m.id === anchorId) : 0;
      const start = Math.min(anchorIdx >= 0 ? anchorIdx : 0, index);
      const end = Math.max(anchorIdx >= 0 ? anchorIdx : 0, index);
      const rangeIds = filtered.slice(start, end + 1).map((m) => m.id);
      setSelectedIds((prev) => {
        const next = isCtrl ? new Set(prev) : new Set<string>();
        for (const id of rangeIds) next.add(id);
        return next;
      });
      if (!anchorIdRef.current) {
        anchorIdRef.current = mod.id;
      }
      return;
    }

    if (isCtrl) {
      setSelectedIds((prev) => {
        const next = new Set(prev);
        if (next.has(mod.id)) next.delete(mod.id);
        else next.add(mod.id);
        return next;
      });
      anchorIdRef.current = mod.id;
      return;
    }

    setSelectedIds(new Set([mod.id]));
    anchorIdRef.current = mod.id;
  }

  async function executeDisableIds(ids: string[]) {
    if (ids.length === 0) return;
    if (ids.length === 1) {
      setBusyId(ids[0]);
    } else {
      setBatchBusy(true);
    }
    setError(null);
    try {
      const updatedList = await api.contentBatchToggleMods(instance.id, ids, false);
      const byId = new Map(updatedList.map((u) => [u.id, u]));
      setMods((prev) => prev.map((m) => byId.get(m.id) ?? m));
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyId(null);
      setBatchBusy(false);
    }
  }

  function executeRemoveIds(ids: string[]) {
    if (ids.length === 0) return;
    const removedSet = new Set(ids);
    const removedItems = mods.filter((m) => removedSet.has(m.id));
    if (removedItems.length === 0) return;
    setError(null);
    for (const id of ids) pendingRemovedIdsRef.current.add(id);
    setMods((prev) => prev.filter((m) => !removedSet.has(m.id)));
    setSelectedIds((prev) => {
      const next = new Set(prev);
      for (const id of ids) next.delete(id);
      return next;
    });
    const title = removedItems.length === 1 ? "Mod removido" : "Mods removidos";
    const msg =
      removedItems.length === 1 ? removedItems[0].name : `${removedItems.length} mod(s)`;
    onNotify(title, msg, {
      onUndo: () => {
        for (const id of ids) pendingRemovedIdsRef.current.delete(id);
        setMods((prev) => {
          const existing = new Set(prev.map((m) => m.id));
          return [...removedItems.filter((m) => !existing.has(m.id)), ...prev];
        });
      },
      onCommit: async () => {
        try {
          if (ids.length === 1) {
            await api.contentRemoveMod(instance.id, ids[0]);
          } else {
            await api.contentBatchRemoveMods(instance.id, ids, true);
          }
          for (const id of ids) pendingRemovedIdsRef.current.delete(id);
        } catch (err) {
          for (const id of ids) pendingRemovedIdsRef.current.delete(id);
          setError(normalizeCoreError(err));
          loadMods();
        }
      },
    });
  }

  async function handleToggle(mod: InstalledMod_Serialize) {
    if (!mod.enabled) {
      setBusyId(mod.id);
      setError(null);
      try {
        const updated = await api.contentToggleMod(instance.id, mod.id, true);
        setMods((prev) => prev.map((m) => (m.id === mod.id ? updated : m)));
      } catch (err) {
        setError(normalizeCoreError(err));
      } finally {
        setBusyId(null);
      }
      return;
    }

    // Disabling an active mod: check for required dependents (fail-open on network errors)
    setBusyId(mod.id);
    setError(null);
    try {
      const impact = await api
        .contentCheckModDependents(instance.id, [mod.id], "disable")
        .catch(() => null);
      if (impact?.hasDependents) {
        setBusyId(null);
        setPendingImpact(impact);
        return;
      }
    } catch {
      // Fail-open
    }
    await executeDisableIds([mod.id]);
  }

  async function handleRemove(mod: InstalledMod_Serialize) {
    setBusyId(mod.id);
    setError(null);
    try {
      const impact = await api
        .contentCheckModDependents(instance.id, [mod.id], "remove")
        .catch(() => null);
      if (impact?.hasDependents) {
        setPendingImpact(impact);
        return;
      }
    } finally {
      setBusyId(null);
    }
    executeRemoveIds([mod.id]);
  }

  async function handleBatchToggle(enabled: boolean) {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    if (enabled) {
      setBatchBusy(true);
      setError(null);
      try {
        const updatedList = await api.contentBatchToggleMods(instance.id, ids, true);
        const byId = new Map(updatedList.map((u) => [u.id, u]));
        setMods((prev) => prev.map((m) => byId.get(m.id) ?? m));
      } catch (err) {
        setError(normalizeCoreError(err));
      } finally {
        setBatchBusy(false);
      }
      return;
    }

    setBatchBusy(true);
    setError(null);
    try {
      const impact = await api
        .contentCheckModDependents(instance.id, ids, "disable")
        .catch(() => null);
      if (impact?.hasDependents) {
        setBatchBusy(false);
        setPendingImpact(impact);
        return;
      }
    } catch {
      // Fail-open
    }
    await executeDisableIds(ids);
  }

  async function handleBatchRemove() {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    setBatchBusy(true);
    setError(null);
    try {
      const impact = await api
        .contentCheckModDependents(instance.id, ids, "remove")
        .catch(() => null);
      if (impact?.hasDependents) {
        setPendingImpact(impact);
        return;
      }
    } finally {
      setBatchBusy(false);
    }
    executeRemoveIds(ids);
  }

  const runUpdateCheck = useCallback(
    async (scopeIds: string[] | null, channel: ReleaseChannel) => {
      setUpdateScopeIds(scopeIds);
      setUpdateChannel(channel);
      setUpdatesOpen(true);
      setCheckingUpdates(true);
      setUpdateError(null);
      try {
        const res = await api.contentCheckModUpdates(instance.id, scopeIds, channel);
        setUpdateResult(res);
        // Refresh local mods list in case manual SHA-512 hashes were newly linked to Modrinth
        const refreshed = await api.contentListInstalledMods(instance.id);
        setMods(refreshed);
      } catch (err) {
        setUpdateError(normalizeCoreError(err));
      } finally {
        setCheckingUpdates(false);
      }
    },
    [instance.id],
  );

  async function handleApplyUpdates(updates: ModUpdateApplyInput[]) {
    if (updates.length === 0) return;
    setApplyingUpdates(true);
    setUpdateError(null);
    try {
      await api.contentEnqueueModUpdates(instance.id, updates);
      setUpdatesOpen(false);
    } catch (err) {
      setUpdateError(normalizeCoreError(err));
    } finally {
      setApplyingUpdates(false);
    }
  }

  async function handleOpenFolder() {
    try {
      await api.contentOpenFolder(instance.id, "mod");
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  const installedVersionsByProject = useMemo(() => {
    const map = new Map<string, string | null>();
    for (const m of mods) {
      if (m.projectId) {
        map.set(m.projectId, m.versionId ?? null);
      }
    }
    return map;
  }, [mods]);

  const singleSelectedMod = useMemo(() => {
    if (selectedIds.size !== 1) return null;
    const onlyId = Array.from(selectedIds)[0];
    return mods.find((m) => m.id === onlyId) ?? null;
  }, [selectedIds, mods]);

  const modsScrollRef = useRef<HTMLDivElement>(null);
  const modsVirtualizer = useVirtualizer({
    count: filtered.length,
    getScrollElement: () => modsScrollRef.current,
    estimateSize: () => 68,
    gap: 8,
    overscan: 10,
  });

  if (browsingModrinth) {
    return (
      <ModrinthBrowser
        instance={instance}
        kind="mod"
        installedVersionsByProject={installedVersionsByProject}
        installedItems={mods.map((m) => ({
          provider: m.provider,
          projectId: m.projectId,
          versionId: m.versionId,
          name: m.name,
          fileName: m.fileName,
        }))}
        queueItems={queueItems}
        onCancelQueueItem={onCancelQueueItem}
        onClearFinishedQueue={onClearFinishedQueue}
        onModsChanged={() => {
          loadMods();
        }}
        onNotify={onNotify}
      />
    );
  }

  const enabledCount = mods.filter((m) => m.enabled).length;

  return (
    <div ref={modsScrollRef} className="h-full overflow-y-auto">
      <div className="mx-auto flex w-full max-w-6xl flex-col gap-4 p-6">
        {/* Top Toolbar */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-3">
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
            {instanceQueueItems.length > 0 ? (
              <DownloadQueuePopover
                items={instanceQueueItems}
                onCancelItem={onCancelQueueItem}
                onClearFinished={() => onClearFinishedQueue(instance.id)}
              />
            ) : null}

            <button
              type="button"
              disabled={mods.length === 0 || instance.loader === "vanilla" || checkingUpdates}
              onClick={() =>
                runUpdateCheck(
                  selectedIds.size > 0 ? Array.from(selectedIds) : null,
                  updateChannel,
                )
              }
              className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-ink hover:border-onyx-accent/50 hover:text-onyx-accent disabled:cursor-not-allowed disabled:opacity-45"
            >
              <ArrowUpCircle size={14} className="text-onyx-accent" />
              <span>
                {selectedIds.size > 0
                  ? `Procurar Updates (${selectedIds.size})`
                  : "Procurar Updates"}
              </span>
            </button>

            <button
              type="button"
              disabled={instance.loader === "vanilla" || mods.length === 0}
              onClick={() => setConflictsOpen(true)}
              title="Auditar conflitos incompatíveis e dependências faltantes"
              className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
            >
              <ShieldAlert size={14} />
              <span>Verificar Conflitos</span>
            </button>

            <button
              type="button"
              onClick={() => loadMods()}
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
              <span>Baixar Mods</span>
            </button>
          </div>
        </div>

        {/* Multi-Selection Batch Action Bar */}
        {selectedIds.size > 0 ? (
          <div className="stagger-in onyx-facet sticky top-0 z-10 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-onyx-accent/45 bg-onyx-dock/95 px-4 py-2.5 shadow-xl backdrop-blur-sm">
            <div className="flex items-center gap-2.5">
              <span className="font-mono-tech inline-flex items-center gap-1.5 rounded-md bg-onyx-accent/18 px-2 py-0.5 text-xs font-semibold text-onyx-accent">
                <CheckSquare size={13} />
                {selectedIds.size} selecionado{selectedIds.size === 1 ? "" : "s"}
              </span>
              {selectedIds.size < filtered.length ? (
                <button
                  type="button"
                  onClick={() => setSelectedIds(new Set(filtered.map((m) => m.id)))}
                  className="cursor-pointer text-xs text-onyx-secondary hover:text-onyx-ink"
                >
                  Selecionar todos ({filtered.length})
                </button>
              ) : null}
              <button
                type="button"
                onClick={() => setSelectedIds(new Set())}
                className="inline-flex cursor-pointer items-center gap-1 text-xs text-onyx-muted hover:text-onyx-ink"
              >
                <X size={12} />
                <span>Limpar</span>
              </button>
            </div>

            <div className="flex flex-wrap items-center gap-1.5">
              {singleSelectedMod ? (
                <button
                  type="button"
                  disabled={batchBusy}
                  onClick={() => setSwitchModalMod(singleSelectedMod)}
                  className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs font-medium text-onyx-ink hover:border-onyx-accent/45 hover:text-onyx-accent disabled:opacity-45"
                >
                  <ArrowRightLeft size={13} />
                  <span>Alterar versão</span>
                </button>
              ) : null}

              <button
                type="button"
                disabled={batchBusy || instance.loader === "vanilla"}
                onClick={() => runUpdateCheck(Array.from(selectedIds), updateChannel)}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs font-medium text-onyx-ink hover:border-onyx-accent/45 hover:text-onyx-accent disabled:opacity-45"
              >
                <ArrowUpCircle size={13} className="text-onyx-accent" />
                <span>Procurar Updates</span>
              </button>

              <button
                type="button"
                disabled={batchBusy || isRunning}
                onClick={() => handleBatchToggle(true)}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
              >
                <Power size={13} />
                <span>Ativar</span>
              </button>

              <button
                type="button"
                disabled={batchBusy || isRunning}
                onClick={() => handleBatchToggle(false)}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
              >
                <PowerOff size={13} />
                <span>Desativar</span>
              </button>

              <button
                type="button"
                disabled={batchBusy || isRunning}
                onClick={handleBatchRemove}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-status-danger/40 bg-status-danger/12 px-2.5 text-xs font-semibold text-status-danger hover:bg-status-danger/22 disabled:opacity-45"
              >
                <Trash2 size={13} />
                <span>Remover</span>
              </button>
            </div>
          </div>
        ) : null}

        {instance.loader === "vanilla" ? (
          <div className="rounded-xl border border-status-warn/35 bg-status-warn/10 px-4 py-3 text-xs text-onyx-ink">
            Esta instancia usa <span className="font-mono-tech font-semibold">Vanilla</span>. Para
            carregar mods ou procurar updates, altere o loader (Fabric, NeoForge, Forge ou Quilt) na
            aba Configurações.
          </div>
        ) : null}

        {isRunning ? (
          <div className="rounded-xl border border-status-warn/35 bg-status-warn/10 px-4 py-3 text-xs text-onyx-ink">
            A instância está em execução. Feche o jogo para ativar, desativar, alterar versão ou
            remover mods.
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
                <span>Baixar Mods</span>
              </button>
            ) : null}
          </div>
        ) : (
          <div className="space-y-2 select-none">
            <div
              role="group"
              aria-label="Ordenar mods"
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

            <div
              style={{
                height: `${modsVirtualizer.getTotalSize()}px`,
                width: "100%",
                position: "relative",
              }}
            >
              {modsVirtualizer.getVirtualItems().map((vRow) => {
                const idx = vRow.index;
                const mod = filtered[idx];
                if (!mod) return null;
                const isSelected = selectedIds.has(mod.id);
                const iconSrc = !failedIcons.has(mod.id) ? toImageDataUri(mod.iconBase64) : null;

                return (
                  <div
                    key={mod.id}
                    data-index={idx}
                    ref={modsVirtualizer.measureElement}
                    onClick={(e) => handleRowClick(e, mod, idx)}
                    style={{
                      position: "absolute",
                      top: 0,
                      left: 0,
                      width: "100%",
                      transform: `translateY(${vRow.start}px)`,
                    }}
                    className={`onyx-facet flex cursor-pointer items-center justify-between gap-4 rounded-xl border px-4 py-3 transition-colors ${
                      isSelected
                        ? "border-onyx-accent/55 bg-onyx-hover"
                        : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
                    } ${mod.enabled ? "opacity-100" : "opacity-65"}`}
                  >
                  {isSelected ? (
                    <span
                      aria-hidden="true"
                      className="absolute inset-y-2.5 left-0 w-[3px] rounded-r-full bg-onyx-accent"
                    />
                  ) : null}

                  <div className="flex min-w-0 items-center gap-3">
                    {iconSrc ? (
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
                    )}

                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate text-[13px] font-semibold text-onyx-ink">
                          {mod.name}
                        </span>
                        {mod.version ? (
                          <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                            {mod.version}
                          </span>
                        ) : null}
                        <ProviderBadge provider={mod.provider} />
                        {!mod.projectId ? (
                          <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas/70 px-1.5 py-0.5 text-[10px] text-onyx-muted">
                            local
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

                  <div
                    className="flex shrink-0 items-center gap-2.5"
                    onClick={(e) => e.stopPropagation()}
                  >
                    <button
                      type="button"
                      disabled={busyId === mod.id || batchBusy}
                      onClick={() => setSwitchModalMod(mod)}
                      title="Alterar versão e ver changelog"
                      aria-label={`Alterar versão de ${mod.name}`}
                      className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-secondary hover:border-onyx-accent/50 hover:text-onyx-accent disabled:opacity-45"
                    >
                      <ArrowRightLeft size={13} />
                      <span className="hidden sm:inline">Versão</span>
                    </button>

                    <button
                      type="button"
                      role="switch"
                      aria-checked={mod.enabled}
                      aria-label={`${mod.enabled ? "Desativar" : "Ativar"} ${mod.name}`}
                      disabled={busyId === mod.id || batchBusy || isRunning}
                      onClick={() => handleToggle(mod)}
                      className={`relative h-5 w-9 cursor-pointer rounded-full border transition-colors disabled:cursor-not-allowed disabled:opacity-45 ${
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
                      disabled={busyId === mod.id || batchBusy || isRunning}
                      onClick={() => handleRemove(mod)}
                      title="Mover mod para a lixeira"
                      aria-label={`Remover ${mod.name}`}
                      className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger disabled:cursor-not-allowed disabled:opacity-45"
                    >
                      <Trash2 size={14} />
                    </button>
                  </div>
                </div>
                );
              })}
            </div>
          </div>
        )}
      </div>

      {/* Version Switch + Changelog Modal */}
      <ModVersionSwitchModal
        open={Boolean(switchModalMod)}
        instanceId={instance.id}
        instanceRunning={isRunning}
        mod={switchModalMod}
        onClose={() => setSwitchModalMod(null)}
        onEnqueued={() => {}}
      />

      {/* Check Updates + Changelog Modal */}
      <ModUpdatesModal
        open={updatesOpen}
        checking={checkingUpdates}
        applying={applyingUpdates}
        instanceRunning={isRunning}
        channel={updateChannel}
        scopeCount={updateScopeIds ? updateScopeIds.length : null}
        result={updateResult}
        error={updateError}
        onDismissError={() => setUpdateError(null)}
        onChangeChannelAndRecheck={(ch) => runUpdateCheck(updateScopeIds, ch)}
        onApplyUpdates={handleApplyUpdates}
        onClose={() => setUpdatesOpen(false)}
      />

      {/* Conflicts & Missing Dependencies Audit Modal */}
      <ModConflictsModal
        open={conflictsOpen}
        instanceId={instance.id}
        instanceRunning={isRunning}
        onClose={() => setConflictsOpen(false)}
        onModsChanged={() => {
          loadMods();
        }}
      />

      {/* Dependents Warning Modal on Disable / Remove */}
      <ModDependentsModal
        open={Boolean(pendingImpact)}
        impact={pendingImpact}
        iconByContentId={new Map(mods.map((m) => [m.id, m.iconBase64]))}
        onClose={() => setPendingImpact(null)}
        onConfirmOnlyTargets={() => {
          const current = pendingImpact;
          setPendingImpact(null);
          if (!current) return;
          if (current.action === "disable") {
            executeDisableIds(current.targetContentIds);
          } else {
            executeRemoveIds(current.targetContentIds);
          }
        }}
        onConfirmWithDependents={(depIds) => {
          const current = pendingImpact;
          setPendingImpact(null);
          if (!current) return;
          const allIds = Array.from(new Set([...current.targetContentIds, ...depIds]));
          if (current.action === "disable") {
            executeDisableIds(allIds);
          } else {
            executeRemoveIds(allIds);
          }
        }}
      />
    </div>
  );
}
