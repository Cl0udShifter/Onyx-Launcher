import { useCallback, useEffect, useRef, useState } from "react";
import {
  Check,
  Compass,
  Download,
  Eye,
  Link2,
  Loader2,
  Search,
  Shirt,
  UserSearch,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  Account_Serialize,
  OnlineSkinDetail_Serialize,
  OnlineSkinSort,
  OnlineSkinSummary_Serialize,
  SkinPreview,
  SkinVariant,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { formatDownloads, toImageDataUri } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";

export interface OnlinePreviewSelection {
  key: string;
  name: string;
  textureUrl: string;
  variant: SkinVariant;
  preview: SkinPreview;
  subtitle?: string;
  tags?: string[];
  views?: number | null;
}

interface OnlineSkinsExplorerProps {
  account: Account_Serialize;
  scrollRootRef: React.RefObject<HTMLDivElement | null>;
  selectedOnline: OnlinePreviewSelection | null;
  onSelectOnline: (selection: OnlinePreviewSelection | null) => void;
  onSavedToLibrary: () => void | Promise<void>;
  onAppliedToAccount: (savedToLibrary: boolean) => void | Promise<void>;
}

type OnlineSourceMode = "catalog" | "player" | "url";

/**
 * Renders the 8x8 Minecraft face (base head + 3D hat overlay) directly from a skin PNG URL
 * without requiring CORS or extra backend round-trips, supporting both 64x64 and 64x32 skins.
 */
function SkinFaceThumb({
  textureUrl,
  cachedAvatarBase64,
  loading,
}: {
  textureUrl: string;
  cachedAvatarBase64?: string | null;
  loading: boolean;
}) {
  const [imgHeight, setImgHeight] = useState<number>(64);
  const [failed, setFailed] = useState(false);

  if (loading) {
    return <Loader2 size={14} className="spin-fast text-onyx-accent" />;
  }

  const cachedUri = toImageDataUri(cachedAvatarBase64);
  if (cachedUri) {
    return (
      <img
        src={cachedUri}
        alt=""
        style={{ imageRendering: "pixelated" }}
        className="h-full w-full object-cover"
      />
    );
  }

  if (failed || !textureUrl) {
    return <Shirt size={15} className="text-onyx-muted" />;
  }

  // Container is 40x40px representing an 8x8 pixel region (scale = 5x).
  // Base face is at (8, 8); hat overlay is at (40, 8).
  const isLegacy = imgHeight === 32;
  const sheetHeightPx = isLegacy ? 160 : 320;

  return (
    <span className="relative block h-10 w-10 overflow-hidden bg-onyx-canvas">
      <img
        src={textureUrl}
        alt=""
        loading="lazy"
        decoding="async"
        onLoad={(e) => {
          const h = e.currentTarget.naturalHeight;
          if (h === 32 || h === 64) setImgHeight(h);
        }}
        onError={() => setFailed(true)}
        style={{
          imageRendering: "pixelated",
          width: 320,
          height: sheetHeightPx,
          maxWidth: "none",
          transform: "translate(-40px, -40px)",
        }}
        className="pointer-events-none absolute left-0 top-0 select-none"
      />
      <img
        src={textureUrl}
        alt=""
        loading="lazy"
        decoding="async"
        style={{
          imageRendering: "pixelated",
          width: 320,
          height: sheetHeightPx,
          maxWidth: "none",
          transform: "translate(-200px, -40px)",
        }}
        className="pointer-events-none absolute left-0 top-0 select-none"
      />
    </span>
  );
}

export function OnlineSkinsExplorer({
  account,
  scrollRootRef,
  selectedOnline,
  onSelectOnline,
  onSavedToLibrary,
  onAppliedToAccount,
}: OnlineSkinsExplorerProps) {
  const [mode, setMode] = useState<OnlineSourceMode>("catalog");
  const [error, setError] = useState<ParsedCoreError | null>(null);

  // Catalog (MineSkin v2) state
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<OnlineSkinSort>("popular");
  const [skins, setSkins] = useState<OnlineSkinSummary_Serialize[]>([]);
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [loadingList, setLoadingList] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [loadingUuid, setLoadingUuid] = useState<string | null>(null);
  const [detailCache, setDetailCache] = useState<Record<string, OnlineSkinDetail_Serialize>>({});
  const searchEpochRef = useRef(0);
  const loadingMoreRef = useRef(false);
  const popularContinuationRef = useRef(false);
  const sentinelRef = useRef<HTMLDivElement>(null);

  // Player Lookup (Mojang) state
  const [playerInput, setPlayerInput] = useState("");
  const [lookingUpPlayer, setLookingUpPlayer] = useState(false);

  // Direct HTTPS URL state
  const [urlInput, setUrlInput] = useState("");
  const [urlVariant, setUrlVariant] = useState<SkinVariant>("classic");
  const [loadingUrl, setLoadingUrl] = useState(false);

  // Action bar state
  const [customName, setCustomName] = useState("");
  const [saveCopyOnApply, setSaveCopyOnApply] = useState(true);
  const [busyAction, setBusyAction] = useState<"save" | "apply" | null>(null);
  const [statusFeedback, setStatusFeedback] = useState<string | null>(null);

  useEffect(() => {
    setCustomName(selectedOnline?.name ?? "");
    setStatusFeedback(null);
  }, [selectedOnline?.key]);

  // Search MineSkin catalog
  const runSearch = useCallback(
    async (reset: boolean, cursorOverride?: string | null) => {
      if (!reset && (loadingMoreRef.current || !cursorOverride)) return;
      const epoch = reset ? ++searchEpochRef.current : searchEpochRef.current;
      if (reset) {
        loadingMoreRef.current = false;
        popularContinuationRef.current = false;
        setLoadingList(true);
        setLoadingMore(false);
      } else {
        loadingMoreRef.current = true;
        setLoadingMore(true);
      }
      setError(null);
      try {
        // MineSkin /v2/skins/popular has a capped leaderboard whose `after` cursor is non-monotonic.
        // Request the top 100 popular skins upfront, then seamlessly continue infinite scroll via /v2/skins.
        const useLatestContinuation = !reset && sort === "popular" && popularContinuationRef.current;
        const effectiveSort: OnlineSkinSort = useLatestContinuation ? "latest" : sort;
        const effectiveLimit = reset && sort === "popular" ? 100 : 48;
        const effectiveAfter = reset
          ? null
          : cursorOverride === "__latest_start__"
            ? null
            : cursorOverride ?? null;

        const res = await api.skinOnlineSearch({
          query: query.trim() || null,
          sort: effectiveSort,
          after: effectiveAfter,
          limit: effectiveLimit,
          namedOnly: false,
        });
        if (epoch !== searchEpochRef.current) return;

        let addedCount = res.skins.length;
        if (reset) {
          setSkins(res.skins);
        } else {
          setSkins((prev) => {
            const seen = new Set(prev.map((s) => s.uuid));
            const next = [...prev];
            let added = 0;
            for (const item of res.skins) {
              if (!seen.has(item.uuid)) {
                next.push(item);
                added += 1;
              }
            }
            addedCount = added;
            return next;
          });
        }

        if (sort === "popular" && !popularContinuationRef.current) {
          // After loading the top 100 popular skins (or if popular exhausted), continue smoothly into latest
          if (reset || !res.nextCursor || addedCount === 0) {
            popularContinuationRef.current = true;
            setNextCursor("__latest_start__");
          } else {
            setNextCursor(res.nextCursor);
          }
        } else {
          setNextCursor(res.nextCursor);
        }
      } catch (err) {
        if (epoch === searchEpochRef.current) {
          setError(normalizeCoreError(err));
        }
      } finally {
        if (epoch === searchEpochRef.current) {
          loadingMoreRef.current = false;
          setLoadingList(false);
          setLoadingMore(false);
        }
      }
    },
    [query, sort],
  );

  // Debounced catalog search on mount and query/sort change
  useEffect(() => {
    if (mode !== "catalog") return;
    const handle = window.setTimeout(() => {
      runSearch(true, null);
    }, 260);
    return () => window.clearTimeout(handle);
  }, [mode, query, sort, runSearch]);

  // Automatic infinite scroll via IntersectionObserver
  useEffect(() => {
    if (mode !== "catalog" || loadingList || !nextCursor) return;
    const sentinel = sentinelRef.current;
    const root = scrollRootRef.current;
    if (!sentinel) return;

    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          runSearch(false, nextCursor);
        }
      },
      { root: root ?? null, rootMargin: "600px" },
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [mode, loadingList, nextCursor, skins.length, runSearch, scrollRootRef]);

  async function handleSelectCatalogSkin(item: OnlineSkinSummary_Serialize) {
    setError(null);
    const cached = detailCache[item.uuid];
    if (cached) {
      onSelectOnline({
        key: `mineskin:${cached.uuid}`,
        name: cached.name?.trim() || cached.shortId || "Skin MineSkin",
        textureUrl: cached.textureUrl,
        variant: cached.variant,
        preview: cached.preview,
        tags: cached.tags,
        views: cached.views,
      });
      return;
    }

    setLoadingUuid(item.uuid);
    try {
      const detail = await api.skinOnlineGetDetail(item.uuid);
      setDetailCache((prev) => ({ ...prev, [item.uuid]: detail }));
      onSelectOnline({
        key: `mineskin:${detail.uuid}`,
        name: detail.name?.trim() || detail.shortId || "Skin MineSkin",
        textureUrl: detail.textureUrl,
        variant: detail.variant,
        preview: detail.preview,
        tags: detail.tags,
        views: detail.views,
      });
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoadingUuid(null);
    }
  }

  async function handleLookupPlayer(e: React.FormEvent) {
    e.preventDefault();
    if (!playerInput.trim() || lookingUpPlayer) return;
    setError(null);
    setLookingUpPlayer(true);
    try {
      const res = await api.skinOnlineLookupPlayer(playerInput.trim());
      onSelectOnline({
        key: `player:${res.uuid}`,
        name: res.username,
        textureUrl: res.skinUrl,
        variant: res.variant,
        preview: res.preview,
        subtitle: `UUID ${res.uuid.slice(0, 8)}...`,
      });
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLookingUpPlayer(false);
    }
  }

  async function handlePreviewUrl(e: React.FormEvent) {
    e.preventDefault();
    if (!urlInput.trim() || loadingUrl) return;
    setError(null);
    setLoadingUrl(true);
    try {
      const preview = await api.skinOnlinePreviewUrl(urlInput.trim(), urlVariant);
      const lastSeg = urlInput.trim().split("/").pop()?.replace(/\.png$/i, "") ?? "";
      onSelectOnline({
        key: `url:${urlInput.trim()}:${urlVariant}`,
        name: lastSeg || "Skin HTTPS",
        textureUrl: urlInput.trim(),
        variant: urlVariant,
        preview,
        subtitle: "URL HTTPS direta",
      });
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoadingUrl(false);
    }
  }

  async function handleSaveToLibrary() {
    if (!selectedOnline || busyAction) return;
    setBusyAction("save");
    setError(null);
    setStatusFeedback(null);
    try {
      await api.skinOnlineImportToLibrary(
        customName.trim() || selectedOnline.name,
        selectedOnline.textureUrl,
        selectedOnline.variant,
      );
      await onSavedToLibrary();
      setStatusFeedback("Salva na sua biblioteca local.");
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyAction(null);
    }
  }

  async function handleApplyToAccount() {
    if (!selectedOnline || busyAction) return;
    setBusyAction("apply");
    setError(null);
    setStatusFeedback(null);
    try {
      await api.skinOnlineApplyToAccount(
        account.id,
        selectedOnline.textureUrl,
        selectedOnline.variant,
        saveCopyOnApply,
        customName.trim() || selectedOnline.name,
      );
      await onAppliedToAccount(saveCopyOnApply);
      setStatusFeedback(
        saveCopyOnApply
          ? "Skin aplicada na conta e salva na biblioteca."
          : "Skin aplicada na conta.",
      );
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyAction(null);
    }
  }

  const selectedAvatarSrc = toImageDataUri(selectedOnline?.preview.avatarBase64);

  return (
    <div className="space-y-4 pb-6">
      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {/* Compact Source Mode Switcher */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="inline-flex items-center gap-1 rounded-xl border border-onyx-border bg-onyx-surface p-1">
          {(
            [
              { id: "catalog", label: "Catálogo", icon: Compass },
              { id: "player", label: "Por Jogador", icon: UserSearch },
              { id: "url", label: "URL direta", icon: Link2 },
            ] as const
          ).map((item) => {
            const Icon = item.icon;
            const active = mode === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => {
                  setMode(item.id);
                  setError(null);
                }}
                className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium ${
                  active
                    ? "bg-onyx-accent/15 text-onyx-accent"
                    : "text-onyx-secondary hover:text-onyx-ink"
                }`}
              >
                <Icon size={13} />
                {item.label}
              </button>
            );
          })}
        </div>

        <span className="text-[11px] text-onyx-muted">
          Clique em qualquer skin para testar em 3D a esquerda
        </span>
      </div>

      {/* Selected Online Skin Action Bar (sticky while scrolling catalog) */}
      {selectedOnline ? (
        <div className="onyx-facet sticky top-0 z-20 rounded-xl border border-onyx-accent/45 bg-onyx-dock/95 p-4 shadow-lg backdrop-blur-md">
          <div className="flex flex-wrap items-center gap-3">
            {selectedAvatarSrc ? (
              <img
                src={selectedAvatarSrc}
                alt=""
                style={{ imageRendering: "pixelated" }}
                className="h-11 w-11 shrink-0 rounded-lg border border-onyx-border bg-onyx-canvas object-cover"
              />
            ) : (
              <span className="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-onyx-accent">
                <Shirt size={18} />
              </span>
            )}

            <div className="min-w-[180px] flex-1 space-y-1">
              <div className="flex items-center gap-2">
                <input
                  type="text"
                  value={customName}
                  onChange={(e) => setCustomName(e.target.value)}
                  aria-label="Nome para salvar skin"
                  placeholder="Nome da skin"
                  className="w-full max-w-xs rounded-md border border-onyx-border bg-onyx-canvas px-2.5 py-1 text-xs font-semibold text-onyx-ink focus:border-onyx-accent focus:outline-none"
                />
                <span className="font-mono-tech shrink-0 rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] capitalize text-onyx-secondary">
                  {selectedOnline.variant}
                </span>
                {selectedOnline.views ? (
                  <span className="font-mono-tech inline-flex shrink-0 items-center gap-1 text-[10px] text-onyx-muted">
                    <Eye size={10} />
                    {formatDownloads(selectedOnline.views)}
                  </span>
                ) : null}
              </div>

              <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-onyx-muted">
                {selectedOnline.subtitle ? (
                  <span className="font-mono-tech">{selectedOnline.subtitle}</span>
                ) : null}
                {(selectedOnline.tags ?? []).slice(0, 4).map((tag) => (
                  <span
                    key={tag}
                    className="rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary"
                  >
                    #{tag}
                  </span>
                ))}
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                disabled={Boolean(busyAction)}
                onClick={handleSaveToLibrary}
                className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-3 py-1.5 text-xs font-medium text-onyx-ink hover:border-onyx-border-strong disabled:opacity-50"
              >
                {busyAction === "save" ? (
                  <Loader2 size={12} className="spin-fast text-onyx-accent" />
                ) : (
                  <Download size={12} />
                )}
                Salvar na Biblioteca
              </button>
              <button
                type="button"
                disabled={Boolean(busyAction)}
                onClick={handleApplyToAccount}
                className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 py-1.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
              >
                {busyAction === "apply" ? (
                  <Loader2 size={12} className="spin-fast" />
                ) : (
                  <Check size={13} />
                )}
                Aplicar na Conta
              </button>
            </div>
          </div>

          <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2 border-t border-onyx-border/70 pt-2.5">
            <label className="flex cursor-pointer items-center gap-2 text-[11px] text-onyx-secondary">
              <input
                type="checkbox"
                checked={saveCopyOnApply}
                onChange={(e) => setSaveCopyOnApply(e.target.checked)}
                className="accent-onyx-accent"
              />
              <span>Salvar cópia na biblioteca ao aplicar</span>
            </label>

            {statusFeedback ? (
              <span className="inline-flex items-center gap-1 text-[11px] font-medium text-onyx-accent">
                <Check size={12} />
                {statusFeedback}
              </span>
            ) : null}
          </div>
        </div>
      ) : null}

      {/* MODE 1: MINESKIN CATALOG */}
      {mode === "catalog" ? (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative min-w-[200px] flex-1">
              <Search
                size={14}
                className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-onyx-muted"
              />
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Buscar skins no catálogo MineSkin..."
                className="w-full rounded-lg border border-onyx-border bg-onyx-surface py-1.5 pl-8 pr-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
              />
            </div>

            <div className="inline-flex items-center gap-1 rounded-lg border border-onyx-border bg-onyx-surface p-0.5">
              {(
                [
                  { id: "popular", label: "Populares" },
                  { id: "latest", label: "Recentes" },
                ] as const
              ).map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => setSort(opt.id)}
                  className={`cursor-pointer rounded-md px-2.5 py-1 text-[11px] font-medium ${
                    sort === opt.id
                      ? "bg-onyx-accent/15 text-onyx-accent"
                      : "text-onyx-secondary hover:text-onyx-ink"
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>

          {loadingList ? (
            <div className="flex h-44 items-center justify-center text-xs text-onyx-muted">
              <Loader2 size={15} className="spin-fast mr-2 text-onyx-accent" />
              Carregando catálogo MineSkin...
            </div>
          ) : skins.length === 0 ? (
            <div className="flex h-44 flex-col items-center justify-center rounded-xl border border-dashed border-onyx-border bg-onyx-surface/40 px-4 text-center text-xs text-onyx-muted">
              <Compass size={22} className="mb-2 text-onyx-muted/70" />
              Nenhuma skin encontrada para essa busca.
            </div>
          ) : (
            <>
              <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-3 xl:grid-cols-4">
                {skins.map((item) => {
                  const cached = detailCache[item.uuid];
                  const isSelected = selectedOnline?.key === `mineskin:${item.uuid}`;
                  const isLoadingItem = loadingUuid === item.uuid;
                  return (
                    <button
                      key={item.uuid}
                      type="button"
                      onClick={() => handleSelectCatalogSkin(item)}
                      className={`onyx-facet flex cursor-pointer items-center gap-2.5 rounded-xl border p-2.5 text-left transition-colors ${
                        isSelected
                          ? "border-onyx-accent bg-onyx-hover"
                          : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong hover:bg-onyx-hover/70"
                      }`}
                    >
                      <span className="flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary">
                        <SkinFaceThumb
                          textureUrl={item.textureUrl}
                          cachedAvatarBase64={cached?.preview.avatarBase64}
                          loading={isLoadingItem}
                        />
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-xs font-semibold text-onyx-ink">
                          {item.name?.trim() || item.shortId || "Sem nome"}
                        </div>
                        <div className="font-mono-tech mt-0.5 truncate text-[10px] text-onyx-muted">
                          {cached ? cached.variant : item.shortId ?? item.uuid.slice(0, 8)}
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>

              <div ref={sentinelRef} className="py-3 text-center text-[11px] text-onyx-muted">
                {loadingMore ? (
                  <span className="inline-flex items-center gap-1.5">
                    <Loader2 size={12} className="spin-fast text-onyx-accent" />
                    Carregando mais skins...
                  </span>
                ) : nextCursor ? (
                  <span>Role para carregar mais</span>
                ) : (
                  <span>Fim dos resultados ({skins.length})</span>
                )}
              </div>
            </>
          )}
        </div>
      ) : mode === "player" ? (
        /* MODE 2: MOJANG PLAYER LOOKUP */
        <form
          onSubmit={handleLookupPlayer}
          className="onyx-facet space-y-3 rounded-xl border border-onyx-border bg-onyx-surface p-4"
        >
          <div>
            <h3 className="text-xs font-semibold text-onyx-ink">
              Buscar skin de jogador oficial (Mojang)
            </h3>
            <p className="mt-0.5 text-[11px] text-onyx-muted">
              Informe o nickname ou UUID de qualquer conta Java oficial para testar a skin em 3D.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <input
              type="text"
              value={playerInput}
              onChange={(e) => setPlayerInput(e.target.value)}
              placeholder="Ex.: Notch, Jeb_ ou UUID..."
              className="min-w-[220px] flex-1 rounded-lg border border-onyx-border bg-onyx-canvas px-3 py-2 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
            />
            <button
              type="submit"
              disabled={!playerInput.trim() || lookingUpPlayer}
              className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
            >
              {lookingUpPlayer ? (
                <Loader2 size={13} className="spin-fast" />
              ) : (
                <Search size={13} />
              )}
              Buscar Jogador
            </button>
          </div>
        </form>
      ) : (
        /* MODE 3: DIRECT HTTPS URL */
        <form
          onSubmit={handlePreviewUrl}
          className="onyx-facet space-y-3 rounded-xl border border-onyx-border bg-onyx-surface p-4"
        >
          <div>
            <h3 className="text-xs font-semibold text-onyx-ink">
              Importar skin por URL HTTPS direta
            </h3>
            <p className="mt-0.5 text-[11px] text-onyx-muted">
              Aceita links HTTPS de PNG 64x64 ou 64x32 (ate 2 MB) com conversao automatica.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <input
              type="url"
              value={urlInput}
              onChange={(e) => setUrlInput(e.target.value)}
              placeholder="https://textures.minecraft.net/texture/..."
              className="font-mono-tech min-w-[220px] flex-1 rounded-lg border border-onyx-border bg-onyx-canvas px-3 py-2 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
            />
            <select
              value={urlVariant}
              onChange={(e) => setUrlVariant(e.target.value as SkinVariant)}
              aria-label="Modelo da skin"
              className="rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-2 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
            >
              <option value="classic" className="bg-onyx-dock">
                Classic
              </option>
              <option value="slim" className="bg-onyx-dock">
                Slim
              </option>
            </select>
            <button
              type="submit"
              disabled={!urlInput.trim() || loadingUrl}
              className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
            >
              {loadingUrl ? (
                <Loader2 size={13} className="spin-fast" />
              ) : (
                <Link2 size={13} />
              )}
              Carregar Previa
            </button>
          </div>
        </form>
      )}
    </div>
  );
}
