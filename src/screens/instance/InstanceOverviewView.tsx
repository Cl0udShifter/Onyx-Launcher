import { useCallback, useEffect, useState } from "react";
import {
  Clock,
  Cpu,
  FolderOpen,
  Globe,
  HardDrive,
  Image,
  Loader2,
  MemoryStick,
  Package,
  Palette,
  RefreshCw,
  Save,
  Server,
  Sparkles,
  Zap,
} from "lucide-react";
import { api } from "../../lib/api";
import type {
  InstanceOverview_Serialize,
  InstanceSummary_Serialize,
  LaunchMode,
  TaskProgressEvent_Serialize,
} from "../../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../../lib/errors";
import { formatBytes, formatPlaytime, formatRelativeUtc } from "../../lib/format";
import { ErrorBanner } from "../../components/ErrorBanner";
import type { InstanceTab } from "../../components/KineticDock";
import { LaunchButton } from "../../components/LaunchButton";

interface InstanceOverviewViewProps {
  instance: InstanceSummary_Serialize;
  progress?: TaskProgressEvent_Serialize;
  onLaunch: (mode: LaunchMode, quickPlayServer?: string, quickPlayWorld?: string) => void;
  onStop: () => void;
  onCancelLaunch: () => void;
  onOpenFolder: () => void;
  onSelectTab: (tab: InstanceTab) => void;
  onUpdated: () => void;
  onNotify: (title: string, msg?: string) => void;
}

export function InstanceOverviewView({
  instance,
  progress,
  onLaunch,
  onStop,
  onCancelLaunch,
  onOpenFolder,
  onSelectTab,
  onUpdated,
  onNotify,
}: InstanceOverviewViewProps) {
  const [overview, setOverview] = useState<InstanceOverview_Serialize | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  // Launch options
  const [mode, setMode] = useState<LaunchMode>("normal");
  const [quickPlayServer, setQuickPlayServer] = useState("");
  const [quickPlayWorld, setQuickPlayWorld] = useState("");

  // Notes editor
  const [notes, setNotes] = useState("");
  const [notesDirty, setNotesDirty] = useState(false);
  const [savingNotes, setSavingNotes] = useState(false);

  const loadOverview = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const data = await api.instanceGetOverview(instance.id);
      setOverview(data);
      setNotes(data.manifest.notes);
      setNotesDirty(false);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoading(false);
    }
  }, [instance.id]);

  useEffect(() => {
    loadOverview();
  }, [loadOverview]);

  async function handleSaveNotes() {
    setSavingNotes(true);
    setError(null);
    try {
      await api.instanceUpdate(instance.id, { notes });
      setNotesDirty(false);
      onUpdated();
      onNotify("Notas salvas");
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setSavingNotes(false);
    }
  }

  if (loading && !overview) {
    return (
      <div className="flex h-64 items-center justify-center text-xs text-onyx-muted">
        <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
        Carregando resumo da instancia...
      </div>
    );
  }

  const counts = overview?.counts;
  const contentCards: {
    tab: InstanceTab;
    label: string;
    value: string;
    sub: string;
    icon: typeof Package;
  }[] = [
    {
      tab: "mods",
      label: "Mods",
      value: counts ? `${counts.modsEnabled}/${counts.modsTotal}` : "--",
      sub: "ativos / instalados",
      icon: Package,
    },
    {
      tab: "worlds",
      label: "Mundos",
      value: counts ? String(counts.worldsCount) : "--",
      sub: "em saves/",
      icon: Globe,
    },
    {
      tab: "servers",
      label: "Servidores",
      value: counts ? String(counts.serversCount) : "--",
      sub: "em servers.dat",
      icon: Server,
    },
    {
      tab: "resourcepacks",
      label: "Resourcepacks",
      value: counts ? String(counts.resourcepacksCount) : "--",
      sub: "texturas locais",
      icon: Palette,
    },
    {
      tab: "shaders",
      label: "Shaders",
      value: counts ? String(counts.shaderpacksCount) : "--",
      sub: "pacotes de shader",
      icon: Sparkles,
    },
    {
      tab: "screenshots",
      label: "Capturas",
      value: counts ? String(counts.screenshotsCount) : "--",
      sub: "imagens PNG",
      icon: Image,
    },
  ];

  return (
    <div className="mx-auto flex w-full max-w-6xl flex-col gap-5 p-6">
      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {/* Launch Deck */}
      <section className="onyx-facet rounded-2xl border border-onyx-border bg-onyx-surface p-5">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="space-y-1">
            <h2 className="text-sm font-semibold text-onyx-ink">Painel de Lancamento</h2>
            <p className="text-xs text-onyx-secondary">
              Ultimo acesso:{" "}
              <span className="font-mono-tech text-onyx-ink">
                {formatRelativeUtc(instance.lastLaunchedAtUtc)}
              </span>{" "}
              · Tempo total:{" "}
              <span className="font-mono-tech text-onyx-accent">
                {formatPlaytime(instance.totalPlaytimeSecs)}
              </span>
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={loadOverview}
              title="Atualizar resumo"
              className="anim-btn inline-flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
            >
              <RefreshCw size={14} className={loading ? "spin-fast" : ""} />
            </button>
            <button
              type="button"
              onClick={onOpenFolder}
              className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
            >
              <FolderOpen size={14} />
              <span>Abrir Pasta</span>
            </button>
            <LaunchButton
              runState={instance.runState}
              progress={progress}
              onLaunch={() =>
                onLaunch(
                  mode,
                  quickPlayServer.trim() || undefined,
                  quickPlayWorld.trim() || undefined,
                )
              }
              onStop={onStop}
              onCancel={onCancelLaunch}
            />
          </div>
        </div>

        {/* Mode & QuickPlay Row */}
        <div className="mt-4 grid grid-cols-1 gap-3 border-t border-onyx-border pt-4 md:grid-cols-3">
          <div className="space-y-1">
            <label className="text-[11px] font-medium text-onyx-secondary">Modo de inicio</label>
            <div className="grid grid-cols-3 gap-1 rounded-lg border border-onyx-border bg-onyx-canvas p-1">
              {(["normal", "offline", "demo"] as LaunchMode[]).map((m) => (
                <button
                  key={m}
                  type="button"
                  onClick={() => setMode(m)}
                  className={`anim-btn cursor-pointer rounded-md py-1 text-[11px] font-medium capitalize ${
                    mode === m
                      ? "bg-onyx-accent/18 text-onyx-accent"
                      : "text-onyx-secondary hover:text-onyx-ink"
                  }`}
                >
                  {m}
                </button>
              ))}
            </div>
          </div>

          <div className="space-y-1">
            <label className="flex items-center justify-between text-[11px] font-medium text-onyx-secondary">
              <span>QuickPlay Servidor</span>
              {overview && !overview.supportsQuickPlay ? (
                <span className="font-mono-tech text-[10px] text-onyx-muted">MC 1.20+</span>
              ) : null}
            </label>
            <input
              type="text"
              value={quickPlayServer}
              onChange={(e) => {
                setQuickPlayServer(e.target.value);
                if (e.target.value) setQuickPlayWorld("");
              }}
              disabled={overview ? !overview.supportsQuickPlay : false}
              placeholder="play.exemplo.net"
              className="font-mono-tech h-8 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none disabled:opacity-45"
            />
          </div>

          <div className="space-y-1">
            <label className="flex items-center justify-between text-[11px] font-medium text-onyx-secondary">
              <span>QuickPlay Mundo</span>
              {overview?.supportsQuickPlay ? (
                <span className="inline-flex items-center gap-1 text-[10px] text-onyx-accent">
                  <Zap size={10} /> Suportado
                </span>
              ) : null}
            </label>
            <input
              type="text"
              value={quickPlayWorld}
              onChange={(e) => {
                setQuickPlayWorld(e.target.value);
                if (e.target.value) setQuickPlayServer("");
              }}
              disabled={overview ? !overview.supportsQuickPlay : false}
              placeholder="Nome da pasta em saves/"
              className="font-mono-tech h-8 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none disabled:opacity-45"
            />
          </div>
        </div>
      </section>

      {/* Content Counters Grid */}
      <section className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
        {contentCards.map((card, idx) => {
          const Icon = card.icon;
          return (
            <button
              key={card.tab}
              type="button"
              onClick={() => onSelectTab(card.tab)}
              style={{ animationDelay: `${idx * 24}ms` }}
              className="stagger-in onyx-card onyx-facet group flex cursor-pointer flex-col items-start gap-2 rounded-xl border border-onyx-border bg-onyx-surface p-3.5 text-left"
            >
              <div className="flex w-full items-center justify-between">
                <span className="flex h-8 w-8 items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary transition-colors group-hover:border-onyx-accent/45 group-hover:text-onyx-accent">
                  <Icon size={15} strokeWidth={1.8} />
                </span>
                <span className="font-mono-tech text-lg font-bold text-onyx-ink">{card.value}</span>
              </div>
              <div>
                <div className="text-xs font-semibold text-onyx-ink">{card.label}</div>
                <div className="text-[11px] text-onyx-muted">{card.sub}</div>
              </div>
            </button>
          );
        })}
      </section>

      {/* Effective Runtime, Disk & Memory */}
      <section className="grid grid-cols-1 gap-4 md:grid-cols-3">
        <div className="onyx-facet rounded-xl border border-onyx-border bg-onyx-surface p-4">
          <div className="flex items-center justify-between">
            <span className="inline-flex items-center gap-2 text-xs font-semibold text-onyx-ink">
              <MemoryStick size={14} className="text-onyx-accent" />
              Memoria Efetiva
            </span>
            <span
              className={`font-mono-tech rounded border px-1.5 py-0.5 text-[10px] ${
                overview?.memoryIsOverride
                  ? "border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent"
                  : "border-onyx-border bg-onyx-canvas text-onyx-muted"
              }`}
            >
              {overview?.memoryIsOverride ? "Override" : "Global"}
            </span>
          </div>
          <div className="font-mono-tech mt-3 text-base font-bold text-onyx-ink">
            {overview
              ? `${overview.effectiveMemory.minMb} MB - ${overview.effectiveMemory.maxMb} MB`
              : "--"}
          </div>
          <button
            type="button"
            onClick={() => onSelectTab("settings")}
            className="mt-2 cursor-pointer text-[11px] text-onyx-accent hover:underline"
          >
            Ajustar em Configuracoes
          </button>
        </div>

        <div className="onyx-facet rounded-xl border border-onyx-border bg-onyx-surface p-4">
          <div className="flex items-center justify-between">
            <span className="inline-flex items-center gap-2 text-xs font-semibold text-onyx-ink">
              <Cpu size={14} className="text-onyx-accent" />
              Java Efetivo
            </span>
            <span
              className={`font-mono-tech rounded border px-1.5 py-0.5 text-[10px] ${
                overview?.javaIsOverride
                  ? "border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent"
                  : "border-onyx-border bg-onyx-canvas text-onyx-muted"
              }`}
            >
              {overview?.javaIsOverride ? "Override" : "Global"}
            </span>
          </div>
          <div className="font-mono-tech mt-3 truncate text-sm font-bold text-onyx-ink">
            {overview?.effectiveJava
              ? `Java ${overview.effectiveJava.major} (${overview.effectiveJava.vendor})`
              : "Auto-selecao no lancamento"}
          </div>
          <p className="font-mono-tech mt-1 truncate text-[11px] text-onyx-muted">
            {overview?.effectiveJava?.path ?? "Detectado automaticamente para esta versao"}
          </p>
        </div>

        <div className="onyx-facet rounded-xl border border-onyx-border bg-onyx-surface p-4">
          <div className="flex items-center justify-between">
            <span className="inline-flex items-center gap-2 text-xs font-semibold text-onyx-ink">
              <HardDrive size={14} className="text-onyx-accent" />
              Uso em Disco
            </span>
            <span className="font-mono-tech text-[10px] text-onyx-muted">minecraft/</span>
          </div>
          <div className="font-mono-tech mt-3 text-base font-bold text-onyx-ink">
            {formatBytes(overview?.diskUsageBytes)}
          </div>
          <p className="mt-1 text-[11px] text-onyx-muted">
            Inclui mods, mundos, packs, logs e capturas.
          </p>
        </div>
      </section>

      {/* Bottom Split: Recent Sessions + Notes */}
      <section className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <div className="onyx-facet flex flex-col rounded-xl border border-onyx-border bg-onyx-surface p-4">
          <div className="flex items-center justify-between">
            <span className="inline-flex items-center gap-2 text-xs font-semibold text-onyx-ink">
              <Clock size={14} className="text-onyx-accent" />
              Sessoes Recentes
            </span>
            <span className="font-mono-tech text-[11px] text-onyx-muted">
              {overview?.recentSessions.length ?? 0} registros
            </span>
          </div>
          <div className="mt-3 flex-1 space-y-1.5">
            {overview && overview.recentSessions.length > 0 ? (
              overview.recentSessions.slice(0, 6).map((sess) => (
                <div
                  key={sess.id}
                  className="flex items-center justify-between rounded-lg border border-onyx-border bg-onyx-canvas/60 px-3 py-2 text-xs"
                >
                  <span className="text-onyx-secondary">
                    {formatRelativeUtc(sess.startedAtUtc)}
                  </span>
                  <span className="font-mono-tech font-medium text-onyx-ink">
                    {formatPlaytime(sess.durationSecs)}
                  </span>
                </div>
              ))
            ) : (
              <div className="flex h-32 items-center justify-center rounded-lg border border-dashed border-onyx-border text-xs text-onyx-muted">
                Nenhuma sessao registrada ainda.
              </div>
            )}
          </div>
        </div>

        <div className="onyx-facet flex flex-col rounded-xl border border-onyx-border bg-onyx-surface p-4">
          <div className="flex items-center justify-between">
            <span className="text-xs font-semibold text-onyx-ink">Notas da Instancia</span>
            {notesDirty ? (
              <button
                type="button"
                onClick={handleSaveNotes}
                disabled={savingNotes}
                className="anim-btn inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-md bg-onyx-accent px-2.5 text-[11px] font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
              >
                <Save size={12} />
                <span>{savingNotes ? "Salvando..." : "Salvar"}</span>
              </button>
            ) : null}
          </div>
          <textarea
            value={notes}
            onChange={(e) => {
              setNotes(e.target.value);
              setNotesDirty(true);
            }}
            rows={5}
            placeholder="Anote seeds, mods pendentes, configuracoes de shader ou regras do servidor..."
            className="mt-3 w-full flex-1 resize-none rounded-lg border border-onyx-border bg-onyx-canvas p-3 text-xs leading-relaxed text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
          />
        </div>
      </section>
    </div>
  );
}
