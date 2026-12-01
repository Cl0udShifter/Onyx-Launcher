import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle,
  ArrowRightLeft,
  Check,
  Layers,
  Loader2,
  Package,
  Search,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  InstalledMod_Serialize,
  ModVersionSummary_Serialize,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import {
  createTaskId,
  formatBytes,
  formatRelativeUtc,
  toImageDataUri,
} from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";
import { MarkdownBody } from "./MarkdownBody";

interface ModVersionSwitchModalProps {
  open: boolean;
  instanceId: string;
  instanceRunning: boolean;
  mod: InstalledMod_Serialize | null;
  onClose: () => void;
  onSwitched: (updated: InstalledMod_Serialize, depsCount: number) => void;
}

type ChannelFilter = "all" | "release" | "beta" | "alpha";

const CHANNEL_BADGE: Record<string, string> = {
  release: "border-onyx-accent/40 bg-onyx-accent/12 text-onyx-accent",
  beta: "border-status-warn/40 bg-status-warn/12 text-status-warn",
  alpha: "border-status-info/40 bg-status-info/12 text-status-info",
};

export function ModVersionSwitchModal({
  open,
  instanceId,
  instanceRunning,
  mod,
  onClose,
  onSwitched,
}: ModVersionSwitchModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [loading, setLoading] = useState(false);
  const [recognized, setRecognized] = useState(true);
  const [resolvedMod, setResolvedMod] = useState<InstalledMod_Serialize | null>(null);
  const [versions, setVersions] = useState<ModVersionSummary_Serialize[]>([]);
  const [selectedVersionId, setSelectedVersionId] = useState<string | null>(null);
  const [channelFilter, setChannelFilter] = useState<ChannelFilter>("all");
  const [query, setQuery] = useState("");
  const [switching, setSwitching] = useState(false);
  const [progress, setProgress] = useState<TaskProgressEvent_Serialize | null>(null);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [iconFailed, setIconFailed] = useState(false);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && mod) {
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open, mod]);

  useEffect(() => {
    if (!open || !mod) return;
    let active = true;
    setLoading(true);
    setError(null);
    setProgress(null);
    setChannelFilter("all");
    setQuery("");
    setIconFailed(false);
    setResolvedMod(mod);

    api
      .contentListInstalledModVersions(instanceId, mod.id)
      .then((res) => {
        if (!active) return;
        setRecognized(res.recognized);
        setResolvedMod(res.modItem);
        setVersions(res.versions);
        const currentMatch = res.versions.find(
          (v) =>
            v.versionId === res.modItem.versionId ||
            (Boolean(v.sha512) && v.sha512 === res.modItem.sha512),
        );
        const firstOther = res.versions.find((v) => v.versionId !== currentMatch?.versionId);
        setSelectedVersionId((firstOther ?? currentMatch ?? res.versions[0])?.versionId ?? null);
      })
      .catch((err) => {
        if (active) setError(normalizeCoreError(err));
      })
      .finally(() => {
        if (active) setLoading(false);
      });

    return () => {
      active = false;
    };
  }, [open, instanceId, mod]);

  const activeMod = resolvedMod ?? mod;

  const isInstalledVersion = (v: ModVersionSummary_Serialize): boolean => {
    if (!activeMod) return false;
    if (activeMod.versionId && v.versionId === activeMod.versionId) return true;
    if (activeMod.sha512 && v.sha512 && v.sha512.toLowerCase() === activeMod.sha512.toLowerCase()) {
      return true;
    }
    return false;
  };

  const filteredVersions = useMemo(() => {
    const q = query.trim().toLowerCase();
    return versions.filter((v) => {
      if (channelFilter !== "all" && v.releaseType !== channelFilter) return false;
      if (!q) return true;
      return (
        v.versionNumber.toLowerCase().includes(q) ||
        v.name.toLowerCase().includes(q) ||
        v.fileName.toLowerCase().includes(q)
      );
    });
  }, [versions, channelFilter, query]);

  const selectedVersion = useMemo(
    () =>
      versions.find((v) => v.versionId === selectedVersionId) ?? filteredVersions[0] ?? null,
    [versions, filteredVersions, selectedVersionId],
  );

  const requiredDepsCount = useMemo(
    () =>
      selectedVersion
        ? selectedVersion.dependencies.filter((d) => d.dependencyType === "required").length
        : 0,
    [selectedVersion],
  );

  async function handleSwitch() {
    if (!activeMod || !selectedVersion || switching || instanceRunning) return;
    setSwitching(true);
    setError(null);
    const taskId = createTaskId("modswitch");
    try {
      const res = await api.contentSwitchModVersion(
        instanceId,
        activeMod.id,
        selectedVersion.versionId,
        taskId,
        (ev) => setProgress(ev),
      );
      onSwitched(res.primary, res.dependencies.length);
      onClose();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setSwitching(false);
      setProgress(null);
    }
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    if (switching) return;
    const dialog = dialogRef.current;
    if (!dialog) return;
    const rect = dialog.getBoundingClientRect();
    const inside =
      e.clientX >= rect.left &&
      e.clientX <= rect.right &&
      e.clientY >= rect.top &&
      e.clientY <= rect.bottom;
    if (!inside) onClose();
  }

  if (!activeMod) return null;

  const iconSrc = !iconFailed ? toImageDataUri(activeMod.iconBase64) : null;
  const selectedIsCurrent = selectedVersion ? isInstalledVersion(selectedVersion) : false;
  const pct =
    progress && progress.total && progress.total > 0 && progress.current !== null
      ? Math.min(100, Math.max(8, Math.round((progress.current / progress.total) * 100)))
      : 25;

  return (
    <dialog
      ref={dialogRef}
      aria-label={`Alterar versao de ${activeMod.name}`}
      onClose={() => {
        if (!switching) onClose();
      }}
      onClick={handleBackdropClick}
      className="m-0 mx-auto mt-[7vh] w-[min(860px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet flex max-h-[85vh] flex-col overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock text-onyx-ink shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between gap-4 border-b border-onyx-border px-5 py-3.5">
          <div className="flex min-w-0 items-center gap-3">
            {iconSrc ? (
              <img
                src={iconSrc}
                alt={activeMod.name}
                onError={() => setIconFailed(true)}
                className="h-9 w-9 shrink-0 rounded-lg border border-onyx-border object-cover"
              />
            ) : (
              <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-accent">
                <Package size={16} />
              </div>
            )}
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="truncate text-sm font-semibold text-onyx-ink">
                  Alterar versao · {activeMod.name}
                </h2>
                {activeMod.version ? (
                  <span className="font-mono-tech rounded border border-onyx-border bg-onyx-surface px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                    atual: {activeMod.version}
                  </span>
                ) : null}
                {!activeMod.enabled ? (
                  <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-muted">
                    desativado
                  </span>
                ) : null}
              </div>
              <p className="font-mono-tech truncate text-[11px] text-onyx-muted">
                {activeMod.fileName}
              </p>
            </div>
          </div>

          <button
            type="button"
            disabled={switching}
            onClick={onClose}
            aria-label="Fechar modal"
            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface p-1.5 text-onyx-secondary hover:text-onyx-ink disabled:opacity-45"
          >
            <X size={15} />
          </button>
        </div>

        {error ? (
          <div className="px-5 pt-3">
            <ErrorBanner error={error} onDismiss={() => setError(null)} />
          </div>
        ) : null}

        {/* Body */}
        {loading ? (
          <div className="flex h-[380px] flex-col items-center justify-center gap-2.5 text-xs text-onyx-muted">
            <Loader2 size={18} className="spin-fast text-onyx-accent" />
            <span>Consultando versoes compativeis e changelogs no Modrinth...</span>
          </div>
        ) : !recognized ? (
          <div className="flex h-[340px] flex-col items-center justify-center gap-3 px-8 text-center">
            <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-onyx-border bg-onyx-surface text-onyx-accent">
              <AlertCircle size={22} />
            </div>
            <div className="max-w-md space-y-1">
              <p className="text-sm font-semibold text-onyx-ink">
                Mod manual nao encontrado no Modrinth
              </p>
              <p className="text-xs leading-relaxed text-onyx-secondary">
                O arquivo <span className="font-mono-tech text-onyx-ink">{activeMod.fileName}</span>{" "}
                foi inserido manualmente e seu hash SHA-512 nao corresponde a nenhum projeto
                publicado no Modrinth.
              </p>
            </div>
          </div>
        ) : versions.length === 0 ? (
          <div className="flex h-[340px] flex-col items-center justify-center gap-2 px-8 text-center">
            <Package size={22} className="text-onyx-muted" />
            <p className="text-sm font-semibold text-onyx-ink">
              Nenhuma versao compativel encontrada
            </p>
            <p className="text-xs text-onyx-muted">
              Nao ha builds publicados para a combinacao de Minecraft e loader desta instancia.
            </p>
          </div>
        ) : (
          <div className="grid h-[430px] min-h-0 grid-cols-1 divide-y divide-onyx-border md:grid-cols-[310px_1fr] md:divide-x md:divide-y-0">
            {/* Left Column: Version Picker */}
            <div className="flex min-h-0 flex-col bg-onyx-canvas/50">
              <div className="space-y-2 border-b border-onyx-border p-3">
                <div className="relative">
                  <Search
                    size={13}
                    className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-onyx-muted"
                  />
                  <input
                    type="text"
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                    placeholder="Filtrar versao..."
                    className="font-mono-tech h-8 w-full rounded-lg border border-onyx-border bg-onyx-surface pl-8 pr-2.5 text-xs text-onyx-ink placeholder:font-sans placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
                  />
                </div>
                <div className="grid grid-cols-4 gap-1 rounded-lg border border-onyx-border bg-onyx-surface p-0.5">
                  {(["all", "release", "beta", "alpha"] as ChannelFilter[]).map((ch) => (
                    <button
                      key={ch}
                      type="button"
                      onClick={() => setChannelFilter(ch)}
                      className={`anim-btn cursor-pointer rounded-md py-1 text-[10px] font-semibold capitalize ${
                        channelFilter === ch
                          ? "bg-onyx-accent/18 text-onyx-accent"
                          : "text-onyx-muted hover:text-onyx-ink"
                      }`}
                    >
                      {ch === "all" ? "Todas" : ch}
                    </button>
                  ))}
                </div>
              </div>

              <div className="min-h-0 flex-1 space-y-1.5 overflow-y-auto p-2.5">
                {filteredVersions.length === 0 ? (
                  <div className="py-10 text-center text-xs text-onyx-muted">
                    Nenhuma versao corresponde ao filtro.
                  </div>
                ) : (
                  filteredVersions.map((ver) => {
                    const selected = selectedVersion?.versionId === ver.versionId;
                    const installed = isInstalledVersion(ver);
                    const badgeClass =
                      CHANNEL_BADGE[ver.releaseType] ??
                      "border-onyx-border bg-onyx-surface text-onyx-secondary";
                    return (
                      <button
                        key={ver.versionId}
                        type="button"
                        onClick={() => setSelectedVersionId(ver.versionId)}
                        className={`anim-btn flex w-full cursor-pointer flex-col gap-1 rounded-xl border px-3 py-2 text-left ${
                          selected
                            ? "onyx-facet border-onyx-accent/55 bg-onyx-hover"
                            : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
                        }`}
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="font-mono-tech truncate text-xs font-semibold text-onyx-ink">
                            {ver.versionNumber}
                          </span>
                          <div className="flex shrink-0 items-center gap-1">
                            {installed ? (
                              <span className="font-mono-tech rounded border border-onyx-accent/45 bg-onyx-accent/15 px-1.5 py-0.5 text-[9px] font-bold uppercase text-onyx-accent">
                                Atual
                              </span>
                            ) : null}
                            <span
                              className={`font-mono-tech rounded border px-1.5 py-0.5 text-[9px] uppercase ${badgeClass}`}
                            >
                              {ver.releaseType}
                            </span>
                          </div>
                        </div>
                        <div className="font-mono-tech flex items-center justify-between text-[10px] text-onyx-muted">
                          <span>{formatRelativeUtc(ver.datePublishedUtc)}</span>
                          <span>{formatBytes(ver.fileSize)}</span>
                        </div>
                      </button>
                    );
                  })
                )}
              </div>
            </div>

            {/* Right Column: Changelog & Details */}
            <div className="flex min-h-0 flex-col bg-onyx-canvas/20">
              {selectedVersion ? (
                <>
                  <div className="flex flex-wrap items-center justify-between gap-2 border-b border-onyx-border bg-onyx-surface/60 px-5 py-3">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="truncate text-xs font-semibold text-onyx-ink">
                          {selectedVersion.name || selectedVersion.versionNumber}
                        </span>
                        <span className="font-mono-tech text-[11px] text-onyx-muted">
                          ({selectedVersion.versionNumber})
                        </span>
                      </div>
                      <div className="font-mono-tech mt-0.5 flex flex-wrap items-center gap-2.5 text-[11px] text-onyx-muted">
                        <span className="truncate">{selectedVersion.fileName}</span>
                        <span>·</span>
                        <span className="inline-flex items-center gap-1">
                          <Layers size={11} />
                          {requiredDepsCount} dep obrigatoria(s)
                        </span>
                      </div>
                    </div>
                  </div>

                  <div className="min-h-0 flex-1 overflow-y-auto p-5">
                    {selectedVersion.changelog && selectedVersion.changelog.trim() ? (
                      <MarkdownBody markdown={selectedVersion.changelog} />
                    ) : (
                      <div className="flex h-full items-center justify-center text-xs text-onyx-muted">
                        Nenhum changelog informado para esta versao no Modrinth.
                      </div>
                    )}
                  </div>
                </>
              ) : (
                <div className="flex h-full items-center justify-center text-xs text-onyx-muted">
                  Selecione uma versao a esquerda para inspecionar o changelog.
                </div>
              )}
            </div>
          </div>
        )}

        {/* Footer */}
        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-onyx-border bg-onyx-canvas px-5 py-3">
          <div className="min-w-0 flex-1">
            {switching ? (
              <div className="space-y-1">
                <div className="flex items-center gap-2 text-xs text-onyx-secondary">
                  <Loader2 size={13} className="spin-fast text-onyx-accent" />
                  <span className="truncate">
                    {progress?.message ?? "Baixando e validando SHA-512..."}
                  </span>
                </div>
                <div className="h-1 w-56 overflow-hidden rounded-full bg-onyx-surface">
                  <div
                    className="h-full bg-onyx-accent transition-transform duration-200"
                    style={{ width: "100%", transform: `translateX(${pct - 100}%)` }}
                  />
                </div>
              </div>
            ) : instanceRunning ? (
              <span className="text-xs text-status-warn">
                Feche a instancia em execucao para alterar a versao deste mod.
              </span>
            ) : !activeMod.enabled ? (
              <span className="text-xs text-onyx-muted">
                Este mod esta desativado e continuara como <span className="font-mono-tech">.disabled</span> apos a troca.
              </span>
            ) : (
              <span className="text-xs text-onyx-muted">
                Dependencias obrigatorias faltantes serao baixadas automaticamente.
              </span>
            )}
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={switching}
              onClick={onClose}
              className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:text-onyx-ink disabled:opacity-45"
            >
              Fechar
            </button>
            {recognized && selectedVersion ? (
              <button
                type="button"
                disabled={switching || selectedIsCurrent || instanceRunning}
                onClick={handleSwitch}
                className={`anim-btn inline-flex h-8 items-center gap-1.5 rounded-lg px-3.5 text-xs font-semibold ${
                  selectedIsCurrent || instanceRunning
                    ? "cursor-not-allowed border border-onyx-border bg-onyx-surface text-onyx-muted"
                    : "cursor-pointer bg-onyx-accent text-onyx-on-accent hover:bg-onyx-accent-hover"
                }`}
              >
                {selectedIsCurrent ? (
                  <>
                    <Check size={13} className="text-onyx-accent" />
                    <span>Versao Atual</span>
                  </>
                ) : (
                  <>
                    <ArrowRightLeft size={13} />
                    <span>Aplicar versao</span>
                  </>
                )}
              </button>
            ) : null}
          </div>
        </div>
      </div>
    </dialog>
  );
}
