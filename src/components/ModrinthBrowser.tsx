import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  BookOpen,
  Bug,
  Check,
  Code2,
  Download,
  ExternalLink,
  Filter,
  Heart,
  Image as ImageIcon,
  Layers,
  Loader2,
  MessageSquare,
  Monitor,
  Package,
  RefreshCw,
  Scale,
  Search,
  Server,
  Sparkles,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  ContentInstallTarget_Deserialize,
  ContentKind,
  ContentQueueItem_Serialize,
  DataPackScope,
  InstanceSummary_Serialize,
  ModCategory,
  ModEnvironmentFilter,
  ModInstallAnalysis_Serialize,
  ModProjectDetail_Serialize,
  ModProjectSummary_Serialize,
  ModSearchSort,
  ModVersionSummary_Serialize,
  ReleaseChannel,
  ResolvedDependencyItem_Serialize,
  ShaderLoaderFilter,
} from "../lib/bindings";
import {
  buildInstalledMatcher,
  type InstalledContentRef,
} from "../lib/contentMatch";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { formatDownloads, formatRelativeUtc } from "../lib/format";
import { CurseforgeContentPane } from "./CurseforgeContentPane";
import { DownloadQueuePopover } from "./DownloadQueuePopover";
import { ErrorBanner } from "./ErrorBanner";
import { MarkdownBody } from "./MarkdownBody";
import { ModInstallReviewModal } from "./ModInstallReviewModal";

interface ModrinthBrowserProps {
  instance: InstanceSummary_Serialize;
  kind: ContentKind;
  dataPackScope?: DataPackScope;
  installedVersionsByProject: Map<string, string | null>;
  installedItems?: InstalledContentRef[];
  queueItems: ContentQueueItem_Serialize[];
  onCancelQueueItem: (taskId: string) => void;
  onClearFinishedQueue: (instanceId: string | null) => void;
  onModsChanged?: () => void;
  onNotify: (title: string, message?: string) => void;
}

const SORT_OPTIONS: { id: ModSearchSort; label: string }[] = [
  { id: "relevance", label: "Relevancia" },
  { id: "downloads", label: "Downloads" },
  { id: "follows", label: "Seguidores" },
  { id: "updated", label: "Atualizados" },
  { id: "newest", label: "Recentes" },
];

const ENV_OPTIONS: { id: ModEnvironmentFilter | "all"; label: string }[] = [
  { id: "all", label: "Ambiente: Todos" },
  { id: "client", label: "Client" },
  { id: "server", label: "Server" },
  { id: "universal", label: "Universal" },
];

const CHANNEL_OPTIONS: { id: ReleaseChannel; label: string }[] = [
  { id: "release", label: "Canal: Release" },
  { id: "beta", label: "Canal: Beta" },
  { id: "alpha", label: "Canal: Alpha" },
];

const KIND_LABELS: Record<ContentKind, { plural: string; backLabel: string }> = {
  mod: { plural: "mods", backLabel: "Voltar para Mods" },
  resourcepack: { plural: "resourcepacks", backLabel: "Voltar para Resourcepacks" },
  shader: { plural: "shaders", backLabel: "Voltar para Shaders" },
  datapack: { plural: "data packs", backLabel: "Voltar para Data Packs" },
};

export function ModrinthBrowser({
  instance,
  kind,
  dataPackScope,
  installedVersionsByProject,
  installedItems,
  queueItems,
  onCancelQueueItem,
  onClearFinishedQueue,
  onModsChanged,
  onNotify,
}: ModrinthBrowserProps) {
  const [provider, setProvider] = useState<"modrinth" | "curseforge">("modrinth");
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<ModSearchSort>("downloads");
  const [categories, setCategories] = useState<ModCategory[]>([]);
  const [selectedCategories, setSelectedCategories] = useState<string[]>([]);
  const [categoriesOpen, setCategoriesOpen] = useState(false);
  const [environment, setEnvironment] = useState<ModEnvironmentFilter | "all">("all");
  const [shaderLoader, setShaderLoader] = useState<ShaderLoaderFilter | "all">("all");
  const [openSourceOnly, setOpenSourceOnly] = useState(false);
  const [preferredChannel, setPreferredChannel] = useState<ReleaseChannel>("release");

  const [hits, setHits] = useState<ModProjectSummary_Serialize[]>([]);
  const [totalHits, setTotalHits] = useState<number>(0);
  const [loadingList, setLoadingList] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [exhausted, setExhausted] = useState(false);

  const [selectedIndex, setSelectedIndex] = useState<number>(0);
  const [projectDetail, setProjectDetail] = useState<ModProjectDetail_Serialize | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [versions, setVersions] = useState<ModVersionSummary_Serialize[]>([]);
  const [selectedVersionId, setSelectedVersionId] = useState<string>("auto");
  const [lightboxUrl, setLightboxUrl] = useState<string | null>(null);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [pendingReview, setPendingReview] = useState<{
    title: string;
    target: ContentInstallTarget_Deserialize;
    analysis: ModInstallAnalysis_Serialize;
  } | null>(null);
  const [analyzingProjectIds, setAnalyzingProjectIds] = useState<Set<string>>(() => new Set());

  const catRef = useRef<HTMLDivElement>(null);
  const listScrollRef = useRef<HTMLDivElement>(null);
  const loadMoreSentinelRef = useRef<HTMLDivElement>(null);
  const rowRefs = useRef<(HTMLDivElement | null)[]>([]);
  const searchEpochRef = useRef(0);
  const loadingMoreRef = useRef(false);
  const nextOffsetRef = useRef(0);
  const analysisCacheRef = useRef<Map<string, Promise<ModInstallAnalysis_Serialize>>>(new Map());
  const analyzingProjectsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    let active = true;
    setSelectedCategories([]);
    api
      .contentListCategoriesForKind(kind)
      .then((list) => {
        if (active) setCategories(list);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [kind]);

  useEffect(() => {
    if (!categoriesOpen) return;
    function onPointerDown(e: MouseEvent) {
      if (catRef.current && !catRef.current.contains(e.target as Node)) {
        setCategoriesOpen(false);
      }
    }
    window.addEventListener("mousedown", onPointerDown);
    return () => window.removeEventListener("mousedown", onPointerDown);
  }, [categoriesOpen]);

  useEffect(() => {
    let active = true;
    const epoch = ++searchEpochRef.current;
    loadingMoreRef.current = false;
    nextOffsetRef.current = 0;
    setLoadingList(true);
    setLoadingMore(false);
    setExhausted(false);
    setError(null);
    const timer = window.setTimeout(() => {
      api
        .contentSearchMods({
          query,
          minecraftVersion: instance.minecraftVersion,
          loader: instance.loader,
          offset: 0,
          limit: 30,
          sort,
          categories: selectedCategories,
          environment: environment === "all" ? null : environment,
          openSourceOnly,
          kind,
          shaderLoader: kind === "shader" && shaderLoader !== "all" ? shaderLoader : null,
        })
        .then((res) => {
          if (!active || searchEpochRef.current !== epoch) return;
          const total = res.totalHits ?? res.hits.length;
          nextOffsetRef.current = res.hits.length;
          setHits(res.hits);
          setTotalHits(total);
          setExhausted(res.hits.length === 0 || res.hits.length >= total);
          setSelectedIndex(0);
          listScrollRef.current?.scrollTo({ top: 0 });
        })
        .catch((err) => {
          if (active && searchEpochRef.current === epoch) setError(normalizeCoreError(err));
        })
        .finally(() => {
          if (active && searchEpochRef.current === epoch) setLoadingList(false);
        });
    }, 150);

    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [
    query,
    sort,
    selectedCategories,
    environment,
    shaderLoader,
    openSourceOnly,
    kind,
    instance.minecraftVersion,
    instance.loader,
  ]);

  const hasMore = !exhausted && hits.length > 0 && nextOffsetRef.current < totalHits;

  const loadMoreHits = useCallback(() => {
    if (loadingList || loadingMoreRef.current || exhausted || nextOffsetRef.current >= totalHits) {
      return;
    }
    const epoch = searchEpochRef.current;
    const offset = nextOffsetRef.current;
    loadingMoreRef.current = true;
    setLoadingMore(true);

    api
      .contentSearchMods({
        query,
        minecraftVersion: instance.minecraftVersion,
        loader: instance.loader,
        offset,
        limit: 30,
        sort,
        categories: selectedCategories,
        environment: environment === "all" ? null : environment,
        openSourceOnly,
        kind,
        shaderLoader: kind === "shader" && shaderLoader !== "all" ? shaderLoader : null,
      })
      .then((res) => {
        if (searchEpochRef.current !== epoch) return;
        const total = res.totalHits ?? totalHits;
        setTotalHits(total);
        if (res.hits.length === 0) {
          setExhausted(true);
          return;
        }
        nextOffsetRef.current = offset + res.hits.length;
        if (nextOffsetRef.current >= total) {
          setExhausted(true);
        }
        setHits((prev) => {
          const seen = new Set(prev.map((h) => h.projectId));
          const uniqueNext = res.hits.filter((h) => !seen.has(h.projectId));
          return uniqueNext.length > 0 ? [...prev, ...uniqueNext] : prev;
        });
      })
      .catch((err) => {
        if (searchEpochRef.current === epoch) setError(normalizeCoreError(err));
      })
      .finally(() => {
        if (searchEpochRef.current === epoch) {
          loadingMoreRef.current = false;
          setLoadingMore(false);
        }
      });
  }, [
    loadingList,
    exhausted,
    totalHits,
    query,
    instance.minecraftVersion,
    instance.loader,
    sort,
    selectedCategories,
    environment,
    shaderLoader,
    openSourceOnly,
    kind,
  ]);

  // Infinite scroll on the left list via IntersectionObserver + fallback scroll check
  useEffect(() => {
    const root = listScrollRef.current;
    const sentinel = loadMoreSentinelRef.current;
    if (!root || !sentinel || !hasMore) return;

    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          loadMoreHits();
        }
      },
      { root, rootMargin: "240px" },
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [hasMore, hits.length, loadMoreHits]);

  const selectedItem = hits[selectedIndex] ?? null;

  useEffect(() => {
    analysisCacheRef.current.clear();
  }, [instance.id, preferredChannel, installedVersionsByProject.size]);

  const getOrPrefetchAnalysis = useCallback(
    (projectId: string, exactId: string | null): Promise<ModInstallAnalysis_Serialize> => {
      const key = `${instance.id}:${projectId}:${exactId ?? "auto"}:${preferredChannel}`;
      const existing = analysisCacheRef.current.get(key);
      if (existing) return existing;
      const promise = api
        .contentAnalyzeModInstall(instance.id, projectId, exactId, preferredChannel, false)
        .catch((err) => {
          analysisCacheRef.current.delete(key);
          throw err;
        });
      analysisCacheRef.current.set(key, promise);
      return promise;
    },
    [instance.id, preferredChannel],
  );

  useEffect(() => {
    if (!selectedItem) {
      setProjectDetail(null);
      setVersions([]);
      setSelectedVersionId("auto");
      return;
    }
    let active = true;
    setLoadingDetail(true);
    setSelectedVersionId("auto");

    if (kind === "mod" && !installedVersionsByProject.has(selectedItem.projectId)) {
      void getOrPrefetchAnalysis(selectedItem.projectId, null).catch(() => {});
    }

    Promise.all([
      api.contentGetProject(selectedItem.projectId),
      api.contentListVersionsForKind(
        selectedItem.projectId,
        instance.minecraftVersion,
        instance.loader,
        kind,
      ),
    ])
      .then(([detail, verList]) => {
        if (!active) return;
        setProjectDetail(detail);
        setVersions(verList);
      })
      .catch((err) => {
        if (active) setError(normalizeCoreError(err));
      })
      .finally(() => {
        if (active) setLoadingDetail(false);
      });

    return () => {
      active = false;
    };
  }, [
    selectedItem?.projectId,
    instance.minecraftVersion,
    instance.loader,
    kind,
    installedVersionsByProject,
    getOrPrefetchAnalysis,
  ]);

  const enqueueItem = useCallback(
    async (projectId: string, title: string, exactVersionId?: string) => {
      if (analyzingProjectsRef.current.has(projectId)) return;
      analyzingProjectsRef.current.add(projectId);
      setError(null);
      const exactId = exactVersionId && exactVersionId !== "auto" ? exactVersionId : null;
      const target: ContentInstallTarget_Deserialize = exactId
        ? { kind: "exactVersion", versionId: exactId, projectId, contentKind: kind }
        : { kind: "latest", projectId, preferredChannel, contentKind: kind };
      setAnalyzingProjectIds((prev) => {
        const next = new Set(prev);
        next.add(projectId);
        return next;
      });
      try {
        if (kind === "datapack") {
          await api.datapackEnqueueInstall(
            instance.id,
            dataPackScope ?? { kind: "global" },
            title,
            projectId,
            exactId,
            preferredChannel,
          );
          onModsChanged?.();
          return;
        }
        if (kind === "mod") {
          const analysis = await getOrPrefetchAnalysis(projectId, exactId);
          const hasInstallableOptionals = analysis.optionalDependencies.some(
            (d) => !d.alreadyInstalled,
          );
          if (analysis.hasConflicts || hasInstallableOptionals) {
            setPendingReview({ title, target, analysis });
            return;
          }
        }
        analysisCacheRef.current.clear();
        await api.contentEnqueueInstall(instance.id, title, target);
      } catch (err) {
        setError(normalizeCoreError(err));
      } finally {
        analyzingProjectsRef.current.delete(projectId);
        setAnalyzingProjectIds((prev) => {
          if (!prev.has(projectId)) return prev;
          const next = new Set(prev);
          next.delete(projectId);
          return next;
        });
      }
    },
    [instance.id, kind, dataPackScope, preferredChannel, getOrPrefetchAnalysis, onModsChanged],
  );

  async function handleConfirmReview(selectedOptionals: ResolvedDependencyItem_Serialize[]) {
    if (!pendingReview) return;
    await api.contentEnqueueInstall(instance.id, pendingReview.title, pendingReview.target);
    for (const opt of selectedOptionals) {
      const optTarget: ContentInstallTarget_Deserialize = opt.versionId
        ? {
            kind: "exactVersion",
            versionId: opt.versionId,
            projectId: opt.projectId,
            contentKind: "mod",
          }
        : {
            kind: "latest",
            projectId: opt.projectId,
            preferredChannel,
            contentKind: "mod",
          };
      await api.contentEnqueueInstall(instance.id, opt.title, optTarget);
    }
    setPendingReview(null);
  }

  // Keyboard navigation: ArrowUp / ArrowDown + Enter (non-blocking)
  const installedMatcher = useMemo(
    () => buildInstalledMatcher(installedItems ?? [], installedVersionsByProject),
    [installedItems, installedVersionsByProject],
  );

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === "SELECT" || tag === "TEXTAREA") return;
      if (lightboxUrl) {
        if (e.key === "Escape") setLightboxUrl(null);
        return;
      }
      if (hits.length === 0) return;

      if (e.key === "ArrowDown") {
        e.preventDefault();
        if (tag === "BUTTON") (e.target as HTMLElement).blur();
        setSelectedIndex((prev) => {
          const next = Math.min(hits.length - 1, prev + 1);
          rowRefs.current[next]?.scrollIntoView({ block: "nearest" });
          if (next >= hits.length - 5) {
            loadMoreHits();
          }
          return next;
        });
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        if (tag === "BUTTON") (e.target as HTMLElement).blur();
        setSelectedIndex((prev) => {
          const next = Math.max(0, prev - 1);
          rowRefs.current[next]?.scrollIntoView({ block: "nearest" });
          return next;
        });
      } else if (e.key === "Enter" && tag !== "BUTTON" && tag !== "A") {
        const mod = hits[selectedIndex];
        if (mod && !installedMatcher.isModrinthInstalled(mod.projectId, mod.slug, mod.title)) {
          e.preventDefault();
          enqueueItem(mod.projectId, mod.title);
        }
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [hits, selectedIndex, enqueueItem, lightboxUrl, installedMatcher, loadMoreHits]);

  const instanceQueue = useMemo(
    () => queueItems.filter((q) => q.instanceId === instance.id),
    [queueItems, instance.id],
  );

  const queueByProjectId = useMemo(() => {
    const map = new Map<string, ContentQueueItem_Serialize>();
    for (const item of instanceQueue) {
      if (item.projectId && !map.has(item.projectId)) {
        map.set(item.projectId, item);
      }
    }
    return map;
  }, [instanceQueue]);

  function toggleCategory(name: string) {
    setSelectedCategories((prev) =>
      prev.includes(name) ? prev.filter((c) => c !== name) : [...prev, name],
    );
  }

  const activeVersion = useMemo(() => {
    if (selectedVersionId === "auto") {
      return versions.find((v) => v.releaseType === preferredChannel) ?? versions[0] ?? null;
    }
    return versions.find((v) => v.versionId === selectedVersionId) ?? versions[0] ?? null;
  }, [versions, selectedVersionId, preferredChannel]);

  const requiredDepsCount = useMemo(
    () =>
      activeVersion
        ? activeVersion.dependencies.filter((d) => d.dependencyType === "required").length
        : 0,
    [activeVersion],
  );

  const kindInfo = KIND_LABELS[kind];
  const selectedInstalled = selectedItem
    ? installedMatcher.isModrinthInstalled(
        selectedItem.projectId,
        selectedItem.slug,
        selectedItem.title,
      )
    : false;
  const selectedInstalledVersionId = selectedItem
    ? installedMatcher.getModrinthVersionId(selectedItem.projectId)
    : null;
  const isDifferentVersionSelected =
    selectedInstalled &&
    selectedVersionId !== "auto" &&
    selectedVersionId !== selectedInstalledVersionId;
  const downloadDisabled = selectedInstalled && !isDifferentVersionSelected;

  function openLink(e: React.MouseEvent, url: string) {
    e.preventDefault();
    api.openExternalUrl(url).catch(() => {});
  }

  const providerSwitcher = (
    <div
      role="group"
      aria-label="Provedor de conteudo"
      className="inline-flex h-8 items-center rounded-lg border border-onyx-border bg-onyx-canvas p-0.5"
    >
      {(
        [
          { id: "modrinth", label: "Modrinth" },
          { id: "curseforge", label: "CurseForge" },
        ] as const
      ).map((p) => (
        <button
          key={p.id}
          type="button"
          onClick={() => setProvider(p.id)}
          className={`cursor-pointer rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
            provider === p.id
              ? "bg-onyx-accent/15 text-onyx-accent"
              : "text-onyx-secondary hover:text-onyx-ink"
          }`}
        >
          {p.label}
        </button>
      ))}
    </div>
  );

  if (provider === "curseforge") {
    return (
      <CurseforgeContentPane
        instance={instance}
        kind={kind}
        providerSwitcher={providerSwitcher}
        installedMatcher={installedMatcher}
        onModsChanged={onModsChanged}
        onNotify={onNotify}
      />
    );
  }

  return (
    <div className="flex h-full flex-col overflow-hidden">
      {/* Top Filter Toolbar (NO instance selector — locked to active instance!) */}
      <div className="shrink-0 space-y-2.5 border-b border-onyx-border bg-onyx-dock/80 px-5 py-3">
        <div className="flex flex-wrap items-center justify-between gap-2.5">
          <div className="flex flex-wrap items-center gap-2">
            {providerSwitcher}
            <div className="relative">
              <Search
                size={13}
                className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-onyx-accent"
              />
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={`Buscar ${kindInfo.plural} no Modrinth...`}
                className="h-8 w-64 rounded-lg border border-onyx-border bg-onyx-canvas pl-8 pr-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
              />
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <select
              value={sort}
              onChange={(e) => setSort(e.target.value as ModSearchSort)}
              aria-label="Ordenacao"
              className="h-8 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
            >
              {SORT_OPTIONS.map((o) => (
                <option key={o.id} value={o.id} className="bg-onyx-dock">
                  {o.label}
                </option>
              ))}
            </select>

            <div ref={catRef} className="relative">
              <button
                type="button"
                onClick={() => setCategoriesOpen((v) => !v)}
                className={`anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 text-xs font-medium ${
                  selectedCategories.length > 0
                    ? "border-onyx-accent/50 bg-onyx-accent/14 text-onyx-accent"
                    : "border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
                }`}
              >
                <Filter size={12} />
                <span>Categorias</span>
                {selectedCategories.length > 0 ? (
                  <span className="font-mono-tech rounded bg-onyx-accent px-1 text-[10px] font-bold text-onyx-on-accent">
                    {selectedCategories.length}
                  </span>
                ) : null}
              </button>

              {categoriesOpen ? (
                <div className="modal-pop onyx-facet absolute right-0 top-9 z-40 w-64 rounded-xl border border-onyx-border-strong bg-onyx-dock p-2.5 shadow-2xl">
                  <div className="mb-2 flex items-center justify-between">
                    <span className="text-[11px] font-semibold text-onyx-secondary">
                      Categorias Modrinth
                    </span>
                    {selectedCategories.length > 0 ? (
                      <button
                        type="button"
                        onClick={() => setSelectedCategories([])}
                        className="cursor-pointer text-[11px] text-onyx-accent hover:underline"
                      >
                        Limpar
                      </button>
                    ) : null}
                  </div>
                  <div className="flex max-h-52 flex-wrap gap-1.5 overflow-y-auto">
                    {categories.map((cat) => {
                      const active = selectedCategories.includes(cat.name);
                      return (
                        <button
                          key={cat.name}
                          type="button"
                          onClick={() => toggleCategory(cat.name)}
                          className={`anim-btn cursor-pointer rounded-md border px-2 py-1 text-[11px] capitalize ${
                            active
                              ? "border-onyx-accent bg-onyx-accent/15 text-onyx-accent"
                              : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:text-onyx-ink"
                          }`}
                        >
                          {cat.name}
                        </button>
                      );
                    })}
                  </div>
                </div>
              ) : null}
            </div>

            {kind === "shader" ? (
              <div
                role="group"
                aria-label="Filtro de shader loader"
                className="inline-flex h-8 items-center rounded-lg border border-onyx-border bg-onyx-canvas p-0.5"
              >
                {(
                  [
                    { id: "all", label: "Todos" },
                    { id: "iris", label: "Iris" },
                    { id: "optifine", label: "OptiFine" },
                  ] as const
                ).map((opt) => (
                  <button
                    key={opt.id}
                    type="button"
                    onClick={() => setShaderLoader(opt.id)}
                    className={`cursor-pointer rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                      shaderLoader === opt.id
                        ? "bg-onyx-accent/15 text-onyx-accent"
                        : "text-onyx-secondary hover:text-onyx-ink"
                    }`}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            ) : null}

            {kind === "mod" ? (
              <select
                value={environment}
                onChange={(e) => setEnvironment(e.target.value as ModEnvironmentFilter | "all")}
                aria-label="Ambiente"
                className="h-8 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
              >
                {ENV_OPTIONS.map((o) => (
                  <option key={o.id} value={o.id} className="bg-onyx-dock">
                    {o.label}
                  </option>
                ))}
              </select>
            ) : null}

            <button
              type="button"
              onClick={() => setOpenSourceOnly((v) => !v)}
              aria-pressed={openSourceOnly}
              className={`anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 text-xs font-medium ${
                openSourceOnly
                  ? "border-onyx-accent/50 bg-onyx-accent/14 text-onyx-accent"
                  : "border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
              }`}
            >
              <Code2 size={12} />
              <span>Open Source</span>
            </button>

            <select
              value={preferredChannel}
              onChange={(e) => setPreferredChannel(e.target.value as ReleaseChannel)}
              aria-label="Canal preferido"
              className="h-8 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
            >
              {CHANNEL_OPTIONS.map((c) => (
                <option key={c.id} value={c.id} className="bg-onyx-dock">
                  {c.label}
                </option>
              ))}
            </select>

            <DownloadQueuePopover
              items={instanceQueue}
              onCancelItem={onCancelQueueItem}
              onClearFinished={() => onClearFinishedQueue(instance.id)}
            />
          </div>
        </div>

        {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}
      </div>

      {/* Prism-Style Split Pane */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <section
          aria-label="Lista do Modrinth"
          className="flex w-[356px] shrink-0 flex-col border-r border-onyx-border bg-onyx-canvas"
        >
          <div className="flex items-center justify-between border-b border-onyx-border px-3.5 py-2 text-[11px] text-onyx-muted">
            <span>{loadingList ? "Buscando..." : `${totalHits} resultados`}</span>
            <span className="font-mono-tech">Setas + Enter</span>
          </div>

          <div
            ref={listScrollRef}
            onScroll={(e) => {
              const el = e.currentTarget;
              if (el.scrollHeight - el.scrollTop - el.clientHeight < 260) {
                loadMoreHits();
              }
            }}
            className="flex-1 space-y-1.5 overflow-y-auto p-2.5"
          >
            {loadingList ? (
              [0, 1, 2, 3, 4, 5].map((k) => (
                <div
                  key={k}
                  className="h-16 rounded-xl border border-onyx-border bg-onyx-surface/70 opacity-60"
                />
              ))
            ) : hits.length === 0 ? (
              <div className="py-12 text-center">
                <Sparkles size={22} className="mx-auto text-onyx-muted" />
                <p className="mt-2 text-xs font-medium text-onyx-ink">Nenhum resultado encontrado</p>
                <p className="mt-1 text-[11px] text-onyx-muted">
                  Tente ajustar os filtros ou a busca.
                </p>
              </div>
            ) : (
              hits.map((mod, idx) => {
                const isSelected = idx === selectedIndex;
                const isInstalled = installedMatcher.isModrinthInstalled(
                  mod.projectId,
                  mod.slug,
                  mod.title,
                );
                const qItem = queueByProjectId.get(mod.projectId);
                const isQueued =
                  qItem &&
                  (qItem.status === "queued" ||
                    qItem.status === "resolving" ||
                    qItem.status === "downloading");

                return (
                  <div
                    key={mod.projectId}
                    ref={(el) => {
                      rowRefs.current[idx] = el;
                    }}
                    onClick={() => setSelectedIndex(idx)}
                    className={`anim-card flex cursor-pointer items-center justify-between gap-2.5 rounded-xl border px-3 py-2.5 ${
                      isSelected
                        ? "onyx-facet border-onyx-accent/55 bg-onyx-hover"
                        : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
                    }`}
                  >
                    <div className="flex min-w-0 items-center gap-2.5">
                      {mod.iconUrl ? (
                        <img
                          src={mod.iconUrl}
                          alt=""
                          loading="lazy"
                          className="h-9 w-9 shrink-0 rounded-lg border border-onyx-border object-cover"
                        />
                      ) : (
                        <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-onyx-accent">
                          <Package size={16} />
                        </div>
                      )}
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span className="truncate text-xs font-semibold text-onyx-ink">
                            {mod.title}
                          </span>
                          {isInstalled ? (
                            <span className="font-mono-tech shrink-0 rounded bg-onyx-accent/15 px-1 py-0.5 text-[9px] font-semibold text-onyx-accent">
                              INSTALADO
                            </span>
                          ) : isQueued || analyzingProjectIds.has(mod.projectId) ? (
                            <span className="font-mono-tech shrink-0 rounded bg-status-running/15 px-1 py-0.5 text-[9px] font-semibold text-status-running">
                              FILA
                            </span>
                          ) : null}
                        </div>
                        <p className="mt-0.5 line-clamp-1 text-[11px] text-onyx-muted">
                          {mod.description}
                        </p>
                      </div>
                    </div>

                    <button
                      type="button"
                      disabled={Boolean(isQueued) || analyzingProjectIds.has(mod.projectId)}
                      onClick={(e) => {
                        e.stopPropagation();
                        enqueueItem(mod.projectId, mod.title);
                      }}
                      title={
                        isQueued || analyzingProjectIds.has(mod.projectId)
                          ? "Na fila de download"
                          : `Baixar melhor versao (${preferredChannel})`
                      }
                      aria-label={`Baixar ${mod.title}`}
                      className={`anim-btn flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-lg border disabled:cursor-default ${
                        isQueued || analyzingProjectIds.has(mod.projectId)
                          ? "border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent"
                          : isInstalled
                            ? "border-onyx-border bg-onyx-canvas text-onyx-accent hover:border-onyx-accent/50"
                            : "border-onyx-border-strong bg-onyx-raised text-onyx-ink hover:border-onyx-accent hover:bg-onyx-accent hover:text-onyx-on-accent"
                      }`}
                    >
                      {isQueued || analyzingProjectIds.has(mod.projectId) ? (
                        <Loader2 size={14} className="spin-fast" />
                      ) : isInstalled ? (
                        <Check size={14} />
                      ) : (
                        <Download size={14} />
                      )}
                    </button>
                  </div>
                );
              })
            )}
            {!loadingList && hits.length > 0 ? (
              <div ref={loadMoreSentinelRef} className="py-3 text-center text-[11px] text-onyx-muted">
                {loadingMore ? (
                  <span className="inline-flex items-center gap-1.5">
                    <Loader2 size={12} className="spin-fast text-onyx-accent" />
                    Carregando mais...
                  </span>
                ) : hasMore ? (
                  <span>
                    Role para carregar mais ({hits.length} de {totalHits})
                  </span>
                ) : (
                  <span>Fim dos resultados ({hits.length})</span>
                )}
              </div>
            ) : null}
          </div>
        </section>

        {/* Right Pane */}
        <section
          aria-label="Pagina do projeto"
          className="flex min-w-0 flex-1 flex-col bg-onyx-canvas"
        >
          {!selectedItem ? (
            <div className="flex flex-1 flex-col items-center justify-center p-8 text-center">
              <Package size={28} className="text-onyx-muted" />
              <p className="mt-2 text-xs font-medium text-onyx-secondary">
                Selecione um item a esquerda para visualizar a pagina completa.
              </p>
            </div>
          ) : (
            <>
              <div className="flex-1 space-y-5 overflow-y-auto p-6">
                <div className="flex items-start justify-between gap-4 border-b border-onyx-border pb-4">
                  <div className="flex min-w-0 items-start gap-3.5">
                    {selectedItem.iconUrl ? (
                      <img
                        src={selectedItem.iconUrl}
                        alt=""
                        className="h-14 w-14 shrink-0 rounded-2xl border border-onyx-border object-cover"
                      />
                    ) : (
                      <div className="onyx-facet flex h-14 w-14 shrink-0 items-center justify-center rounded-2xl border border-onyx-border bg-onyx-surface text-onyx-accent">
                        <Package size={26} />
                      </div>
                    )}
                    <div className="min-w-0">
                      <h2 className="text-lg font-bold tracking-tight text-onyx-ink">
                        {projectDetail?.title ?? selectedItem.title}
                      </h2>
                      <p className="mt-0.5 text-xs text-onyx-secondary">
                        {projectDetail?.description ?? selectedItem.description}
                      </p>
                      <div className="mt-2 flex flex-wrap items-center gap-1.5">
                        <span className="font-mono-tech text-[11px] text-onyx-muted">
                          por {selectedItem.author}
                        </span>
                        {(projectDetail?.categories ?? selectedItem.categories)
                          .slice(0, 5)
                          .map((cat) => (
                            <span
                              key={cat}
                              className="rounded-md border border-onyx-border bg-onyx-surface px-1.5 py-0.5 text-[10px] capitalize text-onyx-secondary"
                            >
                              {cat}
                            </span>
                          ))}
                      </div>
                    </div>
                  </div>
                  {projectDetail ? (
                    <span className="font-mono-tech shrink-0 text-[11px] text-onyx-muted">
                      Atualizado {formatRelativeUtc(projectDetail.updatedAtUtc)}
                    </span>
                  ) : null}
                </div>

                {loadingDetail ? (
                  <div className="space-y-3">
                    <div className="h-32 rounded-xl border border-onyx-border bg-onyx-surface/70 opacity-60" />
                    <div className="h-24 rounded-xl border border-onyx-border bg-onyx-surface/70 opacity-60" />
                  </div>
                ) : projectDetail ? (
                  <>
                    {projectDetail.gallery.length > 0 ? (
                      <div className="space-y-2">
                        <div className="flex items-center gap-1.5 text-xs font-semibold text-onyx-secondary">
                          <ImageIcon size={13} className="text-onyx-accent" />
                          <span>Galeria ({projectDetail.gallery.length})</span>
                        </div>
                        <div className="flex gap-3 overflow-x-auto pb-1">
                          {projectDetail.gallery.map((img, i) => (
                            <button
                              key={`${img.url}_${i}`}
                              type="button"
                              onClick={() => setLightboxUrl(img.url)}
                              className="anim-card relative h-32 w-56 shrink-0 cursor-pointer overflow-hidden rounded-xl border border-onyx-border bg-onyx-surface text-left hover:border-onyx-accent/50"
                            >
                              <img
                                src={img.url}
                                alt={img.title ?? ""}
                                loading="lazy"
                                className="h-full w-full object-cover"
                              />
                              {img.title ? (
                                <div className="absolute inset-x-0 bottom-0 truncate bg-black/70 px-2.5 py-1 text-[10px] font-medium text-onyx-ink">
                                  {img.title}
                                </div>
                              ) : null}
                            </button>
                          ))}
                        </div>
                      </div>
                    ) : null}

                    <div className="rounded-xl border border-onyx-border bg-onyx-surface/40 p-5">
                      <MarkdownBody markdown={projectDetail.body} />
                    </div>
                  </>
                ) : null}
              </div>

              <footer className="onyx-facet shrink-0 border-t border-onyx-border bg-onyx-dock px-5 py-3">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-[11px] text-onyx-secondary">
                    <span className="font-mono-tech inline-flex items-center gap-1 text-onyx-ink">
                      <Download size={12} className="text-onyx-accent" />
                      {formatDownloads(projectDetail?.downloads ?? selectedItem.downloads)}
                    </span>
                    {projectDetail?.followers !== null && projectDetail?.followers !== undefined ? (
                      <span className="font-mono-tech inline-flex items-center gap-1">
                        <Heart size={12} className="text-onyx-muted" />
                        {formatDownloads(projectDetail.followers)}
                      </span>
                    ) : null}
                    {projectDetail ? (
                      <>
                        <span className="font-mono-tech inline-flex items-center gap-1">
                          <Monitor size={12} className="text-onyx-muted" />
                          {projectDetail.clientSide}
                          <span className="text-onyx-muted">/</span>
                          <Server size={12} className="text-onyx-muted" />
                          {projectDetail.serverSide}
                        </span>
                        {projectDetail.licenseId ? (
                          <span className="font-mono-tech inline-flex items-center gap-1">
                            <Scale size={12} className="text-onyx-muted" />
                            {projectDetail.licenseId}
                          </span>
                        ) : null}
                      </>
                    ) : null}
                    <span className="font-mono-tech inline-flex items-center gap-1">
                      <Layers size={12} className="text-onyx-muted" />
                      {requiredDepsCount} dep
                    </span>

                    {projectDetail ? (
                      <div className="flex items-center gap-2 border-l border-onyx-border pl-3">
                        {projectDetail.sourceUrl ? (
                          <a
                            href={projectDetail.sourceUrl}
                            onClick={(e) => openLink(e, projectDetail.sourceUrl!)}
                            className="inline-flex cursor-pointer items-center gap-1 hover:text-onyx-accent"
                          >
                            <Code2 size={12} />
                            <span>Source</span>
                          </a>
                        ) : null}
                        {projectDetail.wikiUrl ? (
                          <a
                            href={projectDetail.wikiUrl}
                            onClick={(e) => openLink(e, projectDetail.wikiUrl!)}
                            className="inline-flex cursor-pointer items-center gap-1 hover:text-onyx-accent"
                          >
                            <BookOpen size={12} />
                            <span>Wiki</span>
                          </a>
                        ) : null}
                        {projectDetail.issuesUrl ? (
                          <a
                            href={projectDetail.issuesUrl}
                            onClick={(e) => openLink(e, projectDetail.issuesUrl!)}
                            className="inline-flex cursor-pointer items-center gap-1 hover:text-onyx-accent"
                          >
                            <Bug size={12} />
                            <span>Issues</span>
                          </a>
                        ) : null}
                        {projectDetail.discordUrl ? (
                          <a
                            href={projectDetail.discordUrl}
                            onClick={(e) => openLink(e, projectDetail.discordUrl!)}
                            className="inline-flex cursor-pointer items-center gap-1 hover:text-onyx-accent"
                          >
                            <MessageSquare size={12} />
                            <span>Discord</span>
                          </a>
                        ) : null}
                        <a
                          href={`https://modrinth.com/${kind}/${projectDetail.slug}`}
                          onClick={(e) =>
                            openLink(e, `https://modrinth.com/${kind}/${projectDetail.slug}`)
                          }
                          title="Abrir no Modrinth"
                          className="inline-flex cursor-pointer items-center gap-0.5 hover:text-onyx-accent"
                        >
                          <ExternalLink size={11} />
                        </a>
                      </div>
                    ) : null}
                  </div>

                  <div className="flex items-center gap-2">
                    <select
                      value={selectedVersionId}
                      onChange={(e) => setSelectedVersionId(e.target.value)}
                      aria-label="Versao"
                      className="font-mono-tech h-8 max-w-[200px] rounded-lg border border-onyx-border bg-onyx-surface px-2 text-[11px] text-onyx-ink focus:border-onyx-accent focus:outline-none"
                    >
                      <option value="auto" className="bg-onyx-dock">
                        Auto ({preferredChannel})
                      </option>
                      {versions.map((v) => (
                        <option key={v.versionId} value={v.versionId} className="bg-onyx-dock">
                          {v.versionNumber} ({v.releaseType})
                          {selectedInstalledVersionId === v.versionId ? " · atual" : ""}
                        </option>
                      ))}
                    </select>

                    <button
                      type="button"
                      disabled={downloadDisabled}
                      onClick={() =>
                        enqueueItem(
                          selectedItem.projectId,
                          selectedItem.title,
                          selectedVersionId === "auto" ? undefined : selectedVersionId,
                        )
                      }
                      className={`anim-btn inline-flex h-8 items-center gap-1.5 rounded-lg px-3.5 text-xs font-semibold ${
                        downloadDisabled
                          ? "cursor-not-allowed border border-onyx-border bg-onyx-surface text-onyx-muted"
                          : "cursor-pointer bg-onyx-accent text-onyx-on-accent hover:bg-onyx-accent-hover"
                      }`}
                    >
                      {downloadDisabled ? (
                        <>
                          <Check size={13} className="text-onyx-accent" />
                          <span>Instalado</span>
                        </>
                      ) : isDifferentVersionSelected ? (
                        <>
                          <RefreshCw size={13} />
                          <span>Alterar versao</span>
                        </>
                      ) : (
                        <>
                          <Download size={13} />
                          <span>Baixar</span>
                        </>
                      )}
                    </button>
                  </div>
                </div>
              </footer>
            </>
          )}
        </section>
      </div>

      <ModInstallReviewModal
        open={Boolean(pendingReview)}
        instanceId={instance.id}
        instanceRunning={instance.runState === "running" || instance.runState === "preparing"}
        analysis={pendingReview?.analysis ?? null}
        onClose={() => setPendingReview(null)}
        onConfirm={handleConfirmReview}
        onModsChanged={() => onModsChanged?.()}
      />

      {lightboxUrl ? (
        <div
          onClick={() => setLightboxUrl(null)}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-6"
        >
          <button
            type="button"
            onClick={() => setLightboxUrl(null)}
            aria-label="Fechar imagem"
            className="anim-btn fixed right-6 top-6 cursor-pointer rounded-xl border border-onyx-border-strong bg-onyx-dock p-2 text-onyx-ink"
          >
            <X size={18} />
          </button>
          <img
            src={lightboxUrl}
            alt=""
            onClick={(e) => e.stopPropagation()}
            className="modal-pop max-h-[86vh] max-w-[90vw] rounded-2xl border border-onyx-border-strong object-contain shadow-2xl"
          />
        </div>
      ) : null}
    </div>
  );
}
