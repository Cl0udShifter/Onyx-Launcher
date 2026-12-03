import { useCallback, useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Archive,
  Check,
  Copy,
  FileArchive,
  Loader2,
  RotateCcw,
  Trash2,
} from "lucide-react";
import { api } from "../../lib/api";
import type {
  GlobalSettings_Serialize,
  InstanceManifest_Serialize,
  InstanceOverrides_Deserialize,
  InstanceSummary_Serialize,
  LoaderKind,
  LoaderVersionSummary,
  MinecraftVersionSummary,
} from "../../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../../lib/errors";
import {
  INSTANCE_ICON_KEYS,
  INSTANCE_ICON_LABELS,
  InstanceCrestIcon,
} from "../../components/BrandIcons";
import { CloneInstanceModal } from "../../components/CloneInstanceModal";
import { ErrorBanner } from "../../components/ErrorBanner";
import { ExportInstanceModal } from "../../components/ExportInstanceModal";
import { InstanceBackupsModal } from "../../components/InstanceBackupsModal";

interface InstanceSettingsViewProps {
  instance: InstanceSummary_Serialize;
  globalSettings: GlobalSettings_Serialize | null;
  onUpdated: () => void;
  onOpenCloned?: (manifest: InstanceManifest_Serialize) => void;
  onDeleted: (id: string) => void;
  onNotify: (
    title: string,
    msg?: string,
    options?: {
      onUndo?: () => void | Promise<void>;
      onCommit?: () => void | Promise<void>;
    },
  ) => void;
}

const LOADERS: { id: LoaderKind; label: string }[] = [
  { id: "vanilla", label: "Vanilla" },
  { id: "fabric", label: "Fabric" },
  { id: "neoForge", label: "NeoForge" },
  { id: "forge", label: "Forge" },
  { id: "quilt", label: "Quilt" },
];

export function InstanceSettingsView({
  instance,
  globalSettings,
  onUpdated,
  onOpenCloned,
  onDeleted,
  onNotify,
}: InstanceSettingsViewProps) {
  const [manifest, setManifest] = useState<InstanceManifest_Serialize | null>(null);
  const [loading, setLoading] = useState(true);
  const [saveState, setSaveState] = useState<"idle" | "saving" | "saved">("idle");
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const hydratedInstanceRef = useRef<string | null>(null);
  const lastSavedKeyRef = useRef<string>("");
  const saveEpochRef = useRef(0);

  // Identity fields
  const [name, setName] = useState(instance.name);
  const [iconKey, setIconKey] = useState(instance.iconKey);
  const [notes, setNotes] = useState("");

  // Version & Loader fields
  const [mcVersion, setMcVersion] = useState(instance.minecraftVersion);
  const [loader, setLoader] = useState<LoaderKind>(instance.loader);
  const [loaderVersion, setLoaderVersion] = useState(instance.loaderVersion ?? "");
  const [mcVersions, setMcVersions] = useState<MinecraftVersionSummary[]>([]);
  const [loaderVersions, setLoaderVersions] = useState<LoaderVersionSummary[]>([]);

  // Overrides
  const [memOverride, setMemOverride] = useState(false);
  const [minMb, setMinMb] = useState(1024);
  const [maxMb, setMaxMb] = useState(4096);

  const [winOverride, setWinOverride] = useState(false);
  const [winWidth, setWinWidth] = useState(1280);
  const [winHeight, setWinHeight] = useState(720);
  const [winMax, setWinMax] = useState(false);

  const [javaPath, setJavaPath] = useState("");
  const [ignoreJavaCompat, setIgnoreJavaCompat] = useState(false);
  const [jvmArgs, setJvmArgs] = useState("");
  const [preLaunch, setPreLaunch] = useState("");
  const [postExit, setPostExit] = useState("");
  const [globalDataPacksPath, setGlobalDataPacksPath] = useState("");

  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [backupsModalOpen, setBackupsModalOpen] = useState(false);
  const [cloneModalOpen, setCloneModalOpen] = useState(false);
  const [exportModalOpen, setExportModalOpen] = useState(false);

  const isRunning = instance.runState === "running" || instance.runState === "preparing";

  const loadManifest = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const [m, versions] = await Promise.all([
        api.instanceGet(instance.id),
        api.metaListMinecraftVersions(false),
      ]);
      setManifest(m);
      setMcVersions(versions);
      setName(m.name);
      setIconKey(m.iconKey);
      setNotes(m.notes);
      setMcVersion(m.minecraftVersion);
      setLoader(m.loader);
      setLoaderVersion(m.loaderVersion ?? "");

      const ov = m.overrides;
      setMemOverride(Boolean(ov.memory));
      setMinMb(ov.memory?.minMb ?? globalSettings?.memory.minMb ?? 1024);
      setMaxMb(ov.memory?.maxMb ?? globalSettings?.memory.maxMb ?? 4096);

      setWinOverride(Boolean(ov.window));
      setWinWidth(ov.window?.width ?? globalSettings?.window.width ?? 1280);
      setWinHeight(ov.window?.height ?? globalSettings?.window.height ?? 720);
      setWinMax(ov.window?.maximized ?? globalSettings?.window.maximized ?? false);

      setJavaPath(ov.javaPath ?? "");
      setIgnoreJavaCompat(Boolean(ov.ignoreJavaCompatibility));
      setJvmArgs((ov.jvmArgs ?? []).join(" "));
      setPreLaunch(ov.preLaunchCommand ?? "");
      setPostExit(ov.postExitCommand ?? "");
      setGlobalDataPacksPath(ov.globalDataPacksPath ?? "");
      lastSavedKeyRef.current = JSON.stringify({
        name: m.name.trim() || m.name,
        iconKey: m.iconKey,
        notes: m.notes,
        mcVersion: m.minecraftVersion,
        loader: m.loader,
        loaderVersion: m.loader === "vanilla" ? "" : (m.loaderVersion ?? ""),
        memOverride: Boolean(ov.memory),
        minMb: ov.memory?.minMb ?? globalSettings?.memory.minMb ?? 1024,
        maxMb: ov.memory?.maxMb ?? globalSettings?.memory.maxMb ?? 4096,
        winOverride: Boolean(ov.window),
        winWidth: ov.window?.width ?? globalSettings?.window.width ?? 1280,
        winHeight: ov.window?.height ?? globalSettings?.window.height ?? 720,
        winMax: ov.window?.maximized ?? globalSettings?.window.maximized ?? false,
        javaPath: (ov.javaPath ?? "").trim(),
        ignoreJavaCompat: Boolean(ov.ignoreJavaCompatibility),
        jvmArgs: (ov.jvmArgs ?? []).join(" ").trim(),
        preLaunch: (ov.preLaunchCommand ?? "").trim(),
        postExit: (ov.postExitCommand ?? "").trim(),
        globalDataPacksPath: (ov.globalDataPacksPath ?? "").trim(),
      });
      hydratedInstanceRef.current = instance.id;
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoading(false);
    }
  }, [instance.id, globalSettings?.memory.maxMb, globalSettings?.memory.minMb, globalSettings?.window.height, globalSettings?.window.maximized, globalSettings?.window.width]);

  useEffect(() => {
    hydratedInstanceRef.current = null;
    loadManifest();
  }, [loadManifest]);

  useEffect(() => {
    if (loader === "vanilla" || !mcVersion) {
      setLoaderVersions([]);
      return;
    }
    let active = true;
    api
      .metaListLoaderVersions(loader, mcVersion)
      .then((list) => {
        if (!active) return;
        setLoaderVersions(list);
        if (list.length > 0 && !list.some((v) => v.version === loaderVersion)) {
          setLoaderVersion(list.find((v) => v.recommended)?.version ?? list[0].version);
        }
      })
      .catch(() => {
        if (active) setLoaderVersions([]);
      });
    return () => {
      active = false;
    };
  }, [loader, mcVersion, loaderVersion]);

  // Immediate auto-save whenever any setting changes (short debounce for typing)
  useEffect(() => {
    if (!manifest || hydratedInstanceRef.current !== instance.id) return;
    const trimmedName = name.trim() || manifest.name;
    const normalizedLoaderVersion = loader === "vanilla" ? "" : loaderVersion;
    const currentKey = JSON.stringify({
      name: trimmedName,
      iconKey,
      notes,
      mcVersion,
      loader,
      loaderVersion: normalizedLoaderVersion,
      memOverride,
      minMb,
      maxMb,
      winOverride,
      winWidth,
      winHeight,
      winMax,
      javaPath: javaPath.trim(),
      ignoreJavaCompat,
      jvmArgs: jvmArgs.trim(),
      preLaunch: preLaunch.trim(),
      postExit: postExit.trim(),
      globalDataPacksPath: globalDataPacksPath.trim(),
    });
    if (currentKey === lastSavedKeyRef.current) return;

    const timer = window.setTimeout(async () => {
      const epoch = ++saveEpochRef.current;
      setSaveState("saving");
      setError(null);

      const parsedJvm = jvmArgs
        .split(/\s+/)
        .map((s) => s.trim())
        .filter(Boolean);

      const overrides: InstanceOverrides_Deserialize = {
        memory: memOverride ? { minMb, maxMb } : null,
        window: winOverride ? { width: winWidth, height: winHeight, maximized: winMax } : null,
        javaPath: javaPath.trim() || null,
        ignoreJavaCompatibility: ignoreJavaCompat ? true : null,
        jvmArgs: parsedJvm.length > 0 ? parsedJvm : null,
        env: manifest.overrides.env,
        preLaunchCommand: preLaunch.trim() || null,
        postExitCommand: postExit.trim() || null,
        accountId: manifest.overrides.accountId,
        globalDataPacksEnabled: manifest.overrides.globalDataPacksEnabled,
        globalDataPacksPath: globalDataPacksPath.trim() || null,
      };

      const versionChanged =
        !isRunning &&
        (mcVersion !== manifest.minecraftVersion ||
          loader !== manifest.loader ||
          (loader !== "vanilla" && (loaderVersion || null) !== manifest.loaderVersion));

      try {
        const updated = await api.instanceUpdate(instance.id, {
          name: trimmedName,
          iconKey,
          notes,
          minecraftVersion: versionChanged ? mcVersion : null,
          loader: versionChanged ? loader : null,
          loaderVersion: versionChanged
            ? loader === "vanilla"
              ? null
              : loaderVersion || null
            : null,
          overrides,
        });
        if (saveEpochRef.current !== epoch) return;
        lastSavedKeyRef.current = currentKey;
        setManifest(updated);
        onUpdated();
        setSaveState("saved");
      } catch (err) {
        if (saveEpochRef.current !== epoch) return;
        setError(normalizeCoreError(err));
        setSaveState("idle");
      }
    }, 350);

    return () => {
      window.clearTimeout(timer);
    };
  }, [
    manifest,
    instance.id,
    isRunning,
    name,
    iconKey,
    notes,
    mcVersion,
    loader,
    loaderVersion,
    memOverride,
    minMb,
    maxMb,
    winOverride,
    winWidth,
    winHeight,
    winMax,
    javaPath,
    ignoreJavaCompat,
    jvmArgs,
    preLaunch,
    postExit,
    globalDataPacksPath,
    onUpdated,
  ]);

  function handleDelete() {
    setDeleting(true);
    setError(null);
    onDeleted(instance.id);
  }

  if (loading && !manifest) {
    return (
      <div className="flex h-64 items-center justify-center text-xs text-onyx-muted">
        <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
        Carregando configurações...
      </div>
    );
  }

  return (
    <div className="mx-auto flex w-full max-w-4xl flex-col gap-5 p-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-sm font-semibold text-onyx-ink">Configurações da Instância</h2>
          <p className="text-xs text-onyx-muted">
            Alterações são salvas automaticamente e prevalecem sobre as configurações globais.
          </p>
        </div>
        {saveState === "saving" ? (
          <span className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs text-onyx-secondary">
            <Loader2 size={13} className="spin-fast text-onyx-accent" />
            <span>Salvando...</span>
          </span>
        ) : saveState === "saved" ? (
          <span className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs text-onyx-secondary">
            <Check size={13} className="text-onyx-accent" />
            <span>Salvo</span>
          </span>
        ) : null}
      </div>

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {/* Identity */}
      <section className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-5">
        <h3 className="text-xs font-semibold text-onyx-ink">Identidade</h3>
        <div className="space-y-1.5">
          <label className="text-[11px] font-medium text-onyx-secondary">Nome</label>
          <input
            type="text"
            required
            value={name}
            onChange={(e) => setName(e.target.value)}
            className="h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink focus:border-onyx-accent/60 focus:outline-none"
          />
        </div>

        <div className="space-y-1.5">
          <label className="text-[11px] font-medium text-onyx-secondary">Ícone da Instância</label>
          <div className="flex flex-wrap gap-2">
            {INSTANCE_ICON_KEYS.map((key) => (
              <button
                key={key}
                type="button"
                onClick={() => setIconKey(key)}
                title={INSTANCE_ICON_LABELS[key]}
                aria-label={INSTANCE_ICON_LABELS[key]}
                className={`anim-btn flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border ${
                  iconKey === key
                    ? "border-onyx-accent bg-onyx-accent/18 text-onyx-accent"
                    : "border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink"
                }`}
              >
                <InstanceCrestIcon iconKey={key} size={16} />
              </button>
            ))}
          </div>
        </div>
      </section>

      {/* Version & Loader */}
      <section className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-5">
        <div className="flex items-center justify-between">
          <h3 className="text-xs font-semibold text-onyx-ink">Versão do Minecraft e Loader</h3>
          {isRunning ? (
            <span className="font-mono-tech text-[11px] text-status-warn">
              Feche a instância para alterar
            </span>
          ) : null}
        </div>

        <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
          <div className="space-y-1.5">
            <label className="text-[11px] font-medium text-onyx-secondary">Minecraft</label>
            <select
              value={mcVersion}
              disabled={isRunning}
              onChange={(e) => setMcVersion(e.target.value)}
              className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink focus:border-onyx-accent/60 focus:outline-none disabled:opacity-45"
            >
              {mcVersions.length === 0 ? (
                <option value={mcVersion}>{mcVersion}</option>
              ) : (
                mcVersions.map((v) => (
                  <option key={v.id} value={v.id}>
                    {v.id}
                  </option>
                ))
              )}
            </select>
          </div>

          <div className="space-y-1.5">
            <label className="text-[11px] font-medium text-onyx-secondary">Mod Loader</label>
            <select
              value={loader}
              disabled={isRunning}
              onChange={(e) => setLoader(e.target.value as LoaderKind)}
              className="h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink focus:border-onyx-accent/60 focus:outline-none disabled:opacity-45"
            >
              {LOADERS.map((l) => (
                <option key={l.id} value={l.id}>
                  {l.label}
                </option>
              ))}
            </select>
          </div>

          <div className="space-y-1.5">
            <label className="text-[11px] font-medium text-onyx-secondary">Versão do Loader</label>
            <select
              value={loaderVersion}
              disabled={isRunning || loader === "vanilla"}
              onChange={(e) => setLoaderVersion(e.target.value)}
              className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink focus:border-onyx-accent/60 focus:outline-none disabled:opacity-45"
            >
              {loader === "vanilla" ? (
                <option value="">Não aplicavel</option>
              ) : loaderVersions.length === 0 ? (
                <option value={loaderVersion}>{loaderVersion || "Padrão"}</option>
              ) : (
                loaderVersions.map((v) => (
                  <option key={v.version} value={v.version}>
                    {v.version}
                    {v.recommended ? " (recomendada)" : ""}
                  </option>
                ))
              )}
            </select>
          </div>
        </div>
      </section>

      {/* Memory & Window Overrides */}
      <section className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <h3 className="text-xs font-semibold text-onyx-ink">Memória RAM</h3>
            <span
              className={`font-mono-tech rounded border px-1.5 py-0.5 text-[10px] ${
                memOverride
                  ? "border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent"
                  : "border-onyx-border bg-onyx-canvas text-onyx-muted"
              }`}
            >
              {memOverride ? "Override" : "Global"}
            </span>
          </div>
          <label className="flex cursor-pointer items-center gap-2 text-xs text-onyx-secondary">
            <input
              type="checkbox"
              checked={memOverride}
              onChange={(e) => setMemOverride(e.target.checked)}
              className="accent-onyx-accent"
            />
            <span>Sobrescrever global</span>
          </label>
        </div>

        <div className="grid grid-cols-2 gap-4">
          <div className="space-y-1">
            <label className="text-[11px] text-onyx-secondary">Mínimo (MB)</label>
            <input
              type="number"
              min={256}
              step={256}
              disabled={!memOverride}
              value={minMb}
              onChange={(e) => setMinMb(Number(e.target.value))}
              className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink disabled:opacity-45"
            />
          </div>
          <div className="space-y-1">
            <label className="text-[11px] text-onyx-secondary">Máximo (MB)</label>
            <input
              type="number"
              min={512}
              step={256}
              disabled={!memOverride}
              value={maxMb}
              onChange={(e) => setMaxMb(Number(e.target.value))}
              className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink disabled:opacity-45"
            />
          </div>
        </div>

        <div className="border-t border-onyx-border pt-4">
          <div className="mb-3 flex items-center justify-between">
            <div className="flex items-center gap-2">
              <h3 className="text-xs font-semibold text-onyx-ink">Janela do Jogo</h3>
              <span
                className={`font-mono-tech rounded border px-1.5 py-0.5 text-[10px] ${
                  winOverride
                    ? "border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent"
                    : "border-onyx-border bg-onyx-canvas text-onyx-muted"
                }`}
              >
                {winOverride ? "Override" : "Global"}
              </span>
            </div>
            <label className="flex cursor-pointer items-center gap-2 text-xs text-onyx-secondary">
              <input
                type="checkbox"
                checked={winOverride}
                onChange={(e) => setWinOverride(e.target.checked)}
                className="accent-onyx-accent"
              />
              <span>Sobrescrever global</span>
            </label>
          </div>
          <div className="grid grid-cols-3 gap-3">
            <input
              type="number"
              disabled={!winOverride}
              value={winWidth}
              onChange={(e) => setWinWidth(Number(e.target.value))}
              placeholder="Largura"
              className="font-mono-tech h-9 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink disabled:opacity-45"
            />
            <input
              type="number"
              disabled={!winOverride}
              value={winHeight}
              onChange={(e) => setWinHeight(Number(e.target.value))}
              placeholder="Altura"
              className="font-mono-tech h-9 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink disabled:opacity-45"
            />
            <label className="flex items-center gap-2 text-xs text-onyx-secondary">
              <input
                type="checkbox"
                disabled={!winOverride}
                checked={winMax}
                onChange={(e) => setWinMax(e.target.checked)}
                className="accent-onyx-accent"
              />
              <span>Maximizada</span>
            </label>
          </div>
        </div>
      </section>

      {/* Java & JVM Hooks */}
      <section className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <h3 className="text-xs font-semibold text-onyx-ink">Java, JVM Args e Hooks</h3>
            <span
              className={`font-mono-tech rounded border px-1.5 py-0.5 text-[10px] ${
                javaPath.trim()
                  ? "border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent"
                  : "border-onyx-border bg-onyx-canvas text-onyx-muted"
              }`}
            >
              {javaPath.trim() ? "Override" : "Global"}
            </span>
          </div>
          {javaPath.trim() ? (
            <button
              type="button"
              onClick={() => setJavaPath("")}
              className="inline-flex cursor-pointer items-center gap-1 text-[11px] text-onyx-secondary hover:text-onyx-accent"
            >
              <RotateCcw size={11} /> Usar Global
            </button>
          ) : null}
        </div>

        <div className="space-y-3">
          <div className="space-y-1">
            <label className="text-[11px] text-onyx-secondary">
              Caminho do executavel Java (vazio = selecao global)
            </label>
            <input
              type="text"
              value={javaPath}
              onChange={(e) => setJavaPath(e.target.value)}
              placeholder="C:\Program Files\Eclipse Adoptium\jdk-21\bin\javaw.exe"
              className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
            />
          </div>

          <label className="flex cursor-pointer items-center gap-2 text-xs text-onyx-secondary">
            <input
              type="checkbox"
              checked={ignoreJavaCompat}
              onChange={(e) => setIgnoreJavaCompat(e.target.checked)}
              className="accent-onyx-accent"
            />
            <span>Ignorar verificação de compatibilidade de versão do Java</span>
          </label>

          <div className="space-y-1">
            <label className="text-[11px] text-onyx-secondary">Argumentos extras da JVM</label>
            <input
              type="text"
              value={jvmArgs}
              onChange={(e) => setJvmArgs(e.target.value)}
              placeholder="-XX:+UseG1GC -XX:+UnlockExperimentalVMOptions"
              className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
            />
          </div>

          <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
            <div className="space-y-1">
              <label className="text-[11px] text-onyx-secondary">Comando Pre-Launch</label>
              <input
                type="text"
                value={preLaunch}
                onChange={(e) => setPreLaunch(e.target.value)}
                placeholder="Opcional"
                className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
              />
            </div>
            <div className="space-y-1">
              <label className="text-[11px] text-onyx-secondary">Comando Post-Exit</label>
              <input
                type="text"
                value={postExit}
                onChange={(e) => setPostExit(e.target.value)}
                placeholder="Opcional"
                className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
              />
            </div>
          </div>

          <div className="space-y-1">
            <label className="text-[11px] text-onyx-secondary">
              Pasta Global de Data Packs (opcional, ex.: config/paxi/datapacks)
            </label>
            <input
              type="text"
              value={globalDataPacksPath}
              onChange={(e) => setGlobalDataPacksPath(e.target.value)}
              placeholder="datapacks/ (padrão)"
              className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent/60 focus:outline-none"
            />
          </div>
        </div>
      </section>

      {/* Instance Backups (Snapshots) */}
      <section className="onyx-facet rounded-xl border border-onyx-border bg-onyx-surface p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-start gap-2.5">
            <Archive size={16} className="mt-0.5 shrink-0 text-onyx-accent" />
            <div>
              <h3 className="text-xs font-semibold text-onyx-ink">Backups da Instância</h3>
              <p className="text-xs text-onyx-secondary">
                Crie snapshots completos, restaure versões anteriores ou limpe backups antigos.
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={() => setBackupsModalOpen(true)}
            className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs font-medium text-onyx-ink hover:border-onyx-accent/60 hover:text-onyx-accent"
          >
            <Archive size={13} />
            <span>Gerenciar Backups</span>
          </button>
        </div>
      </section>

      <InstanceBackupsModal
        open={backupsModalOpen}
        instanceId={instance.id}
        instanceName={name.trim() || instance.name}
        isRunning={isRunning}
        onClose={() => setBackupsModalOpen(false)}
        onUpdated={() => {
          loadManifest();
          onUpdated();
        }}
        onOpenRestored={(m) => onOpenCloned?.(m)}
        onNotify={(title, msg) => onNotify(title, msg)}
      />

      {/* Clone Instance */}
      <section className="onyx-facet rounded-xl border border-onyx-border bg-onyx-surface p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-start gap-2.5">
            <Copy size={16} className="mt-0.5 shrink-0 text-onyx-accent" />
            <div>
              <h3 className="text-xs font-semibold text-onyx-ink">Clonar Instância</h3>
              <p className="text-xs text-onyx-secondary">
                Crie uma cópia desta instância escolhendo exatamente quais pastas e arquivos incluir.
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={() => setCloneModalOpen(true)}
            className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs font-medium text-onyx-ink hover:border-onyx-accent/60 hover:text-onyx-accent"
          >
            <Copy size={13} />
            <span>Clonar Instância</span>
          </button>
        </div>
      </section>

      <CloneInstanceModal
        open={cloneModalOpen}
        instanceId={instance.id}
        instanceName={name.trim() || instance.name}
        instanceIconKey={iconKey}
        isRunning={isRunning}
        onClose={() => setCloneModalOpen(false)}
        onCloned={() => onUpdated()}
        onOpenCloned={(m) => onOpenCloned?.(m)}
      />

      {/* Export Instance */}
      <section className="onyx-facet rounded-xl border border-onyx-border bg-onyx-surface p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-start gap-2.5">
            <FileArchive size={16} className="mt-0.5 shrink-0 text-onyx-accent" />
            <div>
              <h3 className="text-xs font-semibold text-onyx-ink">Exportar Instância</h3>
              <p className="text-xs text-onyx-secondary">
                Exporte esta instancia como backup Onyx (.zip), Modrinth (.mrpack) ou CurseForge (.zip).
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={() => setExportModalOpen(true)}
            className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs font-medium text-onyx-ink hover:border-onyx-accent/60 hover:text-onyx-accent"
          >
            <FileArchive size={13} />
            <span>Exportar Instância</span>
          </button>
        </div>
      </section>

      <ExportInstanceModal
        open={exportModalOpen}
        instanceId={instance.id}
        instanceName={name.trim() || instance.name}
        isRunning={isRunning}
        onClose={() => setExportModalOpen(false)}
        onNotify={(title, msg) => onNotify(title, msg)}
      />

      {/* Danger Zone */}
      <section className="rounded-xl border border-status-danger/35 bg-status-danger/8 p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-start gap-2.5">
            <AlertTriangle size={16} className="mt-0.5 shrink-0 text-status-danger" />
            <div>
              <h3 className="text-xs font-semibold text-onyx-ink">Excluir Instância</h3>
              <p className="text-xs text-onyx-secondary">
                Move a pasta inteira da instancia (mods, mundos e capturas) para a Lixeira do
                Windows.
              </p>
            </div>
          </div>

          {!confirmDelete ? (
            <button
              type="button"
              disabled={isRunning}
              onClick={() => setConfirmDelete(true)}
              className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-status-danger/50 bg-status-danger/15 px-3 text-xs font-semibold text-status-danger hover:bg-status-danger/25 disabled:opacity-40"
            >
              <Trash2 size={13} />
              <span>Excluir Instância</span>
            </button>
          ) : (
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => setConfirmDelete(false)}
                className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-secondary"
              >
                Cancelar
              </button>
              <button
                type="button"
                disabled={deleting}
                onClick={handleDelete}
                className="anim-btn h-8 cursor-pointer rounded-lg bg-status-danger px-3 text-xs font-semibold text-white disabled:opacity-50"
              >
                {deleting ? "Excluindo..." : "Confirmar Exclusão"}
              </button>
            </div>
          )}
        </div>
      </section>
    </div>
  );
}
