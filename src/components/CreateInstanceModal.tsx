import { useEffect, useRef, useState } from "react";
import { Loader2, Plus, X } from "lucide-react";
import { api } from "../lib/api";
import type {
  InstanceGroup,
  InstanceManifest_Serialize,
  LoaderKind,
  LoaderVersionSummary,
  MinecraftVersionSummary,
} from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { getLoaderMeta } from "../lib/format";
import {
  INSTANCE_ICON_KEYS,
  InstanceCrestIcon,
  type InstanceIconKey,
} from "./BrandIcons";
import { ErrorBanner } from "./ErrorBanner";

interface CreateInstanceModalProps {
  open: boolean;
  groups: InstanceGroup[];
  onClose: () => void;
  onCreated: (manifest: InstanceManifest_Serialize) => void;
}

const LOADERS: LoaderKind[] = ["vanilla", "fabric", "neoForge", "forge", "quilt"];

export function CreateInstanceModal({
  open,
  groups,
  onClose,
  onCreated,
}: CreateInstanceModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [name, setName] = useState("");
  const [iconKey, setIconKey] = useState<InstanceIconKey>("crystal");
  const [groupId, setGroupId] = useState<string>("");
  const [includeSnapshots, setIncludeSnapshots] = useState(false);
  const [mcVersions, setMcVersions] = useState<MinecraftVersionSummary[]>([]);
  const [mcVersion, setMcVersion] = useState("1.21.4");
  const [loader, setLoader] = useState<LoaderKind>("fabric");
  const [loaderVersions, setLoaderVersions] = useState<LoaderVersionSummary[]>([]);
  const [loaderVersion, setLoaderVersion] = useState<string>("");
  const [notes, setNotes] = useState("");
  const [loadingVersions, setLoadingVersions] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<ParsedCoreError | null>(null);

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

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    setSubmitting(true);
    try {
      const created = await api.instanceCreate({
        name: name.trim(),
        minecraftVersion: mcVersion,
        loader,
        loaderVersion: loader === "vanilla" ? null : loaderVersion || null,
        iconKey,
        groupId: groupId || null,
        notes: notes.trim() || null,
      });
      setName("");
      setNotes("");
      onCreated(created);
      onClose();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setSubmitting(false);
    }
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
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

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="create-instance-title"
      onClose={onClose}
      onClick={handleBackdropClick}
      className="m-0 mx-auto my-auto w-[min(560px,94vw)] overflow-visible"
    >
      <form
        onSubmit={handleSubmit}
        className="modal-pop onyx-facet overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl"
      >
        <div className="flex items-center justify-between border-b border-onyx-border px-5 py-4">
          <div className="flex items-center gap-2.5">
            <span className="flex h-8 w-8 items-center justify-center rounded-lg border border-onyx-accent/40 bg-onyx-accent/14 text-onyx-accent">
              <Plus size={16} />
            </span>
            <div>
              <h1 id="create-instance-title" className="text-sm font-semibold text-onyx-ink">
                Nova Instancia
              </h1>
              <p className="text-xs text-onyx-muted">
                Minecraft 1.6+ com diretorio e nativos isolados
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Fechar"
            className="anim-btn cursor-pointer rounded-lg p-1.5 text-onyx-secondary hover:bg-onyx-hover hover:text-onyx-ink"
          >
            <X size={16} />
          </button>
        </div>

        <div className="max-h-[72vh] space-y-4 overflow-y-auto p-5">
          {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <label className="block space-y-1.5 sm:col-span-2">
              <span className="text-xs font-medium text-onyx-secondary">Nome da instancia</span>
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

            <div className="space-y-1.5 sm:col-span-2">
              <span className="text-xs font-medium text-onyx-secondary">Emblema</span>
              <div className="flex flex-wrap gap-2">
                {INSTANCE_ICON_KEYS.map((key) => {
                  const selected = iconKey === key;
                  return (
                    <button
                      key={key}
                      type="button"
                      onClick={() => setIconKey(key)}
                      aria-label={`Emblema ${key}`}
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

            <div className="space-y-1.5 sm:col-span-2">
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
                        className="mb-1 block h-1 w-4 mx-auto rounded-full"
                        style={{ backgroundColor: meta.color }}
                      />
                      {meta.label}
                    </button>
                  );
                })}
              </div>
            </div>

            <label className="block space-y-1.5">
              <div className="flex items-center justify-between">
                <span className="text-xs font-medium text-onyx-secondary">Versao Minecraft</span>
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
              <span className="text-xs font-medium text-onyx-secondary">Versao do Loader</span>
              <select
                value={loaderVersion}
                onChange={(e) => setLoaderVersion(e.target.value)}
                disabled={loader === "vanilla" || loaderVersions.length === 0}
                className="font-mono-tech w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-xs text-onyx-ink disabled:opacity-50 focus:border-onyx-accent focus:outline-none"
              >
                {loader === "vanilla" ? (
                  <option value="">Nao aplicavel (Vanilla)</option>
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

            <label className="block space-y-1.5 sm:col-span-2">
              <span className="text-xs font-medium text-onyx-secondary">Grupo (opcional)</span>
              <select
                value={groupId}
                onChange={(e) => setGroupId(e.target.value)}
                className="w-full rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-xs text-onyx-ink focus:border-onyx-accent focus:outline-none"
              >
                <option value="" className="bg-onyx-dock">
                  Sem grupo
                </option>
                {groups.map((g) => (
                  <option key={g.id} value={g.id} className="bg-onyx-dock">
                    {g.name}
                  </option>
                ))}
              </select>
            </label>

            <label className="block space-y-1.5 sm:col-span-2">
              <span className="text-xs font-medium text-onyx-secondary">Notas</span>
              <textarea
                rows={2}
                value={notes}
                onChange={(e) => setNotes(e.target.value)}
                placeholder="Servidor, shaderpack, configuracoes importantes..."
                className="w-full resize-y rounded-lg border border-onyx-border bg-onyx-surface px-3 py-2 text-xs text-onyx-ink placeholder:text-onyx-muted focus:border-onyx-accent focus:outline-none"
              />
            </label>
          </div>
        </div>

        <div className="flex items-center justify-end gap-2 border-t border-onyx-border bg-onyx-canvas/70 px-5 py-3.5">
          <button
            type="button"
            onClick={onClose}
            className="anim-btn cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3.5 py-2 text-xs font-medium text-onyx-secondary hover:text-onyx-ink"
          >
            Cancelar
          </button>
          <button
            type="submit"
            disabled={submitting || !name.trim()}
            className="anim-btn inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-4 py-2 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:opacity-50"
          >
            {submitting ? <Loader2 size={13} className="spin-fast" /> : <Plus size={14} />}
            Criar Instancia
          </button>
        </div>
      </form>
    </dialog>
  );
}
