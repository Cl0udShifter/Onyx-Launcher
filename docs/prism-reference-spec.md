# Especificação de Referência Técnica: Prism Launcher para o Onyx Launcher

Este documento consolida a análise direta do código-fonte do Prism Launcher (clonado em `C:\Users\Daniel\Desktop\meus projetos\_ref\PrismLauncher`) em formato de especificação implementável. O objetivo é servir de base técnica completa para projetar e construir o Core e a UI do **Onyx Launcher** do zero, em outra stack e com identidade visual própria.

## 0. Visão Geral, Escopo e Diretrizes

### Escopo mapeado em profundidade
1. **Núcleo de jogo**: Autenticação Microsoft (OAuth2 + Device Code) e Offline, Contas múltiplas e Skins/Capes, Prism Meta Server e downloads da Mojang, Assets, Mod Loaders (Fabric, Quilt, Forge, NeoForge), descoberta/validação/download de Java no Windows, pipeline completo de Launch, montagem da JVM, Logs e detecção de Crash.
2. **Ecossistema de conteúdo**: Modrinth API v2, CurseForge API v1 (`flame`), importação/exportação de modpacks (`.mrpack` e `.zip`), gerenciamento local de Mods, Resource Packs, Shader Packs e Data Packs, verificação de atualizações e resolução de dependências.
3. **Gerenciamento de instâncias**: Estrutura global e por instância, herança de configurações, grupos, clonagem/symlinks, importação/exportação `.zip`, ícones, mundos (`level.dat`), servidores (`servers.dat`), screenshots e análise de backups.
4. **Infraestrutura e recursos auxiliares**: Camada HTTP, cache condicional, proxy, engine de tarefas assíncronas, auto-updater no Windows, escrita atômica, single-instance/IPC e Discord RPC.

### Itens explicitamente fora de escopo
- Plataformas e loaders legados: FTB Legacy, Technic, ATLauncher, LiteLoader e autenticação legada Mojang/Yggdrasil.
- Camada de interface em Qt/C++ (`launcher/ui/`, widgets, layouts, QSS).
- Especificidades de Linux e macOS (GameMode, MangoHud, Flatpak, AppImage, macOS sandbox/Sparkle/bundles).
- Traduções/i18n e scripts de empacotamento/instaladores do Prism.

### Diretriz de compatibilidade do Onyx
O Onyx adotará **formato próprio** inspirado na arquitetura do Prism, sem obrigação de compatibilidade binária com `instance.cfg` ou `mmc-pack.json` (exceto na importação/exportação de pacotes padrão da comunidade como `.mrpack`, CurseForge `.zip` e MultiMC/Prism `.zip`). Ao final de cada subsistema há recomendações explícitas do que manter, corrigir ou simplificar no Onyx.

---

## 1. Autenticação, Contas e Skins

### 1.1 Fluxos de Autenticação Microsoft (MSA)

**Configuração base (`buildconfig/BuildConfig.h`, `CMakeLists.txt`):**
- Client ID padrão do Prism: `c36a9fb6-4f2a-41ff-90bd-ae7cc92031eb` (sobrescritível via `MSAClientIDOverride`). O Onyx deve registrar um Client ID próprio no Microsoft Entra / Azure.
- Escopo OAuth2: `XboxLive.SignIn XboxLive.offline_access`
- Authorization URL: `https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize`
- Token URL: `https://login.microsoftonline.com/consumers/oauth2/v2.0/token`
- Device Code URL: `https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode`

#### A. OAuth2 Authorization Code (`MSAStep`, `silent = false`)
- Injeta o parâmetro `prompt=select_account` na URL de autorização.
- Limpa o estado da conta (`AccountData`) e fixa `msaClientID = m_clientId`.
- **Seleção do Redirect URI**:
  1. **Loopback HTTP (`http://127.0.0.1:<porta_efemera>/`)**: usado em instalações portáteis ou quando o custom URI scheme não está registrado no SO (no Windows, verificado em `HKCU\Software\Classes\<bin>\shell\open\command`). Ao receber o callback, retorna HTML redirecionando para a página de sucesso.
  2. **Custom URI Scheme (`<bin>://oauth/microsoft`)**: o SO invoca o binário do launcher, que encaminha os query params via IPC para a instância aberta.
- Ao concluir (`granted`), armazena `msaClientID`, `msaToken.issueInstant` (UTC), `msaToken.notAfter`, `msaToken.token` (`access_token`), `msaToken.refresh_token` e `msaToken.extra`.

#### B. Device Code Flow RFC 8628 (`MSADeviceCodeStep`)
1. **Solicitação do código**:
   - `POST https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode`
   - Headers: `Content-Type: application/x-www-form-urlencoded`, `Accept: application/json`
   - Body: `client_id=<clientId>&scope=XboxLive.SignIn%20XboxLive.offline_access`
   - Response JSON: `{ "device_code", "user_code", "verification_uri", "expires_in", "interval", "error", "error_description" }`.
   - Valida que `device_code`, `user_code`, `verification_uri` não estão vazios e `expires_in != 0`. Default de `interval`: `5` segundos.
   - Exibe `verification_uri` e `user_code` ao usuário; inicia timer de expiração (`expires_in * 1000` ms) e timer de polling (`interval * 1000` ms).
2. **Polling de token**:
   - `POST https://login.microsoftonline.com/consumers/oauth2/v2.0/token`
   - Headers: `Content-Type: application/x-www-form-urlencoded`, `Accept: application/json`
   - Body: `client_id=<clientId>&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code&device_code=<device_code>`
   - **Regras de polling e backoff (RFC 8628 seção 3.5)**:
     - Timeout de rede: dobra o intervalo (`interval *= 2`) e reagenda.
     - `error == "slow_down"`: aumenta `interval += 5` segundos e reagenda.
     - `error == "authorization_pending"`: mantém `interval` e reagenda.
     - Qualquer outro `error` JSON (`authorization_declined`, `expired_token`, `bad_verification_code`): falha imediata com `STATE_FAILED_HARD`.
     - Erro de rede transitório sem payload de erro OAuth: reagenda mantendo `interval`.

#### C. Refresh Silencioso (`MSAStep`, `silent = true`)
- Pré-condições: falha com `STATE_DISABLED` se `msaClientID != m_clientId` ou `msaToken.refresh_token` estiver vazio.
- Executa `POST https://login.microsoftonline.com/consumers/oauth2/v2.0/token` com `grant_type=refresh_token`, `refresh_token`, `client_id` e `scope`.
- Mapeamento de falhas: `NetworkError` -> `STATE_OFFLINE`; erro OAuth explícito (ex: `invalid_grant`) -> `STATE_FAILED_HARD`; outros erros de requisição -> `STATE_FAILED_SOFT`.

### 1.2 Cadeia Completa de Tokens, `XErr` e Máquina de Estados

Executada em ordem estrita em `AuthFlow` para contas `MSA`:

1. **MSA OAuth Token** (`MSAStep` ou `MSADeviceCodeStep`) -> `msaToken`
2. **Xbox Live User Token (`XboxUserStep`)**:
   - `POST https://user.auth.xboxlive.com/user/authenticate`
   - Headers: `Content-Type: application/json`, `Accept: application/json`, `x-xbl-contract-version: 1`
   - Request:
     ```json
     {
       "Properties": {
         "AuthMethod": "RPS",
         "SiteName": "user.auth.xboxlive.com",
         "RpsTicket": "d=<msaToken.token>"
       },
       "RelyingParty": "http://auth.xboxlive.com",
       "TokenType": "JWT"
     }
     ```
   - Response: extrai `IssueInstant`, `NotAfter`, `Token` e o primeiro objeto de `DisplayClaims.xui[]` contendo `"uhs"` (user hash) -> `userToken`.
3. **XSTS Token (`XboxAuthorizationStep`)**:
   - `POST https://xsts.auth.xboxlive.com/xsts/authorize`
   - Headers: `Content-Type: application/json`, `Accept: application/json`, `x-xbl-contract-version: 1`
   - Request:
     ```json
     {
       "Properties": {
         "SandboxId": "RETAIL",
         "UserTokens": ["<userToken.token>"]
       },
       "RelyingParty": "rp://api.minecraftservices.com/",
       "TokenType": "JWT"
     }
     ```
   - Valida que `uhs` retornado é idêntico ao `userToken.extra["uhs"]` -> salva em `mojangservicesToken`.
   - **Códigos `XErr` (HTTP 401 com JSON `{ "XErr": <int64> }`)** encerram com `STATE_FAILED_SOFT`:

| Código `XErr` | Significado |
|---|---|
| `2148916233` | Conta Microsoft sem perfil Xbox Live criado. |
| `2148916235` | Xbox Live indisponível no país/região da conta. |
| `2148916238` | Conta de menor de idade não vinculada a uma família Microsoft. |
| `2148916236` | Requer comprovação de idade na conta Microsoft. |
| `2148916237` | Limite de tempo de jogo atingido (conta bloqueada para login). |
| `2148916227` | Conta banida pelo Xbox por violação dos Padrões da Comunidade. |
| `2148916229` | Conta restrita pelo responsável (sem permissão para jogar online). |
| `2148916234` | Conta ainda não aceitou os Termos de Serviço do Xbox. |

4. **Minecraft Launcher Login (`LauncherLoginStep`)**:
   - `POST https://api.minecraftservices.com/launcher/login`
   - Headers: `Content-Type: application/json`, `Accept: application/json`
   - Request:
     ```json
     {
       "xtoken": "XBL3.0 x=<uhs>;<xsts_token>",
       "platform": "PC_LAUNCHER"
     }
     ```
   - Response: `access_token` (JWT), `username`, `expires_in` (tipicamente `86400`s = 24h) -> `yggdrasilToken`.
5. **Entitlements (`EntitlementsStep`)**:
   - `GET https://api.minecraftservices.com/entitlements/license?requestId=<UUIDv4_sem_chaves>`
   - Headers: `Content-Type: application/json`, `Accept: application/json`, `Authorization: Bearer <yggdrasilToken.token>`
   - Response: percorre `items[]`: `name == "game_minecraft"` define `canPlayMinecraft = true`; `name == "product_minecraft"` define `ownsMinecraft = true`.
6. **Minecraft Profile (`MinecraftProfileStep`)**:
   - `GET https://api.minecraftservices.com/minecraft/profile`
   - Headers: `Content-Type: application/json`, `Accept: application/json`, `Authorization: Bearer <yggdrasilToken.token>`
   - HTTP 404 é tratado como estado válido sem perfil criado.
   - Response: `id` (UUID 32 hex sem hífens), `name`, `skins[]` (seleciona `state == "ACTIVE"`, normaliza `http://textures.minecraft.net` para `https://`), `capes[]` (salva todas e marca `currentCape` onde `state == "ACTIVE"`).
7. **Download da Skin (`GetSkinStep`)**:
   - `GET <minecraftProfile.skin.url>` -> salva bytes PNG. Falha não aborta o login.

**Classificação HTTP em steps 2, 3, 4 e 6**:
- Erro 4xx (exceto 403) -> `STATE_FAILED_SOFT`.
- Erro de rede, timeout, 5xx ou 403 (`ContentAccessDenied`, comum em bloqueio temporário de IP pelo Xbox) -> `STATE_OFFLINE` (permite fallback offline no launch).

**Máquina de Estados (`AccountTaskState` -> `AccountState`)**:

| `AccountTaskState` | Terminal | `AccountState` | Efeito colateral |
|---|---|---|---|
| `STATE_CREATED` | Não | (inalterado) | Limpa `errorString` |
| `STATE_WORKING` | Não | `Working` | Avança para o próximo step |
| `STATE_SUCCEEDED` | Sim | `Online` | `validity = Certain` |
| `STATE_OFFLINE` | Sim | `Offline` | Mantém tokens em cache para retry/offline |
| `STATE_DISABLED` | Sim | `Disabled` | Client ID mudou ou sem `refresh_token`; exige relogin |
| `STATE_FAILED_SOFT` | Sim | `Errored` | Mantém tokens; erro recuperável ou `XErr` |
| `STATE_FAILED_HARD` | Sim | `Expired` | Zera `msaToken.token`, `refresh_token` e `validity = None` |
| `STATE_FAILED_GONE` | Sim | `Gone` | Zera `validity = None` |

### 1.3 Contas Offline e `AuthSession`

- **Geração de UUID Offline (`uuidFromUsername`)**: idêntica ao `UUID.nameUUIDFromBytes` do Java (UUID v3 / MD5):
  1. Calcula MD5 de `"OfflinePlayer:" + username` em UTF-8.
  2. `digest[6] = (digest[6] & 0x0f) | 0x30` (versão 3).
  3. `digest[8] = (digest[8] & 0x3f) | 0x80` (variante RFC 4122).
- **Campos de conta Offline**: `type = Offline`, `yggdrasilToken.token = "0"`, `minecraftProfile.id = <uuid_v3_32hex>`, `minecraftProfile.name = username`.
- **Restrição do Prism**: o Prism exige ao menos uma conta MSA com `ownsMinecraft == true` (`AccountList::anyAccountIsValid()`) para permitir adicionar conta offline ou lançar fora do modo Demo.
- **`AuthSession` passada ao jogo**:
  - Normal/Offline: `access_token` (JWT ou `"0"`), `player_name`, `uuid`, `user_type` (`"msa"` ou `"offline"`), `session = "token:<access_token>:<profileId>"` (ou `"-"` se vazio).
  - Fallback offline de conta MSA: `session = "-"`, `access_token = "0"`, `player_name`.
  - Demo: `session = "-"`, `access_token = "0"`, `launchMode = Demo` (injeta `--demo` no jogo).

### 1.4 Persistência Multi-Conta (`accounts.json`)

Schema (`formatVersion: 3`, escrita atômica com permissões restritas ao usuário):
```json
{
  "formatVersion": 3,
  "accounts": [
    {
      "active": true,
      "type": "MSA",
      "msa-client-id": "<client_id>",
      "msa": { "iat": 1700000000, "exp": 1700003600, "token": "...", "refresh_token": "...", "extra": {} },
      "utoken": { "iat": 1700000000, "exp": 1701209600, "token": "...", "extra": { "uhs": "..." } },
      "xrp-mc": { "iat": 1700000000, "exp": 1700057600, "token": "...", "extra": { "uhs": "..." } },
      "ygg": { "iat": 1700000000, "exp": 1700086400, "token": "<minecraft_jwt>" },
      "profile": {
        "id": "<uuid_32_hex>",
        "name": "<player_name>",
        "cape": "<active_cape_id>",
        "skin": { "id": "...", "url": "https://textures.minecraft.net/...", "variant": "CLASSIC", "data": "<base64_png>" },
        "capes": [{ "id": "...", "url": "https://...", "alias": "Migrator", "data": "<base64_png>" }]
      },
      "entitlement": { "ownsMinecraft": true, "canPlayMinecraft": true }
    }
  ]
}
```
- **Deduplicação**: por `profile.id` (substitui conta existente preservando o estado `active`).
- **Política de renovação**: nunca renova conta em uso por instância rodando (`isInUse()`). Renova se `validity == Assumed` (recém-carregada do disco) ou se faltam menos de **12 horas** para `ygg.exp`. Em background, processa 1 conta a cada 20 segundos e reavalia a fila a cada 1 hora.

### 1.5 Gerenciamento de Skins e Capes (`launcher/minecraft/skins/`)

Todos os endpoints exigem `Authorization: Bearer <yggdrasilToken.token>`:
- **Upload de skin**: `POST https://api.minecraftservices.com/minecraft/profile/skins` (`multipart/form-data` com part `file` `image/png` e part `variant` `"CLASSIC"` ou `"SLIM"`).
- **Resetar skin**: `DELETE https://api.minecraftservices.com/minecraft/profile/skins/active`.
- **Equipar cape**: `PUT https://api.minecraftservices.com/minecraft/profile/capes/active` com JSON `{"capeId":"<capeId>"}` e `Content-Type: application/json`.
- **Remover cape**: `DELETE https://api.minecraftservices.com/minecraft/profile/capes/active`.
- **Cache local**: diretório `skins/` com `index.json` e arquivos `<name>.png`. Valida dimensões `64x64` ou `64x32` (converte `64x32` para `64x64` espelhando membros). Avatar/rosto é extraído de `(8, 8, 8x8)` sobreposto por `(40, 8, 8x8)`.

### 1.6 Casos de Borda e Recomendações para o Onyx
- **Bugs do Prism a evitar**: `MSADeviceCodeStep` mistura hora local em `notAfter` com UTC em `issueInstant` (usar estritamente UTC); `MSADeviceCodeStep` reinicia `perform()` em loop infinito ao expirar (encerrar ao expirar e pedir ação do usuário); `EntitlementsStep` ignora erros HTTP; `PUT /capes/active` omite `Content-Type: application/json`; após trocar skin, o Prism refaz o login inteiro em vez de usar o perfil retornado pela própria API.
- **Simplificações para o Onyx**:
  1. Usar **OAuth2 Loopback HTTP (`http://127.0.0.1:<porta>/callback`) + PKCE (`S256`)** como fluxo primário (evita quebrar em modo portátil ou por registro de URI scheme no Windows), mantendo Device Code como fallback.
  2. Armazenar texturas de skin/cape como arquivos PNG separados em cache, nunca em Base64 dentro do arquivo de contas.
  3. Proteger `refresh_token` e `access_token` com armazenamento seguro do SO (ex: Windows DPAPI / Credential Manager) em vez de texto puro.
  4. Considerar assinantes de Xbox Game Pass verificando `canPlayMinecraft || ownsMinecraft` (ou existência de perfil em `/minecraft/profile`).

---

## 2. Meta Server, Downloads do Minecraft, Assets e Mod Loaders

### 2.1 Arquitetura do Prism Meta Server

**URLs padrão (`CMakeLists.txt`, `BuildConfig.h`):**
- Meta Server: `https://meta.prismlauncher.org/v1/` (override via `MetaURLOverride`)
- Bibliotecas Mojang fallback: `https://libraries.minecraft.net/`
- Assets Mojang: `https://resources.download.minecraft.net/` (override via `ResourceURLOverride`)

**Endpoints e cache em cascata (`meta/`):**
Todos exigem `formatVersion: 1`:
1. `GET /v1/index.json`: `{ "formatVersion": 1, "packages": [{ "uid", "name", "sha256" }] }`
2. `GET /v1/<uid>/index.json`: `{ "formatVersion": 1, "uid", "name", "versions": [{ "version", "releaseTime", "type", "recommended", "volatile", "sha256", "requires": [...], "conflicts": [...] }] }`
3. `GET /v1/<uid>/<version>.json`: documento `VersionFile` completo do componente.

**UIDs oficiais relevantes:**
- `net.minecraft` (jogo base; único que define `minecraftVersion`, `type` e `assetIndex`)
- `org.lwjgl3` (LWJGL 3) e `org.lwjgl` (LWJGL 2)
- `net.fabricmc.fabric-loader` e `net.fabricmc.intermediary`
- `org.quiltmc.quilt-loader` e `org.quiltmc.hashed`
- `net.minecraftforge` e `net.neoforged`
- `net.minecraft.java` (índice de runtimes Java)

**Validação em cascata por SHA-256**: `index.json` é revalidado via `ETag`/`Last-Modified` (HTTP 304). Cada `<uid>/index.json` tem seu `sha256` declarado no `index.json` pai; cada `<uid>/<version>.json` tem seu `sha256` declarado no `<uid>/index.json`. Se o arquivo local bater com o `sha256` esperado, nenhuma requisição HTTP é feita. Se divergir ou estiver corrompido, é baixado novamente com validação em streaming de SHA-256 + parsing JSON antes do commit atômico.

### 2.2 Resolução de Componentes e Dependências (`PackProfile`, `ComponentUpdateTask`)

- Cada entrada em `requires`/`conflicts` tem `{ "uid", "equals", "suggests" }`. `equals` exige versão exata (conflito entre dois `equals` diferentes aborta); `suggests` seleciona a maior versão sugerida.
- **Conflitos entre loaders**: Forge, NeoForge, Fabric e Quilt são marcados como mutuamente conflitantes via tabela estática `KNOWN_MODLOADERS`.
- **Algoritmo de resolução**:
  1. Carrega componentes (priorizando patch local em `<instance>/patches/<uid>.json` sobre o Meta).
  2. Se um componente `important` (`net.minecraft`) mudou de versão, remove dependências obsoletas e atualiza componentes ligados para a versão compatível recomendada/mais recente.
  3. Agrega `requires`, remove componentes `dependencyOnly && cachedVolatile` órfãos, injeta componentes faltantes **antes** do primeiro dependente (`indexOfFirstDependee`) garantindo que `org.lwjgl3` seja aplicado antes de `net.minecraft` e mod loaders depois de `net.minecraft`.
  4. Repete até estabilizar.
- **Ordem de aplicação**: estritamente a ordem do array `components` (o campo numérico `order` é legado).
- **Traits (`+traits`)**: união acumulativa de flags lidas no launch:
  - `feature:is_quick_play_multiplayer`: usa `--quickPlayMultiplayer <host>:<port>` (MC 1.20+).
  - `feature:is_quick_play_singleplayer`: usa `--quickPlaySingleplayer <world>`.
  - `legacyLaunch` / `alphaLaunch`: exige wrapper legado com Applet (pré-1.6).
  - `legacyServices`: ativa `--add-opens java.base/java.net=ALL-UNNAMED` em Java 9+ e fixes de skin legados.

### 2.3 Schemas de `mmc-pack.json`, `VersionFile` e `Library`

**`mmc-pack.json` (`formatVersion: 1`):**
```json
{
  "formatVersion": 1,
  "components": [
    {
      "uid": "net.minecraft",
      "version": "1.21.4",
      "important": true,
      "dependencyOnly": false,
      "disabled": false,
      "cachedName": "Minecraft",
      "cachedVersion": "1.21.4",
      "cachedRequires": [{ "uid": "org.lwjgl3", "suggests": "3.3.3" }],
      "cachedConflicts": [],
      "cachedVolatile": false
    }
  ]
}
```

**`VersionFile` (`OneSixVersionFormat`):**
- Metadados: `formatVersion`, `uid`, `name`, `version`, `type`, `releaseTime`, `volatile`, `requires`, `conflicts`.
- Java: `compatibleJavaMajors` (ex: `[21]`), `compatibleJavaName` (ex: `"java-runtime-delta"`).
- Execução: `mainClass` (último não-vazio vence), `minecraftArguments` (último não-vazio sobrescreve), `+jvmArgs` (concatenado), `+tweakers` (deduplicado, passados como `--tweakClass <cls>`), `+traits` (união), `+agents` (`Library` + `argument` opcional).
- Artefatos: `mainJar`, `libraries` (entram no classpath ou natives, deduplicados por `group:artifact:classifier` mantendo maior versão), `mavenFiles` (baixados em `libraries/`, **não** entram no classpath e **não** são deduplicados), `jarMods`.
- Assets: `assetIndex: { "id", "sha1", "size", "totalSize", "url" }`.
- Nota: o Prism não parseia `arguments.game`/`arguments.jvm`/`logging` brutos da Mojang porque `meta.prismlauncher.org` pré-converte esses manifestos para `OneSixVersionFormat`.

**`Library` e `GradleSpecifier`:**
- `name`: `groupId:artifactId:version[:classifier][@ext]` (padrão `ext = jar`) -> caminho em `libraries/`: `<groupId '.'->'/'>/<artifactId>/<version>/<artifactId>-<version>[-<classifier>].<ext>`.
- `downloads`: `artifact: { url, sha1, size }` e `classifiers: { "<classifier>": { url, sha1, size } }`.
- `natives`: mapa `os_key -> classifier` (ex: `"windows": "natives-windows-${arch}"`, `"windows-arm64": "natives-windows-arm64"`). `${arch}` é substituído por `"32"` ou `"64"` conforme a arquitetura da JVM.
- `rules`: `[{ "action": "allow"|"disallow", "os": { "name": "..." } }]`. Lista vazia = permitido. Lista não vazia inicia como `disallow` e cada regra que casa o OS atualiza o resultado. No Windows, testa primeiro `windows-x86_64` / `windows-x86` / `windows-arm64` e faz fallback para `windows` em arquiteturas x86/x86_64.
- `url`: repositório Maven base quando `downloads` não existe (fallback `https://libraries.minecraft.net/`).
- Extensões: `MMC-hint` (`"local"` ou `"always-stale"`), `MMC-absoluteUrl`, `MMC-filename`.

### 2.4 Pipeline de Download de Bibliotecas e Assets

1. **`LibrariesTask`**: percorre `libraries`, `nativeLibraries`, `mavenFiles`, `agents`, `mainJar` e `jarMods`. Marca entradas de bibliotecas como eternas no cache (`Option::MakeEternal`). Quando há `sha1`, valida via `ChecksumValidator(Sha1)` em streaming. Para natives com `${arch}`, baixa ambas variantes `32` e `64` se existirem. Arquivos com `MMC-hint: "local"` ausentes abortam a task.
2. **`AssetUpdateTask`**:
   - Baixa `assetIndex.url` para `assets/indexes/<id>.json` validando `sha1`.
   - Lê `virtual`, `map_to_resources` e `objects: { "<relPath>": { hash, size } }`.
   - Para cada objeto, verifica se `assets/objects/<hash[0..2]>/<hash>` existe com `file.size() == size`. Se faltar ou diferir, baixa de `https://resources.download.minecraft.net/<hash[0..2]>/<hash>` validando `sha1 == hash`.
3. **Reconstrução de Assets (`ReconstructAssets`)**:
   - Versões modernas (`1.7.3+`, `virtual = false`, `map_to_resources = false`): não copia nada; o jogo lê de `assets/objects/` via `--assetsDir` e `--assetIndex`.
   - `virtual = true`: copia objetos para `assets/virtual/<id>/<relPath>`.
   - `map_to_resources = true`: copia objetos para `<gameRoot>/resources/<relPath>`.

### 2.5 Integração de Mod Loaders Modernos via Meta

O Prism não possui instaladores hardcoded para cada loader; o Meta server expressa todos em `VersionFile`:
- **Fabric (`net.fabricmc.fabric-loader`)**: requer `net.fabricmc.intermediary` (versão igual ao MC), define `mainClass = net.fabricmc.loader.impl.launch.knot.KnotClient` e bibliotecas do Maven `https://maven.fabricmc.net/`.
- **Quilt (`org.quiltmc.quilt-loader`)**: requer `org.quiltmc.hashed` (ou intermediary), `mainClass = org.quiltmc.loader.impl.launch.knot.KnotClient`, Maven `https://maven.quiltmc.org/repository/release/`. Para busca de mods, Quilt habilita compatibilidade com Fabric automaticamente.
- **Forge 1.13+ e NeoForge (`net.minecraftforge`, `net.neoforged`)**:
  - `requires`: `net.minecraft` com `equals` exato.
  - `mavenFiles`: installer, universal jar, libs de processamento e módulos do `BootstrapLauncher`/`ModLauncher` (ficam em `libraries/`, fora do `-cp`).
  - `+jvmArgs`: configura JPMS (`-p`, `--add-modules`, `--add-opens`, `--add-exports`, `-DlibraryDirectory=${library_directory}`), com substituição dos tokens `${library_directory}`, `${classpath_separator}` (`;` no Windows), `${version_name}`, `${version_type}`, `${profile_name}`, `${game_directory}`, `${assets_root}`, `${assets_index_name}`, `${game_assets}`.
  - `mainClass`: usa **ForgeWrapper** (`io.github.zekerzhayard.forgewrapper.installer.Main`), que executa os processors do Forge no primeiro launch e delega para `cpw.mods.bootstraplauncher.BootstrapLauncher`.
  - NeoForge em MC `1.20.1` também inclui `Forge` como loader compatível na busca de mods.
- **Forge legado (1.6 - 1.12.2)**: `mainClass = net.minecraft.launchwrapper.Launch` + `+tweakers` (`net.minecraftforge.fml.common.launcher.FMLTweaker`).

### 2.6 Casos de Borda e Recomendações para o Onyx
- **Armadilhas**: `${arch}` em natives deve usar a arquitetura da JVM escolhida (não do SO); `mavenFiles` nunca podem ser deduplicados; `cachedVolatile` tem bug de chave (`volatile` vs `cachedVolatile`) no Prism; `extract.exclude` (ex: `META-INF/`) é ignorado pelo Prism na extração de natives.
- **Simplificações para o Onyx**:
  1. **Consumir `https://meta.prismlauncher.org/v1/` diretamente** (respeitando boas práticas de cache e User-Agent): unifica Mojang, LWJGL, Fabric, Quilt, Forge e NeoForge em um único schema e dispensa reimplementar o instalador/processors do Forge/NeoForge.
  2. Resolver dependências de componentes de forma pura (grafo em memória + ordenação topológica) em vez de mutação recursiva com `indexOfFirstDependee`.
  3. Respeitar `extract.exclude` ao extrair natives (pulando `META-INF/`).
  4. Omitir no MVP `jarMods`, `LegacyFMLLibrariesTask` (<= 1.5.2) e `appletClass` se o foco for Minecraft 1.6+.

---

## 3. Java, Pipeline de Launch, Montagem da JVM e Logs/Crash

### 3.1 Descoberta e Validação do Java no Windows (`launcher/java/`)

No Windows, o executável padrão é `javaw.exe` (evita janela de console extra). `JavaUtils::FindJavaPaths()` coleta candidatos nesta ordem (x64 antes de x86) e deduplica:
1. **Registro do Windows (`HKCU` e `HKLM`, `KEY_WOW64_64KEY` depois `KEY_WOW64_32KEY`)**:
   - Oracle legado: `SOFTWARE\JavaSoft\Java Runtime Environment` e `Java Development Kit` (valor `JavaHome`).
   - Oracle Java 9+: `SOFTWARE\JavaSoft\JRE` e `JDK` (`JavaHome`).
   - AdoptOpenJDK / Eclipse Foundation / Eclipse Adoptium / Microsoft JDK (x64): `SOFTWARE\<Vendor>\<JRE|JDK>\<ver>\hotspot\MSI` (valor `Path`).
   - IBM Semeru: `SOFTWARE\Semeru\<JRE|JDK>\<ver>\openj9\MSI` (valor `Path`).
   - Azul Zulu: `SOFTWARE\Azul Systems\Zulu` (`InstallationPath`).
   - BellSoft Liberica: `SOFTWARE\BellSoft\Liberica` (`InstallationPath`).
2. **Caminhos fixos legados**: `C:/Program Files/Java/jre{8,7,6}/bin/javaw.exe` e `Program Files (x86)`.
3. **PATH**: `"javaw"` e cada diretório do `PATH` + `/javaw.exe`.
4. **Runtimes do launcher oficial Mojang**: BFS procurando pasta `bin` em `%APPDATA%\.minecraft\runtime` e `%LOCALAPPDATA%\Packages\Microsoft.4297127D64EC6_8wekyb3d8bbwe\LocalCache\Local\runtime` (MS Store).
5. **Runtimes gerenciados pelo launcher**: subpastas de `<dataDir>/java/` (`<subpasta>/jre/bin/javaw.exe`, `<subpasta>/bin/javaw.exe`, `<subpasta>/javaw.exe`).
6. **Variável de ambiente**: `<LAUNCHER_ENVNAME>_JAVA_PATHS` (separado por `;`).

**Validação (`JavaChecker` + `JavaCheck.jar`):**
- Executa `<javaPath> [extraArgs] [-Xms<min>m] [-Xmx<max>m] -jar <JavaCheck.jar>` com ambiente limpo (`CleanEnviroment()` remove `JAVA_ARGS`, `CLASSPATH`, `CONFIGPATH`, `JAVA_HOME`, `JRE_HOME`, `_JAVA_OPTIONS`, `JAVA_OPTIONS`, `JAVA_TOOL_OPTIONS` e `LAUNCHER_*`) e timeout rígido de **15 segundos**.
- `JavaCheck.java` imprime `os.arch`, `java.version` e `java.vendor` (`chave=valor` por linha).
- Arquitetura 64-bit: `os.arch` em `{"x86_64", "amd64", "aarch64", "arm64", "riscv64", "ppc64le", "ppc64"}` -> `mojangPlatform = "64"` ou `"32"`.
- Parsing de `JavaVersion`: versões `1.x` extraem `major` do segundo componente (`1.8.0_402` -> `8`); versões `9+` extraem do primeiro (`21.0.2` -> `21`). `isModular()` = `major >= 9`; `defaultsToUtf8()` = `major >= 18` (JEP 400).
- **Cache de assinatura (`CheckJava`)**: calcula `SHA1(lastModifiedMs + resolvedJavaPath)` e compara com `JavaSignature` salvo; só reexecuta o `JavaChecker` se mudou.

### 3.2 Matching de `compatibleJavaMajors` e Download Automático

Ordem de resolução em `AutoInstallJava`:
1. Se `AutomaticJavaSwitch == false`, ou `OverrideJavaLocation == true` com `JavaPath` válido no disco: mantém o Java configurado.
2. **Pinned paths**: checa `PinnedJavaPaths[major]` para cada `major` em `compatibleJavaMajors`.
3. **Sem download automático (`AutomaticJavaDownload == false`)**: escolhe o primeiro Java detectado localmente cujo `major` esteja em `compatibleJavaMajors`.
4. **Com download automático (`AutomaticJavaDownload == true`)**:
   - Mapeia plataforma Windows para `windows-x64`, `windows-x86` ou `windows-arm64`.
   - Verifica se `<javaDir>/<compatibleJavaName>/bin/javaw.exe` já existe.
   - Caso contrário, consulta o Meta `net.minecraft.java` (download manual também suporta `net.adoptium.java` e `com.azul.java`), buscando runtime compatível com `runtimeOS` e `compatibleJavaName`.
   - **Dois formatos de download**:
     - `downloadType == "manifest"` (Mojang): baixa JSON do manifesto, cria diretórios e baixa cada arquivo (`downloads.raw.url`) validando SHA-1 individual.
     - `downloadType == "archive"` (Adoptium/Azul): baixa `.zip`, valida SHA-1/SHA-256 e extrai removendo o diretório raiz interno para `<javaDir>/<runtimeName>`.
   - Em falha/aborto, apaga a pasta parcial.
5. **Validação final (`VerifyJavaInstall`)**: avisa se Java 32-bit com `MaxMemAlloc > 2048`; se `javaVersion.major()` não estiver em `compatibleJavaMajors` e `IgnoreJavaCompatibility == false`, **aborta o launch**.

### 3.3 Pipeline Completo de Launch em Ordem Exata

Antes de montar o `LaunchTask`, o `LaunchController` valida `JvmArgs` (aborta se contiver `-Xms`, `-Xmx`, `-XX:PermSize=`, `-XX-MaxHeapSize`, `-XX:InitialHeapSize` ou `-version:*` manuais), resolve conta/modo (`Normal`, `Offline`, `Demo`) e recarrega as configurações da instância.

**Ordem exata dos steps executados no `LaunchTask`:**
1. **`TextPrint` / `PrintServers`**: registra versão do launcher, modo de execução e (se online) resolve DNS de `login.microsoftonline.com`, `session.minecraft.net`, `textures.minecraft.net` e `api.mojang.com` (apenas informativo, nunca aborta).
2. **`CreateGameFolders`**: cria `<gameRoot>` e `<gameRoot>/server-resource-packs` (workaround MCL-3732). Aborta se falhar.
3. **`LookupServerAddress`** (se há servidor alvo na porta `25565`): consulta DNS SRV `_minecraft._tcp.<host>` para atualizar host/porta. Nunca aborta.
4. **`LaunchCommand` (Pre-Load)** (opcional): executa comando externo em `<gameRoot>`. Aborta se `exitCode != 0`.
5. **`MinecraftLoadAndCheck`**: carrega/resolve `PackProfile` e constrói o `LaunchProfile` consolidado. Aborta se falhar.
6. **`AutoInstallJava`**: seleciona ou baixa runtime Java compatível.
7. **`CheckJava`**: valida executável (com cache de assinatura SHA-1) e atualiza `RuntimeContext` (arquitetura 32/64). Aborta se inválido.
8. **`VerifyJavaInstall`**: verifica compatibilidade com `compatibleJavaMajors`. Aborta se incompatível (salvo `IgnoreJavaCompatibility`).
9. **`LaunchCommand` (Pre-Launch)** (opcional): executa comando externo em `<gameRoot>`. Aborta se `exitCode != 0`.
10. **Preparação de arquivos**:
    - **Online**: `ClaimAccount` (adquire `UseLock` na conta) -> `FoldersTask` -> `LibrariesTask` -> `LegacyFMLLibrariesTask` (<= 1.5.2) -> `AssetUpdateTask`.
    - **Offline**: `EnsureOfflineLibraries` (verifica existência local de todos os JARs de classpath e natives; aborta listando faltantes).
11. **`ModMinecraftJar`** (se houver `jarMods`): mescla `jarMods` (em ordem reversa) sobre `mainJar` gerando `<binRoot>/minecraft.jar` e removendo `META-INF/` do `mainJar` original.
12. **`ScanModFolders`**: atualiza listagem de mods para o resumo de log.
13. **`EnsureAvailableMemory`**: se `max(MinMemAlloc, MaxMemAlloc) * 0.7 > RAM_disponivel` e `LowMemWarning == true`, solicita confirmação.
14. **`PrintInstanceInfo`**: loga hardware (OS/CPU/RAM/GPU), componentes, mods, bibliotecas, argumentos do jogo (sem tokens) e ambiente.
15. **`ExtractNatives`**: extrai JARs de natives para `<instanceRoot>/natives/`. Aborta se falhar.
16. **`ReconstructAssets`**: copia assets para `assets/virtual/<id>/` ou `<gameRoot>/resources/` quando `virtual` ou `map_to_resources` for verdadeiro.
17. **`LauncherPartLaunch`**: inicia `javaw.exe`, envia protocolo `stdin` (no Prism) e aguarda o fim do processo. Falha se `FailedToStart`, `Crashed`, `Aborted` ou `exitCode != 0`.
18. **`LaunchCommand` (Post-Exit)** (opcional, apenas se `exitCode == 0`): executa comando pós-saída.
19. **`QuitAfterGameStop`** (opcional): encerra o launcher.

**Garantia de limpeza (`finalizeSteps`)**: ao encerrar (sucesso ou falha em qualquer passo `N`), executa `finalize()` em ordem reversa de `N` até `0`, garantindo exclusão de `<instanceRoot>/natives/`, `<binRoot>/minecraft.jar` e liberação do `UseLock` da conta.

### 3.4 Montagem da JVM, Classpath, Ambiente e `NewLaunch.jar`

**Ordem dos argumentos passados para `javaw.exe`:**
1. `-Duser.language=en`
2. Argumentos customizados do usuário (`JvmArgs`).
3. Se houver `jarMods`: `-Dfml.ignoreInvalidMinecraftCertificates=true` e `-Dfml.ignorePatchDiscrepancies=true`.
4. `addnJvmArguments` do `LaunchProfile` (`+jvmArgs` dos componentes com tokens `${...}` expandidos).
5. Agents: `-javaagent:<jar>[=<arg>]`.
6. Overrides de libs nativas (se ativos): `-Dorg.lwjgl.openal.libname=...`, `-Dorg.lwjgl.glfw.libname=...`, `-Dorg.lwjgl.sdl.libname=...`.
7. Workaround Windows Intel (MCL-767): `-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump`.
8. Memória: `-Xms<menor>m -Xmx<maior>m` (inverte automaticamente se `MinMemAlloc > MaxMemAlloc`).
9. Se Java 9+ e `OnlineFixes` em versão `legacyServices`: `--add-opens java.base/java.net=ALL-UNNAMED`.
10. `-Djava.library.path=<natPath>` (no Windows, convertido para caminho curto 8.3 via `GetShortPathNameW` se houver caracteres fora da codepage ANSI).
11. `-cp <classPath>`: `NewLaunch.jar` primeiro (no Prism), seguido das bibliotecas deduplicadas do `LaunchProfile`, e `mainJar` (ou `bin/minecraft.jar`) sempre por último, unidos por `;` no Windows.
12. Classe principal: `org.prismlauncher.EntryPoint` (no Prism).

**Variáveis de ambiente injetadas (sobre `CleanEnviroment()`):**
`INST_NAME`, `INST_ID`, `INST_DIR`, `INST_MC_DIR`, `INST_JAVA`, `INST_JAVA_ARGS`, `NO_COLOR=1`, mais o mapa JSON customizado `Env` da instância.

**Protocolo `stdin` do `NewLaunch.jar` (`EntryPoint.java`):**
O Prism escreve diretivas `chave valor` em UTF-8 no `stdin` (`mainClass`, `param` para cada argumento de jogo, `windowTitle`, `windowParams`, `launcherBrand`, `launcherVersion`, `instanceName`, `serverAddress`, `serverPort`, `worldName`, `traits`, `launcher standard|legacy`) e envia `launch\n` para disparar `StandardLauncher`, que:
- Seta `minecraft.launcher.brand` e `minecraft.launcher.version`.
- Adiciona `--width <w> --height <h>`.
- Adiciona QuickPlay: se `serverAddress` presente e trait `feature:is_quick_play_multiplayer`, injeta `--quickPlayMultiplayer <host>:<port>` (caso contrário `--server <host> --port <port>`); se `worldName` presente e trait `feature:is_quick_play_singleplayer`, injeta `--quickPlaySingleplayer <world>`.
- Invoca `mainClass.main(String[])` via `MethodHandle`.

**Log4j2 e Log4Shell:**
O código C++ do Prism não hardcoded `-Dlog4j2.formatMsgNoLookups=true` nem `-Dlog4j.configurationFile`; ele depende do `meta.prismlauncher.org` substituir versões vulneráveis do Log4j (2.0-beta9 a 2.14.1) por 2.17.x e configurar o logging XML. Se o Onyx consumir o Prism Meta, herda essa proteção; se consumir o Piston Meta da Mojang diretamente, o Onyx deve aplicar o bloco `logging.client` (`-Dlog4j.configurationFile=...`) e injetar `-Dlog4j2.formatMsgNoLookups=true` para versões 1.7 a 1.18.0.

### 3.5 Captura de Logs, Parsing Log4j XML, Anonimização e Crash

- **Encoding de stdout/stderr**: UTF-8 quando `javaVersion.major >= 18`; codepage local do sistema (ANSI/OEM) no Windows para Java <= 17 (a menos que `-Dfile.encoding=UTF-8` seja passado).
- **Parsing (`LogParser`)**:
  - Detecta blocos `<log4j:Event ...>...</log4j:Event>` (acumulando linhas parciais) via XML parser sem namespace, extraindo `logger`, `timestamp`, `level`, `thread` e `<log4j:Message>`, formatando como `[HH:mm:ss] [<thread>/<level>] [<logger>]: <message>`.
  - Para texto plano, aplica heurísticas: regex `^\[[^\]]+\] \[[^/]+/(?<level>[^\]]+)\]`, tags Forge legadas (`[SEVERE]`, `[WARNING]`), exceções Java (`Exception: `, `Throwable: `, `Caused by: `, `Exception in thread`), e linhas indentadas (`\t` ou espaço) herdando o nível da linha anterior.
- **Buffer circular (`LogModel`)**: limita linhas em memória (`ConsoleMaxLines`) e opcionalmente para de gravar no overflow (`ConsoleOverflowStop`) para evitar consumo excessivo de RAM por spam de mods.
- **Censura em tempo real**: antes de gravar no log, substitui valores exatos de `session->session` (`<SESSION ID>`), `session->access_token` (`<ACCESS TOKEN>`) e `session->uuid` (`<PROFILE ID>`).
- **Anonimização para compartilhamento (`AnonymizeLog`)**: aplica regexes case-insensitive substituindo `C:\Users\<user>\`, `C:/Users/<user>/`, `(Session ID is ...)`, `new refresh token: "..."` e `"device_code" : "..."`.
- **Detecção de Crash**: `FailedToStart`, `CrashExit`, `Aborted` ou `NormalExit` com `exitCode != 0` marcam a instância como `crashed = true` e abrem o console de log se `ShowConsoleOnError == true`. Relatórios ficam em `<gameRoot>/crash-reports/`, `<gameRoot>/logs/` e `<gameRoot>/hs_err_pid*.log`.

### 3.6 Casos de Borda e Recomendações para o Onyx
- **Caminhos Unicode e limite de 32 KB no Windows**: `CreateProcessW` limita a linha de comando a 32.767 caracteres (modpacks com 300+ JARs no `-cp` podem estourar) e Java 8 pode falhar com acentos no caminho. No Onyx: usar `@argfile` para Java 9+ e fallback de caminho curto 8.3 (`GetShortPathNameW`) para Java 8.
- **Dispensar `NewLaunch.jar`**: para Minecraft 1.6+, o Onyx **não precisa** de um wrapper JAR Java. Basta passar `-Dminecraft.launcher.brand=Onyx`, `-Dminecraft.launcher.version=...`, `-cp`, `-Djava.library.path`, `mainClass`, `--width`/`--height` e argumentos de QuickPlay diretamente na invocação do `javaw.exe`. Isso elimina o build de um projeto Java auxiliar e o protocolo `stdin`.
- **Dispensar `JavaCheck.jar`**: ler o arquivo `release` na raiz do JDK/JRE (`JAVA_VERSION`, `OS_ARCH`, `IMPLEMENTOR`) como fast-path sem spawnar processo, com fallback para `javaw -XshowSettings:properties -version` (lendo stderr).
- **Buffers separados para stdout/stderr**: no Prism, `LoggedProcess` compartilha um único `m_leftover_line` entre stdout e stderr (pode misturar linhas parciais). Manter buffers independentes no Onyx.
- **Limpeza de natives por sessão/PID**: usar `<instanceRoot>/natives/<pid>/` evita falhas de remoção quando uma DLL fica bloqueada por outro processo no Windows.

---

## 4. Ecossistema de Conteúdo: Modrinth e CurseForge

### 4.1 Modrinth API v2 (`launcher/modplatform/modrinth/`)

- **Base URL**: `https://api.modrinth.com/v2` | **CDN**: `cdn.modrinth.com`.
- **Hosts permitidos em `.mrpack`**: `cdn.modrinth.com`, `github.com`, `raw.githubusercontent.com`, `gitlab.com`.
- **Headers**:
  - `User-Agent` obrigatório (formato recomendado: `OnyxLauncher/<versao> (<repo/contato>)`).
  - `Authorization` opcional (token Modrinth, apenas para o host da API).
  - `modrinth-download-meta` opcional em downloads para `cdn.modrinth.com` (`{"reason","game_version","loader","dependent_on"}`).

**Endpoints principais:**
1. **Busca**: `GET /search?offset={n}&limit=25&query={q}&index={relevance|downloads|follows|newest|updated}&facets={json}`
   - `facets` é array de arrays JSON (AND entre grupos externos, OR dentro de cada grupo):
     - `["project_type:mod|resourcepack|shader|datapack|modpack"]`
     - `["categories:fabric","categories:quilt"]`
     - `["versions:1.21.1"]` (espaços viram `-`, `" Pre-Release "` vira `"-pre"`)
     - `["environment:client_only", ...]` para filtro client/server/universal
     - `["open_source:true"]`, `["disclosure_types!=ai_content"]`
2. **Projeto**: `GET /project/{id}` (único) e `GET /projects?ids=["id1","id2"]` (lote).
3. **Versões**: `GET /project/{id}/version?game_versions=["1.21.1"]&loaders=["fabric"]&include_changelog=false` e `GET /version/{version_id}`.
   - Seleção de arquivo em `files[]`: prioriza match com `preferredFileName` -> `primary == true` -> último item. Hash preferido: `sha512` (fallback `sha1`).
4. **Lookup e Update por hash**:
   - Atual: `GET /version_file/{hash}?algorithm={sha512|sha1}` e em lote `POST /version_files` (`{"hashes":[...],"algorithm":"sha512"}`).
   - Update: `POST /version_file/{hash}/update?algorithm={algo}` e em lote `POST /version_files/update` (`{"hashes":[...],"algorithm":"sha512","loaders":[...],"game_versions":[...],"version_types":["release","beta"]}`).
5. **Categorias**: `GET /tag/category` (filtrado client-side por `project_type`).

**Resolução recursiva de dependências (`GetModDependenciesTask`):**
- Resolve apenas `dependency_type == "required"`, com limite de profundidade **20** para impedir ciclos.
- Se `version_id` existe, busca `GET /version/{version_id}`; senão, pega a versão mais recente (`date_published` desc) compatível com loader e versão MC.
- Deduplica por `projectId`/`fileId` e por comparação frouxa de nome de arquivo (ignorando `-`, `+`, `.`, `_` e case).
- **Override automático Quilt/Fabric**: em instâncias Quilt, substitui Fabric API (`P7dR8mSH`) por QSL/QFAPI (`qvIfYCYJ`) e Fabric Language Kotlin (`Ha28R6CL`) por QKL (`lwVhp9o5`), com fallback para Fabric se não existir versão Quilt para o MC alvo.

### 4.2 CurseForge API v1 (`launcher/modplatform/flame/`)

- **Base URL**: `https://api.curseforge.com/v1` | **CDN**: `edge.forgecdn.net` | **`gameId` Minecraft**: `432`.
- **Header obrigatório**: `x-api-key: <chave>` (enviado para API e CDN).
- **IDs de domínio**:
  - `classId`: Mod=`6`, ResourcePack=`12`, World=`17`, Modpack=`4471`, ShaderPack=`6552`, DataPack=`6945`.
  - `modLoaderType`: Forge=`1`, Fabric=`4`, Quilt=`5`, NeoForge=`6` (legados: Cauldron=`2`, LiteLoader=`3`).
  - `releaseType`: Release=`1`, Beta=`2`, Alpha=`3`.
  - `hashAlgo`: `1`=`sha1`, `2`=`md5`.
  - `relationType`: `1`=Embedded, `2`=Optional, `3`=Required, `4`=Tool, `5`=Incompatible, `6`=Include.

**Endpoints principais:**
1. **Busca**: `GET /v1/mods/search?gameId=432&classId={c}&index={offset}&pageSize=25&searchFilter={q}&sortField={1..8}&sortOrder=desc&modLoaderTypes=[1,4]&categoryIds=[...]&gameVersion={v}`.
2. **Projetos**: `GET /v1/mods/{id}`, lote `POST /v1/mods` (`{"modIds":[...]}`), descrição HTML `GET /v1/mods/{id}/description`.
3. **Arquivos**: `GET /v1/mods/{id}/files?pageSize=10000&gameVersion={v}&modLoaderType={t}`, único `GET /v1/mods/{id}/files/{fileId}`, lote `POST /v1/mods/files` (`{"fileIds":[...]}`), changelog `GET /v1/mods/{id}/files/{fileId}/changelog`.
4. **Fingerprints**: `POST /v1/fingerprints/432` (no Prism usa `/v1/fingerprints`, mas `/432` restringe ao Minecraft) com `{"fingerprints":[123456789]}`.
5. **Categorias**: `GET /v1/categories?gameId=432&classId={c}`.

**Algoritmo Murmur2 para Fingerprints (`libraries/murmur2/`):**
- MurmurHash2 32-bit little-endian, constantes `m = 0x5bd1e995`, `r = 24`, **seed = `1`**.
- Ignora os 4 bytes de whitespace: `0x09` (`\t`), `0x0A` (`\n`), `0x0D` (`\r`), `0x20` (` `).
- Passada 1 conta `size` (bytes não-whitespace); Passada 2 inicializa `h = 1 ^ size`, processa blocos de 4 bytes (`k *= m; k ^= k >> 24; k *= m; h *= m; h ^= k`), aplica cauda de 1..3 bytes e avalanche final (`h ^= h >> 13; h *= m; h ^= h >> 15`), retornando `uint32` decimal.

**Mods bloqueados para download automático (`downloadUrl == null`):**
1. **Fallback opcional no Modrinth**: se o arquivo bloqueado tiver hash `sha1`, consulta `POST /v2/version_files` no Modrinth em lote; se houver match exato de SHA-1, baixa direto do CDN do Modrinth.
2. **Fluxo manual**: para os restantes, gera URL `"{websiteUrl}/download/{fileId}"`, exibe lista ao usuário com hash esperado (`sha1`/`md5`), monitora a pasta `Downloads` do usuário para detectar e mover automaticamente o arquivo baixado (validando por hash/nome).

### 4.3 Formatos de Modpack (Importação, Update e Exportação)

#### A. Modrinth `.mrpack` (ZIP)
- **Índice**: `modrinth.index.json` (`formatVersion: 1`, `game: "minecraft"`, `versionId`, `name`, `summary`, `dependencies: { "minecraft", "fabric-loader"|"quilt-loader"|"forge"|"neoforge" }`, `files[]`).
- Cada item em `files[]`: `path` (relativo ao `gameRoot`, validar anti-path-traversal), `hashes: { sha512, sha1 }`, `env: { client, server }` (`required|optional|unsupported`; se `client == "unsupported"`, ignora; se `optional`, pergunta ou baixa como `.disabled`), `downloads[]` (lista com fallback), `fileSize`.
- **Overrides**: `overrides/` copiado para `gameRoot`, depois `client-overrides/` aplicado por cima.
- **Update incremental**: o Prism guarda `modrinth.index.json` e listas `overrides.txt`/`client-overrides.txt` em `<instanceRoot>/mrpack/`. Ao atualizar, faz diff por hash (mantém inalterados, remove obsoletos e substitui overrides).
- **Exportação**: resolve arquivos em `mods/`, `resourcepacks/`, `shaderpacks/` via sidecar ou `POST /v2/version_files` (SHA-512); itens resolvidos vão para `modrinth.index.json` e o restante para `overrides/`.

#### B. CurseForge `.zip`
- **Manifesto**: `manifest.json` (`manifestType: "minecraftModpack"`, `manifestVersion: 1`, `name`, `version`, `author`, `overrides`, `minecraft: { version, recommendedRam, modLoaders: [{ id, primary }] }`, `files: [{ projectID, fileID, required }]`).
- Prefixos de `modLoaders[].id`: `forge-`, `neoforge-` (caso especial `neoforge-1.20.1-<ver>` exige remover `1.20.1-` na importação e reinserir na exportação), `fabric-`, `quilt-`. `recommendedRam` é limitado a 90% da RAM física.
- **Importação**: salva `manifest.json` e `overrides.txt` em `<instanceRoot>/flame/` para updates futuros; resolve `fileIDs` em lote via `POST /v1/mods/files`, tenta fallback Modrinth para bloqueados, baixa arquivos, identifica o tipo real de cada arquivo não-Mod (`mods`, `resourcepacks`, `shaderpacks`, `datapacks`, `saves`) e aplica `overrides/`.
- **Exportação**: resolve arquivos via sidecar ou `POST /v1/fingerprints` (Murmur2, exigindo `isAvailable == true`), gera `manifest.json`, `modlist.html` e `overrides/`.

### 4.4 Gerenciamento Local de Recursos e Sidecar Packwiz

**Parsers de metadados internos (`.jar` / `.zip`):**
- **NeoForge / Forge**: `META-INF/neoforge.mods.toml` e `META-INF/mods.toml` (primeiro `[[mods]]`: `modId`, `version`, `displayName`, `description`, `authors`, `logoFile`; dependências em `[[dependencies.<modId>]]` com `type == "required"` ou `mandatory == true`). Se `version == "${file.jarVersion}"`, lê `Implementation-Version` em `META-INF/MANIFEST.MF`.
- **Fabric**: `fabric.mod.json` (`id`, `version`, `name`, `description`, `authors`, `contact`, `license`, `icon`, `depends`).
- **Quilt**: `quilt.mod.json` (`quilt_loader.id`, `version`, `metadata`, `depends`).
- **Forge legado**: `mcmod.info`.
- **Resource Packs / Data Packs**: `pack.mcmeta` (`pack.pack_format` ou `min_format`/`max_format`, `description`) e `pack.png`.
- **Shader Packs**: presença da pasta `shaders/` na raiz ou 1 nível abaixo.

**Habilitar/Desabilitar**: adiciona ou remove o sufixo `.disabled` no nome do arquivo (gerando nome único em caso de colisão).

**Sidecar Packwiz v1 (`<pasta>/.index/<slug>.pw.toml`):**
```toml
name = "Sodium"
filename = "sodium-fabric-0.6.0.jar"
side = "client"
x-prismlauncher-loaders = ["fabric"]
x-prismlauncher-mc-versions = ["1.21.1"]
x-prismlauncher-release-type = "Release"
x-prismlauncher-version-number = "mc1.21.1-0.6.0"
x-prismlauncher-lock-update = false

[download]
mode = "url" # ou "metadata:curseforge"
url = "https://cdn.modrinth.com/..."
hash-format = "sha512"
hash = "..."

[update.modrinth] # ou [update.curseforge]
mod-id = "AANobbMI"
version = "verId"
```
- **`EnsureMetadataTask`**: calcula hashes em paralelo (SHA-512 / Murmur2), consulta versões e projetos em lote e grava os `.pw.toml` usando o `filename` real em disco.
- **`CheckUpdateTask`**: Modrinth usa `POST /v2/version_files/update` por loader; CurseForge busca `/v1/mods/{id}/files` e escolhe o `fileDate` mais recente compatível com loader e `releaseType`. Na instalação do update, grava metadados, baixa e valida o novo arquivo, e só então remove o antigo.

### 4.5 Regras por Tipo de Recurso
- **Ordem heurística de identificação**: Mod (testado primeiro porque mods costumam conter `pack.mcmeta`) -> Resource Pack -> Texture Pack (pré-1.6) -> Data Pack -> World Save (`level.dat`) -> Shader Pack (`shaders/`).
- **Pastas destino (em `gameRoot`)**: `mods/`, `resourcepacks/`, `shaderpacks/`, `saves/<mundo>/datapacks/` (mais pasta global opcional `datapacks/`).
- **Exceção crítica em `shaderpacks/`**: no Prism, os `.pw.toml` de shaders ficam direto em `shaderpacks/` (e não em `shaderpacks/.index/`) porque Iris/OptiFine listam subpastas dentro de `shaderpacks/` como shader packs na UI do jogo. Ao atualizar um shader pack cujo nome mudou, o Prism também renomeia `<oldFilename>.txt` para `<newFilename>.txt` (preservando configurações do shader).

### 4.6 Casos de Borda e Recomendações para o Onyx
- **Armadilhas**: HTTP 429 (tratar `Retry-After` e backoff com jitter); URLs do Modrinth com espaços (usar parse tolerante); versões MC da CurseForge com trailing dot (`1.20.1.`); validação estrita contra path traversal em `.mrpack` e `overrides/`; preservação de `<shader>.txt` ao atualizar shaders.
- **Simplificações para o Onyx**:
  1. **Substituir arquivos `.pw.toml` soltos por índice centralizado fora de `gameRoot`** (ex: `<instance>/content-index.json` ou tabela SQLite): elimina poluição dentro de `mods/`, `resourcepacks/` e o problema da subpasta `.index/` em `shaderpacks/`.
  2. Focar nos 4 loaders modernos (`fabric`, `neoforge`, `forge`, `quilt`) + `datapack`, omitindo loaders/formatos pré-1.6 (`texturepacks`, `litemod`, `nilmod`, `cauldron`).
  3. Melhorar busca de shaders no Modrinth oferecendo filtro opcional de `categories:iris` / `categories:optifine` nos `facets`.
  4. Sempre usar `POST /v1/fingerprints/432` na CurseForge para evitar colisões entre jogos.

---

## 5. Gerenciamento de Instâncias, Mundos, Servidores e Ícones

### 5.1 Estrutura Global e Por Instância

**Resolução do diretório de dados global (`m_dataPath`):**
1. Flag CLI `-d` / `--dir`
2. Variável de ambiente `PRISMLAUNCHER_DATA_DIR`
3. Modo portátil no Windows: `<rootPath>/UserData` (se existir) ou `<rootPath>` (se `portable.txt` existir)
4. Padrão persistente no Windows: `%APPDATA%\PrismLauncher`

**Layout global (`m_dataPath`):**
- `prismlauncher.cfg`: configurações globais (INI `ConfigVersion=1.3`).
- `playtime.cfg`: tempo de jogo global isolado (`TotalPlayTime`), separado para facilitar sincronização.
- `accounts.json`: contas autenticadas.
- `instgroups.json`: grupos visuais de instâncias.
- `metacache`: índice JSON do cache HTTP (mapeia `meta/`, `libraries/`, `assets/indexes/`, `assets/objects/`, `cache/`).
- `instances/`: instâncias (suporta múltiplos diretórios via `AdditionalInstanceDirs`) e `.tmp/` oculta para staging.
- `icons/`, `java/`, `skins/`, `mods/` (central), `instance-template/` (copiado para `minecraft/` de toda nova instância), `logs/` (rotação `0..4`).

**Layout por instância (`<InstanceDir>/<instanceId>/`):**
- `instance.cfg`: configurações locais da instância (sua presença é o critério de descoberta).
- `mmc-pack.json`: manifesto de componentes (`net.minecraft`, loaders, LWJGL, etc.).
- `patches/<uid>.json`: customizações locais de componentes.
- `natives/`, `libraries/`, `jarmods/`, `.packignore`.
- `minecraft/` (ou `.minecraft/` se apenas `.minecraft` existir): `mods/`, `config/`, `saves/`, `resourcepacks/`, `shaderpacks/`, `datapacks/`, `screenshots/`, `servers.dat`, `options.txt`, `allowed_symlinks.txt`.

### 5.2 Sistema de Configuração e Herança (`launcher/settings/`)

- **`OverrideSetting(original, gate)`**: controlado por booleano local `gate` (ex: `OverrideMemory`). Quando `gate == true`, lê do `instance.cfg` (fallback para valor global se ausente); quando `false`, retorna diretamente o valor global de `prismlauncher.cfg`.
- **`PassthroughSetting(original, gate)`**: propaga `set()`/`reset()` também para o global (usado em metadados detectados de Java e limites de console).
- **Principais grupos de chaves em `instance.cfg`**:
  - Identidade: `name`, `iconKey`, `notes`, `InstanceType` (`"OneSix"`), `uuid` (UUIDv4 32 hex), `linkedInstances` (JSON array), `shortcuts` (JSON array).
  - Tempo jogado: `lastLaunchTime` (epoch ms), `totalTimePlayed` (s), `lastTimePlayed` (s), `CountGameTime`; gate `OverrideGameTime` -> `ShowGameTime`, `RecordGameTime`.
  - Hooks e Wrapper: gate `OverrideCommands` -> `PreLoadCommand`, `PreLaunchCommand`, `WrapperCommand`, `PostExitCommand`.
  - Console: gate `OverrideConsole` -> `ShowConsole`, `AutoCloseConsole`, `ShowConsoleOnError`, `LogPrePostOutput`.
  - Managed Packs: `ManagedPack`, `ManagedPackType`, `ManagedPackID`, `ManagedPackName`, `ManagedPackVersionID`, `ManagedPackVersionName`, `ManagedPackURL`.
  - Java: gate `OverrideJavaLocation` -> `JavaPath`, `IgnoreJavaCompatibility` + metadados Java; gate `OverrideJavaArgs` -> `JvmArgs`; locais `AutomaticJava`, `UseLatestMinecraftVersion`.
  - Memória: gate `OverrideMemory` -> `MinMemAlloc` (512 MB), `MaxMemAlloc`, `LowMemWarning`.
  - Janela: gate `OverrideWindow` -> `LaunchMaximized`, `MinecraftWinWidth` (854), `MinecraftWinHeight` (480).
  - Ambiente e Misc: gate `OverrideEnv` -> `Env` (JSON object); gate `OverrideMiscellaneous` -> `CloseAfterLaunch`, `QuitAfterGameStop`; gate `OverrideLegacySettings` -> `OnlineFixes`.
  - Exclusivas da instância: `JoinServerOnLaunch`, `JoinServerOnLaunchAddress`, `JoinWorldOnLaunch`, `UseAccountForInstance`, `InstanceAccountId`, `GlobalDataPacksEnabled`, `GlobalDataPacksPath`, `ExportName`/`ExportVersion`/`ExportSummary`/`ExportAuthor`/`ExportOptionalFiles`/`ExportRecommendedRAM`.

### 5.3 Grupos de Instâncias (`instgroups.json`)

```json
{
  "formatVersion": "1",
  "groups": {
    "NomeDoGrupo": {
      "hidden": false,
      "icon": "iconKeyOpcional",
      "instances": ["instanceId1", "instanceId2"]
    }
  },
  "ungrouped": { "hidden": true }
}
```
- Cada instância pertence a no máximo 1 grupo; grupos sem membros (`refs < 1`) são removidos automaticamente. `saveGroupList()` não grava antes da descoberta inicial de instâncias terminar (`m_instancesProbed == true`).

### 5.4 Ciclo de Vida, Clonagem, Import/Export e Backups

- **Staging e Commit Atômico (`InstanceStaging`)**: criação, cópia e importação operam em `<InstanceDir>/.tmp/<6-hex>` (oculto e `NOT_CONTENT_INDEXED` no Windows). O commit move para o destino com backoff exponencial (1 a 16 tentativas x 500ms) para contornar locks temporários de antivírus no NTFS. Em erro/aborto, deleta o staging.
- **Cópia / Clonagem (`InstanceCopyTask`)**: suporta cópia completa, clone CoW/reflink e symlink/hardlink (raiz ou recursivo, com opção `dontLinkSaves`). No Windows, quando symlinks falham sem privilégio, invoca `<bin>_filelink.exe` elevado via UAC (`ShellExecuteEx` `"runas"`) comunicando por Named Pipe. Em symlinks, grava `allowed_symlinks.txt` no `gameRoot` (exigido pelo MC 1.20+) e atualiza `linkedInstances`. Filtros de exclusão cobrem `saves`, `options.txt`, `resourcepacks|texturepacks`, `shaderpacks`, `servers.dat`, `mods|config` e `screenshots`.
- **Importação Prism/MultiMC `.zip` (`InstanceImportTask`)**: detecta tipo inspecionando entradas (`modrinth.index.json` -> Modrinth, `manifest.json` -> CurseForge, `instance.cfg` -> MultiMC/Prism, suportando subpasta raiz). Ao importar MultiMC/Prism, zera playtime, regenera `uuid` e importa ícone local se presente.
- **Exportação `.zip` (`ExportToZipTask`)**: aplica lista de exclusão `.packignore` e empacota a instância seguindo symlinks.
- **Lixeira e Backups**:
  - **Backup nativo**: **não existe** sistema nativo de backup de instâncias ou mundos no Prism (o único backup no código é `backupAppDir()` do updater).
  - **Lixeira + Undo**: `trashInstance()` envia para a lixeira do SO e mantém histórico de undo apenas em memória na sessão atual.

### 5.5 Ícones, Mundos, Servidores e Screenshots

- **Ícones (`launcher/icons/`)**: suporta `svg`, `png`, `ico`, `gif`, `jpg`, `jpeg`, `webp`. Camadas de precedência `FileBased > Transient > Builtin`. Fallback de `"default"` para `"grass"`.
- **Mundos (`World`, `WorldList`, `WorldTasks`)**:
  - Descoberta em `<gameRoot>/saves/` exigindo `level.dat`.
  - Leitura NBT de `level.dat` (comprimido em **GZip**): compound raiz `""` -> `"Data"` -> `LevelName` (String), `LastPlayed` (Long epoch ms), `GameType` (Int: `0=Survival`, `1=Creative`, `2=Adventure`, `3=Spectator`), seed (`Data.WorldGenSettings.seed` -> fallback `Data.RandomSeed` -> fallback `data/minecraft/world_gen_settings.dat` GZip `data.seed`).
  - Tamanho em disco: calculado recursivamente no filesystem em thread pool (não confia em `SizeOnDisk` do NBT).
  - Operações: rename (edita `Data.LevelName` no NBT, regrava atomicamente em GZip e renomeia pasta), import `.zip` (procura `level.dat`), copy, delete (via lixeira), datapacks (`<worldDir>/datapacks/`), Quick Play (`--quickPlaySingleplayer <folderName>`). Não possui exportação de mundo para `.zip`.
- **Servidores (`servers.dat`)**:
  - Arquivo NBT **não comprimido** em `<gameRoot>/servers.dat`: compound raiz `""` -> `tag_list "servers"` -> `tag_compound` com `name` (String), `ip` (String), `icon` (String Base64 PNG, opcional), `acceptTextures` (Byte opcional: ausente=`ASK`, `1`=`ALWAYS`, `0`=`NEVER`).
  - Suporta leitura, edição, reordenação, ping de status e escrita com debounce + guarda `m_loaded`.
- **Screenshots**: `<gameRoot>/screenshots/*.png`, geração de thumbnails `256x256` em thread pool (max 4 threads), exclusão via lixeira e upload opcional (Imgur no Prism).

### 5.6 Casos de Borda e Proposta de Formato Próprio para o Onyx
- **Fragilidades do Prism a evitar**: ID acoplado ao nome da pasta física; JSON embutido em strings de INI; `INIFile::saveFile` sem escrita atômica; colisão de chave de ícone em subpastas (`completeBaseName()`); ambiguidade `minecraft/` vs `.minecraft/`; reconstrução de `servers.dat` descartando tags NBT mais novas do Minecraft (ex: `preventsChatReports`).
- **Formato próprio recomendado para o Onyx**:
  1. **ID imutável (UUID/ULID)** como identificador lógico/pasta da instância, desacoplado do nome de exibição na UI.
  2. **Manifesto único e tipado (`instance.json` ou `instance.toml`) com `schemaVersion`**, usando campos opcionais (`null`/ausente = herdar do global; presente = sobrescrever) no lugar de pares `OverrideX` + valor, sempre gravado atomicamente (temp + fsync + rename com retry curto no Windows).
  3. **Padronizar sempre `minecraft/`** como `gameRoot` (tratar `.minecraft/` apenas no importador de `.zip` legado).
  4. **Mutação NBT in-place** ao editar `level.dat` e `servers.dat`, preservando tags desconhecidas de versões futuras.
  5. **Backups nativos** (instâncias e mundos) com snapshots versionados antes de updates de modpack e retenção configurável.
  6. **Exportação limpa em streaming**, sem copiar ícones temporários para dentro da instância e sanitizando `uuid`, `playtime` e caminhos locais de Java.

---

## 6. Rede, Proxy, Engine de Tarefas, Auto-Updater, Single-Instance e Discord RPC

### 6.1 Camada de Rede (`launcher/net/`)

- **`Net::Request` + `Sink` + `Validator`**: requisições HTTP assíncronas com streaming direto para `Sink` (`ByteArraySink`, `FileSink`, `MetaCacheSink`, `RPC::Sink<T>`).
- **Concorrência e timeouts**: padrão **6 downloads concorrentes** (`NumberOfConcurrentDownloads = 6`), timeout por transferência de **15 segundos** (`RequestTimeout = 15`), limite rígido de **10 redirects** com resolução tolerante de URLs relativas (`//` e `/`).
- **Auto-Retry em dois níveis**:
  1. **HTTP 429 (nível `Request`)**: respeita header `Retry-After` (segundos ou HTTP-Date GMT); sem header, backoff exponencial `10 * 2^retryCount` s (`10s`, `20s`, `40s`, `80s`). Aborta se `delay > 60s` ou `retryCount > 4`.
  2. **Retry de lote (nível `NetJob`)**: `NetworkRetryLimit = 2` (até 3 passagens), re-enfileirando falhas exceto HTTP 404. Se ainda falhar e parecer online, permite retry manual.
- **Validação de Checksum em Streaming (`ChecksumValidator`)**: alimenta o hash (`MD5`, `SHA1`, `SHA256`) chunk a chunk durante `readyRead`; valida no `finalize()` **antes** do `commit()` do arquivo temporário. Se divergir, aborta e descarta o temporário sem tocar no destino.

### 6.2 Cache HTTP (`HttpMetaCache`)

- Índice JSON em `<dataDir>/metacache` (`version: "1"`), salvo em lote com timer de debounce de **30 segundos** (e flush no shutdown).
- Cada entrada guarda `base`, `path`, `md5sum`, `etag`, `last_changed_timestamp` (mtime ms), `remote_changed_timestamp` (`Last-Modified`), `eternal`, `current_age`, `max_age`, `last_refresh`.
- **Revalidação**: entradas válidas retornam `CacheHit` sem rede; entradas `stale` com arquivo local existente enviam `If-None-Match` e `If-Modified-Since`. Em `304 Not Modified`, preserva o arquivo local e renova TTL (`Cache-Control: max-age` -> `Expires` -> fallback **7 dias / 604800s**).
- **Fallback offline**: com `Option::AcceptLocalFiles`, em erro de rede ou servidor (`5xx`/`403`), se existir arquivo local não vazio, reutiliza os dados locais.

### 6.3 Configuração de Proxy

- Chaves globais: `ProxyType` (`"None"`, `"Default"`, `"SOCKS5"`, `"HTTP"`), `ProxyAddr` (`"127.0.0.1"`), `ProxyPort` (`8080`), `ProxyUser`, `ProxyPass`.
- Aplicado globalmente no client HTTP do launcher e do updater.
- **Não repassado à JVM/Minecraft**: o Prism não injeta `-Dhttp.proxyHost` nem `-DsocksProxyHost` no processo do jogo.

### 6.4 Engine de Tarefas (`launcher/tasks/`)

- **`Task`**: estados `Inactive`, `Running`, `Succeeded`, `Failed`, `AbortedByUser`, com `QUuid` e eventos de progresso (`current`, `total`, `status`, `details`, `stepProgress`).
- **`ConcurrentTask(max_concurrent = 6)`**: fila FIFO com política **continuar até drenar a fila** (agrega erros ao final). `abort()` limpa fila e cancela subtarefas ativas.
- **`SequentialTask`**: `max_concurrent = 1` com política **fail-fast** (interrompe imediatamente na primeira falha).
- **`MultipleOptionsTask`**: `max_concurrent = 1` com política **fallback** (sucesso na primeira subtarefa que vencer).

### 6.5 Auto-Updater no Windows (`launcher/updater/`)

- Separado em executável auxiliar (`<app>_updater.exe`).
- **Fonte**: GitHub Releases API (`GET https://api.github.com/repos/<owner>/<repo>/releases?per_page=30&page=N`, headers `Accept: application/vnd.github+json` e `X-GitHub-Api-Version: 2022-11-28`).
- **Configuração (`prismlauncher_update.cfg`)**: `allow_beta`, `auto_check`, `update_interval` (padrão `86400`s), `last_check` (ISO 8601) e `[skip]` por tag.
- **Checagem**: chama updater com `--check-only` e `__COMPAT_LAYER=RUNASINVOKER` (evita UAC indevido). Exit codes: `0` (atualizado), `1` (erro), `100` (update disponível).
- **Aplicação no Windows**:
  - **Instalador padrão**: grava changelog e executa o `.exe` baixado via `startDetached` com `RUNASINVOKER`, fechando o launcher.
  - **Portátil (`.zip`)**: handoff em 2 estágios para contornar lock de binário em execução no Windows: cria `.prism_launcher_update.lock` -> faz backup do app atual -> extrai o novo `.zip` e cria `.marker` -> inicia o **novo** updater da pasta extraída -> novo updater aguarda 2s, sobrescreve arquivos do `manifest.txt` no destino, limpa o lock e relança o launcher.

### 6.6 Escrita Atômica, Locks e Single-Instance / IPC

- **Escrita atômica (`PSaveFile`)**: grava em arquivo temporário no mesmo diretório e faz rename atômico no commit; mantém conjunto global de caminhos temporários em andamento para que watchers no Windows não abram o arquivo temporário (evitando sharing violation).
- **Single-Instance (`LocalPeer`)**:
  - Lock no Windows via Win32 Named Mutex (`CreateMutexW`) derivado do hash de `<dataPath>-<version>`.
  - Se já houver instância rodando, envia comando via **Named Pipe** (`QLocalSocket`) com framing `uint32 big-endian length + JSON` e espera `"ack"`.
  - **Comandos IPC (`ApplicationMessage`)**:
    - `{"command": "activate"}`: foca a janela principal.
    - `{"command": "import", "args": {"url": "..."}}`: importa pacote/URL ou recebe callback OAuth.
    - `{"command": "launch", "args": {"id": "...", "server": "...", "world": "...", "profile": "...", "offline_enabled": "...", "offline_name": "..."}}`: dispara launch direto via CLI/atalho.

### 6.7 Discord RPC e Integrações Externas

- **Confirmação no código-fonte**: o Prism Launcher **não possui Discord Rich Presence (Discord RPC) nativo**. O código possui apenas um link de menu para o Discord do projeto e exibição do `discord_url` de mods do Modrinth. Em `launcher/tools/`, existem apenas profilers JVM (`JProfiler`, `JVisualVM`). Usuários do Prism que desejam Discord RPC recorrem a mods in-game ou aos hooks `PreLaunchCommand`/`PostExitCommand`.
- **Especificação recomendada para o Onyx**: implementar Discord RPC nativo **opt-in** conectando ao Named Pipe local do Discord (`\\?\pipe\discord-ipc-0..9`), controlado por configurações de privacidade (exibir/ocultar nome da instância, versão do Minecraft e servidor), vinculado à máquina de estados da instância (Launcher aberto -> Iniciando -> Jogando -> Limpar no exit), com reconexão silenciosa e garantia de nunca bloquear o launch se o Discord estiver fechado.

### 6.8 Casos de Borda e Recomendações para o Onyx
- **Armadilhas do Prism**: `HttpMetaCache` lê o arquivo inteiro em memória (`readAll()`) ao recalcular MD5 em mudança de mtime (usar streaming com buffer fixo no Onyx); `Retry-After` sem jitter; `sleep(2)` frágil no handoff do updater portátil (usar `WaitForSingleObject` no PID do processo pai no Windows); `ApplicationId` incluindo a versão do launcher permite abrir duas versões diferentes sobre o mesmo `dataPath` (derivar lock apenas do `dataPath` canônico); ausência de verificação de assinatura criptográfica nos artefatos baixados do GitHub Releases.
- **Simplificações para o Onyx**:
  1. Usar um único client HTTP async com pooling, timeout de conexão + idle, limite de 10 redirects e backoff exponencial com jitter.
  2. Substituir `metacache` JSON gigante por armazenamento estruturado leve (ex: SQLite) indexado por URL/chave, com extensão temporária reservada (`.onyx.tmp`) ignorada por todos os watchers.
  3. Unificar a engine de tarefas em primitivos async nativos (`CancellationToken` + semáforo de concorrência + canal de eventos de progresso + flag `fail_fast`).
  4. No auto-updater, usar manifesto estático assinado criptograficamente (ex: Ed25519) + cache ETag na checagem para não esgotar rate limit anônimo do GitHub.
  5. Avaliar checkbox opcional na configuração de Proxy para repassar `-Dhttp.proxyHost`/`-DsocksProxyHost` à JVM quando desejado pelo usuário.

---

## 7. Síntese para a Próxima Fase: Arquitetura e Core do Onyx Launcher

### O que adotar diretamente da arquitetura do Prism
- Cadeia oficial Microsoft Auth (MSA -> Xbox User -> XSTS com tabela completa de `XErr` -> Minecraft Launcher Login -> Entitlements -> Profile) e geração de UUID v3 offline.
- Consumo do `https://meta.prismlauncher.org/v1/` (com validação SHA-256 em cascata) para unificar Mojang, LWJGL, Fabric, Quilt, Forge e NeoForge sem manter instaladores próprios de cada loader.
- Pipeline de launch em steps ordenados com `finalize()` reverso garantido para limpeza de `natives/` e liberação de locks de conta.
- Staging atômico em `.tmp/` + commit com retry/backoff no Windows para criação, cópia e importação de instâncias.
- Fluxo completo Modrinth v2 + CurseForge v1 (incluindo Murmur2 com filtragem de whitespace, fallback de mods bloqueados da CurseForge via SHA-1 no Modrinth e update incremental de `.mrpack`/CF `.zip`).
- Censura em tempo real de tokens/UUID nos logs e anonimização de paths de usuário antes de exportar.

### O que redesenhar ou simplificar no Onyx
1. **Sem `NewLaunch.jar` e sem `JavaCheck.jar`** no núcleo moderno (MC 1.6+): invocar `javaw.exe` diretamente com `@argfile` (Java 9+) / short-path 8.3 (Java 8) e inspecionar Java via arquivo `release` + `-XshowSettings:properties -version`.
2. **Formato próprio de instância**: ID imutável (UUID/ULID), `instance.json`/`toml` tipado com herança via campos opcionais (`null` = herdar), `gameRoot` padronizado em `minecraft/`, e índice de conteúdo fora de `gameRoot` (eliminando `.pw.toml` espalhados).
3. **OAuth2 Loopback HTTP + PKCE (`S256`)** como fluxo primário + armazenamento seguro de tokens via cofre do SO (Windows DPAPI) e cache de skins em arquivos PNG separados.
4. **Backups nativos** de instâncias e mundos + **Discord RPC nativo opt-in** + **mutação NBT in-place** em `level.dat`/`servers.dat`.
5. **Single-Instance** baseado apenas no `dataPath` canônico + **Auto-updater assinado criptograficamente** com sincronização por PID no Windows.

### Decisões em aberto para a conversa de Arquitetura e Core
1. Stack definitiva do Core e da UI do Onyx (ex: Rust + Tauri, Electron + Node/Rust, .NET/Avalonia, etc.).
2. Política de contas offline: exigir ou não uma conta Microsoft com licença ativa (como o Prism faz) para habilitar contas offline.
3. Escopo mínimo de versão do Minecraft no MVP (ex: 1.12.2+ ou 1.6+, descartando Applets pré-1.6).
4. Estratégia de API key da CurseForge (chave embutida com proxy/build-time vs fornecida pelo usuário).
5. Armazenamento de metadados globais e cache (SQLite único vs arquivos JSON tipados por domínio).
