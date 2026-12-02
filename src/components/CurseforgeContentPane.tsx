import { useCallback, useEffect, useRef, useState } from "react";
import {
  Check,
  Download,
  ExternalLink,
  Loader2,
  Package,
  Search,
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
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import {
  createTaskId,
  formatBytes,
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
          limit: 25,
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
    }, 180);

    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [query, sort, kind, instance.minecraftVersion, instance.loader]);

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
        limit: 25,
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
  }, [loadingList, exhausted, totalCount, query, kind, instance.minecraftVersion, instance.loader, sort]);

  useEffect(() => {
    const root = listScrollRef.current;
    const sentinel = sentinelRef.current;
    if (!root || !sentinel || exhausted) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) loadMore();
      },
      { root, rootMargin: "180px 0px" },
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [loadMore, exhausted, hits.length]);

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

  async function handleInstall(project: CurseforgeProjectSummary_Serialize, explicitFileId?: number) {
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
            title: "Nenhuma versao compativel",
            message: `Nenhum arquivo compativel encontrado para ${project.name} (${instance.minecraftVersion}).`,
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
  }

  const chosenFileId =
    selectedFileId === "auto"
      ? files[0]?.fileId
      : Number(selectedFileId) || files[0]?.fileId;

  return (
    <div className="flex h-full flex-col overflow-hidden">
      {/* Top Toolbar */}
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
              aria-label="Ordenacao"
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

      {/* Split Pane */}
      <div className="grid min-h-0 flex-1 grid-cols-1 md:grid-cols-12">
        {/* Left: Results List */}
        <div
          ref={listScrollRef}
          className="min-h-0 overflow-y-auto border-r border-onyx-border bg-onyx-canvas/40 p-3 md:col-span-5"
        >
          {loadingList ? (
            <div className="flex h-48 items-center justify-center text-xs text-onyx-muted">
              <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
              Buscando na CurseForge...
            </div>
          ) : hits.length === 0 ? (
            <div className="flex h-48 flex-col items-center justify-center gap-2 text-center text-xs text-onyx-muted">
              <Package size={20} className="text-onyx-muted/60" />
              <span>Nenhum resultado encontrado para {instance.minecraftVersion}.</span>
            </div>
          ) : (
            <div className="space-y-1.5">
              {hits.map((hit, idx) => {
                const selected = idx === selectedIndex;
                const isInstalling = installingModId === hit.modId;
                const isInstalled = installedModIds.has(hit.modId);
                return (
                  <div
                    key={hit.modId}
                    onClick={() => setSelectedIndex(idx)}
                    role="button"
                    tabIndex={0}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        setSelectedIndex(idx);
                      }
                    }}
                    className={`flex cursor-pointer items-center justify-between gap-3 rounded-xl border px-3 py-2.5 transition-colors ${
                      selected
                        ? "border-onyx-accent/55 bg-onyx-surface"
                        : "border-onyx-border/70 bg-onyx-surface/50 hover:border-onyx-border-strong hover:bg-onyx-surface"
                    }`}
                  >
                    <div className="flex min-w-0 items-center gap-3">
                      {hit.iconUrl ? (
                        <img
                          src={hit.iconUrl}
                          alt={hit.name}
                          className="h-10 w-10 shrink-0 rounded-lg border border-onyx-border object-cover"
                        />
                      ) : (
                        <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-muted">
                          <Package size={16} />
                        </div>
                      )}
                      <div className="min-w-0">
                        <p className="truncate text-xs font-semibold text-onyx-ink">{hit.name}</p>
                        <p className="mt-0.5 truncate text-[11px] text-onyx-secondary">
                          {hit.summary}
                        </p>
                        <p className="font-mono-tech mt-0.5 text-[10px] text-onyx-muted">
                          {hit.author} · {formatDownloads(hit.downloadCount ?? 0)}
                        </p>
                      </div>
                    </div>

                    <button
                      type="button"
                      disabled={installingModId !== null || isInstalled}
                      onClick={(e) => {
                        e.stopPropagation();
                        handleInstall(hit);
                      }}
                      className={`anim-btn inline-flex h-8 shrink-0 cursor-pointer items-center gap-1 rounded-lg border px-2.5 text-[11px] font-medium disabled:opacity-50 ${
                        isInstalled
                          ? "border-onyx-accent/40 bg-onyx-accent/15 text-onyx-accent"
                          : "border-onyx-border bg-onyx-canvas text-onyx-ink hover:border-onyx-accent/60 hover:text-onyx-accent"
                      }`}
                    >
                      {isInstalling ? (
                        <Loader2 size={12} className="spin-fast text-onyx-accent" />
                      ) : isInstalled ? (
                        <Check size={12} />
                      ) : (
                        <Download size={12} />
                      )}
                      <span>{isInstalled ? "Instalado" : "Instalar"}</span>
                    </button>
                  </div>
                );
              })}

              <div ref={sentinelRef} className="flex h-8 items-center justify-center text-[11px] text-onyx-muted">
                {loadingMore ? (
                  <span className="inline-flex items-center gap-1.5">
                    <Loader2 size={12} className="spin-fast text-onyx-accent" />
                    Carregando mais...
                  </span>
                ) : null}
              </div>
            </div>
          )}
        </div>

        {/* Right: Detail Pane */}
        <div className="min-h-0 overflow-y-auto p-5 md:col-span-7">
          {!selectedHit ? (
            <div className="flex h-full items-center justify-center text-xs text-onyx-muted">
              Selecione um item para ver detalhes e versoes.
            </div>
          ) : (
            <div className="space-y-4">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="flex min-w-0 items-start gap-3.5">
                  {selectedHit.iconUrl ? (
                    <img
                      src={selectedHit.iconUrl}
                      alt={selectedHit.name}
                      className="h-14 w-14 shrink-0 rounded-xl border border-onyx-border object-cover"
                    />
                  ) : (
                    <div className="flex h-14 w-14 shrink-0 items-center justify-center rounded-xl border border-onyx-border bg-onyx-surface text-onyx-accent">
                      <Package size={22} />
                    </div>
                  )}
                  <div className="min-w-0">
                    <h2 className="text-base font-semibold text-onyx-ink">{selectedHit.name}</h2>
                    <p className="mt-0.5 text-xs text-onyx-secondary">{selectedHit.summary}</p>
                    <div className="font-mono-tech mt-1.5 flex flex-wrap items-center gap-2 text-[11px] text-onyx-muted">
                      <span>por {selectedHit.author}</span>
                      <span>· {formatDownloads(selectedHit.downloadCount ?? 0)} downloads</span>
                      {selectedHit.websiteUrl ? (
                        <button
                          type="button"
                          onClick={() => api.openExternalUrl(selectedHit.websiteUrl!).catch(() => {})}
                          className="inline-flex cursor-pointer items-center gap-1 text-onyx-accent hover:underline"
                        >
                          <ExternalLink size={11} />
                          CurseForge
                        </button>
                      ) : null}
                    </div>
                  </div>
                </div>
              </div>

              {/* Version picker + Install */}
              <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-xl border border-onyx-border bg-onyx-surface p-3">
                <select
                  value={selectedFileId}
                  onChange={(e) => setSelectedFileId(e.target.value)}
                  disabled={loadingDetail || files.length === 0}
                  aria-label="Selecionar versao"
                  className="font-mono-tech h-8 min-w-0 flex-1 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none disabled:opacity-50"
                >
                  <option value="auto" className="bg-onyx-dock">
                    {files.length > 0
                      ? `Auto (${files[0].displayName})`
                      : loadingDetail
                        ? "Carregando versoes..."
                        : "Nenhuma versao compativel"}
                  </option>
                  {files.map((f) => (
                    <option key={f.fileId} value={String(f.fileId)} className="bg-onyx-dock">
                      {f.displayName} · {f.releaseType} · {formatBytes(f.fileLength)} ·{" "}
                      {formatRelativeUtc(f.fileDateUtc)}
                    </option>
                  ))}
                </select>

                <button
                  type="button"
                  disabled={installingModId !== null || !chosenFileId}
                  onClick={() => handleInstall(selectedHit, chosenFileId)}
                  className="anim-btn inline-flex h-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                >
                  {installingModId === selectedHit.modId ? (
                    <Loader2 size={13} className="spin-fast" />
                  ) : (
                    <Download size={13} />
                  )}
                  <span>Instalar</span>
                </button>
              </div>

              {/* Description */}
              <div className="rounded-xl border border-onyx-border bg-onyx-surface/60 p-4">
                {loadingDetail ? (
                  <div className="flex h-24 items-center justify-center text-xs text-onyx-muted">
                    <Loader2 size={14} className="spin-fast mr-2 text-onyx-accent" />
                    Carregando descricao...
                  </div>
                ) : (
                  <SanitizedHtmlBody html={detail?.descriptionHtml ?? ""} />
                )}
              </div>
            </div>
          )}
        </div>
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
              "Downloads manuais concluidos",
              `${res.resolvedFiles.length} arquivo(s) movido(s) para a instancia.`,
            );
          }
        }}
      />
    </div>
  );
}
