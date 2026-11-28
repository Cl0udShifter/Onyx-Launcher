import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowUpCircle,
  Cpu,
  FolderOpen,
  LayoutGrid,
  Package,
  Play,
  Plus,
  Search,
  SlidersHorizontal,
  Terminal,
  UserRound,
} from "lucide-react";
import type { Account_Serialize, InstanceSummary_Serialize } from "../lib/bindings";
import { getLoaderMeta } from "../lib/format";
import type { AppRoute } from "./KineticDock";

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  instances: InstanceSummary_Serialize[];
  accounts: Account_Serialize[];
  onLaunchInstance: (id: string) => void;
  onOpenInstanceFolder: (id: string) => void;
  onInspectInstance: (id: string) => void;
  onNavigate: (route: AppRoute) => void;
  onOpenCreateInstance: () => void;
  onSwitchAccount: (accountId: string) => void;
  updateAvailableVersion?: string | null;
  onOpenUpdates: () => void;
}

interface PaletteItem {
  id: string;
  group: "Instancias" | "Acoes" | "Contas";
  label: string;
  meta: string;
  icon: typeof Play;
  hint?: string;
  onSelect: (shiftKey?: boolean) => void;
}

export function CommandPalette({
  open,
  onClose,
  instances,
  accounts,
  onLaunchInstance,
  onOpenInstanceFolder,
  onInspectInstance,
  onNavigate,
  onOpenCreateInstance,
  onSwitchAccount,
  updateAvailableVersion,
  onOpenUpdates,
}: CommandPaletteProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open) {
      setQuery("");
      setActiveIndex(0);
      if (!dialog.open) dialog.showModal();
      requestAnimationFrame(() => inputRef.current?.focus());
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open]);

  const items = useMemo<PaletteItem[]>(() => {
    const q = query.trim().toLowerCase();
    const list: PaletteItem[] = [];

    for (const inst of instances) {
      const loader = getLoaderMeta(inst.loader).label;
      if (
        !q ||
        inst.name.toLowerCase().includes(q) ||
        inst.minecraftVersion.toLowerCase().includes(q) ||
        loader.toLowerCase().includes(q)
      ) {
        list.push({
          id: `inst_${inst.id}`,
          group: "Instancias",
          label: inst.name,
          meta: `${inst.minecraftVersion} · ${loader}`,
          icon: inst.runState === "running" ? Terminal : Play,
          hint: inst.runState === "running" ? "Ver" : "Enter",
          onSelect: (shiftKey) => {
            onClose();
            if (shiftKey) onOpenInstanceFolder(inst.id);
            else if (inst.runState === "running") onInspectInstance(inst.id);
            else onLaunchInstance(inst.id);
          },
        });
      }
    }

    const actions: PaletteItem[] = [
      {
        id: "act_new",
        group: "Acoes",
        label: "Criar nova instancia",
        meta: "Minecraft 1.6+ / Fabric / NeoForge / Forge / Quilt",
        icon: Plus,
        onSelect: () => {
          onClose();
          onOpenCreateInstance();
        },
      },
      {
        id: "act_lib",
        group: "Acoes",
        label: "Ir para Biblioteca de Instancias",
        meta: "Navegacao",
        icon: LayoutGrid,
        onSelect: () => {
          onClose();
          onNavigate("library");
        },
      },
      {
        id: "act_mods",
        group: "Acoes",
        label: "Explorar mods no Modrinth",
        meta: "Buscar e instalar mods",
        icon: Package,
        onSelect: () => {
          onClose();
          onNavigate("modrinth");
        },
      },
      {
        id: "act_console",
        group: "Acoes",
        label: "Abrir Console ao Vivo",
        meta: "Logs e crash reports",
        icon: Terminal,
        onSelect: () => {
          onClose();
          onNavigate("console");
        },
      },
      {
        id: "act_java",
        group: "Acoes",
        label: "Gerenciar Java Runtimes",
        meta: "Detectar ou baixar Temurin 8 / 17 / 21",
        icon: Cpu,
        onSelect: () => {
          onClose();
          onNavigate("java");
        },
      },
      {
        id: "act_updates",
        group: "Acoes",
        label: updateAvailableVersion
          ? `Atualizar Onyx Launcher para v${updateAvailableVersion}`
          : "Verificar atualizacoes do Onyx Launcher",
        meta: "GitHub Releases",
        icon: ArrowUpCircle,
        onSelect: () => {
          onClose();
          onOpenUpdates();
        },
      },
      {
        id: "act_settings",
        group: "Acoes",
        label: "Abrir Configuracoes Globais",
        meta: "Memoria, rede, proxy e contas",
        icon: SlidersHorizontal,
        onSelect: () => {
          onClose();
          onNavigate("settings");
        },
      },
    ];

    for (const act of actions) {
      if (!q || act.label.toLowerCase().includes(q) || act.meta.toLowerCase().includes(q)) {
        list.push(act);
      }
    }

    for (const acc of accounts) {
      if (!q || acc.username.toLowerCase().includes(q) || "conta".includes(q)) {
        list.push({
          id: `acc_${acc.id}`,
          group: "Contas",
          label: `Trocar para ${acc.username}`,
          meta: acc.active ? "Conta ativa" : acc.kind === "msa" ? "Microsoft" : "Offline",
          icon: UserRound,
          onSelect: () => {
            onClose();
            onSwitchAccount(acc.id);
          },
        });
      }
    }

    return list;
  }, [
    query,
    instances,
    accounts,
    onClose,
    onLaunchInstance,
    onOpenInstanceFolder,
    onInspectInstance,
    onNavigate,
    onOpenCreateInstance,
    onSwitchAccount,
    updateAvailableVersion,
    onOpenUpdates,
  ]);

  useEffect(() => {
    setActiveIndex(0);
  }, [query]);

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

  function handleKeyDown(e: React.KeyboardEvent) {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setActiveIndex((prev) => (items.length ? (prev + 1) % items.length : 0));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActiveIndex((prev) => (items.length ? (prev - 1 + items.length) % items.length : 0));
    } else if (e.key === "Enter" && items[activeIndex]) {
      e.preventDefault();
      items[activeIndex].onSelect(e.shiftKey);
    }
  }

  return (
    <dialog
      ref={dialogRef}
      aria-label="Paleta de comandos"
      onClose={onClose}
      onClick={handleBackdropClick}
      className="m-0 mx-auto mt-[13vh] w-[min(540px,92vw)] overflow-visible"
    >
      <div
        onKeyDown={handleKeyDown}
        className="modal-pop onyx-facet overflow-hidden rounded-2xl border border-onyx-border-strong bg-onyx-dock shadow-2xl"
      >
        <div className="flex items-center gap-3 border-b border-onyx-border px-4 py-3.5">
          <Search size={16} className="shrink-0 text-onyx-accent" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Iniciar instancia, abrir tela ou trocar conta..."
            className="w-full bg-transparent text-[13px] text-onyx-ink placeholder:text-onyx-muted focus:outline-none"
          />
          <button
            type="button"
            onClick={onClose}
            className="font-mono-tech cursor-pointer rounded-md border border-onyx-border bg-onyx-surface px-1.5 py-0.5 text-[10px] text-onyx-secondary hover:text-onyx-ink"
          >
            ESC
          </button>
        </div>

        <div className="max-h-[340px] overflow-y-auto p-2">
          {items.length === 0 ? (
            <div className="py-10 text-center text-xs text-onyx-muted">
              Nenhum resultado encontrado para "{query}".
            </div>
          ) : (
            items.map((item, idx) => {
              const Icon = item.icon;
              const selected = idx === activeIndex;
              const prevGroup = idx > 0 ? items[idx - 1].group : null;
              return (
                <div key={item.id}>
                  {item.group !== prevGroup ? (
                    <div className="px-2.5 pb-1 pt-2 text-[11px] font-semibold text-onyx-muted">
                      {item.group}
                    </div>
                  ) : null}
                  <button
                    type="button"
                    onMouseEnter={() => setActiveIndex(idx)}
                    onClick={(e) => item.onSelect(e.shiftKey)}
                    className={`flex w-full cursor-pointer items-center justify-between gap-3 rounded-lg px-2.5 py-2 text-left transition-colors ${
                      selected
                        ? "bg-onyx-accent/14 text-onyx-ink"
                        : "text-onyx-secondary hover:bg-onyx-hover"
                    }`}
                  >
                    <div className="flex min-w-0 items-center gap-2.5">
                      <Icon
                        size={15}
                        strokeWidth={1.75}
                        className={selected ? "text-onyx-accent" : "text-onyx-muted"}
                      />
                      <span className="truncate text-[13px] font-medium text-onyx-ink">
                        {item.label}
                      </span>
                      <span className="font-mono-tech truncate text-[11px] text-onyx-muted">
                        {item.meta}
                      </span>
                    </div>
                    {item.hint ? (
                      <span className="font-mono-tech shrink-0 rounded border border-onyx-border bg-onyx-surface px-1.5 py-0.5 text-[10px] text-onyx-secondary">
                        {item.hint}
                      </span>
                    ) : null}
                  </button>
                </div>
              );
            })
          )}
        </div>

        <div className="flex items-center justify-between border-t border-onyx-border bg-onyx-canvas px-4 py-2 text-[11px] text-onyx-muted">
          <span className="font-mono-tech flex items-center gap-3">
            <span>Setas navegar</span>
            <span>Enter executar</span>
            <span className="inline-flex items-center gap-1">
              <FolderOpen size={11} /> Shift+Enter pasta
            </span>
          </span>
          <span className="font-mono-tech">Ctrl+K</span>
        </div>
      </div>
    </dialog>
  );
}
