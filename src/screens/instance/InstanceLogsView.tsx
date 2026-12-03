import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  AlertTriangle,
  Archive,
  Check,
  Copy,
  FileText,
  FolderOpen,
  History,
  Loader2,
  RefreshCw,
  Search,
  Share2,
  Terminal,
  Trash2,
} from "lucide-react";
import { api } from "../../lib/api";
import type {
  InstanceLogFile,
  InstanceSummary_Serialize,
  LogEntry_Serialize,
  LogLevel,
} from "../../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../../lib/errors";
import { formatBytes, formatLogTime, formatRelativeUtc } from "../../lib/format";
import { ErrorBanner } from "../../components/ErrorBanner";

interface InstanceLogsViewProps {
  instance: InstanceSummary_Serialize;
  logs: LogEntry_Serialize[];
  onClearLogs: () => void;
}

const LEVELS: LogLevel[] = ["launcher", "info", "warn", "error", "fatal", "debug", "trace"];

const LEVEL_STYLES: Record<LogLevel, string> = {
  trace: "text-onyx-muted border-onyx-border",
  debug: "text-onyx-secondary border-onyx-border",
  info: "text-status-info border-status-info/35 bg-status-info/10",
  warn: "text-status-warn border-status-warn/35 bg-status-warn/10",
  error: "text-status-danger border-status-danger/40 bg-status-danger/12",
  fatal: "text-status-danger border-status-danger/60 bg-status-danger/20 font-bold",
  launcher: "text-onyx-accent border-onyx-accent/40 bg-onyx-accent/12",
};

export function InstanceLogsView({
  instance,
  logs,
  onClearLogs,
}: InstanceLogsViewProps) {
  const [subTab, setSubTab] = useState<"live" | "history">("live");
  const [search, setSearch] = useState("");
  const [enabledLevels, setEnabledLevels] = useState<Set<LogLevel>>(
    () => new Set(["launcher", "info", "warn", "error", "fatal"]),
  );
  const [autoScroll, setAutoScroll] = useState(true);
  const [copied, setCopied] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const historyScrollRef = useRef<HTMLDivElement>(null);

  // Historical disk logs state
  const [logFiles, setLogFiles] = useState<InstanceLogFile[]>([]);
  const [loadingFiles, setLoadingFiles] = useState(false);
  const [selectedFile, setSelectedFile] = useState<InstanceLogFile | null>(null);
  const [fileContent, setFileContent] = useState<string>("");
  const [loadingContent, setLoadingContent] = useState(false);
  const [historySearch, setHistorySearch] = useState("");

  const filteredLive = useMemo(() => {
    const q = search.trim().toLowerCase();
    return logs.filter((entry) => {
      if (!enabledLevels.has(entry.level)) return false;
      if (!q) return true;
      return (
        entry.message.toLowerCase().includes(q) ||
        (entry.thread?.toLowerCase().includes(q) ?? false) ||
        (entry.logger?.toLowerCase().includes(q) ?? false)
      );
    });
  }, [logs, enabledLevels, search]);

  const liveVirtualizer = useVirtualizer({
    count: filteredLive.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 22,
    overscan: 20,
  });

  useEffect(() => {
    if (subTab === "live" && autoScroll && filteredLive.length > 0) {
      liveVirtualizer.scrollToIndex(filteredLive.length - 1, { align: "end" });
    }
  }, [filteredLive.length, autoScroll, subTab, liveVirtualizer]);

  const loadLogFiles = useCallback(async () => {
    setLoadingFiles(true);
    setError(null);
    try {
      const list = await api.launchListLogFiles(instance.id);
      setLogFiles(list);
      setSelectedFile((prev) => {
        if (prev && list.some((f) => f.fileName === prev.fileName && f.kind === prev.kind)) {
          return prev;
        }
        return list[0] ?? null;
      });
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoadingFiles(false);
    }
  }, [instance.id]);

  useEffect(() => {
    if (subTab === "history") {
      loadLogFiles();
    }
  }, [subTab, loadLogFiles]);

  useEffect(() => {
    if (subTab !== "history" || !selectedFile) {
      setFileContent("");
      return;
    }
    let active = true;
    setLoadingContent(true);
    setError(null);
    api
      .launchReadLogFile(instance.id, selectedFile.kind, selectedFile.fileName, 262_144)
      .then((text) => {
        if (active) setFileContent(text);
      })
      .catch((err) => {
        if (active) setError(normalizeCoreError(err));
      })
      .finally(() => {
        if (active) setLoadingContent(false);
      });
    return () => {
      active = false;
    };
  }, [subTab, instance.id, selectedFile]);

  function toggleLevel(level: LogLevel) {
    setEnabledLevels((prev) => {
      const next = new Set(prev);
      if (next.has(level)) next.delete(level);
      else next.add(level);
      return next;
    });
  }

  async function handleCopyLive() {
    const text = filteredLive
      .map(
        (l) =>
          `[${formatLogTime(l.timestampUtc)}] [${l.thread ?? "main"}/${l.level.toUpperCase()}]: ${l.message}`,
      )
      .join("\n");
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Ignore clipboard permission errors in preview
    }
  }

  async function handleExportAnonymized() {
    setExporting(true);
    setError(null);
    try {
      const text = await api.launchExportAnonymizedLog(instance.id);
      await navigator.clipboard.writeText(text).catch(() => {});
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setExporting(false);
    }
  }

  async function handleCopyHistory() {
    if (!fileContent) return;
    try {
      await navigator.clipboard.writeText(fileContent);
    } catch {
      // Ignore
    }
  }

  const displayedHistoryLines = useMemo(() => {
    if (!fileContent) return [];
    const lines = fileContent.split(/\r?\n/);
    const q = historySearch.trim().toLowerCase();
    if (!q) return lines;
    return lines.filter((line) => line.toLowerCase().includes(q));
  }, [fileContent, historySearch]);

  const historyVirtualizer = useVirtualizer({
    count: displayedHistoryLines.length,
    getScrollElement: () => historyScrollRef.current,
    estimateSize: () => 20,
    overscan: 25,
  });

  return (
    <div className="flex h-full min-h-0 flex-col gap-4 p-6">
      {/* Sub-navigation & Global Actions */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="inline-flex rounded-xl border border-onyx-border bg-onyx-surface p-1">
          <button
            type="button"
            onClick={() => setSubTab("live")}
            className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold ${
              subTab === "live"
                ? "bg-onyx-accent/15 text-onyx-accent"
                : "text-onyx-secondary hover:text-onyx-ink"
            }`}
          >
            <Terminal size={13} />
            <span>Ao Vivo</span>
          </button>
          <button
            type="button"
            onClick={() => setSubTab("history")}
            className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold ${
              subTab === "history"
                ? "bg-onyx-accent/15 text-onyx-accent"
                : "text-onyx-secondary hover:text-onyx-ink"
            }`}
          >
            <History size={13} />
            <span>Histórico em Disco</span>
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {subTab === "live" ? (
            <>
              <button
                type="button"
                onClick={handleCopyLive}
                disabled={filteredLive.length === 0}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
              >
                {copied ? <Check size={13} className="text-onyx-accent" /> : <Copy size={13} />}
                <span>{copied ? "Copiado" : "Copiar"}</span>
              </button>
              <button
                type="button"
                onClick={handleExportAnonymized}
                disabled={exporting}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-accent/40 bg-onyx-accent/12 px-2.5 text-xs font-medium text-onyx-accent hover:bg-onyx-accent/20 disabled:opacity-45"
              >
                <Share2 size={13} />
                <span>{exporting ? "Exportando..." : "Exportar Anonimizado"}</span>
              </button>
              <button
                type="button"
                onClick={onClearLogs}
                disabled={logs.length === 0}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs text-onyx-secondary hover:border-status-danger/45 hover:text-status-danger disabled:opacity-45"
              >
                <Trash2 size={13} />
                <span>Limpar</span>
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                onClick={loadLogFiles}
                disabled={loadingFiles}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
              >
                <RefreshCw size={13} className={loadingFiles ? "spin-fast" : ""} />
                <span>Atualizar</span>
              </button>
              <button
                type="button"
                onClick={() => api.instanceOpenFolder(instance.id).catch(() => {})}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
              >
                <FolderOpen size={13} />
                <span>Pasta</span>
              </button>
            </>
          )}
        </div>
      </div>

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {subTab === "live" ? (
        <>
          {/* Filter Chips & Search */}
          <div className="flex flex-wrap items-center justify-between gap-2.5">
            <div className="flex flex-wrap items-center gap-1.5">
              {LEVELS.map((lvl) => {
                const active = enabledLevels.has(lvl);
                return (
                  <button
                    key={lvl}
                    type="button"
                    onClick={() => toggleLevel(lvl)}
                    className={`font-mono-tech anim-btn cursor-pointer rounded-md border px-2 py-1 text-[10px] uppercase transition-colors ${
                      active
                        ? LEVEL_STYLES[lvl]
                        : "border-onyx-border bg-onyx-surface text-onyx-muted opacity-55 hover:opacity-85"
                    }`}
                  >
                    {lvl}
                  </button>
                );
              })}
            </div>

            <div className="flex items-center gap-2">
              <label className="relative">
                <Search
                  size={13}
                  className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-onyx-muted"
                />
                <input
                  type="text"
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                  placeholder="Filtrar linhas..."
                  className="h-8 w-48 rounded-lg border border-onyx-border bg-onyx-surface pl-8 pr-2.5 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
                />
              </label>
              <button
                type="button"
                onClick={() => setAutoScroll((v) => !v)}
                className={`anim-btn h-8 cursor-pointer rounded-lg border px-2.5 text-xs ${
                  autoScroll
                    ? "border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent"
                    : "border-onyx-border bg-onyx-surface text-onyx-secondary"
                }`}
              >
                Auto-scroll
              </button>
            </div>
          </div>

          {/* Live Log Stream */}
          <div
            ref={scrollRef}
            className="font-mono-tech min-h-0 flex-1 overflow-y-auto rounded-xl border border-onyx-border bg-[#07070A] p-3 text-[12px] leading-relaxed"
          >
            {filteredLive.length === 0 ? (
              <div className="flex h-full min-h-[240px] flex-col items-center justify-center gap-2 text-center">
                <Terminal size={24} className="text-onyx-muted" />
                <p className="font-sans text-xs font-medium text-onyx-secondary">
                  {logs.length === 0
                    ? "Nenhum log ao vivo nesta sessão ainda."
                    : "Nenhuma linha corresponde aos filtros ativos."}
                </p>
                <p className="font-sans text-[11px] text-onyx-muted">
                  Inicie a instância ou consulte a aba Histórico em Disco para logs anteriores.
                </p>
              </div>
            ) : (
              <div
                style={{
                  height: `${liveVirtualizer.getTotalSize()}px`,
                  width: "100%",
                  position: "relative",
                }}
              >
                {liveVirtualizer.getVirtualItems().map((vRow) => {
                  const entry = filteredLive[vRow.index];
                  if (!entry) return null;
                  return (
                    <div
                      key={`${entry.seq ?? vRow.index}_${vRow.index}`}
                      data-index={vRow.index}
                      ref={liveVirtualizer.measureElement}
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        transform: `translateY(${vRow.start}px)`,
                      }}
                      className="flex items-start gap-2 rounded px-1.5 py-0.5 hover:bg-white/[0.03]"
                    >
                      <span className="shrink-0 text-onyx-muted">
                        {formatLogTime(entry.timestampUtc)}
                      </span>
                      <span
                        className={`mt-0.5 inline-flex h-[18px] shrink-0 items-center self-start rounded border px-1 text-[10px] uppercase leading-none ${LEVEL_STYLES[entry.level]}`}
                      >
                        {entry.level}
                      </span>
                      {entry.thread ? (
                        <span className="shrink-0 text-onyx-muted">[{entry.thread}]</span>
                      ) : null}
                      <span className="min-w-0 break-all text-onyx-ink">{entry.message}</span>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </>
      ) : (
        /* Historical Disk Logs Split View */
        <div className="grid min-h-0 flex-1 grid-cols-1 gap-4 lg:grid-cols-[280px_1fr]">
          <div className="flex min-h-0 flex-col overflow-hidden rounded-xl border border-onyx-border bg-onyx-surface">
            <div className="flex items-center justify-between border-b border-onyx-border px-3 py-2.5">
              <span className="text-xs font-semibold text-onyx-ink">Arquivos em Disco</span>
              <span className="font-mono-tech text-[11px] text-onyx-muted">{logFiles.length}</span>
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto p-1.5">
              {loadingFiles ? (
                <div className="flex items-center justify-center py-10 text-xs text-onyx-muted">
                  <Loader2 size={15} className="spin-fast mr-2 text-onyx-accent" />
                  Carregando arquivos...
                </div>
              ) : logFiles.length === 0 ? (
                <div className="px-3 py-10 text-center text-xs text-onyx-muted">
                  Nenhum arquivo em logs/ ou crash-reports/ encontrado.
                </div>
              ) : (
                <div className="space-y-1">
                  {logFiles.map((file) => {
                    const active =
                      selectedFile?.fileName === file.fileName && selectedFile?.kind === file.kind;
                    return (
                      <button
                        key={`${file.kind}_${file.fileName}`}
                        type="button"
                        onClick={() => setSelectedFile(file)}
                        className={`anim-btn flex w-full cursor-pointer items-start gap-2.5 rounded-lg border px-2.5 py-2 text-left ${
                          active
                            ? "border-onyx-accent/45 bg-onyx-accent/12 text-onyx-ink"
                            : "border-transparent bg-transparent text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink"
                        }`}
                      >
                        {file.kind === "crashReport" ? (
                          <AlertTriangle size={14} className="mt-0.5 shrink-0 text-status-danger" />
                        ) : file.compressed ? (
                          <Archive size={14} className="mt-0.5 shrink-0 text-onyx-muted" />
                        ) : (
                          <FileText size={14} className="mt-0.5 shrink-0 text-onyx-accent" />
                        )}
                        <div className="min-w-0 flex-1">
                          <div className="font-mono-tech truncate text-[11px] font-medium">
                            {file.fileName}
                          </div>
                          <div className="font-mono-tech mt-0.5 flex items-center gap-2 text-[10px] text-onyx-muted">
                            <span>{formatBytes(file.sizeBytes)}</span>
                            <span>{formatRelativeUtc(file.modifiedAtUtc)}</span>
                          </div>
                        </div>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          </div>

          <div className="flex min-h-0 flex-col overflow-hidden rounded-xl border border-onyx-border bg-[#07070A]">
            <div className="flex flex-wrap items-center justify-between gap-2 border-b border-onyx-border bg-onyx-surface px-3 py-2">
              <div className="min-w-0">
                <span className="font-mono-tech truncate text-xs font-medium text-onyx-ink">
                  {selectedFile ? selectedFile.fileName : "Selecione um arquivo"}
                </span>
                {selectedFile?.kind === "crashReport" ? (
                  <span className="ml-2 rounded border border-status-danger/40 bg-status-danger/12 px-1.5 py-0.5 text-[10px] font-semibold text-status-danger">
                    Crash Report
                  </span>
                ) : null}
              </div>
              <div className="flex items-center gap-2">
                <label className="relative">
                  <Search
                    size={12}
                    className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-onyx-muted"
                  />
                  <input
                    type="text"
                    value={historySearch}
                    onChange={(e) => setHistorySearch(e.target.value)}
                    placeholder="Buscar no arquivo..."
                    className="h-7 w-44 rounded-md border border-onyx-border bg-onyx-canvas pl-7 pr-2 text-[11px] text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
                  />
                </label>
                <button
                  type="button"
                  onClick={handleCopyHistory}
                  disabled={!fileContent}
                  className="anim-btn inline-flex h-7 cursor-pointer items-center gap-1 rounded-md border border-onyx-border bg-onyx-canvas px-2 text-[11px] text-onyx-secondary hover:text-onyx-ink disabled:opacity-45"
                >
                  <Copy size={12} />
                  <span>Copiar</span>
                </button>
              </div>
            </div>

            <div
              ref={historyScrollRef}
              className="font-mono-tech min-h-0 flex-1 overflow-auto p-3 text-[11.5px] leading-relaxed text-onyx-ink"
            >
              {loadingContent ? (
                <div className="flex h-full items-center justify-center text-xs text-onyx-muted">
                  <Loader2 size={15} className="spin-fast mr-2 text-onyx-accent" />
                  Lendo arquivo...
                </div>
              ) : !selectedFile ? (
                <div className="flex h-full items-center justify-center font-sans text-xs text-onyx-muted">
                  Selecione um arquivo de log a esquerda para visualizar.
                </div>
              ) : (
                <div
                  style={{
                    height: `${historyVirtualizer.getTotalSize()}px`,
                    width: "100%",
                    position: "relative",
                  }}
                >
                  {historyVirtualizer.getVirtualItems().map((vRow) => (
                    <div
                      key={vRow.index}
                      data-index={vRow.index}
                      ref={historyVirtualizer.measureElement}
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        transform: `translateY(${vRow.start}px)`,
                      }}
                      className="whitespace-pre-wrap break-all"
                    >
                      {displayedHistoryLines[vRow.index] || " "}
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
