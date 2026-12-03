import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowRight,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Download,
  HelpCircle,
  Loader2,
  RefreshCw,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  PackUpdateApplyInput,
  PackUpdateCheckResponse_Serialize,
  ReleaseChannel,
  ShaderLoaderFilter,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { formatBytes, formatRelativeUtc } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";
import { MarkdownBody } from "./MarkdownBody";

interface PackUpdatesModalProps {
  open: boolean;
  instanceId: string;
  kind: "resourcepack" | "shader";
  isRunning: boolean;
  onClose: () => void;
  onEnqueued: (count: number) => void;
}

const CHANNELS: { id: ReleaseChannel; label: string }[] = [
  { id: "release", label: "Release" },
  { id: "beta", label: "Beta" },
  { id: "alpha", label: "Alpha" },
];

const SHADER_LOADERS: { id: ShaderLoaderFilter | "all"; label: string }[] = [
  { id: "all", label: "Todos" },
  { id: "iris", label: "Iris" },
  { id: "optifine", label: "OptiFine" },
];

export function PackUpdatesModal({
  open,
  instanceId,
  kind,
  isRunning,
  onClose,
  onEnqueued,
}: PackUpdatesModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [channel, setChannel] = useState<ReleaseChannel>("release");
  const [shaderLoader, setShaderLoader] = useState<ShaderLoaderFilter | "all">("all");
  const [loading, setLoading] = useState(false);
  const [applying, setApplying] = useState(false);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [report, setReport] = useState<PackUpdateCheckResponse_Serialize | null>(null);
  const [selectedFiles, setSelectedFiles] = useState<Set<string>>(() => new Set());
  const [expandedChangelogs, setExpandedChangelogs] = useState<Set<string>>(() => new Set());

  const isShader = kind === "shader";
  const labelPlural = isShader ? "Shaders" : "Resourcepacks";

  const runCheck = useCallback(
    async (ch: ReleaseChannel, sl: ShaderLoaderFilter | "all") => {
      setLoading(true);
      setError(null);
      try {
        const res = await api.contentCheckPackUpdates(
          instanceId,
          kind,
          null,
          ch,
          isShader && sl !== "all" ? sl : null,
        );
        setReport(res);
        setSelectedFiles(
          new Set(
            res.items
              .filter((i) => i.status === "updateAvailable" && i.projectId && i.latestVersion)
              .map((i) => i.fileName),
          ),
        );
        setExpandedChangelogs(new Set());
      } catch (err) {
        setError(normalizeCoreError(err));
      } finally {
        setLoading(false);
      }
    },
    [instanceId, kind, isShader],
  );

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      if (!dialog.open) dialog.showModal();
      runCheck(channel, shaderLoader);
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open, channel, shaderLoader, runCheck]);

  const updatable = useMemo(
    () =>
      (report?.items ?? []).filter(
        (i) => i.status === "updateAvailable" && i.projectId && i.latestVersion,
      ),
    [report],
  );
  const upToDate = useMemo(
    () => (report?.items ?? []).filter((i) => i.status === "upToDate"),
    [report],
  );
  const unrecognized = useMemo(
    () => (report?.items ?? []).filter((i) => i.status === "unrecognized"),
    [report],
  );

  function toggleSelect(fileName: string) {
    setSelectedFiles((prev) => {
      const next = new Set(prev);
      if (next.has(fileName)) next.delete(fileName);
      else next.add(fileName);
      return next;
    });
  }

  function toggleChangelog(fileName: string) {
    setExpandedChangelogs((prev) => {
      const next = new Set(prev);
      if (next.has(fileName)) next.delete(fileName);
      else next.add(fileName);
      return next;
    });
  }

  async function handleApplySelected() {
    if (applying || isRunning) return;
    const updates: PackUpdateApplyInput[] = updatable
      .filter((i) => selectedFiles.has(i.fileName) && i.projectId && i.latestVersion)
      .map((i) => ({
        fileName: i.fileName,
        title: `${i.name} ${i.latestVersion!.versionNumber}`,
        projectId: i.projectId!,
        targetVersionId: i.latestVersion!.versionId,
      }));
    if (updates.length === 0) return;

    setApplying(true);
    setError(null);
    try {
      await api.contentEnqueuePackUpdates(instanceId, kind, updates);
      onEnqueued(updates.length);
      onClose();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setApplying(false);
    }
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    if (applying) return;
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
      onCancel={(e) => {
        if (applying) {
          e.preventDefault();
          return;
        }
        onClose();
      }}
      onClick={handleBackdropClick}
      aria-labelledby="pack-updates-title"
      className="m-0 mx-auto my-auto w-[min(760px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet relative flex max-h-[82vh] flex-col overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-onyx-border px-5 py-3.5">
          <div>
            <h2 id="pack-updates-title" className="text-sm font-semibold text-onyx-ink">
              Atualizacoes de {labelPlural}
            </h2>
            <p className="text-xs text-onyx-muted">
              Consulta versões compatíveis no Modrinth via SHA-512.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {isShader ? (
              <div className="inline-flex rounded-lg border border-onyx-border bg-onyx-canvas p-0.5">
                {SHADER_LOADERS.map((sl) => (
                  <button
                    key={sl.id}
                    type="button"
                    disabled={loading || applying}
                    onClick={() => setShaderLoader(sl.id)}
                    className={`cursor-pointer rounded-md px-2 py-1 text-[11px] font-medium transition-colors disabled:opacity-50 ${
                      shaderLoader === sl.id
                        ? "bg-onyx-accent/15 text-onyx-accent"
                        : "text-onyx-secondary hover:text-onyx-ink"
                    }`}
                  >
                    {sl.label}
                  </button>
                ))}
              </div>
            ) : null}

            <div className="inline-flex rounded-lg border border-onyx-border bg-onyx-canvas p-0.5">
              {CHANNELS.map((c) => (
                <button
                  key={c.id}
                  type="button"
                  disabled={loading || applying}
                  onClick={() => setChannel(c.id)}
                  className={`cursor-pointer rounded-md px-2 py-1 text-[11px] font-medium transition-colors disabled:opacity-50 ${
                    channel === c.id
                      ? "bg-onyx-accent/15 text-onyx-accent"
                      : "text-onyx-secondary hover:text-onyx-ink"
                  }`}
                >
                  {c.label}
                </button>
              ))}
            </div>

            <button
              type="button"
              disabled={loading || applying}
              onClick={() => runCheck(channel, shaderLoader)}
              title="Reverificar"
              className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:text-onyx-ink disabled:opacity-45"
            >
              <RefreshCw size={13} className={loading ? "spin-fast" : ""} />
            </button>

            <button
              type="button"
              onClick={onClose}
              disabled={applying}
              aria-label="Fechar"
              className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink disabled:opacity-40"
            >
              <X size={16} />
            </button>
          </div>
        </div>

        {error ? (
          <div className="px-5 pt-4">
            <ErrorBanner error={error} onDismiss={() => setError(null)} />
          </div>
        ) : null}

        {/* Body */}
        <div className="flex-1 space-y-4 overflow-y-auto p-5">
          {loading ? (
            <div className="flex h-44 items-center justify-center text-xs text-onyx-muted">
              <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
              Verificando atualizações no Modrinth...
            </div>
          ) : !report || report.checkedCount === 0 ? (
            <div className="flex h-40 flex-col items-center justify-center gap-2 text-center text-xs text-onyx-muted">
              <CheckCircle2 size={22} className="text-onyx-muted/60" />
              <span>Nenhum arquivo .zip encontrado para verificar.</span>
            </div>
          ) : (
            <>
              <div className="font-mono-tech flex flex-wrap items-center gap-3 text-[11px] text-onyx-secondary">
                <span>{report.checkedCount} verificado(s)</span>
                <span>·</span>
                <span className={updatable.length > 0 ? "text-onyx-accent" : ""}>
                  {updatable.length} atualizacao(oes)
                </span>
                <span>·</span>
                <span>{upToDate.length} atualizado(s)</span>
                {unrecognized.length > 0 ? (
                  <>
                    <span>·</span>
                    <span className="text-onyx-muted">{unrecognized.length} nao reconhecido(s)</span>
                  </>
                ) : null}
              </div>

              {updatable.length === 0 ? (
                <div className="flex flex-col items-center justify-center gap-2 rounded-xl border border-onyx-border bg-onyx-surface/60 py-10 text-center">
                  <CheckCircle2 size={22} className="text-onyx-accent" />
                  <p className="text-xs font-semibold text-onyx-ink">
                    Todos os {labelPlural.toLowerCase()} reconhecidos estao atualizados
                  </p>
                </div>
              ) : (
                <div className="space-y-2">
                  <div className="flex items-center justify-between text-[11px]">
                    <span className="font-medium text-onyx-secondary">
                      Disponíveis para atualizar
                    </span>
                    <div className="flex items-center gap-3">
                      <button
                        type="button"
                        onClick={() => setSelectedFiles(new Set(updatable.map((i) => i.fileName)))}
                        className="cursor-pointer text-onyx-secondary hover:text-onyx-accent"
                      >
                        Marcar todos
                      </button>
                      <button
                        type="button"
                        onClick={() => setSelectedFiles(new Set())}
                        className="cursor-pointer text-onyx-secondary hover:text-onyx-accent"
                      >
                        Desmarcar todos
                      </button>
                    </div>
                  </div>

                  {updatable.map((item) => {
                    const checked = selectedFiles.has(item.fileName);
                    const expanded = expandedChangelogs.has(item.fileName);
                    const latest = item.latestVersion!;
                    return (
                      <div
                        key={item.fileName}
                        className={`rounded-xl border transition-colors ${
                          checked
                            ? "border-onyx-accent/45 bg-onyx-surface"
                            : "border-onyx-border bg-onyx-surface/60"
                        }`}
                      >
                        <div className="flex items-center justify-between gap-3 px-3.5 py-2.5">
                          <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-3">
                            <span
                              className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${
                                checked
                                  ? "border-onyx-accent bg-onyx-accent text-onyx-on-accent"
                                  : "border-onyx-border-strong bg-onyx-canvas"
                              }`}
                            >
                              {checked ? <Check size={11} strokeWidth={2.6} /> : null}
                            </span>
                            <input
                              type="checkbox"
                              checked={checked}
                              onChange={() => toggleSelect(item.fileName)}
                              className="sr-only"
                            />
                            <div className="min-w-0 flex-1">
                              <div className="flex flex-wrap items-center gap-2">
                                <span className="truncate text-xs font-semibold text-onyx-ink">
                                  {item.name}
                                </span>
                                {!item.enabled ? (
                                  <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-muted">
                                    desativado
                                  </span>
                                ) : null}
                              </div>
                              <div className="font-mono-tech mt-0.5 flex flex-wrap items-center gap-1.5 text-[11px] text-onyx-secondary">
                                <span>{item.currentVersion ?? "atual"}</span>
                                <ArrowRight size={11} className="text-onyx-accent" />
                                <span className="font-medium text-onyx-accent">
                                  {latest.versionNumber}
                                </span>
                                <span className="text-onyx-muted">
                                  · {formatBytes(latest.fileSize)} ·{" "}
                                  {formatRelativeUtc(latest.datePublishedUtc)}
                                </span>
                              </div>
                            </div>
                          </label>

                          {latest.changelog ? (
                            <button
                              type="button"
                              onClick={() => toggleChangelog(item.fileName)}
                              className="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-md border border-onyx-border bg-onyx-canvas px-2 py-1 text-[11px] text-onyx-secondary hover:text-onyx-ink"
                            >
                              {expanded ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
                              Changelog
                            </button>
                          ) : null}
                        </div>

                        {expanded && latest.changelog ? (
                          <div className="border-t border-onyx-border/70 px-4 py-3 text-xs">
                            <MarkdownBody markdown={latest.changelog} />
                          </div>
                        ) : null}
                      </div>
                    );
                  })}
                </div>
              )}

              {unrecognized.length > 0 ? (
                <div className="rounded-xl border border-onyx-border/70 bg-onyx-canvas/50 p-3.5">
                  <div className="flex items-center gap-1.5 text-[11px] font-medium text-onyx-muted">
                    <HelpCircle size={12} />
                    <span>Nao encontrados no Modrinth ({unrecognized.length})</span>
                  </div>
                  <p className="font-mono-tech mt-1.5 text-[11px] text-onyx-muted">
                    {unrecognized.map((u) => u.fileName).join(", ")}
                  </p>
                </div>
              ) : null}
            </>
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
          <span className="text-[11px] text-onyx-muted">
            {isRunning
              ? "Feche a instância para aplicar atualizações."
              : `${selectedFiles.size} selecionado(s)`}
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              disabled={applying}
              className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink disabled:opacity-50"
            >
              Fechar
            </button>
            {updatable.length > 0 ? (
              <button
                type="button"
                disabled={selectedFiles.size === 0 || applying || isRunning}
                onClick={handleApplySelected}
                className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
              >
                {applying ? <Loader2 size={13} className="spin-fast" /> : <Download size={13} />}
                <span>Atualizar selecionados ({selectedFiles.size})</span>
              </button>
            ) : null}
          </div>
        </div>
      </div>
    </dialog>
  );
}
