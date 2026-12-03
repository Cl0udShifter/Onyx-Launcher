import { useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  CheckCircle2,
  FileArchive,
  Flame,
  Loader2,
  Package,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  CurseforgeExportModpackResult,
  InstanceExportZipResult,
  MrpackExportResult,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { createTaskId, formatBytes } from "../lib/format";
import { ErrorBanner } from "./ErrorBanner";

interface ExportInstanceModalProps {
  open: boolean;
  instanceId: string;
  instanceName: string;
  isRunning: boolean;
  onClose: () => void;
  onNotify: (title: string, msg?: string) => void;
}

type ExportFormat = "zip" | "mrpack" | "curseforge";

export function ExportInstanceModal({
  open,
  instanceId,
  instanceName,
  isRunning,
  onClose,
  onNotify,
}: ExportInstanceModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);

  const [format, setFormat] = useState<ExportFormat>("zip");
  const [error, setError] = useState<ParsedCoreError | null>(null);

  // Onyx .zip filter options
  const [includeMods, setIncludeMods] = useState(true);
  const [includeConfig, setIncludeConfig] = useState(true);
  const [includeResourcepacks, setIncludeResourcepacks] = useState(true);
  const [includeShaderpacks, setIncludeShaderpacks] = useState(true);
  const [includeDatapacks, setIncludeDatapacks] = useState(true);
  const [includeOptionsTxt, setIncludeOptionsTxt] = useState(true);
  const [includeServersDat, setIncludeServersDat] = useState(true);
  const [includeSaves, setIncludeSaves] = useState(false);
  const [includeScreenshots, setIncludeScreenshots] = useState(false);
  const [includeLogs, setIncludeLogs] = useState(false);

  // Modrinth .mrpack & CurseForge .zip metadata
  const [mrpackVersion, setMrpackVersion] = useState("1.0.0");
  const [mrpackSummary, setMrpackSummary] = useState("");
  const [cfAuthor, setCfAuthor] = useState("");

  // Task progress & results
  const [taskId, setTaskId] = useState<string | null>(null);
  const [progress, setProgress] = useState<TaskProgressEvent_Serialize | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [zipResult, setZipResult] = useState<InstanceExportZipResult | null>(null);
  const [mrpackResult, setMrpackResult] = useState<MrpackExportResult | null>(null);
  const [cfResult, setCfResult] = useState<CurseforgeExportModpackResult | null>(null);

  const isBusy = taskId !== null;
  const isDone = zipResult !== null || mrpackResult !== null || cfResult !== null;

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      setError(null);
      setZipResult(null);
      setMrpackResult(null);
      setCfResult(null);
      setTaskId(null);
      setProgress(null);
      setCancelling(false);
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open]);

  const progressPct = useMemo(() => {
    if (!progress || !progress.total || progress.total <= 0) return null;
    const cur = progress.current ?? 0;
    return Math.min(100, Math.max(0, Math.round((cur / progress.total) * 100)));
  }, [progress]);

  const filterItems = [
    { label: "Mods", checked: includeMods, set: setIncludeMods },
    { label: "Config (config/)", checked: includeConfig, set: setIncludeConfig },
    { label: "Resource Packs", checked: includeResourcepacks, set: setIncludeResourcepacks },
    { label: "Shaders", checked: includeShaderpacks, set: setIncludeShaderpacks },
    { label: "Data Packs", checked: includeDatapacks, set: setIncludeDatapacks },
    { label: "options.txt", checked: includeOptionsTxt, set: setIncludeOptionsTxt },
    { label: "servers.dat", checked: includeServersDat, set: setIncludeServersDat },
    { label: "Mundos (saves/)", checked: includeSaves, set: setIncludeSaves },
    { label: "Capturas", checked: includeScreenshots, set: setIncludeScreenshots },
    { label: "Logs", checked: includeLogs, set: setIncludeLogs },
  ] as const;

  function applyDefaultFilters() {
    setIncludeMods(true);
    setIncludeConfig(true);
    setIncludeResourcepacks(true);
    setIncludeShaderpacks(true);
    setIncludeDatapacks(true);
    setIncludeOptionsTxt(true);
    setIncludeServersDat(true);
    setIncludeSaves(false);
    setIncludeScreenshots(false);
    setIncludeLogs(false);
  }

  function applyAllFilters() {
    setIncludeMods(true);
    setIncludeConfig(true);
    setIncludeResourcepacks(true);
    setIncludeShaderpacks(true);
    setIncludeDatapacks(true);
    setIncludeOptionsTxt(true);
    setIncludeServersDat(true);
    setIncludeSaves(true);
    setIncludeScreenshots(true);
    setIncludeLogs(true);
  }

  async function handleExport() {
    if (isBusy) return;
    if ((format === "zip" || format === "curseforge") && isRunning) return;
    setError(null);
    setZipResult(null);
    setMrpackResult(null);
    setCfResult(null);

    if (format === "zip") {
      const outputPath = await api.pickSaveZipPath(`${instanceName.trim() || "instance"}-onyx`);
      if (!outputPath) return;

      const id = createTaskId("zip-export");
      setTaskId(id);
      setProgress({
        taskId: id,
        kind: "instance_export",
        step: "scan",
        state: "running",
        current: 0,
        total: 1,
        bytesPerSec: null,
        message: "Coletando arquivos selecionados...",
      });
      try {
        const res = await api.instanceExportZip(
          instanceId,
          {
            outputPath,
            includeMods,
            includeConfig,
            includeResourcepacks,
            includeShaderpacks,
            includeDatapacks,
            includeSaves,
            includeScreenshots,
            includeOptionsTxt,
            includeServersDat,
            includeLogs,
            excludePaths: null,
          },
          id,
          (ev) => setProgress(ev),
        );
        setZipResult(res);
        onNotify("Instância exportada", `${res.filesPacked} arquivo(s) empacotado(s).`);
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
      return;
    }

    if (format === "curseforge") {
      const defaultName = `${instanceName.trim() || "modpack"}-${mrpackVersion.trim() || "1.0.0"}-curseforge`;
      const outputPath = await api.pickSaveZipPath(defaultName);
      if (!outputPath) return;

      const id = createTaskId("cf-export");
      setTaskId(id);
      setProgress({
        taskId: id,
        kind: "curseforge_export",
        step: "fingerprint",
        state: "running",
        current: 0,
        total: 1,
        bytesPerSec: null,
        message: "Calculando fingerprints Murmur2 na CurseForge...",
      });
      try {
        const res = await api.curseforgeExportModpack(
          instanceId,
          {
            outputPath,
            name: instanceName.trim() || "Modpack",
            version: mrpackVersion.trim() || "1.0.0",
            author: cfAuthor.trim() || null,
            includePaths: null,
            excludePaths: null,
          },
          id,
          (ev) => setProgress(ev),
        );
        setCfResult(res);
        onNotify(
          "Modpack CurseForge exportado",
          `${res.indexedFilesCount} indexado(s) no manifest.json.`,
        );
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
      return;
    }

    const defaultName = `${instanceName.trim() || "modpack"}-${mrpackVersion.trim() || "1.0.0"}`;
    const outputPath = await api.pickSaveMrpackPath(defaultName);
    if (!outputPath) return;

    const id = createTaskId("mrpack-export");
    setTaskId(id);
    setProgress({
      taskId: id,
      kind: "mrpack_export",
      step: "hash",
      state: "running",
      current: 0,
      total: 1,
      bytesPerSec: null,
      message: "Resolvendo arquivos no Modrinth...",
    });
    try {
      const res = await api.mrpackExportInstance(
        instanceId,
        {
          outputPath,
          name: instanceName.trim() || "Modpack",
          versionId: mrpackVersion.trim() || "1.0.0",
          summary: mrpackSummary.trim() || null,
          includePaths: null,
          excludePaths: null,
        },
        id,
        (ev) => setProgress(ev),
      );
      setMrpackResult(res);
      onNotify("Modpack exportado", `${res.indexedFilesCount} indexado(s) no .mrpack.`);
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
      aria-labelledby="export-instance-title"
      className="m-0 mx-auto my-auto w-[min(680px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet relative overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span className="flex h-8 w-8 items-center justify-center rounded-lg border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
              <FileArchive size={16} />
            </span>
            <div>
              <h2 id="export-instance-title" className="text-sm font-semibold text-onyx-ink">
                Exportar Instância
              </h2>
              <p className="text-xs text-onyx-muted">{instanceName}</p>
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
                <p className="text-xs font-semibold text-onyx-ink">
                  {format === "zip"
                    ? "Exportando backup Onyx (.zip)"
                    : format === "curseforge"
                      ? "Exportando modpack CurseForge (.zip)"
                      : "Exportando modpack (.mrpack)"}
                </p>
                <Loader2 size={16} className="spin-fast text-onyx-accent" />
              </div>

              <div className="mt-4 space-y-2">
                <div className="flex items-center justify-between gap-2 text-xs">
                  <span className="truncate text-onyx-secondary">
                    {progress?.message ?? "Empacotando arquivos..."}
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
              </div>
            </div>
          </div>
        ) : isDone ? (
          <div className="p-6">
            <div className="rounded-xl border border-onyx-accent/35 bg-onyx-surface p-5">
              <div className="flex items-start gap-3">
                <CheckCircle2 size={20} className="mt-0.5 shrink-0 text-onyx-accent" />
                <div className="min-w-0 flex-1 space-y-2">
                  <h3 className="text-sm font-semibold text-onyx-ink">
                    Exportação concluída
                  </h3>
                  <p className="font-mono-tech break-all rounded-lg border border-onyx-border bg-onyx-canvas px-3 py-2 text-[11px] text-onyx-ink">
                    {zipResult?.outputPath ?? mrpackResult?.outputPath ?? cfResult?.outputPath}
                  </p>
                  <div className="font-mono-tech flex flex-wrap items-center gap-2 text-[11px] text-onyx-secondary">
                    {zipResult ? (
                      <>
                        <span>{zipResult.filesPacked} arquivo(s)</span>
                        {zipResult.totalSizeBytes ? (
                          <span>· {formatBytes(zipResult.totalSizeBytes)}</span>
                        ) : null}
                      </>
                    ) : mrpackResult ? (
                      <>
                        <span>{mrpackResult.indexedFilesCount} indexados</span>
                        <span>· {mrpackResult.overridesFilesCount} overrides</span>
                        {mrpackResult.totalSizeBytes ? (
                          <span>· {formatBytes(mrpackResult.totalSizeBytes)}</span>
                        ) : null}
                      </>
                    ) : cfResult ? (
                      <>
                        <span>{cfResult.indexedFilesCount} indexados</span>
                        <span>· {cfResult.overridesFilesCount} overrides</span>
                        {cfResult.totalSizeBytes ? (
                          <span>· {formatBytes(cfResult.totalSizeBytes)}</span>
                        ) : null}
                      </>
                    ) : null}
                  </div>
                </div>
              </div>
            </div>
          </div>
        ) : (
          <div className="space-y-5 p-5">
            {/* Format choice */}
            <div className="space-y-2">
              <p className="text-xs font-medium text-onyx-secondary">Formato de exportação</p>
              <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
                <button
                  type="button"
                  onClick={() => setFormat("zip")}
                  className={`flex cursor-pointer items-start gap-2.5 rounded-xl border p-3.5 text-left transition-colors ${
                    format === "zip"
                      ? "border-onyx-accent bg-onyx-accent/10"
                      : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
                  }`}
                >
                  <FileArchive
                    size={16}
                    className={`mt-0.5 shrink-0 ${
                      format === "zip" ? "text-onyx-accent" : "text-onyx-muted"
                    }`}
                  />
                  <div>
                    <p className="text-xs font-semibold text-onyx-ink">Onyx (.zip)</p>
                    <p className="mt-0.5 text-[11px] text-onyx-muted">
                      Backup portável com filtro de pastas.
                    </p>
                  </div>
                </button>

                <button
                  type="button"
                  onClick={() => setFormat("mrpack")}
                  className={`flex cursor-pointer items-start gap-2.5 rounded-xl border p-3.5 text-left transition-colors ${
                    format === "mrpack"
                      ? "border-onyx-accent bg-onyx-accent/10"
                      : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
                  }`}
                >
                  <Package
                    size={16}
                    className={`mt-0.5 shrink-0 ${
                      format === "mrpack" ? "text-onyx-accent" : "text-onyx-muted"
                    }`}
                  />
                  <div>
                    <p className="text-xs font-semibold text-onyx-ink">Modrinth (.mrpack)</p>
                    <p className="mt-0.5 text-[11px] text-onyx-muted">
                      Pacote indexado para o Modrinth.
                    </p>
                  </div>
                </button>

                <button
                  type="button"
                  onClick={() => setFormat("curseforge")}
                  className={`flex cursor-pointer items-start gap-2.5 rounded-xl border p-3.5 text-left transition-colors ${
                    format === "curseforge"
                      ? "border-onyx-accent bg-onyx-accent/10"
                      : "border-onyx-border bg-onyx-surface hover:border-onyx-border-strong"
                  }`}
                >
                  <Flame
                    size={16}
                    className={`mt-0.5 shrink-0 ${
                      format === "curseforge" ? "text-onyx-accent" : "text-onyx-muted"
                    }`}
                  />
                  <div>
                    <p className="text-xs font-semibold text-onyx-ink">CurseForge (.zip)</p>
                    <p className="mt-0.5 text-[11px] text-onyx-muted">
                      Modpack com manifest.json e modlist.
                    </p>
                  </div>
                </button>
              </div>
            </div>

            {format === "zip" ? (
              <div className="space-y-2.5">
                <div className="flex items-center justify-between gap-2">
                  <p className="text-xs font-medium text-onyx-secondary">
                    O que incluir no arquivo
                  </p>
                  <div className="flex items-center gap-3 text-[11px]">
                    <button
                      type="button"
                      onClick={applyDefaultFilters}
                      className="cursor-pointer text-onyx-secondary hover:text-onyx-accent"
                    >
                      Padrão
                    </button>
                    <button
                      type="button"
                      onClick={applyAllFilters}
                      className="cursor-pointer text-onyx-secondary hover:text-onyx-accent"
                    >
                      Marcar tudo
                    </button>
                  </div>
                </div>

                {isRunning ? (
                  <p className="text-xs text-status-warn">
                    Feche a instância antes de exportar um arquivo .zip.
                  </p>
                ) : null}

                <div className="grid grid-cols-2 gap-2">
                  {filterItems.map((item) => (
                    <label
                      key={item.label}
                      className={`flex cursor-pointer items-center gap-2.5 rounded-lg border px-3 py-2 text-xs transition-colors ${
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
            ) : format === "curseforge" ? (
              <div className="space-y-3">
                {isRunning ? (
                  <p className="text-xs text-status-warn">
                    Feche a instância antes de exportar um modpack CurseForge.
                  </p>
                ) : null}
                <div className="space-y-1.5">
                  <label className="text-xs font-medium text-onyx-secondary">
                    Versão do modpack
                  </label>
                  <input
                    type="text"
                    value={mrpackVersion}
                    onChange={(e) => setMrpackVersion(e.target.value)}
                    placeholder="1.0.0"
                    className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                  />
                </div>
                <div className="space-y-1.5">
                  <label className="text-xs font-medium text-onyx-secondary">
                    Autor (opcional)
                  </label>
                  <input
                    type="text"
                    value={cfAuthor}
                    onChange={(e) => setCfAuthor(e.target.value)}
                    placeholder="Nome do autor no manifest.json"
                    className="h-9 w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                  />
                </div>
              </div>
            ) : (
              <div className="space-y-3">
                <div className="space-y-1.5">
                  <label className="text-xs font-medium text-onyx-secondary">
                    Versão do modpack
                  </label>
                  <input
                    type="text"
                    value={mrpackVersion}
                    onChange={(e) => setMrpackVersion(e.target.value)}
                    placeholder="1.0.0"
                    className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                  />
                </div>
                <div className="space-y-1.5">
                  <label className="text-xs font-medium text-onyx-secondary">
                    Resumo (opcional)
                  </label>
                  <input
                    type="text"
                    value={mrpackSummary}
                    onChange={(e) => setMrpackSummary(e.target.value)}
                    placeholder="Descrição curta do pacote"
                    className="h-9 w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                  />
                </div>
              </div>
            )}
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
              {cancelling ? "Cancelando..." : "Cancelar"}
            </button>
          ) : isDone ? (
            <button
              type="button"
              onClick={onClose}
              className="anim-btn cursor-pointer rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
            >
              Concluir
            </button>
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
                onClick={handleExport}
                disabled={(format === "zip" || format === "curseforge") && isRunning}
                className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
              >
                <FileArchive size={13} />
                <span>
                  {format === "zip"
                    ? "Exportar .zip"
                    : format === "curseforge"
                      ? "Exportar CurseForge (.zip)"
                      : "Exportar .mrpack"}
                </span>
              </button>
            </>
          )}
        </div>
      </div>
    </dialog>
  );
}
