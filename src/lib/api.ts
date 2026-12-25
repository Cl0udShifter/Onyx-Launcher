import { Channel } from "@tauri-apps/api/core";
import { emit, listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  commands,
  type Account_Serialize,
  type AccountProfileVisuals_Serialize,
  type AppInfo,
  type CliAction_Serialize,
  type CloneInstanceInput_Deserialize,
  type CloneInstanceResult_Serialize,
  type ContentInstallTarget_Deserialize,
  type ContentKind,
  type ContentQueueItem_Serialize,
  type CreateInstanceBackupInput_Deserialize,
  type CreateInstanceInput_Deserialize,
  type CurseforgeApiKeyStatus,
  type CurseforgeBlockedFile_Deserialize,
  type CurseforgeContentKind,
  type CurseforgeExportModpackInput_Deserialize,
  type CurseforgeExportModpackResult,
  type CurseforgeFileSummary_Serialize,
  type CurseforgeImportModpackInput_Deserialize,
  type CurseforgeImportModpackResult_Serialize,
  type CurseforgeInstallFileResult_Serialize,
  type CurseforgeProjectDetail_Serialize,
  type CurseforgeSearchQuery_Deserialize,
  type CurseforgeSearchResponse_Serialize,
  type CurseforgeWatchResult_Serialize,
  type DataPackCopyResult,
  type DataPackItem_Serialize,
  type DataPackScope,
  type DeviceCodeChallenge,
  type DownloadedUpdate,
  type GlobalSettings_Deserialize,
  type GlobalSettings_Serialize,
  type InstallModResult_Serialize,
  type InstalledMod_Serialize,
  type InstalledModVersionsResponse_Serialize,
  type InstanceArchiveInspectResult_Serialize,
  type InstanceBackupEntry_Serialize,
  type InstanceDependencyReport_Serialize,
  type InstanceExportZipInput_Deserialize,
  type InstanceExportZipResult,
  type InstanceGroup,
  type InstanceImportArchiveInput_Deserialize,
  type InstanceImportArchiveResult_Serialize,
  type InstanceLogFile,
  type InstanceManifest_Serialize,
  type InstanceOverview_Serialize,
  type InstanceRunState,
  type InstanceSummary_Serialize,
  type InstanceWindowResult,
  type JavaInstallation,
  type LaunchRequest_Deserialize,
  type LoaderKind,
  type LoaderVersionSummary,
  type LocalPackItem_Serialize,
  type LocalPackVersionsResponse_Serialize,
  type LocalSkinEntry,
  type LogEntry_Deserialize,
  type LogEntry_Serialize,
  type LogFileKind,
  type MinecraftVersionSummary,
  type ModCategory,
  type ModDependentsImpact_Serialize,
  type ModImpactAction,
  type ModInstallAnalysis_Serialize,
  type ModProjectDetail_Serialize,
  type ModSearchQuery_Deserialize,
  type ModSearchResponse_Serialize,
  type ModUpdateApplyInput,
  type ModUpdateCheckResponse_Serialize,
  type ModVersionSummary_Serialize,
  type ModpackSearchQuery_Deserialize,
  type MrpackExportInput_Deserialize,
  type MrpackExportResult,
  type MrpackImportInput_Deserialize,
  type MrpackImportResult_Serialize,
  type MrpackInspectResult_Serialize,
  type MrpackUpdateCheckResult_Serialize,
  type MrpackUpdateInput_Deserialize,
  type MrpackUpdateResult_Serialize,
  type OnlineSkinApplyResult_Serialize,
  type OnlineSkinDetail_Serialize,
  type OnlineSkinSearchQuery_Deserialize,
  type OnlineSkinSearchResponse_Serialize,
  type PackUpdateApplyInput,
  type PackUpdateCheckResponse_Serialize,
  type PlayerSkinLookupResult_Serialize,
  type PruneBackupsResult,
  type ReleaseChannel,
  type ResolvedStoragePaths_Serialize,
  type RestoreInstanceBackupInput_Deserialize,
  type RestoreInstanceBackupResult_Serialize,
  type SavedServer_Serialize,
  type SavedServerInput,
  type ScreenshotEntry_Serialize,
  type ShaderLoaderFilter,
  type SkinPreview,
  type SkinVariant,
  type StorageCleanupResult,
  type StorageCleanupTarget,
  type StorageUsageReport,
  type SwitchPackVersionResult_Serialize,
  type SystemMemoryCheck_Serialize,
  type TaskProgressEvent_Deserialize,
  type TaskProgressEvent_Serialize,
  type UpdateCheckResult_Serialize,
  type UpdateInstanceInput_Deserialize,
  type UpdateReleaseInfo_Deserialize,
  type UpdateStoragePathsInput_Deserialize,
  type UpdateStoragePathsResult_Serialize,
  type WorldBackupEntry,
  type WorldBackupResult,
  type WorldExportResult,
  type WorldImportResult_Serialize,
  type WorldRestoreInput_Deserialize,
  type WorldRestoreResult_Serialize,
  type WorldSummary_Serialize,
} from "./bindings";

export interface ContentQueueUpdatedEvent {
  items: ContentQueueItem_Serialize[];
}

export interface CrashReportSummary {
  exitCode: number | null;
  latestCrashReportPath: string | null;
  summaryLine: string | null;
}

export interface InstanceStateChangedEvent {
  instanceId: string;
  state: InstanceRunState;
  crash: CrashReportSummary | null;
}

export interface InstanceLogsBatchEvent {
  instanceId: string;
  entries: LogEntry_Serialize[];
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/* ---------- Browser Preview Mock Store (never used inside Tauri desktop) ---------- */
type StateListener = (payload: InstanceStateChangedEvent) => void;
type QueueListener = (payload: ContentQueueUpdatedEvent) => void;
const mockListeners = new Set<StateListener>();
const mockQueueListeners = new Set<QueueListener>();
let mockArchivePickCounter = 0;
const cancelledTasks = new Set<string>();
const runningTimers = new Map<string, number>();
let mockQueue: ContentQueueItem_Serialize[] = [];

const mockWorldsByInstance: Record<string, WorldSummary_Serialize[]> = {
  "01JONYX001SURVIVAL1214": [
    {
      folderName: "SurvivalBase",
      name: "Survival Base 1.21",
      gameMode: "survival",
      hardcore: false,
      allowCommands: false,
      lastPlayedAtUtc: new Date(Date.now() - 1000 * 60 * 20).toISOString(),
      minecraftVersion: "1.21.4",
      seed: "-4829104829103",
      sizeBytes: 184_200_000,
      iconBase64: null,
      corrupted: false,
      supportsQuickPlay: true,
    },
    {
      folderName: "RedstoneTests",
      name: "Laboratorio Redstone",
      gameMode: "creative",
      hardcore: false,
      allowCommands: true,
      lastPlayedAtUtc: new Date(Date.now() - 86400 * 1000 * 3).toISOString(),
      minecraftVersion: "1.21.4",
      seed: "100200300",
      sizeBytes: 32_500_000,
      iconBase64: null,
      corrupted: false,
      supportsQuickPlay: true,
    },
  ],
};

const mockServersByInstance: Record<string, SavedServer_Serialize[]> = {
  "01JONYX001SURVIVAL1214": [
    {
      index: 0,
      name: "Onyx SMP Oficial",
      ip: "play.onyxsmp.net",
      iconBase64: null,
      resourcePackPolicy: "enabled",
    },
    {
      index: 1,
      name: "Hypixel Network",
      ip: "mc.hypixel.net",
      iconBase64: null,
      resourcePackPolicy: "prompt",
    },
  ],
};

const mockPacksByInstance: Record<string, LocalPackItem_Serialize[]> = {
  "01JONYX001SURVIVAL1214:resourcepack": [
    {
      instanceId: "01JONYX001SURVIVAL1214",
      kind: "resourcepack",
      fileName: "Faithful-32x.zip",
      name: "Faithful 32x",
      description: "Texturas classicas em 32x com fidelidade ao estilo vanilla.",
      packFormat: 46,
      iconBase64: null,
      sizeBytes: 18_400_000,
      isDirectory: false,
      enabled: true,
      provider: "modrinth",
      projectId: null,
      versionId: null,
      version: "1.21.4",
      modifiedAtUtc: new Date(Date.now() - 86400 * 1000 * 4).toISOString(),
    },
  ],
  "01JONYX001SURVIVAL1214:shader": [
    {
      instanceId: "01JONYX001SURVIVAL1214",
      kind: "shader",
      fileName: "ComplementaryReimagined_r5.3.zip",
      name: "Complementary Reimagined",
      description: null,
      packFormat: null,
      iconBase64: null,
      sizeBytes: 640_000,
      isDirectory: false,
      enabled: true,
      provider: "modrinth",
      projectId: null,
      versionId: null,
      version: "r5.3",
      modifiedAtUtc: new Date(Date.now() - 86400 * 1000 * 2).toISOString(),
    },
  ],
};

const mockDataPacksByScope: Record<string, DataPackItem_Serialize[]> = {
  "01JONYX001SURVIVAL1214:global": [
    {
      instanceId: "01JONYX001SURVIVAL1214",
      scope: { kind: "global" },
      fileName: "terralith-2.5.8.zip",
      name: "Terralith",
      description: "Mais de 95 novos biomas usando apenas blocos vanilla.",
      packFormat: 61,
      iconBase64: null,
      sizeBytes: 3_420_000,
      isDirectory: false,
      enabled: true,
      hasDataDir: true,
      provider: "modrinth",
      projectId: "8oi3bsk5",
      versionId: "terralith-2.5.8",
      version: "2.5.8",
      modifiedAtUtc: new Date(Date.now() - 86400 * 1000 * 3).toISOString(),
    },
    {
      instanceId: "01JONYX001SURVIVAL1214",
      scope: { kind: "global" },
      fileName: "incendium-5.4.4.zip",
      name: "Incendium",
      description: "Reformulacao completa do Nether com novas estruturas e biomas.",
      packFormat: 61,
      iconBase64: null,
      sizeBytes: 2_890_000,
      isDirectory: false,
      enabled: true,
      hasDataDir: true,
      provider: "modrinth",
      projectId: "ZVzW5oNS",
      versionId: "incendium-5.4.4",
      version: "5.4.4",
      modifiedAtUtc: new Date(Date.now() - 86400 * 1000 * 1).toISOString(),
    },
  ],
  "01JONYX001SURVIVAL1214:world:SurvivalBase": [
    {
      instanceId: "01JONYX001SURVIVAL1214",
      scope: { kind: "world", worldFolder: "SurvivalBase" },
      fileName: "vanillatweaks-graves.zip",
      name: "Vanilla Tweaks: Graves",
      description: "Cria uma lapide segura com seus itens ao morrer.",
      packFormat: 61,
      iconBase64: null,
      sizeBytes: 48_000,
      isDirectory: false,
      enabled: true,
      hasDataDir: true,
      provider: null,
      projectId: null,
      versionId: null,
      version: null,
      modifiedAtUtc: new Date(Date.now() - 86400 * 1000 * 5).toISOString(),
    },
  ],
};

function dataPackScopeKey(instanceId: string, scope: DataPackScope): string {
  return scope.kind === "global"
    ? `${instanceId}:global`
    : `${instanceId}:world:${scope.worldFolder}`;
}

const mockScreenshotsByInstance: Record<string, ScreenshotEntry_Serialize[]> = {
  "01JONYX001SURVIVAL1214": [
    {
      fileName: "2026-11-29_20.14.08.png",
      path: "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='640' height='360'><rect width='100%25' height='100%25' fill='%2316161D'/><rect x='20' y='20' width='600' height='320' rx='12' fill='%231E1E27' stroke='%23343446'/><text x='50%25' y='48%25' fill='%23E0A958' font-family='sans-serif' font-size='20' font-weight='bold' text-anchor='middle'>Base Principal 1.21.4</text><text x='50%25' y='58%25' fill='%23A2A2B8' font-family='monospace' font-size='13' text-anchor='middle'>1920 x 1080 PNG</text></svg>",
      sizeBytes: 2_480_000,
      width: 1920,
      height: 1080,
      modifiedAtUtc: new Date(Date.now() - 1000 * 60 * 40).toISOString(),
    },
    {
      fileName: "2026-11-28_18.02.44.png",
      path: "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='640' height='360'><rect width='100%25' height='100%25' fill='%23101015'/><rect x='20' y='20' width='600' height='320' rx='12' fill='%2316161D' stroke='%2323232F'/><text x='50%25' y='48%25' fill='%23F3F3F8' font-family='sans-serif' font-size='20' font-weight='bold' text-anchor='middle'>Portal do Nether</text><text x='50%25' y='58%25' fill='%236E6E85' font-family='monospace' font-size='13' text-anchor='middle'>1920 x 1080 PNG</text></svg>",
      sizeBytes: 1_920_000,
      width: 1920,
      height: 1080,
      modifiedAtUtc: new Date(Date.now() - 86400 * 1000).toISOString(),
    },
  ],
};

function emitMockState(payload: InstanceStateChangedEvent) {
  mockListeners.forEach((fn) => fn(payload));
}

function emitMockQueue() {
  const snapshot = structuredClone(mockQueue);
  mockQueueListeners.forEach((fn) => fn({ items: snapshot }));
}

let mockSettings: GlobalSettings_Serialize = {
  schemaVersion: 1,
  theme: "onyx",
  memory: { minMb: 1024, maxMb: 4096, lowMemWarning: true },
  window: { width: 1280, height: 720, maximized: false },
  java: {
    defaultPath: "C:\\Program Files\\Eclipse Adoptium\\jdk-21.0.5\\bin\\javaw.exe",
    autoSwitch: true,
    autoDownload: true,
    pinnedByMajor: {
      21: "C:\\Program Files\\Eclipse Adoptium\\jdk-21.0.5\\bin\\javaw.exe",
      8: "C:\\Program Files\\Eclipse Adoptium\\jre-8.0.432\\bin\\javaw.exe",
    },
    extraJvmArgs: ["-XX:+UseG1GC", "-XX:+UnlockExperimentalVMOptions"],
  },
  console: { showOnLaunch: false, showOnError: true, autoClose: false, maxLines: 5000 },
  network: { maxConcurrentDownloads: 8, requestTimeoutSecs: 30, retryLimit: 3 },
  proxy: { kind: "none", host: null, port: null, username: null, passwordSecretKey: null, passToJvm: false },
  updates: {
    autoCheck: true,
    checkIntervalHours: 24,
    includePrerelease: false,
    skippedVersion: null,
    lastCheckedAtUtc: null,
  },
  backups: {
    autoBackupBeforeModpackUpdate: true,
    autoBackupBeforeVersionChange: true,
    maxSnapshotsPerInstance: 5,
    maxWorldBackupsPerWorld: 10,
    maxTotalSizeMb: null,
    includeSavesInAutoBackup: false,
  },
  storage: {
    baseDir: null,
    instancesDir: null,
    librariesDir: null,
    assetsDir: null,
    javaDir: null,
    backupsDir: null,
  },
};

let mockAccounts: Account_Serialize[] = [
  {
    id: "8667ba71b85a4004af54457a9734eed7",
    kind: "msa",
    username: "Daniel_BR",
    active: true,
    state: "online",
    ownsMinecraft: true,
    canPlayMinecraft: true,
    skinPath: null,
    skinVariant: "classic",
    capes: [
      {
        id: "cape-migrator",
        alias: "Migrator",
        url: "https://textures.minecraft.net/texture/migrator",
        active: true,
        texturePath: null,
      },
      {
        id: "cape-cherry",
        alias: "Cherry Blossom",
        url: "https://textures.minecraft.net/texture/cherry",
        active: false,
        texturePath: null,
      },
      {
        id: "cape-15th",
        alias: "15th Anniversary",
        url: "https://textures.minecraft.net/texture/15th",
        active: false,
        texturePath: null,
      },
    ],
    activeCapeId: "cape-migrator",
    lastError: null,
  },
  {
    id: "1c7d8a3f90b13b2f8d4e1190aa77bc12",
    kind: "offline",
    username: "OnyxDev_Local",
    active: false,
    state: "offline",
    ownsMinecraft: false,
    canPlayMinecraft: true,
    skinPath: null,
    skinVariant: "slim",
    capes: [],
    activeCapeId: null,
    lastError: null,
  },
];

function makeMockSkinDataBase64(primary: string, accent: string, hair: string): string {
  if (typeof document === "undefined") return "";
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 64;
  const ctx = c.getContext("2d");
  if (!ctx) return "";
  ctx.fillStyle = "#E8BE96";
  ctx.fillRect(0, 8, 32, 8);
  ctx.fillRect(8, 0, 16, 8);
  ctx.fillStyle = hair;
  ctx.fillRect(8, 0, 8, 8);
  ctx.fillRect(8, 8, 8, 2);
  ctx.fillRect(0, 8, 8, 4);
  ctx.fillRect(16, 8, 16, 5);
  ctx.fillStyle = "#18181F";
  ctx.fillRect(9, 11, 2, 2);
  ctx.fillRect(13, 11, 2, 2);
  ctx.fillStyle = primary;
  ctx.fillRect(16, 16, 24, 16);
  ctx.fillStyle = accent;
  ctx.fillRect(20, 22, 8, 3);
  ctx.fillStyle = primary;
  ctx.fillRect(40, 16, 16, 16);
  ctx.fillRect(32, 48, 16, 16);
  ctx.fillStyle = "#222533";
  ctx.fillRect(0, 16, 16, 16);
  ctx.fillRect(16, 48, 16, 16);
  return c.toDataURL("image/png").replace(/^data:image\/png;base64,/, "");
}

function makeMockCapeBase64(bg: string, stripe: string): string {
  if (typeof document === "undefined") return "";
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 32;
  const ctx = c.getContext("2d");
  if (!ctx) return "";
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, 22, 17);
  ctx.fillStyle = stripe;
  ctx.fillRect(3, 4, 6, 10);
  return c.toDataURL("image/png").replace(/^data:image\/png;base64,/, "");
}

function makeMockAvatarSvgBase64(hair: string, eye: string): string {
  if (typeof document === "undefined") return "";
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 64;
  const ctx = c.getContext("2d");
  if (!ctx) return "";
  ctx.fillStyle = "#E8BE96";
  ctx.fillRect(0, 0, 64, 64);
  ctx.fillStyle = hair;
  ctx.fillRect(0, 0, 64, 18);
  ctx.fillStyle = eye;
  ctx.fillRect(12, 28, 12, 10);
  ctx.fillRect(40, 28, 12, 10);
  ctx.fillStyle = "#C4926B";
  ctx.fillRect(22, 46, 20, 6);
  return c.toDataURL("image/png").replace(/^data:image\/png;base64,/, "");
}

function makeMockFrontSvgBase64(primary: string, accent: string, hair: string): string {
  if (typeof document === "undefined") return "";
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 128;
  const ctx = c.getContext("2d");
  if (!ctx) return "";
  ctx.fillStyle = "#E8BE96";
  ctx.fillRect(16, 4, 32, 32);
  ctx.fillStyle = hair;
  ctx.fillRect(16, 4, 32, 10);
  ctx.fillStyle = "#18181F";
  ctx.fillRect(22, 18, 6, 5);
  ctx.fillRect(36, 18, 6, 5);
  ctx.fillStyle = primary;
  ctx.fillRect(16, 36, 32, 44);
  ctx.fillRect(4, 36, 12, 44);
  ctx.fillRect(48, 36, 12, 44);
  ctx.fillStyle = accent;
  ctx.fillRect(16, 48, 32, 8);
  ctx.fillStyle = "#222533";
  ctx.fillRect(16, 80, 15, 44);
  ctx.fillRect(33, 80, 15, 44);
  return c.toDataURL("image/png").replace(/^data:image\/png;base64,/, "");
}

let mockSkinLibrary: LocalSkinEntry[] = [
  {
    id: "skin_onyx_knight",
    name: "Onyx Knight",
    variant: "classic",
    filePath: "C:\\Users\\Daniel\\AppData\\Roaming\\OnyxLauncher\\skins\\library\\skin_onyx_knight.png",
    sha256: "a1b2c3d4e5f6",
    convertedFromLegacy: false,
    createdAtUtc: new Date(Date.now() - 86400 * 1000 * 5).toISOString(),
    avatarBase64: makeMockAvatarSvgBase64("#1F202B", "#E0A958"),
    previewFrontBase64: makeMockFrontSvgBase64("#1E202B", "#E0A958", "#1F202B"),
  },
  {
    id: "skin_sardonyx_mage",
    name: "Sardonyx Mage",
    variant: "slim",
    filePath: "C:\\Users\\Daniel\\AppData\\Roaming\\OnyxLauncher\\skins\\library\\skin_sardonyx_mage.png",
    sha256: "f6e5d4c3b2a1",
    convertedFromLegacy: false,
    createdAtUtc: new Date(Date.now() - 86400 * 1000 * 2).toISOString(),
    avatarBase64: makeMockAvatarSvgBase64("#3B2418", "#38BDF8"),
    previewFrontBase64: makeMockFrontSvgBase64("#2B223B", "#38BDF8", "#3B2418"),
  },
];

const mockAccountSkinPalette: Record<string, { primary: string; accent: string; hair: string }> = {
  "8667ba71b85a4004af54457a9734eed7": { primary: "#1E202B", accent: "#E0A958", hair: "#1F202B" },
  "1c7d8a3f90b13b2f8d4e1190aa77bc12": { primary: "#2B223B", accent: "#38BDF8", hair: "#3B2418" },
};

let mockGroups: InstanceGroup[] = [
  { id: "grp_fav", name: "Favoritos", collapsed: false, order: 0 },
  { id: "grp_modpacks", name: "Modpacks", collapsed: false, order: 1 },
  { id: "grp_labs", name: "Testes", collapsed: false, order: 2 },
];

let mockInstances: (InstanceManifest_Serialize & { runState: InstanceRunState })[] = [
  {
    schemaVersion: 1,
    id: "01JONYX001SURVIVAL1214",
    name: "Survival SMP 1.21",
    iconKey: "crystal",
    notes: "Servidor survival principal com Sodium, Iris e otimizacoes de performance.",
    groupId: "grp_fav",
    minecraftVersion: "1.21.4",
    loader: "fabric",
    loaderVersion: "0.16.10",
    components: [
      { uid: "net.minecraft", version: "1.21.4", dependencyOnly: false, disabled: false },
      { uid: "net.fabricmc.fabric-loader", version: "0.16.10", dependencyOnly: false, disabled: false },
    ],
    overrides: {
      memory: null,
      window: null,
      javaPath: null,
      ignoreJavaCompatibility: null,
      jvmArgs: null,
      env: null,
      preLaunchCommand: null,
      postExitCommand: null,
      accountId: null,
      globalDataPacksEnabled: null,
      globalDataPacksPath: null,
    },
    createdAtUtc: new Date(Date.now() - 86400 * 1000 * 42).toISOString(),
    lastLaunchedAtUtc: new Date(Date.now() - 1000 * 60 * 18).toISOString(),
    totalPlaytimeSecs: 512280,
    managedPack: null,
    runState: "idle",
  },
  {
    schemaVersion: 1,
    id: "01JONYX002CREATEASTRAL",
    name: "Create: Astral Forge",
    iconKey: "gear",
    notes: "Automacao com Create + NeoForge e 6 GB de heap dedicados.",
    groupId: "grp_modpacks",
    minecraftVersion: "1.21.1",
    loader: "neoForge",
    loaderVersion: "21.1.92",
    components: [
      { uid: "net.minecraft", version: "1.21.1", dependencyOnly: false, disabled: false },
      { uid: "net.neoforged", version: "21.1.92", dependencyOnly: false, disabled: false },
    ],
    overrides: {
      memory: { minMb: 2048, maxMb: 6144 },
      window: null,
      javaPath: null,
      ignoreJavaCompatibility: null,
      jvmArgs: ["-XX:+UseZGC"],
      env: null,
      preLaunchCommand: null,
      postExitCommand: null,
      accountId: null,
      globalDataPacksEnabled: null,
      globalDataPacksPath: null,
    },
    createdAtUtc: new Date(Date.now() - 86400 * 1000 * 24).toISOString(),
    lastLaunchedAtUtc: new Date(Date.now() - 86400 * 1000 * 2).toISOString(),
    totalPlaytimeSecs: 320640,
    managedPack: {
      provider: "modrinth",
      projectId: "fabulously-optimized",
      versionId: "mp-fo-6.1.0",
      name: "Create: Astral Forge",
      versionNumber: "2.4.0",
      summary: "Automacao com Create + NeoForge e otimizacoes de performance.",
    },
    runState: "idle",
  },
  {
    schemaVersion: 1,
    id: "01JONYX003PVPCLASSIC89",
    name: "PvP Classic Arena",
    iconKey: "sword",
    notes: "Instancia leve 1.8.9 com Java 8 dedicado.",
    groupId: "grp_fav",
    minecraftVersion: "1.8.9",
    loader: "vanilla",
    loaderVersion: null,
    components: [{ uid: "net.minecraft", version: "1.8.9", dependencyOnly: false, disabled: false }],
    overrides: {
      memory: { minMb: 512, maxMb: 2048 },
      window: null,
      javaPath: "C:\\Program Files\\Eclipse Adoptium\\jre-8.0.432\\bin\\javaw.exe",
      ignoreJavaCompatibility: null,
      jvmArgs: null,
      env: null,
      preLaunchCommand: null,
      postExitCommand: null,
      accountId: null,
      globalDataPacksEnabled: null,
      globalDataPacksPath: null,
    },
    createdAtUtc: new Date(Date.now() - 86400 * 1000 * 120).toISOString(),
    lastLaunchedAtUtc: new Date(Date.now() - 86400 * 1000 * 1).toISOString(),
    totalPlaytimeSecs: 1118700,
    managedPack: null,
    runState: "idle",
  },
  {
    schemaVersion: 1,
    id: "01JONYX004REDSTONELAB",
    name: "Snapshot Redstone Lab",
    iconKey: "spark",
    notes: "Laboratorio de snapshots experimentais.",
    groupId: "grp_labs",
    minecraftVersion: "25w08a",
    loader: "quilt",
    loaderVersion: "0.27.1",
    components: [{ uid: "net.minecraft", version: "25w08a", dependencyOnly: false, disabled: false }],
    overrides: {
      memory: null,
      window: null,
      javaPath: null,
      ignoreJavaCompatibility: null,
      jvmArgs: null,
      env: null,
      preLaunchCommand: null,
      postExitCommand: null,
      accountId: null,
      globalDataPacksEnabled: null,
      globalDataPacksPath: null,
    },
    createdAtUtc: new Date(Date.now() - 86400 * 1000 * 6).toISOString(),
    lastLaunchedAtUtc: new Date(Date.now() - 86400 * 1000 * 4).toISOString(),
    totalPlaytimeSecs: 41520,
    managedPack: null,
    runState: "crashed",
  },
];

let mockJavas: JavaInstallation[] = [
  {
    path: "C:\\Program Files\\Eclipse Adoptium\\jdk-21.0.5\\bin\\javaw.exe",
    version: "21.0.5+11-LTS",
    major: 21,
    vendor: "Eclipse Temurin",
    arch: "x64",
    source: "managed",
    isValid: true,
  },
  {
    path: "C:\\Program Files\\Eclipse Adoptium\\jdk-17.0.13\\bin\\javaw.exe",
    version: "17.0.13+11-LTS",
    major: 17,
    vendor: "Eclipse Temurin",
    arch: "x64",
    source: "registry",
    isValid: true,
  },
  {
    path: "C:\\Program Files\\Eclipse Adoptium\\jre-8.0.432\\bin\\javaw.exe",
    version: "1.8.0_432",
    major: 8,
    vendor: "Eclipse Temurin",
    arch: "x64",
    source: "managed",
    isValid: true,
  },
];

const mockInstalledMods: Record<string, InstalledMod_Serialize[]> = {
  "01JONYX001SURVIVAL1214": [
    {
      id: "mod_1",
      instanceId: "01JONYX001SURVIVAL1214",
      provider: "modrinth",
      projectId: "AANobbMI",
      versionId: "v_sodium_065",
      name: "Sodium",
      version: "0.6.5+mc1.21.4",
      fileName: "sodium-fabric-0.6.5+mc1.21.4.jar",
      sha512: "9f82ab10c2391...",
      enabled: true,
      installedAtUtc: new Date(Date.now() - 86400 * 1000 * 10).toISOString(),
      iconBase64: null,
    },
    {
      id: "mod_2",
      instanceId: "01JONYX001SURVIVAL1214",
      provider: "modrinth",
      projectId: "YL57xq9U",
      versionId: "v_iris_184",
      name: "Iris Shaders",
      version: "1.8.4+mc1.21.4",
      fileName: "iris-fabric-1.8.4+mc1.21.4.jar",
      sha512: "3d72fa11e4092...",
      enabled: true,
      installedAtUtc: new Date(Date.now() - 86400 * 1000 * 9).toISOString(),
      iconBase64: null,
    },
    {
      id: "mod_3",
      instanceId: "01JONYX001SURVIVAL1214",
      provider: "modrinth",
      projectId: "gvQqBUqZ",
      versionId: "v_lithium_0147",
      name: "Lithium",
      version: "0.14.7+mc1.21.4",
      fileName: "lithium-fabric-0.14.7+mc1.21.4.jar",
      sha512: "7c11bc99a8124...",
      enabled: true,
      installedAtUtc: new Date(Date.now() - 86400 * 1000 * 7).toISOString(),
      iconBase64: null,
    },
    {
      id: "mod_4",
      instanceId: "01JONYX001SURVIVAL1214",
      provider: "modrinth",
      projectId: "mOgUt4GM",
      versionId: "v_modmenu_130",
      name: "Mod Menu",
      version: "13.0.0",
      fileName: "modmenu-13.0.0.jar",
      sha512: "4a90de51b7710...",
      enabled: false,
      installedAtUtc: new Date(Date.now() - 86400 * 1000 * 3).toISOString(),
      iconBase64: null,
    },
    {
      id: "mod_5",
      instanceId: "01JONYX001SURVIVAL1214",
      provider: "local",
      projectId: null,
      versionId: null,
      name: "CustomTweaks Local",
      version: "1.0.0-custom",
      fileName: "CustomTweaks-local-1.0.0.jar",
      sha512: "00112233445566778899aabbccddeeff",
      enabled: true,
      installedAtUtc: new Date(Date.now() - 86400 * 1000 * 1).toISOString(),
      iconBase64: null,
    },
  ],
};

const mockLogsByInstance: Record<string, LogEntry_Serialize[]> = {
  "01JONYX004REDSTONELAB": [
    {
      seq: 1,
      timestampUtc: new Date(Date.now() - 60000).toISOString(),
      level: "launcher",
      thread: "onyx-core",
      logger: "launch",
      message: "Preparing launch pipeline for Snapshot Redstone Lab (25w08a / Quilt 0.27.1)",
    },
    {
      seq: 2,
      timestampUtc: new Date(Date.now() - 58000).toISOString(),
      level: "info",
      thread: "main",
      logger: "QuiltLoader",
      message: "Loading 12 mods on Java 21.0.5 x64 (-Xms1024M -Xmx4096M)",
    },
    {
      seq: 3,
      timestampUtc: new Date(Date.now() - 56000).toISOString(),
      level: "warn",
      thread: "Render thread",
      logger: "Mixin",
      message: "Experimental snapshot mapping mismatch detected in chunk renderer",
    },
    {
      seq: 4,
      timestampUtc: new Date(Date.now() - 55000).toISOString(),
      level: "fatal",
      thread: "Render thread",
      logger: "Minecraft",
      message: "Uncaught exception: java.lang.NoSuchMethodError in Quilt snapshot hook (exit code -1)",
    },
  ],
};

const mockCatalog = [
  {
    projectId: "AANobbMI",
    slug: "sodium",
    title: "Sodium",
    description: "Modern rendering engine and client-side optimization mod for Minecraft.",
    iconUrl: null,
    author: "jellysquid3",
    downloads: 42800000,
    categories: ["optimization", "performance"],
  },
  {
    projectId: "YL57xq9U",
    slug: "iris",
    title: "Iris Shaders",
    description: "A modern shaders mod for Minecraft intended to be compatible with existing OptiFine shader packs.",
    iconUrl: null,
    author: "coderbot",
    downloads: 28100000,
    categories: ["graphics", "shaders"],
  },
  {
    projectId: "gvQqBUqZ",
    slug: "lithium",
    title: "Lithium",
    description: "No-compromises game logic and server optimization mod that improves tick time without altering vanilla mechanics.",
    iconUrl: null,
    author: "jellysquid3",
    downloads: 31400000,
    categories: ["optimization", "server"],
  },
  {
    projectId: "P7dR8mSH",
    slug: "fabric-api",
    title: "Fabric API",
    description: "Lightweight and modular API providing common hooks and intercompatibility measures utilized by Fabric mods.",
    iconUrl: null,
    author: "modmuss50",
    downloads: 89400000,
    categories: ["library"],
  },
  {
    projectId: "uCdwusMi",
    slug: "distant-horizons",
    title: "Distant Horizons",
    description: "Level-of-detail rendering system that lets you see further without destroying frame rates.",
    iconUrl: null,
    author: "James_Seibel",
    downloads: 9600000,
    categories: ["worldgen", "graphics"],
  },
  {
    projectId: "LNytGWDc",
    slug: "create",
    title: "Create",
    description: "Aesthetic kinetic machinery, contraptions, trains, and industrial automation.",
    iconUrl: null,
    author: "simibubi",
    downloads: 36200000,
    categories: ["technology", "decoration"],
  },
];

function delay(ms: number) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function toSummary(inst: InstanceManifest_Serialize & { runState: InstanceRunState }): InstanceSummary_Serialize {
  return {
    id: inst.id,
    name: inst.name,
    iconKey: inst.iconKey,
    groupId: inst.groupId,
    minecraftVersion: inst.minecraftVersion,
    loader: inst.loader,
    loaderVersion: inst.loaderVersion,
    lastLaunchedAtUtc: inst.lastLaunchedAtUtc,
    totalPlaytimeSecs: inst.totalPlaytimeSecs,
    runState: inst.runState,
    managedPack: inst.managedPack,
  };
}

export const api = {
  async getAppInfo(): Promise<AppInfo> {
    if (isTauriRuntime()) return commands.getAppInfo();
    return { name: "Onyx Launcher", coreVersion: "0.1.0-preview" };
  },

  async openExternalUrl(url: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.openExternalUrl(url);
      return;
    }
    window.open(url, "_blank", "noopener,noreferrer");
  },

  async settingsGet(): Promise<GlobalSettings_Serialize> {
    if (isTauriRuntime()) return commands.settingsGet();
    return structuredClone(mockSettings);
  },

  async settingsUpdate(settings: GlobalSettings_Deserialize): Promise<GlobalSettings_Serialize> {
    if (isTauriRuntime()) return commands.settingsUpdate(settings);
    mockSettings = {
      ...settings,
      theme: settings.theme ?? mockSettings.theme,
      java: { ...settings.java, defaultPath: settings.java.defaultPath ?? null },
      proxy: {
        kind: settings.proxy.kind,
        host: settings.proxy.host ?? null,
        port: settings.proxy.port ?? null,
        username: settings.proxy.username ?? null,
        passwordSecretKey: settings.proxy.passwordSecretKey ?? null,
        passToJvm: settings.proxy.passToJvm,
      },
      updates: settings.updates
        ? {
            autoCheck: settings.updates.autoCheck,
            checkIntervalHours: settings.updates.checkIntervalHours,
            includePrerelease: settings.updates.includePrerelease,
            skippedVersion: settings.updates.skippedVersion ?? null,
            lastCheckedAtUtc: settings.updates.lastCheckedAtUtc ?? null,
          }
        : mockSettings.updates,
      backups: settings.backups
        ? {
            autoBackupBeforeModpackUpdate: settings.backups.autoBackupBeforeModpackUpdate,
            autoBackupBeforeVersionChange: settings.backups.autoBackupBeforeVersionChange,
            maxSnapshotsPerInstance: settings.backups.maxSnapshotsPerInstance,
            maxWorldBackupsPerWorld: settings.backups.maxWorldBackupsPerWorld,
            maxTotalSizeMb: settings.backups.maxTotalSizeMb ?? null,
            includeSavesInAutoBackup: settings.backups.includeSavesInAutoBackup,
          }
        : mockSettings.backups,
      storage: settings.storage
        ? {
            baseDir: settings.storage.baseDir ?? null,
            instancesDir: settings.storage.instancesDir ?? null,
            librariesDir: settings.storage.librariesDir ?? null,
            assetsDir: settings.storage.assetsDir ?? null,
            javaDir: settings.storage.javaDir ?? null,
            backupsDir: settings.storage.backupsDir ?? null,
          }
        : mockSettings.storage,
    };
    return structuredClone(mockSettings);
  },

  async storageGetUsage(): Promise<StorageUsageReport> {
    if (isTauriRuntime()) return commands.storageGetUsage();
    return {
      dataDir: "%APPDATA%\\OnyxLauncher",
      totalSizeBytes: 1_842_000_000,
      categories: [
        { kind: "instances", label: "Instancias", path: "instances", sizeBytes: 980_000_000, filesCount: 420, cleanableBytes: 0 },
        { kind: "assets", label: "Assets do Minecraft", path: "assets", sizeBytes: 420_000_000, filesCount: 3100, cleanableBytes: 0 },
        { kind: "java", label: "Runtimes Java", path: "java", sizeBytes: 260_000_000, filesCount: 680, cleanableBytes: 110_000_000 },
        { kind: "libraries", label: "Bibliotecas", path: "libraries", sizeBytes: 120_000_000, filesCount: 290, cleanableBytes: 0 },
        { kind: "updates", label: "Instaladores de Update", path: "updates", sizeBytes: 42_000_000, filesCount: 2, cleanableBytes: 42_000_000 },
        { kind: "skins", label: "Skins e Cache Online", path: "skins", sizeBytes: 14_000_000, filesCount: 38, cleanableBytes: 12_000_000 },
        { kind: "database", label: "Banco SQLite / Cache HTTP", path: "onyx.db", sizeBytes: 6_000_000, filesCount: 3, cleanableBytes: 0 },
      ],
      httpCacheTotalEntries: 184,
      httpCacheExpiredEntries: 42,
      unusedJavaRuntimes: [
        { major: 8, folderName: "temurin-8", path: "java\\temurin-8", sizeBytes: 110_000_000 },
      ],
    };
  },

  async storageCleanup(target: StorageCleanupTarget): Promise<StorageCleanupResult> {
    if (isTauriRuntime()) return commands.storageCleanup(target);
    return {
      target,
      removedItems: target === "httpCache" ? 42 : 1,
      freedBytes: target === "unusedJava" ? 110_000_000 : target === "updates" ? 42_000_000 : 12_000_000,
    };
  },

  async storageGetResolvedPaths(): Promise<ResolvedStoragePaths_Serialize> {
    if (isTauriRuntime()) return commands.storageGetResolvedPaths();
    const root = "%APPDATA%\\OnyxLauncher";
    const s = mockSettings.storage;
    const base = s.baseDir?.trim() || null;
    const resolve = (explicit: string | null, sub: string) => {
      if (explicit?.trim()) return { path: explicit.trim(), source: "custom" as const };
      if (base) return { path: `${base}\\${sub}`, source: "baseDir" as const };
      return { path: `${root}\\${sub}`, source: "default" as const };
    };
    return {
      dataDir: root,
      configured: structuredClone(s),
      entries: [
        { kind: "instances", ...resolve(s.instancesDir, "instances") },
        { kind: "libraries", ...resolve(s.librariesDir, "libraries") },
        { kind: "assets", ...resolve(s.assetsDir, "assets") },
        { kind: "java", ...resolve(s.javaDir, "java") },
        { kind: "backups", ...resolve(s.backupsDir, "backups") },
      ],
    };
  },

  async storageUpdatePaths(
    input: UpdateStoragePathsInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<UpdateStoragePathsResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (ev) => onProgress({ ...ev, bytesPerSec: ev.bytesPerSec ?? null });
      return commands.storageUpdatePaths(input, taskId, ch);
    }
    mockSettings = {
      ...mockSettings,
      storage: {
        baseDir: input.storage.baseDir ?? null,
        instancesDir: input.storage.instancesDir ?? null,
        librariesDir: input.storage.librariesDir ?? null,
        assetsDir: input.storage.assetsDir ?? null,
        javaDir: input.storage.javaDir ?? null,
        backupsDir: input.storage.backupsDir ?? null,
      },
    };
    const resolved = await api.storageGetResolvedPaths();
    onProgress({
      taskId,
      kind: "storage_migrate",
      step: "done",
      current: 1,
      total: 1,
      bytesPerSec: null,
      message: "Locais de armazenamento atualizados",
      state: "succeeded",
    });
    return {
      settings: structuredClone(mockSettings),
      resolved,
      moved: [],
    };
  },

  async authListAccounts(): Promise<Account_Serialize[]> {
    if (isTauriRuntime()) return commands.authListAccounts();
    return structuredClone(mockAccounts);
  },

  async authSetActiveAccount(accountId: string): Promise<Account_Serialize> {
    if (isTauriRuntime()) return commands.authSetActiveAccount(accountId);
    let target: Account_Serialize | undefined;
    mockAccounts = mockAccounts.map((acc) => {
      const active = acc.id === accountId;
      const updated = { ...acc, active };
      if (active) target = updated;
      return updated;
    });
    if (!target) throw { code: "NOT_FOUND", details: { entity: "Account", id: accountId } };
    return structuredClone(target);
  },

  async authRemoveAccount(accountId: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.authRemoveAccount(accountId);
      return;
    }
    mockAccounts = mockAccounts.filter((a) => a.id !== accountId);
    if (mockAccounts.length > 0 && !mockAccounts.some((a) => a.active)) {
      mockAccounts[0].active = true;
    }
  },

  async authAddOfflineAccount(username: string): Promise<Account_Serialize> {
    if (isTauriRuntime()) return commands.authAddOfflineAccount(username);
    const trimmed = username.trim();
    if (trimmed.length < 3 || trimmed.length > 16 || !/^[a-zA-Z0-9_]+$/.test(trimmed)) {
      throw {
        code: "VALIDATION",
        details: { field: "username", message: "Use 3 a 16 caracteres (letras, numeros e underline)." },
      };
    }
    const created: Account_Serialize = {
      id: `off_${Date.now().toString(16)}`,
      kind: "offline",
      username: trimmed,
      active: mockAccounts.length === 0,
      state: "offline",
      ownsMinecraft: false,
      canPlayMinecraft: true,
      skinPath: null,
      skinVariant: "classic",
      capes: [],
      activeCapeId: null,
      lastError: null,
    };
    mockAccounts = [...mockAccounts, created];
    return structuredClone(created);
  },

  async authLoginMsaLoopback(taskId: string): Promise<Account_Serialize> {
    if (isTauriRuntime()) return commands.authLoginMsaLoopback(taskId);
    await delay(900);
    if (cancelledTasks.has(taskId)) throw { code: "CANCELLED" };
    throw {
      code: "AUTH",
      details: {
        kind: { type: "offlineFallback" },
        message: "Login OAuth loopback requer o runtime desktop Tauri (execute via bun run tauri dev).",
      },
    };
  },

  async authLoginMsaDeviceCode(
    taskId: string,
    onCode: (challenge: DeviceCodeChallenge) => void,
  ): Promise<Account_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<DeviceCodeChallenge>();
      ch.onmessage = onCode;
      return commands.authLoginMsaDeviceCode(taskId, ch);
    }
    onCode({
      userCode: "ONYX-4829",
      verificationUri: "https://microsoft.com/link",
      expiresAtUtc: new Date(Date.now() + 900_000).toISOString(),
      intervalSecs: 5,
    });
    await delay(1400);
    if (cancelledTasks.has(taskId)) throw { code: "CANCELLED" };
    throw {
      code: "AUTH",
      details: {
        kind: { type: "deviceCodeExpired" },
        message: "Preview web: execute no aplicativo Tauri para autenticar com a Microsoft.",
      },
    };
  },

  async authRefreshAccount(accountId: string): Promise<Account_Serialize> {
    if (isTauriRuntime()) return commands.authRefreshAccount(accountId);
    const acc = mockAccounts.find((a) => a.id === accountId);
    if (!acc) throw { code: "NOT_FOUND", details: { entity: "Account", id: accountId } };
    await delay(300);
    return structuredClone(acc);
  },

  async metaListMinecraftVersions(includeSnapshots: boolean): Promise<MinecraftVersionSummary[]> {
    if (isTauriRuntime()) return commands.metaListMinecraftVersions(includeSnapshots);
    const base: MinecraftVersionSummary[] = [
      { id: "1.21.4", releaseType: "release", releaseTimeUtc: "2024-12-03T12:00:00Z", recommended: true },
      { id: "1.21.1", releaseType: "release", releaseTimeUtc: "2024-08-08T12:00:00Z", recommended: false },
      { id: "1.20.4", releaseType: "release", releaseTimeUtc: "2023-12-07T12:00:00Z", recommended: false },
      { id: "1.20.1", releaseType: "release", releaseTimeUtc: "2023-06-12T12:00:00Z", recommended: false },
      { id: "1.19.4", releaseType: "release", releaseTimeUtc: "2023-03-14T12:00:00Z", recommended: false },
      { id: "1.16.5", releaseType: "release", releaseTimeUtc: "2021-01-15T12:00:00Z", recommended: false },
      { id: "1.12.2", releaseType: "release", releaseTimeUtc: "2017-09-18T12:00:00Z", recommended: false },
      { id: "1.8.9", releaseType: "release", releaseTimeUtc: "2015-12-09T12:00:00Z", recommended: false },
    ];
    if (includeSnapshots) {
      base.unshift({ id: "25w08a", releaseType: "snapshot", releaseTimeUtc: "2025-02-19T12:00:00Z", recommended: false });
    }
    return base;
  },

  async metaListLoaderVersions(loader: LoaderKind, minecraftVersion: string): Promise<LoaderVersionSummary[]> {
    if (isTauriRuntime()) return commands.metaListLoaderVersions(loader, minecraftVersion);
    if (loader === "vanilla") return [];
    if (loader === "fabric") {
      return [
        { loader, version: "0.16.10", stable: true, recommended: true },
        { loader, version: "0.16.9", stable: true, recommended: false },
      ];
    }
    if (loader === "neoForge") {
      return [
        { loader, version: "21.1.92", stable: true, recommended: true },
        { loader, version: "21.1.85", stable: true, recommended: false },
      ];
    }
    if (loader === "quilt") {
      return [{ loader, version: "0.27.1", stable: true, recommended: true }];
    }
    return [{ loader, version: `${minecraftVersion}-47.3.0`, stable: true, recommended: true }];
  },

  async javaDetectAll(): Promise<JavaInstallation[]> {
    if (isTauriRuntime()) return commands.javaDetectAll();
    await delay(200);
    return structuredClone(mockJavas);
  },

  async javaValidatePath(path: string): Promise<JavaInstallation> {
    if (isTauriRuntime()) return commands.javaValidatePath(path);
    const trimmed = path.trim();
    if (!trimmed.toLowerCase().endsWith("java.exe") && !trimmed.toLowerCase().endsWith("javaw.exe")) {
      throw {
        code: "JAVA",
        details: { kind: { type: "invalidBinary" }, message: "Informe o caminho completo para java.exe ou javaw.exe." },
      };
    }
    const added: JavaInstallation = {
      path: trimmed,
      version: "21.0.6",
      major: 21,
      vendor: "Custom Runtime",
      arch: "x64",
      source: "custom",
      isValid: true,
    };
    mockJavas = [added, ...mockJavas.filter((j) => j.path !== trimmed)];
    return added;
  },

  async javaInstallRuntime(
    major: number,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<JavaInstallation> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (ev) => onProgress({ ...ev, bytesPerSec: ev.bytesPerSec ?? null });
      return commands.javaInstallRuntime(major, taskId, ch);
    }
    for (let p = 20; p <= 100; p += 20) {
      if (cancelledTasks.has(taskId)) throw { code: "CANCELLED" };
      onProgress({
        taskId,
        kind: "java_install",
        step: p < 80 ? "downloading" : "extracting",
        current: p,
        total: 100,
        bytesPerSec: 18_400_000,
        message: p < 80 ? `Baixando Eclipse Temurin ${major}...` : `Extraindo runtime Java ${major}...`,
        state: p === 100 ? "succeeded" : "running",
      });
      await delay(220);
    }
    const inst: JavaInstallation = {
      path: `C:\\Users\\Onyx\\AppData\\Roaming\\OnyxLauncher\\java\\temurin-${major}\\bin\\javaw.exe`,
      version: `${major}.0.6+7-LTS`,
      major,
      vendor: "Eclipse Temurin",
      arch: "x64",
      source: "managed",
      isValid: true,
    };
    mockJavas = [inst, ...mockJavas.filter((j) => j.path !== inst.path)];
    return inst;
  },

  async instanceList(): Promise<InstanceSummary_Serialize[]> {
    if (isTauriRuntime()) return commands.instanceList();
    return mockInstances.map(toSummary);
  },

  async instanceGet(id: string): Promise<InstanceManifest_Serialize> {
    if (isTauriRuntime()) return commands.instanceGet(id);
    const found = mockInstances.find((i) => i.id === id);
    if (!found) throw { code: "NOT_FOUND", details: { entity: "Instance", id } };
    const { runState: _r, ...manifest } = found;
    return structuredClone(manifest);
  },

  async instanceCreate(input: CreateInstanceInput_Deserialize): Promise<InstanceManifest_Serialize> {
    if (isTauriRuntime()) return commands.instanceCreate(input);
    const name = input.name.trim();
    if (!name) {
      throw { code: "VALIDATION", details: { field: "name", message: "Informe um nome para a instancia." } };
    }
    const created: InstanceManifest_Serialize & { runState: InstanceRunState } = {
      schemaVersion: 1,
      id: `01JONYX${Date.now().toString(36).toUpperCase()}`,
      name,
      iconKey: input.iconKey ?? "crystal",
      notes: input.notes ?? "",
      groupId: input.groupId ?? null,
      minecraftVersion: input.minecraftVersion,
      loader: input.loader,
      loaderVersion: input.loaderVersion ?? null,
      components: [{ uid: "net.minecraft", version: input.minecraftVersion, dependencyOnly: false, disabled: false }],
      overrides: {
        memory: null,
        window: null,
        javaPath: null,
        ignoreJavaCompatibility: null,
        jvmArgs: null,
        env: null,
        preLaunchCommand: null,
        postExitCommand: null,
        accountId: null,
        globalDataPacksEnabled: null,
        globalDataPacksPath: null,
      },
      createdAtUtc: new Date().toISOString(),
      lastLaunchedAtUtc: null,
      totalPlaytimeSecs: 0,
      managedPack: null,
      runState: "idle",
    };
    mockInstances = [created, ...mockInstances];
    const { runState: _r, ...manifest } = created;
    return structuredClone(manifest);
  },

  async instanceUpdate(id: string, patch: UpdateInstanceInput_Deserialize): Promise<InstanceManifest_Serialize> {
    if (isTauriRuntime()) return commands.instanceUpdate(id, patch);
    const idx = mockInstances.findIndex((i) => i.id === id);
    if (idx === -1) throw { code: "NOT_FOUND", details: { entity: "Instance", id } };
    const cur = mockInstances[idx];
    const nextOverrides = patch.overrides
      ? {
          memory: patch.overrides.memory ?? null,
          window: patch.overrides.window ?? null,
          javaPath: patch.overrides.javaPath ?? null,
          ignoreJavaCompatibility: patch.overrides.ignoreJavaCompatibility ?? null,
          jvmArgs: patch.overrides.jvmArgs ?? null,
          env: patch.overrides.env ?? null,
          preLaunchCommand: patch.overrides.preLaunchCommand ?? null,
          postExitCommand: patch.overrides.postExitCommand ?? null,
          accountId: patch.overrides.accountId ?? null,
          globalDataPacksEnabled: patch.overrides.globalDataPacksEnabled ?? null,
          globalDataPacksPath: patch.overrides.globalDataPacksPath ?? null,
        }
      : cur.overrides;

    mockInstances[idx] = {
      ...cur,
      name: patch.name !== undefined && patch.name !== null ? patch.name : cur.name,
      iconKey: patch.iconKey !== undefined && patch.iconKey !== null ? patch.iconKey : cur.iconKey,
      notes: patch.notes !== undefined && patch.notes !== null ? patch.notes : cur.notes,
      groupId: patch.groupId !== undefined ? patch.groupId : cur.groupId,
      overrides: nextOverrides,
    };
    const { runState: _r, ...manifest } = mockInstances[idx];
    return structuredClone(manifest);
  },

  async instanceDelete(id: string, moveToTrash: boolean): Promise<void> {
    if (isTauriRuntime()) {
      await commands.instanceDelete(id, moveToTrash);
      return;
    }
    mockInstances = mockInstances.filter((i) => i.id !== id);
  },

  async instanceOpenFolder(id: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.instanceOpenFolder(id);
      return;
    }
    await delay(120);
  },

  async groupList(): Promise<InstanceGroup[]> {
    if (isTauriRuntime()) return commands.groupList();
    return structuredClone(mockGroups);
  },

  async groupUpsert(group: InstanceGroup): Promise<InstanceGroup> {
    if (isTauriRuntime()) return commands.groupUpsert(group);
    const idx = mockGroups.findIndex((g) => g.id === group.id);
    if (idx >= 0) mockGroups[idx] = group;
    else mockGroups = [...mockGroups, group];
    return structuredClone(group);
  },

  async groupDelete(id: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.groupDelete(id);
      return;
    }
    mockGroups = mockGroups.filter((g) => g.id !== id);
    mockInstances = mockInstances.map((i) => (i.groupId === id ? { ...i, groupId: null } : i));
  },

  async launchInstance(
    req: LaunchRequest_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
    onLogs: (batch: LogEntry_Serialize[]) => void,
  ): Promise<void> {
    if (isTauriRuntime()) {
      const progressCh = new Channel<TaskProgressEvent_Deserialize>();
      progressCh.onmessage = (ev) => onProgress({ ...ev, bytesPerSec: ev.bytesPerSec ?? null });
      const logsCh = new Channel<LogEntry_Deserialize[]>();
      logsCh.onmessage = (batch) =>
        onLogs(batch.map((l) => ({ ...l, thread: l.thread ?? null, logger: l.logger ?? null })));
      await commands.launchInstance(req, taskId, progressCh, logsCh);
      return;
    }

    const inst = mockInstances.find((i) => i.id === req.instanceId);
    if (!inst) throw { code: "NOT_FOUND", details: { entity: "Instance", id: req.instanceId } };

    inst.runState = "preparing";
    emitMockState({ instanceId: inst.id, state: "preparing", crash: null });

    const steps = [
      { step: "resolve_java", current: 25, msg: "Validando runtime Java..." },
      { step: "verify_assets", current: 60, msg: "Verificando bibliotecas e assets..." },
      { step: "extract_natives", current: 90, msg: "Extraindo nativos isolados..." },
    ];

    for (const s of steps) {
      if (cancelledTasks.has(taskId)) {
        inst.runState = "idle";
        emitMockState({ instanceId: inst.id, state: "idle", crash: null });
        throw { code: "CANCELLED" };
      }
      onProgress({
        taskId,
        kind: "launch",
        step: s.step,
        current: s.current,
        total: 100,
        bytesPerSec: 14_200_000,
        message: s.msg,
        state: "running",
      });
      await delay(320);
    }

    inst.runState = "running";
    inst.lastLaunchedAtUtc = new Date().toISOString();
    onProgress({
      taskId,
      kind: "launch",
      step: "running",
      current: 100,
      total: 100,
      bytesPerSec: null,
      message: "Instancia em execucao",
      state: "succeeded",
    });
    emitMockState({ instanceId: inst.id, state: "running", crash: null });

    const initialLogs: LogEntry_Serialize[] = [
      {
        seq: Date.now(),
        timestampUtc: new Date().toISOString(),
        level: "launcher",
        thread: "onyx-core",
        logger: "launch",
        message: `Starting ${inst.name} (MC ${inst.minecraftVersion} / ${inst.loader}) in ${req.mode} mode`,
      },
      {
        seq: Date.now() + 1,
        timestampUtc: new Date().toISOString(),
        level: "info",
        thread: "Render thread",
        logger: "Minecraft",
        message: `Setting user: ${mockAccounts.find((a) => a.active)?.username ?? "Player"} (token redacted)`,
      },
      {
        seq: Date.now() + 2,
        timestampUtc: new Date().toISOString(),
        level: "info",
        thread: "Render thread",
        logger: "RenderSystem",
        message: "OpenGL initialized successfully on LWJGL 3.3.3",
      },
    ];
    mockLogsByInstance[inst.id] = [...(mockLogsByInstance[inst.id] ?? []), ...initialLogs];
    onLogs(initialLogs);

    const timer = window.setInterval(() => {
      if (inst.runState !== "running") {
        window.clearInterval(timer);
        runningTimers.delete(inst.id);
        return;
      }
      const line: LogEntry_Serialize = {
        seq: Date.now(),
        timestampUtc: new Date().toISOString(),
        level: "info",
        thread: "Server thread",
        logger: "IntegratedServer",
        message: "Chunk cache steady (TPS 20.0, heap usage nominal)",
      };
      mockLogsByInstance[inst.id] = [...(mockLogsByInstance[inst.id] ?? []), line];
      onLogs([line]);
    }, 6500);
    runningTimers.set(inst.id, timer);
  },

  async launchKillInstance(instanceId: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.launchKillInstance(instanceId);
      return;
    }
    const inst = mockInstances.find((i) => i.id === instanceId);
    if (!inst) return;
    const timer = runningTimers.get(instanceId);
    if (timer) {
      window.clearInterval(timer);
      runningTimers.delete(instanceId);
    }
    inst.runState = "stopping";
    emitMockState({ instanceId, state: "stopping", crash: null });
    await delay(240);
    inst.runState = "idle";
    emitMockState({ instanceId, state: "idle", crash: null });
  },

  async launchGetRecentLogs(instanceId: string, limit: number): Promise<LogEntry_Serialize[]> {
    if (isTauriRuntime()) return commands.launchGetRecentLogs(instanceId, limit);
    return (mockLogsByInstance[instanceId] ?? []).slice(-limit);
  },

  async launchExportAnonymizedLog(instanceId: string): Promise<string> {
    if (isTauriRuntime()) return commands.launchExportAnonymizedLog(instanceId);
    const lines = mockLogsByInstance[instanceId] ?? [];
    return lines.map((l) => `[${l.timestampUtc}] [${l.level.toUpperCase()}] ${l.message}`).join("\n");
  },

  async taskCancel(taskId: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.taskCancel(taskId);
      return;
    }
    cancelledTasks.add(taskId);
  },

  async contentSearchMods(query: ModSearchQuery_Deserialize): Promise<ModSearchResponse_Serialize> {
    if (isTauriRuntime()) return commands.contentSearchMods(query);
    await delay(140);
    const q = query.query.trim().toLowerCase();
    const cats = query.categories ?? [];
    let hits = mockCatalog.filter((m) => {
      if (
        q &&
        !m.title.toLowerCase().includes(q) &&
        !m.description.toLowerCase().includes(q) &&
        !m.categories.some((c) => c.includes(q))
      ) {
        return false;
      }
      if (cats.length > 0 && !cats.some((c) => m.categories.includes(c))) {
        return false;
      }
      if (query.environment === "server" && (m.slug === "sodium" || m.slug === "iris")) {
        return false;
      }
      if (query.environment === "client" && m.slug === "lithium") {
        return false;
      }
      if (query.openSourceOnly && m.slug === "distant-horizons") {
        return false;
      }
      return true;
    });
    if (query.sort === "downloads") {
      hits = [...hits].sort((a, b) => (b.downloads ?? 0) - (a.downloads ?? 0));
    } else if (query.sort === "newest") {
      hits = [...hits].reverse();
    }
    return { hits, totalHits: hits.length, offset: query.offset, limit: query.limit };
  },

  async contentListCategories(): Promise<ModCategory[]> {
    if (isTauriRuntime()) return commands.contentListCategories();
    return [
      { name: "optimization", iconSvg: "", header: "categories" },
      { name: "graphics", iconSvg: "", header: "categories" },
      { name: "shaders", iconSvg: "", header: "categories" },
      { name: "technology", iconSvg: "", header: "categories" },
      { name: "worldgen", iconSvg: "", header: "categories" },
      { name: "library", iconSvg: "", header: "categories" },
      { name: "decoration", iconSvg: "", header: "categories" },
      { name: "server", iconSvg: "", header: "categories" },
    ];
  },

  async contentGetProject(projectId: string): Promise<ModProjectDetail_Serialize> {
    if (isTauriRuntime()) return commands.contentGetProject(projectId);
    await delay(90);
    const proj = mockCatalog.find((p) => p.projectId === projectId) ?? mockCatalog[0];
    const isClientOnly = proj.slug === "sodium" || proj.slug === "iris";
    return {
      projectId: proj.projectId,
      slug: proj.slug,
      title: proj.title,
      description: proj.description,
      body: `## Sobre ${proj.title}\n\n${proj.description}\n\n### Principais recursos\n- **Alta performance** com sobrecarga minima de CPU e memoria.\n- **Compatibilidade verificada** com as versoes recentes do Minecraft e loaders modernos.\n- Instalacao automatica de dependencias \`required\` via Onyx Core.\n\n### Configuracao recomendada\n\`\`\`json\n{\n  "chunk_builder_threads": 4,\n  "always_defer_chunk_updates": true\n}\n\`\`\`\n\n> Dica: use as setas \`ArrowUp\` / \`ArrowDown\` para navegar pela lista e \`Enter\` para enfileirar o download em segundo plano.`,
      iconUrl: proj.iconUrl,
      categories: proj.categories,
      clientSide: proj.slug === "lithium" ? "optional" : "required",
      serverSide: isClientOnly ? "unsupported" : "required",
      downloads: proj.downloads,
      followers: Math.round((proj.downloads ?? 100000) / 140),
      licenseId: proj.slug === "distant-horizons" ? "ARR" : "MIT",
      licenseUrl: proj.slug === "distant-horizons" ? null : "https://opensource.org/licenses/MIT",
      sourceUrl: `https://github.com/modrinth/${proj.slug}`,
      issuesUrl: `https://github.com/modrinth/${proj.slug}/issues`,
      wikiUrl: `https://wiki.modrinth.com/${proj.slug}`,
      discordUrl: "https://discord.gg/modrinth",
      publishedAtUtc: "2022-05-14T12:00:00Z",
      updatedAtUtc: new Date(Date.now() - 86400 * 1000 * 3).toISOString(),
      gameVersions: ["1.21.4", "1.21.1", "1.20.4", "1.20.1"],
      loaders: ["fabric", "neoforge", "quilt"],
      gallery: [
        {
          url: "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='640' height='360'><rect width='100%25' height='100%25' fill='%2316161D'/><rect x='24' y='24' width='592' height='312' rx='14' fill='%231E1E27' stroke='%23343446'/><text x='50%25' y='48%25' fill='%23E0A958' font-family='sans-serif' font-size='22' font-weight='bold' text-anchor='middle'>Preview Visual</text><text x='50%25' y='58%25' fill='%23A2A2B8' font-family='monospace' font-size='13' text-anchor='middle'>Modrinth Gallery Asset</text></svg>",
          title: `${proj.title} em execucao`,
          description: "Comparativo de renderizacao e taxa de quadros.",
          featured: true,
        },
        {
          url: "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='640' height='360'><rect width='100%25' height='100%25' fill='%23101015'/><rect x='24' y='24' width='592' height='312' rx='14' fill='%2316161D' stroke='%2323232F'/><text x='50%25' y='48%25' fill='%23F3F3F8' font-family='sans-serif' font-size='20' font-weight='bold' text-anchor='middle'>Painel de Opcoes</text><text x='50%25' y='58%25' fill='%236E6E85' font-family='monospace' font-size='13' text-anchor='middle'>Configuracoes integradas</text></svg>",
          title: "Menu de configuracoes",
          description: "Opcoes avancadas integradas ao jogo.",
          featured: false,
        },
      ],
      versionsCount: 42,
    };
  },

  async contentListModVersions(
    projectId: string,
    minecraftVersion: string,
    loader: LoaderKind,
  ): Promise<ModVersionSummary_Serialize[]> {
    if (isTauriRuntime()) return commands.contentListModVersions(projectId, minecraftVersion, loader);
    const proj = mockCatalog.find((p) => p.projectId === projectId);
    const slug = proj?.slug ?? projectId;
    const deps =
      slug === "fabric-api"
        ? []
        : [{ projectId: "P7dR8mSH", versionId: null, dependencyType: "required" }];
    return [
      {
        versionId: `ver_${slug}_latest`,
        projectId,
        versionNumber: `1.4.2+mc${minecraftVersion}`,
        name: `${proj?.title ?? slug} 1.4.2 (${loader})`,
        releaseType: "release",
        datePublishedUtc: new Date(Date.now() - 86400 * 1000 * 5).toISOString(),
        fileName: `${slug}-${loader}-1.4.2+mc${minecraftVersion}.jar`,
        fileSize: 1_840_220,
        sha512: "e3b0c44298fc1c149afbf4c8996fb924",
        changelog: "### Novidades\n- Otimizacoes de renderizacao e correcoes de estabilidade.",
        dependencies: deps,
      },
      {
        versionId: `ver_${slug}_beta`,
        projectId,
        versionNumber: `1.5.0-beta.1+mc${minecraftVersion}`,
        name: `${proj?.title ?? slug} 1.5.0 Beta (${loader})`,
        releaseType: "beta",
        datePublishedUtc: new Date(Date.now() - 86400 * 1000 * 1).toISOString(),
        fileName: `${slug}-${loader}-1.5.0-beta.1+mc${minecraftVersion}.jar`,
        fileSize: 1_912_480,
        sha512: "a1f9c44298fc1c149afbf4c8996fb102",
        changelog: "### Beta\n- Suporte experimental para recursos da versao mais recente.",
        dependencies: deps,
      },
    ];
  },

  async contentInstallLatest(
    instanceId: string,
    projectId: string,
    preferredChannel: ReleaseChannel | null,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<InstallModResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (ev) => onProgress({ ...ev, bytesPerSec: ev.bytesPerSec ?? null });
      return commands.contentInstallLatest(instanceId, projectId, preferredChannel, taskId, ch);
    }
    const proj = mockCatalog.find((p) => p.projectId === projectId);
    const primary = await api.contentInstallMod(
      instanceId,
      `ver_${proj?.slug ?? projectId}_latest`,
      taskId,
      onProgress,
    );
    return { primary, dependencies: [], skippedAlreadyInstalled: [] };
  },

  async contentEnqueueInstall(
    instanceId: string,
    title: string,
    target: ContentInstallTarget_Deserialize,
  ): Promise<ContentQueueItem_Serialize> {
    if (isTauriRuntime()) return commands.contentEnqueueInstall(instanceId, title, target);
    const projectId = target.projectId ?? null;
    const versionId =
      target.kind === "exactVersion" || target.kind === "switchVersion"
        ? target.versionId
        : null;
    const existing = mockQueue.find(
      (q) =>
        q.instanceId === instanceId &&
        (q.status === "queued" || q.status === "resolving" || q.status === "downloading") &&
        ((projectId && q.projectId === projectId) || (versionId && q.versionId === versionId)),
    );
    if (existing) return structuredClone(existing);

    const taskId = `q_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 6)}`;
    const item: ContentQueueItem_Serialize = {
      taskId,
      instanceId,
      projectId,
      versionId,
      title,
      status: "queued",
      current: 0,
      total: 100,
      dependenciesCount: projectId === "P7dR8mSH" ? 0 : 1,
      error: null,
      updatedAtUtc: new Date().toISOString(),
    };
    mockQueue = [item, ...mockQueue];
    emitMockQueue();

    (async () => {
      const update = (patch: Partial<ContentQueueItem_Serialize>) => {
        mockQueue = mockQueue.map((q) =>
          q.taskId === taskId ? { ...q, ...patch, updatedAtUtc: new Date().toISOString() } : q,
        );
        emitMockQueue();
      };
      await delay(220);
      if (cancelledTasks.has(taskId)) {
        update({ status: "cancelled" });
        return;
      }
      update({ status: "resolving", current: 15 });
      await delay(260);
      if (cancelledTasks.has(taskId)) {
        update({ status: "cancelled" });
        return;
      }
      update({ status: "downloading", current: 55 });
      await delay(320);
      if (cancelledTasks.has(taskId)) {
        update({ status: "cancelled" });
        return;
      }
      const proj = mockCatalog.find((p) => p.projectId === projectId);
      const installed: InstalledMod_Serialize = {
        id: `mod_${Date.now().toString(36)}`,
        instanceId,
        provider: "modrinth",
        projectId,
        versionId: versionId ?? `ver_${proj?.slug ?? "mod"}_latest`,
        name: title,
        version: "1.4.2",
        fileName: `${proj?.slug ?? title.toLowerCase().replace(/\s+/g, "-")}-1.4.2.jar`,
        sha512: "e3b0c44298fc1c149afbf4c8996fb924",
        enabled: true,
        installedAtUtc: new Date().toISOString(),
        iconBase64: null,
      };
      const curList = mockInstalledMods[instanceId] ?? [];
      mockInstalledMods[instanceId] = [
        installed,
        ...curList.filter((m) => !(m.projectId && projectId && m.projectId === projectId)),
      ];
      update({ status: "installed", current: 100 });
    })();

    return structuredClone(item);
  },

  async contentListInstallQueue(instanceId: string | null): Promise<ContentQueueItem_Serialize[]> {
    if (isTauriRuntime()) return commands.contentListInstallQueue(instanceId);
    const list = instanceId ? mockQueue.filter((q) => q.instanceId === instanceId) : mockQueue;
    return structuredClone(list);
  },

  async contentClearFinishedQueue(instanceId: string | null): Promise<void> {
    if (isTauriRuntime()) {
      await commands.contentClearFinishedQueue(instanceId);
      return;
    }
    mockQueue = mockQueue.filter((q) => {
      if (instanceId && q.instanceId !== instanceId) return true;
      return q.status === "queued" || q.status === "resolving" || q.status === "downloading";
    });
    emitMockQueue();
  },

  async listenContentQueueUpdated(
    handler: (ev: ContentQueueUpdatedEvent) => void,
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<ContentQueueUpdatedEvent>("content:queue-updated", (event) => {
        handler(event.payload);
      });
    }
    mockQueueListeners.add(handler);
    return () => {
      mockQueueListeners.delete(handler);
    };
  },

  async contentInstallMod(
    instanceId: string,
    versionId: string,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<InstalledMod_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (ev) => onProgress({ ...ev, bytesPerSec: ev.bytesPerSec ?? null });
      return commands.contentInstallMod(instanceId, versionId, taskId, ch);
    }
    for (const p of [35, 75, 100]) {
      onProgress({
        taskId,
        kind: "mod_install",
        step: p < 100 ? "downloading" : "verifying_sha512",
        current: p,
        total: 100,
        bytesPerSec: 12_500_000,
        message: p < 100 ? "Baixando arquivo do Modrinth..." : "Validando SHA-512...",
        state: p === 100 ? "succeeded" : "running",
      });
      await delay(180);
    }
    const slug = versionId.split("_")[1] ?? "mod";
    const proj = mockCatalog.find((p) => p.slug === slug);
    const installed: InstalledMod_Serialize = {
      id: `mod_${Date.now().toString(36)}`,
      instanceId,
      provider: "modrinth",
      projectId: proj?.projectId ?? null,
      versionId,
      name: proj?.title ?? slug,
      version: "1.4.2",
      fileName: `${slug}-1.4.2.jar`,
      sha512: "e3b0c44298fc1c149afbf4c8996fb924",
      enabled: true,
      installedAtUtc: new Date().toISOString(),
      iconBase64: null,
    };
    mockInstalledMods[instanceId] = [installed, ...(mockInstalledMods[instanceId] ?? [])];
    return installed;
  },

  async contentListInstalledMods(instanceId: string): Promise<InstalledMod_Serialize[]> {
    if (isTauriRuntime()) return commands.contentListInstalledMods(instanceId);
    return structuredClone(mockInstalledMods[instanceId] ?? []);
  },

  async contentToggleMod(
    instanceId: string,
    contentId: string,
    enabled: boolean,
  ): Promise<InstalledMod_Serialize> {
    if (isTauriRuntime()) return commands.contentToggleMod(instanceId, contentId, enabled);
    const list = mockInstalledMods[instanceId] ?? [];
    const target = list.find((m) => m.id === contentId);
    if (!target) throw { code: "NOT_FOUND", details: { entity: "InstalledMod", id: contentId } };
    target.enabled = enabled;
    return structuredClone(target);
  },

  async contentRemoveMod(instanceId: string, contentId: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.contentRemoveMod(instanceId, contentId);
      return;
    }
    mockInstalledMods[instanceId] = (mockInstalledMods[instanceId] ?? []).filter((m) => m.id !== contentId);
  },

  async contentBatchToggleMods(
    instanceId: string,
    contentIds: string[],
    enabled: boolean,
  ): Promise<InstalledMod_Serialize[]> {
    if (isTauriRuntime()) {
      return commands.contentBatchToggleMods(instanceId, contentIds, enabled);
    }
    const idSet = new Set(contentIds);
    const list = mockInstalledMods[instanceId] ?? [];
    const updated: InstalledMod_Serialize[] = [];
    for (const mod of list) {
      if (idSet.has(mod.id)) {
        mod.enabled = enabled;
        updated.push(structuredClone(mod));
      }
    }
    return updated;
  },

  async contentBatchRemoveMods(
    instanceId: string,
    contentIds: string[],
    moveToTrash = true,
  ): Promise<number> {
    if (isTauriRuntime()) {
      return commands.contentBatchRemoveMods(instanceId, contentIds, moveToTrash);
    }
    const idSet = new Set(contentIds);
    const before = (mockInstalledMods[instanceId] ?? []).length;
    mockInstalledMods[instanceId] = (mockInstalledMods[instanceId] ?? []).filter(
      (m) => !idSet.has(m.id),
    );
    return before - mockInstalledMods[instanceId].length;
  },

  async contentListInstalledModVersions(
    instanceId: string,
    contentId: string,
  ): Promise<InstalledModVersionsResponse_Serialize> {
    if (isTauriRuntime()) {
      return commands.contentListInstalledModVersions(instanceId, contentId);
    }
    await delay(140);
    const list = mockInstalledMods[instanceId] ?? [];
    const mod = list.find((m) => m.id === contentId);
    if (!mod) throw { code: "NOT_FOUND", details: { entity: "InstalledMod", id: contentId } };
    if (!mod.projectId) {
      return {
        recognized: false,
        modItem: structuredClone(mod),
        versions: [],
      };
    }
    const inst = mockInstances.find((i) => i.id === instanceId);
    const mcVer = inst?.minecraftVersion ?? "1.21.4";
    const loader = inst?.loader ?? "fabric";
    const baseSlug = mod.name.toLowerCase().replace(/\s+/g, "-");
    const currentVerNum = mod.version ?? `0.6.5+mc${mcVer}`;
    const versions: ModVersionSummary_Serialize[] = [
      {
        versionId: `ver_${baseSlug}_next`,
        projectId: mod.projectId,
        versionNumber: `0.6.6+mc${mcVer}`,
        name: `${mod.name} 0.6.6`,
        releaseType: "release",
        datePublishedUtc: new Date(Date.now() - 86400 * 1000 * 1).toISOString(),
        fileName: `${baseSlug}-${loader}-0.6.6+mc${mcVer}.jar`,
        fileSize: 1_920_400,
        sha512: "ff00aa112233445566778899aabbccdd",
        changelog:
          "## Correcoes e Melhorias\n- Otimizado o culling de entidades e blocos em chunks distantes.\n- Corrigido crash raro ao recarregar pacotes de recursos com F3+T.\n- Reduzido o uso de VRAM em GPUs integradas.",
        dependencies: [{ projectId: "P7dR8mSH", versionId: null, dependencyType: "required" }],
      },
      {
        versionId: mod.versionId ?? `ver_${baseSlug}_cur`,
        projectId: mod.projectId,
        versionNumber: currentVerNum,
        name: `${mod.name} ${currentVerNum}`,
        releaseType: "release",
        datePublishedUtc: new Date(Date.now() - 86400 * 1000 * 10).toISOString(),
        fileName: mod.fileName,
        fileSize: 1_840_220,
        sha512: mod.sha512,
        changelog:
          "## Notas da Versao Instalada\n- Compatibilidade estavel com Minecraft " +
          mcVer +
          ".\n- Melhorias gerais de performance.",
        dependencies: [],
      },
      {
        versionId: `ver_${baseSlug}_beta`,
        projectId: mod.projectId,
        versionNumber: `0.7.0-beta.1+mc${mcVer}`,
        name: `${mod.name} 0.7.0 Beta 1`,
        releaseType: "beta",
        datePublishedUtc: new Date().toISOString(),
        fileName: `${baseSlug}-${loader}-0.7.0-beta.1+mc${mcVer}.jar`,
        fileSize: 2_010_800,
        sha512: "bb99887766554433221100ffeeddccbb",
        changelog:
          "## Versao Experimental (Beta)\n- Novo pipeline assincrono de iluminacao.\n- Pode apresentar incompatibilidades com extensoes antigas.",
        dependencies: [{ projectId: "P7dR8mSH", versionId: null, dependencyType: "required" }],
      },
    ];
    return {
      recognized: true,
      modItem: structuredClone(mod),
      versions,
    };
  },

  async contentSwitchModVersion(
    instanceId: string,
    contentId: string,
    targetVersionId: string,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<InstallModResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (ev) => onProgress({ ...ev, bytesPerSec: ev.bytesPerSec ?? null });
      return commands.contentSwitchModVersion(instanceId, contentId, targetVersionId, taskId, ch);
    }
    const list = mockInstalledMods[instanceId] ?? [];
    const target = list.find((m) => m.id === contentId);
    if (!target) throw { code: "NOT_FOUND", details: { entity: "InstalledMod", id: contentId } };
    const vers = await api.contentListInstalledModVersions(instanceId, contentId);
    const chosen = vers.versions.find((v) => v.versionId === targetVersionId) ?? vers.versions[0];
    for (const p of [30, 80, 100]) {
      onProgress({
        taskId,
        kind: "content_install",
        step: p < 100 ? "download" : "done",
        current: p,
        total: 100,
        bytesPerSec: 14_000_000,
        message: p < 100 ? "Baixando nova versao e dependencias..." : "Versao alterada",
        state: p === 100 ? "succeeded" : "running",
      });
      await delay(120);
    }
    if (chosen) {
      target.versionId = chosen.versionId;
      target.version = chosen.versionNumber;
      target.fileName = chosen.fileName;
      target.sha512 = chosen.sha512;
      target.installedAtUtc = new Date().toISOString();
    }
    return {
      primary: structuredClone(target),
      dependencies: [],
      skippedAlreadyInstalled: [],
    };
  },

  async contentCheckModUpdates(
    instanceId: string,
    contentIds: string[] | null,
    channel: ReleaseChannel | null,
  ): Promise<ModUpdateCheckResponse_Serialize> {
    if (isTauriRuntime()) {
      return commands.contentCheckModUpdates(instanceId, contentIds, channel);
    }
    await delay(180);
    const effChannel: ReleaseChannel = channel ?? "release";
    const all = mockInstalledMods[instanceId] ?? [];
    const subset =
      contentIds && contentIds.length > 0
        ? all.filter((m) => contentIds.includes(m.id))
        : all;
    const inst = mockInstances.find((i) => i.id === instanceId);
    const mcVer = inst?.minecraftVersion ?? "1.21.4";
    const loader = inst?.loader ?? "fabric";

    const items = subset.map((mod) => {
      if (!mod.projectId) {
        return {
          contentId: mod.id,
          name: mod.name,
          fileName: mod.fileName,
          enabled: mod.enabled,
          projectId: null,
          currentVersionId: null,
          currentVersion: mod.version,
          status: "unrecognized" as const,
          latestVersion: null,
        };
      }
      const slug = mod.name.toLowerCase().replace(/\s+/g, "-");
      const nextRelId = `ver_${slug}_066`;
      const nextBetaId = `ver_${slug}_070_beta`;
      const wantsBeta = effChannel !== "release" && mod.projectId === "YL57xq9U";
      const hasRelUpdate =
        (mod.projectId === "AANobbMI" || mod.projectId === "mOgUt4GM") &&
        mod.versionId !== nextRelId;

      if (wantsBeta && mod.versionId !== nextBetaId) {
        return {
          contentId: mod.id,
          name: mod.name,
          fileName: mod.fileName,
          enabled: mod.enabled,
          projectId: mod.projectId,
          currentVersionId: mod.versionId,
          currentVersion: mod.version,
          status: "updateAvailable" as const,
          latestVersion: {
            versionId: nextBetaId,
            projectId: mod.projectId,
            versionNumber: `1.9.0-beta.1+mc${mcVer}`,
            name: `${mod.name} 1.9.0 Beta 1`,
            releaseType: "beta",
            datePublishedUtc: new Date().toISOString(),
            fileName: `${slug}-${loader}-1.9.0-beta.1+mc${mcVer}.jar`,
            fileSize: 2_120_000,
            sha512: "ee112233445566778899",
            changelog: "## Beta 1.9.0\n- Suporte antecipado a novos uniformes de shader.",
            dependencies: [],
          },
        };
      }
      if (hasRelUpdate) {
        return {
          contentId: mod.id,
          name: mod.name,
          fileName: mod.fileName,
          enabled: mod.enabled,
          projectId: mod.projectId,
          currentVersionId: mod.versionId,
          currentVersion: mod.version,
          status: "updateAvailable" as const,
          latestVersion: {
            versionId: nextRelId,
            projectId: mod.projectId,
            versionNumber: `0.6.6+mc${mcVer}`,
            name: `${mod.name} 0.6.6`,
            releaseType: "release",
            datePublishedUtc: new Date(Date.now() - 3600 * 1000 * 6).toISOString(),
            fileName: `${slug}-${loader}-0.6.6+mc${mcVer}.jar`,
            fileSize: 1_940_120,
            sha512: "cc998877665544332211",
            changelog:
              "## Changelog 0.6.6\n- Correcao de vazamento de memoria ao trocar de dimensao.\n- Melhoria de 12% na compilacao de chunks.",
            dependencies: [],
          },
        };
      }
      return {
        contentId: mod.id,
        name: mod.name,
        fileName: mod.fileName,
        enabled: mod.enabled,
        projectId: mod.projectId,
        currentVersionId: mod.versionId,
        currentVersion: mod.version,
        status: "upToDate" as const,
        latestVersion: null,
      };
    });

    return {
      instanceId,
      channel: effChannel,
      checkedCount: items.length,
      updatesAvailableCount: items.filter((i) => i.status === "updateAvailable").length,
      unrecognizedCount: items.filter((i) => i.status === "unrecognized").length,
      items,
    };
  },

  async contentEnqueueModUpdates(
    instanceId: string,
    updates: ModUpdateApplyInput[],
  ): Promise<ContentQueueItem_Serialize[]> {
    if (isTauriRuntime()) {
      return commands.contentEnqueueModUpdates(instanceId, updates);
    }
    const enqueued: ContentQueueItem_Serialize[] = [];
    for (const u of updates) {
      const item = await api.contentEnqueueInstall(instanceId, u.title, {
        kind: "exactVersion",
        versionId: u.targetVersionId,
        projectId: u.projectId,
        contentKind: "mod",
      });
      // Update mock version while preserving enabled/.disabled
      const list = mockInstalledMods[instanceId] ?? [];
      const existing = list.find((m) => m.id === u.contentId);
      if (existing) {
        existing.versionId = u.targetVersionId;
        existing.version = "0.6.6+mc1.21.4";
      }
      enqueued.push(item);
    }
    return enqueued;
  },

  async contentAnalyzeModInstall(
    instanceId: string,
    projectId: string | null,
    versionId: string | null,
    preferredChannel: ReleaseChannel | null,
    includeDisabled: boolean | null,
  ): Promise<ModInstallAnalysis_Serialize> {
    if (isTauriRuntime()) {
      return commands.contentAnalyzeModInstall(
        instanceId,
        projectId,
        versionId,
        preferredChannel,
        includeDisabled,
      );
    }
    await delay(140);
    const pid = projectId ?? "unknown-mod";
    const installed = mockInstalledMods[instanceId] ?? [];
    const sodiumInstalled = installed.find((m) => m.projectId === "AANobbMI" && m.enabled);
    const hasMockConflict = pid === "YL57xq9U" && Boolean(sodiumInstalled);
    return {
      projectId: pid,
      versionId: versionId ?? `${pid}-v1.0.0`,
      versionNumber: "1.8.4+mc1.21.4",
      title: pid === "YL57xq9U" ? "Iris Shaders" : pid,
      requiredDependencies:
        pid === "YL57xq9U"
          ? [
              {
                projectId: "P7dR8mSH",
                versionId: "fapi-0.114.0",
                title: "Fabric API",
                description: "Essential hooks for modding with Fabric.",
                iconUrl: null,
                versionNumber: "0.114.0+1.21.4",
                fileName: "fabric-api-0.114.0.jar",
                alreadyInstalled: true,
                disabledInInstance: false,
              },
            ]
          : [],
      optionalDependencies:
        pid === "YL57xq9U" || pid === "gvQqBUqZ"
          ? [
              {
                projectId: "mOgUt4GM",
                versionId: "modmenu-13.0.0",
                title: "Mod Menu",
                description: "Adds a mod menu to view and configure installed mods.",
                iconUrl: null,
                versionNumber: "13.0.0",
                fileName: "modmenu-13.0.0.jar",
                alreadyInstalled: false,
                disabledInInstance: false,
              },
              {
                projectId: "9s6osm5g",
                versionId: "cloth-17.0.144",
                title: "Cloth Config API",
                description: "Client-side config screen library for Fabric mods.",
                iconUrl: null,
                versionNumber: "17.0.144",
                fileName: "cloth-config-17.0.144.jar",
                alreadyInstalled: false,
                disabledInInstance: false,
              },
            ]
          : [],
      conflicts: hasMockConflict
        ? [
            {
              sourceProjectId: pid,
              sourceName: "Iris Shaders",
              targetProjectId: "AANobbMI",
              targetName: sodiumInstalled?.name ?? "Sodium",
              targetContentId: sodiumInstalled?.id ?? null,
              targetEnabled: Boolean(sodiumInstalled?.enabled),
              direction: "mutual",
            },
          ]
        : [],
      hasConflicts: hasMockConflict,
    };
  },

  async contentCheckInstanceConflicts(
    instanceId: string,
    includeDisabled: boolean | null,
  ): Promise<InstanceDependencyReport_Serialize> {
    if (isTauriRuntime()) {
      return commands.contentCheckInstanceConflicts(instanceId, includeDisabled);
    }
    await delay(180);
    const installed = mockInstalledMods[instanceId] ?? [];
    const activeMods = includeDisabled ? installed : installed.filter((m) => m.enabled);
    const lithium = installed.find((m) => m.projectId === "gvQqBUqZ");
    const sodium = activeMods.find((m) => m.projectId === "AANobbMI");
    const conflicts: InstanceDependencyReport_Serialize["conflicts"] = [];
    const missingRequired: InstanceDependencyReport_Serialize["missingRequired"] = [];

    if (sodium && lithium && lithium.enabled) {
      conflicts.push({
        sourceProjectId: "AANobbMI",
        sourceName: sodium.name,
        targetProjectId: "gvQqBUqZ",
        targetName: lithium.name,
        targetContentId: lithium.id,
        targetEnabled: lithium.enabled,
        direction: "incomingDeclaresIncompatible",
      });
    }
    if (sodium && lithium && !lithium.enabled) {
      missingRequired.push({
        requiredByContentId: sodium.id,
        requiredByName: sodium.name,
        missingProjectId: "gvQqBUqZ",
        missingTitle: lithium.name,
        missingIconUrl: null,
        disabledContentId: lithium.id,
        suggestedVersionId: null,
        suggestedVersionNumber: null,
      });
    }
    if (sodium && !installed.some((m) => m.projectId === "P7dR8mSH")) {
      missingRequired.push({
        requiredByContentId: sodium.id,
        requiredByName: sodium.name,
        missingProjectId: "P7dR8mSH",
        missingTitle: "Fabric API",
        missingIconUrl: null,
        disabledContentId: null,
        suggestedVersionId: "fapi-0.114.0",
        suggestedVersionNumber: "0.114.0+1.21.4",
      });
    }

    return {
      instanceId,
      checkedModsCount: activeMods.length,
      conflicts,
      missingRequired,
      hasIssues: conflicts.length > 0 || missingRequired.length > 0,
    };
  },

  async contentCheckModDependents(
    instanceId: string,
    targetContentIds: string[],
    action: ModImpactAction,
  ): Promise<ModDependentsImpact_Serialize> {
    if (isTauriRuntime()) {
      return commands.contentCheckModDependents(instanceId, targetContentIds, action);
    }
    await delay(120);
    const installed = mockInstalledMods[instanceId] ?? [];
    const targetSet = new Set(targetContentIds);
    const targets = installed.filter((m) => targetSet.has(m.id));
    const targetNames = targets.map((m) => m.name);

    // Mock dependency graph: Iris Shaders (YL57xq9U) -> Sodium (AANobbMI) -> Fabric API (P7dR8mSH)
    const dependents: ModDependentsImpact_Serialize["dependents"] = [];
    const targetPids = new Set(targets.map((t) => t.projectId).filter(Boolean));
    const sodium = installed.find((m) => m.projectId === "AANobbMI");
    const iris = installed.find((m) => m.projectId === "YL57xq9U");

    const allowMod = (m: InstalledMod_Serialize) =>
      !targetSet.has(m.id) && (action === "remove" || m.enabled);

    if (targetPids.has("P7dR8mSH")) {
      if (sodium && allowMod(sodium)) {
        dependents.push({
          contentId: sodium.id,
          projectId: sodium.projectId,
          name: sodium.name,
          fileName: sodium.fileName,
          enabled: sodium.enabled,
          iconBase64: sodium.iconBase64,
          direct: true,
          viaName: "Fabric API",
        });
      }
      if (iris && allowMod(iris)) {
        dependents.push({
          contentId: iris.id,
          projectId: iris.projectId,
          name: iris.name,
          fileName: iris.fileName,
          enabled: iris.enabled,
          iconBase64: iris.iconBase64,
          direct: false,
          viaName: sodium?.name ?? "Sodium",
        });
      }
    } else if (targetPids.has("AANobbMI")) {
      if (iris && allowMod(iris)) {
        dependents.push({
          contentId: iris.id,
          projectId: iris.projectId,
          name: iris.name,
          fileName: iris.fileName,
          enabled: iris.enabled,
          iconBase64: iris.iconBase64,
          direct: true,
          viaName: sodium?.name ?? "Sodium",
        });
      }
    }

    return {
      instanceId,
      action,
      targetContentIds: targets.map((t) => t.id),
      targetNames,
      dependents,
      hasDependents: dependents.length > 0,
    };
  },

  async updaterCheck(includePrerelease: boolean | null): Promise<UpdateCheckResult_Serialize> {
    if (isTauriRuntime()) return commands.updaterCheck(includePrerelease);
    await delay(260);
    const usePre = includePrerelease ?? mockSettings.updates.includePrerelease;
    const now = new Date().toISOString();
    mockSettings = {
      ...mockSettings,
      updates: { ...mockSettings.updates, lastCheckedAtUtc: now },
    };
    const version = usePre ? "0.2.0-beta.1" : "0.2.0";
    const skipped = mockSettings.updates.skippedVersion === version;
    return {
      currentVersion: "0.1.0",
      updateAvailable: true,
      skipped,
      checkedAtUtc: now,
      release: {
        version,
        tagName: `v${version}`,
        name: `Onyx Launcher v${version}`,
        notes:
          "## Novidades\n- Atualizador in-app via GitHub Releases com verificacao SHA-256 em streaming.\n- Suporte a cache ETag na consulta de releases.\n- Correcoes de estabilidade no pipeline de launch em Windows.",
        publishedAtUtc: new Date(Date.now() - 86400 * 1000 * 2).toISOString(),
        htmlUrl: `https://github.com/Cl0udShifter/Onyx-Launcher/releases/tag/v${version}`,
        isPrerelease: usePre,
        assetName: "Onyx-Launcher-x64.exe",
        downloadUrl: `https://github.com/Cl0udShifter/Onyx-Launcher/releases/download/v${version}/Onyx-Launcher-x64.exe`,
        assetSize: 14_820_352,
        sha256: "8f434346648f6b96df89dda901c5176b10a6d83961dd3c1ac88b59b2dc327aa4",
        updateMode: "inPlace",
      },
    };
  },

  async updaterDownload(
    release: UpdateReleaseInfo_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<DownloadedUpdate> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (ev) => onProgress({ ...ev, bytesPerSec: ev.bytesPerSec ?? null });
      return commands.updaterDownload(release, taskId, ch);
    }
    const total = release.assetSize ?? 14_820_352;
    for (const frac of [0.25, 0.55, 0.85, 1]) {
      if (cancelledTasks.has(taskId)) throw { code: "CANCELLED" };
      onProgress({
        taskId,
        kind: "updater_download",
        step: frac < 1 ? "downloading" : "verifying_sha256",
        current: Math.round(total * frac),
        total,
        bytesPerSec: 11_400_000,
        message:
          frac < 1
            ? `Baixando ${release.assetName}...`
            : "Validando assinatura SHA-256...",
        state: frac === 1 ? "succeeded" : "running",
      });
      await delay(240);
    }
    return {
      version: release.version,
      installerPath: `C:\\Users\\Onyx\\AppData\\Roaming\\OnyxLauncher\\updates\\${release.version}\\${release.assetName}`,
      sha256Verified: Boolean(release.sha256),
      updateMode: release.updateMode ?? "inPlace",
    };
  },

  async updaterInstall(installerPath: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.updaterInstall(installerPath);
      return;
    }
    if (mockInstances.some((i) => i.runState === "running" || i.runState === "preparing")) {
      throw {
        code: "CONFLICT",
        details: {
          message:
            "Ha uma instancia de Minecraft em execucao. Encerre o jogo antes de aplicar a atualizacao.",
        },
      };
    }
    await delay(200);
  },

  async updaterSkipVersion(version: string | null): Promise<GlobalSettings_Serialize> {
    if (isTauriRuntime()) return commands.updaterSkipVersion(version);
    mockSettings = {
      ...mockSettings,
      updates: { ...mockSettings.updates, skippedVersion: version },
    };
    return structuredClone(mockSettings);
  },

  /* ---------------- New Instance Page & Assets Commands ---------------- */

  async instanceGetOverview(id: string): Promise<InstanceOverview_Serialize> {
    if (isTauriRuntime()) return commands.instanceGetOverview(id);
    const found = mockInstances.find((i) => i.id === id);
    if (!found) throw { code: "NOT_FOUND", details: { entity: "Instance", id } };
    const { runState, ...manifest } = found;
    const mods = mockInstalledMods[id] ?? [];
    const worlds = mockWorldsByInstance[id] ?? [];
    const servers = mockServersByInstance[id] ?? [];
    const rps = mockPacksByInstance[`${id}:resourcepack`] ?? [];
    const shaders = mockPacksByInstance[`${id}:shader`] ?? [];
    const shots = mockScreenshotsByInstance[id] ?? [];
    const effMem = manifest.overrides.memory ?? {
      minMb: mockSettings.memory.minMb,
      maxMb: mockSettings.memory.maxMb,
    };
    return {
      manifest: structuredClone(manifest),
      runState,
      counts: {
        modsEnabled: mods.filter((m) => m.enabled).length,
        modsTotal: mods.length,
        worldsCount: worlds.length,
        serversCount: servers.length,
        resourcepacksCount: rps.length,
        shaderpacksCount: shaders.length,
        screenshotsCount: shots.length,
      },
      diskUsageBytes: 428_500_000,
      recentSessions: [
        {
          id: "sess_1",
          startedAtUtc: new Date(Date.now() - 1000 * 60 * 95).toISOString(),
          endedAtUtc: new Date(Date.now() - 1000 * 60 * 18).toISOString(),
          durationSecs: 4620,
        },
        {
          id: "sess_2",
          startedAtUtc: new Date(Date.now() - 86400 * 1000 - 5400 * 1000).toISOString(),
          endedAtUtc: new Date(Date.now() - 86400 * 1000).toISOString(),
          durationSecs: 5400,
        },
      ],
      effectiveMemory: effMem,
      memoryIsOverride: Boolean(manifest.overrides.memory),
      effectiveJava: mockJavas[0] ?? null,
      javaIsOverride: Boolean(manifest.overrides.javaPath),
      supportsQuickPlay: !manifest.minecraftVersion.startsWith("1.8"),
    };
  },

  async launchListLogFiles(instanceId: string): Promise<InstanceLogFile[]> {
    if (isTauriRuntime()) return commands.launchListLogFiles(instanceId);
    return [
      {
        kind: "log",
        fileName: "latest.log",
        sizeBytes: 48_120,
        modifiedAtUtc: new Date(Date.now() - 1000 * 60 * 18).toISOString(),
        compressed: false,
      },
      {
        kind: "log",
        fileName: "2026-11-29-1.log.gz",
        sizeBytes: 12_840,
        modifiedAtUtc: new Date(Date.now() - 86400 * 1000).toISOString(),
        compressed: true,
      },
      {
        kind: "crashReport",
        fileName: "crash-2026-11-28_14.10.22-client.txt",
        sizeBytes: 19_410,
        modifiedAtUtc: new Date(Date.now() - 86400 * 1000 * 2).toISOString(),
        compressed: false,
      },
    ];
  },

  async launchReadLogFile(
    instanceId: string,
    kind: LogFileKind,
    fileName: string,
    maxBytes: number | null = null,
  ): Promise<string> {
    if (isTauriRuntime()) return commands.launchReadLogFile(instanceId, kind, fileName, maxBytes);
    await delay(100);
    if (kind === "crashReport") {
      return `---- Minecraft Crash Report ----\n// File: ${fileName}\nTime: 2026-11-28 14:10:22\nDescription: Rendering overlay\n\njava.lang.RuntimeException: Example crash preview for ${instanceId}\n\tat net.minecraft.client.Minecraft.run(Minecraft.java:812)`;
    }
    return `[14:18:01] [main/INFO]: Reading ${fileName} for instance ${instanceId}\n[14:18:02] [Render thread/INFO]: Loaded 48 mods on Fabric Loader 0.16.10\n[14:18:04] [Render thread/INFO]: Sound engine started\n[14:18:06] [Render thread/INFO]: Created 2048x1024 blocks atlas`;
  },

  async worldList(instanceId: string): Promise<WorldSummary_Serialize[]> {
    if (isTauriRuntime()) return commands.worldList(instanceId);
    return structuredClone(mockWorldsByInstance[instanceId] ?? []);
  },

  async worldOpenFolder(instanceId: string, folderName: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.worldOpenFolder(instanceId, folderName);
      return;
    }
    await delay(80);
  },

  async worldBackup(instanceId: string, folderName: string): Promise<WorldBackupResult> {
    if (isTauriRuntime()) return commands.worldBackup(instanceId, folderName);
    await delay(260);
    return {
      folderName,
      backupPath: `C:\\Users\\Onyx\\AppData\\Roaming\\OnyxLauncher\\instances\\${instanceId}\\backups\\${folderName}-20261130.zip`,
      sizeBytes: 24_600_000,
      createdAtUtc: new Date().toISOString(),
    };
  },

  async worldDuplicate(
    instanceId: string,
    folderName: string,
    newFolderName: string,
  ): Promise<WorldSummary_Serialize> {
    if (isTauriRuntime()) return commands.worldDuplicate(instanceId, folderName, newFolderName);
    const list = mockWorldsByInstance[instanceId] ?? [];
    const src = list.find((w) => w.folderName === folderName);
    if (!src) throw { code: "NOT_FOUND", details: { entity: "world", id: folderName } };
    const copy: WorldSummary_Serialize = {
      ...structuredClone(src),
      folderName: newFolderName,
      name: `${src.name} (Copia)`,
    };
    mockWorldsByInstance[instanceId] = [copy, ...list];
    return structuredClone(copy);
  },

  async worldDelete(instanceId: string, folderName: string, moveToTrash: boolean): Promise<void> {
    if (isTauriRuntime()) {
      await commands.worldDelete(instanceId, folderName, moveToTrash);
      return;
    }
    mockWorldsByInstance[instanceId] = (mockWorldsByInstance[instanceId] ?? []).filter(
      (w) => w.folderName !== folderName,
    );
  },

  async serverList(instanceId: string): Promise<SavedServer_Serialize[]> {
    if (isTauriRuntime()) return commands.serverList(instanceId);
    return structuredClone(mockServersByInstance[instanceId] ?? []);
  },

  async serverUpsert(
    instanceId: string,
    index: number | null,
    input: SavedServerInput,
  ): Promise<SavedServer_Serialize[]> {
    if (isTauriRuntime()) return commands.serverUpsert(instanceId, index, input);
    const list = structuredClone(mockServersByInstance[instanceId] ?? []);
    if (index !== null && list[index]) {
      list[index] = { ...list[index], ...input };
    } else {
      list.push({ index: list.length, iconBase64: null, ...input });
    }
    list.forEach((s, i) => {
      s.index = i;
    });
    mockServersByInstance[instanceId] = list;
    return structuredClone(list);
  },

  async serverDelete(instanceId: string, index: number): Promise<SavedServer_Serialize[]> {
    if (isTauriRuntime()) return commands.serverDelete(instanceId, index);
    const list = structuredClone(mockServersByInstance[instanceId] ?? []);
    list.splice(index, 1);
    list.forEach((s, i) => {
      s.index = i;
    });
    mockServersByInstance[instanceId] = list;
    return structuredClone(list);
  },

  async serverReorder(
    instanceId: string,
    fromIndex: number,
    toIndex: number,
  ): Promise<SavedServer_Serialize[]> {
    if (isTauriRuntime()) return commands.serverReorder(instanceId, fromIndex, toIndex);
    const list = structuredClone(mockServersByInstance[instanceId] ?? []);
    const [moved] = list.splice(fromIndex, 1);
    if (moved) list.splice(toIndex, 0, moved);
    list.forEach((s, i) => {
      s.index = i;
    });
    mockServersByInstance[instanceId] = list;
    return structuredClone(list);
  },

  async screenshotList(instanceId: string): Promise<ScreenshotEntry_Serialize[]> {
    if (isTauriRuntime()) return commands.screenshotList(instanceId);
    return structuredClone(mockScreenshotsByInstance[instanceId] ?? []);
  },

  async screenshotRename(
    instanceId: string,
    fileName: string,
    newName: string,
  ): Promise<ScreenshotEntry_Serialize> {
    if (isTauriRuntime()) return commands.screenshotRename(instanceId, fileName, newName);
    const list = mockScreenshotsByInstance[instanceId] ?? [];
    const target = list.find((s) => s.fileName === fileName);
    if (!target) throw { code: "NOT_FOUND", details: { entity: "screenshot", id: fileName } };
    const finalName = newName.endsWith(".png") ? newName : `${newName}.png`;
    target.fileName = finalName;
    return structuredClone(target);
  },

  async screenshotDelete(
    instanceId: string,
    fileName: string,
    moveToTrash: boolean,
  ): Promise<void> {
    if (isTauriRuntime()) {
      await commands.screenshotDelete(instanceId, fileName, moveToTrash);
      return;
    }
    mockScreenshotsByInstance[instanceId] = (mockScreenshotsByInstance[instanceId] ?? []).filter(
      (s) => s.fileName !== fileName,
    );
  },

  async screenshotOpenFolder(instanceId: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.screenshotOpenFolder(instanceId);
      return;
    }
    await delay(80);
  },

  async screenshotOpenFile(instanceId: string, fileName: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.screenshotOpenFile(instanceId, fileName);
      return;
    }
    await delay(80);
  },

  async screenshotCopyToClipboard(instanceId: string, fileName: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.screenshotCopyToClipboard(instanceId, fileName);
      return;
    }
    await delay(100);
  },

  async contentListCategoriesForKind(kind: ContentKind): Promise<ModCategory[]> {
    if (isTauriRuntime()) return commands.contentListCategoriesForKind(kind);
    if (kind === "resourcepack") {
      return [
        { name: "realistic", iconSvg: "", header: "categories" },
        { name: "simplistic", iconSvg: "", header: "categories" },
        { name: "gui", iconSvg: "", header: "categories" },
        { name: "tweaks", iconSvg: "", header: "categories" },
      ];
    }
    if (kind === "shader") {
      return [
        { name: "realistic", iconSvg: "", header: "categories" },
        { name: "vanilla-like", iconSvg: "", header: "categories" },
        { name: "fantasy", iconSvg: "", header: "categories" },
        { name: "potato", iconSvg: "", header: "categories" },
      ];
    }
    return api.contentListCategories();
  },

  async contentListVersionsForKind(
    projectId: string,
    minecraftVersion: string,
    loader: LoaderKind,
    kind: ContentKind,
  ): Promise<ModVersionSummary_Serialize[]> {
    if (isTauriRuntime()) {
      return commands.contentListVersionsForKind(projectId, minecraftVersion, loader, kind);
    }
    return api.contentListModVersions(projectId, minecraftVersion, loader);
  },

  async contentListLocalPacks(
    instanceId: string,
    kind: ContentKind,
  ): Promise<LocalPackItem_Serialize[]> {
    if (isTauriRuntime()) return commands.contentListLocalPacks(instanceId, kind);
    return structuredClone(mockPacksByInstance[`${instanceId}:${kind}`] ?? []);
  },

  async contentToggleLocalPack(
    instanceId: string,
    kind: ContentKind,
    fileName: string,
    enabled: boolean,
  ): Promise<LocalPackItem_Serialize> {
    if (isTauriRuntime()) {
      return commands.contentToggleLocalPack(instanceId, kind, fileName, enabled);
    }
    const key = `${instanceId}:${kind}`;
    const list = mockPacksByInstance[key] ?? [];
    const target = list.find((p) => p.fileName === fileName);
    if (!target) throw { code: "NOT_FOUND", details: { entity: kind, id: fileName } };
    target.enabled = enabled;
    return structuredClone(target);
  },

  async contentRemoveLocalPack(
    instanceId: string,
    kind: ContentKind,
    fileName: string,
    moveToTrash: boolean,
  ): Promise<void> {
    if (isTauriRuntime()) {
      await commands.contentRemoveLocalPack(instanceId, kind, fileName, moveToTrash);
      return;
    }
    const key = `${instanceId}:${kind}`;
    mockPacksByInstance[key] = (mockPacksByInstance[key] ?? []).filter(
      (p) => p.fileName !== fileName,
    );
  },

  async contentOpenFolder(instanceId: string, kind: ContentKind): Promise<void> {
    if (isTauriRuntime()) {
      await commands.contentOpenFolder(instanceId, kind);
      return;
    }
    await delay(80);
  },

  async contentListLocalPackVersions(
    instanceId: string,
    kind: ContentKind,
    fileName: string,
  ): Promise<LocalPackVersionsResponse_Serialize> {
    if (isTauriRuntime()) {
      return commands.contentListLocalPackVersions(instanceId, kind, fileName);
    }
    await delay(140);
    const key = `${instanceId}:${kind}`;
    const found = (mockPacksByInstance[key] ?? []).find((p) => p.fileName === fileName);
    const packItem: LocalPackItem_Serialize = found ?? {
      instanceId,
      kind,
      fileName,
      name: fileName.replace(/\.zip(\.disabled)?$/i, ""),
      description: null,
      packFormat: 46,
      iconBase64: null,
      sizeBytes: 2_400_000,
      isDirectory: false,
      enabled: true,
      provider: "modrinth",
      projectId: "mock-pack-proj",
      versionId: "mock-pack-v1",
      version: "1.0.0",
      modifiedAtUtc: new Date().toISOString(),
    };
    return {
      recognized: true,
      packItem,
      versions: [
        {
          versionId: "mock-pack-v2",
          projectId: packItem.projectId ?? "mock-pack-proj",
          versionNumber: "1.2.0",
          name: `${packItem.name} 1.2.0`,
          releaseType: "release",
          datePublishedUtc: new Date().toISOString(),
          fileName: `${packItem.name.toLowerCase().replace(/\s+/g, "-")}-1.2.0.zip`,
          fileSize: 2_650_000,
          sha512: "mocksha512v2",
          changelog: "- Melhorias de performance e compatibilidade com 1.21.4.",
          dependencies: [],
        },
        {
          versionId: packItem.versionId ?? "mock-pack-v1",
          projectId: packItem.projectId ?? "mock-pack-proj",
          versionNumber: packItem.version ?? "1.0.0",
          name: `${packItem.name} ${packItem.version ?? "1.0.0"}`,
          releaseType: "release",
          datePublishedUtc: new Date(Date.now() - 86_400_000 * 14).toISOString(),
          fileName: packItem.fileName,
          fileSize: packItem.sizeBytes ?? 2_400_000,
          sha512: "mocksha512v1",
          changelog: "- Lancamento inicial.",
          dependencies: [],
        },
      ],
    };
  },

  async contentCheckPackUpdates(
    instanceId: string,
    kind: ContentKind,
    fileNames: string[] | null = null,
    channel: ReleaseChannel | null = "release",
    shaderLoader: ShaderLoaderFilter | null = null,
  ): Promise<PackUpdateCheckResponse_Serialize> {
    if (isTauriRuntime()) {
      return commands.contentCheckPackUpdates(instanceId, kind, fileNames, channel, shaderLoader);
    }
    await delay(180);
    const key = `${instanceId}:${kind}`;
    const list = (mockPacksByInstance[key] ?? []).filter(
      (p) => !fileNames || fileNames.includes(p.fileName),
    );
    const items = list.map((p, idx) => ({
      fileName: p.fileName,
      name: p.name,
      enabled: p.enabled,
      projectId: p.projectId ?? `mock-${kind}-${idx}`,
      currentVersionId: p.versionId ?? `v1-${idx}`,
      currentVersion: p.version ?? "1.0.0",
      status: idx === 0 ? ("updateAvailable" as const) : ("upToDate" as const),
      latestVersion:
        idx === 0
          ? {
              versionId: `v2-${idx}`,
              projectId: p.projectId ?? `mock-${kind}-${idx}`,
              versionNumber: "1.2.0",
              name: `${p.name} 1.2.0`,
              releaseType: channel ?? "release",
              datePublishedUtc: new Date().toISOString(),
              fileName: `${p.name.toLowerCase().replace(/\s+/g, "-")}-1.2.0.zip`,
              fileSize: (p.sizeBytes ?? 2_000_000) + 120_000,
              sha512: `mocksha-${idx}`,
              changelog: "- Correcoes de iluminacao e suporte atualizado.",
              dependencies: [],
            }
          : null,
    }));
    return {
      instanceId,
      kind,
      channel: channel ?? "release",
      checkedCount: items.length,
      updatesAvailableCount: items.filter((i) => i.status === "updateAvailable").length,
      unrecognizedCount: 0,
      items,
    };
  },

  async contentSwitchPackVersion(
    instanceId: string,
    kind: ContentKind,
    fileName: string,
    targetVersionId: string,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<SwitchPackVersionResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.contentSwitchPackVersion(
        instanceId,
        kind,
        fileName,
        targetVersionId,
        taskId,
        ch,
      );
    }
    onProgress({
      taskId,
      kind: "pack_switch",
      step: "download",
      state: "running",
      current: 1,
      total: 2,
      bytesPerSec: null,
      message: "Baixando nova versao...",
    });
    await delay(220);
    const key = `${instanceId}:${kind}`;
    const list = mockPacksByInstance[key] ?? [];
    const existing = list.find((p) => p.fileName === fileName);
    const nextPack: LocalPackItem_Serialize = {
      ...(existing ?? {
        instanceId,
        kind,
        fileName,
        name: fileName.replace(/\.zip(\.disabled)?$/i, ""),
        description: null,
        packFormat: 46,
        iconBase64: null,
        sizeBytes: 2_650_000,
        isDirectory: false,
        enabled: true,
        provider: "modrinth",
        projectId: "mock-pack-proj",
        modifiedAtUtc: new Date().toISOString(),
      }),
      versionId: targetVersionId,
      version: targetVersionId.includes("v2") ? "1.2.0" : "1.0.0",
    };
    mockPacksByInstance[key] = list.map((p) => (p.fileName === fileName ? nextPack : p));
    onProgress({
      taskId,
      kind: "pack_switch",
      step: "done",
      state: "succeeded",
      current: 2,
      total: 2,
      bytesPerSec: null,
      message: "Versao alterada",
    });
    return {
      packItem: structuredClone(nextPack),
      previousFileName: fileName,
      shaderConfigPreserved: kind === "shader",
    };
  },

  async contentEnqueuePackUpdates(
    instanceId: string,
    kind: ContentKind,
    updates: PackUpdateApplyInput[],
  ): Promise<ContentQueueItem_Serialize[]> {
    if (isTauriRuntime()) {
      return commands.contentEnqueuePackUpdates(instanceId, kind, updates);
    }
    await delay(120);
    const now = new Date().toISOString();
    const created: ContentQueueItem_Serialize[] = updates.map((u, idx) => ({
      taskId: `pack-upd-${Date.now()}-${idx}`,
      instanceId,
      projectId: u.projectId,
      versionId: u.targetVersionId,
      title: u.title,
      status: "installed",
      current: 1,
      total: 1,
      dependenciesCount: 0,
      error: null,
      updatedAtUtc: now,
    }));
    mockQueue.unshift(...created);
    emitMockQueue();
    return created;
  },

  async pickDirectory(title = "Escolher pasta", defaultPath?: string | null): Promise<string | null> {
    if (isTauriRuntime()) {
      const selected = await openDialog({
        multiple: false,
        directory: true,
        title,
        defaultPath: defaultPath?.trim() ? defaultPath.trim() : undefined,
      });
      return typeof selected === "string" ? selected : null;
    }
    return "/mnt/games/OnyxLauncher";
  },

  async pickDataPackFile(): Promise<string | null> {
    if (isTauriRuntime()) {
      const selected = await openDialog({
        multiple: false,
        directory: false,
        title: "Importar Data Pack (.zip)",
        filters: [{ name: "Minecraft Data Pack", extensions: ["zip"] }],
      });
      return typeof selected === "string" ? selected : null;
    }
    return "C:\\Downloads\\tectonic-2.4.1.zip";
  },

  async pickWorldZipFile(): Promise<string | null> {
    if (isTauriRuntime()) {
      const selected = await openDialog({
        multiple: false,
        directory: false,
        title: "Importar Mundo (.zip)",
        filters: [{ name: "Mapa Minecraft (.zip)", extensions: ["zip"] }],
      });
      return typeof selected === "string" ? selected : null;
    }
    return "C:\\Downloads\\SkyBlock-1.21.zip";
  },

  async datapackList(instanceId: string, scope: DataPackScope): Promise<DataPackItem_Serialize[]> {
    if (isTauriRuntime()) return commands.datapackList(instanceId, scope);
    return structuredClone(mockDataPacksByScope[dataPackScopeKey(instanceId, scope)] ?? []);
  },

  async datapackToggle(
    instanceId: string,
    scope: DataPackScope,
    fileName: string,
    enabled: boolean,
  ): Promise<DataPackItem_Serialize> {
    if (isTauriRuntime()) return commands.datapackToggle(instanceId, scope, fileName, enabled);
    const key = dataPackScopeKey(instanceId, scope);
    const list = mockDataPacksByScope[key] ?? [];
    const target = list.find((p) => p.fileName === fileName);
    if (!target) throw { code: "NOT_FOUND", details: { entity: "datapack", id: fileName } };
    target.enabled = enabled;
    return structuredClone(target);
  },

  async datapackRemove(
    instanceId: string,
    scope: DataPackScope,
    fileName: string,
    moveToTrash: boolean,
  ): Promise<void> {
    if (isTauriRuntime()) {
      await commands.datapackRemove(instanceId, scope, fileName, moveToTrash);
      return;
    }
    const key = dataPackScopeKey(instanceId, scope);
    mockDataPacksByScope[key] = (mockDataPacksByScope[key] ?? []).filter(
      (p) => p.fileName !== fileName,
    );
  },

  async datapackImport(
    instanceId: string,
    scope: DataPackScope,
    sourcePath: string,
  ): Promise<DataPackItem_Serialize> {
    if (isTauriRuntime()) return commands.datapackImport(instanceId, scope, sourcePath);
    await delay(140);
    const fileName = sourcePath.split(/[\\/]/).pop() ?? "datapack.zip";
    const name = fileName.replace(/\.zip$/i, "");
    const item: DataPackItem_Serialize = {
      instanceId,
      scope,
      fileName,
      name,
      description: "Importado localmente.",
      packFormat: 61,
      iconBase64: null,
      sizeBytes: 512_000,
      isDirectory: false,
      enabled: true,
      hasDataDir: true,
      provider: "local",
      projectId: null,
      versionId: null,
      version: null,
      modifiedAtUtc: new Date().toISOString(),
    };
    const key = dataPackScopeKey(instanceId, scope);
    mockDataPacksByScope[key] = [item, ...(mockDataPacksByScope[key] ?? [])];
    return structuredClone(item);
  },

  async datapackOpenFolder(instanceId: string, scope: DataPackScope): Promise<void> {
    if (isTauriRuntime()) {
      await commands.datapackOpenFolder(instanceId, scope);
      return;
    }
    await delay(80);
  },

  async datapackEnqueueInstall(
    instanceId: string,
    scope: DataPackScope,
    title: string,
    projectId: string | null,
    versionId: string | null,
    preferredChannel: ReleaseChannel | null,
  ): Promise<ContentQueueItem_Serialize> {
    if (isTauriRuntime()) {
      return commands.datapackEnqueueInstall(
        instanceId,
        scope,
        title,
        projectId,
        versionId,
        preferredChannel,
      );
    }
    const taskId = `dp_${Date.now()}`;
    const qItem: ContentQueueItem_Serialize = {
      taskId,
      instanceId,
      projectId,
      versionId,
      title,
      status: "installed",
      current: 1,
      total: 1,
      dependenciesCount: 0,
      error: null,
      updatedAtUtc: new Date().toISOString(),
    };
    const key = dataPackScopeKey(instanceId, scope);
    const existing = mockDataPacksByScope[key] ?? [];
    if (!existing.some((p) => p.projectId && p.projectId === projectId)) {
      mockDataPacksByScope[key] = [
        {
          instanceId,
          scope,
          fileName: `${title.toLowerCase().replace(/\s+/g, "-")}.zip`,
          name: title,
          description: "Instalado via Modrinth.",
          packFormat: 61,
          iconBase64: null,
          sizeBytes: 1_240_000,
          isDirectory: false,
          enabled: true,
          hasDataDir: true,
          provider: "modrinth",
          projectId,
          versionId: versionId ?? "v1.0.0",
          version: "1.0.0",
          modifiedAtUtc: new Date().toISOString(),
        },
        ...existing,
      ];
    }
    mockQueue = [qItem, ...mockQueue];
    emitMockQueue();
    return qItem;
  },

  async datapackCopyGlobalToWorld(
    instanceId: string,
    worldFolder: string,
    fileNames: string[] | null,
  ): Promise<DataPackCopyResult> {
    if (isTauriRuntime()) {
      return commands.datapackCopyGlobalToWorld(instanceId, worldFolder, fileNames);
    }
    await delay(140);
    const globals = (mockDataPacksByScope[`${instanceId}:global`] ?? []).filter(
      (p) => p.enabled && (!fileNames || fileNames.includes(p.fileName)),
    );
    const worldKey = `${instanceId}:world:${worldFolder}`;
    const worldList = mockDataPacksByScope[worldKey] ?? [];
    const existingNames = new Set(worldList.map((p) => p.fileName));
    let copiedCount = 0;
    let skippedExisting = 0;
    for (const g of globals) {
      if (existingNames.has(g.fileName)) {
        skippedExisting += 1;
      } else {
        worldList.unshift({
          ...structuredClone(g),
          scope: { kind: "world", worldFolder },
        });
        copiedCount += 1;
      }
    }
    mockDataPacksByScope[worldKey] = worldList;
    return { worldFolder, copiedCount, skippedExisting };
  },

  async pickMrpackFile(): Promise<string | null> {
    if (isTauriRuntime()) {
      const selected = await openDialog({
        multiple: false,
        directory: false,
        title: "Selecionar Modpack (.mrpack)",
        filters: [{ name: "Modrinth Modpack", extensions: ["mrpack"] }],
      });
      return typeof selected === "string" ? selected : null;
    }
    return "C:\\Downloads\\Fabulously-Optimized-6.2.1.mrpack";
  },

  async pickInstanceArchiveFile(): Promise<string | null> {
    if (isTauriRuntime()) {
      const selected = await openDialog({
        multiple: false,
        directory: false,
        title: "Selecionar Instancia ou Modpack (.zip / .mrpack)",
        filters: [
          { name: "Instancia / Modpack", extensions: ["zip", "mrpack"] },
          { name: "Onyx / Prism (.zip)", extensions: ["zip"] },
          { name: "Modrinth Modpack (.mrpack)", extensions: ["mrpack"] },
        ],
      });
      return typeof selected === "string" ? selected : null;
    }
    const mockPaths = [
      "C:\\Downloads\\Prism-Cobblemon-1.21.1.zip",
      "C:\\Downloads\\Fabulously-Optimized-6.2.1.mrpack",
      "C:\\Downloads\\Onyx-Survival-Backup.zip",
      "C:\\Downloads\\CurseForge-RLCraft.zip",
    ];
    const idx = mockArchivePickCounter % mockPaths.length;
    mockArchivePickCounter += 1;
    return mockPaths[idx];
  },

  async pickSaveMrpackPath(defaultName: string): Promise<string | null> {
    const safeName = defaultName.replace(/[<>:"/\\|?*]+/g, "-").trim() || "modpack";
    const suggested = safeName.endsWith(".mrpack") ? safeName : `${safeName}.mrpack`;
    if (isTauriRuntime()) {
      const selected = await saveDialog({
        title: "Exportar Modpack (.mrpack)",
        defaultPath: suggested,
        filters: [{ name: "Modrinth Modpack", extensions: ["mrpack"] }],
      });
      return typeof selected === "string" ? selected : null;
    }
    return `C:\\Exports\\${suggested}`;
  },

  async pickSaveZipPath(defaultName: string): Promise<string | null> {
    const safeName = defaultName.replace(/[<>:"/\\|?*]+/g, "-").trim() || "instance";
    const suggested = safeName.endsWith(".zip") ? safeName : `${safeName}.zip`;
    if (isTauriRuntime()) {
      const selected = await saveDialog({
        title: "Exportar Instancia Onyx (.zip)",
        defaultPath: suggested,
        filters: [{ name: "Arquivo ZIP Onyx", extensions: ["zip"] }],
      });
      return typeof selected === "string" ? selected : null;
    }
    return `C:\\Exports\\${suggested}`;
  },

  async pickSkinFile(): Promise<string | null> {
    if (isTauriRuntime()) {
      const selected = await openDialog({
        multiple: false,
        directory: false,
        title: "Selecionar Skin Minecraft (.png)",
        filters: [{ name: "Minecraft Skin PNG", extensions: ["png"] }],
      });
      return typeof selected === "string" ? selected : null;
    }
    return "C:\\Downloads\\Onyx-Ranger-Skin.png";
  },

  async skinLibraryList(): Promise<LocalSkinEntry[]> {
    if (isTauriRuntime()) return commands.skinLibraryList();
    return structuredClone(mockSkinLibrary);
  },

  async skinLibraryAdd(
    name: string,
    sourcePath: string,
    variant: SkinVariant,
  ): Promise<LocalSkinEntry> {
    if (isTauriRuntime()) return commands.skinLibraryAdd(name, sourcePath, variant);
    await delay(140);
    const entry: LocalSkinEntry = {
      id: `skin_${Date.now()}`,
      name: name.trim() || "Nova Skin",
      variant,
      filePath: sourcePath,
      sha256: `sha_${Date.now()}`,
      convertedFromLegacy: sourcePath.toLowerCase().includes("legacy"),
      createdAtUtc: new Date().toISOString(),
      avatarBase64: makeMockAvatarSvgBase64("#2A2A3B", "#E0A958"),
      previewFrontBase64: makeMockFrontSvgBase64("#243040", "#E0A958", "#2A2A3B"),
    };
    mockSkinLibrary = [entry, ...mockSkinLibrary];
    return structuredClone(entry);
  },

  async skinLibraryUpdate(
    skinId: string,
    name: string | null,
    variant: SkinVariant | null,
  ): Promise<LocalSkinEntry> {
    if (isTauriRuntime()) return commands.skinLibraryUpdate(skinId, name, variant);
    const target = mockSkinLibrary.find((s) => s.id === skinId);
    if (!target) throw { code: "NOT_FOUND", details: { entity: "skin", id: skinId } };
    if (name !== null) target.name = name;
    if (variant !== null) target.variant = variant;
    return structuredClone(target);
  },

  async skinLibraryRemove(skinId: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.skinLibraryRemove(skinId);
      return;
    }
    mockSkinLibrary = mockSkinLibrary.filter((s) => s.id !== skinId);
  },

  async skinPreviewFile(sourcePath: string, variant: SkinVariant): Promise<SkinPreview> {
    if (isTauriRuntime()) return commands.skinPreviewFile(sourcePath, variant);
    await delay(120);
    return {
      textureBase64: makeMockSkinDataBase64("#243040", "#E0A958", "#2A2A3B"),
      avatarBase64: makeMockAvatarSvgBase64("#2A2A3B", "#E0A958"),
      previewFrontBase64: makeMockFrontSvgBase64("#243040", "#E0A958", "#2A2A3B"),
      variant,
      convertedFromLegacy: sourcePath.toLowerCase().includes("legacy"),
    };
  },

  async accountGetVisuals(accountId: string): Promise<AccountProfileVisuals_Serialize> {
    if (isTauriRuntime()) return commands.accountGetVisuals(accountId);
    await delay(100);
    const acc = mockAccounts.find((a) => a.id === accountId);
    if (!acc) throw { code: "NOT_FOUND", details: { entity: "account", id: accountId } };
    const palette = mockAccountSkinPalette[accountId] ?? {
      primary: "#1E202B",
      accent: "#E0A958",
      hair: "#1F202B",
    };
    const capeColors: Record<string, [string, string]> = {
      "cape-migrator": ["#8B1E24", "#E0A958"],
      "cape-cherry": ["#C85A82", "#F7C5D8"],
      "cape-15th": ["#2D5A27", "#8ED081"],
    };
    return {
      account: structuredClone(acc),
      skinPreview: {
        textureBase64: makeMockSkinDataBase64(palette.primary, palette.accent, palette.hair),
        avatarBase64: makeMockAvatarSvgBase64(palette.hair, palette.accent),
        previewFrontBase64: makeMockFrontSvgBase64(palette.primary, palette.accent, palette.hair),
        variant: acc.skinVariant,
        convertedFromLegacy: false,
      },
      capes: acc.capes.map((c) => {
        const [bg, stripe] = capeColors[c.id] ?? ["#252531", "#E0A958"];
        const tex = makeMockCapeBase64(bg, stripe);
        return {
          id: c.id,
          alias: c.alias,
          url: c.url,
          active: acc.activeCapeId === c.id,
          textureBase64: tex,
          previewBase64: tex,
        };
      }),
    };
  },

  async accountUploadSkin(
    accountId: string,
    sourcePath: string,
    variant: SkinVariant,
  ): Promise<Account_Serialize> {
    if (isTauriRuntime()) return commands.accountUploadSkin(accountId, sourcePath, variant);
    await delay(220);
    const acc = mockAccounts.find((a) => a.id === accountId);
    if (!acc) throw { code: "NOT_FOUND", details: { entity: "account", id: accountId } };
    acc.skinPath = sourcePath;
    acc.skinVariant = variant;
    mockAccountSkinPalette[accountId] =
      variant === "slim"
        ? { primary: "#2B223B", accent: "#38BDF8", hair: "#3B2418" }
        : { primary: "#243040", accent: "#E0A958", hair: "#1F202B" };
    return structuredClone(acc);
  },

  async accountResetSkin(accountId: string): Promise<Account_Serialize> {
    if (isTauriRuntime()) return commands.accountResetSkin(accountId);
    await delay(180);
    const acc = mockAccounts.find((a) => a.id === accountId);
    if (!acc) throw { code: "NOT_FOUND", details: { entity: "account", id: accountId } };
    acc.skinPath = null;
    acc.skinVariant = "classic";
    mockAccountSkinPalette[accountId] = { primary: "#2E6A8E", accent: "#38BDF8", hair: "#3B2718" };
    return structuredClone(acc);
  },

  async accountSetCape(accountId: string, capeId: string | null): Promise<Account_Serialize> {
    if (isTauriRuntime()) return commands.accountSetCape(accountId, capeId);
    await delay(160);
    const acc = mockAccounts.find((a) => a.id === accountId);
    if (!acc) throw { code: "NOT_FOUND", details: { entity: "account", id: accountId } };
    acc.activeCapeId = capeId;
    acc.capes = acc.capes.map((c) => ({ ...c, active: c.id === capeId }));
    return structuredClone(acc);
  },

  async accountSetOfflineSkin(
    accountId: string,
    sourcePath: string | null,
    variant: SkinVariant,
  ): Promise<Account_Serialize> {
    if (isTauriRuntime()) return commands.accountSetOfflineSkin(accountId, sourcePath, variant);
    await delay(120);
    const acc = mockAccounts.find((a) => a.id === accountId);
    if (!acc) throw { code: "NOT_FOUND", details: { entity: "account", id: accountId } };
    acc.skinPath = sourcePath;
    acc.skinVariant = variant;
    mockAccountSkinPalette[accountId] = sourcePath
      ? { primary: "#243040", accent: "#E0A958", hair: "#2A2A3B" }
      : { primary: "#2E6A8E", accent: "#38BDF8", hair: "#3B2718" };
    return structuredClone(acc);
  },

  async accountSetSkinVariant(
    accountId: string,
    variant: SkinVariant,
  ): Promise<Account_Serialize> {
    if (isTauriRuntime()) return commands.accountSetSkinVariant(accountId, variant);
    await delay(140);
    const acc = mockAccounts.find((a) => a.id === accountId);
    if (!acc) throw { code: "NOT_FOUND", details: { entity: "account", id: accountId } };
    acc.skinVariant = variant;
    // Mirror Core behavior in browser preview: sync matching library entry (first entry or matching path)
    const match =
      mockSkinLibrary.find((s) => acc.skinPath && s.filePath === acc.skinPath) ??
      mockSkinLibrary[0];
    if (match) {
      match.variant = variant;
    }
    return structuredClone(acc);
  },

  async skinOnlineSearch(
    query: OnlineSkinSearchQuery_Deserialize,
  ): Promise<OnlineSkinSearchResponse_Serialize> {
    if (isTauriRuntime()) return commands.skinOnlineSearch(query);
    await delay(160);
    const catalog = [
      { uuid: "ms-obsidian-01", shortId: "obs01", name: "Obsidian Warden", primary: "#1A1926", accent: "#E0A958", hair: "#121218", variant: "classic" as SkinVariant, views: 18420, tags: ["dark", "knight", "gold"] },
      { uuid: "ms-quartz-02", shortId: "qtz02", name: "Quartz Alchemist", primary: "#2A2E3F", accent: "#38BDF8", hair: "#3A281E", variant: "slim" as SkinVariant, views: 14110, tags: ["mage", "blue", "fantasy"] },
      { uuid: "ms-sardonyx-03", shortId: "sdx03", name: "Sardonyx Nomad", primary: "#33221D", accent: "#F59E0B", hair: "#1F1714", variant: "classic" as SkinVariant, views: 11250, tags: ["desert", "amber", "rpg"] },
      { uuid: "ms-amethyst-04", shortId: "amt04", name: "Amethyst Seer", primary: "#291E38", accent: "#C084FC", hair: "#241930", variant: "slim" as SkinVariant, views: 9840, tags: ["magic", "purple"] },
      { uuid: "ms-copper-05", shortId: "cpr05", name: "Copper Engineer", primary: "#2C2420", accent: "#F97316", hair: "#4A2C1D", variant: "classic" as SkinVariant, views: 8320, tags: ["steampunk", "create"] },
      { uuid: "ms-frost-06", shortId: "frs06", name: "Glacier Scout", primary: "#1C2B36", accent: "#60A5FA", hair: "#273444", variant: "slim" as SkinVariant, views: 6950, tags: ["winter", "scout"] },
    ];
    const q = (query.query ?? "").trim().toLowerCase();
    const filtered = q
      ? catalog.filter(
          (item) =>
            item.name.toLowerCase().includes(q) ||
            item.tags.some((t) => t.toLowerCase().includes(q)),
        )
      : catalog;
    const ordered = query.sort === "latest" ? [...filtered].reverse() : filtered;
    const start = query.after ? Math.max(0, Number(query.after) || 0) : 0;
    const slice = ordered.slice(start, start + query.limit);
    const nextIdx = start + slice.length;
    return {
      skins: slice.map((item, idx) => ({
        uuid: item.uuid,
        shortId: item.shortId,
        name: item.name,
        textureHash: `hash_${item.uuid}`,
        textureUrl: `data:image/png;base64,${makeMockSkinDataBase64(item.primary, item.accent, item.hair)}`,
        timestampMs: Date.now() - (start + idx) * 86400 * 1000,
      })),
      nextCursor: nextIdx < ordered.length ? String(nextIdx) : null,
    };
  },

  async skinOnlineGetDetail(uuid: string): Promise<OnlineSkinDetail_Serialize> {
    if (isTauriRuntime()) return commands.skinOnlineGetDetail(uuid);
    await delay(130);
    const palettes: Record<string, { name: string; primary: string; accent: string; hair: string; variant: SkinVariant; views: number; tags: string[] }> = {
      "ms-obsidian-01": { name: "Obsidian Warden", primary: "#1A1926", accent: "#E0A958", hair: "#121218", variant: "classic", views: 18420, tags: ["dark", "knight", "gold"] },
      "ms-quartz-02": { name: "Quartz Alchemist", primary: "#2A2E3F", accent: "#38BDF8", hair: "#3A281E", variant: "slim", views: 14110, tags: ["mage", "blue", "fantasy"] },
      "ms-sardonyx-03": { name: "Sardonyx Nomad", primary: "#33221D", accent: "#F59E0B", hair: "#1F1714", variant: "classic", views: 11250, tags: ["desert", "amber", "rpg"] },
      "ms-amethyst-04": { name: "Amethyst Seer", primary: "#291E38", accent: "#C084FC", hair: "#241930", variant: "slim", views: 9840, tags: ["magic", "purple"] },
      "ms-copper-05": { name: "Copper Engineer", primary: "#2C2420", accent: "#F97316", hair: "#4A2C1D", variant: "classic", views: 8320, tags: ["steampunk", "create"] },
      "ms-frost-06": { name: "Glacier Scout", primary: "#1C2B36", accent: "#60A5FA", hair: "#273444", variant: "slim", views: 6950, tags: ["winter", "scout"] },
    };
    const meta = palettes[uuid] ?? palettes["ms-obsidian-01"];
    return {
      uuid,
      shortId: uuid.slice(-5),
      name: meta.name,
      variant: meta.variant,
      textureHash: `hash_${uuid}`,
      textureUrl: `https://textures.minecraft.net/texture/${uuid}`,
      tags: meta.tags,
      views: meta.views,
      preview: {
        textureBase64: makeMockSkinDataBase64(meta.primary, meta.accent, meta.hair),
        avatarBase64: makeMockAvatarSvgBase64(meta.hair, meta.accent),
        previewFrontBase64: makeMockFrontSvgBase64(meta.primary, meta.accent, meta.hair),
        variant: meta.variant,
        convertedFromLegacy: false,
      },
    };
  },

  async skinOnlineLookupPlayer(usernameOrUuid: string): Promise<PlayerSkinLookupResult_Serialize> {
    if (isTauriRuntime()) return commands.skinOnlineLookupPlayer(usernameOrUuid);
    await delay(180);
    const cleaned = usernameOrUuid.trim();
    if (!cleaned) {
      throw { code: "VALIDATION", details: { field: "usernameOrUuid", message: "Informe um nick ou UUID valido." } };
    }
    return {
      uuid: "069a79f444e94726a5befca90e38aaf5",
      username: cleaned,
      variant: "classic",
      skinUrl: `https://textures.minecraft.net/texture/player_${cleaned.toLowerCase()}`,
      capeUrl: null,
      preview: {
        textureBase64: makeMockSkinDataBase64("#1F332B", "#E0A958", "#2B1E14"),
        avatarBase64: makeMockAvatarSvgBase64("#2B1E14", "#E0A958"),
        previewFrontBase64: makeMockFrontSvgBase64("#1F332B", "#E0A958", "#2B1E14"),
        variant: "classic",
        convertedFromLegacy: false,
      },
    };
  },

  async skinOnlinePreviewUrl(textureUrl: string, variant: SkinVariant): Promise<SkinPreview> {
    if (isTauriRuntime()) return commands.skinOnlinePreviewUrl(textureUrl, variant);
    await delay(160);
    if (!textureUrl.trim().startsWith("https://")) {
      throw { code: "VALIDATION", details: { field: "textureUrl", message: "A URL da skin deve usar HTTPS." } };
    }
    return {
      textureBase64: makeMockSkinDataBase64("#2D213B", "#F59E0B", "#1A1822"),
      avatarBase64: makeMockAvatarSvgBase64("#1A1822", "#F59E0B"),
      previewFrontBase64: makeMockFrontSvgBase64("#2D213B", "#F59E0B", "#1A1822"),
      variant,
      convertedFromLegacy: false,
    };
  },

  async skinOnlineImportToLibrary(
    name: string,
    textureUrl: string,
    variant: SkinVariant,
  ): Promise<LocalSkinEntry> {
    if (isTauriRuntime()) return commands.skinOnlineImportToLibrary(name, textureUrl, variant);
    await delay(160);
    const entry: LocalSkinEntry = {
      id: `skin_online_${Date.now()}`,
      name: name.trim() || "Skin Online",
      variant,
      filePath: textureUrl,
      sha256: `sha_online_${Date.now()}`,
      convertedFromLegacy: false,
      createdAtUtc: new Date().toISOString(),
      avatarBase64: makeMockAvatarSvgBase64("#1A1822", "#E0A958"),
      previewFrontBase64: makeMockFrontSvgBase64("#1A1926", "#E0A958", "#1A1822"),
    };
    mockSkinLibrary = [entry, ...mockSkinLibrary];
    return structuredClone(entry);
  },

  async skinOnlineApplyToAccount(
    accountId: string,
    textureUrl: string,
    variant: SkinVariant,
    saveToLibrary: boolean,
    name: string | null,
  ): Promise<OnlineSkinApplyResult_Serialize> {
    if (isTauriRuntime()) {
      return commands.skinOnlineApplyToAccount(accountId, textureUrl, variant, saveToLibrary, name);
    }
    await delay(200);
    const acc = mockAccounts.find((a) => a.id === accountId);
    if (!acc) throw { code: "NOT_FOUND", details: { entity: "account", id: accountId } };
    acc.skinPath = textureUrl;
    acc.skinVariant = variant;
    mockAccountSkinPalette[accountId] = { primary: "#1A1926", accent: "#E0A958", hair: "#121218" };
    let savedSkin: LocalSkinEntry | null = null;
    if (saveToLibrary) {
      savedSkin = await api.skinOnlineImportToLibrary(name?.trim() || "Skin Online", textureUrl, variant);
    }
    return {
      account: structuredClone(acc),
      savedSkin,
    };
  },

  async mrpackInspectFile(mrpackPath: string): Promise<MrpackInspectResult_Serialize> {
    if (isTauriRuntime()) return commands.mrpackInspectFile(mrpackPath);
    await delay(140);
    const fileName = mrpackPath.split(/[\\/]/).pop() ?? "Modpack.mrpack";
    const baseName = fileName.replace(/\.mrpack$/i, "");
    return {
      name: baseName || "Fabulously Optimized",
      versionId: "6.2.1",
      summary: "Pack focado em FPS alto, shaders e compatibilidade fiel ao vanilla.",
      minecraftVersion: "1.21.4",
      loader: "fabric",
      loaderVersion: "0.16.10",
      requiredFilesCount: 42,
      optionalFiles: [
        { path: "mods/zoomify-2.14.2.jar", fileSize: 412_800 },
        { path: "mods/appleskin-fabric-3.0.6.jar", fileSize: 84_200 },
        { path: "resourcepacks/Fast-Better-Grass.zip", fileSize: 1_240_000 },
      ],
      unsupportedFilesCount: 2,
      overridesCount: 18,
      totalDownloadBytes: 68_420_000,
    };
  },

  async mrpackSearchModpacks(query: ModpackSearchQuery_Deserialize): Promise<ModSearchResponse_Serialize> {
    if (isTauriRuntime()) return commands.mrpackSearchModpacks(query);
    await delay(160);
    const catalog: ModSearchResponse_Serialize["hits"] = [
      {
        projectId: "1KVo5zza",
        slug: "fabulously-optimized",
        title: "Fabulously Optimized",
        description: "Improve your graphics and FPS with a simple, faithful Fabric modpack.",
        iconUrl: null,
        author: "robotkoer",
        downloads: 14_820_000,
        categories: ["optimization", "lightweight"],
      },
      {
        projectId: "simply-optimized",
        slug: "sop",
        title: "Simply Optimized",
        description: "A performance-focused modpack that maximizes FPS without altering gameplay.",
        iconUrl: null,
        author: "HyperSoop",
        downloads: 6_340_000,
        categories: ["optimization", "challenging"],
      },
      {
        projectId: "additive",
        slug: "additive",
        title: "Additive",
        description: "Open-source performance and vanilla-plus pack built for Fabric & Quilt.",
        iconUrl: null,
        author: "Devin",
        downloads: 2_910_000,
        categories: ["optimization", "adventure"],
      },
      {
        projectId: "prominence-2",
        slug: "prominence-2-rpg",
        title: "Prominence II [RPG]",
        description: "Skill trees, boss dungeons, quests and custom lore with shaders ready.",
        iconUrl: null,
        author: "LunaPixelStudios",
        downloads: 5_120_000,
        categories: ["adventure", "magic", "quests"],
      },
    ];
    const q = query.query.trim().toLowerCase();
    const filtered = q
      ? catalog.filter(
          (item) =>
            item.title.toLowerCase().includes(q) ||
            item.description.toLowerCase().includes(q) ||
            item.author.toLowerCase().includes(q),
        )
      : catalog;
    const sliced = filtered.slice(query.offset, query.offset + query.limit);
    return {
      hits: sliced,
      totalHits: filtered.length,
      offset: query.offset,
      limit: query.limit,
    };
  },

  async mrpackListModpackVersions(
    projectId: string,
    minecraftVersion: string | null,
    loader: LoaderKind | null,
  ): Promise<ModVersionSummary_Serialize[]> {
    if (isTauriRuntime()) {
      return commands.mrpackListModpackVersions(projectId, minecraftVersion, loader);
    }
    await delay(120);
    return [
      {
        versionId: `${projectId}-v6.2.1`,
        projectId,
        versionNumber: "6.2.1",
        name: "6.2.1 (MC 1.21.4 Fabric)",
        releaseType: "release",
        datePublishedUtc: new Date(Date.now() - 86400 * 1000 * 3).toISOString(),
        fileName: `${projectId}-6.2.1.mrpack`,
        fileSize: 284_000,
        sha512: "a".repeat(128),
        changelog: "### Novidades\n- Atualizado Sodium para 0.6.5\n- Corrigido conflito de shaders com Iris",
        dependencies: [],
      },
      {
        versionId: `${projectId}-v6.1.0`,
        projectId,
        versionNumber: "6.1.0",
        name: "6.1.0 (MC 1.21.1 Fabric)",
        releaseType: "release",
        datePublishedUtc: new Date(Date.now() - 86400 * 1000 * 18).toISOString(),
        fileName: `${projectId}-6.1.0.mrpack`,
        fileSize: 270_000,
        sha512: "b".repeat(128),
        changelog: "Atualizacao de manutencao para 1.21.1.",
        dependencies: [],
      },
    ];
  },

  async mrpackImportFile(
    mrpackPath: string,
    input: MrpackImportInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<MrpackImportResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.mrpackImportFile(mrpackPath, input, taskId, ch);
    }
    const inspected = await api.mrpackInspectFile(mrpackPath);
    const steps: [string, number, number, string][] = [
      ["validate", 1, 4, "Validando manifesto e protecao contra path traversal..."],
      ["download", 2, 4, "Baixando 42 arquivos do modpack em paralelo..."],
      ["overrides", 3, 4, "Aplicando overrides/ e client-overrides/..."],
      ["finalize", 4, 4, "Registrando instancia e indice de arquivos..."],
    ];
    for (const [step, current, total, message] of steps) {
      if (cancelledTasks.has(taskId)) {
        cancelledTasks.delete(taskId);
        throw { code: "CANCELLED" };
      }
      onProgress({ taskId, kind: "mrpack_import", step, state: "running", current, total, bytesPerSec: null, message });
      await delay(220);
    }
    const id = `01JONYXMR${Date.now()}`;
    const created: InstanceManifest_Serialize = {
      schemaVersion: 1,
      id,
      name: input.name?.trim() || inspected.name,
      iconKey: input.iconKey || "crystal",
      notes: inspected.summary ?? "",
      groupId: null,
      minecraftVersion: inspected.minecraftVersion,
      loader: inspected.loader,
      loaderVersion: inspected.loaderVersion,
      components: [{ uid: "net.minecraft", version: inspected.minecraftVersion, dependencyOnly: false, disabled: false }],
      overrides: {
        memory: null,
        window: null,
        javaPath: null,
        ignoreJavaCompatibility: null,
        jvmArgs: null,
        env: null,
        preLaunchCommand: null,
        postExitCommand: null,
        accountId: null,
        globalDataPacksEnabled: null,
        globalDataPacksPath: null,
      },
      createdAtUtc: new Date().toISOString(),
      lastLaunchedAtUtc: null,
      totalPlaytimeSecs: 0,
      managedPack: {
        provider: "modrinth",
        projectId: null,
        versionId: null,
        name: inspected.name,
        versionNumber: inspected.versionId,
        summary: inspected.summary,
      },
    };
    mockInstances.unshift({ ...created, runState: "idle" });
    onProgress({ taskId, kind: "mrpack_import", step: "done", state: "succeeded", current: 4, total: 4, bytesPerSec: null, message: "Modpack importado" });
    return {
      manifest: created,
      filesDownloaded: inspected.requiredFilesCount,
      optionalSkipped: input.optionalPolicy === "skip" ? inspected.optionalFiles.length : 0,
      unsupportedSkipped: inspected.unsupportedFilesCount,
      overridesApplied: inspected.overridesCount,
    };
  },

  async mrpackInstallFromModrinth(
    projectId: string,
    versionId: string | null,
    input: MrpackImportInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<MrpackImportResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.mrpackInstallFromModrinth(projectId, versionId, input, taskId, ch);
    }
    const steps: [string, number, number, string][] = [
      ["resolve", 1, 4, "Baixando arquivo .mrpack do Modrinth..."],
      ["download", 2, 4, "Baixando mods e packs em paralelo..."],
      ["overrides", 3, 4, "Aplicando overrides/ e configuracoes..."],
      ["finalize", 4, 4, "Finalizando instancia..."],
    ];
    for (const [step, current, total, message] of steps) {
      if (cancelledTasks.has(taskId)) {
        cancelledTasks.delete(taskId);
        throw { code: "CANCELLED" };
      }
      onProgress({ taskId, kind: "mrpack_install", step, state: "running", current, total, bytesPerSec: null, message });
      await delay(240);
    }
    const id = `01JONYXMP${Date.now()}`;
    const packName = input.name?.trim() || "Fabulously Optimized";
    const created: InstanceManifest_Serialize = {
      schemaVersion: 1,
      id,
      name: packName,
      iconKey: input.iconKey || "spark",
      notes: "",
      groupId: null,
      minecraftVersion: "1.21.4",
      loader: "fabric",
      loaderVersion: "0.16.10",
      components: [
        { uid: "net.minecraft", version: "1.21.4", dependencyOnly: false, disabled: false },
        { uid: "net.fabricmc.fabric-loader", version: "0.16.10", dependencyOnly: false, disabled: false },
      ],
      overrides: {
        memory: null,
        window: null,
        javaPath: null,
        ignoreJavaCompatibility: null,
        jvmArgs: null,
        env: null,
        preLaunchCommand: null,
        postExitCommand: null,
        accountId: null,
        globalDataPacksEnabled: null,
        globalDataPacksPath: null,
      },
      createdAtUtc: new Date().toISOString(),
      lastLaunchedAtUtc: null,
      totalPlaytimeSecs: 0,
      managedPack: {
        provider: "modrinth",
        projectId,
        versionId: versionId ?? `${projectId}-v6.2.1`,
        name: packName,
        versionNumber: "6.2.1",
        summary: "Instalado via Modrinth",
      },
    };
    mockInstances.unshift({ ...created, runState: "idle" });
    onProgress({ taskId, kind: "mrpack_install", step: "done", state: "succeeded", current: 4, total: 4, bytesPerSec: null, message: "Modpack instalado" });
    return {
      manifest: created,
      filesDownloaded: 42,
      optionalSkipped: input.optionalPolicy === "skip" ? 3 : 0,
      unsupportedSkipped: 1,
      overridesApplied: 18,
    };
  },

  async mrpackCheckUpdate(
    instanceId: string,
    channel: ReleaseChannel | null,
  ): Promise<MrpackUpdateCheckResult_Serialize> {
    if (isTauriRuntime()) return commands.mrpackCheckUpdate(instanceId, channel);
    await delay(180);
    const inst = mockInstances.find((i) => i.id === instanceId);
    if (!inst || !inst.managedPack) {
      throw { code: "NOT_FOUND", details: { entity: "managedPack", id: instanceId } };
    }
    return {
      instanceId,
      managedPack: structuredClone(inst.managedPack),
      updateAvailable: true,
      latestVersion: {
        versionId: "mp-new-2.5.0",
        projectId: inst.managedPack.projectId ?? "fabulously-optimized",
        versionNumber: "2.5.0",
        name: "2.5.0 (Atualizacao Incremental)",
        releaseType: channel ?? "release",
        datePublishedUtc: new Date(Date.now() - 86400 * 1000).toISOString(),
        fileName: "pack-2.5.0.mrpack",
        fileSize: 310_000,
        sha512: "c".repeat(128),
        changelog: "### Alteracoes\n- Atualizados 4 mods de performance\n- Novo shader preset opcional",
        dependencies: [],
      },
    };
  },

  async mrpackUpdateInstance(
    instanceId: string,
    input: MrpackUpdateInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<MrpackUpdateResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.mrpackUpdateInstance(instanceId, input, taskId, ch);
    }
    const inst = mockInstances.find((i) => i.id === instanceId);
    if (!inst) throw { code: "NOT_FOUND", details: { entity: "instance", id: instanceId } };
    onProgress({ taskId, kind: "mrpack_update", step: "diff", state: "running", current: 1, total: 3, bytesPerSec: null, message: "Calculando diff de hashes..." });
    await delay(220);
    onProgress({ taskId, kind: "mrpack_update", step: "download", state: "running", current: 2, total: 3, bytesPerSec: null, message: "Baixando apenas arquivos alterados..." });
    await delay(240);
    onProgress({ taskId, kind: "mrpack_update", step: "overrides", state: "running", current: 3, total: 3, bytesPerSec: null, message: "Reaplicando overrides..." });
    await delay(180);
    if (inst.managedPack) {
      inst.managedPack.versionNumber = "2.5.0";
      if (input.targetVersionId) inst.managedPack.versionId = input.targetVersionId;
    }
    onProgress({ taskId, kind: "mrpack_update", step: "done", state: "succeeded", current: 3, total: 3, bytesPerSec: null, message: "Atualizacao concluida" });
    return {
      manifest: structuredClone(inst),
      addedCount: 2,
      updatedCount: 4,
      unchangedCount: 36,
      removedCount: 1,
      overridesApplied: 8,
    };
  },

  async mrpackExportInstance(
    instanceId: string,
    input: MrpackExportInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<MrpackExportResult> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.mrpackExportInstance(instanceId, input, taskId, ch);
    }
    onProgress({ taskId, kind: "mrpack_export", step: "hash", state: "running", current: 1, total: 3, bytesPerSec: null, message: "Resolvendo SHA-512 no Modrinth..." });
    await delay(220);
    onProgress({ taskId, kind: "mrpack_export", step: "pack", state: "running", current: 2, total: 3, bytesPerSec: null, message: "Empacotando overrides e indice..." });
    await delay(220);
    onProgress({ taskId, kind: "mrpack_export", step: "done", state: "succeeded", current: 3, total: 3, bytesPerSec: null, message: "Exportacao concluida" });
    return {
      outputPath: input.outputPath,
      indexedFilesCount: 28,
      overridesFilesCount: 14,
      totalSizeBytes: 12_480_000,
    };
  },

  async instanceInspectArchive(archivePath: string): Promise<InstanceArchiveInspectResult_Serialize> {
    if (isTauriRuntime()) {
      return commands.instanceInspectArchive(archivePath);
    }
    await delay(140);
    const lower = archivePath.toLowerCase();
    if (lower.endsWith(".mrpack")) {
      return {
        format: "modrinth",
        supported: true,
        unsupportedReason: null,
        name: "Fabulously Optimized",
        minecraftVersion: "1.21.4",
        loader: "fabric",
        loaderVersion: "0.16.10",
        summary: "Melhore seus graficos e FPS com mods modernos do Modrinth.",
        filesCount: 54,
        totalUncompressedBytes: 62_400_000,
        rootPrefix: null,
      };
    }
    if (lower.includes("curseforge")) {
      return {
        format: "curseforge",
        supported: false,
        unsupportedReason:
          "Modpacks CurseForge (.zip com manifest.json) exigem API comercial da CurseForge e nao sao suportados nesta versao. Exporte como .mrpack (Modrinth) ou .zip Prism/Onyx.",
        name: "RLCraft (CurseForge)",
        minecraftVersion: "1.12.2",
        loader: "forge",
        loaderVersion: "14.23.5.2860",
        summary: null,
        filesCount: 182,
        totalUncompressedBytes: 48_900_000,
        rootPrefix: null,
      };
    }
    if (lower.includes("onyx")) {
      return {
        format: "onyx",
        supported: true,
        unsupportedReason: null,
        name: "Onyx Survival Backup",
        minecraftVersion: "1.21.4",
        loader: "fabric",
        loaderVersion: "0.16.10",
        summary: "Backup completo exportado do Onyx Launcher.",
        filesCount: 148,
        totalUncompressedBytes: 84_200_000,
        rootPrefix: null,
      };
    }
    return {
      format: "prism",
      supported: true,
      unsupportedReason: null,
      name: "Prism Cobblemon 1.21.1",
      minecraftVersion: "1.21.1",
      loader: "neoForge",
      loaderVersion: "21.1.119",
      summary: "Instancia importada do Prism Launcher / MultiMC.",
      filesCount: 214,
      totalUncompressedBytes: 126_500_000,
      rootPrefix: "Prism-Cobblemon-1.21.1/",
    };
  },

  async instanceImportArchive(
    archivePath: string,
    input: InstanceImportArchiveInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<InstanceImportArchiveResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.instanceImportArchive(archivePath, input, taskId, ch);
    }
    const inspected = await this.instanceInspectArchive(archivePath);
    if (!inspected.supported) {
      throw {
        code: "VALIDATION",
        details: {
          field: "archivePath",
          message: inspected.unsupportedReason ?? "Formato de arquivo nao suportado.",
        },
      };
    }
    onProgress({
      taskId,
      kind: "instance_import",
      step: "extract",
      state: "running",
      current: 1,
      total: 3,
      bytesPerSec: null,
      message: "Validando e extraindo arquivos da instancia...",
    });
    await delay(240);
    onProgress({
      taskId,
      kind: "instance_import",
      step: "normalize",
      state: "running",
      current: 2,
      total: 3,
      bytesPerSec: null,
      message: "Normalizando manifesto e overrides portaveis...",
    });
    await delay(220);
    const id = `01JONYXIMP${Date.now().toString(36).toUpperCase()}`;
    const manifest: InstanceManifest_Serialize = {
      schemaVersion: 1,
      id,
      name: input.name?.trim() || inspected.name,
      iconKey: input.iconKey ?? "crystal",
      notes: inspected.summary ?? "",
      groupId: input.groupId ?? null,
      minecraftVersion: inspected.minecraftVersion,
      loader: inspected.loader,
      loaderVersion: inspected.loaderVersion,
      components: [
        { uid: "net.minecraft", version: inspected.minecraftVersion, dependencyOnly: false, disabled: false },
      ],
      overrides: {
        memory: null,
        window: null,
        javaPath: null,
        ignoreJavaCompatibility: null,
        jvmArgs: null,
        env: null,
        preLaunchCommand: null,
        postExitCommand: null,
        accountId: null,
        globalDataPacksEnabled: null,
        globalDataPacksPath: null,
      },
      createdAtUtc: new Date().toISOString(),
      lastLaunchedAtUtc: null,
      totalPlaytimeSecs: 0,
      managedPack:
        inspected.format === "modrinth"
          ? {
              provider: "modrinth",
              projectId: null,
              versionId: null,
              name: inspected.name,
              versionNumber: "6.2.1",
              summary: inspected.summary,
            }
          : null,
    };
    mockInstances.unshift({ ...manifest, runState: "idle" });
    onProgress({
      taskId,
      kind: "instance_import",
      step: "done",
      state: "succeeded",
      current: 3,
      total: 3,
      bytesPerSec: null,
      message: "Instancia importada com sucesso",
    });
    return {
      format: inspected.format,
      manifest: structuredClone(manifest),
      filesExtracted: inspected.filesCount,
      blockedFiles: [],
    };
  },

  async instanceExportZip(
    instanceId: string,
    input: InstanceExportZipInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<InstanceExportZipResult> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.instanceExportZip(instanceId, input, taskId, ch);
    }
    const inst = mockInstances.find((i) => i.id === instanceId);
    if (!inst) throw { code: "NOT_FOUND", details: { entity: "instance", id: instanceId } };
    onProgress({
      taskId,
      kind: "instance_export",
      step: "scan",
      state: "running",
      current: 1,
      total: 3,
      bytesPerSec: null,
      message: "Coletando arquivos selecionados da instancia...",
    });
    await delay(200);
    onProgress({
      taskId,
      kind: "instance_export",
      step: "pack",
      state: "running",
      current: 2,
      total: 3,
      bytesPerSec: null,
      message: "Compactando backup Onyx (.zip)...",
    });
    await delay(240);
    const enabledCount = [
      input.includeMods,
      input.includeConfig,
      input.includeResourcepacks,
      input.includeShaderpacks,
      input.includeDatapacks,
      input.includeSaves,
      input.includeScreenshots,
      input.includeOptionsTxt,
      input.includeServersDat,
      input.includeLogs,
    ].filter(Boolean).length;
    onProgress({
      taskId,
      kind: "instance_export",
      step: "done",
      state: "succeeded",
      current: 3,
      total: 3,
      bytesPerSec: null,
      message: "Backup .zip concluido",
    });
    return {
      outputPath: input.outputPath,
      filesPacked: Math.max(1, enabledCount * 14),
      totalSizeBytes: Math.max(250_000, enabledCount * 4_200_000),
    };
  },

  async instanceClone(
    sourceId: string,
    input: CloneInstanceInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<CloneInstanceResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.instanceClone(sourceId, input, taskId, ch);
    }
    const src = mockInstances.find((i) => i.id === sourceId);
    if (!src) throw { code: "NOT_FOUND", details: { entity: "instance", id: sourceId } };
    const newId = `01JONYXCLONE${Date.now().toString(36).toUpperCase()}`;
    const clonedName =
      input.name && input.name.trim().length > 0 ? input.name.trim() : `${src.name} (Copy)`;
    const manifest: InstanceManifest_Serialize = {
      schemaVersion: 1,
      id: newId,
      name: clonedName,
      iconKey: input.iconKey && input.iconKey.trim().length > 0 ? input.iconKey.trim() : src.iconKey,
      notes: "",
      groupId: input.groupId !== undefined ? input.groupId : src.groupId,
      minecraftVersion: src.minecraftVersion,
      loader: src.loader,
      loaderVersion: src.loaderVersion,
      components: [],
      overrides: {
        memory: null,
        window: null,
        javaPath: null,
        ignoreJavaCompatibility: null,
        jvmArgs: null,
        env: null,
        preLaunchCommand: null,
        postExitCommand: null,
        accountId: null,
        globalDataPacksEnabled: null,
        globalDataPacksPath: null,
      },
      createdAtUtc: new Date().toISOString(),
      lastLaunchedAtUtc: src.lastLaunchedAtUtc,
      totalPlaytimeSecs: src.totalPlaytimeSecs,
      managedPack: src.managedPack ?? null,
    };
    mockInstances.unshift({ ...manifest, runState: "idle" });
    onProgress({
      taskId,
      kind: "instance_clone",
      step: "done",
      state: "succeeded",
      current: 1,
      total: 1,
      bytesPerSec: null,
      message: `Instancia '${clonedName}' clonada com sucesso.`,
    });
    return {
      manifest: structuredClone(manifest),
      filesCopied: 12,
      totalBytesCopied: 4_800_000,
      skippedLockedFiles: 0,
    };
  },

  async worldListBackups(
    instanceId: string,
    folderName: string | null = null,
  ): Promise<WorldBackupEntry[]> {
    if (isTauriRuntime()) return commands.worldListBackups(instanceId, folderName);
    return [];
  },

  async worldDeleteBackup(
    instanceId: string,
    backupFileName: string,
    moveToTrash = true,
  ): Promise<void> {
    if (isTauriRuntime()) {
      await commands.worldDeleteBackup(instanceId, backupFileName, moveToTrash);
    }
  },

  async worldRestoreBackup(
    instanceId: string,
    input: WorldRestoreInput_Deserialize,
  ): Promise<WorldRestoreResult_Serialize> {
    if (isTauriRuntime()) return commands.worldRestoreBackup(instanceId, input);
    const worlds = mockWorldsByInstance[instanceId] ?? [];
    const fallbackWorld = worlds[0] ?? {
      folderName: input.targetFolderName ?? "RestoredWorld",
      name: input.targetFolderName ?? "Restored World",
      gameMode: "survival" as const,
      hardcore: false,
      allowCommands: false,
      lastPlayedAtUtc: new Date().toISOString(),
      minecraftVersion: "1.21.4",
      seed: null,
      sizeBytes: 12_000_000,
      iconBase64: null,
      corrupted: false,
      supportsQuickPlay: true,
    };
    return {
      world: structuredClone(fallbackWorld),
      backupFileName: input.backupFileName,
      mode: input.mode,
    };
  },

  async worldImportZip(
    instanceId: string,
    zipPath: string,
    targetFolderName: string | null = null,
  ): Promise<WorldImportResult_Serialize> {
    if (isTauriRuntime()) return commands.worldImportZip(instanceId, zipPath, targetFolderName);
    const stem =
      targetFolderName?.trim() ||
      zipPath.replace(/\\/g, "/").split("/").pop()?.replace(/\.zip$/i, "") ||
      "ImportedWorld";
    const world: WorldSummary_Serialize = {
      folderName: stem,
      name: stem,
      gameMode: "survival",
      hardcore: false,
      allowCommands: false,
      lastPlayedAtUtc: new Date().toISOString(),
      minecraftVersion: "1.21.4",
      seed: null,
      sizeBytes: 8_400_000,
      iconBase64: null,
      corrupted: false,
      supportsQuickPlay: true,
    };
    mockWorldsByInstance[instanceId] = [world, ...(mockWorldsByInstance[instanceId] ?? [])];
    return { world: structuredClone(world), filesExtracted: 18 };
  },

  async worldExportZip(
    instanceId: string,
    folderName: string,
    outputPath: string,
  ): Promise<WorldExportResult> {
    if (isTauriRuntime()) return commands.worldExportZip(instanceId, folderName, outputPath);
    return {
      folderName,
      outputPath,
      filesPacked: 18,
      sizeBytes: 8_400_000,
    };
  },

  async instanceBackupCreate(
    instanceId: string,
    input: CreateInstanceBackupInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<InstanceBackupEntry_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.instanceBackupCreate(instanceId, input, taskId, ch);
    }
    const inst = mockInstances.find((i) => i.id === instanceId);
    if (!inst) throw { code: "NOT_FOUND", details: { entity: "instance", id: instanceId } };
    const id = `01JONYXSNAP${Date.now().toString(36).toUpperCase()}`;
    onProgress({
      taskId,
      kind: "instance_backup",
      step: "done",
      state: "succeeded",
      current: 1,
      total: 1,
      bytesPerSec: null,
      message: `Snapshot da instancia '${inst.name}' concluido.`,
    });
    return {
      id,
      instanceId,
      instanceName: inst.name,
      fileName: `${id}.zip`,
      backupPath: `backups/${instanceId}/${id}.zip`,
      reason: "manual",
      note: input.note ?? null,
      minecraftVersion: inst.minecraftVersion,
      loader: inst.loader,
      loaderVersion: inst.loaderVersion,
      includesSaves: input.includeSaves ?? true,
      includesScreenshots: input.includeScreenshots ?? false,
      filesCount: 24,
      sizeBytes: 18_500_000,
      createdAtUtc: new Date().toISOString(),
    };
  },

  async instanceBackupList(instanceId: string | null = null): Promise<InstanceBackupEntry_Serialize[]> {
    if (isTauriRuntime()) return commands.instanceBackupList(instanceId);
    return [];
  },

  async instanceBackupDelete(
    instanceId: string,
    backupId: string,
    moveToTrash = true,
  ): Promise<void> {
    if (isTauriRuntime()) {
      await commands.instanceBackupDelete(instanceId, backupId, moveToTrash);
    }
  },

  async instanceBackupRestore(
    instanceId: string,
    input: RestoreInstanceBackupInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<RestoreInstanceBackupResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.instanceBackupRestore(instanceId, input, taskId, ch);
    }
    const inst = mockInstances.find((i) => i.id === instanceId);
    if (!inst) throw { code: "NOT_FOUND", details: { entity: "instance", id: instanceId } };
    onProgress({
      taskId,
      kind: "instance_restore",
      step: "done",
      state: "succeeded",
      current: 1,
      total: 1,
      bytesPerSec: null,
      message: `Instancia '${inst.name}' restaurada com sucesso.`,
    });
    return {
      manifest: structuredClone(inst) as unknown as InstanceManifest_Serialize,
      backupId: input.backupId,
      mode: input.mode,
      filesRestored: 24,
    };
  },

  async instanceBackupPrune(instanceId: string | null = null): Promise<PruneBackupsResult> {
    if (isTauriRuntime()) return commands.instanceBackupPrune(instanceId);
    return { removedSnapshots: 0, freedBytes: 0 };
  },

  async curseforgeSetApiKey(apiKey: string | null): Promise<CurseforgeApiKeyStatus> {
    if (isTauriRuntime()) return commands.curseforgeSetApiKey(apiKey);
    return {
      configured: Boolean(apiKey && apiKey.trim().length > 0),
      source: apiKey && apiKey.trim().length > 0 ? "dpapi" : "bundled",
    };
  },

  async curseforgeGetApiKeyStatus(): Promise<CurseforgeApiKeyStatus> {
    if (isTauriRuntime()) return commands.curseforgeGetApiKeyStatus();
    return { configured: true, source: "bundled" };
  },

  async curseforgeSearch(
    query: CurseforgeSearchQuery_Deserialize,
  ): Promise<CurseforgeSearchResponse_Serialize> {
    if (isTauriRuntime()) return commands.curseforgeSearch(query);
    return {
      hits: [],
      totalCount: 0,
      offset: query.offset,
      limit: query.limit,
    };
  },

  async curseforgeGetProject(modId: number): Promise<CurseforgeProjectDetail_Serialize> {
    if (isTauriRuntime()) return commands.curseforgeGetProject(modId);
    return {
      summary: {
        modId,
        slug: `mod-${modId}`,
        name: `CurseForge Mod ${modId}`,
        summary: "Preview mock project",
        iconUrl: null,
        websiteUrl: null,
        author: "CurseForge",
        downloadCount: 0,
        classId: 6,
        categories: [],
      },
      descriptionHtml: "<p>Preview mock description</p>",
    };
  },

  async curseforgeListFiles(
    modId: number,
    minecraftVersion: string | null,
    loader: LoaderKind | null,
  ): Promise<CurseforgeFileSummary_Serialize[]> {
    if (isTauriRuntime()) return commands.curseforgeListFiles(modId, minecraftVersion, loader);
    return [];
  },

  async curseforgeInstallFile(
    instanceId: string,
    modId: number,
    fileId: number,
    kind: CurseforgeContentKind,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<CurseforgeInstallFileResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.curseforgeInstallFile(instanceId, modId, fileId, kind, taskId, ch);
    }
    onProgress({
      taskId,
      kind: "curseforge_install",
      step: "done",
      state: "succeeded",
      current: 1,
      total: 1,
      bytesPerSec: null,
      message: "Arquivo instalado",
    });
    return {
      installedFiles: [`cf-${modId}-${fileId}.jar`],
      modrinthFallbacksUsed: 0,
      blockedFiles: [],
    };
  },

  async curseforgeImportModpack(
    zipPath: string,
    input: CurseforgeImportModpackInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<CurseforgeImportModpackResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.curseforgeImportModpack(zipPath, input, taskId, ch);
    }
    const imported = await api.instanceImportArchive(
      zipPath,
      {
        name: input.name ?? null,
        groupId: input.groupId ?? null,
        iconKey: input.iconKey ?? null,
      },
      taskId,
      onProgress,
    );
    return {
      manifest: imported.manifest,
      filesDownloaded: imported.filesExtracted,
      modrinthFallbacksUsed: 0,
      overridesApplied: 0,
      blockedFiles: imported.blockedFiles,
    };
  },

  async curseforgeWatchManualDownloads(
    instanceId: string,
    blockedFiles: CurseforgeBlockedFile_Deserialize[],
    downloadsDir: string | null,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<CurseforgeWatchResult_Serialize> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.curseforgeWatchManualDownloads(
        instanceId,
        blockedFiles,
        downloadsDir,
        taskId,
        ch,
      );
    }
    onProgress({
      taskId,
      kind: "curseforge_watch",
      step: "done",
      state: "succeeded",
      current: blockedFiles.length,
      total: Math.max(1, blockedFiles.length),
      bytesPerSec: null,
      message: "Downloads manuais concluidos",
    });
    return {
      resolvedFiles: blockedFiles.map((f) => f.fileName),
      remainingBlocked: [],
    };
  },

  async curseforgeExportModpack(
    instanceId: string,
    input: CurseforgeExportModpackInput_Deserialize,
    taskId: string,
    onProgress: (ev: TaskProgressEvent_Serialize) => void,
  ): Promise<CurseforgeExportModpackResult> {
    if (isTauriRuntime()) {
      const ch = new Channel<TaskProgressEvent_Deserialize>();
      ch.onmessage = (msg) => onProgress(msg as TaskProgressEvent_Serialize);
      return commands.curseforgeExportModpack(instanceId, input, taskId, ch);
    }
    onProgress({
      taskId,
      kind: "curseforge_export",
      step: "done",
      state: "succeeded",
      current: 1,
      total: 1,
      bytesPerSec: null,
      message: "Modpack CurseForge exportado",
    });
    return {
      outputPath: input.outputPath,
      indexedFilesCount: 1,
      overridesFilesCount: 0,
      totalSizeBytes: 128_000,
    };
  },

  async cliTakePendingAction(): Promise<CliAction_Serialize | null> {
    if (isTauriRuntime()) {
      return commands.cliTakePendingAction();
    }
    return null;
  },

  async listenCliAction(handler: (action: CliAction_Serialize) => void): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<CliAction_Serialize>("onyx://cli-action", (event) => {
        handler(event.payload);
      });
    }
    return () => {};
  },

  async settingsSetProxyPassword(password: string | null): Promise<GlobalSettings_Serialize> {
    if (isTauriRuntime()) {
      return commands.settingsSetProxyPassword(password);
    }
    mockSettings = {
      ...mockSettings,
      proxy: {
        ...mockSettings.proxy,
        passwordSecretKey: password ? "proxy:password" : null,
      },
    };
    return structuredClone(mockSettings);
  },

  async launchCheckMemory(instanceId: string): Promise<SystemMemoryCheck_Serialize> {
    if (isTauriRuntime()) {
      return commands.launchCheckMemory(instanceId);
    }
    const inst = mockInstances.find((i) => i.id === instanceId);
    const minMb = inst?.overrides.memory?.minMb ?? mockSettings.memory.minMb;
    const maxMb = inst?.overrides.memory?.maxMb ?? mockSettings.memory.maxMb;
    return {
      configuredMinMb: minMb,
      configuredMaxMb: maxMb,
      availableSystemMb: 12288,
      totalSystemMb: 16384,
      warningEnabled: mockSettings.memory.lowMemWarning,
      lowMemory: maxMb > 11264,
      message: maxMb > 11264 ? "RAM configurada proxima ao limite disponivel." : null,
    };
  },

  async worldRename(
    instanceId: string,
    folderName: string,
    newName: string,
    renameFolder: boolean,
  ): Promise<WorldSummary_Serialize> {
    if (isTauriRuntime()) {
      return commands.worldRename(instanceId, folderName, newName, renameFolder);
    }
    const list = mockWorldsByInstance[instanceId] ?? [];
    const world = list.find((w) => w.folderName === folderName);
    if (!world) {
      throw new Error(`Mundo '${folderName}' nao encontrado`);
    }
    world.name = newName.trim();
    if (renameFolder) {
      world.folderName = newName.trim();
    }
    return structuredClone(world);
  },

  async instanceWindowOpen(
    instanceId: string,
    tab?: string | null,
  ): Promise<InstanceWindowResult> {
    if (isTauriRuntime()) {
      return commands.instanceWindowOpen(instanceId, tab ?? null);
    }
    return {
      label: `instance-${instanceId.toLowerCase()}`,
      instanceId,
      alreadyOpen: false,
    };
  },

  async instanceWindowClose(instanceId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return commands.instanceWindowClose(instanceId);
    }
    return false;
  },

  async instanceWindowFocus(instanceId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return commands.instanceWindowFocus(instanceId);
    }
    return false;
  },

  async instanceWindowList(): Promise<string[]> {
    if (isTauriRuntime()) {
      return commands.instanceWindowList();
    }
    return [];
  },

  async listenInstanceWindowsChanged(
    handler: (ev: { openInstanceIds: string[] }) => void,
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<{ openInstanceIds: string[] }>("instance:windows-changed", (event) => {
        handler(event.payload);
      });
    }
    return () => {};
  },

  async listenInstanceWindowNavigate(
    handler: (ev: { instanceId: string; tab: string }) => void,
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<{ instanceId: string; tab: string }>("instance-window:navigate", (event) => {
        handler(event.payload);
      });
    }
    return () => {};
  },

  async emitInstanceDeleteRequest(instanceId: string, instanceName?: string | null): Promise<void> {
    if (isTauriRuntime()) {
      await emit("instance:delete-requested", {
        instanceId,
        instanceName: instanceName ?? null,
      });
    }
  },

  async listenInstanceDeleteRequest(
    handler: (ev: { instanceId: string; instanceName: string | null }) => void,
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<{ instanceId: string; instanceName: string | null }>(
        "instance:delete-requested",
        (event) => {
          handler(event.payload);
        },
      );
    }
    return () => {};
  },

  async listenInstancesListChanged(handler: () => void): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen("instance:list-changed", () => {
        handler();
      });
    }
    return () => {};
  },

  async listenInstanceStateChanged(handler: (ev: InstanceStateChangedEvent) => void): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<InstanceStateChangedEvent>("instance:state-changed", (event) => {
        handler(event.payload);
      });
    }
    mockListeners.add(handler);
    return () => {
      mockListeners.delete(handler);
    };
  },

  async listenInstanceLogs(handler: (ev: InstanceLogsBatchEvent) => void): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<InstanceLogsBatchEvent>("instance:logs-batch", (event) => {
        handler(event.payload);
      });
    }
    return () => {};
  },
};
