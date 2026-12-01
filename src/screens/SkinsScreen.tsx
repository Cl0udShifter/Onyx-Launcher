import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  Compass,
  Edit3,
  Footprints,
  Layers,
  Loader2,
  Pause,
  Play,
  Plus,
  RotateCcw,
  Shield,
  Shirt,
  Trash2,
  UserRound,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  Account_Serialize,
  AccountProfileVisuals_Serialize,
  LocalSkinEntry,
  SkinVariant,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { toImageDataUri } from "../lib/format";
import { AddSkinModal } from "../components/AddSkinModal";
import { ErrorBanner } from "../components/ErrorBanner";
import {
  OnlineSkinsExplorer,
  type OnlinePreviewSelection,
} from "../components/OnlineSkinsExplorer";
import { SkinViewer3D, type SkinAnimationMode } from "../components/SkinViewer3D";

interface SkinsScreenProps {
  accounts: Account_Serialize[];
  onRefreshAccounts: () => void | Promise<void>;
  onOpenAccountsSettings: () => void;
  onNotify: (
    title: string,
    message?: string,
    options?: {
      onUndo?: () => void | Promise<void>;
      onCommit?: () => void | Promise<void>;
    },
  ) => void;
}

export function SkinsScreen({
  accounts,
  onRefreshAccounts,
  onOpenAccountsSettings,
  onNotify,
}: SkinsScreenProps) {
  const activeAccount = useMemo(
    () => accounts.find((a) => a.active) ?? accounts[0] ?? null,
    [accounts],
  );
  const [selectedAccountId, setSelectedAccountId] = useState<string | null>(
    activeAccount?.id ?? null,
  );

  useEffect(() => {
    if (!selectedAccountId || !accounts.some((a) => a.id === selectedAccountId)) {
      setSelectedAccountId(activeAccount?.id ?? null);
    }
  }, [accounts, activeAccount?.id, selectedAccountId]);

  const currentAccount = useMemo(
    () => accounts.find((a) => a.id === selectedAccountId) ?? activeAccount,
    [accounts, selectedAccountId, activeAccount],
  );

  const [visuals, setVisuals] = useState<AccountProfileVisuals_Serialize | null>(null);
  const [library, setLibrary] = useState<LocalSkinEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  // 3D Stage controls
  const [animation, setAnimation] = useState<SkinAnimationMode>("idle");
  const [showOuterLayer, setShowOuterLayer] = useState(true);
  const [resetSignal, setResetSignal] = useState(0);

  // Optional 3D preview override when clicking a library skin card
  const [previewOverride, setPreviewOverride] = useState<{
    skinId: string;
    name: string;
    textureBase64: string;
    variant: SkinVariant;
  } | null>(null);

  // Right panel view ("library" | "online") & online preview selection
  const [panelView, setPanelView] = useState<"library" | "online">("library");
  const [onlineSelection, setOnlineSelection] = useState<OnlinePreviewSelection | null>(null);
  const rightScrollRef = useRef<HTMLDivElement>(null);

  // Add modal & inline edit state
  const [addModalOpen, setAddModalOpen] = useState(false);
  const [editingSkinId, setEditingSkinId] = useState<string | null>(null);
  const [editName, setEditName] = useState("");
  const [editVariant, setEditVariant] = useState<SkinVariant>("classic");

  const loadData = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      // Fetch account visuals first so the core auto-syncs the current skin into the local library
      const vis = currentAccount ? await api.accountGetVisuals(currentAccount.id) : null;
      const lib = await api.skinLibraryList();
      setVisuals(vis);
      setLibrary(lib);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoading(false);
    }
  }, [currentAccount?.id]);

  useEffect(() => {
    setPreviewOverride(null);
    loadData();
  }, [loadData]);

  async function handlePreviewLibrarySkin(entry: LocalSkinEntry) {
    try {
      const preview = await api.skinPreviewFile(entry.filePath, entry.variant);
      setPreviewOverride({
        skinId: entry.id,
        name: entry.name,
        textureBase64: preview.textureBase64,
        variant: entry.variant,
      });
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  async function handleApplySkin(entry: LocalSkinEntry) {
    if (!currentAccount || busyAction) return;
    setBusyAction(`apply:${entry.id}`);
    setError(null);
    try {
      if (currentAccount.kind === "msa") {
        await api.accountUploadSkin(currentAccount.id, entry.filePath, entry.variant);
      } else {
        await api.accountSetOfflineSkin(currentAccount.id, entry.filePath, entry.variant);
      }
      setPreviewOverride(null);
      await Promise.all([loadData(), onRefreshAccounts()]);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyAction(null);
    }
  }

  async function handleResetSkin() {
    if (!currentAccount || busyAction) return;
    setBusyAction("reset-skin");
    setError(null);
    try {
      if (currentAccount.kind === "msa") {
        await api.accountResetSkin(currentAccount.id);
      } else {
        await api.accountSetOfflineSkin(currentAccount.id, null, "classic");
      }
      setPreviewOverride(null);
      await Promise.all([loadData(), onRefreshAccounts()]);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyAction(null);
    }
  }

  async function handleSelectCape(capeId: string | null) {
    if (!currentAccount || currentAccount.kind !== "msa" || busyAction) return;
    setBusyAction(`cape:${capeId ?? "none"}`);
    setError(null);
    try {
      await api.accountSetCape(currentAccount.id, capeId);
      await Promise.all([loadData(), onRefreshAccounts()]);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyAction(null);
    }
  }

  async function handleChangeBodyVariant(nextVariant: SkinVariant) {
    if (!currentAccount || busyAction || stageVariant === nextVariant) return;
    setError(null);

    // 1. Previewing an online skin -> update preview model in 3D before saving/applying
    if (panelView === "online" && onlineSelection) {
      setOnlineSelection({ ...onlineSelection, variant: nextVariant });
      return;
    }

    // 2. Previewing a library skin -> persist new variant directly on that library skin
    if (previewOverride) {
      setBusyAction("variant");
      try {
        const updated = await api.skinLibraryUpdate(previewOverride.skinId, null, nextVariant);
        setLibrary((prev) => prev.map((s) => (s.id === updated.id ? updated : s)));
        setPreviewOverride({ ...previewOverride, variant: nextVariant });
      } catch (err) {
        setError(normalizeCoreError(err));
      } finally {
        setBusyAction(null);
      }
      return;
    }

    // 3. Active equipped skin on account -> update account + sync matching library skin by SHA-256
    setBusyAction("variant");
    try {
      await api.accountSetSkinVariant(currentAccount.id, nextVariant);
      await Promise.all([loadData(), onRefreshAccounts()]);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyAction(null);
    }
  }

  function startEditSkin(entry: LocalSkinEntry) {
    setEditingSkinId(entry.id);
    setEditName(entry.name);
    setEditVariant(entry.variant);
  }

  async function handleSaveEdit(skinId: string) {
    if (!editName.trim() || busyAction) return;
    setBusyAction(`edit:${skinId}`);
    setError(null);
    try {
      const updated = await api.skinLibraryUpdate(skinId, editName.trim(), editVariant);
      setLibrary((prev) => prev.map((s) => (s.id === skinId ? updated : s)));
      setEditingSkinId(null);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyAction(null);
    }
  }

  function handleRemoveSkin(entry: LocalSkinEntry) {
    setLibrary((prev) => prev.filter((s) => s.id !== entry.id));
    if (previewOverride?.skinId === entry.id) {
      setPreviewOverride(null);
    }
    onNotify("Skin removida da biblioteca", entry.name, {
      onUndo: () => {
        setLibrary((prev) =>
          prev.some((s) => s.id === entry.id) ? prev : [entry, ...prev],
        );
      },
      onCommit: async () => {
        try {
          await api.skinLibraryRemove(entry.id);
        } catch (err) {
          setError(normalizeCoreError(err));
          await loadData();
        }
      },
    });
  }

  const activeCapeVisual = useMemo(
    () => visuals?.capes.find((c) => c.active) ?? null,
    [visuals?.capes],
  );

  const activePreviewName =
    panelView === "online" && onlineSelection
      ? onlineSelection.name
      : previewOverride?.name ?? null;

  const stageTextureBase64 =
    (panelView === "online" && onlineSelection
      ? onlineSelection.preview.textureBase64
      : previewOverride?.textureBase64) ??
    visuals?.skinPreview?.textureBase64 ??
    null;
  const stageVariant: SkinVariant =
    (panelView === "online" && onlineSelection
      ? onlineSelection.variant
      : previewOverride?.variant) ??
    visuals?.skinPreview?.variant ??
    currentAccount?.skinVariant ??
    "classic";

  if (!currentAccount) {
    return (
      <div className="flex h-full items-center justify-center p-6">
        <div className="mx-auto flex max-w-md flex-col items-center justify-center rounded-2xl border border-onyx-border bg-onyx-surface px-6 py-12 text-center">
          <span className="mb-3 flex h-12 w-12 items-center justify-center rounded-xl border border-onyx-border-strong bg-onyx-raised text-onyx-accent">
            <UserRound size={22} />
          </span>
          <h2 className="text-sm font-semibold text-onyx-ink">Nenhuma conta conectada</h2>
          <p className="mt-1 text-xs text-onyx-secondary">
            Adicione uma conta Microsoft (MSA) ou Offline para gerenciar skins e capes.
          </p>
          <button
            type="button"
            onClick={onOpenAccountsSettings}
            className="anim-btn mt-4 cursor-pointer rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
          >
            Gerenciar Contas
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-5 p-6 lg:h-[calc(100vh-52px)] lg:flex-row">
      {/* LEFT COLUMN: 3D CHARACTER STAGE */}
      <aside className="onyx-facet flex shrink-0 flex-col overflow-hidden rounded-2xl border border-onyx-border bg-onyx-surface lg:w-[340px] xl:w-[380px]">
        {/* Account Header */}
        <div className="flex items-center justify-between gap-2 border-b border-onyx-border px-4 py-3">
          <div className="min-w-0 flex-1">
            {accounts.length > 1 ? (
              <select
                value={currentAccount.id}
                onChange={(e) => setSelectedAccountId(e.target.value)}
                aria-label="Conta selecionada"
                className="w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1 text-xs font-semibold text-onyx-ink focus:border-onyx-accent focus:outline-none"
              >
                {accounts.map((acc) => (
                  <option key={acc.id} value={acc.id} className="bg-onyx-dock">
                    {acc.username} ({acc.kind === "msa" ? "MSA" : "Offline"})
                  </option>
                ))}
              </select>
            ) : (
              <div className="flex items-center gap-2">
                <span className="truncate text-xs font-semibold text-onyx-ink">
                  {currentAccount.username}
                </span>
                <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] uppercase text-onyx-secondary">
                  {currentAccount.kind}
                </span>
              </div>
            )}
          </div>
          <div
            role="group"
            aria-label="Tipo de corpo da skin"
            className="inline-flex shrink-0 items-center gap-0.5 rounded-lg border border-onyx-border bg-onyx-canvas p-0.5"
          >
            {(
              [
                { id: "classic", label: "Classic" },
                { id: "slim", label: "Slim" },
              ] as const
            ).map((opt) => {
              const active = stageVariant === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  disabled={Boolean(busyAction)}
                  onClick={() => handleChangeBodyVariant(opt.id)}
                  className={`font-mono-tech cursor-pointer rounded-md px-2 py-0.5 text-[10px] font-medium transition-colors disabled:opacity-50 ${
                    active
                      ? "bg-onyx-accent/18 text-onyx-accent"
                      : "text-onyx-muted hover:text-onyx-ink"
                  }`}
                >
                  {busyAction === "variant" && !active ? (
                    <Loader2 size={10} className="spin-fast inline" />
                  ) : (
                    opt.label
                  )}
                </button>
              );
            })}
          </div>
        </div>

        {/* 3D Canvas Stage */}
        <div className="relative flex-1 bg-onyx-canvas/75">
          {activePreviewName ? (
            <div className="absolute left-3 right-3 top-3 z-10 flex items-center justify-between gap-2 rounded-lg border border-onyx-accent/45 bg-onyx-dock/90 px-2.5 py-1.5 text-[11px]">
              <span className="truncate text-onyx-ink">
                Previa: <strong className="text-onyx-accent">{activePreviewName}</strong>
              </span>
              <button
                type="button"
                onClick={() => {
                  setPreviewOverride(null);
                  setOnlineSelection(null);
                }}
                className="cursor-pointer text-onyx-secondary hover:text-onyx-ink"
              >
                Voltar
              </button>
            </div>
          ) : null}

          {loading && !visuals ? (
            <div className="flex h-full min-h-[340px] items-center justify-center text-xs text-onyx-muted">
              <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
              Carregando personagem 3D...
            </div>
          ) : (
            <SkinViewer3D
              skinTextureBase64={stageTextureBase64}
              capeTextureBase64={activeCapeVisual?.textureBase64 ?? null}
              variant={stageVariant}
              animation={animation}
              showOuterLayer={showOuterLayer}
              resetSignal={resetSignal}
            />
          )}
        </div>

        {/* 3D Controls & Reset Action */}
        <div className="space-y-2.5 border-t border-onyx-border bg-onyx-dock/70 p-3.5">
          <div className="flex items-center justify-between gap-1.5">
            <div className="flex items-center gap-1">
              {(
                [
                  { id: "idle", label: "Idle", icon: Play },
                  { id: "walk", label: "Andar", icon: Footprints },
                  { id: "none", label: "Pausa", icon: Pause },
                ] as const
              ).map((mode) => {
                const Icon = mode.icon;
                const active = animation === mode.id;
                return (
                  <button
                    key={mode.id}
                    type="button"
                    onClick={() => setAnimation(mode.id)}
                    className={`anim-btn inline-flex cursor-pointer items-center gap-1 rounded-md border px-2 py-1 text-[11px] font-medium ${
                      active
                        ? "border-onyx-accent/50 bg-onyx-accent/14 text-onyx-accent"
                        : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:text-onyx-ink"
                    }`}
                  >
                    <Icon size={11} />
                    {mode.label}
                  </button>
                );
              })}
            </div>

            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => setShowOuterLayer((v) => !v)}
                title="Alternar camada 3D externa"
                className={`anim-btn inline-flex cursor-pointer items-center gap-1 rounded-md border px-2 py-1 text-[11px] font-medium ${
                  showOuterLayer
                    ? "border-onyx-border-strong bg-onyx-raised text-onyx-ink"
                    : "border-onyx-border bg-onyx-surface text-onyx-muted"
                }`}
              >
                <Layers size={11} />
                3D
              </button>
              <button
                type="button"
                onClick={() => setResetSignal((n) => n + 1)}
                title="Resetar camera"
                aria-label="Resetar camera"
                className="anim-btn cursor-pointer rounded-md border border-onyx-border bg-onyx-surface p-1.5 text-onyx-secondary hover:text-onyx-ink"
              >
                <RotateCcw size={12} />
              </button>
            </div>
          </div>

          <button
            type="button"
            disabled={Boolean(busyAction)}
            onClick={handleResetSkin}
            className="anim-btn flex w-full cursor-pointer items-center justify-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface py-1.5 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-50"
          >
            {busyAction === "reset-skin" ? (
              <Loader2 size={12} className="spin-fast text-onyx-accent" />
            ) : (
              <RotateCcw size={12} />
            )}
            {currentAccount.kind === "msa" ? "Resetar para Skin Padrao" : "Limpar Skin Local"}
          </button>
        </div>
      </aside>

      {/* RIGHT COLUMN: SKINS LIBRARY + CAPES OR ONLINE EXPLORER */}
      <div
        ref={rightScrollRef}
        className="min-w-0 flex-1 space-y-5 overflow-y-auto pt-0.5 pr-1"
      >
        {/* Top View Switcher */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-onyx-border pb-3">
          <div className="inline-flex items-center gap-1 rounded-xl border border-onyx-border bg-onyx-surface p-1">
            <button
              type="button"
              onClick={() => setPanelView("library")}
              className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium ${
                panelView === "library"
                  ? "bg-onyx-accent/15 text-onyx-accent"
                  : "text-onyx-secondary hover:text-onyx-ink"
              }`}
            >
              <Shirt size={13} />
              Minha Biblioteca
            </button>
            <button
              type="button"
              onClick={() => setPanelView("online")}
              className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium ${
                panelView === "online"
                  ? "bg-onyx-accent/15 text-onyx-accent"
                  : "text-onyx-secondary hover:text-onyx-ink"
              }`}
            >
              <Compass size={13} />
              Explorar Online
            </button>
          </div>

          {panelView === "library" ? (
            <button
              type="button"
              onClick={() => setAddModalOpen(true)}
              className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 py-1.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
            >
              <Plus size={14} />
              Adicionar Skin
            </button>
          ) : null}
        </div>

        {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

        {currentAccount.kind === "offline" ? (
          <div className="flex items-center justify-between gap-3 rounded-xl border border-onyx-border bg-onyx-surface/70 px-4 py-2.5 text-xs text-onyx-secondary">
            <span>
              Conta Offline: skins aplicadas ficam visiveis localmente no launcher. Upload na Mojang e Capes exigem conta Microsoft (MSA).
            </span>
            <button
              type="button"
              onClick={onOpenAccountsSettings}
              className="shrink-0 cursor-pointer font-medium text-onyx-accent hover:underline"
            >
              Conectar MSA
            </button>
          </div>
        ) : null}

        {panelView === "online" ? (
          <OnlineSkinsExplorer
            account={currentAccount}
            scrollRootRef={rightScrollRef}
            selectedOnline={onlineSelection}
            onSelectOnline={setOnlineSelection}
            onSavedToLibrary={loadData}
            onAppliedToAccount={async () => {
              await Promise.all([loadData(), onRefreshAccounts()]);
            }}
          />
        ) : (
          <>
            {/* SECTION 1: SKINS LIBRARY */}
            <section className="space-y-3">
              <div className="flex items-center gap-2">
                <Shirt size={15} className="text-onyx-accent" />
                <h2 className="text-sm font-semibold text-onyx-ink">Biblioteca de Skins</h2>
                <span className="font-mono-tech text-xs text-onyx-muted">{library.length}</span>
              </div>

          {library.length === 0 ? (
            <div className="flex flex-col items-center justify-center rounded-xl border border-dashed border-onyx-border-strong bg-onyx-surface/40 px-6 py-10 text-center">
              <Shirt size={24} className="mb-2 text-onyx-muted" />
              <p className="text-xs font-semibold text-onyx-ink">Nenhuma skin salva ainda</p>
              <p className="mt-1 text-xs text-onyx-muted">
                Adicione arquivos PNG 64x64 ou 64x32 para trocar de skin em 1 clique.
              </p>
            </div>
          ) : (
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-3">
              {library.map((entry) => {
                const avatarSrc = toImageDataUri(entry.avatarBase64);
                const isPreviewing = previewOverride?.skinId === entry.id;
                const isApplying = busyAction === `apply:${entry.id}`;
                const isEditing = editingSkinId === entry.id;

                return (
                  <div
                    key={entry.id}
                    className={`onyx-facet flex flex-col justify-between rounded-xl border p-3.5 transition-colors ${
                      isPreviewing
                        ? "border-onyx-accent/55 bg-onyx-hover"
                        : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
                    }`}
                  >
                    {isEditing ? (
                      <div className="space-y-2.5">
                        <input
                          type="text"
                          value={editName}
                          onChange={(e) => setEditName(e.target.value)}
                          aria-label="Nome da skin"
                          className="w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
                        />
                        <div className="flex items-center gap-1.5">
                          {(["classic", "slim"] as const).map((v) => (
                            <button
                              key={v}
                              type="button"
                              onClick={() => setEditVariant(v)}
                              className={`flex-1 cursor-pointer rounded-md border py-1 text-[11px] font-medium capitalize ${
                                editVariant === v
                                  ? "border-onyx-accent/50 bg-onyx-accent/14 text-onyx-accent"
                                  : "border-onyx-border bg-onyx-canvas text-onyx-muted"
                              }`}
                            >
                              {v}
                            </button>
                          ))}
                        </div>
                        <div className="flex items-center justify-end gap-1.5">
                          <button
                            type="button"
                            onClick={() => setEditingSkinId(null)}
                            className="cursor-pointer rounded-md border border-onyx-border px-2 py-1 text-[11px] text-onyx-secondary hover:text-onyx-ink"
                          >
                            <X size={12} />
                          </button>
                          <button
                            type="button"
                            disabled={!editName.trim() || Boolean(busyAction)}
                            onClick={() => handleSaveEdit(entry.id)}
                            className="inline-flex cursor-pointer items-center gap-1 rounded-md bg-onyx-accent px-2.5 py-1 text-[11px] font-semibold text-onyx-on-accent"
                          >
                            <Check size={12} />
                            Salvar
                          </button>
                        </div>
                      </div>
                    ) : (
                      <>
                        <button
                          type="button"
                          onClick={() => handlePreviewLibrarySkin(entry)}
                          className="flex cursor-pointer items-center gap-3 text-left"
                        >
                          {avatarSrc ? (
                            <img
                              src={avatarSrc}
                              alt=""
                              style={{ imageRendering: "pixelated" }}
                              className="h-11 w-11 shrink-0 rounded-lg border border-onyx-border bg-onyx-canvas object-cover"
                            />
                          ) : (
                            <span className="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-onyx-muted">
                              <Shirt size={18} />
                            </span>
                          )}
                          <div className="min-w-0 flex-1">
                            <div className="truncate text-xs font-semibold text-onyx-ink">
                              {entry.name}
                            </div>
                            <div className="mt-1 flex items-center gap-1.5">
                              <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] capitalize text-onyx-secondary">
                                {entry.variant}
                              </span>
                              {entry.convertedFromLegacy ? (
                                <span className="font-mono-tech text-[10px] text-onyx-muted">
                                  64x32
                                </span>
                              ) : null}
                            </div>
                          </div>
                        </button>

                        <div className="mt-3 flex items-center justify-between gap-2 border-t border-onyx-border/70 pt-2.5">
                          <button
                            type="button"
                            disabled={Boolean(busyAction)}
                            onClick={() => handleApplySkin(entry)}
                            className="anim-btn inline-flex flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-lg border border-onyx-accent/45 bg-onyx-accent/14 py-1.5 text-xs font-semibold text-onyx-accent hover:bg-onyx-accent hover:text-onyx-on-accent disabled:opacity-50"
                          >
                            {isApplying ? (
                              <Loader2 size={12} className="spin-fast" />
                            ) : (
                              <Check size={12} />
                            )}
                            Aplicar
                          </button>
                          <button
                            type="button"
                            onClick={() => startEditSkin(entry)}
                            aria-label={`Editar ${entry.name}`}
                            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-canvas p-1.5 text-onyx-secondary hover:text-onyx-ink"
                          >
                            <Edit3 size={12} />
                          </button>
                          <button
                            type="button"
                            onClick={() => handleRemoveSkin(entry)}
                            aria-label={`Remover ${entry.name}`}
                            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-canvas p-1.5 text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger"
                          >
                            <Trash2 size={12} />
                          </button>
                        </div>
                      </>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </section>

        {/* SECTION 2: CAPES */}
        <section className="space-y-3 pb-4">
          <div className="flex items-center gap-2">
            <Shield size={15} className="text-onyx-accent" />
            <h2 className="text-sm font-semibold text-onyx-ink">Capes</h2>
            {currentAccount.kind === "msa" ? (
              <span className="font-mono-tech text-xs text-onyx-muted">
                {visuals?.capes.length ?? 0}
              </span>
            ) : null}
          </div>

          {currentAccount.kind !== "msa" ? (
            <div className="rounded-xl border border-onyx-border bg-onyx-surface/50 px-4 py-5 text-xs text-onyx-muted">
              Capes sao vinculadas ao perfil Microsoft/Mojang e ficam disponiveis ao selecionar uma conta MSA.
            </div>
          ) : (
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 xl:grid-cols-4">
              {/* None / Remove Cape Card */}
              <button
                type="button"
                disabled={Boolean(busyAction)}
                onClick={() => handleSelectCape(null)}
                className={`onyx-facet anim-btn flex cursor-pointer flex-col items-center justify-between rounded-xl border p-3 text-center disabled:opacity-50 ${
                  !activeCapeVisual
                    ? "border-onyx-accent bg-onyx-accent/12 text-onyx-ink"
                    : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
                }`}
              >
                <span className="my-2 flex h-16 w-12 items-center justify-center rounded-lg border border-dashed border-onyx-border-strong bg-onyx-canvas/70 text-onyx-muted">
                  {busyAction === "cape:none" ? (
                    <Loader2 size={15} className="spin-fast text-onyx-accent" />
                  ) : (
                    <X size={16} />
                  )}
                </span>
                <span className="text-xs font-medium">Sem cape</span>
              </button>

              {(visuals?.capes ?? []).map((cape) => {
                const previewSrc = toImageDataUri(cape.previewBase64 ?? cape.textureBase64);
                const isBusyCape = busyAction === `cape:${cape.id}`;
                return (
                  <button
                    key={cape.id}
                    type="button"
                    disabled={Boolean(busyAction)}
                    onClick={() => handleSelectCape(cape.id)}
                    className={`onyx-facet anim-btn flex cursor-pointer flex-col items-center justify-between rounded-xl border p-3 text-center disabled:opacity-50 ${
                      cape.active
                        ? "border-onyx-accent bg-onyx-accent/12 text-onyx-ink"
                        : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
                    }`}
                  >
                    <div className="relative my-2 flex h-16 w-12 items-center justify-center overflow-hidden rounded-lg border border-onyx-border bg-onyx-canvas">
                      {isBusyCape ? (
                        <Loader2 size={15} className="spin-fast text-onyx-accent" />
                      ) : previewSrc ? (
                        <img
                          src={previewSrc}
                          alt={cape.alias}
                          style={{ imageRendering: "pixelated" }}
                          className="h-full w-full object-cover"
                        />
                      ) : (
                        <Shield size={16} className="text-onyx-muted" />
                      )}
                      {cape.active ? (
                        <span className="absolute right-1 top-1 flex h-4 w-4 items-center justify-center rounded-full bg-onyx-accent text-onyx-on-accent">
                          <Check size={10} strokeWidth={2.5} />
                        </span>
                      ) : null}
                    </div>
                    <span className="w-full truncate text-xs font-medium">{cape.alias}</span>
                  </button>
                );
              })}
            </div>
          )}
        </section>
          </>
        )}
      </div>

      <AddSkinModal
        open={addModalOpen}
        account={currentAccount}
        onClose={() => setAddModalOpen(false)}
        onAdded={async (_entry, applied) => {
          await loadData();
          if (applied) await onRefreshAccounts();
        }}
      />
    </div>
  );
}
