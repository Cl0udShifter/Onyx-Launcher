import { useEffect, useState } from "react";
import {
  Check,
  Download,
  Loader2,
  Package,
  Search,
  Sparkles,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  InstanceSummary_Serialize,
  ModProjectSummary_Serialize,
  ModSearchSort,
  ModVersionSummary,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { createTaskId, formatBytes, formatDownloads } from "../lib/format";
import { LoaderBadge } from "../components/BrandIcons";
import { ErrorBanner } from "../components/ErrorBanner";

interface ModrinthScreenProps {
  instances: InstanceSummary_Serialize[];
  initialInstanceId?: string | null;
  onModInstalled: (modName: string, instanceName: string) => void;
  onCreateInstance: () => void;
}

const SORT_OPTIONS: { id: ModSearchSort; label: string }[] = [
  { id: "relevance", label: "Relevancia" },
  { id: "downloads", label: "Downloads" },
  { id: "follows", label: "Seguidores" },
  { id: "updated", label: "Atualizados" },
  { id: "newest", label: "Recentes" },
];

export function ModrinthScreen({
  instances,
  initialInstanceId,
  onModInstalled,
  onCreateInstance,
}: ModrinthScreenProps) {
  const [targetId, setTargetId] = useState<string>(
    initialInstanceId ?? instances[0]?.id ?? "",
  );
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<ModSearchSort>("downloads");
  const [hits, setHits] = useState<ModProjectSummary_Serialize[]>([]);
  const [totalHits, setTotalHits] = useState<number>(0);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [expandedProject, setExpandedProject] = useState<string | null>(null);
  const [versionsByProject, setVersionsByProject] = useState<
    Record<string, ModVersionSummary[]>
  >({});
  const [loadingVersions, setLoadingVersions] = useState<string | null>(null);
  const [installingId, setInstallingId] = useState<string | null>(null);
  const [installProgress, setInstallProgress] =
    useState<TaskProgressEvent_Serialize | null>(null);
  const [installedVersions, setInstalledVersions] = useState<Set<string>>(new Set());

  useEffect(() => {
    if (initialInstanceId) setTargetId(initialInstanceId);
  }, [initialInstanceId]);

  useEffect(() => {
    if (!targetId && instances[0]) setTargetId(instances[0].id);
  }, [instances, targetId]);

  const targetInstance = instances.find((i) => i.id === targetId) ?? null;

  useEffect(() => {
    if (!targetInstance) return;
    let active = true;
    setLoading(true);
    setError(null);
    const timer = window.setTimeout(() => {
      api
        .contentSearchMods({
          query,
          minecraftVersion: targetInstance.minecraftVersion,
          loader: targetInstance.loader,
          offset: 0,
          limit: 20,
          sort,
        })
        .then((res) => {
          if (!active) return;
          setHits(res.hits);
          setTotalHits(res.totalHits ?? res.hits.length);
        })
        .catch((err) => {
          if (active) setError(normalizeCoreError(err));
        })
        .finally(() => {
          if (active) setLoading(false);
        });
    }, 160);

    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [query, sort, targetInstance?.id, targetInstance?.minecraftVersion, targetInstance?.loader]);

  async function handleExpandVersions(projectId: string) {
    if (!targetInstance) return;
    if (expandedProject === projectId) {
      setExpandedProject(null);
      return;
    }
    setExpandedProject(projectId);
    if (versionsByProject[projectId]) return;
    setLoadingVersions(projectId);
    try {
      const list = await api.contentListModVersions(
        projectId,
        targetInstance.minecraftVersion,
        targetInstance.loader,
      );
      setVersionsByProject((prev) => ({ ...prev, [projectId]: list }));
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoadingVersions(null);
    }
  }

  async function handleInstall(project: ModProjectSummary_Serialize, version: ModVersionSummary) {
    if (!targetInstance) return;
    setInstallingId(version.versionId);
    setInstallProgress(null);
    setError(null);
    try {
      const taskId = createTaskId("mod");
      await api.contentInstallMod(targetInstance.id, version.versionId, taskId, (ev) => {
        setInstallProgress(ev);
      });
      setInstalledVersions((prev) => new Set(prev).add(version.versionId));
      onModInstalled(project.title, targetInstance.name);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setInstallingId(null);
      setInstallProgress(null);
    }
  }

  if (instances.length === 0) {
    return (
      <div className="flex h-full items-center justify-center p-6">
        <div className="stagger-in onyx-facet max-w-md rounded-2xl border border-onyx-border bg-onyx-surface p-8 text-center">
          <Package size={28} className="mx-auto text-onyx-accent" />
          <h2 className="mt-3 text-sm font-semibold text-onyx-ink">
            Crie uma instancia antes de instalar mods
          </h2>
          <p className="mt-1 text-xs text-onyx-secondary">
            O Modrinth filtra automaticamente mods compativeis com a versao e loader da instancia
            selecionada.
          </p>
          <button
            type="button"
            onClick={onCreateInstance}
            className="anim-btn mt-4 cursor-pointer rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent"
          >
            Nova Instancia
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-5 p-6">
      {/* Top Filter & Target Instance */}
      <div className="onyx-facet flex flex-wrap items-center justify-between gap-3 rounded-xl border border-onyx-border bg-onyx-surface p-3.5">
        <div className="flex flex-wrap items-center gap-2.5">
          <div className="relative">
            <Search
              size={14}
              className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-onyx-accent"
            />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Buscar no Modrinth (Sodium, Iris, Create...)"
              className="h-9 w-72 rounded-lg border border-onyx-border bg-onyx-canvas pl-8 pr-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
            />
          </div>

          <select
            value={sort}
            onChange={(e) => setSort(e.target.value as ModSearchSort)}
            aria-label="Ordenar mods"
            className="h-9 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
          >
            {SORT_OPTIONS.map((o) => (
              <option key={o.id} value={o.id} className="bg-onyx-dock">
                Ordenar: {o.label}
              </option>
            ))}
          </select>
        </div>

        <div className="flex items-center gap-2">
          <span className="text-xs text-onyx-muted">Instancia alvo:</span>
          <select
            value={targetId}
            onChange={(e) => {
              setTargetId(e.target.value);
              setExpandedProject(null);
              setVersionsByProject({});
            }}
            aria-label="Instancia alvo"
            className="h-9 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs font-medium text-onyx-ink focus:border-onyx-accent focus:outline-none"
          >
            {instances.map((i) => (
              <option key={i.id} value={i.id} className="bg-onyx-dock">
                {i.name} ({i.minecraftVersion})
              </option>
            ))}
          </select>
          {targetInstance ? <LoaderBadge loader={targetInstance.loader} compact /> : null}
        </div>
      </div>

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {installProgress ? (
        <div className="stagger-in flex items-center justify-between gap-3 rounded-xl border border-onyx-accent/45 bg-onyx-surface px-4 py-2.5 text-xs">
          <div className="flex items-center gap-2 text-onyx-ink">
            <Loader2 size={14} className="spin-fast text-onyx-accent" />
            <span>{installProgress.message}</span>
          </div>
          <span className="font-mono-tech text-onyx-accent">
            {installProgress.current ?? 0}%
          </span>
        </div>
      ) : null}

      {/* Results Header */}
      <div className="flex items-center justify-between text-xs text-onyx-muted">
        <span>
          {loading
            ? "Buscando projetos compativeis..."
            : `${totalHits} projetos compativeis com ${targetInstance?.minecraftVersion ?? ""}`}
        </span>
      </div>

      {/* Results Grid */}
      {loading ? (
        <div className="grid grid-cols-1 gap-3.5 lg:grid-cols-2">
          {[0, 1, 2, 3].map((k) => (
            <div
              key={k}
              className="h-32 rounded-xl border border-onyx-border bg-onyx-surface/70 opacity-60"
            />
          ))}
        </div>
      ) : hits.length === 0 ? (
        <div className="rounded-xl border border-onyx-border bg-onyx-surface p-10 text-center">
          <Sparkles size={24} className="mx-auto text-onyx-muted" />
          <p className="mt-2 text-xs font-medium text-onyx-ink">
            Nenhum mod encontrado para "{query}".
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-3.5 lg:grid-cols-2">
          {hits.map((mod, idx) => {
            const expanded = expandedProject === mod.projectId;
            const versions = versionsByProject[mod.projectId] ?? [];
            return (
              <article
                key={mod.projectId}
                style={{ animationDelay: `${Math.min(idx, 7) * 30}ms` }}
                className="stagger-in anim-card onyx-facet flex flex-col justify-between gap-3 rounded-xl border border-onyx-border bg-onyx-surface p-4 hover:border-onyx-border-strong"
              >
                <div className="flex items-start justify-between gap-3">
                  <div className="flex min-w-0 items-start gap-3">
                    {mod.iconUrl ? (
                      <img
                        src={mod.iconUrl}
                        alt=""
                        className="h-11 w-11 shrink-0 rounded-xl border border-onyx-border object-cover"
                      />
                    ) : (
                      <div className="card-icon-nudge flex h-11 w-11 shrink-0 items-center justify-center rounded-xl border border-onyx-border bg-onyx-raised text-onyx-accent">
                        <Package size={20} />
                      </div>
                    )}
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <h3 className="truncate text-sm font-semibold text-onyx-ink">
                          {mod.title}
                        </h3>
                        <span className="text-[11px] text-onyx-muted">por {mod.author}</span>
                      </div>
                      <p className="mt-1 line-clamp-2 text-xs text-onyx-secondary">
                        {mod.description}
                      </p>
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => handleExpandVersions(mod.projectId)}
                    className={`anim-btn shrink-0 cursor-pointer rounded-lg border px-3 py-1.5 text-xs font-semibold ${
                      expanded
                        ? "border-onyx-accent bg-onyx-accent/15 text-onyx-accent"
                        : "border-onyx-border-strong bg-onyx-raised text-onyx-ink hover:border-onyx-accent/50"
                    }`}
                  >
                    {expanded ? "Fechar" : "Versoes"}
                  </button>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-2 border-t border-onyx-border pt-2.5">
                  <div className="flex flex-wrap items-center gap-1.5">
                    {mod.categories.slice(0, 3).map((cat) => (
                      <span
                        key={cat}
                        className="rounded-md border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] capitalize text-onyx-secondary"
                      >
                        {cat}
                      </span>
                    ))}
                  </div>
                  <span className="font-mono-tech inline-flex items-center gap-1 text-[11px] text-onyx-muted">
                    <Download size={12} />
                    {formatDownloads(mod.downloads)}
                  </span>
                </div>

                {expanded ? (
                  <div className="stagger-in space-y-1.5 rounded-lg border border-onyx-border bg-onyx-canvas p-2.5">
                    {loadingVersions === mod.projectId ? (
                      <div className="flex items-center gap-2 py-2 text-xs text-onyx-muted">
                        <Loader2 size={13} className="spin-fast text-onyx-accent" />
                        Carregando versoes compativeis...
                      </div>
                    ) : versions.length === 0 ? (
                      <p className="py-1 text-xs text-onyx-muted">
                        Nenhuma versao compativel para {targetInstance?.minecraftVersion}.
                      </p>
                    ) : (
                      versions.slice(0, 4).map((ver) => {
                        const isInstalled = installedVersions.has(ver.versionId);
                        const isInstalling = installingId === ver.versionId;
                        return (
                          <div
                            key={ver.versionId}
                            className="flex items-center justify-between gap-2 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 py-2"
                          >
                            <div className="min-w-0">
                              <div className="font-mono-tech truncate text-xs font-medium text-onyx-ink">
                                {ver.versionNumber}
                              </div>
                              <div className="font-mono-tech text-[10px] text-onyx-muted">
                                {ver.releaseType} · {formatBytes(ver.fileSize)}
                              </div>
                            </div>
                            <button
                              type="button"
                              disabled={isInstalling || isInstalled}
                              onClick={() => handleInstall(mod, ver)}
                              className={`anim-btn inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold disabled:cursor-default ${
                                isInstalled
                                  ? "border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent"
                                  : "bg-onyx-accent text-onyx-on-accent hover:bg-onyx-accent-hover"
                              }`}
                            >
                              {isInstalling ? (
                                <Loader2 size={12} className="spin-fast" />
                              ) : isInstalled ? (
                                <Check size={12} />
                              ) : (
                                <Download size={12} />
                              )}
                              {isInstalled ? "Instalado" : "Instalar"}
                            </button>
                          </div>
                        );
                      })
                    )}
                  </div>
                ) : null}
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
}
