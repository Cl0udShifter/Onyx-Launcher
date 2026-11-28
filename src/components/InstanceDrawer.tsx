import { useEffect, useState } from "react";
import {
  FolderOpen,
  Package,
  RotateCcw,
  Save,
  SlidersHorizontal,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  GlobalSettings_Serialize,
  InstalledMod_Serialize,
  InstanceManifest_Serialize,
  InstanceSummary_Serialize,
  LaunchMode,
  LogEntry_Serialize,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { formatLogTime, formatPlaytime, formatRelativeUtc } from "../lib/format";
import { InstanceCrestIcon, LoaderBadge } from "./BrandIcons";
import { ErrorBanner } from "./ErrorBanner";
import { LaunchButton } from "./LaunchButton";

interface InstanceDrawerProps {
  instance: InstanceSummary_Serialize | null;
  globalSettings: GlobalSettings_Serialize | null;
  progress?: TaskProgressEvent_Serialize | null;
  logs: LogEntry_Serialize[];
  onClose: () => void;
  onLaunch: (id: string, mode: LaunchMode, quickPlayServer?: string, quickPlayWorld?: string) => void;
  onStop: (id: string) => void;
  onCancelLaunch: (id: string) => void;
  onOpenFolder: (id: string) => void;
  onOpenFullConsole: (id: string) => void;
  onOpenModrinthForInstance: (id: string) => void;
  onDeleted: (id: string) => void;
  onUpdated: () => void;
}

type DrawerTab = "overview" | "mods" | "console" | "overrides";

export function InstanceDrawer({
  instance,
  globalSettings,
  progress,
  logs,
  onClose,
  onLaunch,
  onStop,
  onCancelLaunch,
  onOpenFolder,
  onOpenFullConsole,
  onOpenModrinthForInstance,
  onDeleted,
  onUpdated,
}: InstanceDrawerProps) {
  const [tab, setTab] = useState<DrawerTab>("overview");
  const [manifest, setManifest] = useState<InstanceManifest_Serialize | null>(null);
  const [mods, setMods] = useState<InstalledMod_Serialize[]>([]);
  const [launchMode, setLaunchMode] = useState<LaunchMode>("normal");
  const [quickPlayServer, setQuickPlayServer] = useState("");
  const [quickPlayWorld, setQuickPlayWorld] = useState("");
  const [notes, setNotes] = useState("");
  const [memOverrideEnabled, setMemOverrideEnabled] = useState(false);
  const [minMb, setMinMb] = useState(1024);
  const [maxMb, setMaxMb] = useState(4096);
  const [javaPath, setJavaPath] = useState("");
  const [jvmArgsText, setJvmArgsText] = useState("");
  const [preLaunch, setPreLaunch] = useState("");
  const [postExit, setPostExit] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  useEffect(() => {
    if (!instance) return;
    setTab("overview");
    setConfirmDelete(false);
    setError(null);
    let active = true;

    Promise.all([
      api.instanceGet(instance.id),
      api.contentListInstalledMods(instance.id),
    ])
      .then(([m, installedMods]) => {
        if (!active) return;
        setManifest(m);
        setMods(installedMods);
        setNotes(m.notes);
        if (m.overrides.memory) {
          setMemOverrideEnabled(true);
          setMinMb(m.overrides.memory.minMb);
          setMaxMb(m.overrides.memory.maxMb);
        } else {
          setMemOverrideEnabled(false);
          setMinMb(globalSettings?.memory.minMb ?? 1024);
          setMaxMb(globalSettings?.memory.maxMb ?? 4096);
        }
        setJavaPath(m.overrides.javaPath ?? "");
        setJvmArgsText(m.overrides.jvmArgs ? m.overrides.jvmArgs.join(" ") : "");
        setPreLaunch(m.overrides.preLaunchCommand ?? "");
        setPostExit(m.overrides.postExitCommand ?? "");
      })
      .catch((err) => {
        if (active) setError(normalizeCoreError(err));
      });

    return () => {
      active = false;
    };
  }, [instance?.id, globalSettings]);

  if (!instance) return null;

  async function handleSaveOverrides() {
    if (!instance || !manifest) return;
    setSaving(true);
    setError(null);
    try {
      const parsedArgs = jvmArgsText.trim() ? jvmArgsText.trim().split(/\s+/) : null;
      const updated = await api.instanceUpdate(instance.id, {
        notes,
        overrides: {
          ...manifest.overrides,
          memory: memOverrideEnabled ? { minMb, maxMb } : null,
          javaPath: javaPath.trim() ? javaPath.trim() : null,
          jvmArgs: parsedArgs,
          preLaunchCommand: preLaunch.trim() ? preLaunch.trim() : null,
          postExitCommand: postExit.trim() ? postExit.trim() : null,
        },
      });
      setManifest(updated);
      onUpdated();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleToggleMod(mod: InstalledMod_Serialize) {
    if (!instance) return;
    try {
      const updated = await api.contentToggleMod(instance.id, mod.id, !mod.enabled);
      setMods((prev) => prev.map((m) => (m.id === updated.id ? updated : m)));
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  async function handleRemoveMod(modId: string) {
    if (!instance) return;
    try {
      await api.contentRemoveMod(instance.id, modId);
      setMods((prev) => prev.filter((m) => m.id !== modId));
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  async function handleDeleteInstance() {
    if (!instance) return;
    try {
      await api.instanceDelete(instance.id, true);
      onDeleted(instance.id);
      onClose();
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  return (
    <div
      className="fixed inset-0 z-40 flex justify-end bg-black/50"
      onClick={onClose}
    >
      <aside
        aria-label={`Detalhes de ${instance.name}`}
        onClick={(e) => e.stopPropagation()}
        className="drawer-in onyx-facet flex h-full w-[min(436px,94vw)] flex-col border-l border-onyx-border-strong bg-onyx-dock shadow-2xl"
      >
        {/* Header */}
        <div className="space-y-3 border-b border-onyx-border p-4">
          <div className="flex items-start justify-between gap-3">
            <div className="flex min-w-0 items-center gap-3">
              <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl border border-onyx-border bg-onyx-surface text-onyx-accent">
                <InstanceCrestIcon iconKey={instance.iconKey} size={20} />
              </div>
              <div className="min-w-0">
                <h2 className="truncate text-sm font-semibold text-onyx-ink">{instance.name}</h2>
                <div className="mt-1 flex flex-wrap items-center gap-1.5">
                  <span className="font-mono-tech rounded border border-onyx-border bg-onyx-surface px-1.5 py-0.5 text-[11px] text-onyx-ink">
                    {instance.minecraftVersion}
                  </span>
                  <LoaderBadge loader={instance.loader} version={instance.loaderVersion} />
                </div>
              </div>
            </div>
            <button
              type="button"
              onClick={onClose}
              aria-label="Fechar painel"
              className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink"
            >
              <X size={16} />
            </button>
          </div>

          <div className="flex items-center justify-between gap-2">
            <LaunchButton
              runState={instance.runState}
              progress={progress}
              onLaunch={() =>
                onLaunch(
                  instance.id,
                  launchMode,
                  quickPlayServer.trim() || undefined,
                  quickPlayWorld.trim() || undefined,
                )
              }
              onStop={() => onStop(instance.id)}
              onCancel={() => onCancelLaunch(instance.id)}
            />
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => onOpenFolder(instance.id)}
                title="Abrir pasta da instancia"
                className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
              >
                <FolderOpen size={14} />
                <span>Pasta</span>
              </button>
              <button
                type="button"
                onClick={() => setConfirmDelete((v) => !v)}
                title="Mover para lixeira"
                aria-label="Excluir instancia"
                className="anim-btn inline-flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger"
              >
                <Trash2 size={14} />
              </button>
            </div>
          </div>

          {confirmDelete ? (
            <div className="stagger-in flex items-center justify-between gap-2 rounded-lg border border-status-danger/45 bg-status-danger/10 px-3 py-2 text-xs">
              <span className="text-onyx-ink">Mover instancia para a lixeira?</span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => setConfirmDelete(false)}
                  className="cursor-pointer rounded px-2 py-1 text-onyx-secondary hover:text-onyx-ink"
                >
                  Cancelar
                </button>
                <button
                  type="button"
                  onClick={handleDeleteInstance}
                  className="anim-btn cursor-pointer rounded bg-status-danger px-2.5 py-1 font-semibold text-white"
                >
                  Excluir
                </button>
              </div>
            </div>
          ) : null}
        </div>

        {/* Tabs */}
        <div className="flex items-center gap-1 border-b border-onyx-border px-3 pt-2">
          {(
            [
              { id: "overview", label: "Resumo" },
              { id: "mods", label: `Mods (${mods.length})` },
              { id: "console", label: "Console" },
              { id: "overrides", label: "Overrides" },
            ] as { id: DrawerTab; label: string }[]
          ).map((t) => {
            const active = tab === t.id;
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => setTab(t.id)}
                className={`cursor-pointer border-b-2 px-3 py-2 text-xs font-medium transition-colors ${
                  active
                    ? "border-onyx-accent text-onyx-ink"
                    : "border-transparent text-onyx-secondary hover:text-onyx-ink"
                }`}
              >
                {t.label}
              </button>
            );
          })}
        </div>

        {/* Body */}
        <div className="flex-1 space-y-4 overflow-y-auto p-4">
          {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

          {tab === "overview" ? (
            <div className="space-y-4">
              <div className="grid grid-cols-2 gap-2.5">
                <div className="rounded-xl border border-onyx-border bg-onyx-surface p-3">
                  <div className="text-[11px] text-onyx-muted">Tempo jogado</div>
                  <div className="font-mono-tech mt-1 text-sm font-semibold text-onyx-ink">
                    {formatPlaytime(instance.totalPlaytimeSecs)}
                  </div>
                </div>
                <div className="rounded-xl border border-onyx-border bg-onyx-surface p-3">
                  <div className="text-[11px] text-onyx-muted">Ultimo acesso</div>
                  <div className="mt-1 text-sm font-semibold text-onyx-ink">
                    {formatRelativeUtc(instance.lastLaunchedAtUtc)}
                  </div>
                </div>
              </div>

              <div className="space-y-2 rounded-xl border border-onyx-border bg-onyx-surface p-3.5">
                <div className="text-xs font-semibold text-onyx-ink">Modo de Lancamento</div>
                <div className="grid grid-cols-3 gap-1.5">
                  {(["normal", "offline", "demo"] as LaunchMode[]).map((m) => (
                    <button
                      key={m}
                      type="button"
                      onClick={() => setLaunchMode(m)}
                      className={`anim-btn cursor-pointer rounded-lg border py-1.5 text-xs font-medium capitalize ${
                        launchMode === m
                          ? "border-onyx-accent bg-onyx-accent/15 text-onyx-accent"
                          : "border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
                      }`}
                    >
                      {m}
                    </button>
                  ))}
                </div>
                <div className="grid grid-cols-2 gap-2 pt-1">
                  <input
                    type="text"
                    value={quickPlayServer}
                    onChange={(e) => setQuickPlayServer(e.target.value)}
                    placeholder="QuickPlay servidor (ip)"
                    className="font-mono-tech rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-[11px] text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                  />
                  <input
                    type="text"
                    value={quickPlayWorld}
                    onChange={(e) => setQuickPlayWorld(e.target.value)}
                    placeholder="QuickPlay mundo"
                    className="font-mono-tech rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-[11px] text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                  />
                </div>
              </div>

              <label className="block space-y-1.5">
                <span className="text-xs font-medium text-onyx-secondary">Notas da instancia</span>
                <textarea
                  rows={3}
                  value={notes}
                  onChange={(e) => setNotes(e.target.value)}
                  className="w-full resize-y rounded-xl border border-onyx-border bg-onyx-surface p-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                  placeholder="Anotacoes sobre modpack, shaders, IP de servidor..."
                />
              </label>
              <button
                type="button"
                onClick={handleSaveOverrides}
                disabled={saving}
                className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border-strong bg-onyx-raised px-3 py-1.5 text-xs font-medium text-onyx-ink hover:border-onyx-accent/50"
              >
                <Save size={13} />
                {saving ? "Salvando..." : "Salvar notas"}
              </button>
            </div>
          ) : null}

          {tab === "mods" ? (
            <div className="space-y-3">
              <div className="flex items-center justify-between">
                <span className="text-xs text-onyx-secondary">
                  {mods.filter((m) => m.enabled).length} ativos de {mods.length}
                </span>
                <button
                  type="button"
                  onClick={() => {
                    onClose();
                    onOpenModrinthForInstance(instance.id);
                  }}
                  className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent/15 px-2.5 py-1 text-xs font-semibold text-onyx-accent hover:bg-onyx-accent/25"
                >
                  <Package size={13} />
                  Adicionar no Modrinth
                </button>
              </div>
              {mods.length === 0 ? (
                <div className="rounded-xl border border-onyx-border bg-onyx-surface p-6 text-center">
                  <Package size={24} className="mx-auto text-onyx-muted" />
                  <p className="mt-2 text-xs font-medium text-onyx-ink">Nenhum mod instalado</p>
                  <p className="mt-1 text-[11px] text-onyx-muted">
                    Instale mods compativeis diretamente pelo Modrinth.
                  </p>
                </div>
              ) : (
                <div className="space-y-2">
                  {mods.map((mod) => (
                    <div
                      key={mod.id}
                      className="flex items-center justify-between gap-2 rounded-xl border border-onyx-border bg-onyx-surface px-3 py-2.5"
                    >
                      <div className="min-w-0">
                        <div className="truncate text-xs font-semibold text-onyx-ink">
                          {mod.name}
                        </div>
                        <div className="font-mono-tech truncate text-[10px] text-onyx-muted">
                          {mod.version ?? mod.fileName}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-2">
                        <button
                          type="button"
                          role="switch"
                          aria-checked={mod.enabled}
                          aria-label={`Alternar ${mod.name}`}
                          onClick={() => handleToggleMod(mod)}
                          className={`toggle-track relative h-5 w-9 cursor-pointer rounded-full ${
                            mod.enabled ? "bg-onyx-accent" : "bg-onyx-raised"
                          }`}
                        >
                          <span
                            className="toggle-thumb absolute left-[3px] top-[3px] block h-3.5 w-3.5 rounded-full bg-onyx-canvas"
                            style={{
                              transform: mod.enabled ? "translateX(16px)" : "translateX(0)",
                            }}
                          />
                        </button>
                        <button
                          type="button"
                          onClick={() => handleRemoveMod(mod.id)}
                          aria-label={`Remover ${mod.name}`}
                          className="anim-btn cursor-pointer rounded-md p-1 text-onyx-muted hover:text-status-danger"
                        >
                          <Trash2 size={13} />
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </div>
          ) : null}

          {tab === "console" ? (
            <div className="space-y-3">
              <div className="flex items-center justify-between">
                <span className="font-mono-tech text-[11px] text-onyx-secondary">
                  {logs.length} linhas recentes
                </span>
                <button
                  type="button"
                  onClick={() => {
                    onClose();
                    onOpenFullConsole(instance.id);
                  }}
                  className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 py-1 text-xs font-medium text-onyx-ink hover:border-onyx-accent/50"
                >
                  <Terminal size={13} />
                  Abrir Console Completo
                </button>
              </div>
              <div className="font-mono-tech max-h-[340px] space-y-1 overflow-y-auto rounded-xl border border-onyx-border bg-onyx-console p-3 text-[11px]">
                {logs.length === 0 ? (
                  <p className="text-onyx-muted">Sem logs registrados nesta sessao.</p>
                ) : (
                  logs.slice(-40).map((line, i) => (
                    <div key={`${line.seq ?? i}_${i}`} className="break-all leading-relaxed">
                      <span className="text-onyx-muted">{formatLogTime(line.timestampUtc)} </span>
                      <span
                        className={
                          line.level === "error" || line.level === "fatal"
                            ? "text-status-danger"
                            : line.level === "warn"
                              ? "text-status-warn"
                              : line.level === "launcher"
                                ? "text-status-info"
                                : "text-onyx-secondary"
                        }
                      >
                        [{line.level.toUpperCase()}]
                      </span>{" "}
                      <span className="text-onyx-ink">{line.message}</span>
                    </div>
                  ))
                )}
              </div>
            </div>
          ) : null}

          {tab === "overrides" ? (
            <div className="space-y-4">
              {/* Memory Override */}
              <div className="space-y-2.5 rounded-xl border border-onyx-border bg-onyx-surface p-3.5">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2">
                    <SlidersHorizontal size={14} className="text-onyx-accent" />
                    <span className="text-xs font-semibold">Memoria JVM</span>
                    <span
                      className={`font-mono-tech rounded px-1.5 py-0.5 text-[10px] ${
                        memOverrideEnabled
                          ? "bg-onyx-accent/15 text-onyx-accent"
                          : "bg-onyx-raised text-onyx-muted"
                      }`}
                    >
                      {memOverrideEnabled ? "Override" : "Global"}
                    </span>
                  </div>
                  <button
                    type="button"
                    onClick={() => setMemOverrideEnabled((v) => !v)}
                    className="cursor-pointer text-[11px] font-medium text-onyx-accent hover:underline"
                  >
                    {memOverrideEnabled ? "Restaurar Global" : "Sobrescrever"}
                  </button>
                </div>
                <div className="grid grid-cols-2 gap-2">
                  <label className="space-y-1">
                    <span className="text-[11px] text-onyx-muted">Min (MB)</span>
                    <input
                      type="number"
                      step={256}
                      min={256}
                      disabled={!memOverrideEnabled}
                      value={minMb}
                      onChange={(e) => setMinMb(Number(e.target.value))}
                      className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink disabled:opacity-50"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[11px] text-onyx-muted">Max (MB)</span>
                    <input
                      type="number"
                      step={256}
                      min={512}
                      disabled={!memOverrideEnabled}
                      value={maxMb}
                      onChange={(e) => setMaxMb(Number(e.target.value))}
                      className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink disabled:opacity-50"
                    />
                  </label>
                </div>
              </div>

              {/* Java Path Override */}
              <div className="space-y-1.5 rounded-xl border border-onyx-border bg-onyx-surface p-3.5">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-semibold">Caminho Java</span>
                  <span
                    className={`font-mono-tech rounded px-1.5 py-0.5 text-[10px] ${
                      javaPath.trim()
                        ? "bg-onyx-accent/15 text-onyx-accent"
                        : "bg-onyx-raised text-onyx-muted"
                    }`}
                  >
                    {javaPath.trim() ? "Override" : "Global"}
                  </span>
                </div>
                <input
                  type="text"
                  value={javaPath}
                  onChange={(e) => setJavaPath(e.target.value)}
                  placeholder={globalSettings?.java.defaultPath ?? "Herdando Java global/auto-switch"}
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-[11px] text-onyx-ink placeholder:text-onyx-muted"
                />
              </div>

              {/* JVM Args Override */}
              <div className="space-y-1.5 rounded-xl border border-onyx-border bg-onyx-surface p-3.5">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-semibold">Argumentos JVM extras</span>
                  <span
                    className={`font-mono-tech rounded px-1.5 py-0.5 text-[10px] ${
                      jvmArgsText.trim()
                        ? "bg-onyx-accent/15 text-onyx-accent"
                        : "bg-onyx-raised text-onyx-muted"
                    }`}
                  >
                    {jvmArgsText.trim() ? "Override" : "Global"}
                  </span>
                </div>
                <input
                  type="text"
                  value={jvmArgsText}
                  onChange={(e) => setJvmArgsText(e.target.value)}
                  placeholder="-XX:+UseG1GC"
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-[11px] text-onyx-ink placeholder:text-onyx-muted"
                />
              </div>

              <div className="grid grid-cols-1 gap-2 rounded-xl border border-onyx-border bg-onyx-surface p-3.5">
                <label className="space-y-1">
                  <span className="text-[11px] text-onyx-muted">Pre-launch command</span>
                  <input
                    type="text"
                    value={preLaunch}
                    onChange={(e) => setPreLaunch(e.target.value)}
                    placeholder="Opcional"
                    className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-[11px] text-onyx-ink placeholder:text-onyx-muted"
                  />
                </label>
                <label className="space-y-1">
                  <span className="text-[11px] text-onyx-muted">Post-exit command</span>
                  <input
                    type="text"
                    value={postExit}
                    onChange={(e) => setPostExit(e.target.value)}
                    placeholder="Opcional"
                    className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-[11px] text-onyx-ink placeholder:text-onyx-muted"
                  />
                </label>
              </div>

              <div className="flex items-center justify-between pt-1">
                <button
                  type="button"
                  onClick={() => {
                    setMemOverrideEnabled(false);
                    setJavaPath("");
                    setJvmArgsText("");
                    setPreLaunch("");
                    setPostExit("");
                  }}
                  className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border px-3 py-1.5 text-xs text-onyx-secondary hover:text-onyx-ink"
                >
                  <RotateCcw size={13} />
                  Limpar overrides
                </button>
                <button
                  type="button"
                  onClick={handleSaveOverrides}
                  disabled={saving}
                  className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 py-1.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                >
                  <Save size={13} />
                  {saving ? "Salvando..." : "Salvar overrides"}
                </button>
              </div>
            </div>
          ) : null}
        </div>
      </aside>
    </div>
  );
}
