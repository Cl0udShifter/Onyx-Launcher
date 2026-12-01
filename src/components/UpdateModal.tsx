import { useEffect, useRef } from "react";
import {
  AlertTriangle,
  ArrowUpCircle,
  CheckCircle2,
  Download,
  ExternalLink,
  Loader2,
  RotateCw,
  ShieldCheck,
  SkipForward,
  X,
} from "lucide-react";
import type {
  DownloadedUpdate,
  TaskProgressEvent_Serialize,
  UpdateCheckResult_Serialize,
} from "../lib/bindings";
import type { ParsedCoreError } from "../lib/errors";
import { formatBytes, formatRelativeUtc } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";

interface UpdateModalProps {
  open: boolean;
  updateCheck: UpdateCheckResult_Serialize | null;
  downloaded: DownloadedUpdate | null;
  downloading: boolean;
  installing: boolean;
  progress: TaskProgressEvent_Serialize | null;
  runningCount: number;
  error: ParsedCoreError | null;
  onDismissError: () => void;
  onClose: () => void;
  onDownload: () => void;
  onCancelDownload: () => void;
  onInstall: () => void;
  onSkipVersion: (version: string) => void;
}

export function UpdateModal({
  open,
  updateCheck,
  downloaded,
  downloading,
  installing,
  progress,
  runningCount,
  error,
  onDismissError,
  onClose,
  onDownload,
  onCancelDownload,
  onInstall,
  onSkipVersion,
}: UpdateModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open]);

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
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

  const release = updateCheck?.release ?? null;
  const isInPlace = (downloaded?.updateMode ?? release?.updateMode ?? "inPlace") === "inPlace";
  const pct =
    progress && progress.total && progress.total > 0 && progress.current !== null
      ? Math.min(100, Math.max(4, Math.round((progress.current / progress.total) * 100)))
      : 0;

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="update-modal-title"
      onClose={onClose}
      onClick={handleBackdropClick}
      className="m-0 mx-auto my-auto w-[min(560px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-onyx-border px-5 py-4">
          <div className="flex items-center gap-3">
            <span className="flex h-9 w-9 items-center justify-center rounded-xl border border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent">
              <ArrowUpCircle size={19} strokeWidth={1.8} />
            </span>
            <div>
              <div className="flex items-center gap-2">
                <h1 id="update-modal-title" className="text-sm font-semibold text-onyx-ink">
                  {release ? release.name : "Atualizacao do Onyx Launcher"}
                </h1>
                {release?.isPrerelease ? (
                  <span className="font-mono-tech rounded border border-status-warn/40 bg-status-warn/14 px-1.5 py-0.5 text-[10px] font-medium text-status-warn">
                    PRE-RELEASE
                  </span>
                ) : null}
              </div>
              {updateCheck && release ? (
                <div className="font-mono-tech mt-0.5 flex items-center gap-2 text-[11px] text-onyx-muted">
                  <span>v{updateCheck.currentVersion}</span>
                  <span className="text-onyx-accent">-&gt;</span>
                  <span className="text-onyx-ink">v{release.version}</span>
                  <span>·</span>
                  <span>{formatRelativeUtc(release.publishedAtUtc)}</span>
                </div>
              ) : null}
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

        {/* Body */}
        <div className="max-h-[68vh] space-y-4 overflow-y-auto p-5">
          {error ? <ErrorBanner error={error} onDismiss={onDismissError} /> : null}

          {release ? (
            <>
              {/* Metadata Badges */}
              <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-onyx-border bg-onyx-surface px-3.5 py-2.5">
                <div className="font-mono-tech flex flex-wrap items-center gap-2.5 text-[11px] text-onyx-secondary">
                  <span>{release.assetName}</span>
                  {release.assetSize ? (
                    <span className="text-onyx-muted">({formatBytes(release.assetSize)})</span>
                  ) : null}
                </div>
                <div className="flex items-center gap-2">
                  {release.updateMode === "inPlace" ? (
                    <span className="font-mono-tech rounded-md border border-onyx-border bg-onyx-canvas px-2 py-0.5 text-[10px] font-medium text-onyx-secondary">
                      IN-PLACE
                    </span>
                  ) : null}
                  {release.sha256 ? (
                    <span className="inline-flex items-center gap-1 rounded-md border border-onyx-accent/35 bg-onyx-accent/14 px-2 py-0.5 text-[10px] font-medium text-onyx-accent">
                      <ShieldCheck size={11} />
                      SHA-256
                    </span>
                  ) : null}
                  <a
                    href={release.htmlUrl}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 text-[11px] font-medium text-onyx-secondary hover:text-onyx-accent"
                  >
                    GitHub
                    <ExternalLink size={11} />
                  </a>
                </div>
              </div>

              {/* Release Notes */}
              <div className="space-y-1.5">
                <div className="text-xs font-semibold text-onyx-secondary">Notas da versao</div>
                <div className="max-h-52 overflow-y-auto whitespace-pre-wrap rounded-xl border border-onyx-border bg-onyx-canvas p-3.5 text-xs leading-relaxed text-onyx-ink">
                  {release.notes.trim() || "Sem notas adicionais publicadas nesta release."}
                </div>
              </div>

              {/* Download Progress */}
              {downloading ? (
                <div className="stagger-in space-y-2 rounded-xl border border-onyx-accent/40 bg-onyx-surface p-3.5">
                  <div className="flex items-center justify-between text-xs">
                    <span className="flex items-center gap-2 font-medium text-onyx-ink">
                      <Loader2 size={14} className="spin-fast text-onyx-accent" />
                      {progress?.message ?? (isInPlace ? "Baixando atualizacao..." : "Baixando instalador...")}
                    </span>
                    <span className="font-mono-tech text-[11px] text-onyx-accent">
                      {pct}%
                      {progress?.bytesPerSec ? ` · ${formatBytes(progress.bytesPerSec)}/s` : ""}
                    </span>
                  </div>
                  <div className="h-1.5 overflow-hidden rounded-full bg-onyx-canvas">
                    <div
                      className="h-full bg-onyx-accent transition-transform duration-200"
                      style={{ width: "100%", transform: `translateX(${pct - 100}%)` }}
                    />
                  </div>
                </div>
              ) : null}

              {/* Downloaded Ready State */}
              {downloaded && downloaded.version === release.version ? (
                <div className="stagger-in flex items-start gap-2.5 rounded-xl border border-onyx-accent/45 bg-onyx-accent/10 p-3.5 text-xs">
                  <CheckCircle2 size={16} className="mt-0.5 shrink-0 text-onyx-accent" />
                  <div className="min-w-0 space-y-0.5">
                    <div className="font-semibold text-onyx-ink">
                      {isInPlace
                        ? "Atualizacao pronta para reiniciar"
                        : "Instalador pronto para aplicar"}
                    </div>
                    <div className="text-onyx-secondary">
                      {downloaded.sha256Verified
                        ? isInPlace
                          ? "Integridade verificada via SHA-256. O launcher sera reiniciado na nova versao sem reinstalar."
                          : "Integridade verificada via SHA-256."
                        : isInPlace
                          ? "Executavel baixado localmente. Clique para reiniciar na nova versao."
                          : "Instalador baixado localmente."}
                    </div>
                  </div>
                </div>
              ) : null}

              {/* Running Minecraft warning before install */}
              {runningCount > 0 ? (
                <div className="flex items-start gap-2.5 rounded-xl border border-status-warn/40 bg-status-warn/10 p-3 text-xs">
                  <AlertTriangle size={15} className="mt-0.5 shrink-0 text-status-warn" />
                  <p className="text-onyx-secondary">
                    Ha {runningCount} {runningCount === 1 ? "instancia" : "instancias"} em execucao.
                    Voce ja pode baixar a atualizacao agora, mas encerre o jogo antes de instalar.
                  </p>
                </div>
              ) : null}
            </>
          ) : (
            <p className="text-xs text-onyx-secondary">Nenhuma atualizacao disponivel no momento.</p>
          )}
        </div>

        {/* Footer Actions */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3.5">
          {release && !downloaded ? (
            <button
              type="button"
              disabled={downloading}
              onClick={() => onSkipVersion(release.version)}
              className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs text-onyx-muted hover:text-onyx-ink disabled:opacity-40"
            >
              <SkipForward size={13} />
              Pular esta versao
            </button>
          ) : (
            <span />
          )}

          <div className="flex items-center gap-2">
            {downloading ? (
              <button
                type="button"
                onClick={onCancelDownload}
                className="anim-btn cursor-pointer rounded-lg border border-status-danger/45 bg-status-danger/12 px-3.5 py-2 text-xs font-semibold text-status-danger hover:bg-status-danger/20"
              >
                Cancelar download
              </button>
            ) : (
              <>
                <button
                  type="button"
                  onClick={onClose}
                  className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink"
                >
                  Depois
                </button>
                {release && downloaded && downloaded.version === release.version ? (
                  <button
                    type="button"
                    disabled={installing || runningCount > 0}
                    onClick={onInstall}
                    className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                  >
                    {installing ? (
                      <Loader2 size={13} className="spin-fast" />
                    ) : (
                      <RotateCw size={13} />
                    )}
                    {isInPlace ? "Reiniciar e Atualizar" : "Instalar e Reiniciar"}
                  </button>
                ) : release ? (
                  <button
                    type="button"
                    onClick={onDownload}
                    className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
                  >
                    <Download size={13} />
                    Baixar Atualizacao
                  </button>
                ) : null}
              </>
            )}
          </div>
        </div>
      </div>
    </dialog>
  );
}
