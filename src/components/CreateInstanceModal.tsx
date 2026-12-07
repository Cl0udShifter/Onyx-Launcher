import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  AlertTriangle,
  BookOpen,
  Bug,
  Check,
  ChevronDown,
  ChevronRight,
  Code2,
  Download,
  ExternalLink,
  FileArchive,
  FolderOpen,
  Heart,
  Layers,
  Loader2,
  MessageSquare,
  Package,
  Plus,
  Scale,
  Search,
  SlidersHorizontal,
  Upload,
  X,
} from "lucide-react";
import { api, isTauriRuntime } from "../lib/api";
import type {
  CurseforgeBlockedFile_Serialize,
  InstanceArchiveFormat,
  InstanceArchiveInspectResult_Serialize,
  InstanceManifest_Serialize,
  LoaderKind,
  LoaderVersionSummary,
  MinecraftVersionSummary,
  ModProjectDetail_Serialize,
  ModProjectSummary_Serialize,
  ModSearchSort,
  ModVersionSummary_Serialize,
  MrpackInspectResult_Serialize,
  MrpackOptionalPolicy,
  TaskProgressEvent_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import {
  createTaskId,
  formatBytes,
  formatDownloads,
  formatRelativeUtc,
  getLoaderMeta,
} from "../lib/format";
import {
  INSTANCE_ICON_KEYS,
  INSTANCE_ICON_LABELS,
  InstanceCrestIcon,
  LoaderBadge,
  type InstanceIconKey,
} from "./BrandIcons";
import { CurseforgeBlockedFilesModal } from "./CurseforgeBlockedFilesModal";
import { CurseforgeModpackPane } from "./CurseforgeModpackPane";
import { ErrorBanner } from "./ErrorBanner";
import { MarkdownBody } from "./MarkdownBody";

interface CreateInstanceModalProps {
  open: boolean;
  onClose: () => void;
  onCreated: (manifest: InstanceManifest_Serialize) => void;
}

type ModalTab = "custom" | "modrinth" | "import";

const LOADERS: LoaderKind[] = ["vanilla", "fabric", "neoForge", "forge", "quilt"];

const MODPACK_LOADERS: { id: LoaderKind | "all"; label: string }[] = [
  { id: "all", label: "Loader: Todos" },
  { id: "fabric", label: "Fabric" },
  { id: "neoForge", label: "NeoForge" },
  { id: "forge", label: "Forge" },
  { id: "quilt", label: "Quilt" },
];

const SORT_OPTIONS: { id: ModSearchSort; label: string }[] = [
  { id: "downloads", label: "Downloads" },
  { id: "relevance", label: "Relevância" },
  { id: "follows", label: "Seguidores" },
  { id: "updated", label: "Atualizados" },
  { id: "newest", label: "Recentes" },
];

const OPTIONAL_POLICY_OPTIONS: { id: MrpackOptionalPolicy; label: string }[] = [
  { id: "enable", label: "Ativar todos" },
  { id: "disable", label: "Instalar desativados" },
  { id: "skip", label: "Ignorar opcionais" },
];

function getArchiveFormatBadge(format: InstanceArchiveFormat): {
  label: string;
  className: string;
} {
  switch (format) {
    case "onyx":
      return {
        label: "Onyx .zip",
        className: "border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent",
      };
    case "prism":
      return {
        label: "Prism / MultiMC",
        className: "border-onyx-border-strong bg-onyx-raised text-onyx-ink",
      };
    case "modrinth":
      return {
        label: "Modrinth .mrpack",
        className: "border-onyx-border-strong bg-onyx-raised text-onyx-ink",
      };
    case "curseforge":
      return {
        label: "CurseForge .zip",
        className: "border-onyx-border-strong bg-onyx-raised text-onyx-ink",
      };
  }
}

export function CreateInstanceModal({
  open,
  onClose,
  onCreated,
}: CreateInstanceModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [tab, setTab] = useState<ModalTab>("custom");
  const [error, setError] = useState<ParsedCoreError | null>(null);

  // Shared Minecraft versions list
  const [includeSnapshots, setIncludeSnapshots] = useState(false);
  const [mcVersions, setMcVersions] = useState<MinecraftVersionSummary[]>([]);
  const [loadingVersions, setLoadingVersions] = useState(false);

  // Tab 1: Custom instance state
  const [name, setName] = useState("");
  const [iconKey, setIconKey] = useState<InstanceIconKey>("blocks");
  const [mcVersion, setMcVersion] = useState("1.21.4");
  const [loader, setLoader] = useState<LoaderKind>("fabric");
  const [loaderVersions, setLoaderVersions] = useState<LoaderVersionSummary[]>([]);
  const [loaderVersion, setLoaderVersion] = useState<string>("");
  const [notes, setNotes] = useState("");
  const [submittingCustom, setSubmittingCustom] = useState(false);

  // Tab 2: Modpack Browser state (Modrinth | CurseForge)
  const [mpProvider, setMpProvider] = useState<"modrinth" | "curseforge">("modrinth");
  const [mpQuery, setMpQuery] = useState("");
  const [mpSort, setMpSort] = useState<ModSearchSort>("downloads");
  const [mpMcFilter, setMpMcFilter] = useState<string>("1.21.4");
  const [mpLoaderFilter, setMpLoaderFilter] = useState<LoaderKind | "all">("all");
  const [mpOpenSourceOnly, setMpOpenSourceOnly] = useState(false);
  const [mpHits, setMpHits] = useState<ModProjectSummary_Serialize[]>([]);
  const [mpTotalHits, setMpTotalHits] = useState(0);
  const [mpLoadingList, setMpLoadingList] = useState(false);
  const [mpLoadingMore, setMpLoadingMore] = useState(false);
  const [mpExhausted, setMpExhausted] = useState(false);
  const [mpSelectedIndex, setMpSelectedIndex] = useState(0);
  const [mpDetail, setMpDetail] = useState<ModProjectDetail_Serialize | null>(null);
  const [mpLoadingDetail, setMpLoadingDetail] = useState(false);
  const [mpVersions, setMpVersions] = useState<ModVersionSummary_Serialize[]>([]);
  const [mpSelectedVersionId, setMpSelectedVersionId] = useState<string>("auto");
  const [mpInstanceName, setMpInstanceName] = useState("");
  const [mpIconKey, setMpIconKey] = useState<InstanceIconKey>("sparkles");
  const [mpOptionalPolicy, setMpOptionalPolicy] = useState<MrpackOptionalPolicy>("disable");
  const mpSearchEpochRef = useRef(0);
  const mpNextOffsetRef = useRef(0);
  const mpLoadingMoreRef = useRef(false);
  const mpListScrollRef = useRef<HTMLDivElement>(null);
  const mpLoadMoreSentinelRef = useRef<HTMLDivElement>(null);

  // Tab 3: Unified local archive import state (.zip Onyx/Prism & .mrpack)
  const [mrpackPath, setMrpackPath] = useState<string | null>(null);
  const [inspecting, setInspecting] = useState(false);
  const [archiveInfo, setArchiveInfo] = useState<InstanceArchiveInspectResult_Serialize | null>(
    null,
  );
  const [inspected, setInspected] = useState<MrpackInspectResult_Serialize | null>(null);
  const [importName, setImportName] = useState("");
  const [importIconKey, setImportIconKey] = useState<InstanceIconKey>("blocks");
  const [importOptionalPolicy, setImportOptionalPolicy] = useState<MrpackOptionalPolicy>("disable");
  const [selectedOptionals, setSelectedOptionals] = useState<Set<string>>(new Set());
  const [optionalsExpanded, setOptionalsExpanded] = useState(false);
  const [dragHover, setDragHover] = useState(false);

  // Shared active install/import task state
  const [activeTaskId, setActiveTaskId] = useState<string | null>(null);
  const [activeTaskTitle, setActiveTaskTitle] = useState<string>("");
  const [taskProgress, setTaskProgress] = useState<TaskProgressEvent_Serialize | null>(null);
  const [cancellingTask, setCancellingTask] = useState(false);
  const [pendingBlockedImport, setPendingBlockedImport] = useState<{
    manifest: InstanceManifest_Serialize;
    blockedFiles: CurseforgeBlockedFile_Serialize[];
  } | null>(null);

  const isBusy = submittingCustom || activeTaskId !== null;
  const selectedHit = mpHits[mpSelectedIndex] ?? null;

  const releaseVersions = useMemo(
    () => mcVersions.filter((v) => v.releaseType === "release").slice(0, 40),
    [mcVersions],
  );

  // Keep Modrinth MC filter synced to latest available release by default
  useEffect(() => {
    if (releaseVersions.length === 0) return;
    if (!releaseVersions.some((v) => v.id === mpMcFilter)) {
      setMpMcFilter(releaseVersions[0].id);
    }
  }, [releaseVersions, mpMcFilter]);

  // Sync <dialog> open/close
  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      setError(null);
      if (!dialog.open) dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open]);

  // Load Minecraft versions
  useEffect(() => {
    if (!open) return;
    let active = true;
    setLoadingVersions(true);
    api
      .metaListMinecraftVersions(includeSnapshots)
      .then((list) => {
        if (!active) return;
        setMcVersions(list);
        if (list.length > 0 && !list.some((v) => v.id === mcVersion)) {
          setMcVersion(list[0].id);
        }
      })
      .catch((err) => {
        if (active) setError(normalizeCoreError(err));
      })
      .finally(() => {
        if (active) setLoadingVersions(false);
      });
    return () => {
      active = false;
    };
  }, [open, includeSnapshots]);

  // Load Loader versions for Custom tab
  useEffect(() => {
    if (!open || loader === "vanilla" || !mcVersion) {
      setLoaderVersions([]);
      setLoaderVersion("");
      return;
    }
    let active = true;
    api
      .metaListLoaderVersions(loader, mcVersion)
      .then((list) => {
        if (!active) return;
        setLoaderVersions(list);
        setLoaderVersion(list[0]?.version ?? "");
      })
      .catch((err) => {
        if (active) setError(normalizeCoreError(err));
      });
    return () => {
      active = false;
    };
  }, [open, loader, mcVersion]);

  // Search Modrinth modpacks (debounced) when on Modrinth tab
  const runModpackSearch = useCallback(
    async (reset: boolean) => {
      if (!reset && (mpLoadingMoreRef.current || mpExhausted)) return;
      const epoch = reset ? ++mpSearchEpochRef.current : mpSearchEpochRef.current;
      const offset = reset ? 0 : mpNextOffsetRef.current;
      if (reset) {
        mpLoadingMoreRef.current = false;
        setMpLoadingList(true);
        setMpLoadingMore(false);
        setMpExhausted(false);
      } else {
        mpLoadingMoreRef.current = true;
        setMpLoadingMore(true);
      }
      setError(null);
      try {
        const res = await api.mrpackSearchModpacks({
          query: mpQuery.trim(),
          minecraftVersion: mpMcFilter || null,
          loader: mpLoaderFilter === "all" ? null : mpLoaderFilter,
          offset,
          limit: 20,
          sort: mpSort,
          categories: [],
          openSourceOnly: mpOpenSourceOnly,
        });
        if (epoch !== mpSearchEpochRef.current) return;
        mpNextOffsetRef.current = offset + res.hits.length;
        const total = res.totalHits ?? 0;
        setMpTotalHits(total);
        if (reset) {
          setMpHits(res.hits);
          setMpSelectedIndex(0);
        } else {
          setMpHits((prev) => {
            const seen = new Set(prev.map((h) => h.projectId));
            const next = [...prev];
            for (const item of res.hits) {
              if (!seen.has(item.projectId)) next.push(item);
            }
            return next;
          });
        }
        if (res.hits.length < 20 || offset + res.hits.length >= total) {
          setMpExhausted(true);
        }
      } catch (err) {
        if (epoch === mpSearchEpochRef.current) {
          setError(normalizeCoreError(err));
        }
      } finally {
        if (epoch === mpSearchEpochRef.current) {
          mpLoadingMoreRef.current = false;
          setMpLoadingList(false);
          setMpLoadingMore(false);
        }
      }
    },
    [mpQuery, mpSort, mpMcFilter, mpLoaderFilter, mpOpenSourceOnly, mpExhausted],
  );

  const mpHasMore = !mpExhausted && mpHits.length < mpTotalHits;

  useEffect(() => {
    if (!open || tab !== "modrinth") return;
    const handle = window.setTimeout(() => {
      runModpackSearch(true);
    }, 220);
    return () => window.clearTimeout(handle);
  }, [open, tab, mpQuery, mpSort, mpMcFilter, mpLoaderFilter, mpOpenSourceOnly]);

  // Infinite scroll on the Modrinth modpack list via IntersectionObserver
  useEffect(() => {
    if (!open || tab !== "modrinth" || !mpHasMore) return;
    const root = mpListScrollRef.current;
    const sentinel = mpLoadMoreSentinelRef.current;
    if (!root || !sentinel) return;

    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          runModpackSearch(false);
        }
      },
      { root, rootMargin: "240px" },
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [open, tab, mpHasMore, mpHits.length, runModpackSearch]);

  // Load selected Modrinth modpack detail + versions
  useEffect(() => {
    if (!open || tab !== "modrinth" || !selectedHit) {
      setMpDetail(null);
      setMpVersions([]);
      return;
    }
    let active = true;
    setMpLoadingDetail(true);
    setMpSelectedVersionId("auto");
    setMpInstanceName(selectedHit.title);

    Promise.all([
      api.contentGetProject(selectedHit.projectId).catch(() => null),
      api
        .mrpackListModpackVersions(
          selectedHit.projectId,
          mpMcFilter || null,
          mpLoaderFilter === "all" ? null : mpLoaderFilter,
        )
        .catch(() => []),
    ]).then(([detail, vers]) => {
      if (!active) return;
      setMpDetail(detail);
      setMpVersions(vers);
      setMpLoadingDetail(false);
    });

    return () => {
      active = false;
    };
  }, [open, tab, selectedHit?.projectId, mpMcFilter, mpLoaderFilter]);

  // Inspect a local archive (.zip Onyx/Prism or .mrpack)
  const inspectLocalFile = useCallback(async (path: string) => {
    setError(null);
    setMrpackPath(path);
    setInspecting(true);
    setArchiveInfo(null);
    setInspected(null);
    setSelectedOptionals(new Set());
    try {
      const info = await api.instanceInspectArchive(path);
      setArchiveInfo(info);
      setImportName(info.name);
      if (info.format === "modrinth" && info.supported) {
        try {
          const mrpackDetails = await api.mrpackInspectFile(path);
          setInspected(mrpackDetails);
          setImportOptionalPolicy("disable");
          setSelectedOptionals(new Set());
          setOptionalsExpanded(true);
        } catch {
          setInspected(null);
        }
      }
    } catch (err) {
      setError(normalizeCoreError(err));
      setMrpackPath(null);
    } finally {
      setInspecting(false);
    }
  }, []);

  // Native Tauri drag-and-drop listener when on Import tab
  useEffect(() => {
    if (!open || tab !== "import" || !isTauriRuntime()) return;
    let unlisten: (() => void) | null = null;
    let active = true;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (!active) return;
        if (event.payload.type === "over" || event.payload.type === "enter") {
          setDragHover(true);
        } else if (event.payload.type === "leave") {
          setDragHover(false);
        } else if (event.payload.type === "drop") {
          setDragHover(false);
          const archive = event.payload.paths.find((p) => {
            const lower = p.toLowerCase();
            return lower.endsWith(".zip") || lower.endsWith(".mrpack");
          });
          if (archive) {
            inspectLocalFile(archive);
          } else {
            setError({
              code: "VALIDATION",
              title: "Arquivo inválido",
              message: "Selecione ou arraste um arquivo com extensao .zip ou .mrpack.",
            });
          }
        }
      })
      .then((fn) => {
        if (!active) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      if (unlisten) unlisten();
      setDragHover(false);
    };
  }, [open, tab, inspectLocalFile]);

  async function handlePickFile() {
    if (isBusy || inspecting) return;
    setError(null);
    try {
      const selected = await api.pickInstanceArchiveFile();
      if (selected) {
        await inspectLocalFile(selected);
      }
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  async function handleSubmitCustom(e: React.FormEvent) {
    e.preventDefault();
    if (!name.trim() || isBusy) return;
    setError(null);
    setSubmittingCustom(true);
    try {
      const created = await api.instanceCreate({
        name: name.trim(),
        minecraftVersion: mcVersion,
        loader,
        loaderVersion: loader === "vanilla" ? null : loaderVersion || null,
        iconKey,
        groupId: null,
        notes: notes.trim() || null,
      });
      setName("");
      setNotes("");
      onCreated(created);
      onClose();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setSubmittingCustom(false);
    }
  }

  async function handleInstallFromModrinth() {
    if (!selectedHit || isBusy) return;
    const taskId = createTaskId("mrpack-modrinth");
    setError(null);
    setActiveTaskId(taskId);
    setActiveTaskTitle(mpInstanceName.trim() || selectedHit.title);
    setTaskProgress({
      taskId,
      kind: "mrpack_install",
      step: "resolve",
      state: "running",
      current: 0,
      total: 1,
      bytesPerSec: null,
      message: "Preparando instalação do modpack...",
    });
    setCancellingTask(false);

    try {
      const res = await api.mrpackInstallFromModrinth(
        selectedHit.projectId,
        mpSelectedVersionId === "auto" ? null : mpSelectedVersionId,
        {
          name: mpInstanceName.trim() || selectedHit.title,
          groupId: null,
          iconKey: mpIconKey,
          optionalPolicy: mpOptionalPolicy,
          selectedOptionalPaths: null,
        },
        taskId,
        (ev) => setTaskProgress(ev),
      );
      setActiveTaskId(null);
      setTaskProgress(null);
      onCreated(res.manifest);
      onClose();
    } catch (err) {
      const parsed = normalizeCoreError(err);
      if (parsed.code !== "CANCELLED") {
        setError(parsed);
      }
      setActiveTaskId(null);
      setTaskProgress(null);
    } finally {
      setCancellingTask(false);
    }
  }

  async function handleImportLocal() {
    if (!mrpackPath || !archiveInfo || !archiveInfo.supported || isBusy) return;
    const taskId = createTaskId("archive-import");
    setError(null);
    setActiveTaskId(taskId);
    setActiveTaskTitle(importName.trim() || archiveInfo.name);
    setTaskProgress({
      taskId,
      kind: archiveInfo.format === "modrinth" ? "mrpack_import" : "instance_import",
      step: "validate",
      state: "running",
      current: 0,
      total: 1,
      bytesPerSec: null,
      message: "Iniciando importação do arquivo...",
    });
    setCancellingTask(false);

    const isModrinth = archiveInfo.format === "modrinth";
    const hasOptionals = Boolean(inspected && inspected.optionalFiles.length > 0);
    const selectedList =
      isModrinth && hasOptionals && importOptionalPolicy !== "skip"
        ? Array.from(selectedOptionals)
        : null;

    try {
      const res = await api.instanceImportArchive(
        mrpackPath,
        {
          name: importName.trim() || archiveInfo.name,
          groupId: null,
          iconKey: importIconKey,
          mrpackOptionalPolicy: isModrinth ? importOptionalPolicy : null,
          mrpackSelectedOptionalPaths: selectedList,
        },
        taskId,
        (ev) => setTaskProgress(ev),
      );
      setActiveTaskId(null);
      setTaskProgress(null);
      setMrpackPath(null);
      setArchiveInfo(null);
      setInspected(null);
      if (res.blockedFiles && res.blockedFiles.length > 0) {
        setPendingBlockedImport({
          manifest: res.manifest,
          blockedFiles: res.blockedFiles,
        });
      } else {
        onCreated(res.manifest);
        onClose();
      }
    } catch (err) {
      const parsed = normalizeCoreError(err);
      if (parsed.code !== "CANCELLED") {
        setError(parsed);
      }
      setActiveTaskId(null);
      setTaskProgress(null);
    } finally {
      setCancellingTask(false);
    }
  }

  async function handleCancelActiveTask() {
    if (!activeTaskId || cancellingTask) return;
    setCancellingTask(true);
    try {
      await api.taskCancel(activeTaskId);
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

  function toggleOptionalFile(path: string) {
    setSelectedOptionals((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  }

  const progressPct = useMemo(() => {
    if (!taskProgress || !taskProgress.total || taskProgress.total <= 0) return null;
    const cur = taskProgress.current ?? 0;
    return Math.min(100, Math.max(0, Math.round((cur / taskProgress.total) * 100)));
  }, [taskProgress]);

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="create-instance-title"
      onCancel={(e) => {
        if (isBusy) e.preventDefault();
      }}
      onClose={handleSafeClose}
      onClick={handleBackdropClick}
      className="m-0 mx-auto my-auto w-[min(920px,94vw)] overflow-visible"
    >
      <div className="modal-pop onyx-facet relative overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-onyx-border px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <span className="flex h-8 w-8 items-center justify-center rounded-lg border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
              <Plus size={16} />
            </span>
            <div>
              <h1 id="create-instance-title" className="text-sm font-semibold text-onyx-ink">
                Nova Instância
              </h1>
              <p className="text-xs text-onyx-muted">
                Crie do zero, instale modpacks ou importe .zip e .mrpack
              </p>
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

        {/* 3-Tab Switcher */}
        <div className="flex items-center gap-1 border-b border-onyx-border bg-onyx-canvas/60 px-5 py-2">
          {(
            [
              { id: "custom", label: "Personalizada", icon: SlidersHorizontal },
              { id: "modrinth", label: "Modpacks", icon: Package },
              { id: "import", label: "Importar Arquivo", icon: FileArchive },
            ] as const
          ).map((item) => {
            const Icon = item.icon;
            const active = tab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                disabled={isBusy}
                onClick={() => {
                  setTab(item.id);
                  setError(null);
                }}
                className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium disabled:opacity-50 ${
                  active
                    ? "border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent"
                    : "border-transparent text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink"
                }`}
              >
                <Icon size={13} />
                {item.label}
              </button>
            );
          })}
        </div>

        {error ? (
          <div className="px-5 pt-3">
            <ErrorBanner error={error} onDismiss={() => setError(null)} />
          </div>
        ) : null}

        {/* Active Install / Import Progress View */}
        {activeTaskId ? (
          <div className="flex h-[min(520px,66vh)] flex-col">
            <div className="flex flex-1 flex-col justify-center overflow-y-auto p-6">
              <div className="onyx-facet mx-auto w-full max-w-lg rounded-xl border border-onyx-border-strong bg-onyx-surface p-5">
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <p className="text-[11px] font-medium uppercase tracking-wider text-onyx-muted">
                      {taskProgress?.kind === "instance_import"
                        ? "Importando instância"
                        : "Instalando modpack"}
                    </p>
                    <h2 className="mt-0.5 truncate text-base font-semibold text-onyx-ink">
                      {activeTaskTitle}
                    </h2>
                  </div>
                  <Loader2 size={18} className="spin-fast shrink-0 text-onyx-accent" />
                </div>

                {/* Progress bar */}
                <div className="mt-5 space-y-2">
                  <div className="flex items-center justify-between gap-2 text-xs">
                    <span className="truncate text-onyx-secondary">
                      {taskProgress?.message ?? "Processando arquivos..."}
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
                        transform: `scaleX(${(progressPct ?? 12) / 100})`,
                      }}
                    />
                  </div>
                  <div className="font-mono-tech flex items-center justify-between text-[11px] text-onyx-muted">
                    <span>
                      {taskProgress?.current !== null &&
                      taskProgress?.current !== undefined &&
                      taskProgress?.total
                        ? `${taskProgress.current} / ${taskProgress.total}`
                        : ""}
                    </span>
                    {taskProgress?.bytesPerSec ? (
                      <span>{formatBytes(taskProgress.bytesPerSec)}/s</span>
                    ) : null}
                  </div>
                </div>
              </div>
            </div>

            <div className="flex items-center justify-between gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
              <span className="text-[11px] text-onyx-muted">
                Cancelar remove arquivos parciais automaticamente.
              </span>
              <button
                type="button"
                onClick={handleCancelActiveTask}
                disabled={cancellingTask}
                className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-status-danger/40 bg-status-danger/12 px-3.5 py-2 text-xs font-medium text-status-danger hover:bg-status-danger/20 disabled:opacity-50"
              >
                {cancellingTask ? (
                  <Loader2 size={12} className="spin-fast" />
                ) : (
                  <X size={13} />
                )}
                {cancellingTask ? "Cancelando e revertendo..." : "Cancelar instalação"}
              </button>
            </div>
          </div>
        ) : tab === "custom" ? (
          /* TAB 1: CUSTOM INSTANCE */
          <form onSubmit={handleSubmitCustom} className="flex h-[min(520px,66vh)] flex-col">
            <div className="grid flex-1 grid-cols-1 gap-5 overflow-y-auto p-5 md:grid-cols-12">
              {/* Left Column: Core Configuration */}
              <div className="space-y-4 md:col-span-7">
                <label className="block space-y-1.5">
                  <span className="text-xs font-medium text-onyx-secondary">
                    Nome da instância
                  </span>
                  <input
                    type="text"
                    required
                    autoFocus
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    placeholder="Ex.: Survival 1.21.4 Fabric"
                    className="w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-[13px] text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                  />
                </label>

                <div className="space-y-1.5">
                  <span className="text-xs font-medium text-onyx-secondary">Loader</span>
                  <div className="grid grid-cols-5 gap-1.5">
                    {LOADERS.map((item) => {
                      const meta = getLoaderMeta(item);
                      const selected = loader === item;
                      return (
                        <button
                          key={item}
                          type="button"
                          onClick={() => setLoader(item)}
                          className={`anim-btn cursor-pointer rounded-lg border px-2 py-2 text-xs font-medium ${
                            selected
                              ? "border-onyx-accent bg-onyx-accent/14 text-onyx-ink"
                              : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong"
                          }`}
                        >
                          <span
                            className="mx-auto mb-1 block h-1 w-4 rounded-full"
                            style={{ backgroundColor: meta.color }}
                          />
                          {meta.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <label className="block space-y-1.5">
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-medium text-onyx-secondary">
                        Versão Minecraft
                      </span>
                      <label className="flex cursor-pointer items-center gap-1.5 text-[11px] text-onyx-muted">
                        <input
                          type="checkbox"
                          checked={includeSnapshots}
                          onChange={(e) => setIncludeSnapshots(e.target.checked)}
                          className="rounded border-onyx-border"
                        />
                        Snapshots
                      </label>
                    </div>
                    <select
                      value={mcVersion}
                      onChange={(e) => setMcVersion(e.target.value)}
                      disabled={loadingVersions}
                      className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
                    >
                      {mcVersions.map((v) => (
                        <option key={v.id} value={v.id} className="bg-onyx-dock">
                          {v.id} {v.releaseType !== "release" ? `(${v.releaseType})` : ""}
                        </option>
                      ))}
                    </select>
                  </label>

                  <label className="block space-y-1.5">
                    <span className="text-xs font-medium text-onyx-secondary">
                      Versão do Loader
                    </span>
                    <select
                      value={loaderVersion}
                      onChange={(e) => setLoaderVersion(e.target.value)}
                      disabled={loader === "vanilla" || loaderVersions.length === 0}
                      className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-xs text-onyx-ink disabled:opacity-50 focus:border-onyx-accent focus:outline-none"
                    >
                      {loader === "vanilla" ? (
                        <option value="">Não aplicavel (Vanilla)</option>
                      ) : loaderVersions.length === 0 ? (
                        <option value="">Carregando...</option>
                      ) : (
                        loaderVersions.map((lv) => (
                          <option key={lv.version} value={lv.version} className="bg-onyx-dock">
                            {lv.version} {lv.recommended ? "(recomendada)" : ""}
                          </option>
                        ))
                      )}
                    </select>
                  </label>
                </div>
              </div>

              {/* Right Column: Icon & Notes */}
              <div className="flex flex-col space-y-4 md:col-span-5">
                <div className="space-y-1.5">
                  <span className="text-xs font-medium text-onyx-secondary">Emblema</span>
                  <div className="grid grid-cols-6 gap-1.5 sm:grid-cols-8">
                    {INSTANCE_ICON_KEYS.map((key) => {
                      const selected = iconKey === key;
                      return (
                        <button
                          key={key}
                          type="button"
                          onClick={() => setIconKey(key)}
                          title={INSTANCE_ICON_LABELS[key]}
                          aria-label={INSTANCE_ICON_LABELS[key]}
                          className={`anim-btn flex h-9 cursor-pointer items-center justify-center rounded-lg border ${
                            selected
                              ? "border-onyx-accent bg-onyx-accent/15 text-onyx-accent"
                              : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
                          }`}
                        >
                          <InstanceCrestIcon iconKey={key} size={16} />
                        </button>
                      );
                    })}
                  </div>
                </div>

                <label className="flex flex-1 flex-col space-y-1.5">
                  <span className="text-xs font-medium text-onyx-secondary">Notas</span>
                  <textarea
                    rows={4}
                    value={notes}
                    onChange={(e) => setNotes(e.target.value)}
                    placeholder="Servidor, shaderpack, configurações importantes..."
                    className="w-full flex-1 resize-none rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                  />
                </label>
              </div>
            </div>

            <div className="flex items-center justify-end gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
              <button
                type="button"
                onClick={handleSafeClose}
                className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink"
              >
                Cancelar
              </button>
              <button
                type="submit"
                disabled={submittingCustom || !name.trim()}
                className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
              >
                {submittingCustom ? (
                  <Loader2 size={13} className="spin-fast" />
                ) : (
                  <Plus size={14} />
                )}
                Criar Instância
              </button>
            </div>
          </form>
        ) : tab === "modrinth" ? (
          mpProvider === "curseforge" ? (
            <CurseforgeModpackPane
              releaseVersions={releaseVersions}
              providerSwitcher={
                <div
                  role="group"
                  aria-label="Provedor de modpacks"
                  className="inline-flex h-8 items-center rounded-lg border border-onyx-border bg-onyx-surface p-0.5"
                >
                  {(
                    [
                      { id: "modrinth", label: "Modrinth" },
                      { id: "curseforge", label: "CurseForge" },
                    ] as const
                  ).map((p) => (
                    <button
                      key={p.id}
                      type="button"
                      onClick={() => setMpProvider(p.id)}
                      className={`cursor-pointer rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                        mpProvider === p.id
                          ? "bg-onyx-accent/15 text-onyx-accent"
                          : "text-onyx-secondary hover:text-onyx-ink"
                      }`}
                    >
                      {p.label}
                    </button>
                  ))}
                </div>
              }
              onSwitchToImport={() => setTab("import")}
            />
          ) : (
            /* TAB 2: MODRINTH MODPACK BROWSER */
            <div className="flex h-[min(520px,66vh)] flex-col">
              {/* Search & Filters Bar */}
              <div className="flex flex-wrap items-center gap-2 border-b border-onyx-border bg-onyx-canvas/40 px-4 py-2.5">
                <div
                  role="group"
                  aria-label="Provedor de modpacks"
                  className="inline-flex h-8 items-center rounded-lg border border-onyx-border bg-onyx-surface p-0.5"
                >
                  {(
                    [
                      { id: "modrinth", label: "Modrinth" },
                      { id: "curseforge", label: "CurseForge" },
                    ] as const
                  ).map((p) => (
                    <button
                      key={p.id}
                      type="button"
                      onClick={() => setMpProvider(p.id)}
                      className={`cursor-pointer rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                        mpProvider === p.id
                          ? "bg-onyx-accent/15 text-onyx-accent"
                          : "text-onyx-secondary hover:text-onyx-ink"
                      }`}
                    >
                      {p.label}
                    </button>
                  ))}
                </div>
                <div className="relative min-w-[200px] flex-1">
                <Search
                  size={14}
                  className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-onyx-muted"
                />
                <input
                  type="text"
                  autoFocus
                  value={mpQuery}
                  onChange={(e) => setMpQuery(e.target.value)}
                  placeholder="Buscar modpacks no Modrinth..."
                  className="w-full rounded-lg border border-onyx-border bg-onyx-surface py-1.5 pl-8 pr-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                />
              </div>

              <select
                value={mpSort}
                onChange={(e) => setMpSort(e.target.value as ModSearchSort)}
                aria-label="Ordenação"
                className="rounded-lg border border-onyx-border bg-onyx-surface px-2.5 py-1.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
              >
                {SORT_OPTIONS.map((opt) => (
                  <option key={opt.id} value={opt.id} className="bg-onyx-dock">
                    {opt.label}
                  </option>
                ))}
              </select>

              <select
                value={mpMcFilter}
                onChange={(e) => setMpMcFilter(e.target.value)}
                aria-label="Versão Minecraft"
                className="font-mono-tech rounded-lg border border-onyx-border bg-onyx-surface px-2.5 py-1.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
              >
                {releaseVersions.map((v) => (
                  <option key={v.id} value={v.id} className="bg-onyx-dock">
                    MC {v.id}
                  </option>
                ))}
              </select>

              <select
                value={mpLoaderFilter}
                onChange={(e) => setMpLoaderFilter(e.target.value as LoaderKind | "all")}
                aria-label="Loader"
                className="rounded-lg border border-onyx-border bg-onyx-surface px-2.5 py-1.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
              >
                {MODPACK_LOADERS.map((opt) => (
                  <option key={opt.id} value={opt.id} className="bg-onyx-dock">
                    {opt.label}
                  </option>
                ))}
              </select>

              <button
                type="button"
                onClick={() => setMpOpenSourceOnly((v) => !v)}
                className={`anim-btn inline-flex cursor-pointer items-center gap-1 rounded-lg border px-2.5 py-1.5 text-xs font-medium ${
                  mpOpenSourceOnly
                    ? "border-onyx-accent/50 bg-onyx-accent/14 text-onyx-accent"
                    : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:text-onyx-ink"
                }`}
              >
                <Code2 size={12} />
                Open Source
              </button>
            </div>

            {/* Split Pane: List + Detail */}
            <div className="flex min-h-0 flex-1 overflow-hidden">
              {/* Left Results List */}
              <div className="flex w-[320px] shrink-0 flex-col border-r border-onyx-border bg-onyx-canvas/30">
                <div className="flex items-center justify-between border-b border-onyx-border/60 px-3 py-1.5 text-[11px] text-onyx-muted">
                  <span className="font-mono-tech">{mpTotalHits} resultados</span>
                  <span>Modrinth</span>
                </div>

                <div
                  ref={mpListScrollRef}
                  className="flex-1 space-y-1.5 overflow-y-auto p-2.5"
                >
                  {mpLoadingList ? (
                    <div className="flex h-40 items-center justify-center text-xs text-onyx-muted">
                      <Loader2 size={15} className="spin-fast mr-2 text-onyx-accent" />
                      Buscando modpacks...
                    </div>
                  ) : mpHits.length === 0 ? (
                    <div className="flex h-40 flex-col items-center justify-center px-4 text-center text-xs text-onyx-muted">
                      <Package size={22} className="mb-2 text-onyx-muted/70" />
                      Nenhum modpack encontrado com esses filtros.
                    </div>
                  ) : (
                    <>
                      {mpHits.map((hit, idx) => {
                        const active = idx === mpSelectedIndex;
                        return (
                          <button
                            key={hit.projectId}
                            type="button"
                            onClick={() => setMpSelectedIndex(idx)}
                            className={`flex w-full cursor-pointer items-start gap-2.5 rounded-xl border p-2.5 text-left transition-colors ${
                              active
                                ? "border-onyx-accent/55 bg-onyx-surface"
                                : "border-onyx-border/70 bg-onyx-surface/50 hover:border-onyx-border-strong hover:bg-onyx-hover"
                            }`}
                          >
                            {hit.iconUrl ? (
                              <img
                                src={hit.iconUrl}
                                alt=""
                                className="h-9 w-9 shrink-0 rounded-lg border border-onyx-border bg-onyx-raised object-cover"
                              />
                            ) : (
                              <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-onyx-secondary">
                                <Package size={16} />
                              </span>
                            )}
                            <div className="min-w-0 flex-1">
                              <div className="truncate text-xs font-semibold text-onyx-ink">
                                {hit.title}
                              </div>
                              <p className="mt-0.5 line-clamp-2 text-[11px] leading-snug text-onyx-secondary">
                                {hit.description}
                              </p>
                              <div className="font-mono-tech mt-1 flex items-center gap-2 text-[10px] text-onyx-muted">
                                <span className="truncate">por {hit.author}</span>
                                <span className="inline-flex shrink-0 items-center gap-0.5">
                                  <Download size={10} />
                                  {formatDownloads(hit.downloads)}
                                </span>
                              </div>
                            </div>
                          </button>
                        );
                      })}

                      <div
                        ref={mpLoadMoreSentinelRef}
                        className="py-3 text-center text-[11px] text-onyx-muted"
                      >
                        {mpLoadingMore ? (
                          <span className="inline-flex items-center gap-1.5">
                            <Loader2 size={12} className="spin-fast text-onyx-accent" />
                            Carregando mais...
                          </span>
                        ) : mpHasMore ? (
                          <span>
                            Role para carregar mais ({mpHits.length} de {mpTotalHits})
                          </span>
                        ) : (
                          <span>Fim dos resultados ({mpHits.length})</span>
                        )}
                      </div>
                    </>
                  )}
                </div>
              </div>

              {/* Right Detail & Install Controls */}
              <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
                {!selectedHit ? (
                  <div className="flex flex-1 flex-col items-center justify-center p-6 text-center text-xs text-onyx-muted">
                    <Package size={28} className="mb-2 text-onyx-muted/60" />
                    Selecione um modpack na lista para ver detalhes e instalar.
                  </div>
                ) : (
                  <>
                    <div className="flex-1 space-y-4 overflow-y-auto p-5">
                      <div className="flex items-start gap-3.5">
                        {selectedHit.iconUrl ? (
                          <img
                            src={selectedHit.iconUrl}
                            alt=""
                            className="h-12 w-12 shrink-0 rounded-xl border border-onyx-border bg-onyx-raised object-cover"
                          />
                        ) : (
                          <span className="flex h-12 w-12 shrink-0 items-center justify-center rounded-xl border border-onyx-border bg-onyx-raised text-onyx-accent">
                            <Package size={22} />
                          </span>
                        )}
                        <div className="min-w-0 flex-1">
                          <div className="flex items-start justify-between gap-2">
                            <h2 className="truncate text-base font-bold text-onyx-ink">
                              {selectedHit.title}
                            </h2>
                            {mpDetail?.updatedAtUtc ? (
                              <span className="shrink-0 text-[11px] text-onyx-muted">
                                Atualizado {formatRelativeUtc(mpDetail.updatedAtUtc)}
                              </span>
                            ) : null}
                          </div>
                          <p className="mt-1 text-xs leading-relaxed text-onyx-secondary">
                            {selectedHit.description}
                          </p>
                          <div className="mt-2 flex flex-wrap items-center gap-2 text-[11px] text-onyx-muted">
                            <span className="font-mono-tech">por {selectedHit.author}</span>
                            <span className="font-mono-tech inline-flex items-center gap-1">
                              <Download size={11} />
                              {formatDownloads(selectedHit.downloads)}
                            </span>
                            {mpDetail ? (
                              <span className="font-mono-tech inline-flex items-center gap-1">
                                <Heart size={11} />
                                {formatDownloads(mpDetail.followers)}
                              </span>
                            ) : null}
                            {mpDetail?.licenseId ? (
                              <span className="font-mono-tech inline-flex items-center gap-1">
                                <Scale size={11} />
                                {mpDetail.licenseId}
                              </span>
                            ) : null}
                            {selectedHit.categories.slice(0, 4).map((cat) => (
                              <span
                                key={cat}
                                className="rounded-md border border-onyx-border bg-onyx-surface px-1.5 py-0.5 text-[10px] capitalize text-onyx-secondary"
                              >
                                {cat}
                              </span>
                            ))}
                          </div>
                        </div>
                      </div>

                      {mpDetail &&
                      (mpDetail.sourceUrl ||
                        mpDetail.wikiUrl ||
                        mpDetail.issuesUrl ||
                        mpDetail.discordUrl) ? (
                        <div className="flex flex-wrap items-center gap-2 border-y border-onyx-border/60 py-2 text-[11px]">
                          {mpDetail.sourceUrl ? (
                            <button
                              type="button"
                              onClick={() => api.openExternalUrl(mpDetail.sourceUrl!)}
                              className="inline-flex cursor-pointer items-center gap-1 text-onyx-secondary hover:text-onyx-accent"
                            >
                              <Code2 size={12} /> Source <ExternalLink size={10} />
                            </button>
                          ) : null}
                          {mpDetail.wikiUrl ? (
                            <button
                              type="button"
                              onClick={() => api.openExternalUrl(mpDetail.wikiUrl!)}
                              className="inline-flex cursor-pointer items-center gap-1 text-onyx-secondary hover:text-onyx-accent"
                            >
                              <BookOpen size={12} /> Wiki <ExternalLink size={10} />
                            </button>
                          ) : null}
                          {mpDetail.issuesUrl ? (
                            <button
                              type="button"
                              onClick={() => api.openExternalUrl(mpDetail.issuesUrl!)}
                              className="inline-flex cursor-pointer items-center gap-1 text-onyx-secondary hover:text-onyx-accent"
                            >
                              <Bug size={12} /> Issues <ExternalLink size={10} />
                            </button>
                          ) : null}
                          {mpDetail.discordUrl ? (
                            <button
                              type="button"
                              onClick={() => api.openExternalUrl(mpDetail.discordUrl!)}
                              className="inline-flex cursor-pointer items-center gap-1 text-onyx-secondary hover:text-onyx-accent"
                            >
                              <MessageSquare size={12} /> Discord <ExternalLink size={10} />
                            </button>
                          ) : null}
                        </div>
                      ) : null}

                      {mpLoadingDetail ? (
                        <div className="flex h-32 items-center justify-center text-xs text-onyx-muted">
                          <Loader2 size={14} className="spin-fast mr-2 text-onyx-accent" />
                          Carregando descrição...
                        </div>
                      ) : mpDetail?.body ? (
                        <div className="rounded-xl border border-onyx-border/80 bg-onyx-surface/60 p-4">
                          <MarkdownBody markdown={mpDetail.body} />
                        </div>
                      ) : null}
                    </div>

                    {/* Bottom Install Bar */}
                    <div className="space-y-2.5 border-t border-onyx-border bg-onyx-canvas/80 px-4 py-3">
                      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                        <input
                          type="text"
                          value={mpInstanceName}
                          onChange={(e) => setMpInstanceName(e.target.value)}
                          placeholder="Nome da instância"
                          aria-label="Nome da instância"
                          className="rounded-lg border border-onyx-border bg-onyx-surface px-2.5 py-1.5 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                        />
                        <select
                          value={mpSelectedVersionId}
                          onChange={(e) => setMpSelectedVersionId(e.target.value)}
                          aria-label="Versão do modpack"
                          className="font-mono-tech rounded-lg border border-onyx-border bg-onyx-surface px-2.5 py-1.5 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
                        >
                          <option value="auto" className="bg-onyx-dock">
                            Ultima versao compativel (Auto)
                          </option>
                          {mpVersions.map((v) => (
                            <option key={v.versionId} value={v.versionId} className="bg-onyx-dock">
                              {v.versionNumber} ({v.releaseType})
                            </option>
                          ))}
                        </select>
                      </div>

                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex items-center gap-2">
                          <span className="text-[11px] text-onyx-muted">Opcionais:</span>
                          <select
                            value={mpOptionalPolicy}
                            onChange={(e) =>
                              setMpOptionalPolicy(e.target.value as MrpackOptionalPolicy)
                            }
                            aria-label="Política de arquivos opcionais"
                            className="rounded-md border border-onyx-border bg-onyx-surface px-2 py-1 text-[11px] text-onyx-secondary focus:border-onyx-accent focus:outline-none"
                          >
                            {OPTIONAL_POLICY_OPTIONS.map((opt) => (
                              <option key={opt.id} value={opt.id} className="bg-onyx-dock">
                                {opt.label}
                              </option>
                            ))}
                          </select>

                          <div className="ml-1 flex items-center gap-1">
                            {INSTANCE_ICON_KEYS.slice(0, 5).map((key) => (
                              <button
                                key={key}
                                type="button"
                                onClick={() => setMpIconKey(key)}
                                aria-label={`Emblema ${key}`}
                                className={`flex h-6 w-6 cursor-pointer items-center justify-center rounded-md border ${
                                  mpIconKey === key
                                    ? "border-onyx-accent bg-onyx-accent/15 text-onyx-accent"
                                    : "border-onyx-border bg-onyx-surface text-onyx-muted hover:text-onyx-ink"
                                }`}
                              >
                                <InstanceCrestIcon iconKey={key} size={12} />
                              </button>
                            ))}
                          </div>
                        </div>

                        <button
                          type="button"
                          onClick={handleInstallFromModrinth}
                          disabled={isBusy}
                          className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-1.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                        >
                          <Download size={13} />
                          Instalar Modpack
                        </button>
                      </div>
                    </div>
                  </>
                )}
              </div>
            </div>
          </div>
          )
        ) : (
          /* TAB 3: UNIFIED IMPORT (.ZIP ONYX / PRISM / MULTIMC & .MRPACK) */
          <div className="flex h-[min(520px,66vh)] flex-col">
            <div className="flex-1 overflow-y-auto p-5">
              {!archiveInfo ? (
                <div className="grid h-full grid-cols-1 gap-5 md:grid-cols-12">
                  <div
                    onClick={handlePickFile}
                    role="button"
                    tabIndex={0}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        handlePickFile();
                      }
                    }}
                    className={`flex cursor-pointer flex-col items-center justify-center rounded-xl border border-dashed px-6 py-8 text-center transition-colors md:col-span-7 ${
                      dragHover
                        ? "border-onyx-accent bg-onyx-accent/10"
                        : "border-onyx-border-strong bg-onyx-surface/60 hover:border-onyx-accent/60 hover:bg-onyx-hover/60"
                    }`}
                  >
                    <span className="mb-3 flex h-12 w-12 items-center justify-center rounded-xl border border-onyx-border-strong bg-onyx-raised text-onyx-accent">
                      {inspecting ? (
                        <Loader2 size={22} className="spin-fast" />
                      ) : (
                        <Upload size={22} />
                      )}
                    </span>
                    <p className="text-sm font-semibold text-onyx-ink">
                      {inspecting
                        ? "Inspecionando arquivo..."
                        : dragHover
                          ? "Solte o arquivo aqui"
                          : "Arraste um arquivo ou clique para escolher"}
                    </p>
                    <span className="mt-4 inline-flex items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-dock px-3 py-1.5 text-xs font-medium text-onyx-ink">
                      <FolderOpen size={13} />
                      Selecionar arquivo
                    </span>
                  </div>

                  <div className="flex flex-col justify-center rounded-xl border border-onyx-border bg-onyx-surface/50 p-5 md:col-span-5">
                    <h2 className="text-xs font-semibold text-onyx-ink">
                      Instâncias suportadas
                    </h2>
                    <ul className="mt-3 space-y-2.5 text-xs text-onyx-secondary">
                      <li className="flex items-center justify-between gap-2 rounded-lg border border-onyx-border/70 bg-onyx-canvas/50 px-3 py-2">
                        <span className="font-medium text-onyx-ink">Onyx Launcher</span>
                        <span className="font-mono-tech text-[11px] text-onyx-accent">.zip</span>
                      </li>
                      <li className="flex items-center justify-between gap-2 rounded-lg border border-onyx-border/70 bg-onyx-canvas/50 px-3 py-2">
                        <span className="font-medium text-onyx-ink">Prism / MultiMC</span>
                        <span className="font-mono-tech text-[11px] text-onyx-muted">.zip</span>
                      </li>
                      <li className="flex items-center justify-between gap-2 rounded-lg border border-onyx-border/70 bg-onyx-canvas/50 px-3 py-2">
                        <span className="font-medium text-onyx-ink">Modrinth</span>
                        <span className="font-mono-tech text-[11px] text-onyx-muted">.mrpack</span>
                      </li>
                      <li className="flex items-center justify-between gap-2 rounded-lg border border-onyx-border/70 bg-onyx-canvas/50 px-3 py-2">
                        <span className="font-medium text-onyx-ink">CurseForge</span>
                        <span className="font-mono-tech text-[11px] text-onyx-muted">.zip</span>
                      </li>
                    </ul>
                  </div>
                </div>
              ) : (
                <div className="grid grid-cols-1 gap-5 md:grid-cols-12">
                  {/* Left: Inspected Summary + Name + Icon */}
                  <div className="space-y-4 md:col-span-6">
                    <div className="rounded-xl border border-onyx-border-strong bg-onyx-surface p-4">
                      <div className="flex items-start justify-between gap-3">
                        <div className="min-w-0">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="truncate text-sm font-semibold text-onyx-ink">
                              {archiveInfo.name}
                            </span>
                            <span
                              className={`font-mono-tech rounded border px-1.5 py-0.5 text-[11px] font-medium ${getArchiveFormatBadge(archiveInfo.format).className}`}
                            >
                              {getArchiveFormatBadge(archiveInfo.format).label}
                            </span>
                            {inspected?.versionId ? (
                              <span className="font-mono-tech rounded border border-onyx-border bg-onyx-raised px-1.5 py-0.5 text-[11px] text-onyx-secondary">
                                v{inspected.versionId}
                              </span>
                            ) : null}
                          </div>
                          {archiveInfo.summary ? (
                            <p className="mt-1 text-xs text-onyx-secondary">{archiveInfo.summary}</p>
                          ) : null}
                        </div>
                        <button
                          type="button"
                          onClick={handlePickFile}
                          className="anim-btn shrink-0 cursor-pointer rounded-lg border border-onyx-border bg-onyx-dock px-2.5 py-1 text-[11px] font-medium text-onyx-secondary hover:text-onyx-ink"
                        >
                          Trocar arquivo
                        </button>
                      </div>

                      <div className="mt-3 flex flex-wrap items-center gap-2 text-[11px]">
                        <span className="font-mono-tech rounded-md border border-onyx-border bg-onyx-canvas px-2 py-0.5 text-onyx-ink">
                          MC {archiveInfo.minecraftVersion}
                        </span>
                        <LoaderBadge loader={archiveInfo.loader} />
                        {archiveInfo.loaderVersion ? (
                          <span className="font-mono-tech text-onyx-muted">
                            {archiveInfo.loaderVersion}
                          </span>
                        ) : null}
                      </div>

                      <div className="font-mono-tech mt-2.5 flex flex-wrap items-center gap-2 text-[11px] text-onyx-secondary">
                        {inspected ? (
                          <>
                            <span>{inspected.requiredFilesCount} obrigatorios</span>
                            {inspected.overridesCount > 0 ? (
                              <span>· {inspected.overridesCount} overrides</span>
                            ) : null}
                            {inspected.totalDownloadBytes ? (
                              <span>· {formatBytes(inspected.totalDownloadBytes)}</span>
                            ) : null}
                          </>
                        ) : (
                          <>
                            <span>{archiveInfo.filesCount} arquivo(s)</span>
                            {archiveInfo.totalUncompressedBytes ? (
                              <span>· {formatBytes(archiveInfo.totalUncompressedBytes)}</span>
                            ) : null}
                          </>
                        )}
                      </div>

                      {inspected && inspected.unsupportedFilesCount > 0 ? (
                        <p className="mt-2 text-[11px] text-onyx-muted">
                          {inspected.unsupportedFilesCount} arquivo(s) apenas servidor serao ignorados.
                        </p>
                      ) : null}
                    </div>

                    {!archiveInfo.supported ? (
                      <div className="rounded-xl border border-status-warn/40 bg-status-warn/10 p-4">
                        <div className="flex items-start gap-2.5">
                          <AlertTriangle
                            size={16}
                            className="mt-0.5 shrink-0 text-status-warn"
                          />
                          <div className="space-y-1">
                            <h3 className="text-xs font-semibold text-onyx-ink">
                              Formato não suportado para importação automática
                            </h3>
                            <p className="text-xs text-onyx-secondary">
                              {archiveInfo.unsupportedReason ??
                                "Este formato de arquivo não pode ser importado diretamente."}
                            </p>
                          </div>
                        </div>
                      </div>
                    ) : (
                      <>
                        <label className="block space-y-1.5">
                          <span className="text-xs font-medium text-onyx-secondary">
                            Nome da instância
                          </span>
                          <input
                            type="text"
                            required
                            value={importName}
                            onChange={(e) => setImportName(e.target.value)}
                            placeholder="Nome da instância"
                            className="w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-[13px] text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                          />
                        </label>

                        <div className="space-y-1.5">
                          <span className="text-xs font-medium text-onyx-secondary">Emblema</span>
                          <div className="flex flex-wrap gap-2">
                            {INSTANCE_ICON_KEYS.map((key) => {
                              const selected = importIconKey === key;
                              return (
                                <button
                                  key={key}
                                  type="button"
                                  onClick={() => setImportIconKey(key)}
                                  title={INSTANCE_ICON_LABELS[key]}
                                  aria-label={INSTANCE_ICON_LABELS[key]}
                                  className={`anim-btn flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border ${
                                    selected
                                      ? "border-onyx-accent bg-onyx-accent/15 text-onyx-accent"
                                      : "border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
                                  }`}
                                >
                                  <InstanceCrestIcon iconKey={key} size={17} />
                                </button>
                              );
                            })}
                          </div>
                        </div>
                      </>
                    )}
                  </div>

                  {/* Right: Optional Files Panel (Modrinth) or Archive Details (Onyx / Prism / Unsupported) */}
                  <div className="flex flex-col md:col-span-6">
                    {!archiveInfo.supported ? (
                      <div className="flex flex-1 flex-col justify-center rounded-xl border border-onyx-border bg-onyx-surface/40 p-5 text-xs text-onyx-secondary">
                        <h3 className="font-semibold text-onyx-ink">Como importar este modpack</h3>
                        <ul className="mt-2.5 space-y-2">
                          <li className="flex items-start gap-2">
                            <Check size={13} className="mt-0.5 shrink-0 text-onyx-accent" />
                            <span>Busque a versão do projeto na aba Modrinth deste modal.</span>
                          </li>
                          <li className="flex items-start gap-2">
                            <Check size={13} className="mt-0.5 shrink-0 text-onyx-accent" />
                            <span>Ou exporte a instância como .zip no Prism Launcher ou Onyx Launcher.</span>
                          </li>
                        </ul>
                      </div>
                    ) : archiveInfo.format === "modrinth" && inspected ? (
                      inspected.optionalFiles.length > 0 ? (
                        <div className="flex flex-1 flex-col rounded-xl border border-onyx-border bg-onyx-surface/70">
                          <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5">
                            <button
                              type="button"
                              onClick={() => setOptionalsExpanded((v) => !v)}
                              className="inline-flex cursor-pointer items-center gap-1.5 text-xs font-medium text-onyx-ink"
                            >
                              {optionalsExpanded ? (
                                <ChevronDown size={14} className="text-onyx-muted" />
                              ) : (
                                <ChevronRight size={14} className="text-onyx-muted" />
                              )}
                              <Layers size={13} className="text-onyx-accent" />
                              Arquivos opcionais
                              <span className="font-mono-tech text-[11px] text-onyx-muted">
                                ({importOptionalPolicy === "skip"
                                  ? `0/${inspected.optionalFiles.length}`
                                  : `${selectedOptionals.size}/${inspected.optionalFiles.length}`})
                              </span>
                            </button>

                            <div className="flex items-center gap-1">
                              {(
                                [
                                  { id: "enable", label: "Ativar" },
                                  { id: "disable", label: "Desativar" },
                                  { id: "skip", label: "Ignorar" },
                                ] as const
                              ).map((opt) => (
                                <button
                                  key={opt.id}
                                  type="button"
                                  onClick={() => {
                                    setImportOptionalPolicy(opt.id);
                                    if (opt.id === "enable") {
                                      setSelectedOptionals(
                                        new Set(inspected.optionalFiles.map((f) => f.path)),
                                      );
                                    } else if (opt.id === "disable") {
                                      setSelectedOptionals(new Set());
                                    }
                                  }}
                                  className={`cursor-pointer rounded-md border px-2 py-0.5 text-[11px] font-medium ${
                                    importOptionalPolicy === opt.id
                                      ? "border-onyx-accent/50 bg-onyx-accent/14 text-onyx-accent"
                                      : "border-onyx-border bg-onyx-dock text-onyx-muted hover:text-onyx-ink"
                                  }`}
                                >
                                  {opt.label}
                                </button>
                              ))}
                            </div>
                          </div>

                          {optionalsExpanded && importOptionalPolicy !== "skip" ? (
                            <div className="flex-1 border-t border-onyx-border/70 px-3.5 py-2.5">
                              <div className="mb-2 flex items-center justify-end gap-3 text-[11px]">
                                <button
                                  type="button"
                                  onClick={() =>
                                    setSelectedOptionals(
                                      new Set(inspected.optionalFiles.map((f) => f.path)),
                                    )
                                  }
                                  className="cursor-pointer text-onyx-secondary hover:text-onyx-accent"
                                >
                                  Marcar todos
                                </button>
                                <button
                                  type="button"
                                  onClick={() => setSelectedOptionals(new Set())}
                                  className="cursor-pointer text-onyx-secondary hover:text-onyx-accent"
                                >
                                  Desmarcar todos
                                </button>
                              </div>
                              <div className="max-h-60 space-y-1 overflow-y-auto pr-1">
                                {inspected.optionalFiles.map((file) => {
                                  const checked = selectedOptionals.has(file.path);
                                  return (
                                    <label
                                      key={file.path}
                                      className="flex cursor-pointer items-center justify-between gap-2 rounded-lg px-2 py-1 hover:bg-onyx-hover"
                                    >
                                      <span className="flex min-w-0 items-center gap-2">
                                        <span
                                          className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${
                                            checked
                                              ? "border-onyx-accent bg-onyx-accent text-onyx-on-accent"
                                              : "border-onyx-border-strong bg-onyx-canvas"
                                          }`}
                                        >
                                          {checked ? <Check size={11} strokeWidth={2.5} /> : null}
                                        </span>
                                        <input
                                          type="checkbox"
                                          checked={checked}
                                          onChange={() => toggleOptionalFile(file.path)}
                                          className="sr-only"
                                        />
                                        <span className="font-mono-tech truncate text-[11px] text-onyx-ink">
                                          {file.path}
                                        </span>
                                      </span>
                                      {file.fileSize ? (
                                        <span className="font-mono-tech shrink-0 text-[10px] text-onyx-muted">
                                          {formatBytes(file.fileSize)}
                                        </span>
                                      ) : null}
                                    </label>
                                  );
                                })}
                              </div>
                            </div>
                          ) : null}
                        </div>
                      ) : (
                        <div className="flex flex-1 flex-col items-center justify-center rounded-xl border border-onyx-border bg-onyx-surface/40 p-6 text-center text-xs text-onyx-muted">
                          <Layers size={20} className="mb-2 text-onyx-muted/60" />
                          Este modpack não possui arquivos opcionais.
                        </div>
                      )
                    ) : (
                      <div className="flex flex-1 flex-col justify-center rounded-xl border border-onyx-border bg-onyx-surface/50 p-5">
                        <h3 className="text-xs font-semibold text-onyx-ink">
                          Detalhes da importacao ({getArchiveFormatBadge(archiveInfo.format).label})
                        </h3>
                        <ul className="mt-3 space-y-2.5 text-xs text-onyx-secondary">
                          <li className="flex items-start gap-2">
                            <Check size={13} className="mt-0.5 shrink-0 text-onyx-accent" />
                            <span>Novo ID único gerado e tempo de jogo zerado automaticamente.</span>
                          </li>
                          <li className="flex items-start gap-2">
                            <Check size={13} className="mt-0.5 shrink-0 text-onyx-accent" />
                            <span>Caminhos locais de Java e conta são removidos para portabilidade.</span>
                          </li>
                          {archiveInfo.format === "prism" ? (
                            <li className="flex items-start gap-2">
                              <Check size={13} className="mt-0.5 shrink-0 text-onyx-accent" />
                              <span>Pasta .minecraft/ legada e overrides de memória/janela serão convertidos para o padrão Onyx.</span>
                            </li>
                          ) : null}
                          {archiveInfo.rootPrefix ? (
                            <li className="flex items-start gap-2">
                              <Check size={13} className="mt-0.5 shrink-0 text-onyx-accent" />
                              <span>
                                Subpasta raiz detectada:{" "}
                                <span className="font-mono-tech text-onyx-ink">
                                  {archiveInfo.rootPrefix}
                                </span>
                              </span>
                            </li>
                          ) : null}
                        </ul>
                      </div>
                    )}
                  </div>
                </div>
              )}
            </div>

            <div className="flex items-center justify-end gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3">
              <button
                type="button"
                onClick={handleSafeClose}
                className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink"
              >
                Cancelar
              </button>
              <button
                type="button"
                onClick={handleImportLocal}
                disabled={!archiveInfo || !archiveInfo.supported || !importName.trim() || isBusy}
                className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
              >
                <Download size={14} />
                Importar Instância
              </button>
            </div>
          </div>
        )}
      </div>

      {pendingBlockedImport ? (
        <CurseforgeBlockedFilesModal
          open={true}
          instanceId={pendingBlockedImport.manifest.id}
          blockedFiles={pendingBlockedImport.blockedFiles}
          onClose={() => {
            const manifest = pendingBlockedImport.manifest;
            setPendingBlockedImport(null);
            onCreated(manifest);
            onClose();
          }}
          onResolved={() => {}}
        />
      ) : null}
    </dialog>
  );
}
