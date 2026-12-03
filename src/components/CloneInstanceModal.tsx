import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowRight,
  Check,
  CheckCircle2,
  Copy,
  Loader2,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  CloneInstanceResult_Serialize,
  InstanceManifest_Serialize,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { createTaskId, formatBytes } from "../lib/format";
import { INSTANCE_ICON_KEYS, INSTANCE_ICON_LABELS, InstanceCrestIcon } from "./BrandIcons";
import { ErrorBanner } from "./ErrorBanner";

interface CloneInstanceModalProps {
  open: boolean;
  instanceId: string;
  instanceName: string;
  instanceIconKey: string;
  isRunning: boolean;
  onClose: () => void;
  onCloned: (manifest: InstanceManifest_Serialize) => void;
  onOpenCloned: (manifest: InstanceManifest_Serialize) => void;
}

export function CloneInstanceModal({
  open,
  instanceId,
  instanceName,
  instanceIconKey,
  isRunning,
  onClose,
  onCloned,
  onOpenCloned,
}: CloneInstanceModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);

  const [cloneName, setCloneName] = useState(`${instanceName} (Cópia)`);
  const [iconKey, setIconKey] = useState(instanceIconKey);

  // 9 granular filters (all true by default per Core contract)
  const [includeMods, setIncludeMods] = useState(true);
  const [includeConfig, setIncludeConfig] = useState(true);
  const [includeSaves, setIncludeSaves] = useState(true);
  const [includeResourcepacks, setIncludeResourcepacks] = useState(true);
  const [includeShaderpacks, setIncludeShaderpacks] = useState(true);
  const [includeDatapacks, setIncludeDatapacks] = useState(true);
  const [includeOptionsTxt, setIncludeOptionsTxt] = useState(true);
  const [includeServersDat, setIncludeServersDat] = useState(true);
  const [includeScreenshots, setIncludeScreenshots] = useState(true);

  const [taskId, setTaskId] = useState<string | null>(null);
  const [progress, setProgress] = useState<TaskProgressEvent_Serialize | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [result, setResult] = useState<CloneInstanceResult_Serialize | null>(null);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  const isBusy = taskId !== null;
  const isDone = result !== null;

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      setCloneName(`${instanceName} (Cópia)`);
      setIconKey(instanceIconKey);
      setIncludeMods(true);
      setIncludeConfig(true);
      setIncludeSaves(true);
      setIncludeResourcepacks(true);
      setIncludeShaderpacks(true);
      setIncludeDatapacks(true);
      setIncludeOptionsTxt(true);
      setIncludeServersDat(true);
      setIncludeScreenshots(true);
      setTaskId(null);
      setProgress(null);
      setCancelling(false);
      setResult(null);
      setError(null);
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open, instanceName, instanceIconKey]);

  const progressPct = useMemo(() => {
    if (!progress || !progress.total || progress.total <= 0) return null;
    const cur = progress.current ?? 0;
    return Math.min(100, Math.max(0, Math.round((cur / progress.total) * 100)));
  }, [progress]);

  const filterItems = [
    { label: "Mods", checked: includeMods, set: setIncludeMods },
    { label: "Config (config/)", checked: includeConfig, set: setIncludeConfig },
    { label: "Mundos (saves/)", checked: includeSaves, set: setIncludeSaves },
    { label: "Resource Packs", checked: includeResourcepacks, set: setIncludeResourcepacks },
    { label: "Shaders", checked: includeShaderpacks, set: setIncludeShaderpacks },
    { label: "Data Packs", checked: includeDatapacks, set: setIncludeDatapacks },
    { label: "options.txt", checked: includeOptionsTxt, set: setIncludeOptionsTxt },
    { label: "servers.dat", checked: includeServersDat, set: setIncludeServersDat },
    { label: "Capturas", checked: includeScreenshots, set: setIncludeScreenshots },
  ] as const;

  function applyPresetAll() {
    setIncludeMods(true);
    setIncludeConfig(true);
    setIncludeSaves(true);
    setIncludeResourcepacks(true);
    setIncludeShaderpacks(true);
    setIncludeDatapacks(true);
    setIncludeOptionsTxt(true);
    setIncludeServersDat(true);
    setIncludeScreenshots(true);
  }

  function applyPresetWithoutSaves() {
    setIncludeMods(true);
    setIncludeConfig(true);
    setIncludeSaves(false);
    setIncludeResourcepacks(true);
    setIncludeShaderpacks(true);
    setIncludeDatapacks(true);
    setIncludeOptionsTxt(true);
    setIncludeServersDat(true);
    setIncludeScreenshots(false);
  }

  async function handleClone() {
    if (isBusy || !cloneName.trim()) return;
    setError(null);
    setResult(null);

    const id = createTaskId("instance-clone");
    setTaskId(id);
    setProgress({
      taskId: id,
      kind: "instance_clone",
      step: "copy",
      state: "running",
      current: 0,
      total: 1,
      bytesPerSec: null,
      message: "Preparando clonagem da instância...",
    });

    try {
      const res = await api.instanceClone(
        instanceId,
        {
          name: cloneName.trim(),
          groupId: null,
          iconKey,
          includeMods,
          includeConfig,
          includeSaves,
          includeResourcepacks,
          includeShaderpacks,
          includeDatapacks,
          includeOptionsTxt,
          includeServersDat,
          includeScreenshots,
        },
        id,
        (ev) => setProgress(ev),
      );
      setResult(res);
      onCloned(res.manifest);
    } catch (err) {
      const parsed = normalizeCoreError(err);
      if (parsed.code !== "CANCELLED") {
        setError(parsed);
      }
    } finally {
      setTaskId(null);
      setProgress(null);
      setCancelling(false);
    }
  }

  async function handleCancelTask() {
    if (!taskId || cancelling) return;
    setCancelling(true);
    try {
      await api.taskCancel(taskId);
    } catch {
      // ignore
    }
  }

  function handleSafeClose() {
    if (isBusy) return;
    onClose();
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    if (isBusy) return;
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
        if (isBusy) {
          e.preventDefault();
          return;
        }
        onClose();
      }}
      onClick={handleBackdropClick}
      aria-labelledby="clone-instance-title"
      className="m-0 mx-auto my-auto w-[min(640px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet relative overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span className="flex h-8 w-8 items-center justify-center rounded-lg border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
              <Copy size={15} />
            </span>
            <div>
              <h2 id="clone-instance-title" className="text-sm font-semibold text-onyx-ink">
                Clonar Instância
              </h2>
              <p className="text-xs text-onyx-muted">Origem: {instanceName}</p>
            </div>
          </div>
          <button
            type="button"
            onClick={handleSafeClose}
            disabled={isBusy}
            aria-label="Fechar"
            className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink disabled:opacity-40"
          >
            <X size={16} />
          </button>
        </div>

        {error ? (
          <div className="px-5 pt-4">
            <ErrorBanner error={error} onDismiss={() => setError(null)} />
          </div>
        ) : null}

        {/* Body */}
        {isBusy ? (
          <div className="p-6">
            <div className="rounded-xl border border-onyx-border-strong bg-onyx-surface p-5">
              <div className="flex items-center justify-between gap-3">
                <p className="truncate text-xs font-semibold text-onyx-ink">
                  Clonando para {cloneName.trim()}
                </p>
                <Loader2 size={16} className="spin-fast shrink-0 text-onyx-accent" />
              </div>

              <div className="mt-4 space-y-2">
                <div className="flex items-center justify-between gap-2 text-xs">
                  <span className="truncate text-onyx-secondary">
                    {progress?.message ?? "Copiando arquivos..."}
                  </span>
                  <span className="font-mono-tech shrink-0 text-xs font-semibold text-onyx-accent">
                    {progressPct !== null ? `${progressPct}%` : "..."}
                  </span>
                </div>
                <div className="h-2 w-full overflow-hidden rounded-full bg-onyx-canvas">
                  <div
                    className="h-full rounded-full bg-onyx-accent transition-transform duration-150"
                    style={{
                      transformOrigin: "left",
                      transform: `scaleX(${(progressPct ?? 15) / 100})`,
                    }}
                  />
                </div>
                {progress?.current !== null &&
                progress?.current !== undefined &&
                progress?.total ? (
                  <p className="font-mono-tech text-[11px] text-onyx-muted">
                    {progress.current} / {progress.total}
                  </p>
                ) : null}
              </div>
            </div>
          </div>
        ) : isDone && result ? (
          <div className="p-6">
            <div className="rounded-xl border border-onyx-accent/35 bg-onyx-surface p-5">
              <div className="flex items-start gap-3">
                <CheckCircle2 size={20} className="mt-0.5 shrink-0 text-onyx-accent" />
                <div className="min-w-0 flex-1 space-y-2">
                  <h3 className="text-sm font-semibold text-onyx-ink">
                    Instância clonada com sucesso
                  </h3>
                  <p className="text-xs text-onyx-secondary">{result.manifest.name}</p>
                  <div className="font-mono-tech flex flex-wrap items-center gap-2 text-[11px] text-onyx-secondary">
                    <span>{result.filesCopied} arquivo(s) copiado(s)</span>
                    {result.totalBytesCopied ? (
                      <span>· {formatBytes(result.totalBytesCopied)}</span>
                    ) : null}
                  </div>
                  {result.skippedLockedFiles > 0 ? (
                    <div className="flex items-center gap-1.5 rounded-lg border border-status-warn/35 bg-status-warn/10 px-3 py-1.5 text-[11px] text-status-warn">
                      <AlertTriangle size={12} className="shrink-0" />
                      <span>
                        {result.skippedLockedFiles} arquivo(s) bloqueado(s) em uso foram ignorados.
                      </span>
                    </div>
                  ) : null}
                </div>
              </div>
            </div>
          </div>
        ) : (
          <div className="space-y-4 p-5">
            {/* Name & Emblem */}
            <div className="space-y-3">
              <label className="block space-y-1.5">
                <span className="text-xs font-medium text-onyx-secondary">
                  Nome da cópia
                </span>
                <input
                  type="text"
                  required
                  autoFocus
                  value={cloneName}
                  onChange={(e) => setCloneName(e.target.value)}
                  placeholder="Nome da nova instância"
                  className="h-9 w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                />
              </label>

              <div className="space-y-1.5">
                <span className="text-xs font-medium text-onyx-secondary">Emblema</span>
                <div className="flex flex-wrap gap-2">
                  {INSTANCE_ICON_KEYS.map((key) => (
                    <button
                      key={key}
                      type="button"
                      onClick={() => setIconKey(key)}
                      title={INSTANCE_ICON_LABELS[key]}
                      aria-label={INSTANCE_ICON_LABELS[key]}
                      className={`anim-btn flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border ${
                        iconKey === key
                          ? "border-onyx-accent bg-onyx-accent/15 text-onyx-accent"
                          : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
                      }`}
                    >
                      <InstanceCrestIcon iconKey={key} size={15} />
                    </button>
                  ))}
                </div>
              </div>
            </div>

            {/* Granular content selection */}
            <div className="space-y-2.5">
              <div className="flex items-center justify-between gap-2">
                <p className="text-xs font-medium text-onyx-secondary">
                  O que copiar para a nova instância
                </p>
                <div className="flex items-center gap-3 text-[11px]">
                  <button
                    type="button"
                    onClick={applyPresetAll}
                    className="cursor-pointer text-onyx-secondary hover:text-onyx-accent"
                  >
                    Tudo
                  </button>
                  <button
                    type="button"
                    onClick={applyPresetWithoutSaves}
                    className="cursor-pointer text-onyx-secondary hover:text-onyx-accent"
                  >
                    Sem mundos
                  </button>
                </div>
              </div>

              {isRunning ? (
                <p className="text-[11px] text-status-warn">
                  Instancia em execucao: arquivos bloqueados (ex.: session.lock) serao ignorados automaticamente.
                </p>
              ) : null}

              <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                {filterItems.map((item) => (
                  <label
                    key={item.label}
                    className={`flex cursor-pointer items-center gap-2 rounded-lg border px-2.5 py-2 text-xs transition-colors ${
                      item.checked
                        ? "border-onyx-accent/45 bg-onyx-accent/10 text-onyx-ink"
                        : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
                    }`}
                  >
                    <span
                      className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${
                        item.checked
                          ? "border-onyx-accent bg-onyx-accent text-onyx-on-accent"
                          : "border-onyx-border-strong bg-onyx-canvas"
                      }`}
                    >
                      {item.checked ? <Check size={11} strokeWidth={2.6} /> : null}
                    </span>
                    <input
                      type="checkbox"
                      checked={item.checked}
                      onChange={(e) => item.set(e.target.checked)}
                      className="sr-only"
                    />
                    <span className="truncate">{item.label}</span>
                  </label>
                ))}
              </div>
            </div>
          </div>
        )}

        {/* Footer */}
        <div className="flex items-center justify-end gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
          {isBusy ? (
            <button
              type="button"
              onClick={handleCancelTask}
              disabled={cancelling}
              className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-status-danger/40 bg-status-danger/12 px-3.5 py-2 text-xs font-medium text-status-danger hover:bg-status-danger/20 disabled:opacity-50"
            >
              {cancelling ? <Loader2 size={12} className="spin-fast" /> : <X size={13} />}
              {cancelling ? "Cancelando e revertendo..." : "Cancelar"}
            </button>
          ) : isDone && result ? (
            <>
              <button
                type="button"
                onClick={onClose}
                className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink"
              >
                Fechar
              </button>
              <button
                type="button"
                onClick={() => {
                  onOpenCloned(result.manifest);
                  onClose();
                }}
                className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
              >
                <span>Abrir cópia</span>
                <ArrowRight size={13} />
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                onClick={handleSafeClose}
                className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink"
              >
                Cancelar
              </button>
              <button
                type="button"
                onClick={handleClone}
                disabled={!cloneName.trim()}
                className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
              >
                <Copy size={13} />
                <span>Clonar Instância</span>
              </button>
            </>
          )}
        </div>
      </div>
    </dialog>
  );
}
