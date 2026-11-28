import { useEffect, useState } from "react";
import {
  CheckCircle2,
  Copy,
  Globe,
  KeyRound,
  Loader2,
  MemoryStick,
  RefreshCw,
  Save,
  ShieldCheck,
  Terminal,
  Trash2,
  UserPlus,
  UserRound,
} from "lucide-react";
import { api } from "../lib/api";
import type {
  Account_Serialize,
  DeviceCodeChallenge,
  GlobalSettings_Serialize,
  ProxyKind,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { createTaskId } from "../lib/format";
import { ErrorBanner } from "../components/ErrorBanner";

export type SettingsTab = "general" | "network" | "accounts";

interface SettingsScreenProps {
  initialTab?: SettingsTab;
  settings: GlobalSettings_Serialize | null;
  accounts: Account_Serialize[];
  onSettingsSaved: (updated: GlobalSettings_Serialize) => void;
  onAccountsChanged: () => void;
  onNotify: (title: string, message?: string) => void;
}

export function SettingsScreen({
  initialTab = "general",
  settings,
  accounts,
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

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab]);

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
      const payload: GlobalSettings_Serialize = {
        ...draft,
        java: {
          ...draft.java,
          extraJvmArgs: jvmArgsText.trim() ? jvmArgsText.trim().split(/\s+/) : [],
        },
      };
      const updated = await api.settingsUpdate(payload);
      onSettingsSaved(updated);
      onNotify("Configuracoes salvas", "Preferencias gravadas atomicamente no disco.");
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleAddOffline(e: React.FormEvent) {
    e.preventDefault();
    if (!offlineName.trim()) return;
    setError(null);
    setAuthBusy(true);
    try {
      const created = await api.authAddOfflineAccount(offlineName.trim());
      setOfflineName("");
      onAccountsChanged();
      onNotify("Conta offline adicionada", created.username);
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
      const acc = await api.authLoginMsaLoopback(createTaskId("msa_loop"));
      onAccountsChanged();
      onNotify("Conta Microsoft conectada", acc.username);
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
      const acc = await api.authLoginMsaDeviceCode(createTaskId("msa_dev"), (ch) => {
        setDeviceCode(ch);
      });
      setDeviceCode(null);
      onAccountsChanged();
      onNotify("Conta Microsoft conectada", acc.username);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setAuthBusy(false);
    }
  }

  async function handleSetActiveAccount(id: string) {
    setError(null);
    try {
      const acc = await api.authSetActiveAccount(id);
      onAccountsChanged();
      onNotify("Conta ativa alterada", acc.username);
    } catch (err) {
      setError(normalizeCoreError(err));
    }
  }

  async function handleRefreshAccount(id: string) {
    setError(null);
    try {
      const acc = await api.authRefreshAccount(id);
      onAccountsChanged();
      onNotify("Sessao atualizada", acc.username);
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
            { id: "general", label: "Memoria, Java & Console", icon: MemoryStick },
            { id: "network", label: "Rede & Proxy", icon: Globe },
            { id: "accounts", label: `Contas (${accounts.length})`, icon: UserRound },
          ] as { id: SettingsTab; label: string; icon: typeof MemoryStick }[]
        ).map((t) => {
          const Icon = t.icon;
          const active = tab === t.id;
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
              {t.label}
            </button>
          );
        })}
      </div>

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {tab === "general" && draft ? (
        <form onSubmit={handleSaveSettings} className="max-w-3xl space-y-4">
          {/* Memory & Window */}
          <div className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="flex items-center gap-2 text-xs font-semibold text-onyx-ink">
              <MemoryStick size={15} className="text-onyx-accent" />
              Memoria JVM e Janela Padrao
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
                Avisar quando memoria livre estiver baixa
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
            <div className="text-xs font-semibold text-onyx-ink">Java Padrao</div>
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
                Auto-switch de major Java por versao do Minecraft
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
                <span>Buffer maximo:</span>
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

          <button
            type="submit"
            disabled={saving}
            className="anim-btn inline-flex cursor-pointer items-center gap-2 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
          >
            {saving ? <Loader2 size={14} className="spin-fast" /> : <Save size={14} />}
            Salvar Configuracoes
          </button>
        </form>
      ) : null}

      {tab === "network" && draft ? (
        <form onSubmit={handleSaveSettings} className="max-w-3xl space-y-4">
          <div className="onyx-facet space-y-4 rounded-xl border border-onyx-border bg-onyx-surface p-4">
            <div className="text-xs font-semibold text-onyx-ink">Downloads Paralelos e Retries</div>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <label className="space-y-1">
                <span className="text-[11px] text-onyx-muted">Downloads simultaneos</span>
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
              Repassar configuracao de proxy para a JVM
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
                        navigator.clipboard.writeText(deviceCode.userCode);
                        onNotify("Codigo copiado", deviceCode.userCode);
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
    </div>
  );
}
