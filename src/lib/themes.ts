import type { AppTheme } from "./bindings";

export interface CrystalThemeMeta {
  id: AppTheme;
  name: string;
  subtitle: string;
  canvas: string;
  surface: string;
  accent: string;
  rim: string;
  mid: string;
  deep: string;
}

export const CRYSTAL_THEMES: CrystalThemeMeta[] = [
  {
    id: "onyx",
    name: "Onyx",
    subtitle: "Padrão · Sardonix dourado",
    canvas: "#09090c",
    surface: "#16161d",
    accent: "#e0a958",
    rim: "#6b512f",
    mid: "#2a2a3a",
    deep: "#191924",
  },
  {
    id: "amethyst",
    name: "Ametista",
    subtitle: "Roxo vulcânico profundo",
    canvas: "#0a080f",
    surface: "#181324",
    accent: "#b07cff",
    rim: "#5b3f85",
    mid: "#2d2342",
    deep: "#1b1529",
  },
  {
    id: "emerald",
    name: "Esmeralda",
    subtitle: "Ardósia verde-esmeralda",
    canvas: "#070c0a",
    surface: "#121e19",
    accent: "#34d399",
    rim: "#1e6b50",
    mid: "#1f362d",
    deep: "#12211b",
  },
  {
    id: "sapphire",
    name: "Safira",
    subtitle: "Azul-noite lapidado",
    canvas: "#070a10",
    surface: "#121a29",
    accent: "#60a5fa",
    rim: "#315380",
    mid: "#22324f",
    deep: "#131c2e",
  },
  {
    id: "ruby",
    name: "Rubi",
    subtitle: "Carvão carmesim intenso",
    canvas: "#0e080a",
    surface: "#211318",
    accent: "#f43f5e",
    rim: "#7a2334",
    mid: "#3a202a",
    deep: "#24141a",
  },
  {
    id: "aquamarine",
    name: "Água-marinha",
    subtitle: "Petróleo escuro e ciano",
    canvas: "#070c0d",
    surface: "#121e21",
    accent: "#2dd4bf",
    rim: "#1c6d64",
    mid: "#20363b",
    deep: "#122124",
  },
  {
    id: "quartz",
    name: "Quartzo",
    subtitle: "Grafite neutro e prata",
    canvas: "#0a0a0c",
    surface: "#19191d",
    accent: "#e4e4ee",
    rim: "#6c6c78",
    mid: "#2e2e38",
    deep: "#1b1b21",
  },
  {
    id: "topaz",
    name: "Topázio",
    subtitle: "Âmbar escuro e cobre",
    canvas: "#0d0907",
    surface: "#201610",
    accent: "#f97316",
    rim: "#7d3e14",
    mid: "#3a271d",
    deep: "#241812",
  },
];

const THEME_STORAGE_KEY = "onyx:theme";

export function applyAppTheme(theme: AppTheme | null | undefined) {
  const resolved: AppTheme = theme ?? "onyx";
  if (typeof document !== "undefined") {
    document.documentElement.dataset.theme = resolved;
  }
  try {
    localStorage.setItem(THEME_STORAGE_KEY, resolved);
  } catch {
    // Ignore storage quota / privacy errors
  }
}

export function hydrateStoredTheme() {
  try {
    const saved = localStorage.getItem(THEME_STORAGE_KEY) as AppTheme | null;
    if (saved && CRYSTAL_THEMES.some((t) => t.id === saved)) {
      document.documentElement.dataset.theme = saved;
    }
  } catch {
    // Ignore
  }
}
