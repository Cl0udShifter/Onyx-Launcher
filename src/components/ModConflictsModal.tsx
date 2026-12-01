import { useCallback, useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Download,
  Loader2,
  Package,
  Power,
  PowerOff,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Wrench,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  InstanceDependencyReport_Serialize,
  MissingDependencyItem_Serialize,
  ModConflictDirection,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { ErrorBanner } from "./ErrorBanner";

interface ModConflictsModalProps {
  open: boolean;
  instanceId: string;
  instanceRunning: boolean;
  onClose: () => void;
  onModsChanged: () => void;
}

const DIRECTION_LABELS: Record<ModConflictDirection, string> = {
  incomingDeclaresIncompatible: "Declara incompatibilidade com",
  installedDeclaresIncompatible: "Declarado incompativel por",
  mutual: "Incompatibilidade mutua com",
};

export function ModConflictsModal({
  open,
  instanceId,
  instanceRunning,
  onClose,
  onModsChanged,
}: ModConflictsModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [includeDisabled, setIncludeDisabled] = useState(false);
  const [loading, setLoading] = useState(false);
  const [report, setReport] = useState<InstanceDependencyReport_Serialize | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  const runCheck = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const res = await api.contentCheckInstanceConflicts(instanceId, includeDisabled);
      setReport(res);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoading(false);
    }
  }, [instanceId, includeDisabled]);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      if (!dialog.open) dialog.showModal();
      runCheck();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open, runCheck]);

  async function handleDisableMod(contentId: string) {
    if (instanceRunning || busyKey) return;
    setBusyKey(`disable:${contentId}`);
    setError(null);
    try {
      await api.contentToggleMod(instanceId, contentId, false);
      onModsChanged();
      await runCheck();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyKey(null);
    }
  }

  async function handleFixMissing(item: MissingDependencyItem_Serialize) {
    if (instanceRunning || busyKey) return;
    const key = `fix:${item.missingProjectId}:${item.requiredByContentId}`;
    setBusyKey(key);
    setError(null);
    try {
      if (item.disabledContentId) {
        await api.contentToggleMod(instanceId, item.disabledContentId, true);
      } else if (item.suggestedVersionId) {
        await api.contentEnqueueInstall(instanceId, item.missingTitle, {
          kind: "exactVersion",
          versionId: item.suggestedVersionId,
          projectId: item.missingProjectId,
          contentKind: "mod",
        });
      }
      onModsChanged();
      await runCheck();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyKey(null);
    }
  }

  async function handleFixAllMissing() {
    if (!report || instanceRunning || busyKey) return;
    setBusyKey("fix-all");
    setError(null);
    try {
      const seenDisabled = new Set<string>();
      const seenProjects = new Set<string>();
      for (const item of report.missingRequired) {
        if (item.disabledContentId && !seenDisabled.has(item.disabledContentId)) {
          seenDisabled.add(item.disabledContentId);
          await api.contentToggleMod(instanceId, item.disabledContentId, true);
        } else if (item.suggestedVersionId && !seenProjects.has(item.missingProjectId)) {
          seenProjects.add(item.missingProjectId);
          await api.contentEnqueueInstall(instanceId, item.missingTitle, {
            kind: "exactVersion",
            versionId: item.suggestedVersionId,
            projectId: item.missingProjectId,
            contentKind: "mod",
          });
        }
      }
      onModsChanged();
      await runCheck();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusyKey(null);
    }
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    if (busyKey) return;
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

  const fixableMissingCount = (report?.missingRequired ?? []).filter(
    (m) => Boolean(m.disabledContentId || m.suggestedVersionId),
  ).length;

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="conflicts-modal-title"
      onClose={onClose}
      onClick={handleBackdropClick}
      className="m-0 mx-auto my-auto w-[min(680px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span
              className={`flex h-8 w-8 items-center justify-center rounded-lg border ${
                report?.hasIssues
                  ? "border-status-danger/45 bg-status-danger/14 text-status-danger"
                  : "border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent"
              }`}
            >
              {report?.hasIssues ? <ShieldAlert size={16} /> : <ShieldCheck size={16} />}
            </span>
            <div>
              <h1 id="conflicts-modal-title" className="text-sm font-semibold text-onyx-ink">
                Auditoria de Conflitos e Dependencias
              </h1>
              <p className="font-mono-tech text-[11px] text-onyx-muted">
                {report
                  ? `${report.checkedModsCount} mods analisados`
                  : "Verificando incompatibilidades e dependencias obrigatorias..."}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Fechar"
            className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink"
          >
            <X size={16} />
          </button>
        </div>

        {/* Controls Bar */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-onyx-border bg-onyx-canvas/50 px-5 py-2.5">
          <label className="flex cursor-pointer items-center gap-2 text-xs text-onyx-secondary">
            <input
              type="checkbox"
              checked={includeDisabled}
              onChange={(e) => setIncludeDisabled(e.target.checked)}
              className="accent-onyx-accent"
            />
            <span>Incluir mods desativados na verificacao</span>
          </label>

          <button
            type="button"
            disabled={loading || Boolean(busyKey)}
            onClick={runCheck}
            className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 py-1 text-[11px] font-medium text-onyx-secondary hover:text-onyx-ink disabled:opacity-50"
          >
            <RefreshCw size={12} className={loading ? "spin-fast text-onyx-accent" : ""} />
            Verificar novamente
          </button>
        </div>

        {/* Body */}
        <div className="max-h-[60vh] space-y-5 overflow-y-auto p-5">
          {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

          {loading && !report ? (
            <div className="flex h-44 items-center justify-center text-xs text-onyx-muted">
              <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
              Analisando dependencias e conflitos da instancia...
            </div>
          ) : report && !report.hasIssues ? (
            <div className="flex flex-col items-center justify-center rounded-xl border border-onyx-border bg-onyx-surface/60 px-6 py-10 text-center">
              <span className="mb-3 flex h-12 w-12 items-center justify-center rounded-xl border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
                <ShieldCheck size={22} />
              </span>
              <h2 className="text-sm font-semibold text-onyx-ink">
                Nenhum conflito ou dependencia faltante
              </h2>
              <p className="mt-1 text-xs text-onyx-secondary">
                Todos os {report.checkedModsCount} mods verificados estao compativeis entre si.
              </p>
            </div>
          ) : report ? (
            <>
              {/* Conflicts */}
              {report.conflicts.length > 0 ? (
                <section className="space-y-2.5">
                  <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-status-danger">
                    <AlertTriangle size={14} />
                    Conflitos incompativeis ({report.conflicts.length})
                  </div>
                  <div className="space-y-2">
                    {report.conflicts.map((conflict) => {
                      const isBusy =
                        Boolean(conflict.targetContentId) &&
                        busyKey === `disable:${conflict.targetContentId}`;
                      return (
                        <div
                          key={`${conflict.sourceProjectId}:${conflict.targetProjectId}`}
                          className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-status-danger/40 bg-status-danger/8 px-4 py-3"
                        >
                          <div className="min-w-0 flex-1">
                            <div className="text-xs font-semibold text-onyx-ink">
                              {conflict.sourceName}{" "}
                              <span className="font-normal text-onyx-secondary">
                                ({DIRECTION_LABELS[conflict.direction]})
                              </span>{" "}
                              {conflict.targetName}
                            </div>
                            <div className="font-mono-tech mt-0.5 text-[10px] text-onyx-muted">
                              {conflict.targetEnabled ? "Ativo na instancia" : "Desativado"}
                            </div>
                          </div>

                          {conflict.targetEnabled && conflict.targetContentId ? (
                            <button
                              type="button"
                              disabled={instanceRunning || Boolean(busyKey)}
                              onClick={() => handleDisableMod(conflict.targetContentId!)}
                              className="anim-btn inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-status-danger/50 bg-status-danger/15 px-3 py-1.5 text-[11px] font-semibold text-status-danger hover:bg-status-danger/25 disabled:opacity-50"
                            >
                              {isBusy ? (
                                <Loader2 size={11} className="spin-fast" />
                              ) : (
                                <PowerOff size={11} />
                              )}
                              Desativar {conflict.targetName}
                            </button>
                          ) : null}
                        </div>
                      );
                    })}
                  </div>
                </section>
              ) : null}

              {/* Missing / Disabled Required Dependencies */}
              {report.missingRequired.length > 0 ? (
                <section className="space-y-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-status-warn">
                      <Package size={14} />
                      Dependencias obrigatorias faltantes ({report.missingRequired.length})
                    </span>

                    {fixableMissingCount >= 2 ? (
                      <button
                        type="button"
                        disabled={instanceRunning || Boolean(busyKey)}
                        onClick={handleFixAllMissing}
                        className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3 py-1 text-[11px] font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                      >
                        {busyKey === "fix-all" ? (
                          <Loader2 size={11} className="spin-fast" />
                        ) : (
                          <Wrench size={11} />
                        )}
                        Corrigir todas ({fixableMissingCount})
                      </button>
                    ) : null}
                  </div>

                  <div className="space-y-2">
                    {report.missingRequired.map((item) => {
                      const key = `fix:${item.missingProjectId}:${item.requiredByContentId}`;
                      const isBusy = busyKey === key;
                      return (
                        <div
                          key={key}
                          className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-onyx-border bg-onyx-surface px-4 py-3"
                        >
                          <div className="flex min-w-0 flex-1 items-center gap-3">
                            {item.missingIconUrl ? (
                              <img
                                src={item.missingIconUrl}
                                alt=""
                                className="h-8 w-8 shrink-0 rounded-lg border border-onyx-border bg-onyx-raised object-cover"
                              />
                            ) : (
                              <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-onyx-accent">
                                <Package size={14} />
                              </span>
                            )}
                            <div className="min-w-0">
                              <div className="flex items-center gap-2">
                                <span className="truncate text-xs font-semibold text-onyx-ink">
                                  {item.missingTitle}
                                </span>
                                {item.suggestedVersionNumber ? (
                                  <span className="font-mono-tech text-[10px] text-onyx-muted">
                                    v{item.suggestedVersionNumber}
                                  </span>
                                ) : null}
                              </div>
                              <p className="text-[11px] text-onyx-secondary">
                                Exigido por{" "}
                                <span className="text-onyx-ink">{item.requiredByName}</span>
                                {item.disabledContentId ? " (atualmente desativada)" : ""}
                              </p>
                            </div>
                          </div>

                          {item.disabledContentId ? (
                            <button
                              type="button"
                              disabled={instanceRunning || Boolean(busyKey)}
                              onClick={() => handleFixMissing(item)}
                              className="anim-btn inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-accent/50 bg-onyx-accent/14 px-3 py-1.5 text-[11px] font-semibold text-onyx-accent hover:bg-onyx-accent hover:text-onyx-on-accent disabled:opacity-50"
                            >
                              {isBusy ? (
                                <Loader2 size={11} className="spin-fast" />
                              ) : (
                                <Power size={11} />
                              )}
                              Reativar
                            </button>
                          ) : item.suggestedVersionId ? (
                            <button
                              type="button"
                              disabled={instanceRunning || Boolean(busyKey)}
                              onClick={() => handleFixMissing(item)}
                              className="anim-btn inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3 py-1.5 text-[11px] font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                            >
                              {isBusy ? (
                                <Loader2 size={11} className="spin-fast" />
                              ) : (
                                <Download size={11} />
                              )}
                              Instalar
                            </button>
                          ) : (
                            <span className="font-mono-tech text-[10px] text-onyx-muted">
                              Sem versao compativel
                            </span>
                          )}
                        </div>
                      );
                    })}
                  </div>
                </section>
              ) : null}
            </>
          ) : null}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
          <span className="text-[11px] text-onyx-muted">
            {instanceRunning
              ? "Pare a instancia para aplicar correcoes nos mods."
              : "Mods manuais sao identificados automaticamente via SHA-512."}
          </span>
          <button
            type="button"
            onClick={onClose}
            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-ink hover:border-onyx-border-strong"
          >
            Fechar
          </button>
        </div>
      </div>
    </dialog>
  );
}
