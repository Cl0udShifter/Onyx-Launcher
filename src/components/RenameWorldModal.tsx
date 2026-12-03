import { useEffect, useState } from "react";
import { Folder, Loader2, Pencil, X } from "lucide-react";
import { api } from "../lib/api";
import type { WorldSummary_Serialize } from "../lib/bindings";
import { normalizeCoreError, type ParsedCoreError } from "../lib/errors";
import { ErrorBanner } from "./ErrorBanner";

interface RenameWorldModalProps {
  open: boolean;
  instanceId: string;
  world: WorldSummary_Serialize | null;
  isRunning: boolean;
  onClose: () => void;
  onRenamed: (updated: WorldSummary_Serialize) => void;
}

export function RenameWorldModal({
  open,
  instanceId,
  world,
  isRunning,
  onClose,
  onRenamed,
}: RenameWorldModalProps) {
  const [newName, setNewName] = useState("");
  const [renameFolder, setRenameFolder] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<ParsedCoreError | null>(null);

  useEffect(() => {
    if (open && world) {
      setNewName(world.name);
      setRenameFolder(false);
      setError(null);
      setSaving(false);
    }
  }, [open, world]);

  useEffect(() => {
    if (!open) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && !saving) {
        e.preventDefault();
        onClose();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, saving, onClose]);

  if (!open || !world) return null;

  const trimmed = newName.trim();
  const canSubmit =
    !saving &&
    !isRunning &&
    trimmed.length > 0 &&
    (trimmed !== world.name || renameFolder);

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!world || !canSubmit) return;
    setSaving(true);
    setError(null);
    try {
      const updated = await api.worldRename(
        instanceId,
        world.folderName,
        trimmed,
        renameFolder,
      );
      onRenamed(updated);
      onClose();
    } catch (err) {
      setError(normalizeCoreError(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-xs"
      onClick={() => {
        if (!saving) onClose();
      }}
    >
      <div
        className="onyx-facet w-full max-w-md overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-3 border-b border-onyx-border px-5 py-4">
          <div className="flex items-center gap-3">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-onyx-border bg-onyx-surface text-onyx-accent">
              <Pencil size={16} />
            </div>
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-onyx-ink">Renomear Mundo</h2>
              <p className="font-mono-tech truncate text-[11px] text-onyx-muted">
                saves/{world.folderName}
              </p>
            </div>
          </div>
          <button
            type="button"
            disabled={saving}
            onClick={onClose}
            aria-label="Fechar modal"
            className="cursor-pointer rounded-lg p-1 text-onyx-muted hover:bg-onyx-hover hover:text-onyx-ink disabled:opacity-45"
          >
            <X size={15} />
          </button>
        </div>

        <form onSubmit={handleSubmit}>
          <div className="space-y-4 px-5 py-4">
            {error ? <ErrorBanner error={error} onDismiss={() => setError(null)} /> : null}

            <label className="block space-y-1.5">
              <span className="text-xs font-medium text-onyx-secondary">
                Novo nome do mundo
              </span>
              <input
                type="text"
                autoFocus
                disabled={saving || isRunning}
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
                placeholder="Nome exibido no Minecraft"
                className="w-full rounded-lg border border-onyx-border bg-onyx-canvas px-3 py-2 text-xs text-onyx-ink focus:border-onyx-accent/60 focus:outline-none disabled:opacity-45"
              />
            </label>

            <div className="rounded-xl border border-onyx-border bg-onyx-surface/70 p-3">
              <label className="flex cursor-pointer items-start gap-2.5">
                <input
                  type="checkbox"
                  disabled={saving || isRunning}
                  checked={renameFolder}
                  onChange={(e) => setRenameFolder(e.target.checked)}
                  className="mt-0.5"
                />
                <div className="space-y-1">
                  <span className="block text-xs font-medium text-onyx-ink">
                    Renomear pasta fisica em saves/
                  </span>
                  <span className="block text-[11px] leading-relaxed text-onyx-muted">
                    Atualiza <span className="font-mono-tech">Data.LevelName</span> em{" "}
                    <span className="font-mono-tech">level.dat</span>
                    {renameFolder
                      ? " e move a pasta em saves/ para o novo nome."
                      : " mantendo o nome atual da pasta no disco."}
                  </span>
                </div>
              </label>

              <div className="font-mono-tech mt-2.5 flex items-center gap-1.5 rounded-lg border border-onyx-border bg-onyx-canvas px-2.5 py-1.5 text-[11px] text-onyx-secondary">
                <Folder size={12} className="shrink-0 text-onyx-muted" />
                <span className="truncate">pasta atual: {world.folderName}</span>
              </div>
            </div>
          </div>

          <div className="flex items-center justify-end gap-2 border-t border-onyx-border bg-onyx-canvas/50 px-5 py-3.5">
            <button
              type="button"
              disabled={saving}
              onClick={onClose}
              className="anim-btn h-8 cursor-pointer rounded-lg border border-onyx-border bg-onyx-surface px-3 text-xs font-medium text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-ink disabled:opacity-45"
            >
              Cancelar
            </button>
            <button
              type="submit"
              disabled={!canSubmit}
              className="anim-btn inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-onyx-accent px-3.5 text-xs font-semibold text-onyx-on-accent hover:bg-onyx-accent-hover disabled:cursor-not-allowed disabled:opacity-45"
            >
              {saving ? <Loader2 size={13} className="spin-fast" /> : <Pencil size={13} />}
              <span>{saving ? "Renomeando..." : "Salvar nome"}</span>
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
