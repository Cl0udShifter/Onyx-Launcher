import { useEffect, useState } from "react";
import {
  CheckCircle2,
  Cpu,
  Download,
  FolderSearch,
  Loader2,
  RefreshCw,
  ShieldAlert,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type { JavaInstallation, TaskProgressEvent_Serialize } from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { createTaskId } from "../lib/format";
import { ErrorBanner } from "../components/ErrorBanner";

interface JavaScreenProps {
  onNotify: (title: string, message?: string) => void;
  requestedMajor?: number | null;
  onClearRequestedMajor?: () => void;
}

const MANAGED_MAJORS = [
  { major: 21, label: "Java 21 LTS", desc: "Minecraft 1.20.5+ e 1.21.x" },
  { major: 17, label: "Java 17 LTS", desc: "Minecraft 1.18 a 1.20.4" },
  { major: 8, label: "Java 8 LTS", desc: "Minecraft 1.6 a 1.16.5" },
];

export function JavaScreen({
  onNotify,
  requestedMajor,
  onClearRequestedMajor,
}: JavaScreenProps) {
  const [javas, setJavas] = useState<JavaInstallation[]>([]);
  const [loading, setLoading] = useState(true);
  const [customPath, setCustomPath] = useState("");
  const [validating, setValidating] = useState(false);
  const [installingMajor, setInstallingMajor] = useState<number | null>(null);
  const [installTaskId, setInstallTaskId] = useState<string | null>(null);
  const [progress, setProgress] = useState<TaskProgressEvent_Serialize | null>(null);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  async function detectAll() {
    setLoading(true);
    setError(null);
    try {
      const list = await api.javaDetectAll();
      setJavas(list);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    detectAll();
  }, []);

  useEffect(() => {
    if (requestedMajor) {
      handleInstallManaged(requestedMajor);
      onClearRequestedMajor?.();
    }
  }, [requestedMajor]);

  async function handleValidatePath(e: React.FormEvent) {
    e.preventDefault();
    if (!customPath.trim()) return;
    setValidating(true);
    setError(null);
    try {
      const valid = await api.javaValidatePath(customPath.trim());
      setJavas((prev) => [valid, ...prev.filter((j) => j.path !== valid.path)]);
      setCustomPath("");
      onNotify("Java validado", `${valid.vendor} ${valid.version} (${valid.arch})`);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setValidating(false);
    }
  }

  async function handleInstallManaged(major: number) {
    const taskId = createTaskId(`java_${major}`);
    setInstallingMajor(major);
    setInstallTaskId(taskId);
    setProgress(null);
    setError(null);
    try {
      const installed = await api.javaInstallRuntime(major, taskId, (ev) => setProgress(ev));
      setJavas((prev) => [installed, ...prev.filter((j) => j.path !== installed.path)]);
      onNotify(`Java ${major} instalado`, installed.version);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setInstallingMajor(null);
      setInstallTaskId(null);
      setProgress(null);
    }
  }

  async function handleCancelInstall() {
    if (!installTaskId) return;
    await api.taskCancel(installTaskId);
  }

  return (
    <div className="space-y-6 p-6">
      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {/* Managed Runtime Installer */}
      <section className="space-y-3">
        <div className="flex items-center justify-between">
          <div>
            <h2 className="text-xs font-semibold text-onyx-secondary">
              Instalacao Gerenciada (Eclipse Temurin)
            </h2>
            <p className="text-[11px] text-onyx-muted">
              Baixado e isolado automaticamente na pasta de dados do Onyx Launcher.
            </p>
          </div>
          <button
            type="button"
            onClick={detectAll}
            disabled={loading}
            className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-ink hover:border-onyx-border-strong"
          >
            <RefreshCw size={13} className={loading ? "spin-fast" : ""} />
            Detectar Novamente
          </button>
        </div>

        <div className="grid grid-cols-1 gap-3.5 md:grid-cols-3">
          {MANAGED_MAJORS.map((item) => {
            const hasMajor = javas.some((j) => j.major === item.major && j.isValid);
            const busy = installingMajor === item.major;
            return (
              <div
                key={item.major}
                className="onyx-facet flex flex-col justify-between gap-3 rounded-xl border border-onyx-border bg-onyx-surface p-4"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="flex items-center gap-2.5">
                    <span className="font-mono-tech flex h-9 w-9 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-xs font-bold text-onyx-accent">
                      J{item.major}
                    </span>
                    <div>
                      <div className="text-sm font-semibold text-onyx-ink">{item.label}</div>
                      <div className="text-[11px] text-onyx-muted">{item.desc}</div>
                    </div>
                  </div>
                  {hasMajor ? (
                    <span className="inline-flex items-center gap-1 rounded-md border border-onyx-accent/35 bg-onyx-accent/14 px-2 py-0.5 text-[10px] font-medium text-onyx-accent">
                      <CheckCircle2 size={11} />
                      Pronto
                    </span>
                  ) : null}
                </div>

                {busy && progress ? (
                  <div className="space-y-1.5">
                    <div className="flex items-center justify-between text-[11px]">
                      <span className="truncate text-onyx-secondary">{progress.message}</span>
                      <button
                        type="button"
                        onClick={handleCancelInstall}
                        className="cursor-pointer text-status-danger hover:underline"
                      >
                        <X size={13} />
                      </button>
                    </div>
                    <div className="h-1.5 overflow-hidden rounded-full bg-onyx-canvas">
                      <div
                        className="h-full bg-onyx-accent transition-transform duration-200"
                        style={{
                          width: "100%",
                          transform: `translateX(${(progress.current ?? 20) - 100}%)`,
                        }}
                      />
                    </div>
                  </div>
                ) : (
                  <button
                    type="button"
                    disabled={installingMajor !== null}
                    onClick={() => handleInstallManaged(item.major)}
                    className="anim-btn inline-flex h-8 w-full cursor-pointer items-center justify-center gap-1.5 rounded-lg border border-onyx-border-strong bg-onyx-raised text-xs font-medium text-onyx-ink hover:border-onyx-accent/50 hover:text-onyx-accent disabled:opacity-50"
                  >
                    {busy ? <Loader2 size={13} className="spin-fast" /> : <Download size={13} />}
                    {hasMajor ? `Reinstalar Java ${item.major}` : `Instalar Java ${item.major}`}
                  </button>
                )}
              </div>
            );
          })}
        </div>
      </section>

      {/* Manual Validation */}
      <form
        onSubmit={handleValidatePath}
        className="onyx-facet flex flex-wrap items-center gap-2.5 rounded-xl border border-onyx-border bg-onyx-surface p-3.5"
      >
        <FolderSearch size={15} className="shrink-0 text-onyx-accent" />
        <input
          type="text"
          value={customPath}
          onChange={(e) => setCustomPath(e.target.value)}
          placeholder="Validar binario manual (ex.: C:\Program Files\Java\jdk-21\bin\javaw.exe)"
          className="font-mono-tech min-w-[240px] flex-1 rounded-lg border border-onyx-border bg-onyx-canvas px-3 py-1.5 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
        />
        <button
          type="submit"
          disabled={validating || !customPath.trim()}
          className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
        >
          {validating ? <Loader2 size={13} className="spin-fast" /> : null}
          Validar Caminho
        </button>
      </form>

      {/* Detected Installations */}
      <section className="space-y-3">
        <h2 className="text-xs font-semibold text-onyx-secondary">
          Instalacoes Detectadas ({javas.length})
        </h2>
        {loading ? (
          <div className="space-y-2.5">
            {[0, 1, 2].map((k) => (
              <div
                key={k}
                className="h-16 rounded-xl border border-onyx-border bg-onyx-surface/70 opacity-60"
              />
            ))}
          </div>
        ) : javas.length === 0 ? (
          <div className="rounded-xl border border-onyx-border bg-onyx-surface p-8 text-center">
            <Cpu size={24} className="mx-auto text-onyx-muted" />
            <p className="mt-2 text-xs font-medium text-onyx-ink">
              Nenhum runtime Java detectado no sistema
            </p>
            <p className="mt-1 text-[11px] text-onyx-muted">
              Use os botoes acima para instalar Eclipse Temurin 21, 17 ou 8 automaticamente.
            </p>
          </div>
        ) : (
          <div className="space-y-2.5">
            {javas.map((j) => (
              <div
                key={j.path}
                className="onyx-facet flex flex-wrap items-center justify-between gap-3 rounded-xl border border-onyx-border bg-onyx-surface px-4 py-3"
              >
                <div className="flex min-w-0 items-center gap-3">
                  <span className="font-mono-tech flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-xs font-bold text-onyx-ink">
                    {j.major}
                  </span>
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-xs font-semibold text-onyx-ink">
                        {j.vendor} {j.version}
                      </span>
                      <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                        {j.arch}
                      </span>
                      <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] uppercase text-onyx-muted">
                        {j.source}
                      </span>
                    </div>
                    <div className="font-mono-tech mt-0.5 truncate text-[11px] text-onyx-muted">
                      {j.path}
                    </div>
                  </div>
                </div>
                {j.isValid ? (
                  <span className="inline-flex items-center gap-1 rounded-md border border-onyx-accent/35 bg-onyx-accent/14 px-2 py-1 text-[11px] font-medium text-onyx-accent">
                    <CheckCircle2 size={12} />
                    Valido
                  </span>
                ) : (
                  <span className="inline-flex items-center gap-1 rounded-md border border-status-danger/35 bg-status-danger/14 px-2 py-1 text-[11px] font-medium text-status-danger">
                    <ShieldAlert size={12} />
                    Invalido
                  </span>
                )}
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
