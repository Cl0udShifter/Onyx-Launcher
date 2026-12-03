import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle,
  ArrowRight,
  ArrowUpCircle,
  Check,
  CheckCircle2,
  Download,
  Layers,
  Loader2,
  RefreshCw,
  X,
} from "lucide-react";
import type {
  ModUpdateApplyInput,
  ModUpdateCheckResponse_Serialize,
  ModUpdateItem_Serialize,
  ReleaseChannel,
} from "../lib/bindings";
import type { ParsedCoreError } from "../lib/errors";
import { formatBytes, formatRelativeUtc } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";
import { MarkdownBody } from "./MarkdownBody";

interface ModUpdatesModalProps {
  open: boolean;
  checking: boolean;
  applying: boolean;
  instanceRunning: boolean;
  channel: ReleaseChannel;
  scopeCount: number | null;
  result: ModUpdateCheckResponse_Serialize | null;
  error: ParsedCoreError | null;
  onDismissError: () => void;
  onChangeChannelAndRecheck: (channel: ReleaseChannel) => void;
  onApplyUpdates: (updates: ModUpdateApplyInput[]) => void;
  onClose: () => void;
}

type FilterTab = "updates" | "upToDate" | "unrecognized";

const CHANNEL_BADGE: Record<string, string> = {
  release: "border-onyx-accent/40 bg-onyx-accent/12 text-onyx-accent",
  beta: "border-status-warn/40 bg-status-warn/12 text-status-warn",
  alpha: "border-status-info/40 bg-status-info/12 text-status-info",
};

export function ModUpdatesModal({
  open,
  checking,
  applying,
  instanceRunning,
  channel,
  scopeCount,
  result,
  error,
  onDismissError,
  onChangeChannelAndRecheck,
  onApplyUpdates,
  onClose,
}: ModUpdatesModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [tab, setTab] = useState<FilterTab>("updates");
  const [checkedIds, setCheckedIds] = useState<Set<string>>(() => new Set());
  const [focusedId, setFocusedId] = useState<string | null>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open]);

  const updateItems = useMemo(
    () => (result ? result.items.filter((i) => i.status === "updateAvailable") : []),
    [result],
  );
  const upToDateItems = useMemo(
    () => (result ? result.items.filter((i) => i.status === "upToDate") : []),
    [result],
  );
  const unrecognizedItems = useMemo(
    () => (result ? result.items.filter((i) => i.status === "unrecognized") : []),
    [result],
  );

  // Initialize checked set & active tab whenever a new check result arrives
  useEffect(() => {
    if (!result) return;
    const avail = result.items.filter((i) => i.status === "updateAvailable");
    setCheckedIds(new Set(avail.map((i) => i.contentId)));
    setFocusedId(avail[0]?.contentId ?? null);
    if (avail.length > 0) {
      setTab("updates");
    } else if (result.unrecognizedCount > 0 && result.checkedCount === result.unrecognizedCount) {
      setTab("unrecognized");
    } else {
      setTab("updates");
    }
  }, [result]);

  const focusedUpdate: ModUpdateItem_Serialize | null = useMemo(
    () =>
      updateItems.find((i) => i.contentId === focusedId) ?? updateItems[0] ?? null,
    [updateItems, focusedId],
  );

  function toggleChecked(contentId: string) {
    setCheckedIds((prev) => {
      const next = new Set(prev);
      if (next.has(contentId)) next.delete(contentId);
      else next.add(contentId);
      return next;
    });
  }

  function toApplyInput(item: ModUpdateItem_Serialize): ModUpdateApplyInput | null {
    if (!item.projectId || !item.latestVersion) return null;
    return {
      contentId: item.contentId,
      title: item.name,
      projectId: item.projectId,
      targetVersionId: item.latestVersion.versionId,
    };
  }

  function handleApplySelected() {
    const inputs = updateItems
      .filter((i) => checkedIds.has(i.contentId))
      .map(toApplyInput)
      .filter((x): x is ModUpdateApplyInput => x !== null);
    if (inputs.length > 0) {
      onApplyUpdates(inputs);
    }
  }

  function handleApplySingle(item: ModUpdateItem_Serialize) {
    const inp = toApplyInput(item);
    if (inp) {
      onApplyUpdates([inp]);
    }
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    if (checking || applying) return;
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

  return (
    <dialog
      ref={dialogRef}
      aria-label="Verificar atualizações de mods"
      onClose={() => {
        if (!checking && !applying) onClose();
      }}
      onClick={handleBackdropClick}
      className="m-0 mx-auto mt-[7vh] w-[min(900px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet flex max-h-[85vh] flex-col overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock text-onyx-ink shadow-2xl">
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <div className="flex h-8 w-8 items-center justify-center rounded-lg border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
              <ArrowUpCircle size={16} />
            </div>
            <div>
              <div className="flex items-center gap-2">
                <h2 className="text-sm font-semibold text-onyx-ink">Procurar Updates de Mods</h2>
                <span className="font-mono-tech rounded border border-onyx-border bg-onyx-surface px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                  {scopeCount !== null ? `${scopeCount} selecionado(s)` : "Todos os mods"}
                </span>
              </div>
              <p className="text-[11px] text-onyx-muted">
                Verifica hashes SHA-512 e novas versões compatíveis no Modrinth.
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            <div className="inline-flex rounded-lg border border-onyx-border bg-onyx-surface p-0.5">
              {(["release", "beta", "alpha"] as ReleaseChannel[]).map((ch) => (
                <button
                  key={ch}
                  type="button"
                  disabled={checking || applying}
                  onClick={() => onChangeChannelAndRecheck(ch)}
                  className={`anim-btn cursor-pointer rounded-md px-2.5 py-1 text-[11px] font-semibold capitalize ${
                    channel === ch
                      ? "bg-onyx-accent/18 text-onyx-accent"
                      : "text-onyx-secondary hover:text-onyx-ink"
                  }`}
                >
                  {ch}
                </button>
              ))}
            </div>

            <button
              type="button"
              disabled={checking || applying}
              onClick={() => onChangeChannelAndRecheck(channel)}
              title="Verificar novamente"
              className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:text-onyx-ink disabled:opacity-45"
            >
              <RefreshCw size={13} className={checking ? "spin-fast text-onyx-accent" : ""} />
            </button>

            <button
              type="button"
              disabled={checking || applying}
              onClick={onClose}
              aria-label="Fechar"
              className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:text-onyx-ink disabled:opacity-45"
            >
              <X size={15} />
            </button>
          </div>
        </div>

        {error ? (
          <div className="px-5 pt-3">
            <ErrorBanner error={error} onDismiss={onDismissError} />
          </div>
        ) : null}

        {/* Sub-tabs */}
        {!checking && result ? (
          <div className="flex items-center gap-1.5 border-b border-onyx-border bg-onyx-canvas/60 px-5 py-2">
            <button
              type="button"
              onClick={() => setTab("updates")}
              className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold ${
                tab === "updates"
                  ? "bg-onyx-accent/16 text-onyx-accent"
                  : "text-onyx-secondary hover:text-onyx-ink"
              }`}
            >
              <span>Com Update</span>
              <span className="font-mono-tech rounded bg-onyx-surface px-1.5 py-0.5 text-[10px]">
                {updateItems.length}
              </span>
            </button>

            <button
              type="button"
              onClick={() => setTab("upToDate")}
              className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold ${
                tab === "upToDate"
                  ? "bg-onyx-accent/16 text-onyx-accent"
                  : "text-onyx-secondary hover:text-onyx-ink"
              }`}
            >
              <span>Atualizados</span>
              <span className="font-mono-tech rounded bg-onyx-surface px-1.5 py-0.5 text-[10px]">
                {upToDateItems.length}
              </span>
            </button>

            <button
              type="button"
              onClick={() => setTab("unrecognized")}
              className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold ${
                tab === "unrecognized"
                  ? "bg-onyx-accent/16 text-onyx-accent"
                  : "text-onyx-secondary hover:text-onyx-ink"
              }`}
            >
              <span>Não Reconhecidos</span>
              <span className="font-mono-tech rounded bg-onyx-surface px-1.5 py-0.5 text-[10px]">
                {unrecognizedItems.length}
              </span>
            </button>
          </div>
        ) : null}

        {/* Body */}
        {checking ? (
          <div className="flex h-[380px] flex-col items-center justify-center gap-2.5 text-xs text-onyx-muted">
            <Loader2 size={18} className="spin-fast text-onyx-accent" />
            <span>Calculando hashes SHA-512 e consultando Modrinth...</span>
          </div>
        ) : !result ? (
          <div className="flex h-[320px] items-center justify-center text-xs text-onyx-muted">
            Nenhum resultado carregado.
          </div>
        ) : tab === "updates" ? (
          updateItems.length === 0 ? (
            <div className="flex h-[360px] flex-col items-center justify-center gap-3 px-8 text-center">
              <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-onyx-border bg-onyx-surface text-onyx-accent">
                <CheckCircle2 size={22} />
              </div>
              <div className="max-w-md space-y-1">
                <p className="text-sm font-semibold text-onyx-ink">Tudo atualizado</p>
                <p className="text-xs text-onyx-secondary">
                  Todos os {upToDateItems.length} mod(s) reconhecidos ja estao na versao mais
                  recente para o canal <span className="font-mono-tech uppercase">{channel}</span>.
                  {unrecognizedItems.length > 0
                    ? ` (${unrecognizedItems.length} arquivo(s) manual(is) não encontrado(s) no Modrinth).`
                    : ""}
                </p>
              </div>
            </div>
          ) : (
            <div className="grid h-[410px] min-h-0 grid-cols-1 divide-y divide-onyx-border md:grid-cols-[340px_1fr] md:divide-x md:divide-y-0">
              {/* Left: Updateable Mods List */}
              <div className="min-h-0 space-y-1.5 overflow-y-auto bg-onyx-canvas/50 p-3">
                {updateItems.map((item) => {
                  const latest = item.latestVersion!;
                  const isFocused = focusedUpdate?.contentId === item.contentId;
                  const isChecked = checkedIds.has(item.contentId);
                  const badgeClass =
                    CHANNEL_BADGE[latest.releaseType] ??
                    "border-onyx-border bg-onyx-surface text-onyx-secondary";
                  return (
                    <div
                      key={item.contentId}
                      onClick={() => setFocusedId(item.contentId)}
                      className={`anim-btn flex cursor-pointer items-center justify-between gap-2.5 rounded-xl border px-3 py-2.5 ${
                        isFocused
                          ? "onyx-facet border-onyx-accent/55 bg-onyx-hover"
                          : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
                      }`}
                    >
                      <div className="flex min-w-0 items-start gap-2.5">
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            toggleChecked(item.contentId);
                          }}
                          aria-label={`Marcar ${item.name}`}
                          className={`mt-0.5 flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center rounded border ${
                            isChecked
                              ? "border-onyx-accent bg-onyx-accent text-onyx-on-accent"
                              : "border-onyx-border-strong bg-onyx-canvas"
                          }`}
                        >
                          {isChecked ? <Check size={11} strokeWidth={2.6} /> : null}
                        </button>

                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate text-xs font-semibold text-onyx-ink">
                              {item.name}
                            </span>
                            {!item.enabled ? (
                              <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1 py-0.5 text-[9px] text-onyx-muted">
                                .disabled
                              </span>
                            ) : null}
                          </div>
                          <div className="font-mono-tech mt-1 flex flex-wrap items-center gap-1.5 text-[10px] text-onyx-secondary">
                            <span className="truncate text-onyx-muted">
                              {item.currentVersion ?? "local"}
                            </span>
                            <ArrowRight size={10} className="shrink-0 text-onyx-accent" />
                            <span className="truncate font-semibold text-onyx-accent">
                              {latest.versionNumber}
                            </span>
                            <span
                              className={`rounded border px-1 py-0.5 text-[9px] uppercase ${badgeClass}`}
                            >
                              {latest.releaseType}
                            </span>
                          </div>
                        </div>
                      </div>

                      <button
                        type="button"
                        disabled={applying || instanceRunning}
                        onClick={(e) => {
                          e.stopPropagation();
                          handleApplySingle(item);
                        }}
                        title="Atualizar apenas este mod"
                        className="anim-btn inline-flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-lg border border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent hover:bg-onyx-accent hover:text-onyx-on-accent disabled:opacity-40"
                      >
                        <Download size={12} />
                      </button>
                    </div>
                  );
                })}
              </div>

              {/* Right: Changelog Preview */}
              <div className="flex min-h-0 flex-col bg-onyx-canvas/20">
                {focusedUpdate && focusedUpdate.latestVersion ? (
                  <>
                    <div className="border-b border-onyx-border bg-onyx-surface/60 px-5 py-3">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <span className="text-xs font-semibold text-onyx-ink">
                          {focusedUpdate.name} · {focusedUpdate.latestVersion.versionNumber}
                        </span>
                        <span className="font-mono-tech text-[11px] text-onyx-muted">
                          {formatRelativeUtc(focusedUpdate.latestVersion.datePublishedUtc)} ·{" "}
                          {formatBytes(focusedUpdate.latestVersion.fileSize)}
                        </span>
                      </div>
                      <div className="font-mono-tech mt-0.5 flex items-center gap-2 text-[11px] text-onyx-muted">
                        <span className="truncate">{focusedUpdate.latestVersion.fileName}</span>
                        <span>·</span>
                        <span className="inline-flex items-center gap-1">
                          <Layers size={11} />
                          {
                            focusedUpdate.latestVersion.dependencies.filter(
                              (d) => d.dependencyType === "required",
                            ).length
                          }{" "}
                          dep obrigatoria(s)
                        </span>
                      </div>
                    </div>

                    <div className="min-h-0 flex-1 overflow-y-auto p-5">
                      {focusedUpdate.latestVersion.changelog &&
                      focusedUpdate.latestVersion.changelog.trim() ? (
                        <MarkdownBody markdown={focusedUpdate.latestVersion.changelog} />
                      ) : (
                        <div className="flex h-full items-center justify-center text-xs text-onyx-muted">
                          Nenhum changelog informado para esta versão no Modrinth.
                        </div>
                      )}
                    </div>
                  </>
                ) : null}
              </div>
            </div>
          )
        ) : tab === "upToDate" ? (
          <div className="h-[380px] space-y-2 overflow-y-auto p-5">
            {upToDateItems.length === 0 ? (
              <div className="flex h-full items-center justify-center text-xs text-onyx-muted">
                Nenhum mod nesta categoria.
              </div>
            ) : (
              upToDateItems.map((item) => (
                <div
                  key={item.contentId}
                  className="flex items-center justify-between rounded-xl border border-onyx-border bg-onyx-surface px-4 py-2.5"
                >
                  <div className="min-w-0">
                    <div className="truncate text-xs font-semibold text-onyx-ink">{item.name}</div>
                    <div className="font-mono-tech truncate text-[11px] text-onyx-muted">
                      {item.fileName}
                    </div>
                  </div>
                  <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-2 py-0.5 text-[11px] text-onyx-secondary">
                    {item.currentVersion ?? "Atualizado"}
                  </span>
                </div>
              ))
            )}
          </div>
        ) : (
          <div className="h-[380px] space-y-2 overflow-y-auto p-5">
            {unrecognizedItems.length === 0 ? (
              <div className="flex h-full items-center justify-center text-xs text-onyx-muted">
                Todos os mods verificados foram reconhecidos no Modrinth.
              </div>
            ) : (
              unrecognizedItems.map((item) => (
                <div
                  key={item.contentId}
                  className="flex items-center justify-between gap-3 rounded-xl border border-onyx-border bg-onyx-surface px-4 py-3"
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    <AlertCircle size={15} className="shrink-0 text-onyx-muted" />
                    <div className="min-w-0">
                      <div className="truncate text-xs font-semibold text-onyx-ink">
                        {item.name}
                      </div>
                      <div className="font-mono-tech truncate text-[11px] text-onyx-muted">
                        {item.fileName}
                      </div>
                    </div>
                  </div>
                  <span className="shrink-0 rounded border border-onyx-border bg-onyx-canvas px-2 py-0.5 text-[11px] text-onyx-muted">
                    Arquivo manual sem hash no Modrinth
                  </span>
                </div>
              ))
            )}
          </div>
        )}

        {/* Footer */}
        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-onyx-border bg-onyx-canvas px-5 py-3">
          <div className="flex items-center gap-3 text-xs">
            {tab === "updates" && updateItems.length > 0 ? (
              <button
                type="button"
                onClick={() => {
                  if (checkedIds.size === updateItems.length) {
                    setCheckedIds(new Set());
                  } else {
                    setCheckedIds(new Set(updateItems.map((i) => i.contentId)));
                  }
                }}
                className="cursor-pointer font-medium text-onyx-secondary hover:text-onyx-accent"
              >
                {checkedIds.size === updateItems.length ? "Desmarcar todos" : "Selecionar todos"}
              </button>
            ) : null}
            {instanceRunning ? (
              <span className="text-status-warn">
                Feche a instância em execução para aplicar atualizações.
              </span>
            ) : (
              <span className="text-onyx-muted">
                O estado ativo ou <span className="font-mono-tech">.disabled</span> de cada mod e
                preservado.
              </span>
            )}
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={checking || applying}
              onClick={onClose}
              className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:text-onyx-ink disabled:opacity-45"
            >
              Fechar
            </button>
            {updateItems.length > 0 ? (
              <button
                type="button"
                disabled={
                  checking || applying || checkedIds.size === 0 || instanceRunning
                }
                onClick={handleApplySelected}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:cursor-not-allowed disabled:opacity-45"
              >
                <Download size={13} />
                <span>
                  {applying
                    ? "Enfileirando..."
                    : `Atualizar Selecionados (${checkedIds.size})`}
                </span>
              </button>
            ) : null}
          </div>
        </div>
      </div>
    </dialog>
  );
}
