import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertOctagon,
  AlertTriangle,
  Bug,
  Copy,
  Download,
  Info,
  Search,
  Terminal,
  Trash2,
} from "lucide-react";
import { api, type CrashReportSummary } from "../lib/api";
import type {
  InstanceSummary_Serialize,
  LogEntry_Serialize,
  LogLevel,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { formatLogTime } from "../lib/format";
import { ErrorBanner } from "../components/ErrorBanner";
import { LaunchButton } from "../components/LaunchButton";

interface ConsoleScreenProps {
  instances: InstanceSummary_Serialize[];
  selectedInstanceId: string | null;
  onSelectInstance: (id: string) => void;
  logsByInstance: Record<string, LogEntry_Serialize[]>;
  crashByInstance: Record<string, CrashReportSummary | null | undefined>;
  onClearLogs: (instanceId: string) => void;
  onLaunch: (id: string) => void;
  onStop: (id: string) => void;
  onNotify: (title: string, message?: string) => void;
}

const LEVELS: { id: LogLevel; label: string; color: string }[] = [
  { id: "launcher", label: "LAUNCHER", color: "#818CF8" },
  { id: "info", label: "INFO", color: "#A2A2B8" },
  { id: "warn", label: "WARN", color: "#F59E0B" },
  { id: "error", label: "ERROR", color: "#EF4444" },
  { id: "fatal", label: "FATAL", color: "#EF4444" },
  { id: "debug", label: "DEBUG", color: "#6E6E85" },
  { id: "trace", label: "TRACE", color: "#6E6E85" },
];

export function ConsoleScreen({
  instances,
  selectedInstanceId,
  onSelectInstance,
  logsByInstance,
  crashByInstance,
  onClearLogs,
  onLaunch,
  onStop,
  onNotify,
}: ConsoleScreenProps) {
  const activeId = selectedInstanceId ?? instances[0]?.id ?? "";
  const activeInstance = instances.find((i) => i.id === activeId) ?? null;
  const [enabledLevels, setEnabledLevels] = useState<Set<LogLevel>>(
    new Set(["launcher", "info", "warn", "error", "fatal"]),
  );
  const [search, setSearch] = useState("");
  const [autoScroll, setAutoScroll] = useState(true);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const viewportRef = useRef<HTMLDivElement>(null);

  const rawLogs = activeId ? (logsByInstance[activeId] ?? []) : [];
  const crash = activeId ? crashByInstance[activeId] : null;

  const filteredLogs = useMemo(() => {
    const q = search.trim().toLowerCase();
    return rawLogs.filter((entry) => {
      if (!enabledLevels.has(entry.level)) return false;
      if (!q) return true;
      return (
        entry.message.toLowerCase().includes(q) ||
        (entry.thread?.toLowerCase().includes(q) ?? false) ||
        (entry.logger?.toLowerCase().includes(q) ?? false)
      );
    });
  }, [rawLogs, enabledLevels, search]);

  useEffect(() => {
    if (autoScroll && viewportRef.current) {
      viewportRef.current.scrollTop = viewportRef.current.scrollHeight;
    }
  }, [filteredLogs.length, autoScroll]);

  function toggleLevel(level: LogLevel) {
    setEnabledLevels((prev) => {
      const next = new Set(prev);
      if (next.has(level)) next.delete(level);
      else next.add(level);
      return next;
    });
  }

  async function handleExportAnonymized() {
    if (!activeId) return;
    setError(null);
    try {
      const text = await api.launchExportAnonymizedLog(activeId);
      await navigator.clipboard.writeText(text);
      onNotify("Log anonimizado copiado", "Tokens, sessoes e UUIDs foram censurados pelo Core.");
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  async function handleCopyFiltered() {
    try {
      const text = filteredLogs
        .map(
          (l) =>
            `[${formatLogTime(l.timestampUtc)}] [${l.level.toUpperCase()}] ${l.thread ? `[${l.thread}] ` : ""}${l.message}`,
        )
        .join("\n");
      await navigator.clipboard.writeText(text);
      onNotify("Logs copiados", `${filteredLogs.length} linhas enviadas para a area de transferencia.`);
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  return (
    <div className="flex h-full flex-col gap-4 p-6">
      {/* Toolbar */}
      <div className="onyx-facet flex flex-wrap items-center justify-between gap-3 rounded-xl border border-onyx-border bg-onyx-surface p-3.5">
        <div className="flex flex-wrap items-center gap-2.5">
          <select
            value={activeId}
            onChange={(e) => onSelectInstance(e.target.value)}
            aria-label="Selecionar instancia no console"
            className="h-9 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs font-medium text-onyx-ink focus:border-onyx-accent focus:outline-none"
          >
            {instances.length === 0 ? (
              <option value="">Sem instancias</option>
            ) : (
              instances.map((i) => (
                <option key={i.id} value={i.id} className="bg-onyx-dock">
                  {i.name} ({i.minecraftVersion})
                </option>
              ))
            )}
          </select>

          {activeInstance ? (
            <LaunchButton
              compact
              runState={activeInstance.runState}
              onLaunch={() => onLaunch(activeInstance.id)}
              onStop={() => onStop(activeInstance.id)}
            />
          ) : null}

          <div className="relative">
            <Search
              size={13}
              className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-onyx-muted"
            />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Filtrar linhas..."
              className="h-8 w-52 rounded-lg border border-onyx-border bg-onyx-canvas pl-8 pr-2.5 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
            />
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <label className="mr-1 flex cursor-pointer items-center gap-1.5 text-xs text-onyx-secondary">
            <input
              type="checkbox"
              checked={autoScroll}
              onChange={(e) => setAutoScroll(e.target.checked)}
            />
            Auto-scroll
          </label>
          <button
            type="button"
            onClick={handleCopyFiltered}
            disabled={filteredLogs.length === 0}
            className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-secondary hover:text-onyx-ink disabled:opacity-40"
          >
            <Copy size={13} />
            Copiar
          </button>
          <button
            type="button"
            onClick={handleExportAnonymized}
            disabled={!activeId}
            className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-accent/40 bg-onyx-accent/14 px-2.5 text-xs font-medium text-onyx-accent hover:bg-onyx-accent/25 disabled:opacity-40"
          >
            <Download size={13} />
            Exportar Anonimizado
          </button>
          <button
            type="button"
            onClick={() => (activeId ? onClearLogs(activeId) : undefined)}
            disabled={rawLogs.length === 0}
            aria-label="Limpar console"
            className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-status-danger disabled:opacity-40"
          >
            <Trash2 size={13} />
          </button>
        </div>
      </div>

      {/* Level Filter Chips */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5">
          {LEVELS.map((lv) => {
            const active = enabledLevels.has(lv.id);
            return (
              <button
                key={lv.id}
                type="button"
                onClick={() => toggleLevel(lv.id)}
                className={`anim-btn font-mono-tech inline-flex cursor-pointer items-center gap-1.5 rounded-md border px-2 py-1 text-[10px] font-medium ${
                  active
                    ? "border-onyx-border-strong bg-onyx-raised text-onyx-ink"
                    : "border-onyx-border bg-onyx-surface text-onyx-muted opacity-60"
                }`}
              >
                {lv.id === "fatal" || lv.id === "error" ? (
                  <AlertOctagon size={11} style={{ color: lv.color }} />
                ) : lv.id === "warn" ? (
                  <AlertTriangle size={11} style={{ color: lv.color }} />
                ) : lv.id === "debug" || lv.id === "trace" ? (
                  <Bug size={11} style={{ color: lv.color }} />
                ) : (
                  <Info size={11} style={{ color: lv.color }} />
                )}
                {lv.label}
              </button>
            );
          })}
        </div>
        <span className="font-mono-tech text-[11px] text-onyx-muted">
          {filteredLogs.length} / {rawLogs.length} linhas
        </span>
      </div>

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {/* Crash Report Summary Banner */}
      {crash || activeInstance?.runState === "crashed" ? (
        <div className="stagger-in flex items-start gap-3 rounded-xl border border-status-danger/45 bg-status-danger/10 p-3.5 text-xs">
          <AlertOctagon size={17} className="mt-0.5 shrink-0 text-status-danger" />
          <div className="min-w-0 space-y-0.5">
            <div className="font-semibold text-onyx-ink">
              Instancia encerrada com erro{" "}
              {crash?.exitCode !== null && crash?.exitCode !== undefined
                ? `(exit code ${crash.exitCode})`
                : ""}
            </div>
            <p className="text-onyx-secondary">
              {crash?.summaryLine ??
                "Verifique as linhas FATAL/ERROR abaixo ou exporte o log anonimizado para diagnostico."}
            </p>
            {crash?.latestCrashReportPath ? (
              <p className="font-mono-tech text-[11px] text-onyx-muted">
                Crash report: {crash.latestCrashReportPath}
              </p>
            ) : null}
          </div>
        </div>
      ) : null}

      {/* Monospace Log Viewport (no per-line animations for 60fps streaming) */}
      <div
        ref={viewportRef}
        className="font-mono-tech flex-1 overflow-y-auto rounded-xl border border-onyx-border bg-onyx-console p-4 text-xs leading-relaxed"
      >
        {filteredLogs.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center text-center text-onyx-muted">
            <Terminal size={24} className="mb-2 opacity-60" />
            <p className="font-sans text-xs font-medium text-onyx-secondary">
              Nenhuma linha de log para exibir
            </p>
            <p className="font-sans mt-1 text-[11px]">
              Inicie uma instancia para acompanhar stdout/stderr em tempo real.
            </p>
          </div>
        ) : (
          filteredLogs.map((line, i) => (
            <div
              key={`${line.seq ?? i}_${i}`}
              className="flex gap-2 border-b border-white/[0.02] py-0.5 hover:bg-white/[0.02]"
            >
              <span className="shrink-0 text-onyx-muted">{formatLogTime(line.timestampUtc)}</span>
              <span
                className={`w-16 shrink-0 font-semibold ${
                  line.level === "error" || line.level === "fatal"
                    ? "text-status-danger"
                    : line.level === "warn"
                      ? "text-status-warn"
                      : line.level === "launcher"
                        ? "text-status-info"
                        : "text-onyx-secondary"
                }`}
              >
                [{line.level.toUpperCase()}]
              </span>
              {line.thread ? (
                <span className="shrink-0 text-onyx-muted">({line.thread})</span>
              ) : null}
              <span className="break-all text-onyx-ink">{line.message}</span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}
