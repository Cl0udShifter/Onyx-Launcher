import { useEffect, useState } from "react";
import {
  AlertTriangle,
  ArrowUpCircle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  Globe,
  HardDrive,
  KeyRound,
  Loader2,
  Lock,
  MemoryStick,
  Palette,
  RefreshCw,
  RotateCcw,
  RotateCw,
  Save,
  ShieldCheck,
  SkipForward,
  Terminal,
  Trash2,
  UserPlus,
  UserRound,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  Account_Serialize,
  AppTheme,
  DeviceCodeChallenge,
  DownloadedUpdate,
  GlobalSettings_Serialize,
  ProxyKind,
  ResolvedStoragePaths_Serialize,
  StorageCategoryKind,
  StorageCleanupTarget,
  StoragePathSource,
  StorageSettings_Serialize,
  StorageUsageReport,
  TaskProgressEvent_Serialize,
  UpdateCheckResult_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { createTaskId, formatBytes, formatRelativeUtc, isLinuxPlatform } from "../lib/format";
import { applyAppTheme, CRYSTAL_THEMES } from "../lib/themes";
import { ErrorBanner } from "../components/ErrorBanner";
import { OnyxCrystalLogo } from "../components/BrandIcons";
import {
  StoragePathsConfirmModal,
  type StoragePathChangeItem,
} from "../components/StoragePathsConfirmModal";

export type SettingsTab = "general" | "network" | "accounts" | "storage" | "updates";

type OverridableStorageField =
  | "instancesDir"
  | "librariesDir"
  | "assetsDir"
  | "javaDir"
  | "backupsDir";

const STORAGE_OVERRIDE_CATEGORIES: {
  kind: StorageCategoryKind;
  field: OverridableStorageField;
  subdir: string;
  label: string;
}[] = [
  { kind: "instances", field: "instancesDir", subdir: "instances", label: "Instâncias e Mods" },
  { kind: "libraries", field: "librariesDir", subdir: "libraries", label: "Bibliotecas" },
  { kind: "assets", field: "assetsDir", subdir: "assets", label: "Assets do Minecraft" },
  { kind: "java", field: "javaDir", subdir: "java", label: "Runtimes Java" },
  { kind: "backups", field: "backupsDir", subdir: "backups", label: "Backups de Instâncias" },
];

const EMPTY_STORAGE_SETTINGS: StorageSettings_Serialize = {
  baseDir: null,
  instancesDir: null,
  librariesDir: null,
  assetsDir: null,
  javaDir: null,
  backupsDir: null,
};

function joinOsPath(base: string, child: string, linux: boolean): string {
  const sep = linux ? "/" : "\\";
  const cleaned = base.trim().replace(/[\\/]+$/, "");
  if (!cleaned) return child;
  return `${cleaned}${sep}${child}`;
}

function normalizePathForCompare(raw: string, linux: boolean): string {
  const trimmed = raw.trim().replace(/[\\/]+$/, "");
  return linux ? trimmed : trimmed.replace(/\//g, "\\").toLowerCase();
}

function cleanOptionalPath(raw: string | null | undefined): string | null {
  const trimmed = (raw ?? "").trim();
  return trimmed.length > 0 ? trimmed : null;
}

function storageSourceLabel(source: StoragePathSource): string {
  if (source === "custom") return "Personalizado";
  if (source === "baseDir") return "Pasta base";
  return "Padrão";
}

interface SettingsScreenProps {
  initialTab?: SettingsTab;
  settings: GlobalSettings_Serialize | null;
  accounts: Account_Serialize[];
  currentVersion: string;
  updateCheck: UpdateCheckResult_Serialize | null;
  checkingUpdate: boolean;
  downloadedUpdate: DownloadedUpdate | null;
  downloadingUpdate: boolean;
  installingUpdate: boolean;
  updateProgress: TaskProgressEvent_Serialize | null;
  runningCount: number;
  onCheckUpdates: (includePrerelease?: boolean | null) => void;
  onDownloadUpdate: () => void;
  onCancelUpdateDownload: () => void;
  onInstallUpdate: () => void;
  onSkipUpdateVersion: (version: string | null) => void;
  onOpenUpdateModal: () => void;
  onSettingsSaved: (updated: GlobalSettings_Serialize) => void;
  onAccountsChanged: () => void;
  onNotify: (
    title: string,
    message?: string,
    options?: {
      onUndo?: () => void | Promise<void>;
      onCommit?: () => void | Promise<void>;
    },
  ) => void;
}

export function SettingsScreen({
  initialTab = "general",
  settings,
  accounts,
  currentVersion,
  updateCheck,
  checkingUpdate,
  downloadedUpdate,
  downloadingUpdate,
  installingUpdate,
  updateProgress,
  runningCount,
  onCheckUpdates,
  onDownloadUpdate,
  onCancelUpdateDownload,
  onInstallUpdate,
  onSkipUpdateVersion,
  onOpenUpdateModal,
  onSettingsSaved,
  onAccountsChanged,
  onNotify,
}: SettingsScreenProps) {
  const isLinux = isLinuxPlatform();
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [draft, setDraft] = useState<GlobalSettings_Serialize | null>(settings);
  const [jvmArgsText, setJvmArgsText] = useState("");
  const [saving, setSaving] = useState(false);
  const [offlineName, setOfflineName] = useState("");
  const [authBusy, setAuthBusy] = useState(false);
  const [deviceCode, setDeviceCode] = useState<DeviceCodeChallenge | null>(null);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [storageReport, setStorageReport] = useState<StorageUsageReport | null>(null);
  const [loadingStorage, setLoadingStorage] = useState(false);
  const [cleaningTarget, setCleaningTarget] = useState<StorageCleanupTarget | null>(null);
  const [resolvedPaths, setResolvedPaths] = useState<ResolvedStoragePaths_Serialize | null>(null);
  const [storageDraft, setStorageDraft] = useState<StorageSettings_Serialize>(EMPTY_STORAGE_SETTINGS);
  const [showCategoryOverrides, setShowCategoryOverrides] = useState(false);
  const [storageModalOpen, setStorageModalOpen] = useState(false);
  const [moveExistingFiles, setMoveExistingFiles] = useState(true);
  const [updatingStoragePaths, setUpdatingStoragePaths] = useState(false);
  const [storageMigrateTaskId, setStorageMigrateTaskId] = useState<string | null>(null);
  const [storageMigrateProgress, setStorageMigrateProgress] =
    useState<TaskProgressEvent_Serialize | null>(null);
  const [storageModalError, setStorageModalError] = useState<ParsedCoreError | null>(null);
  const [proxyPassword, setProxyPassword] = useState("");
  const [showProxyPassword, setShowProxyPassword] = useState(false);
  const [clearingProxyPassword, setClearingProxyPassword] = useState(false);

  async function refreshStorageUsage() {
    setLoadingStorage(true);
    setError(null);
    try {
      const [report, paths] = await Promise.all([
        api.storageGetUsage(),
        api.storageGetResolvedPaths(),
      ]);
      setStorageReport(report);
      setResolvedPaths(paths);
      setStorageDraft(structuredClone(paths.configured));
      const hasCustomOverride = STORAGE_OVERRIDE_CATEGORIES.some((c) =>
        Boolean(cleanOptionalPath(paths.configured[c.field])),
      );
      if (hasCustomOverride) {
        setShowCategoryOverrides(true);
      }
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoadingStorage(false);
    }
  }

  function resolveDraftEntry(
    field: OverridableStorageField,
    subdir: string,
  ): { path: string; source: StoragePathSource } {
    const explicit = cleanOptionalPath(storageDraft[field]);
    if (explicit) return { path: explicit, source: "custom" };
    const base = cleanOptionalPath(storageDraft.baseDir);
    if (base) return { path: joinOsPath(base, subdir, isLinux), source: "baseDir" };
    const root = resolvedPaths?.dataDir ?? storageReport?.dataDir ?? "";
    return { path: joinOsPath(root, subdir, isLinux), source: "default" };
  }

  const storageChanges: StoragePathChangeItem[] = resolvedPaths
    ? STORAGE_OVERRIDE_CATEGORIES.flatMap((cat) => {
        const currentEntry = resolvedPaths.entries.find((e) => e.kind === cat.kind);
        const fromPath =
          currentEntry?.path ?? joinOsPath(resolvedPaths.dataDir, cat.subdir, isLinux);
        const nextEntry = resolveDraftEntry(cat.field, cat.subdir);
        if (
          normalizePathForCompare(fromPath, isLinux) ===
          normalizePathForCompare(nextEntry.path, isLinux)
        ) {
          return [];
        }
        return [
          {
            kind: cat.kind,
            label: cat.label,
            fromPath,
            toPath: nextEntry.path,
          },
        ];
      })
    : [];

  const hasConfiguredStorage = Boolean(
    cleanOptionalPath(storageDraft.baseDir) ||
      STORAGE_OVERRIDE_CATEGORIES.some((c) => Boolean(cleanOptionalPath(storageDraft[c.field]))),
  );

  const customOverridesCount = STORAGE_OVERRIDE_CATEGORIES.filter((c) =>
    Boolean(cleanOptionalPath(storageDraft[c.field])),
  ).length;

  const isStorageDraftDirty = resolvedPaths
    ? cleanOptionalPath(storageDraft.baseDir) !== cleanOptionalPath(resolvedPaths.configured.baseDir) ||
      STORAGE_OVERRIDE_CATEGORIES.some(
        (c) =>
          cleanOptionalPath(storageDraft[c.field]) !==
          cleanOptionalPath(resolvedPaths.configured[c.field]),
      )
    : false;

  async function handlePickStorageFolder(
    field: "baseDir" | OverridableStorageField,
    title: string,
    fallbackPath?: string,
  ) {
    try {
      const picked = await api.pickDirectory(
        title,
        cleanOptionalPath(storageDraft[field]) ?? fallbackPath ?? resolvedPaths?.dataDir,
      );
      if (picked) {
        setStorageDraft((prev) => ({ ...prev, [field]: picked }));
      }
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  function handleRestoreStorageDefaults() {
    setStorageDraft({ ...EMPTY_STORAGE_SETTINGS });
  }

  function handleDiscardStorageDraft() {
    if (resolvedPaths) {
      setStorageDraft(structuredClone(resolvedPaths.configured));
    }
  }

  function handleOpenStorageConfirm() {
    setStorageModalError(null);
    setStorageMigrateProgress(null);
    setMoveExistingFiles(true);
    setStorageModalOpen(true);
  }

  async function handleConfirmStoragePaths() {
    if (updatingStoragePaths || runningCount > 0) return;
    const normalized: StorageSettings_Serialize = {
      baseDir: cleanOptionalPath(storageDraft.baseDir),
      instancesDir: cleanOptionalPath(storageDraft.instancesDir),
      librariesDir: cleanOptionalPath(storageDraft.librariesDir),
      assetsDir: cleanOptionalPath(storageDraft.assetsDir),
      javaDir: cleanOptionalPath(storageDraft.javaDir),
      backupsDir: cleanOptionalPath(storageDraft.backupsDir),
    };
    const taskId = createTaskId("storage_paths");
    setUpdatingStoragePaths(true);
    setStorageMigrateTaskId(taskId);
    setStorageMigrateProgress(null);
    setStorageModalError(null);
    try {
      const result = await api.storageUpdatePaths(
        { storage: normalized, moveExisting: moveExistingFiles },
        taskId,
        (ev) => setStorageMigrateProgress(ev),
      );
      onSettingsSaved(result.settings);
      setResolvedPaths(result.resolved);
      setStorageDraft(structuredClone(result.resolved.configured));
      setStorageModalOpen(false);
      if (result.moved.length > 0) {
        const totalFiles = result.moved.reduce((acc, m) => acc + m.filesMoved, 0);
        const totalBytes = result.moved.reduce((acc, m) => acc + (m.bytesMoved ?? 0), 0);
        onNotify(
          "Diretórios migrados com sucesso",
          `${result.moved.length} pasta(s) movida(s) (${totalFiles} arquivo(s), ${formatBytes(totalBytes)})`,
        );
      } else {
        onNotify("Locais de armazenamento atualizados");
      }
      await refreshStorageUsage();
    } catch (err) {
      setStorageModalError(normalizeCoreError(err));
    } finally {
      setUpdatingStoragePaths(false);
      setStorageMigrateTaskId(null);
    }
  }

  async function handleAbortStorageMigration() {
    if (!storageMigrateTaskId) return;
    try {
      await api.taskCancel(storageMigrateTaskId);
    } catch {
      // Ignore cancel race if task already finished
    }
  }

  async function handleStorageCleanup(target: StorageCleanupTarget, label: string) {
    setCleaningTarget(target);
    setError(null);
    try {
      const res = await api.storageCleanup(target);
      const freed = res.freedBytes ?? 0;
      const freedText =
        freed > 0
          ? `${formatBytes(freed)} liberados (${res.removedItems} item(ns))`
          : `${res.removedItems} item(ns) removido(s)`;
      onNotify(`${label} concluída`, freedText);
      await refreshStorageUsage();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setCleaningTarget(null);
    }
  }

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab]);

  useEffect(() => {
    if (tab === "storage") {
      refreshStorageUsage();
    }
  }, [tab]);

  useEffect(() => {
    if (settings) {
      setDraft(structuredClone(settings));
      setJvmArgsText(settings.java.extraJvmArgs.join(" "));
    }
  }, [settings]);

  async function handleSaveSettings(e: React.FormEvent) {
    e.preventDefault();
    if (!draft) return;
    setSaving(true);
    setError(null);
    try {
      const previous = settings ? structuredClone(settings) : null;
      const payload: GlobalSettings_Serialize = {
        ...draft,
        java: {
          ...draft.java,
          extraJvmArgs: jvmArgsText.trim() ? jvmArgsText.trim().split(/\s+/) : [],
        },
      };
      let updated = await api.settingsUpdate(payload);
      if (tab === "network" && proxyPassword.length > 0) {
        updated = await api.settingsSetProxyPassword(proxyPassword);
        setProxyPassword("");
        setShowProxyPassword(false);
      }
      onSettingsSaved(updated);
      onNotify("Configurações globais alteradas", undefined, {
        onUndo: previous
          ? async () => {
              const reverted = await api.settingsUpdate(previous);
              setDraft(reverted);
              setJvmArgsText(reverted.java.extraJvmArgs.join(" "));
              onSettingsSaved(reverted);
            }
          : undefined,
      });
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleSelectTheme(nextTheme: AppTheme) {
    if (!draft || draft.theme === nextTheme) return;
    const nextDraft: GlobalSettings_Serialize = { ...draft, theme: nextTheme };
    setDraft(nextDraft);
    applyAppTheme(nextTheme);
    setError(null);
    try {
      const updated = await api.settingsUpdate(nextDraft);
      onSettingsSaved(updated);
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  async function handleClearProxyPassword() {
    setClearingProxyPassword(true);
    setError(null);
    try {
      const updated = await api.settingsSetProxyPassword(null);
      setProxyPassword("");
      setShowProxyPassword(false);
      setDraft((prev) =>
        prev
          ? {
              ...prev,
              proxy: { ...prev.proxy, passwordSecretKey: updated.proxy.passwordSecretKey },
            }
          : updated,
      );
      onSettingsSaved(updated);
      onNotify(
        "Senha do proxy removida",
        isLinux
          ? "Credencial cifrada limpa do cofre local."
          : "Credencial cifrada limpa do armazenamento DPAPI.",
      );
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setClearingProxyPassword(false);
    }
  }

  async function handleAddOffline(e: React.FormEvent) {
    e.preventDefault();
    if (!offlineName.trim()) return;
    setError(null);
    setAuthBusy(true);
    try {
      await api.authAddOfflineAccount(offlineName.trim());
      setOfflineName("");
      onAccountsChanged();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setAuthBusy(false);
    }
  }

  async function handleMsaLoopback() {
    setError(null);
    setAuthBusy(true);
    try {
      await api.authLoginMsaLoopback(createTaskId("msa_loop"));
      onAccountsChanged();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setAuthBusy(false);
    }
  }

  async function handleMsaDeviceCode() {
    setError(null);
    setDeviceCode(null);
    setAuthBusy(true);
    try {
      await api.authLoginMsaDeviceCode(createTaskId("msa_dev"), (ch) => {
        setDeviceCode(ch);
      });
      setDeviceCode(null);
      onAccountsChanged();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setAuthBusy(false);
    }
  }

  async function handleSetActiveAccount(id: string) {
    setError(null);
    try {
      await api.authSetActiveAccount(id);
      onAccountsChanged();
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  async function handleRefreshAccount(id: string) {
    setError(null);
    try {
      await api.authRefreshAccount(id);
      onAccountsChanged();
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  async function handleRemoveAccount(id: string) {
    setError(null);
    try {
      await api.authRemoveAccount(id);
      onAccountsChanged();
      onNotify("Conta removida");
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  return (
    <div className="space-y-5 p-6">
      {/* Segmented Tabs */}
      <div className="inline-flex items-center gap-1 rounded-xl border border-onyx-border bg-onyx-surface p-1">
        {(
          [
            { id: "general", label: "Memória, Java & Console", icon: MemoryStick },
            { id: "network", label: "Rede & Proxy", icon: Globe },
            { id: "accounts", label: `Contas (${accounts.length})`, icon: UserRound },
            { id: "storage", label: "Armazenamento", icon: HardDrive },
            { id: "updates", label: "Atualizações", icon: ArrowUpCircle },
          ] as { id: SettingsTab; label: string; icon: typeof MemoryStick }[]
        ).map((t) => {
          const Icon = t.icon;
          const active = tab === t.id;
          const showBadge =
            t.id === "updates" && Boolean(updateCheck?.updateAvailable && !updateCheck.skipped);
          return (
            <button
              key={t.id}
              type="button"
              onClick={() => setTab(t.id)}
              className={`anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium ${
                active
                  ? "bg-onyx-accent/15 text-onyx-accent"
                  : "text-onyx-secondary hover:text-onyx-ink"
              }`}
            >
              <Icon size={14} />
              <span>{t.label}</span>
              {showBadge ? (
                <span className="font-mono-tech rounded bg-onyx-accent px-1 py-0.5 text-[9px] font-bold leading-none text-onyx-on-accent">
                  NOVA
                </span>
              ) : null}
            </button>
          );
        })}
      </div>

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {tab === "general" && draft ? (
        <form onSubmit={handleSaveSettings} className="w-full space-y-4">
          {/* Crystal Themes */}
          <div className="onyx-facet space-y-3 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="flex items-center gap-2 text-xs font-semibold text-onyx-ink">
              <Palette size={15} className="text-onyx-accent" />
              Cristais
            </div>
            <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4 xl:grid-cols-8">
              {CRYSTAL_THEMES.map((theme) => {
                const selected = (draft.theme ?? "onyx") === theme.id;
                return (
                  <button
                    key={theme.id}
                    type="button"
                    onClick={() => handleSelectTheme(theme.id)}
                    className={`anim-btn flex cursor-pointer items-center gap-2.5 rounded-xl border px-3 py-2.5 text-left ${
                      selected
                        ? "border-onyx-accent bg-onyx-accent/14"
                        : "border-onyx-border bg-onyx-canvas/70 hover:border-onyx-border-strong"
                    }`}
                  >
                    <div
                      className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border"
                      style={{
                        backgroundColor: theme.canvas,
                        borderColor: selected ? theme.accent : "#2c2c3a",
                      }}
                    >
                      <OnyxCrystalLogo
                        size={18}
                        colors={{
                          ink: "#f3f3f8",
                          accent: theme.accent,
                          mid: theme.mid,
                          rim: theme.rim,
                          deep: theme.deep,
                        }}
                      />
                    </div>
                    <span className="truncate text-xs font-semibold text-onyx-ink">
                      {theme.name}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>

          {/* Memory & Window */}
          <div className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="flex items-center gap-2 text-xs font-semibold text-onyx-ink">
              <MemoryStick size={15} className="text-onyx-accent" />
              Memória JVM e Janela Padrão
            </div>
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Min RAM (MB)</span>
                <input
                  type="number"
                  step={256}
                  min={256}
                  value={draft.memory.minMb}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      memory: { ...draft.memory, minMb: Number(e.target.value) },
                    })
                  }
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Max RAM (MB)</span>
                <input
                  type="number"
                  step={256}
                  min={512}
                  value={draft.memory.maxMb}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      memory: { ...draft.memory, maxMb: Number(e.target.value) },
                    })
                  }
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Largura (px)</span>
                <input
                  type="number"
                  value={draft.window.width}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      window: { ...draft.window, width: Number(e.target.value) },
                    })
                  }
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Altura (px)</span>
                <input
                  type="number"
                  value={draft.window.height}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      window: { ...draft.window, height: Number(e.target.value) },
                    })
                  }
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                />
              </label>
            </div>
            <div className="flex flex-wrap gap-5 text-xs text-onyx-secondary">
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={draft.memory.lowMemWarning}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      memory: { ...draft.memory, lowMemWarning: e.target.checked },
                    })
                  }
                />
                Avisar quando memória livre estiver baixa
              </label>
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={draft.window.maximized}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      window: { ...draft.window, maximized: e.target.checked },
                    })
                  }
                />
                Iniciar janela maximizada
              </label>
            </div>
          </div>

          {/* Java Defaults */}
          <div className="onyx-facet space-y-3 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="text-xs font-semibold text-onyx-ink">Java Padrão</div>
            <label className="block space-y-1">
              <span className="text-[11px] text-onyx-muted">Argumentos JVM globais</span>
              <input
                type="text"
                value={jvmArgsText}
                onChange={(e) => setJvmArgsText(e.target.value)}
                className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 py-1.5 text-xs text-onyx-ink"
              />
            </label>
            <div className="flex flex-wrap gap-5 text-xs text-onyx-secondary">
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={draft.java.autoSwitch}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      java: { ...draft.java, autoSwitch: e.target.checked },
                    })
                  }
                />
                Auto-switch de major Java por versão do Minecraft
              </label>
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={draft.java.autoDownload}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      java: { ...draft.java, autoDownload: e.target.checked },
                    })
                  }
                />
                Baixar runtime ausente automaticamente
              </label>
            </div>
          </div>

          {/* Console */}
          <div className="onyx-facet space-y-3 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="flex items-center gap-2 text-xs font-semibold text-onyx-ink">
              <Terminal size={15} className="text-onyx-accent" />
              Console e Logs
            </div>
            <div className="flex flex-wrap items-center gap-5 text-xs text-onyx-secondary">
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={draft.console.showOnLaunch}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      console: { ...draft.console, showOnLaunch: e.target.checked },
                    })
                  }
                />
                Abrir Console ao iniciar
              </label>
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={draft.console.showOnError}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      console: { ...draft.console, showOnError: e.target.checked },
                    })
                  }
                />
                Abrir Console em caso de crash
              </label>
              <label className="flex items-center gap-2">
                <span>Buffer máximo:</span>
                <input
                  type="number"
                  min={500}
                  max={50000}
                  step={500}
                  value={draft.console.maxLines}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      console: { ...draft.console, maxLines: Number(e.target.value) },
                    })
                  }
                  className="font-mono-tech w-24 rounded-lg border border-onyx-border bg-onyx-canvas px-2 py-1 text-xs text-onyx-ink"
                />
              </label>
            </div>
          </div>

          <div className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div>
              <div className="text-xs font-semibold text-onyx-ink">Backups e Retenção</div>
              <p className="mt-0.5 text-[11px] text-onyx-muted">
                Politica de snapshots automaticos e limites de armazenamento (0 = ilimitado).
              </p>
            </div>

            <div className="flex flex-wrap items-center gap-5 text-xs text-onyx-secondary">
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={draft.backups.autoBackupBeforeModpackUpdate}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      backups: {
                        ...draft.backups,
                        autoBackupBeforeModpackUpdate: e.target.checked,
                      },
                    })
                  }
                />
                Auto-backup antes de atualizar modpack
              </label>

              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={draft.backups.autoBackupBeforeVersionChange}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      backups: {
                        ...draft.backups,
                        autoBackupBeforeVersionChange: e.target.checked,
                      },
                    })
                  }
                />
                Auto-backup antes de mudar versão/loader
              </label>

              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={draft.backups.includeSavesInAutoBackup}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      backups: {
                        ...draft.backups,
                        includeSavesInAutoBackup: e.target.checked,
                      },
                    })
                  }
                />
                Incluir mundos nos backups automáticos
              </label>
            </div>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Max. snapshots / instância</span>
                <input
                  type="number"
                  min={0}
                  max={100}
                  value={draft.backups.maxSnapshotsPerInstance}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      backups: {
                        ...draft.backups,
                        maxSnapshotsPerInstance: Math.max(0, Number(e.target.value) || 0),
                      },
                    })
                  }
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                />
              </label>

              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Max. backups / mundo</span>
                <input
                  type="number"
                  min={0}
                  max={100}
                  value={draft.backups.maxWorldBackupsPerWorld}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      backups: {
                        ...draft.backups,
                        maxWorldBackupsPerWorld: Math.max(0, Number(e.target.value) || 0),
                      },
                    })
                  }
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                />
              </label>

              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Limite total (MB, opcional)</span>
                <input
                  type="number"
                  min={128}
                  step={128}
                  placeholder="Ilimitado"
                  value={draft.backups.maxTotalSizeMb ?? ""}
                  onChange={(e) => {
                    const raw = e.target.value.trim();
                    setDraft({
                      ...draft,
                      backups: {
                        ...draft.backups,
                        maxTotalSizeMb: raw === "" ? null : Math.max(128, Number(raw) || 128),
                      },
                    });
                  }}
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink placeholder:text-onyx-muted"
                />
              </label>
            </div>
          </div>

          <button
            type="submit"
            disabled={saving}
            className="anim-btn inline-flex cursor-pointer items-center gap-2 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
          >
            {saving ? <Loader2 size={14} className="spin-fast" /> : <Save size={14} />}
            Salvar Configurações
          </button>
        </form>
      ) : null}

      {tab === "network" && draft ? (
        <form onSubmit={handleSaveSettings} className="w-full space-y-4">
          <div className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="text-xs font-semibold text-onyx-ink">Downloads Paralelos e Retries</div>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Downloads simultâneos</span>
                <input
                  type="number"
                  min={1}
                  max={32}
                  value={draft.network.maxConcurrentDownloads}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      network: {
                        ...draft.network,
                        maxConcurrentDownloads: Number(e.target.value),
                      },
                    })
                  }
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Timeout (segundos)</span>
                <input
                  type="number"
                  min={5}
                  max={180}
                  value={draft.network.requestTimeoutSecs ?? 30}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      network: {
                        ...draft.network,
                        requestTimeoutSecs: Number(e.target.value),
                      },
                    })
                  }
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Limite de tentativas</span>
                <input
                  type="number"
                  min={0}
                  max={10}
                  value={draft.network.retryLimit}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      network: { ...draft.network, retryLimit: Number(e.target.value) },
                    })
                  }
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                />
              </label>
            </div>
          </div>

          <div className="onyx-facet space-y-3 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="text-xs font-semibold text-onyx-ink">Proxy</div>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Tipo</span>
                <select
                  value={draft.proxy.kind}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      proxy: { ...draft.proxy, kind: e.target.value as ProxyKind },
                    })
                  }
                  className="w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                >
                  <option value="none" className="bg-onyx-dock">Nenhum</option>
                  <option value="system" className="bg-onyx-dock">Sistema</option>
                  <option value="http" className="bg-onyx-dock">HTTP</option>
                  <option value="socks5" className="bg-onyx-dock">SOCKS5</option>
                </select>
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Host</span>
                <input
                  type="text"
                  disabled={draft.proxy.kind === "none" || draft.proxy.kind === "system"}
                  value={draft.proxy.host ?? ""}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      proxy: { ...draft.proxy, host: e.target.value || null },
                    })
                  }
                  placeholder="127.0.0.1"
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink disabled:opacity-40"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Porta</span>
                <input
                  type="number"
                  disabled={draft.proxy.kind === "none" || draft.proxy.kind === "system"}
                  value={draft.proxy.port ?? ""}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      proxy: {
                        ...draft.proxy,
                        port: e.target.value ? Number(e.target.value) : null,
                      },
                    })
                  }
                  placeholder="8080"
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink disabled:opacity-40"
                />
              </label>
            </div>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Usuário (opcional)</span>
                <input
                  type="text"
                  disabled={draft.proxy.kind === "none" || draft.proxy.kind === "system"}
                  value={draft.proxy.username ?? ""}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      proxy: { ...draft.proxy, username: e.target.value || null },
                    })
                  }
                  placeholder="usuário"
                  autoComplete="off"
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink disabled:opacity-40"
                />
              </label>

              <div className="space-y-1">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[11px] text-onyx-muted">
                    {isLinux ? "Senha (cofre cifrado)" : "Senha (DPAPI)"}
                  </span>
                  {draft.proxy.passwordSecretKey != null ? (
                    <div className="flex items-center gap-1.5">
                      <span className="inline-flex items-center gap-1 rounded border border-onyx-accent/40 bg-onyx-accent/14 px-1.5 py-0.5 text-[10px] font-medium text-onyx-accent">
                        <Lock size={9} />
                        Senha salva
                      </span>
                      <button
                        type="button"
                        disabled={clearingProxyPassword || saving}
                        onClick={handleClearProxyPassword}
                        className="cursor-pointer text-[10px] font-medium text-onyx-secondary hover:text-status-danger disabled:opacity-45"
                      >
                        {clearingProxyPassword ? "Limpando..." : "Limpar"}
                      </button>
                    </div>
                  ) : null}
                </div>
                <div className="relative">
                  <input
                    type={showProxyPassword ? "text" : "password"}
                    disabled={draft.proxy.kind === "none" || draft.proxy.kind === "system"}
                    value={proxyPassword}
                    onChange={(e) => setProxyPassword(e.target.value)}
                    placeholder={
                      draft.proxy.passwordSecretKey != null
                        ? "Digite para substituir a senha salva"
                        : "Opcional"
                    }
                    autoComplete="new-password"
                    className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas py-1.5 pl-2.5 pr-8 text-xs text-onyx-ink disabled:opacity-40"
                  />
                  <button
                    type="button"
                    disabled={draft.proxy.kind === "none" || draft.proxy.kind === "system"}
                    onClick={() => setShowProxyPassword((v) => !v)}
                    aria-label={showProxyPassword ? "Ocultar senha" : "Mostrar senha"}
                    className="absolute right-2 top-1/2 -translate-y-1/2 cursor-pointer text-onyx-muted hover:text-onyx-ink disabled:opacity-35"
                  >
                    {showProxyPassword ? <EyeOff size={13} /> : <Eye size={13} />}
                  </button>
                </div>
              </div>
            </div>

            <label className="flex cursor-pointer items-center gap-2 text-xs text-onyx-secondary">
              <input
                type="checkbox"
                checked={draft.proxy.passToJvm}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    proxy: { ...draft.proxy, passToJvm: e.target.checked },
                  })
                }
              />
              Repassar configuração de proxy para a JVM
            </label>
          </div>

          <button
            type="submit"
            disabled={saving}
            className="anim-btn inline-flex cursor-pointer items-center gap-2 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
          >
            {saving ? <Loader2 size={14} className="spin-fast" /> : <Save size={14} />}
            Salvar Rede & Proxy
          </button>
        </form>
      ) : null}

      {tab === "accounts" ? (
        <div className="w-full space-y-5">
          {/* Add Accounts */}
          <div className="grid grid-cols-1 gap-3.5 md:grid-cols-2">
            <div className="onyx-facet space-y-3 rounded-xl border border-onyx-border bg-onyx-surface p-4">
              <div className="flex items-center gap-2 text-xs font-semibold text-onyx-ink">
                <ShieldCheck size={15} className="text-onyx-accent" />
                {isLinux
                  ? "Conta Microsoft (MSA + Cofre Cifrado)"
                  : "Conta Microsoft (MSA + Windows DPAPI)"}
              </div>
              <p className="text-[11px] text-onyx-muted">
                {isLinux
                  ? "Tokens cifrados localmente com AES-256-GCM (permissão 0600). Nenhum token é gravado em texto claro."
                  : "Tokens cifrados localmente com DPAPI. Nenhum token e gravado em texto claro."}
              </p>
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  disabled={authBusy}
                  onClick={handleMsaLoopback}
                  className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3 py-1.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                >
                  {authBusy ? <Loader2 size={13} className="spin-fast" /> : <KeyRound size={13} />}
                  Login Navegador
                </button>
                <button
                  type="button"
                  disabled={authBusy}
                  onClick={handleMsaDeviceCode}
                  className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border-strong bg-onyx-raised px-3 py-1.5 text-xs font-medium text-onyx-ink hover:border-onyx-accent/50 disabled:opacity-50"
                >
                  Device Code
                </button>
              </div>

              {deviceCode ? (
                <div className="stagger-in space-y-1.5 rounded-lg border border-onyx-accent/40 bg-onyx-canvas p-3">
                  <div className="text-[11px] text-onyx-secondary">
                    Acesse <span className="font-mono-tech text-onyx-ink">{deviceCode.verificationUri}</span> e insira:
                  </div>
                  <div className="flex items-center justify-between">
                    <span className="font-mono-tech text-base font-bold tracking-widest text-onyx-accent">
                      {deviceCode.userCode}
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        navigator.clipboard.writeText(deviceCode.userCode).catch(() => {});
                      }}
                      className="anim-btn inline-flex cursor-pointer items-center gap-1 rounded border border-onyx-border px-2 py-1 text-[11px] text-onyx-secondary hover:text-onyx-ink"
                    >
                      <Copy size={11} />
                      Copiar
                    </button>
                  </div>
                </div>
              ) : null}
            </div>

            <form
              onSubmit={handleAddOffline}
              className="onyx-facet flex flex-col justify-between gap-3 rounded-xl border border-onyx-border bg-onyx-surface p-4"
            >
              <div className="space-y-1.5">
                <div className="flex items-center gap-2 text-xs font-semibold text-onyx-ink">
                  <UserPlus size={15} className="text-onyx-accent" />
                  Conta Offline (liberada sem MSA)
                </div>
                <p className="text-[11px] text-onyx-muted">
                  Ideal para mundos locais, testes de mods e servidores LAN.
                </p>
              </div>
              <div className="flex items-center gap-2">
                <input
                  type="text"
                  value={offlineName}
                  onChange={(e) => setOfflineName(e.target.value)}
                  placeholder="Nome do jogador"
                  className="font-mono-tech flex-1 rounded-lg border border-onyx-border bg-onyx-canvas px-3 py-1.5 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
                />
                <button
                  type="submit"
                  disabled={authBusy || !offlineName.trim()}
                  className="anim-btn cursor-pointer rounded-lg border border-onyx-border-strong bg-onyx-raised px-3 py-1.5 text-xs font-semibold text-onyx-ink hover:border-onyx-accent/50 disabled:opacity-50"
                >
                  Adicionar
                </button>
              </div>
            </form>
          </div>

          {/* Accounts List */}
          <div className="space-y-2.5">
            {accounts.length === 0 ? (
              <div className="rounded-xl border border-onyx-border bg-onyx-surface p-8 text-center">
                <UserRound size={24} className="mx-auto text-onyx-muted" />
                <p className="mt-2 text-xs font-medium text-onyx-ink">
                  Nenhuma conta configurada
                </p>
                <p className="mt-1 text-[11px] text-onyx-muted">
                  Conecte uma conta Microsoft ou adicione um perfil offline acima.
                </p>
              </div>
            ) : (
              accounts.map((acc) => (
                <div
                  key={acc.id}
                  className={`onyx-facet flex flex-wrap items-center justify-between gap-3 rounded-xl border bg-onyx-surface px-4 py-3 ${
                    acc.active ? "border-onyx-accent/45" : "border-onyx-border"
                  }`}
                >
                  <div className="flex items-center gap-3">
                    <div className="font-mono-tech flex h-9 w-9 items-center justify-center rounded-lg border border-onyx-border bg-onyx-raised text-xs font-bold text-onyx-accent">
                      {acc.username.slice(0, 2).toUpperCase()}
                    </div>
                    <div>
                      <div className="flex items-center gap-2">
                        <span className="text-xs font-semibold text-onyx-ink">
                          {acc.username}
                        </span>
                        <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] uppercase text-onyx-secondary">
                          {acc.kind}
                        </span>
                        {acc.active ? (
                          <span className="inline-flex items-center gap-1 rounded bg-onyx-accent/15 px-1.5 py-0.5 text-[10px] font-semibold text-onyx-accent">
                            <CheckCircle2 size={10} />
                            Ativa
                          </span>
                        ) : null}
                      </div>
                      <div className="font-mono-tech text-[10px] text-onyx-muted">
                        Estado: {acc.state} · Skin: {acc.skinVariant}
                      </div>
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5">
                    {!acc.active ? (
                      <button
                        type="button"
                        onClick={() => handleSetActiveAccount(acc.id)}
                        className="anim-btn cursor-pointer rounded-lg border border-onyx-border-strong bg-onyx-raised px-2.5 py-1 text-xs font-medium text-onyx-ink hover:border-onyx-accent/50"
                      >
                        Usar
                      </button>
                    ) : null}
                    {acc.kind === "msa" ? (
                      <button
                        type="button"
                        onClick={() => handleRefreshAccount(acc.id)}
                        title="Atualizar token"
                        className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-canvas p-1.5 text-onyx-secondary hover:text-onyx-ink"
                      >
                        <RefreshCw size={13} />
                      </button>
                    ) : null}
                    <button
                      type="button"
                      onClick={() => handleRemoveAccount(acc.id)}
                      title="Remover conta"
                      className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-canvas p-1.5 text-onyx-secondary hover:text-status-danger"
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      ) : null}

      {tab === "updates" && draft ? (
        <div className="w-full space-y-5">
          {/* Status Card */}
          <div className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-3">
                <div className="onyx-facet flex h-10 w-10 items-center justify-center rounded-xl border border-onyx-border bg-onyx-canvas">
                  <OnyxCrystalLogo size={22} />
                </div>
                <div>
                  <div className="flex items-center gap-2">
                    <span className="text-sm font-semibold text-onyx-ink">
                      Onyx Launcher
                    </span>
                    <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[11px] text-onyx-ink">
                      v{updateCheck?.currentVersion ?? currentVersion}
                    </span>
                  </div>
                  <div className="text-[11px] text-onyx-muted">
                    Ultima verificacao:{" "}
                    {formatRelativeUtc(
                      updateCheck?.checkedAtUtc ?? draft.updates.lastCheckedAtUtc,
                    )}
                  </div>
                </div>
              </div>

              <button
                type="button"
                disabled={checkingUpdate || downloadingUpdate}
                onClick={() => onCheckUpdates(draft.updates.includePrerelease)}
                className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border-strong bg-onyx-raised px-3 text-xs font-medium text-onyx-ink hover:border-onyx-accent/50 disabled:opacity-50"
              >
                <RefreshCw size={13} className={checkingUpdate ? "spin-fast" : ""} />
                {checkingUpdate ? "Verificando..." : "Verificar agora"}
              </button>
            </div>

            {draft.updates.skippedVersion ? (
              <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-onyx-border bg-onyx-canvas px-3 py-2 text-xs">
                <span className="text-onyx-secondary">
                  Versao ignorada atualmente:{" "}
                  <span className="font-mono-tech text-onyx-ink">
                    v{draft.updates.skippedVersion}
                  </span>
                </span>
                <button
                  type="button"
                  onClick={() => onSkipUpdateVersion(null)}
                  className="cursor-pointer text-xs font-medium text-onyx-accent hover:underline"
                >
                  Restaurar aviso
                </button>
              </div>
            ) : null}

            {updateCheck?.updateAvailable && updateCheck.release ? (
              <div className="space-y-3 rounded-xl border border-onyx-accent/45 bg-onyx-canvas p-4">
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div>
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-xs font-semibold text-onyx-ink">
                        Nova versao disponivel: {updateCheck.release.name}
                      </span>
                      {updateCheck.release.isPrerelease ? (
                        <span className="font-mono-tech rounded border border-status-warn/40 bg-status-warn/14 px-1.5 py-0.5 text-[10px] text-status-warn">
                          PRE-RELEASE
                        </span>
                      ) : null}
                      {updateCheck.release.sha256 ? (
                        <span className="inline-flex items-center gap-1 rounded border border-onyx-accent/35 bg-onyx-accent/14 px-1.5 py-0.5 text-[10px] text-onyx-accent">
                          <ShieldCheck size={10} />
                          SHA-256
                        </span>
                      ) : null}
                    </div>
                    <div className="font-mono-tech mt-1 text-[11px] text-onyx-muted">
                      {updateCheck.release.assetName}
                      {updateCheck.release.assetSize
                        ? ` (${formatBytes(updateCheck.release.assetSize)})`
                        : ""}{" "}
                      · {formatRelativeUtc(updateCheck.release.publishedAtUtc)}
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={onOpenUpdateModal}
                      className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-2.5 py-1 text-xs text-onyx-secondary hover:text-onyx-ink"
                    >
                      Notas da versão
                    </button>
                    <a
                      href={updateCheck.release.htmlUrl}
                      target="_blank"
                      rel="noreferrer"
                      onClick={(e) => {
                        e.preventDefault();
                        api.openExternalUrl(updateCheck.release!.htmlUrl).catch(() => {});
                      }}
                      className="inline-flex items-center gap-1 text-xs text-onyx-secondary hover:text-onyx-accent"
                    >
                      GitHub
                      <ExternalLink size={12} />
                    </a>
                  </div>
                </div>

                {downloadingUpdate ? (
                  <div className="space-y-2">
                    <div className="flex items-center justify-between text-xs">
                      <span className="flex items-center gap-2 text-onyx-ink">
                        <Loader2 size={13} className="spin-fast text-onyx-accent" />
                        {updateProgress?.message ?? "Baixando instalador..."}
                      </span>
                      <button
                        type="button"
                        onClick={onCancelUpdateDownload}
                        className="cursor-pointer text-xs font-medium text-status-danger hover:underline"
                      >
                        Cancelar
                      </button>
                    </div>
                    <div className="h-1.5 overflow-hidden rounded-full bg-onyx-surface">
                      <div
                        className="h-full bg-onyx-accent transition-transform duration-200"
                        style={{
                          width: "100%",
                          transform: `translateX(${
                            (updateProgress &&
                            updateProgress.total &&
                            updateProgress.current !== null
                              ? Math.min(
                                  100,
                                  Math.round((updateProgress.current / updateProgress.total) * 100),
                                )
                              : 10) - 100
                          }%)`,
                        }}
                      />
                    </div>
                  </div>
                ) : (
                  <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                    <div className="flex items-center gap-2">
                      {downloadedUpdate &&
                      downloadedUpdate.version === updateCheck.release.version ? (
                        <button
                          type="button"
                          disabled={installingUpdate || runningCount > 0}
                          onClick={onInstallUpdate}
                          className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 py-1.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
                        >
                          {installingUpdate ? (
                            <Loader2 size={13} className="spin-fast" />
                          ) : (
                            <RotateCw size={13} />
                          )}
                          {(downloadedUpdate.updateMode ?? updateCheck.release.updateMode) ===
                          "inPlace"
                            ? "Reiniciar e Atualizar"
                            : "Instalar e Reiniciar"}
                        </button>
                      ) : (
                        <button
                          type="button"
                          onClick={onDownloadUpdate}
                          className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 py-1.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover"
                        >
                          <Download size={13} />
                          Baixar Atualização
                        </button>
                      )}
                      {!downloadedUpdate ? (
                        <button
                          type="button"
                          onClick={() => onSkipUpdateVersion(updateCheck.release!.version)}
                          className="anim-btn inline-flex cursor-pointer items-center gap-1 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 py-1.5 text-xs text-onyx-secondary hover:text-onyx-ink"
                        >
                          <SkipForward size={12} />
                          Pular versão
                        </button>
                      ) : null}
                    </div>
                    {runningCount > 0 ? (
                      <span className="inline-flex items-center gap-1.5 text-[11px] text-status-warn">
                        <AlertTriangle size={12} />
                        Encerre o Minecraft para instalar
                      </span>
                    ) : null}
                  </div>
                )}
              </div>
            ) : (
              <div className="flex items-center gap-2.5 rounded-xl border border-onyx-border bg-onyx-canvas px-3.5 py-3 text-xs text-onyx-secondary">
                <CheckCircle2 size={15} className="shrink-0 text-onyx-accent" />
                <span>
                  {updateCheck
                    ? "Onyx Launcher está na versão mais recente disponível."
                    : "Clique em Verificar agora para consultar o GitHub Releases."}
                </span>
              </div>
            )}
          </div>

          {/* Update Preferences Form */}
          <form onSubmit={handleSaveSettings} className="space-y-4">
            <div className="onyx-facet space-y-3.5 rounded-xl border border-onyx-border bg-onyx-surface p-4">
              <div className="text-xs font-semibold text-onyx-ink">
                Preferências de Atualização
              </div>
              <div className="space-y-2.5 text-xs text-onyx-secondary">
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    checked={draft.updates.autoCheck}
                    onChange={(e) =>
                      setDraft({
                        ...draft,
                        updates: { ...draft.updates, autoCheck: e.target.checked },
                      })
                    }
                  />
                  Verificar atualizações automaticamente ao abrir o launcher
                </label>
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    checked={draft.updates.includePrerelease}
                    onChange={(e) =>
                      setDraft({
                        ...draft,
                        updates: { ...draft.updates, includePrerelease: e.target.checked },
                      })
                    }
                  />
                  Incluir versoes pre-release (beta / release candidate)
                </label>
              </div>
              <label className="block max-w-xs space-y-1 pt-1">
                <span className="text-[11px] text-onyx-muted">
                  Intervalo mínimo entre verificacoes automáticas
                </span>
                <select
                  value={draft.updates.checkIntervalHours}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      updates: {
                        ...draft.updates,
                        checkIntervalHours: Number(e.target.value),
                      },
                    })
                  }
                  className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink"
                >
                  <option value={6} className="bg-onyx-dock">A cada 6 horas</option>
                  <option value={12} className="bg-onyx-dock">A cada 12 horas</option>
                  <option value={24} className="bg-onyx-dock">A cada 24 horas</option>
                  <option value={72} className="bg-onyx-dock">A cada 3 dias</option>
                  <option value={168} className="bg-onyx-dock">Semanalmente</option>
                </select>
              </label>
            </div>

            <button
              type="submit"
              disabled={saving}
              className="anim-btn inline-flex cursor-pointer items-center gap-2 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
            >
              {saving ? <Loader2 size={14} className="spin-fast" /> : <Save size={14} />}
              Salvar Preferências de Atualização
            </button>
          </form>
        </div>
      ) : null}

      {tab === "storage" ? (
        <div className="w-full space-y-5">
          {/* Storage Locations Card */}
          <div className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="min-w-0 flex-1">
                <div className="text-xs font-semibold text-onyx-ink">
                  Locais de Armazenamento
                </div>
                <div className="mt-0.5 text-[11px] leading-relaxed text-onyx-muted">
                  Escolha onde instâncias, mods, bibliotecas, assets, runtimes Java e backups são
                  salvos. Configurações, contas e banco de dados permanecem em{" "}
                  <span className="font-mono-tech text-onyx-secondary">
                    {resolvedPaths?.dataDir ?? storageReport?.dataDir ?? "..."}
                  </span>
                  .
                </div>
              </div>
              <button
                type="button"
                disabled={!hasConfiguredStorage || runningCount > 0 || updatingStoragePaths}
                onClick={handleRestoreStorageDefaults}
                className="anim-btn inline-flex h-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:cursor-not-allowed disabled:opacity-45"
              >
                <RotateCcw size={13} />
                <span>Restaurar padrão</span>
              </button>
            </div>

            {runningCount > 0 ? (
              <div className="flex items-center gap-2 rounded-lg border border-status-warn/35 bg-status-warn/10 px-3 py-2 text-xs text-status-warn">
                <AlertTriangle size={14} className="shrink-0" />
                <span>
                  Encerre as instâncias em execução para alterar os diretórios de armazenamento.
                </span>
              </div>
            ) : null}

            {/* Base directory row */}
            <div className="space-y-1.5 rounded-lg border border-onyx-border/80 bg-onyx-canvas/60 p-3">
              <div className="flex items-center justify-between gap-2">
                <label
                  htmlFor="storage-base-dir"
                  className="text-xs font-medium text-onyx-ink"
                >
                  Pasta base de dados
                </label>
                <span
                  className={`font-mono-tech rounded border px-1.5 py-0.5 text-[10px] ${
                    cleanOptionalPath(storageDraft.baseDir)
                      ? "border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent"
                      : "border-onyx-border bg-onyx-surface text-onyx-muted"
                  }`}
                >
                  {cleanOptionalPath(storageDraft.baseDir) ? "Personalizada" : "Padrão"}
                </span>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <input
                  id="storage-base-dir"
                  type="text"
                  value={storageDraft.baseDir ?? ""}
                  disabled={runningCount > 0 || updatingStoragePaths}
                  onChange={(e) =>
                    setStorageDraft((prev) => ({
                      ...prev,
                      baseDir: e.target.value || null,
                    }))
                  }
                  placeholder={
                    resolvedPaths?.dataDir ??
                    (isLinux ? "/mnt/games/OnyxLauncher" : "D:\\OnyxLauncher")
                  }
                  className="font-mono-tech min-w-[220px] flex-1 rounded-lg border border-onyx-border bg-onyx-canvas px-3 py-1.5 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none disabled:opacity-50"
                />
                <button
                  type="button"
                  disabled={runningCount > 0 || updatingStoragePaths}
                  onClick={() =>
                    handlePickStorageFolder("baseDir", "Escolher pasta base de armazenamento")
                  }
                  className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-ink hover:border-onyx-accent/50 hover:text-onyx-accent disabled:cursor-not-allowed disabled:opacity-45"
                >
                  <FolderOpen size={13} />
                  <span>Escolher pasta</span>
                </button>
                {cleanOptionalPath(storageDraft.baseDir) ? (
                  <button
                    type="button"
                    disabled={runningCount > 0 || updatingStoragePaths}
                    onClick={() => setStorageDraft((prev) => ({ ...prev, baseDir: null }))}
                    title="Limpar pasta base"
                    aria-label="Limpar pasta base"
                    className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:cursor-not-allowed disabled:opacity-45"
                  >
                    <RotateCcw size={13} />
                  </button>
                ) : null}
              </div>
              <div className="text-[11px] text-onyx-muted">
                Quando definida, todas as categorias sem override individual passam a usar
                subpastas dentro deste diretório.
              </div>
            </div>

            {/* Collapsible per-category overrides */}
            <div className="rounded-lg border border-onyx-border/80 bg-onyx-canvas/40">
              <button
                type="button"
                onClick={() => setShowCategoryOverrides((v) => !v)}
                className="flex w-full cursor-pointer items-center justify-between gap-2 px-3 py-2.5 text-left text-xs font-medium text-onyx-secondary hover:text-onyx-ink"
              >
                <span className="flex items-center gap-1.5">
                  {showCategoryOverrides ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                  <span>Personalizar por categoria (avançado)</span>
                </span>
                <span className="font-mono-tech text-[11px] text-onyx-muted">
                  {customOverridesCount > 0
                    ? `${customOverridesCount} personalizada(s)`
                    : "5 categorias"}
                </span>
              </button>

              {showCategoryOverrides ? (
                <div className="space-y-2.5 border-t border-onyx-border/70 p-3">
                  {STORAGE_OVERRIDE_CATEGORIES.map((cat) => {
                    const resolved = resolveDraftEntry(cat.field, cat.subdir);
                    const explicitVal = storageDraft[cat.field] ?? "";
                    const hasExplicit = Boolean(cleanOptionalPath(explicitVal));
                    const inheritedPath = cleanOptionalPath(storageDraft.baseDir)
                      ? joinOsPath(storageDraft.baseDir!, cat.subdir, isLinux)
                      : joinOsPath(
                          resolvedPaths?.dataDir ?? storageReport?.dataDir ?? "",
                          cat.subdir,
                          isLinux,
                        );
                    return (
                      <div
                        key={cat.kind}
                        className="space-y-1.5 rounded-lg border border-onyx-border/70 bg-onyx-surface/70 p-2.5"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <label
                            htmlFor={`storage-cat-${cat.kind}`}
                            className="text-xs font-medium text-onyx-ink"
                          >
                            {cat.label}
                          </label>
                          <span
                            className={`font-mono-tech rounded border px-1.5 py-0.5 text-[10px] ${
                              resolved.source === "custom"
                                ? "border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent"
                                : resolved.source === "baseDir"
                                  ? "border-onyx-border-strong bg-onyx-raised text-onyx-secondary"
                                  : "border-onyx-border bg-onyx-canvas text-onyx-muted"
                            }`}
                          >
                            {storageSourceLabel(resolved.source)}
                          </span>
                        </div>
                        <div className="flex flex-wrap items-center gap-2">
                          <input
                            id={`storage-cat-${cat.kind}`}
                            type="text"
                            value={explicitVal}
                            disabled={runningCount > 0 || updatingStoragePaths}
                            onChange={(e) =>
                              setStorageDraft((prev) => ({
                                ...prev,
                                [cat.field]: e.target.value || null,
                              }))
                            }
                            placeholder={inheritedPath}
                            className="font-mono-tech min-w-[200px] flex-1 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none disabled:opacity-50"
                          />
                          <button
                            type="button"
                            disabled={runningCount > 0 || updatingStoragePaths}
                            onClick={() =>
                              handlePickStorageFolder(
                                cat.field,
                                `Escolher pasta para ${cat.label}`,
                                resolved.path,
                              )
                            }
                            className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs font-medium text-onyx-secondary hover:border-onyx-accent/50 hover:text-onyx-accent disabled:cursor-not-allowed disabled:opacity-45"
                          >
                            <FolderOpen size={13} />
                            <span>Escolher</span>
                          </button>
                          {hasExplicit ? (
                            <button
                              type="button"
                              disabled={runningCount > 0 || updatingStoragePaths}
                              onClick={() =>
                                setStorageDraft((prev) => ({ ...prev, [cat.field]: null }))
                              }
                              title={`Restaurar padrão de ${cat.label}`}
                              aria-label={`Restaurar padrão de ${cat.label}`}
                              className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:cursor-not-allowed disabled:opacity-45"
                            >
                              <RotateCcw size={13} />
                            </button>
                          ) : null}
                        </div>
                      </div>
                    );
                  })}
                </div>
              ) : null}
            </div>

            {/* Footer actions */}
            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
              <div className="text-[11px] text-onyx-muted">
                {storageChanges.length > 0 ? (
                  <span className="text-onyx-accent">
                    {storageChanges.length}{" "}
                    {storageChanges.length === 1
                      ? "diretório será alterado"
                      : "diretórios serão alterados"}
                  </span>
                ) : isStorageDraftDirty ? (
                  <span>Caminhos configurados atualizados (sem mudança efetiva de pasta).</span>
                ) : (
                  <span>Nenhuma alteração pendente.</span>
                )}
              </div>
              <div className="flex items-center gap-2">
                {isStorageDraftDirty ? (
                  <button
                    type="button"
                    disabled={updatingStoragePaths}
                    onClick={handleDiscardStorageDraft}
                    className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
                  >
                    Descartar
                  </button>
                ) : null}
                <button
                  type="button"
                  disabled={
                    (!isStorageDraftDirty && storageChanges.length === 0) ||
                    runningCount > 0 ||
                    updatingStoragePaths
                  }
                  onClick={handleOpenStorageConfirm}
                  className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:cursor-not-allowed disabled:opacity-45"
                >
                  <Save size={13} />
                  <span>Aplicar caminhos</span>
                </button>
              </div>
            </div>
          </div>

          <StoragePathsConfirmModal
            open={storageModalOpen}
            changes={storageChanges}
            moveExisting={moveExistingFiles}
            onChangeMoveExisting={setMoveExistingFiles}
            applying={updatingStoragePaths}
            progress={storageMigrateProgress}
            error={storageModalError}
            onDismissError={() => setStorageModalError(null)}
            onCancel={() => setStorageModalOpen(false)}
            onAbortMigration={handleAbortStorageMigration}
            onConfirm={handleConfirmStoragePaths}
          />

          <div className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <div className="text-xs font-semibold text-onyx-ink">
                  Uso de Disco do Onyx Launcher
                </div>
                <div className="font-mono-tech mt-0.5 text-[11px] text-onyx-muted">
                  {storageReport ? storageReport.dataDir : "Calculando uso de disco..."}
                </div>
              </div>
              <div className="flex items-center gap-3">
                {storageReport ? (
                  <span className="font-mono-tech text-sm font-semibold text-onyx-accent">
                    {formatBytes(storageReport.totalSizeBytes)}
                  </span>
                ) : null}
                <button
                  type="button"
                  onClick={refreshStorageUsage}
                  disabled={loadingStorage}
                  className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 text-xs text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-50"
                >
                  <RefreshCw size={13} className={loadingStorage ? "spin-fast" : ""} />
                  <span>Atualizar</span>
                </button>
              </div>
            </div>

            {loadingStorage && !storageReport ? (
              <div className="flex items-center justify-center py-8 text-xs text-onyx-muted">
                <Loader2 size={15} className="spin-fast mr-2 text-onyx-accent" />
                Analisando pastas de dados...
              </div>
            ) : storageReport ? (
              <div className="space-y-2.5">
                {storageReport.categories.map((cat) => {
                  const totalBytes = storageReport.totalSizeBytes ?? 0;
                  const catBytes = cat.sizeBytes ?? 0;
                  const pct =
                    totalBytes > 0
                      ? Math.max(1, Math.round((catBytes / totalBytes) * 100))
                      : 0;
                  return (
                    <div
                      key={cat.kind}
                      className="rounded-lg border border-onyx-border/70 bg-onyx-canvas/60 px-3 py-2.5"
                    >
                      <div className="flex items-center justify-between gap-2 text-xs">
                        <div className="flex items-center gap-2">
                          <span className="font-medium text-onyx-ink">{cat.label}</span>
                          <span className="font-mono-tech text-[10px] text-onyx-muted">
                            {cat.filesCount} arquivo(s)
                          </span>
                        </div>
                        <span className="font-mono-tech text-xs font-medium text-onyx-ink">
                          {formatBytes(catBytes)}
                        </span>
                      </div>
                      <div className="mt-1.5 h-1.5 w-full overflow-hidden rounded-full bg-onyx-border/60">
                        <div
                          className="h-full rounded-full bg-onyx-accent/75 transition-all"
                          style={{ width: `${catBytes > 0 ? pct : 0}%` }}
                        />
                      </div>
                    </div>
                  );
                })}
              </div>
            ) : null}
          </div>

          {/* Safe Cleanup Actions */}
          {storageReport ? (
            <div className="onyx-facet space-y-3 rounded-xl border border-onyx-border bg-onyx-surface p-4">
              <div>
                <div className="text-xs font-semibold text-onyx-ink">Limpeza Segura de Cache</div>
                <div className="mt-0.5 text-[11px] text-onyx-muted">
                  Remove apenas arquivos temporários, instaladores antigos ou runtimes sem uso.
                  Suas instâncias, mundos e skins salvas não são alterados.
                </div>
              </div>

              {(() => {
                const updatesCat = storageReport.categories.find((c) => c.kind === "updates");
                const skinsCat = storageReport.categories.find((c) => c.kind === "skins");
                const unusedJavaBytes = storageReport.unusedJavaRuntimes.reduce(
                  (acc, r) => acc + (r.sizeBytes ?? 0),
                  0,
                );
                const actions: {
                  target: StorageCleanupTarget;
                  title: string;
                  desc: string;
                  badge: string;
                  disabled: boolean;
                }[] = [
                  {
                    target: "updates",
                    title: "Instaladores antigos de atualização",
                    desc: "Apaga binários e instaladores baixados em updates/.",
                    badge: formatBytes(updatesCat?.cleanableBytes ?? 0),
                    disabled: (updatesCat?.cleanableBytes ?? 0) === 0,
                  },
                  {
                    target: "httpCache",
                    title: "Entradas expiradas do cache HTTP (SQLite)",
                    desc: `${storageReport.httpCacheExpiredEntries} expirada(s) de ${storageReport.httpCacheTotalEntries} total. Executa VACUUM no banco.`,
                    badge: `${storageReport.httpCacheExpiredEntries} exp.`,
                    disabled: storageReport.httpCacheExpiredEntries === 0,
                  },
                  {
                    target: "skinOnlineCache",
                    title: "Cache de skins online",
                    desc: "Limpa previews temporários em skins/online-cache/ mantendo sua biblioteca local.",
                    badge: formatBytes(skinsCat?.cleanableBytes ?? 0),
                    disabled: (skinsCat?.cleanableBytes ?? 0) === 0,
                  },
                  {
                    target: "unusedJava",
                    title: "Runtimes Java gerenciados não utilizados",
                    desc:
                      storageReport.unusedJavaRuntimes.length > 0
                        ? `Sem uso: ${storageReport.unusedJavaRuntimes
                            .map((r) => `${r.folderName} (${formatBytes(r.sizeBytes)})`)
                            .join(", ")}`
                        : "Todos os runtimes gerenciados estão em uso por alguma instância ou configuração.",
                    badge: formatBytes(unusedJavaBytes),
                    disabled: storageReport.unusedJavaRuntimes.length === 0 || runningCount > 0,
                  },
                ];

                return (
                  <div className="space-y-2">
                    {actions.map((item) => {
                      const busy = cleaningTarget === item.target;
                      return (
                        <div
                          key={item.target}
                          className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-onyx-border bg-onyx-canvas/60 px-3.5 py-2.5"
                        >
                          <div className="min-w-0 flex-1">
                            <div className="text-xs font-medium text-onyx-ink">{item.title}</div>
                            <div className="mt-0.5 text-[11px] text-onyx-muted">{item.desc}</div>
                          </div>
                          <div className="flex items-center gap-2.5">
                            <span className="font-mono-tech text-[11px] text-onyx-secondary">
                              {item.badge}
                            </span>
                            <button
                              type="button"
                              disabled={item.disabled || cleaningTarget !== null}
                              onClick={() => handleStorageCleanup(item.target, item.title)}
                              className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-surface px-2.5 text-xs font-medium text-onyx-ink hover:border-onyx-accent/55 hover:text-onyx-accent disabled:cursor-not-allowed disabled:opacity-45"
                            >
                              {busy ? (
                                <Loader2 size={13} className="spin-fast" />
                              ) : (
                                <Trash2 size={13} />
                              )}
                              <span>Limpar</span>
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                );
              })()}
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
