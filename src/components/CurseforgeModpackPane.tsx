import { useCallback, useEffect, useRef, useState } from "react";
import {
  ExternalLink,
  FolderOpen,
  Loader2,
  Package,
  Search,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  CurseforgeFileSummary_Serialize,
  CurseforgeProjectDetail_Serialize,
  CurseforgeProjectSummary_Serialize,
  CurseforgeSearchSort,
  LoaderKind,
  MinecraftVersionSummary,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { formatBytes, formatDownloads, formatRelativeUtc } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";
import { SanitizedHtmlBody } from "./SanitizedHtmlBody";

interface CurseforgeModpackPaneProps {
  releaseVersions: MinecraftVersionSummary[];
  providerSwitcher: React.ReactNode;
  onSwitchToImport: () => void;
}

const CF_MODPACK_LOADERS: { id: LoaderKind | "all"; label: string }[] = [
  { id: "all", label: "Loader: Todos" },
  { id: "fabric", label: "Fabric" },
  { id: "neoForge", label: "NeoForge" },
  { id: "forge", label: "Forge" },
  { id: "quilt", label: "Quilt" },
];

const CF_SORT_OPTIONS: { id: CurseforgeSearchSort; label: string }[] = [
  { id: "popularity", label: "Popularidade" },
  { id: "totalDownloads", label: "Downloads" },
  { id: "lastUpdated", label: "Atualizados" },
  { id: "releasedDate", label: "Recentes" },
  { id: "featured", label: "Destaque" },
];

export function CurseforgeModpackPane({
  releaseVersions,
  providerSwitcher,
  onSwitchToImport,
}: CurseforgeModpackPaneProps) {
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<CurseforgeSearchSort>("popularity");
  const [mcFilter, setMcFilter] = useState<string>("");
  const [loaderFilter, setLoaderFilter] = useState<LoaderKind | "all">("all");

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
          kind: "modpack",
          minecraftVersion: mcFilter || null,
          loader: loaderFilter === "all" ? null : loaderFilter,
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
  }, [query, sort, mcFilter, loaderFilter]);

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
        kind: "modpack",
        minecraftVersion: mcFilter || null,
        loader: loaderFilter === "all" ? null : loaderFilter,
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
  }, [loadingList, exhausted, totalCount, query, mcFilter, loaderFilter, sort]);

  useEffect(() => {
    const root = listScrollRef.current;
    const sentinel = sentinelRef.current;
    if (!root || !sentinel || exhausted) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) loadMore();
      },
      { root, rootMargin: "160px 0px" },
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
          mcFilter || null,
          loaderFilter === "all" ? null : loaderFilter,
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
  }, [selectedHit?.modId, mcFilter, loaderFilter]);

  const activeFile =
    selectedFileId === "auto"
      ? files[0] ?? null
      : files.find((f) => String(f.fileId) === selectedFileId) ?? files[0] ?? null;

  function handleOpenDownload() {
    if (!selectedHit) return;
    const targetUrl =
      activeFile?.downloadUrl ??
      (activeFile && selectedHit.websiteUrl
        ? `${selectedHit.websiteUrl.replace(/\/$/, "")}/files/${activeFile.fileId}`
        : selectedHit.websiteUrl);
    if (targetUrl) {
      api.openExternalUrl(targetUrl).catch(() => {});
    }
  }

  return (
    <div className="flex h-[min(520px,66vh)] flex-col">
      {/* Toolbar */}
      <div className="flex flex-wrap items-center gap-2 border-b border-onyx-border bg-onyx-canvas/40 px-4 py-2.5">
        {providerSwitcher}
        <div className="relative min-w-44 flex-1">
          <Search
            size={13}
            className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-onyx-muted"
          />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Buscar modpacks na CurseForge..."
            className="h-8 w-full rounded-lg border border-onyx-border bg-onyx-surface pl-8 pr-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
          />
        </div>

        <select
          value={mcFilter}
          onChange={(e) => setMcFilter(e.target.value)}
          aria-label="Versao do Minecraft"
          className="font-mono-tech h-8 rounded-lg border border-onyx-border bg-onyx-surface px-2 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
        >
          <option value="" className="bg-onyx-dock">
            MC: Todas
          </option>
          {releaseVersions.map((v) => (
            <option key={v.id} value={v.id} className="bg-onyx-dock">
              MC {v.id}
            </option>
          ))}
        </select>

        <select
          value={loaderFilter}
          onChange={(e) => setLoaderFilter(e.target.value as LoaderKind | "all")}
          aria-label="Loader"
          className="h-8 rounded-lg border border-onyx-border bg-onyx-surface px-2 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
        >
          {CF_MODPACK_LOADERS.map((l) => (
            <option key={l.id} value={l.id} className="bg-onyx-dock">
              {l.label}
            </option>
          ))}
        </select>

        <select
          value={sort}
          onChange={(e) => setSort(e.target.value as CurseforgeSearchSort)}
          aria-label="Ordenacao"
          className="h-8 rounded-lg border border-onyx-border bg-onyx-surface px-2 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
        >
          {CF_SORT_OPTIONS.map((o) => (
            <option key={o.id} value={o.id} className="bg-onyx-dock">
              {o.label}
            </option>
          ))}
        </select>
      </div>

      {error ? (
        <div className="px-4 pt-3">
          <ErrorBanner error={error} onDismiss={() => setError(null)} />
        </div>
      ) : null}

      {/* Split Pane */}
      <div className="grid min-h-0 flex-1 grid-cols-1 md:grid-cols-12">
        {/* Left List */}
        <div
          ref={listScrollRef}
          className="min-h-0 overflow-y-auto border-r border-onyx-border p-3 md:col-span-5"
        >
          {loadingList ? (
            <div className="flex h-40 items-center justify-center text-xs text-onyx-muted">
              <Loader2 size={15} className="spin-fast mr-2 text-onyx-accent" />
              Buscando modpacks...
            </div>
          ) : hits.length === 0 ? (
            <div className="flex h-40 flex-col items-center justify-center gap-2 text-center text-xs text-onyx-muted">
              <Package size={18} className="text-onyx-muted/60" />
              <span>Nenhum modpack CurseForge encontrado.</span>
            </div>
          ) : (
            <div className="space-y-1.5">
              {hits.map((hit, idx) => {
                const selected = idx === selectedIndex;
                return (
                  <button
                    key={hit.modId}
                    type="button"
                    onClick={() => setSelectedIndex(idx)}
                    className={`flex w-full cursor-pointer items-center gap-3 rounded-xl border p-2.5 text-left transition-colors ${
                      selected
                        ? "border-onyx-accent/55 bg-onyx-surface"
                        : "border-onyx-border/70 bg-onyx-surface/40 hover:border-onyx-border-strong hover:bg-onyx-surface"
                    }`}
                  >
                    {hit.iconUrl ? (
                      <img
                        src={hit.iconUrl}
                        alt={hit.name}
                        className="h-9 w-9 shrink-0 rounded-lg border border-onyx-border object-cover"
                      />
                    ) : (
                      <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-muted">
                        <Package size={15} />
                      </div>
                    )}
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-xs font-semibold text-onyx-ink">{hit.name}</p>
                      <p className="truncate text-[11px] text-onyx-secondary">{hit.summary}</p>
                      <p className="font-mono-tech mt-0.5 text-[10px] text-onyx-muted">
                        {hit.author} · {formatDownloads(hit.downloadCount ?? 0)}
                      </p>
                    </div>
                  </button>
                );
              })}

              <div ref={sentinelRef} className="flex h-7 items-center justify-center text-[11px] text-onyx-muted">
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

        {/* Right Detail */}
        <div className="flex min-h-0 flex-col md:col-span-7">
          {!selectedHit ? (
            <div className="flex flex-1 items-center justify-center text-xs text-onyx-muted">
              Selecione um modpack para ver detalhes.
            </div>
          ) : (
            <>
              <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-4">
                <div className="flex items-start gap-3">
                  {selectedHit.iconUrl ? (
                    <img
                      src={selectedHit.iconUrl}
                      alt={selectedHit.name}
                      className="h-12 w-12 shrink-0 rounded-xl border border-onyx-border object-cover"
                    />
                  ) : (
                    <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-xl border border-onyx-border bg-onyx-surface text-onyx-accent">
                      <Package size={20} />
                    </div>
                  )}
                  <div className="min-w-0">
                    <h2 className="truncate text-sm font-semibold text-onyx-ink">
                      {selectedHit.name}
                    </h2>
                    <p className="mt-0.5 text-xs text-onyx-secondary">{selectedHit.summary}</p>
                    <p className="font-mono-tech mt-1 text-[11px] text-onyx-muted">
                      por {selectedHit.author} · {formatDownloads(selectedHit.downloadCount ?? 0)}{" "}
                      downloads
                    </p>
                  </div>
                </div>

                <div className="rounded-xl border border-onyx-border bg-onyx-surface/60 p-3.5">
                  {loadingDetail ? (
                    <div className="flex h-20 items-center justify-center text-xs text-onyx-muted">
                      <Loader2 size={14} className="spin-fast mr-2 text-onyx-accent" />
                      Carregando descricao...
                    </div>
                  ) : (
                    <SanitizedHtmlBody html={detail?.descriptionHtml ?? ""} />
                  )}
                </div>
              </div>

              {/* Action Footer */}
              <div className="space-y-2 border-t border-onyx-border bg-onyx-canvas/70 px-4 py-3">
                <select
                  value={selectedFileId}
                  onChange={(e) => setSelectedFileId(e.target.value)}
                  disabled={loadingDetail || files.length === 0}
                  aria-label="Versao do modpack"
                  className="font-mono-tech h-8 w-full rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none disabled:opacity-50"
                >
                  <option value="auto" className="bg-onyx-dock">
                    {files.length > 0
                      ? `Ultima versao (${files[0].displayName})`
                      : loadingDetail
                        ? "Carregando versoes..."
                        : "Nenhuma versao listada"}
                  </option>
                  {files.map((f) => (
                    <option key={f.fileId} value={String(f.fileId)} className="bg-onyx-dock">
                      {f.displayName} · {formatBytes(f.fileLength)} ·{" "}
                      {formatRelativeUtc(f.fileDateUtc)}
                    </option>
                  ))}
                </select>

                <div className="flex flex-wrap items-center justify-between gap-2">
                  <button
                    type="button"
                    onClick={onSwitchToImport}
                    className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
                  >
                    <FolderOpen size={13} />
                    <span>Importar .zip baixado</span>
                  </button>

                  <button
                    type="button"
                    onClick={handleOpenDownload}
                    className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
                  >
                    <ExternalLink size={13} />
                    <span>Baixar .zip no CurseForge</span>
                  </button>
                </div>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
