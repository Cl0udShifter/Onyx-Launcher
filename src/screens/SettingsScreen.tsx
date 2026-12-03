import { useEffect, useState } from "react";
import {
  AlertTriangle,
  ArrowUpCircle,
  CheckCircle2,
  Copy,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  Globe,
  HardDrive,
  KeyRound,
  Loader2,
  Lock,
  MemoryStick,
  Palette,
  RefreshCw,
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
  StorageCleanupTarget,
  StorageUsageReport,
  TaskProgressEvent_Serialize,
  UpdateCheckResult_Serialize,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { createTaskId, formatBytes, formatRelativeUtc } from "../lib/format";
import { applyAppTheme, CRYSTAL_THEMES } from "../lib/themes";
import { ErrorBanner } from "../components/ErrorBanner";
import { OnyxCrystalLogo } from "../components/BrandIcons";

export type SettingsTab = "general" | "network" | "accounts" | "storage" | "updates";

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
  const [proxyPassword, setProxyPassword] = useState("");
  const [showProxyPassword, setShowProxyPassword] = useState(false);
  const [clearingProxyPassword, setClearingProxyPassword] = useState(false);

  async function refreshStorageUsage() {
    setLoadingStorage(true);
    setError(null);
    try {
      const report = await api.storageGetUsage();
      setStorageReport(report);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoadingStorage(false);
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
      onNotify("Senha do proxy removida", "Credencial cifrada limpa do armazenamento DPAPI.");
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
        <form onSubmit={handleSaveSettings} className="max-w-3xl space-y-4">
          {/* Crystal Themes */}
          <div className="onyx-facet space-y-3 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-xs font-semibold text-onyx-ink">
                <Palette size={15} className="text-onyx-accent" />
                Tema do Aplicativo (Cristais)
              </div>
              <span className="text-[11px] text-onyx-muted">
                Aplica imediatamente em toda a interface e no logo interno
              </span>
            </div>
            <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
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
                    <div className="min-w-0">
                      <div className="truncate text-xs font-semibold text-onyx-ink">
                        {theme.name}
                      </div>
                      <div className="truncate text-[10px] text-onyx-muted">
                        {theme.subtitle}
                      </div>
                    </div>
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
        <form onSubmit={handleSaveSettings} className="max-w-3xl space-y-4">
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
                  <span className="text-[11px] text-onyx-muted">Senha (DPAPI)</span>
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
        <div className="max-w-3xl space-y-5">
          {/* Add Accounts */}
          <div className="grid grid-cols-1 gap-3.5 md:grid-cols-2">
            <div className="onyx-facet space-y-3 rounded-xl border border-onyx-border bg-onyx-surface p-4">
              <div className="flex items-center gap-2 text-xs font-semibold text-onyx-ink">
                <ShieldCheck size={15} className="text-onyx-accent" />
                Conta Microsoft (MSA + Windows DPAPI)
              </div>
              <p className="text-[11px] text-onyx-muted">
                Tokens cifrados localmente com DPAPI. Nenhum token e gravado em texto claro.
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
        <div className="max-w-3xl space-y-5">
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
        <div className="max-w-3xl space-y-5">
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
