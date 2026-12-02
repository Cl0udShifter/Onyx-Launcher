export interface InstalledContentRef {
  provider: string | null;
  projectId: string | null;
  versionId: string | null;
  name: string;
  fileName: string;
}

export function normalizeContentKey(raw: string): string {
  return raw.toLowerCase().replace(/[^a-z0-9]+/g, "");
}

export function extractFileNameKey(fileName: string): string {
  const withoutExt = fileName
    .replace(/\.disabled$/i, "")
    .replace(/\.(jar|zip)$/i, "");
  const beforeVersion = withoutExt.split(
    /(?:[-_+](?:mc|fabric|forge|neoforge|quilt|v?\d+\.\d+|\d+\.\d+)|\[)/i,
  )[0];
  return normalizeContentKey(beforeVersion || withoutExt);
}

export interface InstalledContentMatcher {
  isModrinthInstalled: (projectId: string, slug: string, title: string) => boolean;
  isCurseforgeInstalled: (modId: number, slug: string, name: string) => boolean;
  getModrinthVersionId: (projectId: string) => string | null;
}

export function buildInstalledMatcher(
  items: InstalledContentRef[],
  fallbackModrinthMap?: Map<string, string | null>,
): InstalledContentMatcher {
  const modrinthVersions = new Map<string, string | null>(fallbackModrinthMap ?? []);
  const curseforgeIds = new Set<number>();
  const normalizedKeys = new Set<string>();

  for (const item of items) {
    const prov = item.provider?.toLowerCase() ?? null;
    if (item.projectId) {
      if (prov === "curseforge" || (!prov && /^\d+$/.test(item.projectId))) {
        const parsed = Number(item.projectId);
        if (Number.isFinite(parsed) && parsed > 0) {
          curseforgeIds.add(parsed);
        }
      } else {
        modrinthVersions.set(item.projectId, item.versionId ?? null);
      }
    }

    const nameKey = normalizeContentKey(item.name);
    if (nameKey.length >= 3) normalizedKeys.add(nameKey);

    const fileKey = extractFileNameKey(item.fileName);
    if (fileKey.length >= 3) normalizedKeys.add(fileKey);
  }

  return {
    isModrinthInstalled(projectId: string, slug: string, title: string): boolean {
      if (modrinthVersions.has(projectId)) return true;
      const slugKey = normalizeContentKey(slug);
      if (slugKey.length >= 3 && normalizedKeys.has(slugKey)) return true;
      const titleKey = normalizeContentKey(title);
      if (titleKey.length >= 3 && normalizedKeys.has(titleKey)) return true;
      return false;
    },
    isCurseforgeInstalled(modId: number, slug: string, name: string): boolean {
      if (curseforgeIds.has(modId)) return true;
      const slugKey = normalizeContentKey(slug);
      if (slugKey.length >= 3 && normalizedKeys.has(slugKey)) return true;
      const nameKey = normalizeContentKey(name);
      if (nameKey.length >= 3 && normalizedKeys.has(nameKey)) return true;
      return false;
    },
    getModrinthVersionId(projectId: string): string | null {
      return modrinthVersions.get(projectId) ?? null;
    },
  };
}
