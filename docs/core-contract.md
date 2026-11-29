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
- `memory`: `{ minMb: u32, maxMb: u32, lowMemWarning: bool }`
- `window`: `{ width: u32, height: u32, maximized: bool }`
- `java`: `{ defaultPath: Option<String>, autoSwitch: bool, autoDownload: bool, pinnedByMajor: HashMap<u32, String>, extraJvmArgs: Vec<String> }`
- `console`: `{ showOnLaunch: bool, showOnError: bool, autoClose: bool, maxLines: u32 }`
- `network`: `{ maxConcurrentDownloads: u8, requestTimeoutSecs: u64, retryLimit: u8 }`
- `proxy`: `{ kind: "none" | "system" | "http" | "socks5", host: Option<String>, port: Option<u16>, username: Option<String>, passwordSecretKey: Option<String>, passToJvm: bool }`
- `updates`: `{ autoCheck: bool, checkIntervalHours: u32, includePrerelease: bool, skippedVersion: Option<String>, lastCheckedAtUtc: Option<String> }`

### 4.2 Autenticação e Contas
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
  - `lastError: Option<String>`
- `DeviceCodeChallenge`: `{ userCode: String, verificationUri: String, expiresAtUtc: String, intervalSecs: u64 }`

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
- `InstanceManifest`:
  - `schemaVersion: u32` (`1`)
  - `id: String` (ULID)
  - `name: String`
  - `iconKey: String`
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
- `InstanceSummary`: projeção leve de `InstanceManifest` + `runState: "idle" | "preparing" | "running" | "stopping" | "crashed"`.
- `InstanceGroup`: `{ id: String, name: String, collapsed: bool, order: u32 }`.

### 4.6 Launch e Logs
- `LaunchMode`: `"normal" | "offline" | "demo"`
- `LaunchRequest`: `{ instanceId: String, accountId: Option<String>, mode: LaunchMode, quickPlayServer: Option<String>, quickPlayWorld: Option<String> }`
- `LogLevel`: `"trace" | "debug" | "info" | "warn" | "error" | "fatal" | "launcher"`
- `LogEntry`: `{ seq: u64, timestampUtc: String, level: LogLevel, thread: Option<String>, logger: Option<String>, message: String }`
- `CrashReportSummary`: `{ exitCode: Option<i32>, latestCrashReportPath: Option<String>, summaryLine: Option<String> }`

### 4.7 Conteúdo (Modrinth)
- `ModEnvironmentFilter`: `"client" | "server" | "universal"`
- `ReleaseChannel`: `"release" | "beta" | "alpha"`
- `ModSearchQuery`: `{ query: String, minecraftVersion: String, loader: LoaderKind, offset: u32, limit: u32, sort: "relevance" | "downloads" | "follows" | "newest" | "updated", categories?: Vec<String>, environment?: Option<ModEnvironmentFilter>, openSourceOnly?: bool }`
- `ModCategory`: `{ name: String, iconSvg: String, header: String }`
- `ModProjectSummary`: `{ projectId: String, slug: String, title: String, description: String, iconUrl: Option<String>, author: String, downloads: u64, categories: Vec<String> }`
- `ModSearchResponse`: `{ hits: Vec<ModProjectSummary>, totalHits: u64, offset: u32, limit: u32 }`
- `ModGalleryImage`: `{ url: String, title: Option<String>, description: Option<String>, featured: bool }`
- `ModProjectDetail`: `{ projectId: String, slug: String, title: String, description: String, body: String, iconUrl: Option<String>, categories: Vec<String>, clientSide: String, serverSide: String, downloads: u64, followers: u64, licenseId: Option<String>, licenseUrl: Option<String>, sourceUrl: Option<String>, issuesUrl: Option<String>, wikiUrl: Option<String>, discordUrl: Option<String>, publishedAtUtc: String, updatedAtUtc: String, gameVersions: Vec<String>, loaders: Vec<String>, gallery: Vec<ModGalleryImage>, versionsCount: u32 }`
- `ModVersionDependency`: `{ projectId: Option<String>, versionId: Option<String>, dependencyType: "required" | "optional" | "incompatible" | "embedded" }`
- `ModVersionSummary`: `{ versionId: String, projectId: String, versionNumber: String, name: String, releaseType: "release" | "beta" | "alpha", datePublishedUtc: String, fileName: String, fileSize: u64, sha512: String, dependencies: Vec<ModVersionDependency> }`
- `InstalledMod`: `{ id: String, instanceId: String, projectId: Option<String>, versionId: Option<String>, name: String, version: Option<String>, fileName: String, sha512: String, enabled: bool, installedAtUtc: String }`
- `InstallModResult`: `{ primary: InstalledMod, dependencies: Vec<InstalledMod>, skippedAlreadyInstalled: Vec<String> }`
- `ContentInstallTarget`: `{ kind: "latest", projectId: String, preferredChannel?: Option<ReleaseChannel> }` ou `{ kind: "exactVersion", versionId: String, projectId?: Option<String> }`
- `ContentQueueStatus`: `"queued" | "resolving" | "downloading" | "installed" | "failed" | "cancelled"`
- `ContentQueueItem`: `{ taskId: String, instanceId: String, projectId: Option<String>, versionId: Option<String>, title: String, status: ContentQueueStatus, current: u64, total: u64, dependenciesCount: u32, error: Option<String>, updatedAtUtc: String }`
- `ContentQueueUpdatedEvent`: `{ items: Vec<ContentQueueItem> }`

### 4.8 Atualizações In-App (GitHub Releases)
- `UpdateReleaseInfo`: `{ version: String, tagName: String, name: String, notes: String, publishedAtUtc: String, htmlUrl: String, isPrerelease: bool, assetName: String, downloadUrl: String, assetSize: u64, sha256: Option<String> }`
- `UpdateCheckResult`: `{ currentVersion: String, updateAvailable: bool, skipped: bool, release: Option<UpdateReleaseInfo>, checkedAtUtc: String }`
- `DownloadedUpdate`: `{ version: String, installerPath: String, sha256Verified: bool }`

## 5. Comandos Expostos (Tauri Commands)

Todos retornam `CoreResult<T>` e são exportados automaticamente em `src/lib/bindings.ts`.

### App e Configurações
- `get_app_info() -> AppInfo`
- `settings_get() -> GlobalSettings`
- `settings_update(settings: GlobalSettings) -> GlobalSettings`

### Autenticação e Contas
- `auth_list_accounts() -> Vec<Account>`
- `auth_set_active_account(account_id: String) -> Account`
- `auth_remove_account(account_id: String) -> ()`
- `auth_add_offline_account(username: String) -> Account`
- `auth_login_msa_loopback(task_id: String) -> Account`
- `auth_login_msa_device_code(task_id: String, on_code: Channel<DeviceCodeChallenge>) -> Account`
- `auth_refresh_account(account_id: String) -> Account`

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
- `instance_create(input: CreateInstanceInput) -> InstanceManifest`
- `instance_update(id: String, patch: UpdateInstanceInput) -> InstanceManifest`
- `instance_delete(id: String, move_to_trash: bool) -> ()`
- `instance_open_folder(id: String) -> ()`
- `group_list() -> Vec<InstanceGroup>`
- `group_upsert(group: InstanceGroup) -> InstanceGroup`
- `group_delete(id: String) -> ()`

### Launch, Logs e Tarefas
- `launch_instance(req: LaunchRequest, task_id: String, on_progress: Channel<TaskProgressEvent>, on_logs: Channel<Vec<LogEntry>>) -> ()`
- `launch_kill_instance(instance_id: String) -> ()`
- `launch_get_recent_logs(instance_id: String, limit: u32) -> Vec<LogEntry>`
- `launch_export_anonymized_log(instance_id: String) -> String`
- `task_cancel(task_id: String) -> ()`

### Conteúdo (Modrinth)
- `content_search_mods(query: ModSearchQuery) -> ModSearchResponse` (suporta filtros de `categories`, `environment` e `openSourceOnly`)
- `content_list_categories() -> Vec<ModCategory>` (categorias de mods do Modrinth com cache em memória de 10 min)
- `content_get_project(project_id: String) -> ModProjectDetail` (página completa do mod em Markdown, galeria, licença e links; cache em memória de 5 min para navegação instantânea)
- `content_list_mod_versions(project_id: String, minecraft_version: String, loader: LoaderKind) -> Vec<ModVersionSummary>` (inclui `dependencies` por versão)
- `content_install_mod(instance_id: String, version_id: String, task_id: String, on_progress: Channel<TaskProgressEvent>) -> InstalledMod` (instala a versão exata + todas as dependências `required` recursivas em paralelo, profundidade máx. 20, anti-ciclo, deduplicação e override Quilt/Fabric)
- `content_install_latest(instance_id: String, project_id: String, preferred_channel: Option<ReleaseChannel>, task_id: String, on_progress: Channel<TaskProgressEvent>) -> InstallModResult` (escolhe automaticamente a melhor versão compatível e instala com dependências)
- `content_enqueue_install(instance_id: String, title: String, target: ContentInstallTarget) -> ContentQueueItem` (enfileira download em segundo plano sem bloquear a UI; deduplica cliques/Enter repetidos; cancelável via `task_cancel(task_id)`)
- `content_list_install_queue(instance_id: Option<String>) -> Vec<ContentQueueItem>`
- `content_clear_finished_queue(instance_id: Option<String>) -> ()`
- `content_list_installed_mods(instance_id: String) -> Vec<InstalledMod>`
- `content_toggle_mod(instance_id: String, content_id: String, enabled: bool) -> InstalledMod`
- `content_remove_mod(instance_id: String, content_id: String) -> ()`

### Atualizações In-App (GitHub Releases)
- `updater_check(include_prerelease: Option<bool>) -> UpdateCheckResult` (consulta GitHub Releases API de `Cl0udShifter/Onyx-Launcher` com cache `ETag`, valida SemVer, resolve `SHA256SUMS.txt` se presente e atualiza `settings.updates.lastCheckedAtUtc`)
- `updater_download(release: UpdateReleaseInfo, task_id: String, on_progress: Channel<TaskProgressEvent>) -> DownloadedUpdate` (baixa o instalador NSIS `.exe` em `<dataDir>/updates/<version>/` validando SHA-256 em streaming; permitido mesmo com Minecraft rodando)
- `updater_install(installer_path: String) -> ()` (bloqueia com `CoreError::Conflict` se houver instância de Minecraft rodando; executa o instalador `.exe` com `RUNASINVOKER` e encerra o launcher)
- `updater_skip_version(version: Option<String>) -> GlobalSettings` (salva ou limpa `settings.updates.skippedVersion`)

## 6. Streaming, Concorrência e Garantias de Performance

- **Batching de logs**: `on_logs` agrupa até 50 linhas ou 50 ms antes de enviar ao WebView2; buffer circular no Core respeita `console.maxLines` e censura `access_token`, `session` e `uuid` antes de emitir.
- **Throttling de progresso**: `TaskProgressEvent` é emitido no máximo a cada 60 ms (ou na mudança de step/conclusão) para evitar saturação do IPC e re-renders no React.
- **Eventos globais (Tauri Events)**:
  - `instance:state-changed` -> `{ instanceId: String, state: InstanceRunState, crash: Option<CrashReportSummary> }`
  - `content:queue-updated` -> `ContentQueueUpdatedEvent` (`{ items: Vec<ContentQueueItem> }`)
- **Limpeza garantida**: o pipeline de launch executa `finalize()` em ordem reversa tanto em sucesso quanto em falha/cancelamento, removendo `natives/<pid>/` e liberando o lock de uso da conta.
