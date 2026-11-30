import { useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  Cpu,
  Globe,
  Image,
  LayoutDashboard,
  LayoutGrid,
  Package,
  Palette,
  Search,
  Server,
  Settings2,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Terminal,
  UserRound,
} from "lucide-react";
import type { Account_Serialize } from "../lib/bindings";
import { OnyxCrystalLogo } from "./BrandIcons";

export type AppRoute = "library" | "java" | "settings";

export type InstanceTab =
  | "console"
  | "overview"
  | "mods"
  | "worlds"
  | "servers"
  | "resourcepacks"
  | "shaders"
  | "screenshots"
  | "settings";

interface KineticDockProps {
  route: AppRoute;
  inInstance: boolean;
  instanceTab: InstanceTab;
  instanceRunning: boolean;
  backLabel?: string;
  onNavigateGlobal: (route: AppRoute) => void;
  onSelectInstanceTab: (tab: InstanceTab) => void;
  onExitInstance: () => void;
  onOpenCommandPalette: () => void;
  activeAccount: Account_Serialize | null;
  updateAvailable: boolean;
  onOpenAccounts: () => void;
}

const GLOBAL_ITEMS: { id: AppRoute; label: string; icon: typeof LayoutGrid }[] = [
  { id: "library", label: "Instancias", icon: LayoutGrid },
  { id: "java", label: "Java Runtimes", icon: Cpu },
  { id: "settings", label: "Configuracoes", icon: SlidersHorizontal },
];

const INSTANCE_ITEMS: { id: InstanceTab; label: string; icon: typeof Terminal }[] = [
  { id: "console", label: "Logs e Console", icon: Terminal },
  { id: "overview", label: "Resumo", icon: LayoutDashboard },
  { id: "mods", label: "Mods", icon: Package },
  { id: "worlds", label: "Mundos Salvos", icon: Globe },
  { id: "servers", label: "Servidores Salvos", icon: Server },
  { id: "resourcepacks", label: "Resourcepacks", icon: Palette },
  { id: "shaders", label: "Shaders", icon: Sparkles },
  { id: "screenshots", label: "Capturas de Tela", icon: Image },
  { id: "settings", label: "Configuracoes", icon: Settings2 },
];

export function KineticDock({
  route,
  inInstance,
  instanceTab,
  instanceRunning,
  backLabel = "Voltar para Biblioteca",
  onNavigateGlobal,
  onSelectInstanceTab,
  onExitInstance,
  onOpenCommandPalette,
  activeAccount,
  updateAvailable,
  onOpenAccounts,
}: KineticDockProps) {
  const [hoveredId, setHoveredId] = useState<string | null>(null);
  const [instantTooltip, setInstantTooltip] = useState(false);
  const hoverTimerRef = useRef<number | null>(null);

  const activeIdx = inInstance
    ? Math.max(0, INSTANCE_ITEMS.findIndex((i) => i.id === instanceTab))
    : Math.max(0, GLOBAL_ITEMS.findIndex((i) => i.id === route));

  const pitchPx = inInstance ? 42 : 48;

  useEffect(() => {
    return () => {
      if (hoverTimerRef.current) window.clearTimeout(hoverTimerRef.current);
    };
  }, []);

  function handleEnter(id: string) {
    if (hoverTimerRef.current) window.clearTimeout(hoverTimerRef.current);
    if (instantTooltip) {
      setHoveredId(id);
      return;
    }
    hoverTimerRef.current = window.setTimeout(() => {
      setHoveredId(id);
      setInstantTooltip(true);
    }, 260);
  }

  function handleLeave() {
    if (hoverTimerRef.current) window.clearTimeout(hoverTimerRef.current);
    setHoveredId(null);
    hoverTimerRef.current = window.setTimeout(() => {
      setInstantTooltip(false);
    }, 320);
  }

  const initials = activeAccount
    ? activeAccount.username.slice(0, 2).toUpperCase()
    : "--";

  return (
    <aside
      aria-label={inInstance ? "Navegacao da instancia" : "Navegacao principal"}
      className="z-20 flex w-16 shrink-0 select-none flex-col items-center justify-between border-r border-onyx-border bg-onyx-dock py-3"
    >
      {/* Top Action (Onyx Cube OR Back Button in Instance Context) + Nav Icons */}
      <div className="flex flex-col items-center gap-3">
        <div className="relative">
          {inInstance ? (
            <button
              key="dock-back"
              type="button"
              onClick={onExitInstance}
              onMouseEnter={() => handleEnter("back")}
              onMouseLeave={handleLeave}
              aria-label={backLabel}
              className="stagger-in dock-item onyx-facet flex h-10 w-10 cursor-pointer items-center justify-center rounded-xl border border-onyx-accent/45 bg-onyx-accent/14 text-onyx-accent hover:bg-onyx-accent/25"
            >
              <ArrowLeft size={18} strokeWidth={2} />
            </button>
          ) : (
            <button
              key="dock-brand"
              type="button"
              onClick={() => onNavigateGlobal("library")}
              onMouseEnter={() => handleEnter("brand")}
              onMouseLeave={handleLeave}
              aria-label="Onyx Launcher"
              className="stagger-in dock-item onyx-facet flex h-10 w-10 cursor-pointer items-center justify-center rounded-xl border border-onyx-border bg-onyx-surface"
            >
              <OnyxCrystalLogo size={22} />
            </button>
          )}
          {hoveredId === "back" ? <DockTooltip label={backLabel} /> : null}
          {hoveredId === "brand" ? <DockTooltip label="Onyx Launcher" /> : null}
        </div>

        <nav
          key={inInstance ? "nav-instance" : "nav-global"}
          className={`relative flex flex-col items-center ${inInstance ? "gap-1.5" : "gap-2"}`}
        >
          {/* Sliding 3px Sardonyx active indicator */}
          <span
            aria-hidden="true"
            className="dock-indicator pointer-events-none absolute -left-3 top-2 h-5 w-[3px] rounded-r-full bg-onyx-accent"
            style={{ transform: `translateY(${activeIdx * pitchPx}px)` }}
          />

          {inInstance
            ? INSTANCE_ITEMS.map((item, idx) => {
                const Icon = item.icon;
                const active = instanceTab === item.id;
                return (
                  <div
                    key={item.id}
                    style={{ animationDelay: `${idx * 22}ms` }}
                    className="stagger-in relative"
                  >
                    <button
                      type="button"
                      onClick={() => onSelectInstanceTab(item.id)}
                      onMouseEnter={() => handleEnter(`inst_${item.id}`)}
                      onMouseLeave={handleLeave}
                      aria-label={item.label}
                      aria-current={active ? "page" : undefined}
                      className={`dock-item relative flex h-9 w-9 cursor-pointer items-center justify-center rounded-xl border ${
                        active
                          ? "onyx-facet border-onyx-accent/45 bg-onyx-accent/15 text-onyx-accent"
                          : "border-transparent bg-transparent text-onyx-secondary hover:border-onyx-border hover:bg-onyx-surface hover:text-onyx-ink"
                      }`}
                    >
                      <Icon size={17} strokeWidth={1.75} />
                      {item.id === "console" && instanceRunning ? (
                        <span
                          aria-label="Instancia rodando"
                          className="font-mono-tech absolute -right-1 -top-1 flex h-3.5 min-w-3.5 items-center justify-center rounded bg-status-running px-0.5 text-[8px] font-bold text-onyx-canvas"
                        >
                          ON
                        </span>
                      ) : null}
                    </button>
                    {hoveredId === `inst_${item.id}` ? <DockTooltip label={item.label} /> : null}
                  </div>
                );
              })
            : GLOBAL_ITEMS.map((item, idx) => {
                const Icon = item.icon;
                const active = route === item.id;
                return (
                  <div
                    key={item.id}
                    style={{ animationDelay: `${idx * 28}ms` }}
                    className="stagger-in relative"
                  >
                    <button
                      type="button"
                      onClick={() => onNavigateGlobal(item.id)}
                      onMouseEnter={() => handleEnter(`glob_${item.id}`)}
                      onMouseLeave={handleLeave}
                      aria-label={item.label}
                      aria-current={active ? "page" : undefined}
                      className={`dock-item relative flex h-10 w-10 cursor-pointer items-center justify-center rounded-xl border ${
                        active
                          ? "onyx-facet border-onyx-accent/45 bg-onyx-accent/15 text-onyx-accent"
                          : "border-transparent bg-transparent text-onyx-secondary hover:border-onyx-border hover:bg-onyx-surface hover:text-onyx-ink"
                      }`}
                    >
                      <Icon size={19} strokeWidth={1.75} />
                      {item.id === "settings" && updateAvailable ? (
                        <span
                          aria-label="Atualizacao disponivel"
                          className="font-mono-tech absolute -right-1 -top-1 flex h-4 min-w-4 items-center justify-center rounded-md border border-onyx-dock bg-onyx-accent px-1 text-[10px] font-bold text-onyx-on-accent"
                        >
                          !
                        </span>
                      ) : null}
                    </button>
                    {hoveredId === `glob_${item.id}` ? <DockTooltip label={item.label} /> : null}
                  </div>
                );
              })}
        </nav>
      </div>

      {/* Bottom: Ctrl+K Trigger + Active Account */}
      <div className="flex flex-col items-center gap-2">
        <div className="relative">
          <button
            type="button"
            onClick={onOpenCommandPalette}
            onMouseEnter={() => handleEnter("cmd")}
            onMouseLeave={handleLeave}
            aria-label="Paleta de comandos (Ctrl+K)"
            className="dock-item flex h-9 w-9 cursor-pointer items-center justify-center rounded-xl border border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-accent"
          >
            <Search size={16} strokeWidth={1.75} />
          </button>
          {hoveredId === "cmd" ? <DockTooltip label="Comandos (Ctrl+K)" /> : null}
        </div>

        <div className="relative">
          <button
            type="button"
            onClick={onOpenAccounts}
            onMouseEnter={() => handleEnter("account")}
            onMouseLeave={handleLeave}
            aria-label={
              activeAccount ? `Conta ativa: ${activeAccount.username}` : "Gerenciar contas"
            }
            className="dock-item onyx-facet relative flex h-9 w-9 cursor-pointer items-center justify-center rounded-xl border border-onyx-border bg-onyx-raised text-xs font-semibold text-onyx-ink hover:border-onyx-accent/50"
          >
            {activeAccount ? (
              <span className="font-mono-tech text-[11px] font-semibold text-onyx-accent">
                {initials}
              </span>
            ) : (
              <UserRound size={16} strokeWidth={1.75} className="text-onyx-muted" />
            )}
            {activeAccount?.kind === "msa" ? (
              <span
                aria-hidden="true"
                className="absolute -bottom-1 -right-1 flex h-4 w-4 items-center justify-center rounded-md border border-onyx-dock bg-onyx-surface text-onyx-accent"
              >
                <ShieldCheck size={10} strokeWidth={2.2} />
              </span>
            ) : null}
          </button>
          {hoveredId === "account" ? (
            <DockTooltip
              label={
                activeAccount
                  ? `${activeAccount.username} (${activeAccount.kind === "msa" ? "MSA" : "Offline"})`
                  : "Adicionar conta"
              }
            />
          ) : null}
        </div>
      </div>
    </aside>
  );
}

function DockTooltip({ label }: { label: string }) {
  return (
    <div
      role="tooltip"
      className="pointer-events-none fixed left-[72px] z-50 -mt-8 whitespace-nowrap rounded-lg border border-onyx-border-strong bg-onyx-raised px-2.5 py-1.5 text-xs font-medium text-onyx-ink shadow-xl"
    >
      {label}
    </div>
  );
}
