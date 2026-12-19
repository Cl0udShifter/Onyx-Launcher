# Onyx Launcher: Core Contract (v0.1 MVP)

Este documento define a fronteira formal entre o núcleo Rust (`crates/onyx-core`), a casca desktop Tauri (`src-tauri`) e a interface React/TypeScript (`src`).

## 1. Arquitetura de Fronteira e Convenções

- **Isolamento do Core**: `crates/onyx-core` não depende de `tauri` nem de código de UI. Toda regra de negócio, rede, autenticação, Java, launch e persistência vive no core e é testada diretamente via `cargo test`.
- **Casca fina (`src-tauri`)**: apenas traduz Tauri Commands e Channels para chamadas assíncronas do `onyx-core` e exporta tipos TypeScript automaticamente para `src/lib/bindings.ts` via `tauri-specta`.
- **Serialização**: todos os DTOs usam `#[serde(rename_all = "camelCase")]`. Enums de estado usam `rename_all = "camelCase"` ou `SCREAMING_SNAKE_CASE` conforme especificado abaixo.
- **Datas e IDs**: timestamps sempre em UTC (ISO 8601 RFC 3339 ou epoch em segundos/milissegundos explícito no nome do campo); IDs de instância são ULIDs imutáveis desacoplados do nome exibido.
- **Herança de configuração**: em `InstanceOverrides`, `null`/ausente significa herdar o valor de `GlobalSettings`; valor presente sobrescreve apenas para aquela instância.
- **Alvo do MVP**: Windows x64/arm64, Minecraft 1.6+ (invocação direta de `javaw.exe` com `@argfile` em Java 9+ e short-path 8.3 em Java 8, sem `NewLaunch.jar` e sem `JavaCheck.jar`), contas offline liberadas sem exigir conta MSA paga.

## 2. Persistência e Layout em Disco

Resolução do diretório de dados (`dataDir`):
1. Flag CLI `-d` / `--dir`
2. Variável de ambiente `ONYX_DATA_DIR`
3. Modo portátil: `<exeDir>/UserData` (se existir) ou `<exeDir>` (se `portable.txt` existir)
4. Padrão Windows: `%APPDATA%\OnyxLauncher`

Estrutura sob `<dataDir>`:
- `settings.json`: configurações globais (escrita atômica via `.onyx.tmp` + flush + rename com retry/backoff curto no Windows).
- `accounts.json`: metadados públicos de contas (sem tokens em texto claro).
- `groups.json`: grupos visuais de instâncias.
- `secrets/tokens.dpapi`: refresh/access tokens cifrados com Windows DPAPI (`CryptProtectData`, escopo do usuário atual).
- `onyx.db`: banco SQLite em modo WAL com as tabelas:
  - `http_cache` (url, etag, last_modified, sha256, path, expires_at, eternal)
  - `content_index` (id, instance_id, kind, provider, project_id, version_id, filename, sha512, enabled, installed_at)
  - `playtime_sessions` (id, instance_id, started_at, ended_at, duration_secs)
- `meta/`, `libraries/`, `assets/`, `java/`, `skins/` (PNGs separados por hash), `updates/` (cache de releases e instaladores baixados).
- `instances/<ulid>/`:
  - `instance.json`: manifesto tipado da instância (`schemaVersion: 1`).
  - `minecraft/`: `gameRoot` padronizado (`mods/`, `config/`, `saves/`, `resourcepacks/`, `shaderpacks/`, `logs/`, `crash-reports/`).
  - `natives/<pid>/`: extração isolada por processo, removida no `finalize()`.

## 3. Contrato de Erros (`CoreError`)

Todos os Commands retornam `Result<T, CoreError>` (serializado como objeto discriminado por `code`):

```rust
#[serde(tag = "code", content = "details", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CoreError {
    Validation { field: Option<String>, message: String },
    NotFound { entity: String, id: String },
    Conflict { message: String },
    Auth { kind: AuthErrorKind, message: String },
    Network { status: Option<u16>, retry_after_secs: Option<u64>, message: String },
    ChecksumMismatch { path: String, expected: String, actual: String },
    Storage { message: String },
    Java { kind: JavaErrorKind, message: String },
    Launch { step: String, exit_code: Option<i32>, message: String },
    Cancelled,
}
```

Subtipos de erro:
- `AuthErrorKind`: `MsaCancelled`, `DeviceCodeExpired`, `InvalidGrant`, `XErr { code: i64 }`, `NoEntitlement`, `ProfileNotFound`, `OfflineFallback`.
- `JavaErrorKind`: `NotFound`, `IncompatibleMajor { required: Vec<u32>, found: u32 }`, `ValidationTimeout`, `InvalidBinary`.

## 4. Modelos de Dados

### 4.1 Configurações Globais (`GlobalSettings`)
- `schemaVersion: u32` (atual `1`)
- `theme: AppTheme` (`"onyx" | "amethyst" | "emerald" | "sapphire" | "ruby" | "aquamarine" | "quartz" | "topaz"`, padrão `"onyx"`, opcional na desserialização de arquivos legados)
- `memory`: `{ minMb: u32, maxMb: u32, lowMemWarning: bool }`
- `window`: `{ width: u32, height: u32, maximized: bool }`
- `java`: `{ defaultPath: Option<String>, autoSwitch: bool, autoDownload: bool, pinnedByMajor: HashMap<u32, String>, extraJvmArgs: Vec<String> }`
- `console`: `{ showOnLaunch: bool, showOnError: bool, autoClose: bool, maxLines: u32 }`
- `network`: `{ maxConcurrentDownloads: u8, requestTimeoutSecs: u64, retryLimit: u8 }`
- `proxy`: `{ kind: "none" | "system" | "http" | "socks5", host: Option<String>, port: Option<u16>, username: Option<String>, passwordSecretKey: Option<String>, passToJvm: bool }`
- `updates`: `{ autoCheck: bool, checkIntervalHours: u32, includePrerelease: bool, skippedVersion: Option<String>, lastCheckedAtUtc: Option<String> }`
- `backups`: `{ autoBackupBeforeModpackUpdate: bool, autoBackupBeforeVersionChange: bool, maxSnapshotsPerInstance: u32, maxWorldBackupsPerWorld: u32, maxTotalSizeMb: Option<u32>, includeSavesInAutoBackup: bool }` (padrões: `true`, `true`, `5`, `10`, `null`, `false`; `0` em `maxSnapshotsPerInstance`/`maxWorldBackupsPerWorld` significa ilimitado)
- **Armazenamento e Limpeza de Cache**:
  - `StorageCategoryKind`: `"instances" | "libraries" | "assets" | "java" | "backups" | "updates" | "skins" | "meta" | "database"`
  - `StorageCategoryUsage`: `{ kind: StorageCategoryKind, label: String, path: String, sizeBytes: u64, filesCount: u32, cleanableBytes: u64 }`
  - `UnusedJavaRuntime`: `{ major: u32, folderName: String, path: String, sizeBytes: u64 }`
  - `StorageUsageReport`: `{ dataDir: String, totalSizeBytes: u64, categories: Vec<StorageCategoryUsage>, httpCacheTotalEntries: u32, httpCacheExpiredEntries: u32, unusedJavaRuntimes: Vec<UnusedJavaRuntime> }`
  - `StorageCleanupTarget`: `"updates" | "httpCache" | "skinOnlineCache" | "unusedJava"`
  - `StorageCleanupResult`: `{ target: StorageCleanupTarget, removedItems: u32, freedBytes: u64 }`

### 4.2 Autenticação, Contas, Skins e Capes
- `AccountCape`: `{ id: String, alias: String, url: String, active: bool, texturePath: Option<String> }`
- `Account`:
  - `id: String` (UUID 32 hex sem hífens; para offline, UUID v3 MD5 de `"OfflinePlayer:" + username`)
  - `kind: "msa" | "offline"`
  - `username: String`
  - `active: bool`
  - `state: "online" | "offline" | "working" | "disabled" | "errored" | "expired"`
  - `ownsMinecraft: bool`
  - `canPlayMinecraft: bool`
  - `skinPath: Option<String>` (caminho local do PNG em cache)
  - `skinVariant: "classic" | "slim"`
  - `capes: Vec<AccountCape>` (capes da conta MSA com cache local opcional em `skins/capes/`)
  - `activeCapeId: Option<String>`
  - `lastError: Option<String>`
- `DeviceCodeChallenge`: `{ userCode: String, verificationUri: String, expiresAtUtc: String, intervalSecs: u64 }`
- `SkinPreview`: `{ textureBase64: String, avatarBase64: String, previewFrontBase64: String, variant: "classic" | "slim", convertedFromLegacy: bool }` (`textureBase64` é a textura `64x64` normalizada pronta para renderizador 3D na UI; `avatarBase64` é o rosto 2D `64x64` com camada de chapéu; `previewFrontBase64` é o corpo frontal 2D `64x128`)
- `LocalSkinEntry`: `{ id: String, name: String, variant: "classic" | "slim", filePath: String, sha256: String, convertedFromLegacy: bool, createdAtUtc: String, avatarBase64: String, previewFrontBase64: String }` (biblioteca local persistida em `<dataDir>/skins/library.json` e `<dataDir>/skins/library/<id>.png`)
- `AccountCapeVisual`: `{ id: String, alias: String, url: String, active: bool, textureBase64: Option<String>, previewBase64: Option<String> }`
- `AccountProfileVisuals`: `{ account: Account, skinPreview: Option<SkinPreview>, capes: Vec<AccountCapeVisual> }`
- **Skins Online (MineSkin v2, Mojang Player Lookup e URL HTTPS direta)**:
  - `OnlineSkinSort`: `"popular" | "latest"` (padrão `"popular"`)
  - `OnlineSkinSearchQuery`: `{ query?: Option<String>, sort: OnlineSkinSort, after?: Option<String>, limit: u32, namedOnly?: bool }` (`limit` 1..100; `namedOnly` padrão `true` oculta skins sem nome do MineSkin)
  - `OnlineSkinSummary`: `{ uuid: String, shortId: Option<String>, name: Option<String>, textureHash: String, textureUrl: String, timestampMs: u64 }`
  - `OnlineSkinSearchResponse`: `{ skins: Vec<OnlineSkinSummary>, nextCursor: Option<String> }`
  - `OnlineSkinDetail`: `{ uuid: String, shortId: Option<String>, name: Option<String>, variant: "classic" | "slim", textureHash: String, textureUrl: String, tags: Vec<String>, views: u64, preview: SkinPreview }`
  - `PlayerSkinLookupResult`: `{ uuid: String, username: String, variant: "classic" | "slim", skinUrl: String, capeUrl: Option<String>, preview: SkinPreview }`
  - `OnlineSkinApplyResult`: `{ account: Account, savedSkin: Option<LocalSkinEntry> }`

### 4.3 Meta Server e Loaders
- `LoaderKind`: `"vanilla" | "fabric" | "quilt" | "forge" | "neoforge"`
- `MinecraftVersionSummary`: `{ id: String, releaseType: "release" | "snapshot" | "oldBeta" | "oldAlpha", releaseTimeUtc: String, recommended: bool }`
- `LoaderVersionSummary`: `{ loader: LoaderKind, version: String, stable: bool, recommended: bool }`
- `ComponentSpec`: `{ uid: String, version: String, dependencyOnly: bool, disabled: bool }`

### 4.4 Java
- `JavaArch`: `"x64" | "x86" | "arm64"`
- `JavaSource`: `"registry" | "path" | "mojang" | "managed" | "custom"`
- `JavaInstallation`: `{ path: String, version: String, major: u32, vendor: String, arch: JavaArch, source: JavaSource, isValid: bool }`

### 4.5 Instâncias e Grupos
- `InstanceOverrides` (todos os campos `Option<T>`; `null` herda de `GlobalSettings`):
  - `memory: Option<{ minMb: u32, maxMb: u32 }>`
  - `window: Option<{ width: u32, height: u32, maximized: bool }>`
  - `javaPath: Option<String>`
  - `ignoreJavaCompatibility: Option<bool>`
  - `jvmArgs: Option<Vec<String>>`
  - `env: Option<HashMap<String, String>>`
  - `preLaunchCommand: Option<String>`
  - `postExitCommand: Option<String>`
  - `accountId: Option<String>`
  - `globalDataPacksEnabled: Option<bool>`
  - `globalDataPacksPath: Option<String>` (opcional: caminho customizado para a pasta global de data packs, ex: `config/paxi/datapacks`; padrão `<gameRoot>/datapacks/`)
- `ManagedPackMetadata`: `{ provider: String, projectId: Option<String>, versionId: Option<String>, name: String, versionNumber: String, summary: Option<String> }` (presente quando a instância foi importada ou vinculada a um modpack gerenciado, ex: `"modrinth"`).
- `InstanceManifest`:
  - `schemaVersion: u32` (`1`)
  - `id: String` (ULID)
  - `name: String`
  - `iconKey: String` (padrão `"blocks"`; catálogo curado de 24 ícones temáticos de Minecraft/modpacks: `"blocks"`, `"pickaxe"`, `"sword"`, `"compass"`, `"map"`, `"flame"`, `"wand"`, `"gear"`, `"cpu"`, `"trees"`, `"castle"`, `"tent"`, `"skull"`, `"crown"`, `"flask"`, `"book"`, `"hammer"`, `"rocket"`, `"gamepad"`, `"server"`, `"leaf"`, `"sparkles"`, `"anchor"`, `"mountain"`; chaves legadas mantêm fallback seguro na UI)
  - `notes: String`
  - `groupId: Option<String>`
  - `minecraftVersion: String`
  - `loader: LoaderKind`
  - `loaderVersion: Option<String>`
  - `components: Vec<ComponentSpec>`
  - `overrides: InstanceOverrides`
  - `createdAtUtc: String`
  - `lastLaunchedAtUtc: Option<String>`
  - `totalPlaytimeSecs: u64`
  - `managedPack: Option<ManagedPackMetadata>`
- `InstanceSummary`: projeção leve de `InstanceManifest` + `runState: "idle" | "preparing" | "running" | "stopping" | "crashed"` + `managedPack: Option<ManagedPackMetadata>`.
- `InstanceGroup`: `{ id: String, name: String, collapsed: bool, order: u32 }`.
- `UpdateInstanceInput`: `{ name?: String, iconKey?: String, notes?: String, groupId?: Option<String>, minecraftVersion?: String, loader?: LoaderKind, loaderVersion?: Option<String>, overrides?: InstanceOverrides }` (alterar `minecraftVersion`/`loader`/`loaderVersion` recria `components` e retorna `CoreError::Conflict` se a instância estiver rodando).
- `CloneInstanceInput`: `{ name?: Option<String>, groupId?: Option<Option<String>>, iconKey?: Option<String>, includeMods?: bool, includeConfig?: bool, includeSaves?: bool, includeResourcepacks?: bool, includeShaderpacks?: bool, includeDatapacks?: bool, includeOptionsTxt?: bool, includeServersDat?: bool, includeScreenshots?: bool }` (todos os filtros `include*` têm padrão `true`; arquivos/pastas extras na raiz de `minecraft/` como `kubejs/` e `defaultconfigs/` também são copiados, excluindo caches temporários `logs/`, `crash-reports/`, `natives/`, `.fabric/`, `.mixin.out/` e `saves/*/session.lock`).
- `CloneInstanceResult`: `{ manifest: InstanceManifest, filesCopied: u32, totalBytesCopied: u64, skippedLockedFiles: u32 }`.
- `InstanceContentCounts`: `{ modsEnabled: u32, modsTotal: u32, worldsCount: u32, serversCount: u32, resourcepacksCount: u32, shaderpacksCount: u32, screenshotsCount: u32 }`.
- `PlaytimeSessionDto`: `{ id: String, startedAtUtc: String, endedAtUtc: String, durationSecs: u64 }`.
- `InstanceOverview`: `{ manifest: InstanceManifest, runState: InstanceRunState, counts: InstanceContentCounts, diskUsageBytes: u64, recentSessions: Vec<PlaytimeSessionDto>, effectiveMemory: MemoryOverride, memoryIsOverride: bool, effectiveJava: Option<JavaInstallation>, javaIsOverride: bool, supportsQuickPlay: bool }`.
- **Importação e Exportação de Instâncias (`.zip` Onyx, Prism/MultiMC e `.mrpack`)**:
  - `InstanceArchiveFormat`: `"onyx" | "prism" | "modrinth" | "curseforge"`
  - `InstanceArchiveInspectResult`: `{ format: InstanceArchiveFormat, supported: bool, unsupportedReason: Option<String>, name: String, minecraftVersion: String, loader: LoaderKind, loaderVersion: Option<String>, summary: Option<String>, filesCount: u32, totalUncompressedBytes: u64, rootPrefix: Option<String> }`
  - `InstanceImportArchiveInput`: `{ name?: Option<String>, groupId?: Option<String>, iconKey?: Option<String>, mrpackOptionalPolicy?: Option<MrpackOptionalPolicy>, mrpackSelectedOptionalPaths?: Option<Vec<String>> }`
  - `InstanceImportArchiveResult`: `{ format: InstanceArchiveFormat, manifest: InstanceManifest, filesExtracted: u32, blockedFiles: Vec<CurseforgeBlockedFile> }`
  - `InstanceExportZipInput`: `{ outputPath: String, includeMods?: bool, includeConfig?: bool, includeResourcepacks?: bool, includeShaderpacks?: bool, includeDatapacks?: bool, includeSaves?: bool, includeScreenshots?: bool, includeOptionsTxt?: bool, includeServersDat?: bool, includeLogs?: bool, excludePaths?: Option<Vec<String>> }`
  - `InstanceExportZipResult`: `{ outputPath: String, filesPacked: u32, totalSizeBytes: u64 }`

### 4.6 Launch e Logs
- `LaunchMode`: `"normal" | "offline" | "demo"`
- `LaunchRequest`: `{ instanceId: String, accountId: Option<String>, mode: LaunchMode, quickPlayServer: Option<String>, quickPlayWorld: Option<String> }`
- `LogLevel`: `"trace" | "debug" | "info" | "warn" | "error" | "fatal" | "launcher"`
- `LogEntry`: `{ seq: u64, timestampUtc: String, level: LogLevel, thread: Option<String>, logger: Option<String>, message: String }`
- `CrashReportSummary`: `{ exitCode: Option<i32>, latestCrashReportPath: Option<String>, summaryLine: Option<String> }`
- `LogFileKind`: `"log" | "crashReport"`
- `InstanceLogFile`: `{ kind: LogFileKind, fileName: String, sizeBytes: u64, modifiedAtUtc: String, compressed: bool }`

### 4.7 Conteúdo (Modrinth, Packs Locais e Data Packs)
- `ContentKind`: `"mod" | "resourcepack" | "shader" | "datapack"` (padrão `"mod"`)
- `ModEnvironmentFilter`: `"client" | "server" | "universal"`
- `ReleaseChannel`: `"release" | "beta" | "alpha"`
- `ShaderLoaderFilter`: `"iris" | "optifine"`
- `ModSearchQuery`: `{ query: String, minecraftVersion: String, loader: LoaderKind, offset: u32, limit: u32, sort: "relevance" | "downloads" | "follows" | "newest" | "updated", categories?: Vec<String>, environment?: Option<ModEnvironmentFilter>, openSourceOnly?: bool, kind?: ContentKind, shaderLoader?: Option<ShaderLoaderFilter> }`
- `ModCategory`: `{ name: String, iconSvg: String, header: String }`
- `ModProjectSummary`: `{ projectId: String, slug: String, title: String, description: String, iconUrl: Option<String>, author: String, downloads: u64, categories: Vec<String> }`
- `ModSearchResponse`: `{ hits: Vec<ModProjectSummary>, totalHits: u64, offset: u32, limit: u32 }`
- `ModGalleryImage`: `{ url: String, title: Option<String>, description: Option<String>, featured: bool }`
- `ModProjectDetail`: `{ projectId: String, slug: String, title: String, description: String, body: String, iconUrl: Option<String>, categories: Vec<String>, clientSide: String, serverSide: String, downloads: u64, followers: u64, licenseId: Option<String>, licenseUrl: Option<String>, sourceUrl: Option<String>, issuesUrl: Option<String>, wikiUrl: Option<String>, discordUrl: Option<String>, publishedAtUtc: String, updatedAtUtc: String, gameVersions: Vec<String>, loaders: Vec<String>, gallery: Vec<ModGalleryImage>, versionsCount: u32 }`
- `ModVersionDependency`: `{ projectId: Option<String>, versionId: Option<String>, dependencyType: "required" | "optional" | "incompatible" | "embedded" }`
- `ModVersionSummary`: `{ versionId: String, projectId: String, versionNumber: String, name: String, releaseType: "release" | "beta" | "alpha", datePublishedUtc: String, fileName: String, fileSize: u64, sha512: String, changelog: Option<String>, dependencies: Vec<ModVersionDependency> }`
- `InstalledMod`: `{ id: String, instanceId: String, projectId: Option<String>, versionId: Option<String>, name: String, version: Option<String>, fileName: String, sha512: String, enabled: bool, installedAtUtc: String, iconBase64: Option<String> }`
- `InstalledModVersionsResponse`: `{ recognized: bool, modItem: InstalledMod, versions: Vec<ModVersionSummary> }` (quando `recognized == false`, o arquivo `.jar` local não foi encontrado no Modrinth via SHA-512; quando `recognized == true`, vincula automaticamente `projectId`/`versionId` no SQLite e retorna todas as versões compatíveis com `changelog` em Markdown)
- `ModUpdateStatus`: `"updateAvailable" | "upToDate" | "unrecognized"`
- `ModUpdateItem`: `{ contentId: String, name: String, fileName: String, enabled: bool, projectId: Option<String>, currentVersionId: Option<String>, currentVersion: Option<String>, status: ModUpdateStatus, latestVersion: Option<ModVersionSummary> }`
- `ModUpdateCheckResponse`: `{ instanceId: String, channel: ReleaseChannel, checkedCount: u32, updatesAvailableCount: u32, unrecognizedCount: u32, items: Vec<ModUpdateItem> }`
- `ModUpdateApplyInput`: `{ contentId: String, title: String, projectId: String, targetVersionId: String }`
- `LocalPackItem`: `{ instanceId: String, kind: ContentKind, fileName: String, name: String, description: Option<String>, packFormat: Option<i32>, iconBase64: Option<String>, sizeBytes: u64, isDirectory: bool, enabled: bool, projectId: Option<String>, versionId: Option<String>, version: Option<String>, modifiedAtUtc: String }`
- `LocalPackVersionsResponse`: `{ recognized: bool, packItem: LocalPackItem, versions: Vec<ModVersionSummary> }`
- `PackUpdateItem`: `{ fileName: String, name: String, enabled: bool, projectId: Option<String>, currentVersionId: Option<String>, currentVersion: Option<String>, status: ModUpdateStatus, latestVersion: Option<ModVersionSummary> }`
- `PackUpdateCheckResponse`: `{ instanceId: String, kind: ContentKind, channel: ReleaseChannel, checkedCount: u32, updatesAvailableCount: u32, unrecognizedCount: u32, items: Vec<PackUpdateItem> }`
- `PackUpdateApplyInput`: `{ fileName: String, title: String, projectId: String, targetVersionId: String }`
- `SwitchPackVersionResult`: `{ packItem: LocalPackItem, previousFileName: String, shaderConfigPreserved: bool }`
- **Data Packs (por mundo ou pasta global da instância)**:
  - `DataPackScope`: `{ kind: "global" }` ou `{ kind: "world", worldFolder: String }`
  - `DataPackItem`: `{ instanceId: String, scope: DataPackScope, fileName: String, name: String, description: Option<String>, packFormat: Option<i32>, iconBase64: Option<String>, sizeBytes: u64, isDirectory: bool, enabled: bool, hasDataDir: bool, projectId: Option<String>, versionId: Option<String>, version: Option<String>, modifiedAtUtc: String }`
  - `DataPackCopyResult`: `{ worldFolder: String, copiedCount: u32, skippedExisting: u32 }`
- `InstallModResult`: `{ primary: InstalledMod, dependencies: Vec<InstalledMod>, skippedAlreadyInstalled: Vec<String> }`
- `ContentInstallTarget`: `{ kind: "latest", projectId: String, preferredChannel?: Option<ReleaseChannel>, contentKind?: ContentKind, optionalVersionIds?: Vec<String> }` ou `{ kind: "exactVersion", versionId: String, projectId?: Option<String>, contentKind?: ContentKind, optionalVersionIds?: Vec<String> }`
- **Resolução Avançada de Dependências e Conflitos**:
  - `ResolvedDependencyItem`: `{ projectId: String, versionId: Option<String>, title: String, description: String, iconUrl: Option<String>, versionNumber: Option<String>, fileName: Option<String>, alreadyInstalled: bool, disabledInInstance: bool }`
  - `ModConflictDirection`: `"incomingDeclaresIncompatible" | "installedDeclaresIncompatible" | "mutual"`
  - `ModConflictItem`: `{ sourceProjectId: String, sourceName: String, targetProjectId: String, targetName: String, targetContentId: Option<String>, targetEnabled: bool, direction: ModConflictDirection }`
  - `ModInstallAnalysis`: `{ projectId: String, versionId: String, versionNumber: String, title: String, requiredDependencies: Vec<ResolvedDependencyItem>, optionalDependencies: Vec<ResolvedDependencyItem>, conflicts: Vec<ModConflictItem>, hasConflicts: bool }`
  - `MissingDependencyItem`: `{ requiredByContentId: String, requiredByName: String, missingProjectId: String, missingTitle: String, missingIconUrl: Option<String>, disabledContentId: Option<String>, suggestedVersionId: Option<String>, suggestedVersionNumber: Option<String> }`
  - `InstanceDependencyReport`: `{ instanceId: String, checkedModsCount: u32, conflicts: Vec<ModConflictItem>, missingRequired: Vec<MissingDependencyItem>, hasIssues: bool }`
  - `ModImpactAction`: `"disable" | "remove"`
  - `DependentModItem`: `{ contentId: String, projectId: Option<String>, name: String, fileName: String, enabled: bool, iconBase64: Option<String>, direct: bool, viaName: String }`
  - `ModDependentsImpact`: `{ instanceId: String, action: ModImpactAction, targetContentIds: Vec<String>, targetNames: Vec<String>, dependents: Vec<DependentModItem>, hasDependents: bool }`
- `ContentQueueStatus`: `"queued" | "resolving" | "downloading" | "installed" | "failed" | "cancelled"`
- `ContentQueueItem`: `{ taskId: String, instanceId: String, projectId: Option<String>, versionId: Option<String>, title: String, status: ContentQueueStatus, current: u64, total: u64, dependenciesCount: u32, error: Option<String>, updatedAtUtc: String }`
- `ContentQueueUpdatedEvent`: `{ items: Vec<ContentQueueItem> }`
- **Modpacks Modrinth (`.mrpack`)**:
  - `MrpackOptionalPolicy`: `"enable" | "disable" | "skip"` (padrão `"enable"`)
  - `ModpackSearchQuery`: `{ query: String, minecraftVersion: Option<String>, loader: Option<LoaderKind>, offset: u32, limit: u32, sort: ModSearchSort, categories?: Vec<String>, openSourceOnly?: bool }`
  - `MrpackOptionalFileInfo`: `{ path: String, fileSize: u64 }`
  - `MrpackInspectResult`: `{ name: String, versionId: String, summary: Option<String>, minecraftVersion: String, loader: LoaderKind, loaderVersion: Option<String>, requiredFilesCount: u32, optionalFiles: Vec<MrpackOptionalFileInfo>, unsupportedFilesCount: u32, overridesCount: u32, totalDownloadBytes: u64 }`
  - `MrpackImportInput`: `{ name?: Option<String>, groupId?: Option<String>, iconKey?: Option<String>, optionalPolicy?: Option<MrpackOptionalPolicy>, selectedOptionalPaths?: Option<Vec<String>> }`
  - `MrpackImportResult`: `{ manifest: InstanceManifest, filesDownloaded: u32, optionalSkipped: u32, unsupportedSkipped: u32, overridesApplied: u32 }`
  - `MrpackUpdateCheckResult`: `{ instanceId: String, managedPack: ManagedPackMetadata, updateAvailable: bool, latestVersion: Option<ModVersionSummary> }`
  - `MrpackUpdateInput`: `{ targetVersionId?: Option<String>, localMrpackPath?: Option<String>, optionalPolicy?: Option<MrpackOptionalPolicy>, selectedOptionalPaths?: Option<Vec<String>> }`
  - `MrpackUpdateResult`: `{ manifest: InstanceManifest, addedCount: u32, updatedCount: u32, unchangedCount: u32, removedCount: u32, overridesApplied: u32 }`
  - `MrpackExportInput`: `{ outputPath: String, name?: Option<String>, versionId: String, summary?: Option<String>, includePaths?: Option<Vec<String>>, excludePaths?: Option<Vec<String>> }`
  - `MrpackExportResult`: `{ outputPath: String, indexedFilesCount: u32, overridesFilesCount: u32, totalSizeBytes: u64 }`
- **CurseForge API v1 (Mods, Packs, Shaders, Modpacks e Fingerprints Murmur2)**:
  - `CurseforgeApiKeySource`: `"dpapi" | "env" | "bundled" | "none"`
  - `CurseforgeApiKeyStatus`: `{ configured: bool, source: CurseforgeApiKeySource }`
  - `CurseforgeContentKind`: `"mod" | "resourcepack" | "shader" | "modpack" | "datapack"` (padrão `"mod"`)
  - `CurseforgeSearchSort`: `"featured" | "popularity" | "lastUpdated" | "name" | "author" | "totalDownloads" | "releasedDate"` (padrão `"popularity"`)
  - `CurseforgeSearchQuery`: `{ query: String, kind?: CurseforgeContentKind, minecraftVersion: Option<String>, loader: Option<LoaderKind>, offset: u32, limit: u32, sort?: CurseforgeSearchSort, categoryId: Option<u32> }`
  - `CurseforgeProjectSummary`: `{ modId: u32, slug: String, name: String, summary: String, iconUrl: Option<String>, websiteUrl: Option<String>, author: String, downloadCount: u64, classId: u32, categories: Vec<String> }`
  - `CurseforgeSearchResponse`: `{ hits: Vec<CurseforgeProjectSummary>, totalCount: u64, offset: u32, limit: u32 }`
  - `CurseforgeProjectDetail`: `{ summary: CurseforgeProjectSummary, descriptionHtml: String }`
  - `CurseforgeFileDependency`: `{ modId: u32, relationType: u32 }` (`relationType == 3` indica `RequiredDependency`)
  - `CurseforgeFileSummary`: `{ fileId: u32, modId: u32, displayName: String, fileName: String, releaseType: String, fileDateUtc: String, fileLength: u64, downloadUrl: Option<String>, sha1: Option<String>, md5: Option<String>, fingerprint: u32, gameVersions: Vec<String>, dependencies: Vec<CurseforgeFileDependency> }`
  - `CurseforgeBlockedFile`: `{ modId: u32, fileId: u32, fileName: String, downloadPageUrl: String, expectedSha1: Option<String>, expectedMd5: Option<String>, targetSubdir: String }`
  - `CurseforgeInstallFileResult`: `{ installedFiles: Vec<String>, modrinthFallbacksUsed: u32, blockedFiles: Vec<CurseforgeBlockedFile> }`
  - `CurseforgeImportModpackInput`: `{ name?: Option<String>, groupId?: Option<String>, iconKey?: Option<String> }`
  - `CurseforgeImportModpackResult`: `{ manifest: InstanceManifest, filesDownloaded: u32, modrinthFallbacksUsed: u32, overridesApplied: u32, blockedFiles: Vec<CurseforgeBlockedFile> }`
  - `CurseforgeWatchResult`: `{ resolvedFiles: Vec<String>, remainingBlocked: Vec<CurseforgeBlockedFile> }`
  - `CurseforgeExportModpackInput`: `{ outputPath: String, name?: Option<String>, version: String, author?: Option<String>, includePaths?: Option<Vec<String>>, excludePaths?: Option<Vec<String>> }`
  - `CurseforgeExportModpackResult`: `{ outputPath: String, indexedFilesCount: u32, overridesFilesCount: u32, totalSizeBytes: u64 }`

### 4.8 Atualizações In-App (GitHub Releases)
- `UpdateMode`: `"inPlace" | "installer"`
- `UpdateReleaseInfo`: `{ version: String, tagName: String, name: String, notes: String, publishedAtUtc: String, htmlUrl: String, isPrerelease: bool, assetName: String, downloadUrl: String, assetSize: u64, sha256: Option<String>, updateMode: UpdateMode }`
- `UpdateCheckResult`: `{ currentVersion: String, updateAvailable: bool, skipped: bool, release: Option<UpdateReleaseInfo>, checkedAtUtc: String }`
- `DownloadedUpdate`: `{ version: String, installerPath: String, sha256Verified: bool, updateMode: UpdateMode }`

### 4.9 Ativos da Instância (Mundos, Servidores e Capturas de Tela)
- `WorldGameMode`: `"survival" | "creative" | "adventure" | "spectator" | "unknown"`
- `WorldSummary`: `{ folderName: String, name: String, gameMode: WorldGameMode, hardcore: bool, allowCommands: bool, lastPlayedAtUtc: Option<String>, minecraftVersion: Option<String>, seed: Option<String>, sizeBytes: u64, iconBase64: Option<String>, corrupted: bool, supportsQuickPlay: bool }`
- `WorldBackupResult`: `{ folderName: String, backupPath: String, sizeBytes: u64, createdAtUtc: String }`
- `WorldBackupEntry`: `{ fileName: String, folderName: String, backupPath: String, sizeBytes: u64, createdAtUtc: String }`
- `WorldRestoreMode`: `"overwrite" | "newFolder"`
- `WorldRestoreInput`: `{ backupFileName: String, mode: WorldRestoreMode, targetFolderName?: Option<String> }`
- `WorldRestoreResult`: `{ world: WorldSummary, backupFileName: String, mode: WorldRestoreMode }`
- `WorldImportResult`: `{ world: WorldSummary, filesExtracted: u32 }`
- `WorldExportResult`: `{ folderName: String, outputPath: String, filesPacked: u32, sizeBytes: u64 }`
- **Snapshots de Instância (`<dataDir>/backups/<instanceId>/`)**:
  - `InstanceBackupReason`: `"manual" | "beforeModpackUpdate" | "beforeVersionChange"`
  - `InstanceBackupEntry`: `{ id: String, instanceId: String, instanceName: String, fileName: String, backupPath: String, reason: InstanceBackupReason, note: Option<String>, minecraftVersion: String, loader: LoaderKind, loaderVersion: Option<String>, includesSaves: bool, includesScreenshots: bool, filesCount: u32, sizeBytes: u64, createdAtUtc: String }`
  - `CreateInstanceBackupInput`: `{ note?: Option<String>, includeSaves?: bool, includeScreenshots?: bool }` (padrões: `includeSaves: true`, `includeScreenshots: false`)
  - `InstanceRestoreMode`: `"inPlace" | "asNewInstance"`
  - `RestoreInstanceBackupInput`: `{ backupId: String, mode: InstanceRestoreMode, newName?: Option<String>, groupId?: Option<String> }`
  - `RestoreInstanceBackupResult`: `{ manifest: InstanceManifest, backupId: String, mode: InstanceRestoreMode, filesRestored: u32 }`
  - `PruneBackupsResult`: `{ removedSnapshots: u32, freedBytes: u64 }`
- `ServerResourcePackPolicy`: `"prompt" | "enabled" | "disabled"`
- `SavedServer`: `{ index: u32, name: String, ip: String, iconBase64: Option<String>, resourcePackPolicy: ServerResourcePackPolicy }`
- `SavedServerInput`: `{ name: String, ip: String, resourcePackPolicy: ServerResourcePackPolicy }`
- `ScreenshotEntry`: `{ fileName: String, path: String, sizeBytes: u64, width: Option<u32>, height: Option<u32>, modifiedAtUtc: String }`

## 5. Comandos Expostos (Tauri Commands)

Todos retornam `CoreResult<T>` e são exportados automaticamente em `src/lib/bindings.ts`.

### App e Configurações
- `get_app_info() -> AppInfo`
- `open_external_url(url: String) -> ()` (abre URLs `http://` ou `https://` no navegador padrão do sistema)
- `settings_get() -> GlobalSettings`
- `settings_update(settings: GlobalSettings) -> GlobalSettings`
- `storage_get_usage() -> StorageUsageReport` (calcula uso de disco por categoria em `<dataDir>`, conta entradas totais e expiradas do `http_cache` SQLite e detecta runtimes Java gerenciados em `<dataDir>/java/` que não são usados por nenhuma instância nem pelas configurações globais)
- `storage_cleanup(target: StorageCleanupTarget) -> StorageCleanupResult` (executa limpeza segura de `"updates"` (instaladores antigos), `"httpCache"` (entradas expiradas não-eternas + `VACUUM` no SQLite), `"skinOnlineCache"` (`<dataDir>/skins/online-cache/` preservando a biblioteca local) ou `"unusedJava"` (bloqueia com `CoreError::Conflict` se houver instância rodando))

### Sistema, CLI, Configurações e Armazenamento
- `get_app_info() -> AppInfo`
- `open_external_url(url: String) -> ()`
- `cli_take_pending_action() -> Option<CliAction>` (retorna e limpa a ação CLI pendente recebida no cold start ou encaminhada via IPC de single-instance: `{ launchInstance?, server?, world?, offlineUsername? }`)
- `settings_get() -> GlobalSettings`
- `settings_update(settings: GlobalSettings) -> GlobalSettings` (quando `network` ou `proxy` mudam, recarrega o `NetClient` em memória imediatamente via hot-reload sem exigir reinício)
- `settings_set_proxy_password(password: Option<String>) -> GlobalSettings` (armazena ou limpa a senha do proxy cifrada via Windows DPAPI na chave `proxy:password` sem gravar segredo em `settings.json`, e recarrega o `NetClient` imediatamente)
- `storage_get_usage() -> StorageUsageReport` (escaneia uso em disco por categoria `libraries`, `assets`, `java`, `updates`, `instances`, `backups`, `skins`, `meta` e `database`, além da contagem de entradas totais/expiradas em `http_cache` e lista de runtimes Java gerenciados sem uso)
- `storage_cleanup(target: StorageCleanupTarget) -> StorageCleanupResult` (executa limpeza segura de `"updates"` (instaladores antigos), `"httpCache"` (entradas expiradas não-eternas + `VACUUM` no SQLite), `"skinOnlineCache"` (`<dataDir>/skins/online-cache/` preservando a biblioteca local) ou `"unusedJava"` (bloqueia com `CoreError::Conflict` se houver instância rodando))

### Autenticação e Contas
- `auth_list_accounts() -> Vec<Account>`
- `auth_set_active_account(account_id: String) -> Account`
- `auth_remove_account(account_id: String) -> ()`
- `auth_add_offline_account(username: String) -> Account`
- `auth_login_msa_loopback(task_id: String) -> Account`
- `auth_login_msa_device_code(task_id: String, on_code: Channel<DeviceCodeChallenge>) -> Account`
- `auth_refresh_account(account_id: String) -> Account`
- **Renovação em background e fallback offline**: um agendador em background renova silenciosamente contas MSA cujos tokens expiram em menos de 12 horas quando não estiverem em uso por uma sessão ativa. No launch `Normal`, falhas transitórias de rede ou Xbox Live 5xx/403 fazem fallback automático para modo offline marcando a conta como `offline` e emitindo log `warn`; erros definitivos (`InvalidGrant`, `NoProfile`, `XErr`) continuam falhando o launch.

### Skins e Capes
- `skin_library_list() -> Vec<LocalSkinEntry>` (lista skins salvas na biblioteca local em `<dataDir>/skins/library/`)
- `skin_library_add(name: String, source_path: String, variant: SkinVariant) -> LocalSkinEntry` (valida PNG `64x64` ou `64x32`, converte automaticamente `64x32` -> `64x64` espelhando membros e salva atomicamente na biblioteca local)
- `skin_library_update(skin_id: String, name: Option<String>, variant: Option<SkinVariant>) -> LocalSkinEntry`
- `skin_library_remove(skin_id: String) -> ()`
- `skin_preview_file(source_path: String, variant: SkinVariant) -> SkinPreview` (valida PNG e retorna `textureBase64`, `avatarBase64` e `previewFrontBase64` sem persistir em disco)
- `account_get_visuals(account_id: String) -> AccountProfileVisuals` (retorna `Account`, `SkinPreview` e lista de capes com `textureBase64`/`previewBase64`)
- `account_upload_skin(account_id: String, source_path: String, variant: SkinVariant) -> Account` (exclusivo para conta MSA: renova token se expirado, normaliza `64x32` -> `64x64`, envia `POST /minecraft/profile/skins` multipart e atualiza `Account` diretamente pelo perfil retornado; retorna `CoreError::Validation` para conta offline)
- `account_reset_skin(account_id: String) -> Account` (exclusivo para conta MSA: `DELETE /minecraft/profile/skins/active` com fallback `GET /minecraft/profile` em HTTP 204)
- `account_set_cape(account_id: String, cape_id: Option<String>) -> Account` (exclusivo para conta MSA: `PUT /minecraft/profile/capes/active` com `{"capeId":"..."}` quando presente ou `DELETE /minecraft/profile/capes/active` quando `null`)
- `account_set_offline_skin(account_id: String, source_path: Option<String>, variant: SkinVariant) -> Account` (associa ou limpa uma skin local visual para conta offline no launcher sem chamar API da Mojang)
- `account_set_skin_variant(account_id: String, variant: SkinVariant) -> Account` (altera o tipo de corpo `classic`/`slim` da skin atual da conta: re-envia o PNG em cache para a Mojang em conta MSA ou atualiza localmente em conta Offline, e sincroniza automaticamente o `variant` da skin correspondente por SHA-256 na biblioteca local)
- `skin_online_search(query: OnlineSkinSearchQuery) -> OnlineSkinSearchResponse` (busca leve no catálogo público MineSkin API v2 em `popular` ou `latest`, com `filter`, `namedOnly` e paginação por cursor `after` para scroll infinito)
- `skin_online_get_detail(uuid: String) -> OnlineSkinDetail` (obtém `variant`, `tags`, `views` e gera `SkinPreview` completo sob demanda com cache local em `<dataDir>/skins/online-cache/`)
- `skin_online_lookup_player(username_or_uuid: String) -> PlayerSkinLookupResult` (resolve qualquer jogador oficial via `api.mojang.com` + `sessionserver.mojang.com`, decodifica `textures`, normaliza `64x32` -> `64x64` e retorna `SkinPreview`)
- `skin_online_preview_url(texture_url: String, variant: SkinVariant) -> SkinPreview` (baixa e valida uma URL direta HTTPS de PNG <= 2 MB e retorna `SkinPreview` normalizado)
- `skin_online_import_to_library(name: String, texture_url: String, variant: SkinVariant) -> LocalSkinEntry` (baixa URL HTTPS <= 2 MB, valida/converte `64x32` -> `64x64` e salva na biblioteca local)
- `skin_online_apply_to_account(account_id: String, texture_url: String, variant: SkinVariant, save_to_library: bool, name: Option<String>) -> OnlineSkinApplyResult` (baixa URL HTTPS <= 2 MB, aplica direto na conta MSA via Mojang ou Offline localmente e opcionalmente salva na biblioteca em uma única operação)

### Meta Server
- `meta_list_minecraft_versions(include_snapshots: bool) -> Vec<MinecraftVersionSummary>`
- `meta_list_loader_versions(loader: LoaderKind, minecraft_version: String) -> Vec<LoaderVersionSummary>`

### Java
- `java_detect_all() -> Vec<JavaInstallation>`
- `java_validate_path(path: String) -> JavaInstallation`
- `java_install_runtime(major: u32, task_id: String, on_progress: Channel<TaskProgressEvent>) -> JavaInstallation`

### Instâncias e Grupos
- `instance_list() -> Vec<InstanceSummary>`
- `instance_get(id: String) -> InstanceManifest`
- `instance_get_overview(id: String) -> InstanceOverview` (contadores de mods/mundos/servidores/packs/shaders/screenshots, uso em disco, últimas 10 sessões de playtime, RAM e Java efetivos resolvidos e `supportsQuickPlay`)
- `instance_create(input: CreateInstanceInput) -> InstanceManifest`
- `instance_update(id: String, patch: UpdateInstanceInput) -> InstanceManifest` (suporta alterar `minecraftVersion`/`loader`/`loaderVersion` quando a instância não estiver rodando)
- `instance_delete(id: String, move_to_trash: bool) -> ()` (se a instância possuir janela filha aberta, ela é fechada automaticamente após a exclusão)
- `instance_open_folder(id: String) -> ()`
- `instance_window_open(instance_id: String, tab: Option<String>) -> InstanceWindowResult` (abre uma nova janela nativa filha/`owned` da janela `main` para gerenciar a instância em `index.html?window=instance&instanceId=<id>&tab=<tab>`; permite múltiplas janelas de instâncias diferentes ao mesmo tempo, mas nunca duas da mesma instância. Se já estiver aberta, desminimiza/exibe/foca a janela existente, emite `instance-window:navigate` quando `tab` é informado e retorna `{ label, instanceId, alreadyOpen: true }`. Fechar a janela principal fecha todas as filhas; fechar uma janela filha nunca encerra o processo do Minecraft em execução)
- `instance_window_close(instance_id: String) -> bool` (fecha a janela filha da instância se estiver aberta, retornando `true` se havia janela aberta)
- `instance_window_focus(instance_id: String) -> bool` (desminimiza, exibe e foca a janela filha da instância se já estiver aberta)
- `instance_window_list() -> Vec<String>` (retorna os `instanceId`s com janela filha atualmente aberta)
- `instance_clone(source_id: String, input: CloneInstanceInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> CloneInstanceResult` (duplica a instância com seleção granular de pastas/arquivos, preserva overrides, `managedPack` + pastas `mrpack/`/`flame/`, histórico de playtime (`totalPlaytimeSecs`, `lastLaunchedAtUtc` e `playtime_sessions`) e registros `content_index` no SQLite dos tipos incluídos; permitido mesmo com a instância de origem rodando ignorando `session.lock` e arquivos bloqueados em `skippedLockedFiles`; suporta `task_cancel` com rollback automático)
- `instance_backup_create(instance_id: String, input: CreateInstanceBackupInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> InstanceBackupEntry` (gera snapshot `.zip` atômico em `<dataDir>/backups/<instanceId>/<id>.zip` + `<id>.meta.json` com `instance.json`, `mrpack/`/`flame/` e `minecraft/` excluindo caches/logs/`session.lock`, e aplica política de retenção preservando o snapshot recém-criado; também é disparado automaticamente antes de alterar versão MC/loader ou atualizar modpack quando habilitado em `settings.backups`)
- `instance_backup_list(instance_id: Option<String>) -> Vec<InstanceBackupEntry>` (lista snapshots ordenados do mais recente para o mais antigo, de uma instância específica ou de todas quando `null`)
- `instance_backup_delete(instance_id: String, backup_id: String, move_to_trash: bool) -> ()` (remove `.zip` e `.meta.json` do snapshot)
- `instance_backup_restore(instance_id: String, input: RestoreInstanceBackupInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> RestoreInstanceBackupResult` (valida path traversal no `.zip`; em `"inPlace"`, bloqueia se a instância estiver rodando, faz rollback automático em erro/cancelamento e preserva `saves/`/`screenshots/` atuais quando o snapshot não os incluiu; em `"asNewInstance"`, cria nova instância com novo ULID sem tocar na original)
- `instance_backup_prune(instance_id: Option<String>) -> PruneBackupsResult` (executa poda manual segundo `settings.backups.maxSnapshotsPerInstance` e `maxTotalSizeMb`)
- `instance_inspect_archive(archive_path: String) -> InstanceArchiveInspectResult` (detecta automaticamente `.zip` Onyx `instance.json`, Prism/MultiMC `instance.cfg` + `mmc-pack.json`, Modrinth `modrinth.index.json` ou CurseForge `manifest.json`, inclusive em subpasta raiz, validando contra path traversal; para CurseForge, retorna `supported: true` quando há API key configurada)
- `instance_import_archive(archive_path: String, input: InstanceImportArchiveInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> InstanceImportArchiveResult` (importa `.zip` Onyx, Prism/MultiMC convertendo overrides portáveis e normalizando `.minecraft/` legado para `minecraft/`, delega `.mrpack` para o motor Modrinth e delega `.zip` CurseForge para `curseforge_import_modpack` retornando `blockedFiles` se houver arquivos bloqueados; sempre gera novo ULID, zera playtime e sanitiza `javaPath`/`accountId`; rollback automático em falha/cancelamento)
- `instance_export_zip(instance_id: String, input: InstanceExportZipInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> InstanceExportZipResult` (exporta `.zip` Onyx com filtros booleanos de pastas/arquivos + `excludePaths`, sanitizando playtime, `javaPath` e `accountId`, escrita atômica `.onyx.tmp`; bloqueia com `CoreError::Conflict` se a instância estiver rodando)
- `group_list() -> Vec<InstanceGroup>`
- `group_upsert(group: InstanceGroup) -> InstanceGroup`
- `group_delete(id: String) -> ()`

### Launch, Logs e Tarefas
- `launch_check_memory(instance_id: String) -> SystemMemoryCheck` (consulta a RAM física livre/total do Windows via `GlobalMemoryStatusEx` e retorna `{ configuredMinMb, configuredMaxMb, availableSystemMb, totalSystemMb, warningEnabled, lowMemory, message }` para confirmação pré-launch na UI)
- `launch_instance(req: LaunchRequest, task_id: String, on_progress: Channel<TaskProgressEvent>, on_logs: Channel<Vec<LogEntry>>) -> ()` (`LaunchRequest` aceita também os campos opcionais `ignoreLowMemWarning?: bool` e `enforceLowMemCheck?: bool`; reconstrói assets legados `virtual: true` / `map_to_resources: true` com hardlink + fallback para cópia; resolve DNS SRV `_minecraft._tcp.<host>` de forma não bloqueante em servidores na porta padrão `25565`)
- `launch_kill_instance(instance_id: String) -> ()`
- `launch_get_recent_logs(instance_id: String, limit: u32) -> Vec<LogEntry>`
- `launch_export_anonymized_log(instance_id: String) -> String`
- `launch_list_log_files(instance_id: String) -> Vec<InstanceLogFile>` (lista `logs/*.log`, `logs/*.log.gz` e `crash-reports/*.txt`)
- `launch_read_log_file(instance_id: String, kind: LogFileKind, file_name: String, max_bytes: Option<u32>) -> String` (lê texto puro ou `.log.gz` descomprimido aplicando anonimização)
- `task_cancel(task_id: String) -> ()`

### Mundos, Servidores e Capturas de Tela
- `world_list(instance_id: String) -> Vec<WorldSummary>` (lê `saves/*/level.dat` via NBT gzip + `icon.png`; mundos corrompidos retornam `corrupted: true` com fallback seguro)
- `world_open_folder(instance_id: String, folder_name: String) -> ()`
- `world_backup(instance_id: String, folder_name: String) -> WorldBackupResult` (gera backup `.zip` atômico em `<instanceDir>/backups/` e aplica retenção `settings.backups.maxWorldBackupsPerWorld`)
- `world_list_backups(instance_id: String, folder_name: Option<String>) -> Vec<WorldBackupEntry>` (lista backups `.zip` em `<instanceDir>/backups/` ordenados do mais recente para o mais antigo, opcionalmente filtrados por mundo)
- `world_delete_backup(instance_id: String, backup_file_name: String, move_to_trash: bool) -> ()`
- `world_restore_backup(instance_id: String, input: WorldRestoreInput) -> WorldRestoreResult` (restaura backup `.zip` de mundo em modo `"overwrite"` com rollback automático em erro ou `"newFolder"` sem tocar no mundo atual; valida path traversal no `.zip` e bloqueia com `CoreError::Conflict` se a instância estiver rodando)
- `world_import_zip(instance_id: String, zip_path: String, target_folder_name: Option<String>) -> WorldImportResult` (importa mapa `.zip` detectando `level.dat` na raiz ou em subpasta, ignora `session.lock` e `__MACOSX/`, valida contra path traversal, resolve colisões automaticamente como `<nome> (2)` quando `target_folder_name` é `null` ou retorna `CoreError::Conflict` se o nome explícito já existir, e bloqueia se a instância estiver rodando)
- `world_export_zip(instance_id: String, folder_name: String, output_path: String) -> WorldExportResult` (exporta mundo para `.zip` com `<folderName>/...` na raiz, exclui `session.lock`, grava atomicamente via `.onyx.tmp` e bloqueia com `CoreError::Conflict` se a instância estiver rodando)
- `world_rename(instance_id: String, folder_name: String, new_name: String, rename_folder: bool) -> WorldSummary` (edita `Data.LevelName` in-place em `level.dat` via NBT gzip preservando todas as demais tags desconhecidas e, quando `rename_folder == true`, renomeia atomicamente a pasta em `saves/` retornando `CoreError::Conflict` em colisão; bloqueia se a instância estiver rodando)
- `world_duplicate(instance_id: String, folder_name: String, new_folder_name: String) -> WorldSummary` (bloqueia com `CoreError::Conflict` se a instância estiver rodando)
- `world_delete(instance_id: String, folder_name: String, move_to_trash: bool) -> ()` (bloqueia com `CoreError::Conflict` se a instância estiver rodando)
- `server_list(instance_id: String) -> Vec<SavedServer>` (lê `servers.dat` NBT)
- `server_upsert(instance_id: String, index: Option<u32>, input: SavedServerInput) -> Vec<SavedServer>` (mutação NBT in-place em `servers.dat` preservando tags desconhecidas na raiz e em cada servidor, como `preventsChatReports` e `hidden`; escrita atômica; bloqueia com `CoreError::Conflict` se rodando)
- `server_delete(instance_id: String, index: u32) -> Vec<SavedServer>`
- `server_reorder(instance_id: String, from_index: u32, to_index: u32) -> Vec<SavedServer>`
- `screenshot_list(instance_id: String) -> Vec<ScreenshotEntry>` (lê dimensões via header PNG IHDR de 24 bytes)
- `screenshot_rename(instance_id: String, file_name: String, new_name: String) -> ScreenshotEntry`
- `screenshot_delete(instance_id: String, file_name: String, move_to_trash: bool) -> ()`
- `screenshot_open_folder(instance_id: String) -> ()`
- `screenshot_open_file(instance_id: String, file_name: String) -> ()`
- `screenshot_copy_to_clipboard(instance_id: String, file_name: String) -> ()`

### Conteúdo (Modrinth e Packs Locais)
- `content_search_mods(query: ModSearchQuery) -> ModSearchResponse` (suporta `kind: "mod" | "resourcepack" | "shader"`, filtros de `categories`, `environment` e `openSourceOnly`)
- `content_list_categories() -> Vec<ModCategory>` (categorias de mods com cache de 10 min)
- `content_list_categories_for_kind(kind: ContentKind) -> Vec<ModCategory>` (categorias por tipo: mod, resourcepack ou shader)
- `content_get_project(project_id: String) -> ModProjectDetail` (página completa do projeto em Markdown, galeria, licença e links; cache em memória de 5 min)
- `content_list_mod_versions(project_id: String, minecraft_version: String, loader: LoaderKind) -> Vec<ModVersionSummary>` (inclui `dependencies` por versão)
- `content_list_versions_for_kind(project_id: String, minecraft_version: String, loader: LoaderKind, kind: ContentKind) -> Vec<ModVersionSummary>`
- `content_install_mod(instance_id: String, version_id: String, task_id: String, on_progress: Channel<TaskProgressEvent>) -> InstalledMod` (instala a versão exata + dependências `required` recursivas em paralelo)
- `content_install_latest(instance_id: String, project_id: String, preferred_channel: Option<ReleaseChannel>, task_id: String, on_progress: Channel<TaskProgressEvent>) -> InstallModResult`
- `content_enqueue_install(instance_id: String, title: String, target: ContentInstallTarget) -> ContentQueueItem` (enfileira download em segundo plano para `mod`, `resourcepack` ou `shader` via `contentKind`)
- `content_list_install_queue(instance_id: Option<String>) -> Vec<ContentQueueItem>`
- `content_clear_finished_queue(instance_id: Option<String>) -> ()`
- `content_list_installed_mods(instance_id: String) -> Vec<InstalledMod>` (sincroniza `.jar` e `.jar.disabled` na raiz de `mods/`, ignorando subpastas, e extrai ícone em Base64 de dentro do `.jar`)
- `content_toggle_mod(instance_id: String, content_id: String, enabled: bool) -> InstalledMod` (bloqueia com `CoreError::Conflict` se a instância estiver rodando)
- `content_batch_toggle_mods(instance_id: String, content_ids: Vec<String>, enabled: bool) -> Vec<InstalledMod>` (ativa ou desativa múltiplos mods selecionados; bloqueia com `CoreError::Conflict` se rodando)
- `content_remove_mod(instance_id: String, content_id: String) -> ()` (move o `.jar`/`.jar.disabled` para a Lixeira do Windows; bloqueia com `CoreError::Conflict` se rodando)
- `content_batch_remove_mods(instance_id: String, content_ids: Vec<String>, move_to_trash: Option<bool>) -> u32` (remove múltiplos mods selecionados movendo para a Lixeira do Windows por padrão `true`, retornando a quantidade removida; bloqueia com `CoreError::Conflict` se rodando)
- `content_list_installed_mod_versions(instance_id: String, content_id: String) -> InstalledModVersionsResponse` (para mods manuais sem `projectId`, consulta `POST /v2/version_files` via SHA-512 e persiste o vínculo no SQLite se encontrado; retorna as versões compatíveis com `changelog` em Markdown para o modal de alteração de versão)
- `content_switch_mod_version(instance_id: String, content_id: String, target_version_id: String, task_id: String, on_progress: Channel<TaskProgressEvent>) -> InstallModResult` (altera para upgrade ou downgrade validando SHA-512 antes de remover o `.jar` anterior, preserva o `content_id` e o estado `.disabled`, baixa dependências `required` faltantes e bloqueia com `CoreError::Conflict` se rodando)
- `content_check_mod_updates(instance_id: String, content_ids: Option<Vec<String>>, channel: Option<ReleaseChannel>) -> ModUpdateCheckResponse` (verifica todos os mods instalados na raiz de `mods/`, incluindo `.disabled`, quando `content_ids` é `null`, ou apenas o subconjunto informado; resolve mods manuais via SHA-512 `POST /v2/version_files`, consulta `POST /v2/version_files/update`, respeita `channel` com padrão `release` sem rebaixar estabilidade para `beta`/`alpha` salvo solicitado, e inclui `changelog` na versão nova)
- `content_enqueue_mod_updates(instance_id: String, updates: Vec<ModUpdateApplyInput>) -> Vec<ContentQueueItem>` (enfileira 1 ou vários updates/trocas de versão na fila em segundo plano preservando estado ativo/`.disabled`; bloqueia com `CoreError::Conflict` se rodando)
- `content_list_local_packs(instance_id: String, kind: ContentKind) -> Vec<LocalPackItem>` (lista `.zip`/pastas em `resourcepacks/` ou `shaderpacks/`, extraindo `pack.mcmeta` e `pack.png` para resourcepacks)
- `content_toggle_local_pack(instance_id: String, kind: ContentKind, file_name: String, enabled: bool) -> LocalPackItem` (alterna sufixo `.disabled`)
- `content_remove_local_pack(instance_id: String, kind: ContentKind, file_name: String, move_to_trash: bool) -> ()`
- `content_import_local_pack(instance_id: String, kind: ContentKind, source_path: String) -> LocalPackItem`
- `content_open_folder(instance_id: String, kind: ContentKind) -> ()`
- `content_list_local_pack_versions(instance_id: String, kind: ContentKind, file_name: String) -> LocalPackVersionsResponse` (para `resourcepack` ou `shader`: resolve packs manuais via SHA-512 `POST /v2/version_files`, persiste vínculo no SQLite e retorna versões compatíveis com `changelog`)
- `content_check_pack_updates(instance_id: String, kind: ContentKind, file_names: Option<Vec<String>>, channel: Option<ReleaseChannel>, shader_loader: Option<ShaderLoaderFilter>) -> PackUpdateCheckResponse` (verifica updates de `resourcepacks/` ou `shaderpacks/`, incluindo `.disabled`, via SHA-512 `POST /v2/version_files/update`, respeitando `channel` e filtro opcional `iris` / `optifine` para shaders)
- `content_switch_pack_version(instance_id: String, kind: ContentKind, file_name: String, target_version_id: String, task_id: String, on_progress: Channel<TaskProgressEvent>) -> SwitchPackVersionResult` (upgrade/downgrade validando SHA-512 em staging antes de remover o `.zip` anterior, preserva estado `.disabled`, migra automaticamente `<oldShader>.txt` -> `<newShader>.txt` em shaderpacks e bloqueia com `CoreError::Conflict` se a instância estiver rodando)
- `content_enqueue_pack_updates(instance_id: String, kind: ContentKind, updates: Vec<PackUpdateApplyInput>) -> Vec<ContentQueueItem>` (enfileira updates de resourcepacks/shaderpacks em segundo plano preservando `.disabled` e `<shader>.txt`; bloqueia com `CoreError::Conflict` se rodando)
- `content_analyze_mod_install(instance_id: String, project_id: Option<String>, version_id: Option<String>, preferred_channel: Option<ReleaseChannel>, include_disabled: Option<bool>) -> ModInstallAnalysis` (análise pré-instalação não bloqueante: resolve `required` recursivas, lista `optional` recomendadas com metadados para seleção do usuário e detecta conflitos `incompatible` bidirecionais contra mods ativos da instância, ou todos se `include_disabled == true`)
- `content_check_instance_conflicts(instance_id: String, include_disabled: Option<bool>) -> InstanceDependencyReport` (auditoria pré-launch da instância: identifica pares `incompatible` bidirecionais e dependências `required` ausentes ou `.disabled` com `disabledContentId` ou `suggestedVersionId` para correção com 1 clique, resolvendo mods manuais via SHA-512)

### Data Packs (Mundo e Pasta Global)
- `datapack_list(instance_id: String, scope: DataPackScope) -> Vec<DataPackItem>` (lista `.zip`, `.zip.disabled` e pastas em `saves/<worldFolder>/datapacks/` ou na pasta global `<gameRoot>/datapacks/` / `overrides.globalDataPacksPath`, extraindo `pack.mcmeta`, `pack.png` e validando presença de `data/`)
- `datapack_toggle(instance_id: String, scope: DataPackScope, file_name: String, enabled: bool) -> DataPackItem` (alterna sufixo `.disabled`; bloqueia com `CoreError::Conflict` se a instância estiver rodando)
- `datapack_remove(instance_id: String, scope: DataPackScope, file_name: String, move_to_trash: bool) -> ()` (bloqueia com `CoreError::Conflict` se rodando)
- `datapack_import(instance_id: String, scope: DataPackScope, source_path: String) -> DataPackItem` (importa `.zip` ou pasta local; bloqueia com `CoreError::Conflict` se rodando)
- `datapack_open_folder(instance_id: String, scope: DataPackScope) -> ()`
- `datapack_install_version(instance_id: String, scope: DataPackScope, version_id: String, task_id: String, on_progress: Channel<TaskProgressEvent>) -> DataPackItem` (baixa versão exata do Modrinth validando SHA-512 para o escopo alvo; bloqueia com `CoreError::Conflict` se rodando)
- `datapack_enqueue_install(instance_id: String, scope: DataPackScope, title: String, project_id: Option<String>, version_id: Option<String>, preferred_channel: Option<ReleaseChannel>) -> ContentQueueItem` (enfileira download de data pack do Modrinth em segundo plano na fila global emitindo `content:queue-updated`; bloqueia com `CoreError::Conflict` se rodando)
- `datapack_copy_global_to_world(instance_id: String, world_folder: String, file_names: Option<Vec<String>>) -> DataPackCopyResult` (copia os data packs globais habilitados selecionados, ou todos se `null`, para `saves/<worldFolder>/datapacks/`, pulando duplicatas; bloqueia com `CoreError::Conflict` se rodando)
- `content_check_mod_dependents(instance_id: String, target_content_ids: Vec<String>, action: ModImpactAction) -> ModDependentsImpact` (calcula todos os mods dependentes `required` diretos e transitivos com proteção contra ciclos ao desativar ou remover 1 ou vários mods; ignora dependentes já contidos em `target_content_ids` ou satisfeitos por outra cópia/embedded; para `"disable"` considera apenas dependentes ativos, para `"remove"` inclui também dependentes desativados; opera em modo fail-open quando offline)

### Modpacks Modrinth (`.mrpack`)
- `mrpack_inspect_file(mrpack_path: String) -> MrpackInspectResult` (valida `modrinth.index.json`, aplica proteção estrita contra path traversal em `files[]`, `overrides/` e `client-overrides/`, e retorna metadados, contagem de arquivos e lista de arquivos `env.client == "optional"` sem criar instância)
- `mrpack_search_modpacks(query: ModpackSearchQuery) -> ModSearchResponse` (busca modpacks no Modrinth com `project_type:modpack`, filtros opcionais de versão MC, loader, categorias e `openSourceOnly`)
- `mrpack_list_modpack_versions(project_id: String, minecraft_version: Option<String>, loader: Option<LoaderKind>) -> Vec<ModVersionSummary>` (lista versões `.mrpack` de um projeto no Modrinth com `changelog`)
- `mrpack_import_file(mrpack_path: String, input: MrpackImportInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> MrpackImportResult` (cria instância gerenciada a partir de `.mrpack` local, valida whitelist HTTPS oficial [`cdn.modrinth.com`, `github.com`, `raw.githubusercontent.com`, `gitlab.com`], respeita `env.client` (`required`, `optional` via `optionalPolicy`/`selectedOptionalPaths`, `unsupported`), baixa arquivos em paralelo com checksum SHA-512/SHA-1, aplica `overrides/` seguido de `client-overrides/`, grava rastreamento em `<instanceDir>/mrpack/` e faz rollback se falhar/cancelar)
- `mrpack_install_from_modrinth(project_id: String, version_id: Option<String>, input: MrpackImportInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> MrpackImportResult` (baixa o `.mrpack` direto do Modrinth e executa o mesmo fluxo de importação vinculando `projectId`/`versionId` em `managedPack`)
- `mrpack_check_update(instance_id: String, channel: Option<ReleaseChannel>) -> MrpackUpdateCheckResult` (consulta versões do `projectId` vinculado respeitando o canal com padrão `release`)
- `mrpack_update_instance(instance_id: String, input: MrpackUpdateInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> MrpackUpdateResult` (atualização incremental por diff de hash a partir do Modrinth ou de um `.mrpack` local: mantém arquivos inalterados sem rebaixar, baixa apenas novos/alterados, remove apenas arquivos rastreados do modpack anterior que saíram preservando arquivos adicionados manualmente pelo usuário, reaplica `overrides/` + `client-overrides/` e atualiza versão MC/loader; bloqueia com `CoreError::Conflict` se a instância estiver rodando)
- `mrpack_export_instance(instance_id: String, input: MrpackExportInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> MrpackExportResult` (resolve arquivos de `mods/`, `resourcepacks/` e `shaderpacks/` via `POST /v2/version_files` SHA-512 para `modrinth.index.json`, empacota o restante em `overrides/` excluindo `logs/`, `crash-reports/`, `saves/`, `screenshots/` e artefatos temporários por padrão, e grava o `.mrpack` atomicamente via `.onyx.tmp`)

### CurseForge API v1
- `curseforge_set_api_key(api_key: Option<String>) -> CurseforgeApiKeyStatus` (salva ou remove a chave `x-api-key` da CurseForge criptografada via Windows DPAPI; nunca grava em texto plano em `settings.json`)
- `curseforge_get_api_key_status() -> CurseforgeApiKeyStatus` (retorna se há chave configurada e sua origem na ordem de precedência: `dpapi` -> `env` `ONYX_CURSEFORGE_API_KEY` -> `bundled` -> `none`)
- `curseforge_search(query: CurseforgeSearchQuery) -> CurseforgeSearchResponse` (busca mods `classId=6`, resource packs `12`, shaders `6552`, modpacks `4471` ou data packs `6945` em `GET /v1/mods/search?gameId=432`)
- `curseforge_get_project(mod_id: u32) -> CurseforgeProjectDetail` (retorna metadados do projeto via `GET /v1/mods/{modId}` e descrição HTML via `GET /v1/mods/{modId}/description`)
- `curseforge_list_files(mod_id: u32, minecraft_version: Option<String>, loader: Option<LoaderKind>, offset: u32, limit: u32) -> Vec<CurseforgeFileSummary>` (lista arquivos compatíveis com hashes SHA-1/MD5, fingerprint Murmur2 e dependências)
- `curseforge_install_file(instance_id: String, mod_id: u32, file_id: u32, kind: CurseforgeContentKind, task_id: String, on_progress: Channel<TaskProgressEvent>) -> CurseforgeInstallFileResult` (instala o arquivo e dependências `RequiredDependency` `relationType == 3` na subpasta correta, aplica fallback automático via SHA-1 no Modrinth `POST /v2/version_files` quando `downloadUrl == null`, e retorna quaisquer arquivos ainda bloqueados em `blockedFiles`; bloqueia com `CoreError::Conflict` se a instância estiver rodando)
- `curseforge_import_modpack(archive_path: String, input: CurseforgeImportModpackInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> CurseforgeImportModpackResult` (importa `.zip` CurseForge com `manifest.json`, trata `neoforge-1.20.1-<ver>`, resolve arquivos em lote via `POST /v1/mods/files`, usa fallback automático via SHA-1 no Modrinth para `downloadUrl == null`, aplica `overrides/` com proteção contra path traversal, grava rastreamento em `<instanceDir>/flame/` e retorna `blockedFiles` para fluxo assistido; rollback automático em erro/cancelamento)
- `curseforge_watch_manual_downloads(instance_id: String, blocked_files: Vec<CurseforgeBlockedFile>, downloads_dir: Option<String>, task_id: String, on_progress: Channel<TaskProgressEvent>) -> CurseforgeWatchResult` (monitora a pasta `Downloads` do usuário ou `downloads_dir` informado com suporte a `task_cancel`, ignora `.crdownload`/`.part`/`.tmp`, valida cada arquivo encontrado por SHA-1, MD5 ou nome esperado e move atomicamente para a subpasta correta da instância)
- `curseforge_export_modpack(instance_id: String, input: CurseforgeExportModpackInput, task_id: String, on_progress: Channel<TaskProgressEvent>) -> CurseforgeExportModpackResult` (calcula Murmur2 seed `1` ignorando whitespace `0x09/0x0A/0x0D/0x20`, consulta `POST /v1/fingerprints/432`, referencia apenas arquivos com `isAvailable == true` em `manifest.json` e `modlist.html`, empacota o restante em `overrides/` e grava o `.zip` atomicamente via `.onyx.tmp`; bloqueia com `CoreError::Conflict` se a instância estiver rodando)

### Atualizações In-App (GitHub Releases)
- `updater_check(include_prerelease: Option<bool>) -> UpdateCheckResult` (revalida sempre via ETag contra GitHub Releases API de `Cl0udShifter/Onyx-Launcher`, valida SemVer, prioriza o binário standalone `Onyx-Launcher-x64.exe` em modo `inPlace` quando a pasta do executável é gravável com fallback automático para `*-setup.exe` em modo `installer`, resolve `SHA256SUMS.txt` e atualiza `settings.updates.lastCheckedAtUtc`)
- `updater_download(release: UpdateReleaseInfo, task_id: String, on_progress: Channel<TaskProgressEvent>) -> DownloadedUpdate` (baixa o binário ou instalador em `<dataDir>/updates/<version>/` validando SHA-256 em streaming; permitido mesmo com Minecraft rodando)
- `updater_install(installer_path: String) -> ()` (bloqueia com `CoreError::Conflict` se houver instância de Minecraft rodando; em modo `inPlace`, renomeia o `.exe` atual para `.old`, copia o novo `.exe` com rollback automático em erro, reinicia o novo processo e fecha o antigo, limpando o `.old` no próximo boot; em modo `installer`, executa o NSIS `.exe` com `RUNASINVOKER` e encerra o launcher)
- `updater_skip_version(version: Option<String>) -> GlobalSettings` (salva ou limpa `settings.updates.skippedVersion`)

## 6. Streaming, Concorrência e Garantias de Performance

- **Batching de logs**: `on_logs` agrupa até 50 linhas ou 50 ms antes de enviar ao WebView2; buffer circular no Core respeita `console.maxLines` e censura `access_token`, `session` e `uuid` antes de emitir.
- **Throttling de progresso**: `TaskProgressEvent` é emitido no máximo a cada 60 ms (ou na mudança de step/conclusão) para evitar saturação do IPC e re-renders no React.
- **Eventos globais (Tauri Events)**:
  - `instance:state-changed` -> `{ instanceId: String, state: InstanceRunState, crash: Option<CrashReportSummary> }`
  - `content:queue-updated` -> `ContentQueueUpdatedEvent` (`{ items: Vec<ContentQueueItem> }`)
  - `onyx://cli-action` -> `CliAction` (`{ launchInstance?, server?, world?, offlineUsername? }`), emitido quando uma segunda instância do binário encaminha flags de CLI via Named Pipe IPC para a instância já ativa no mesmo `dataDir`.
  - `instance:windows-changed` -> `InstanceWindowsChangedEvent` (`{ openInstanceIds: Vec<String> }`), emitido sempre que uma janela filha de instância é aberta ou destruída.
  - `instance-window:navigate` -> `InstanceWindowNavigateEvent` (`{ instanceId: String, tab: String }`), emitido para a janela filha já aberta quando `instance_window_open` é chamado novamente com `tab` especificado.
- **Flags de CLI e Single-Instance (Windows)**:
  - Flags aceitas pelo executável: `-d`/`--dir <caminho>`, `--launch <instanceId>`, `--server <host:port>`, `--world <folderName>` e `--offline <username>`.
  - A trava de instância única usa Win32 Named Mutex + Named Pipe indexados pelo hash SHA-256 do `dataDir` canônico (permitindo instalações portáteis com `--dir` diferentes em paralelo e focando/encaminhando via IPC quando o mesmo `dataDir` já está aberto).
- **Limpeza garantida**: o pipeline de launch executa `finalize()` em ordem reversa tanto em sucesso quanto em falha/cancelamento, removendo `natives/<pid>/` e liberando o lock de uso da conta.
