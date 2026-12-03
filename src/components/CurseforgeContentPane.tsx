import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  Download,
  ExternalLink,
  Layers,
  Loader2,
  Package,
  Search,
  Sparkles,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  ContentKind,
  CurseforgeBlockedFile_Serialize,
  CurseforgeContentKind,
  CurseforgeFileSummary_Serialize,
  CurseforgeProjectDetail_Serialize,
  CurseforgeProjectSummary_Serialize,
  CurseforgeSearchSort,
  InstanceSummary_Serialize,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import type { InstalledContentMatcher } from "../lib/contentMatch";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import {
  createTaskId,
  formatDownloads,
  formatRelativeUtc,
} from "../lib/format";
import { CurseforgeBlockedFilesModal } from "./CurseforgeBlockedFilesModal";
import { ErrorBanner } from "./ErrorBanner";
import { SanitizedHtmlBody } from "./SanitizedHtmlBody";

interface CurseforgeContentPaneProps {
  instance: InstanceSummary_Serialize;
  kind: ContentKind;
  providerSwitcher: React.ReactNode;
  installedMatcher: InstalledContentMatcher;
  onModsChanged?: () => void;
  onNotify: (title: string, msg?: string) => void;
}

const CF_SORT_OPTIONS: { id: CurseforgeSearchSort; label: string }[] = [
  { id: "popularity", label: "Popularidade" },
  { id: "totalDownloads", label: "Downloads" },
  { id: "lastUpdated", label: "Atualizados" },
  { id: "releasedDate", label: "Recentes" },
  { id: "featured", label: "Destaque" },
  { id: "name", label: "Nome" },
];

const KIND_PLURAL: Record<ContentKind, string> = {
  mod: "mods",
  resourcepack: "resourcepacks",
  shader: "shaders",
  datapack: "data packs",
};

function toCfKind(kind: ContentKind): CurseforgeContentKind {
  return kind;
}

export function CurseforgeContentPane({
  instance,
  kind,
  providerSwitcher,
  installedMatcher,
  onModsChanged,
  onNotify,
}: CurseforgeContentPaneProps) {
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<CurseforgeSearchSort>("popularity");
  const [hits, setHits] = useState<CurseforgeProjectSummary_Serialize[]>([]);
  const [totalCount, setTotalCount] = useState(0);
  const [loadingList, setLoadingList] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [exhausted, setExhausted] = useState(false);
  const [selectedIndex, setSelectedIndex] = useState(0);

  const [detail, setDetail] = useState<CurseforgeProjectDetail_Serialize | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [files, setFiles] = useState<CurseforgeFileSummary_Serialize[]>([]);
  const [selectedFileId, setSelectedFileId] = useState<string>("auto");

  const [installingModId, setInstallingModId] = useState<number | null>(null);
  const [installProgress, setInstallProgress] = useState<TaskProgressEvent_Serialize | null>(null);
  const [installedModIds, setInstalledModIds] = useState<Set<number>>(() => new Set());
  const [blockedModalFiles, setBlockedModalFiles] = useState<CurseforgeBlockedFile_Serialize[]>([]);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  const searchEpochRef = useRef(0);
  const nextOffsetRef = useRef(0);
  const loadingMoreRef = useRef(false);
  const listScrollRef = useRef<HTMLDivElement>(null);
  const sentinelRef = useRef<HTMLDivElement>(null);
  const rowRefs = useRef<(HTMLDivElement | null)[]>([]);

  const selectedHit = hits[selectedIndex] ?? null;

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
        .curseforgeSearch({
          query: query.trim(),
          kind: toCfKind(kind),
          minecraftVersion: instance.minecraftVersion,
          loader: kind === "mod" ? instance.loader : null,
          offset: 0,
          limit: 30,
          sort,
          categoryId: null,
        })
        .then((res) => {
          if (!active || searchEpochRef.current !== epoch) return;
          const total = res.totalCount ?? res.hits.length;
          nextOffsetRef.current = res.hits.length;
          setHits(res.hits);
          setTotalCount(total);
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
  }, [query, sort, kind, instance.minecraftVersion, instance.loader]);

  const hasMore = !exhausted && hits.length > 0 && nextOffsetRef.current < totalCount;

  const loadMore = useCallback(() => {
    if (loadingList || loadingMoreRef.current || exhausted || nextOffsetRef.current >= totalCount) {
      return;
    }
    const epoch = searchEpochRef.current;
    const offset = nextOffsetRef.current;
    loadingMoreRef.current = true;
    setLoadingMore(true);

    api
      .curseforgeSearch({
        query: query.trim(),
        kind: toCfKind(kind),
        minecraftVersion: instance.minecraftVersion,
        loader: kind === "mod" ? instance.loader : null,
        offset,
        limit: 30,
        sort,
        categoryId: null,
      })
      .then((res) => {
        if (searchEpochRef.current !== epoch) return;
        const total = res.totalCount ?? totalCount;
        setTotalCount(total);
        if (res.hits.length === 0) {
          setExhausted(true);
          return;
        }
        nextOffsetRef.current = offset + res.hits.length;
        if (nextOffsetRef.current >= total) setExhausted(true);
        setHits((prev) => {
          const seen = new Set(prev.map((h) => h.modId));
          const unique = res.hits.filter((h) => !seen.has(h.modId));
          return unique.length > 0 ? [...prev, ...unique] : prev;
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
    totalCount,
    query,
    kind,
    instance.minecraftVersion,
    instance.loader,
    sort,
  ]);

  useEffect(() => {
    const root = listScrollRef.current;
    const sentinel = sentinelRef.current;
    if (!root || !sentinel || !hasMore) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) loadMore();
      },
      { root, rootMargin: "220px 0px" },
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [loadMore, hasMore, hits.length]);

  useEffect(() => {
    if (!selectedHit) {
      setDetail(null);
      setFiles([]);
      setSelectedFileId("auto");
      return;
    }
    let active = true;
    setLoadingDetail(true);
    setDetail(null);
    setFiles([]);
    setSelectedFileId("auto");

    Promise.all([
      api.curseforgeGetProject(selectedHit.modId).catch(() => null),
      api
        .curseforgeListFiles(
          selectedHit.modId,
          instance.minecraftVersion,
          kind === "mod" ? instance.loader : null,
        )
        .catch(() => []),
    ]).then(([proj, fileList]) => {
      if (!active) return;
      setDetail(proj);
      setFiles(fileList);
      setLoadingDetail(false);
    });

    return () => {
      active = false;
    };
  }, [selectedHit?.modId, instance.minecraftVersion, instance.loader, kind]);

  const handleInstall = useCallback(
    async (project: CurseforgeProjectSummary_Serialize, explicitFileId?: number) => {
      if (installingModId !== null) return;
      setError(null);
      setInstallingModId(project.modId);

      try {
        let targetFileId = explicitFileId ?? null;
        if (targetFileId === null) {
          const list =
            selectedHit?.modId === project.modId && files.length > 0
              ? files
              : await api.curseforgeListFiles(
                  project.modId,
                  instance.minecraftVersion,
                  kind === "mod" ? instance.loader : null,
                );
          if (list.length === 0) {
            setError({
              code: "NOT_FOUND",
              title: "Nenhuma versão compatível",
              message: `Nenhum arquivo compatível encontrado para ${project.name} (${instance.minecraftVersion}).`,
            });
            return;
          }
          targetFileId = list[0].fileId;
        }

        const taskId = createTaskId("cf-install");
        setInstallProgress({
          taskId,
          kind: "curseforge_install",
          step: "download",
          state: "running",
          current: 0,
          total: 1,
          bytesPerSec: null,
          message: `Instalando ${project.name}...`,
        });

        const res = await api.curseforgeInstallFile(
          instance.id,
          project.modId,
          targetFileId,
          toCfKind(kind),
          taskId,
          (ev) => setInstallProgress(ev),
        );

        onModsChanged?.();
        if (res.blockedFiles.length > 0) {
          setBlockedModalFiles(res.blockedFiles);
        } else {
          setInstalledModIds((prev) => new Set(prev).add(project.modId));
          const fallbackNote =
            res.modrinthFallbacksUsed > 0
              ? ` (${res.modrinthFallbacksUsed} via fallback Modrinth)`
              : "";
          onNotify("Instalado da CurseForge", `${project.name}${fallbackNote}`);
        }
      } catch (err) {
        const parsed = normalizeCoreError(err);
        if (parsed.code !== "CANCELLED") {
          setError(parsed);
        }
      } finally {
        setInstallingModId(null);
        setInstallProgress(null);
      }
    },
    [
      installingModId,
      selectedHit?.modId,
      files,
      instance.id,
      instance.minecraftVersion,
      instance.loader,
      kind,
      onModsChanged,
      onNotify,
    ],
  );

  // Keyboard navigation matching ModrinthBrowser (ArrowUp / ArrowDown + Enter)
  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (blockedModalFiles.length > 0) return;
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
      if (hits.length === 0) return;

      if (e.key === "ArrowDown") {
        e.preventDefault();
        if (tag === "BUTTON") (e.target as HTMLElement).blur();
        setSelectedIndex((prev) => {
          const next = Math.min(hits.length - 1, prev + 1);
          rowRefs.current[next]?.scrollIntoView({ block: "nearest" });
          if (next >= hits.length - 5) {
            loadMore();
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
        if (
          mod &&
          !installedModIds.has(mod.modId) &&
          !installedMatcher.isCurseforgeInstalled(mod.modId, mod.slug, mod.name)
        ) {
          e.preventDefault();
          handleInstall(mod);
        }
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    hits,
    selectedIndex,
    installedModIds,
    installedMatcher,
    blockedModalFiles.length,
    loadMore,
    handleInstall,
  ]);

  const activeFile = useMemo(() => {
    if (selectedFileId === "auto") return files[0] ?? null;
    return files.find((f) => String(f.fileId) === selectedFileId) ?? files[0] ?? null;
  }, [files, selectedFileId]);

  const requiredDepsCount = useMemo(
    () => (activeFile ? activeFile.dependencies.filter((d) => d.relationType === 3).length : 0),
    [activeFile],
  );

  const selectedInstalled = selectedHit
    ? installedModIds.has(selectedHit.modId) ||
      installedMatcher.isCurseforgeInstalled(
        selectedHit.modId,
        selectedHit.slug,
        selectedHit.name,
      )
    : false;

  function openLink(e: React.MouseEvent, url: string) {
    e.preventDefault();
    api.openExternalUrl(url).catch(() => {});
  }

  return (
    <div className="flex h-full flex-col overflow-hidden">
      {/* Top Filter Toolbar (identical structure to ModrinthBrowser) */}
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
                placeholder={`Buscar ${KIND_PLURAL[kind]} na CurseForge...`}
                className="h-8 w-64 rounded-lg border border-onyx-border bg-onyx-canvas pl-8 pr-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
              />
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <select
              value={sort}
              onChange={(e) => setSort(e.target.value as CurseforgeSearchSort)}
              aria-label="Ordenação"
              className="h-8 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
            >
              {CF_SORT_OPTIONS.map((o) => (
                <option key={o.id} value={o.id} className="bg-onyx-dock">
                  {o.label}
                </option>
              ))}
            </select>
          </div>
        </div>

        {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}
        {installingModId !== null && installProgress ? (
          <div className="flex items-center justify-between gap-2 rounded-lg border border-onyx-accent/35 bg-onyx-surface px-3 py-1.5 text-xs text-onyx-secondary">
            <span className="flex items-center gap-2 truncate">
              <Loader2 size={12} className="spin-fast shrink-0 text-onyx-accent" />
              <span className="truncate">{installProgress.message}</span>
            </span>
          </div>
        ) : null}
      </div>

      {/* Prism-Style Split Pane (identical proportions and classes to ModrinthBrowser) */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <section
          aria-label="Lista da CurseForge"
          className="flex w-[356px] shrink-0 flex-col border-r border-onyx-border bg-onyx-canvas"
        >
          <div className="flex items-center justify-between border-b border-onyx-border px-3.5 py-2 text-[11px] text-onyx-muted">
            <span>{loadingList ? "Buscando..." : `${totalCount} resultados`}</span>
            <span className="font-mono-tech">Setas + Enter</span>
          </div>

          <div
            ref={listScrollRef}
            onScroll={(e) => {
              const el = e.currentTarget;
              if (el.scrollHeight - el.scrollTop - el.clientHeight < 260) {
                loadMore();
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
                <p className="mt-2 text-xs font-medium text-onyx-ink">
                  Nenhum resultado encontrado
                </p>
                <p className="mt-1 text-[11px] text-onyx-muted">
                  Tente ajustar os filtros ou a busca.
                </p>
              </div>
            ) : (
              hits.map((mod, idx) => {
                const isSelected = idx === selectedIndex;
                const isInstalling = installingModId === mod.modId;
                const isInstalled =
                  installedModIds.has(mod.modId) ||
                  installedMatcher.isCurseforgeInstalled(mod.modId, mod.slug, mod.name);

                return (
                  <div
                    key={mod.modId}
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
                            {mod.name}
                          </span>
                          {isInstalled ? (
                            <span className="font-mono-tech shrink-0 rounded bg-onyx-accent/15 px-1 py-0.5 text-[9px] font-semibold text-onyx-accent">
                              INSTALADO
                            </span>
                          ) : isInstalling ? (
                            <span className="font-mono-tech shrink-0 rounded bg-status-running/15 px-1 py-0.5 text-[9px] font-semibold text-status-running">
                              BAIXANDO
                            </span>
                          ) : null}
                        </div>
                        <p className="mt-0.5 line-clamp-1 text-[11px] text-onyx-muted">
                          {mod.summary}
                        </p>
                      </div>
                    </div>

                    <button
                      type="button"
                      disabled={installingModId !== null}
                      onClick={(e) => {
                        e.stopPropagation();
                        handleInstall(mod);
                      }}
                      title={isInstalling ? "Instalando..." : `Baixar ${mod.name}`}
                      aria-label={`Baixar ${mod.name}`}
                      className={`anim-btn flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-lg border disabled:cursor-default ${
                        isInstalling
                          ? "border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent"
                          : isInstalled
                            ? "border-onyx-border bg-onyx-canvas text-onyx-accent hover:border-onyx-accent/50"
                            : "border-onyx-border-strong bg-onyx-raised text-onyx-ink hover:border-onyx-accent hover:bg-onyx-accent hover:text-onyx-on-accent"
                      }`}
                    >
                      {isInstalling ? (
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
              <div ref={sentinelRef} className="py-3 text-center text-[11px] text-onyx-muted">
                {loadingMore ? (
                  <span className="inline-flex items-center gap-1.5">
                    <Loader2 size={12} className="spin-fast text-onyx-accent" />
                    Carregando mais...
                  </span>
                ) : hasMore ? (
                  <span>
                    Role para carregar mais ({hits.length} de {totalCount})
                  </span>
                ) : (
                  <span>Fim dos resultados ({hits.length})</span>
                )}
              </div>
            ) : null}
          </div>
        </section>

        {/* Right Pane (identical layout and sticky footer to ModrinthBrowser) */}
        <section
          aria-label="Página do projeto"
          className="flex min-w-0 flex-1 flex-col bg-onyx-canvas"
        >
          {!selectedHit ? (
            <div className="flex flex-1 flex-col items-center justify-center p-8 text-center">
              <Package size={28} className="text-onyx-muted" />
              <p className="mt-2 text-xs font-medium text-onyx-secondary">
                Selecione um item a esquerda para visualizar a página completa.
              </p>
            </div>
          ) : (
            <>
              <div className="flex-1 space-y-5 overflow-y-auto p-6">
                <div className="flex items-start justify-between gap-4 border-b border-onyx-border pb-4">
                  <div className="flex min-w-0 items-start gap-3.5">
                    {selectedHit.iconUrl ? (
                      <img
                        src={selectedHit.iconUrl}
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
                        {detail?.summary.name ?? selectedHit.name}
                      </h2>
                      <p className="mt-0.5 text-xs text-onyx-secondary">
                        {detail?.summary.summary ?? selectedHit.summary}
                      </p>
                      <div className="mt-2 flex flex-wrap items-center gap-1.5">
                        <span className="font-mono-tech text-[11px] text-onyx-muted">
                          por {selectedHit.author}
                        </span>
                        {(detail?.summary.categories ?? selectedHit.categories)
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

                  {activeFile ? (
                    <span className="font-mono-tech shrink-0 text-[11px] text-onyx-muted">
                      Atualizado {formatRelativeUtc(activeFile.fileDateUtc)}
                    </span>
                  ) : null}
                </div>

                {loadingDetail ? (
                  <div className="space-y-3">
                    <div className="h-32 rounded-xl border border-onyx-border bg-onyx-surface/70 opacity-60" />
                    <div className="h-24 rounded-xl border border-onyx-border bg-onyx-surface/70 opacity-60" />
                  </div>
                ) : (
                  <div className="rounded-xl border border-onyx-border bg-onyx-surface/40 p-5">
                    <SanitizedHtmlBody html={detail?.descriptionHtml ?? ""} />
                  </div>
                )}
              </div>

              <footer className="onyx-facet shrink-0 border-t border-onyx-border bg-onyx-dock px-5 py-3">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-[11px] text-onyx-secondary">
                    <span className="font-mono-tech inline-flex items-center gap-1 text-onyx-ink">
                      <Download size={12} className="text-onyx-accent" />
                      {formatDownloads(
                        detail?.summary.downloadCount ?? selectedHit.downloadCount ?? 0,
                      )}
                    </span>
                    <span className="font-mono-tech inline-flex items-center gap-1">
                      <Layers size={12} className="text-onyx-muted" />
                      {requiredDepsCount} dep
                    </span>

                    {selectedHit.websiteUrl ? (
                      <div className="flex items-center gap-2 border-l border-onyx-border pl-3">
                        <a
                          href={selectedHit.websiteUrl}
                          onClick={(e) => openLink(e, selectedHit.websiteUrl!)}
                          title="Abrir na CurseForge"
                          className="inline-flex cursor-pointer items-center gap-1 hover:text-onyx-accent"
                        >
                          <span>CurseForge</span>
                          <ExternalLink size={11} />
                        </a>
                      </div>
                    ) : null}
                  </div>

                  <div className="flex items-center gap-2">
                    <select
                      value={selectedFileId}
                      onChange={(e) => setSelectedFileId(e.target.value)}
                      disabled={loadingDetail || files.length === 0}
                      aria-label="Versão"
                      className="font-mono-tech h-8 max-w-[220px] rounded-lg border border-onyx-border bg-onyx-surface px-2 text-[11px] text-onyx-ink focus:border-onyx-accent focus:outline-none disabled:opacity-50"
                    >
                      <option value="auto" className="bg-onyx-dock">
                        {files.length > 0
                          ? `Auto (${files[0].displayName})`
                          : loadingDetail
                            ? "Carregando..."
                            : "Sem versões"}
                      </option>
                      {files.map((f) => (
                        <option key={f.fileId} value={String(f.fileId)} className="bg-onyx-dock">
                          {f.displayName} ({f.releaseType})
                        </option>
                      ))}
                    </select>

                    <button
                      type="button"
                      disabled={installingModId !== null || !activeFile}
                      onClick={() => handleInstall(selectedHit, activeFile?.fileId)}
                      className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      {installingModId === selectedHit.modId ? (
                        <Loader2 size={13} className="spin-fast" />
                      ) : selectedInstalled ? (
                        <Check size={13} />
                      ) : (
                        <Download size={13} />
                      )}
                      <span>{selectedInstalled ? "Instalado" : "Baixar"}</span>
                    </button>
                  </div>
                </div>
              </footer>
            </>
          )}
        </section>
      </div>

      <CurseforgeBlockedFilesModal
        open={blockedModalFiles.length > 0}
        instanceId={instance.id}
        blockedFiles={blockedModalFiles}
        onClose={() => setBlockedModalFiles([])}
        onResolved={(res) => {
          onModsChanged?.();
          if (res.resolvedFiles.length > 0) {
            onNotify(
              "Downloads manuais concluídos",
              `${res.resolvedFiles.length} arquivo(s) movido(s) para a instância.`,
            );
          }
        }}
      />
    </div>
  );
}
