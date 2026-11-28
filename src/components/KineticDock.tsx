import { useEffect, useRef, useState } from "react";
import {
  Cpu,
  LayoutGrid,
  Package,
  Search,
  ShieldCheck,
  SlidersHorizontal,
  Terminal,
  UserRound,
} from "lucide-react";
import type { Account_Serialize } from "../lib/bindings";
import { OnyxCrystalLogo } from "./BrandIcons";

export type AppRoute = "library" | "modrinth" | "console" | "java" | "settings";

interface KineticDockProps {
  route: AppRoute;
  onNavigate: (route: AppRoute) => void;
  onOpenCommandPalette: () => void;
  activeAccount: Account_Serialize | null;
  runningCount: number;
  updateAvailable: boolean;
  onOpenAccounts: () => void;
}

const NAV_ITEMS: { id: AppRoute; label: string; icon: typeof LayoutGrid }[] = [
  { id: "library", label: "Instancias", icon: LayoutGrid },
  { id: "modrinth", label: "Modrinth", icon: Package },
  { id: "console", label: "Console", icon: Terminal },
  { id: "java", label: "Java Runtimes", icon: Cpu },
  { id: "settings", label: "Configuracoes", icon: SlidersHorizontal },
];

export function KineticDock({
  route,
  onNavigate,
  onOpenCommandPalette,
  activeAccount,
  runningCount,
  updateAvailable,
  onOpenAccounts,
}: KineticDockProps) {
  const [hoveredId, setHoveredId] = useState<string | null>(null);
  const [instantTooltip, setInstantTooltip] = useState(false);
  const hoverTimerRef = useRef<number | null>(null);
  const activeIdx = Math.max(0, NAV_ITEMS.findIndex((i) => i.id === route));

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
    }, 280);
  }

  function handleLeave() {
    if (hoverTimerRef.current) window.clearTimeout(hoverTimerRef.current);
    setHoveredId(null);
    hoverTimerRef.current = window.setTimeout(() => {
      setInstantTooltip(false);
    }, 350);
  }

  const initials = activeAccount
    ? activeAccount.username.slice(0, 2).toUpperCase()
    : "--";

  return (
    <aside
      aria-label="Navegacao principal"
      className="z-20 flex w-16 shrink-0 select-none flex-col items-center justify-between border-r border-onyx-border bg-onyx-dock py-3"
    >
      {/* Top Crystal Brand + Main Nav */}
      <div className="flex flex-col items-center gap-4">
        <button
          type="button"
          onClick={() => onNavigate("library")}
          onMouseEnter={() => handleEnter("brand")}
          onMouseLeave={handleLeave}
          aria-label="Onyx Launcher"
          className="dock-item onyx-facet relative flex h-10 w-10 cursor-pointer items-center justify-center rounded-xl border border-onyx-border bg-onyx-surface"
        >
          <OnyxCrystalLogo size={22} />
          {hoveredId === "brand" ? (
            <DockTooltip label="Onyx Launcher" />
          ) : null}
        </button>

        <nav className="relative flex flex-col items-center gap-2">
          {/* Sliding 3px Sardonyx active indicator */}
          <span
            aria-hidden="true"
            className="dock-indicator pointer-events-none absolute -left-3 top-2 h-6 w-[3px] rounded-r-full bg-onyx-accent"
            style={{ transform: `translateY(${activeIdx * 48}px)` }}
          />

          {NAV_ITEMS.map((item) => {
            const Icon = item.icon;
            const active = route === item.id;
            return (
              <div key={item.id} className="relative">
                <button
                  type="button"
                  onClick={() => onNavigate(item.id)}
                  onMouseEnter={() => handleEnter(item.id)}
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
                  {item.id === "console" && runningCount > 0 ? (
                    <span
                      aria-label={`${runningCount} em execucao`}
                      className="font-mono-tech absolute -right-1 -top-1 flex h-4 min-w-4 items-center justify-center rounded-md border border-onyx-dock bg-status-running px-1 text-[10px] font-semibold text-onyx-canvas"
                    >
                      {runningCount}
                    </span>
                  ) : null}
                  {item.id === "settings" && updateAvailable ? (
                    <span
                      aria-label="Atualizacao disponivel"
                      className="font-mono-tech absolute -right-1 -top-1 flex h-4 min-w-4 items-center justify-center rounded-md border border-onyx-dock bg-onyx-accent px-1 text-[10px] font-bold text-onyx-on-accent"
                    >
                      !
                    </span>
                  ) : null}
                </button>
                {hoveredId === item.id ? <DockTooltip label={item.label} /> : null}
              </div>
            );
          })}
        </nav>
      </div>

      {/* Bottom: Ctrl+K Trigger + Active Account */}
      <div className="flex flex-col items-center gap-2.5">
        <div className="relative">
          <button
            type="button"
            onClick={onOpenCommandPalette}
            onMouseEnter={() => handleEnter("cmd")}
            onMouseLeave={handleLeave}
            aria-label="Paleta de comandos (Ctrl+K)"
            className="dock-item flex h-10 w-10 cursor-pointer items-center justify-center rounded-xl border border-onyx-border bg-onyx-surface text-onyx-secondary hover:border-onyx-border-strong hover:text-onyx-accent"
          >
            <Search size={17} strokeWidth={1.75} />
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
              activeAccount
                ? `Conta ativa: ${activeAccount.username}`
                : "Gerenciar contas"
            }
            className="dock-item onyx-facet relative flex h-10 w-10 cursor-pointer items-center justify-center rounded-xl border border-onyx-border bg-onyx-raised text-xs font-semibold text-onyx-ink hover:border-onyx-accent/50"
          >
            {activeAccount ? (
              <span className="font-mono-tech text-[11px] font-semibold text-onyx-accent">
                {initials}
              </span>
            ) : (
              <UserRound size={17} strokeWidth={1.75} className="text-onyx-muted" />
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
      className="pointer-events-none fixed left-[72px] z-50 -mt-9 whitespace-nowrap rounded-lg border border-onyx-border-strong bg-onyx-raised px-2.5 py-1.5 text-xs font-medium text-onyx-ink shadow-xl"
    >
      {label}
    </div>
  );
}
