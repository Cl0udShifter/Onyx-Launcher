import { useMemo, useState } from "react";
import {
  AlertTriangle,
  Clock,
  FolderOpen,
  Layers,
  Play,
  Plus,
  Search,
  Settings2,
  Terminal,
} from "lucide-react";
import type {
  InstanceSummary_Serialize,
  LoaderKind,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import { formatPlaytime, formatRelativeUtc, getLoaderMeta } from "../lib/format";
import { InstanceCrestIcon, LoaderBadge } from "../components/BrandIcons";
import { LaunchButton } from "../components/LaunchButton";

interface LibraryScreenProps {
  instances: InstanceSummary_Serialize[];
  loading: boolean;
  progressByInstance: Record<string, TaskProgressEvent_Serialize | undefined>;
  onLaunch: (id: string) => void;
  onStop: (id: string) => void;
  onCancelLaunch: (id: string) => void;
  onInspect: (id: string) => void;
  onOpenFolder: (id: string) => void;
  onOpenConsole: (id: string) => void;
  onCreateInstance: () => void;
}

const LOADER_FILTERS: { id: LoaderKind | "all"; label: string }[] = [
  { id: "all", label: "Todos" },
  { id: "fabric", label: "Fabric" },
  { id: "neoForge", label: "NeoForge" },
  { id: "forge", label: "Forge" },
  { id: "quilt", label: "Quilt" },
  { id: "vanilla", label: "Vanilla" },
];

export function LibraryScreen({
  instances,
  loading,
  progressByInstance,
  onLaunch,
  onStop,
  onCancelLaunch,
  onInspect,
  onOpenFolder,
  onOpenConsole,
  onCreateInstance,
}: LibraryScreenProps) {
  const [search, setSearch] = useState("");
  const [loaderFilter, setLoaderFilter] = useState<LoaderKind | "all">("all");

  const recentInstances = useMemo(() => {
    return [...instances]
      .filter((i) => i.lastLaunchedAtUtc)
      .sort((a, b) => Date.parse(b.lastLaunchedAtUtc ?? "") - Date.parse(a.lastLaunchedAtUtc ?? ""))
      .slice(0, 3);
  }, [instances]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return instances.filter((inst) => {
      if (loaderFilter !== "all" && inst.loader !== loaderFilter) return false;
      if (!q) return true;
      return (
        inst.name.toLowerCase().includes(q) ||
        inst.minecraftVersion.toLowerCase().includes(q) ||
        getLoaderMeta(inst.loader).label.toLowerCase().includes(q)
      );
    });
  }, [instances, search, loaderFilter]);

  if (loading) {
    return (
      <div className="space-y-6 p-6">
        <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
          {[0, 1, 2].map((k) => (
            <div
              key={k}
              className="h-24 rounded-xl border border-onyx-border bg-onyx-surface/70 opacity-60"
            />
          ))}
        </div>
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
          {[0, 1, 2, 3, 4, 5].map((k) => (
            <div
              key={k}
              className="h-36 rounded-xl border border-onyx-border bg-onyx-surface/70 opacity-60"
            />
          ))}
        </div>
      </div>
    );
  }

  if (instances.length === 0) {
    return (
      <div className="flex h-full items-center justify-center p-6">
        <div className="stagger-in onyx-facet max-w-md rounded-2xl border border-onyx-border bg-onyx-surface p-8 text-center">
          <div className="mx-auto flex h-14 w-14 items-center justify-center rounded-2xl border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
            <Layers size={26} strokeWidth={1.75} />
          </div>
          <h2 className="mt-4 text-base font-semibold text-onyx-ink">
            Nenhuma instancia criada
          </h2>
          <p className="mt-1.5 text-xs text-onyx-secondary">
            Crie sua primeira instancia Vanilla, Fabric, NeoForge, Forge ou Quilt com diretorio e
            nativos isolados.
          </p>
          <button
            type="button"
            onClick={onCreateInstance}
            className="anim-btn mt-5 inline-flex cursor-pointer items-center gap-2 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
          >
            <Plus size={15} />
            Criar primeira instancia
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-6 p-6">
      {/* Jump In Strip */}
      {recentInstances.length > 0 && !search && loaderFilter === "all" ? (
        <section aria-labelledby="jump-in-heading" className="space-y-3">
          <div className="flex items-center justify-between">
            <h2 id="jump-in-heading" className="text-xs font-semibold text-onyx-secondary">
              Voltar a jogar
            </h2>
            <span className="font-mono-tech text-[11px] text-onyx-muted">
              Acesso rapido em 1 clique
            </span>
          </div>
          <div className="grid grid-cols-1 gap-3.5 md:grid-cols-3">
            {recentInstances.map((inst, idx) => (
              <div
                key={`recent_${inst.id}`}
                onClick={() => onInspect(inst.id)}
                style={{ animationDelay: `${idx * 35}ms` }}
                className={`stagger-in anim-card onyx-facet flex cursor-pointer items-center justify-between gap-3 rounded-xl border bg-onyx-surface p-3.5 ${
                  inst.runState === "running"
                    ? "border-status-running/45"
                    : inst.runState === "crashed"
                      ? "border-status-danger/45"
                      : "border-onyx-border hover:border-onyx-border-strong"
                }`}
              >
                <div className="flex min-w-0 items-center gap-3">
                  <div className="card-icon-nudge flex h-10 w-10 shrink-0 items-center justify-center rounded-xl border border-onyx-border bg-onyx-raised text-onyx-accent">
                    <InstanceCrestIcon iconKey={inst.iconKey} size={19} />
                  </div>
                  <div className="min-w-0">
                    <div className="truncate text-[13px] font-semibold text-onyx-ink">
                      {inst.name}
                    </div>
                    <div className="font-mono-tech mt-0.5 flex items-center gap-1.5 text-[11px] text-onyx-secondary">
                      <span>{inst.minecraftVersion}</span>
                      <span className="text-onyx-muted">·</span>
                      <span>{getLoaderMeta(inst.loader).label}</span>
                    </div>
                  </div>
                </div>
                <LaunchButton
                  compact
                  runState={inst.runState}
                  progress={progressByInstance[inst.id]}
                  onLaunch={() => onLaunch(inst.id)}
                  onStop={() => onStop(inst.id)}
                  onCancel={() => onCancelLaunch(inst.id)}
                />
              </div>
            ))}
          </div>
        </section>
      ) : null}

      {/* Filter & Group Bar */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <div className="relative">
            <Search
              size={14}
              className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-onyx-muted"
            />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Filtrar biblioteca..."
              className="h-8 w-56 rounded-lg border border-onyx-border bg-onyx-surface pl-8 pr-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
            />
          </div>
          <div className="flex flex-wrap items-center gap-1">
            {LOADER_FILTERS.map((f) => {
              const active = loaderFilter === f.id;
              return (
                <button
                  key={f.id}
                  type="button"
                  onClick={() => setLoaderFilter(f.id)}
                  className={`anim-btn h-8 cursor-pointer rounded-lg border px-2.5 text-xs font-medium ${
                    active
                      ? "border-onyx-accent/50 bg-onyx-accent/14 text-onyx-accent"
                      : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
                  }`}
                >
                  {f.label}
                </button>
              );
            })}
          </div>
        </div>
      </div>

      {/* Instance Grid */}
      {filtered.length === 0 ? (
        <div className="rounded-xl border border-onyx-border bg-onyx-surface p-8 text-center">
          <p className="text-xs font-medium text-onyx-ink">
            Nenhuma instancia corresponde aos filtros atuais.
          </p>
          <button
            type="button"
            onClick={() => {
              setSearch("");
              setLoaderFilter("all");
            }}
            className="mt-2 cursor-pointer text-xs font-medium text-onyx-accent hover:underline"
          >
            Limpar filtros
          </button>
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4">
          {filtered.map((inst, idx) => (
                      <article
                        key={inst.id}
                        onClick={() => onInspect(inst.id)}
                        style={{ animationDelay: `${Math.min(idx, 7) * 35}ms` }}
                        className={`group stagger-in anim-card onyx-facet flex cursor-pointer flex-col justify-between gap-3.5 rounded-xl border bg-onyx-surface p-4 ${
                          inst.runState === "running"
                            ? "border-status-running/45"
                            : inst.runState === "crashed"
                              ? "border-status-danger/45"
                              : inst.runState === "preparing"
                                ? "border-onyx-accent/50"
                                : "border-onyx-border hover:border-onyx-border-strong"
                        }`}
                      >
                        <div className="flex items-start justify-between gap-2.5">
                          <div className="flex min-w-0 items-center gap-3">
                            <div className="card-icon-nudge flex h-10 w-10 shrink-0 items-center justify-center rounded-xl border border-onyx-border bg-onyx-raised text-onyx-accent">
                              <InstanceCrestIcon iconKey={inst.iconKey} size={19} />
                            </div>
                            <div className="min-w-0">
                              <h3 className="truncate text-sm font-semibold text-onyx-ink">
                                {inst.name}
                              </h3>
                              <div className="mt-1 flex flex-wrap items-center gap-1.5">
                                <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[11px] leading-none text-onyx-ink">
                                  {inst.minecraftVersion}
                                </span>
                                <LoaderBadge loader={inst.loader} compact />
                              </div>
                            </div>
                          </div>

                          <LaunchButton
                            compact
                            runState={inst.runState}
                            progress={progressByInstance[inst.id]}
                            onLaunch={() => onLaunch(inst.id)}
                            onStop={() => onStop(inst.id)}
                            onCancel={() => onCancelLaunch(inst.id)}
                          />
                        </div>

                        {/* Static Status Badge (no pulsing green dots) */}
                        {inst.runState === "running" || inst.runState === "crashed" ? (
                          <div className="flex items-center gap-2">
                            {inst.runState === "running" ? (
                              <span className="inline-flex items-center gap-1.5 rounded-md border border-status-running/35 bg-status-running/12 px-2 py-0.5 text-[11px] font-medium text-status-running">
                                <Play size={10} fill="currentColor" strokeWidth={0} />
                                Em execucao
                              </span>
                            ) : (
                              <span className="inline-flex items-center gap-1.5 rounded-md border border-status-danger/35 bg-status-danger/12 px-2 py-0.5 text-[11px] font-medium text-status-danger">
                                <AlertTriangle size={11} />
                                Encerrado com erro
                              </span>
                            )}
                          </div>
                        ) : null}

                        {/* Footer Metadata + Quick Actions */}
                        <div className="flex items-center justify-between border-t border-onyx-border pt-2.5">
                          <div className="font-mono-tech flex items-center gap-3 text-[11px] text-onyx-muted">
                            <span className="inline-flex items-center gap-1">
                              <Clock size={12} />
                              {formatPlaytime(inst.totalPlaytimeSecs)}
                            </span>
                            <span>{formatRelativeUtc(inst.lastLaunchedAtUtc)}</span>
                          </div>
                          <div className="card-actions-reveal flex items-center gap-1 opacity-70 group-hover:opacity-100">
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                onOpenFolder(inst.id);
                              }}
                              title="Abrir pasta"
                              aria-label={`Abrir pasta de ${inst.name}`}
                              className="anim-btn cursor-pointer rounded-md p-1.5 text-onyx-secondary hover:bg-onyx-raised hover:text-onyx-ink"
                            >
                              <FolderOpen size={13} />
                            </button>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                onOpenConsole(inst.id);
                              }}
                              title="Ver console"
                              aria-label={`Abrir console de ${inst.name}`}
                              className="anim-btn cursor-pointer rounded-md p-1.5 text-onyx-secondary hover:bg-onyx-raised hover:text-onyx-ink"
                            >
                              <Terminal size={13} />
                            </button>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                onInspect(inst.id);
                              }}
                              title="Ajustes da instancia"
                              aria-label={`Configurar ${inst.name}`}
                              className="anim-btn cursor-pointer rounded-md p-1.5 text-onyx-secondary hover:bg-onyx-raised hover:text-onyx-ink"
                            >
                              <Settings2 size={13} />
                            </button>
                          </div>
                        </div>
                      </article>
          ))}
        </div>
      )}
    </div>
  );
}
