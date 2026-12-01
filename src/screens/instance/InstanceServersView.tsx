import { useCallback, useEffect, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Edit3,
  Loader2,
  Play,
  Plus,
  RefreshCw,
  Server,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../../lib/api";
import type {
  InstanceSummary_Serialize,
  SavedServer_Serialize,
  ServerResourcePackPolicy,
} from "../../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../../lib/errors";
import { toImageDataUri } from "../../lib/format";
import { ErrorBanner } from "../../components/ErrorBanner";

interface InstanceServersViewProps {
  instance: InstanceSummary_Serialize;
  onQuickPlayServer: (ip: string) => void;
  onNotify: (
    title: string,
    msg?: string,
    options?: {
      onUndo?: () => void | Promise<void>;
      onCommit?: () => void | Promise<void>;
    },
  ) => void;
}

const POLICY_LABELS: Record<ServerResourcePackPolicy, string> = {
  prompt: "Perguntar",
  enabled: "Sempre ativar",
  disabled: "Desativar",
};

export function InstanceServersView({
  instance,
  onQuickPlayServer,
  onNotify,
}: InstanceServersViewProps) {
  const [servers, setServers] = useState<SavedServer_Serialize[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<ParsedCoreError | null>(null);
  const [busy, setBusy] = useState(false);

  // Add / Edit form state
  const [formOpen, setFormOpen] = useState(false);
  const [editingIndex, setEditingIndex] = useState<number | null>(null);
  const [name, setName] = useState("");
  const [ip, setIp] = useState("");
  const [policy, setPolicy] = useState<ServerResourcePackPolicy>("prompt");
  const [failedIcons, setFailedIcons] = useState<Set<string>>(() => new Set());

  const isRunning = instance.runState === "running" || instance.runState === "preparing";

  const loadServers = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await api.serverList(instance.id);
      setServers(list);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setLoading(false);
    }
  }, [instance.id]);

  useEffect(() => {
    loadServers();
  }, [loadServers]);

  function openAdd() {
    setEditingIndex(null);
    setName("");
    setIp("");
    setPolicy("prompt");
    setFormOpen(true);
  }

  function openEdit(srv: SavedServer_Serialize) {
    setEditingIndex(srv.index);
    setName(srv.name);
    setIp(srv.ip);
    setPolicy(srv.resourcePackPolicy);
    setFormOpen(true);
  }

  async function handleSave(e: React.FormEvent) {
    e.preventDefault();
    if (!name.trim() || !ip.trim()) return;
    setBusy(true);
    setError(null);
    try {
      const updated = await api.serverUpsert(instance.id, editingIndex, {
        name: name.trim(),
        ip: ip.trim(),
        resourcePackPolicy: policy,
      });
      setServers(updated);
      setFormOpen(false);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusy(false);
    }
  }

  async function handleDelete(srv: SavedServer_Serialize) {
    setError(null);
    setServers((prev) => prev.filter((s) => s.index !== srv.index));
    onNotify("Servidor removido", srv.name, {
      onUndo: () => {
        setServers((prev) =>
          prev.some((s) => s.index === srv.index && s.ip === srv.ip)
            ? prev
            : [...prev, srv].sort((a, b) => a.index - b.index),
        );
      },
      onCommit: async () => {
        try {
          const updated = await api.serverDelete(instance.id, srv.index);
          setServers(updated);
        } catch (err) {
          setError(normalizeCoreError(err));
          loadServers();
        }
      },
    });
  }

  async function handleReorder(fromIndex: number, toIndex: number) {
    if (toIndex < 0 || toIndex >= servers.length) return;
    setBusy(true);
    setError(null);
    try {
      const updated = await api.serverReorder(instance.id, fromIndex, toIndex);
      setServers(updated);
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="mx-auto flex w-full max-w-6xl flex-col gap-4 p-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-sm font-semibold text-onyx-ink">Servidores Salvos</h2>
          <p className="text-xs text-onyx-muted">
            Editado diretamente em <span className="font-mono-tech">servers.dat</span> (NBT).
          </p>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={loadServers}
            disabled={loading}
            className="anim-btn inline-flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink"
            title="Atualizar lista"
          >
            <RefreshCw size={14} className={loading ? "spin-fast" : ""} />
          </button>
          <button
            type="button"
            disabled={isRunning}
            onClick={openAdd}
            className="anim-btn inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:cursor-not-allowed disabled:opacity-45"
          >
            <Plus size={14} strokeWidth={2.2} />
            <span>Adicionar Servidor</span>
          </button>
        </div>
      </div>

      {isRunning ? (
        <div className="rounded-xl border border-status-warn/35 bg-status-warn/10 px-4 py-3 text-xs text-onyx-ink">
          A instancia esta em execucao. Feche o jogo antes de editar, reordenar ou excluir
          servidores em <span className="font-mono-tech">servers.dat</span>.
        </div>
      ) : null}

      {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

      {/* Inline Add / Edit Form */}
      {formOpen ? (
        <form
          onSubmit={handleSave}
          className="stagger-in onyx-facet rounded-xl border border-onyx-accent/40 bg-onyx-surface p-4"
        >
          <div className="mb-3 flex items-center justify-between">
            <span className="text-xs font-semibold text-onyx-ink">
              {editingIndex === null ? "Novo Servidor" : "Editar Servidor"}
            </span>
            <button
              type="button"
              onClick={() => setFormOpen(false)}
              className="cursor-pointer rounded p-1 text-onyx-muted hover:text-onyx-ink"
            >
              <X size={14} />
            </button>
          </div>

          <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
            <div className="space-y-1">
              <label className="text-[11px] font-medium text-onyx-secondary">Nome</label>
              <input
                type="text"
                required
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Ex: Hypixel"
                className="h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink focus:border-onyx-accent/60 focus:outline-none"
              />
            </div>

            <div className="space-y-1">
              <label className="text-[11px] font-medium text-onyx-secondary">Endereco / IP</label>
              <input
                type="text"
                required
                value={ip}
                onChange={(e) => setIp(e.target.value)}
                placeholder="mc.hypixel.net"
                className="font-mono-tech h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink focus:border-onyx-accent/60 focus:outline-none"
              />
            </div>

            <div className="space-y-1">
              <label className="text-[11px] font-medium text-onyx-secondary">Resource Packs</label>
              <select
                value={policy}
                onChange={(e) => setPolicy(e.target.value as ServerResourcePackPolicy)}
                className="h-9 w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 text-xs text-onyx-ink focus:border-onyx-accent/60 focus:outline-none"
              >
                <option value="prompt">Perguntar</option>
                <option value="enabled">Sempre ativar</option>
                <option value="disabled">Desativar</option>
              </select>
            </div>
          </div>

          <div className="mt-4 flex justify-end gap-2">
            <button
              type="button"
              onClick={() => setFormOpen(false)}
              className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border px-3 text-xs text-onyx-secondary hover:text-onyx-ink"
            >
              Cancelar
            </button>
            <button
              type="submit"
              disabled={busy}
              className="anim-btn h-8 cursor-pointer rounded-lg bg-onyx-accent px-4 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-45"
            >
              {busy ? "Salvando..." : "Salvar"}
            </button>
          </div>
        </form>
      ) : null}

      {loading ? (
        <div className="flex h-48 items-center justify-center text-xs text-onyx-muted">
          <Loader2 size={16} className="spin-fast mr-2 text-onyx-accent" />
          Lendo servers.dat...
        </div>
      ) : servers.length === 0 ? (
        <div className="flex flex-col items-center justify-center gap-3 rounded-2xl border border-dashed border-onyx-border bg-onyx-surface/50 py-14 text-center">
          <div className="flex h-12 w-12 items-center justify-center rounded-2xl border border-onyx-border bg-onyx-surface text-onyx-accent">
            <Server size={22} />
          </div>
          <div className="space-y-1">
            <p className="text-sm font-semibold text-onyx-ink">Nenhum servidor salvo</p>
            <p className="text-xs text-onyx-muted">
              Adicione seus servidores favoritos para conectar em 1 clique via QuickPlay.
            </p>
          </div>
        </div>
      ) : (
        <div className="space-y-2.5">
          {servers.map((srv, idx) => (
            <div
              key={`${srv.index}_${srv.ip}`}
              style={{ animationDelay: `${Math.min(idx, 10) * 18}ms` }}
              className="stagger-in onyx-facet flex flex-wrap items-center justify-between gap-4 rounded-xl border border-onyx-border bg-onyx-surface p-3.5"
            >
              <div className="flex min-w-0 items-center gap-3.5">
                {(() => {
                  const key = `${srv.index}_${srv.ip}`;
                  const iconSrc = !failedIcons.has(key) ? toImageDataUri(srv.iconBase64) : null;
                  return iconSrc ? (
                    <img
                      src={iconSrc}
                      alt={srv.name}
                      onError={() => setFailedIcons((prev) => new Set(prev).add(key))}
                      className="h-11 w-11 shrink-0 rounded-lg border border-onyx-border object-cover"
                    />
                  ) : (
                    <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-accent">
                      <Server size={18} />
                    </div>
                  );
                })()}

                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-[13px] font-semibold text-onyx-ink">
                      {srv.name}
                    </span>
                    <span className="font-mono-tech rounded border border-onyx-border bg-onyx-canvas px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                      Packs: {POLICY_LABELS[srv.resourcePackPolicy]}
                    </span>
                  </div>
                  <div className="font-mono-tech mt-0.5 truncate text-xs text-onyx-muted">
                    {srv.ip}
                  </div>
                </div>
              </div>

              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  disabled={isRunning}
                  onClick={() => onQuickPlayServer(srv.ip)}
                  className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:cursor-not-allowed disabled:opacity-40"
                >
                  <Play size={12} fill="currentColor" strokeWidth={0} />
                  <span>Conectar</span>
                </button>

                <button
                  type="button"
                  disabled={busy || isRunning || idx === 0}
                  onClick={() => handleReorder(srv.index, srv.index - 1)}
                  title="Mover para cima"
                  className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink disabled:opacity-35"
                >
                  <ArrowUp size={13} />
                </button>
                <button
                  type="button"
                  disabled={busy || isRunning || idx === servers.length - 1}
                  onClick={() => handleReorder(srv.index, srv.index + 1)}
                  title="Mover para baixo"
                  className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:text-onyx-ink disabled:opacity-35"
                >
                  <ArrowDown size={13} />
                </button>

                <button
                  type="button"
                  disabled={busy || isRunning}
                  onClick={() => openEdit(srv)}
                  title="Editar servidor"
                  className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-40"
                >
                  <Edit3 size={13} />
                </button>

                <button
                  type="button"
                  disabled={busy || isRunning}
                  onClick={() => handleDelete(srv)}
                  title="Excluir servidor"
                  className="anim-btn inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-onyx-border bg-onyx-canvas text-onyx-secondary hover:border-status-danger/50 hover:text-status-danger disabled:opacity-40"
                >
                  <Trash2 size={13} />
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
