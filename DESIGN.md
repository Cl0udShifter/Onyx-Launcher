# Onyx Launcher: Design System (DESIGN.md)

Documento oficial de identidade visual, tokens, tipografia, iconografia, animacoes, componentes e regras de layout da camada Frontend/UI do Onyx Launcher (React 19, TypeScript, Tailwind CSS v4, Tauri v2).

---

## 1. Conceito e Direcao Visual

**Direcao escolhida:** Fusao da estrutura expressiva e tatil da direcao **Emerald Forge** (cards ricos em icones, elevacao no hover, morphing no botao de lancamento, drawer lateral rapido) com o **Dock lateral flutuante da direcao Kinetic Prism** (barra de icones de 64px com ampliacao elastica no hover) e uma **paleta mineral inspirada no cristal Onyx** (preto vulcanico em camadas, brilho de quartzo e acento dourado-ambar de sardonix).

### Principios Fundamentais
1. **Profundidade mineral, nao cinza generico:** Superficies escuras em degraus nitidos de luminosidade com borda superior especular sutil (`1px inset rgba(255,255,255,0.06)`), evocando faces lapidadas do cristal Onyx.
2. **Expressividade via icones e movimento rapido:** Quase todo elemento interativo carrega um icone claro e responde em 140-220ms com curvas fisicas precisas (`cubic-bezier`).
3. **Sem ruido visual:** Nenhuma bolinha verde piscando, nenhum brilho neon exagerado, nenhum gradiente decorativo gratuito e nenhum emoji na interface.
4. **Fidelidade ao Core Contract:** Todo estado de UI mapeia diretamente os DTOs e enums de `docs/core-contract.md` (`InstanceRunState`, `LoaderKind`, `LogLevel`, `Account.state`, `InstanceOverrides`, `CoreError`).

---

## 2. Paleta de Cores e Tokens CSS (Tailwind v4)

### 2.1 Escala Mineral Onyx (Superficies e Bordas)

| Token | Hex / Valor | Uso |
|---|---|---|
| `--bg-canvas` | `#09090C` | Fundo principal da janela (Jet Onyx) |
| `--bg-dock` | `#101015` | Dock lateral esquerdo (64px), drawers e barra superior |
| `--bg-surface` | `#16161D` | Cards de instancias, cards de mods, paineis (Cut Onyx) |
| `--bg-surface-hover` | `#1E1E27` | Hover em cards, linhas selecionadas (Polished Onyx) |
| `--bg-surface-raised` | `#252531` | Popovers, menus, chips elevados, keycaps (Faceted Onyx) |
| `--bg-console` | `#07070A` | Fundo do visualizador de logs/stdout |
| `--border-subtle` | `#23232F` | Divisorias e bordas padrao (1px) |
| `--border-strong` | `#343446` | Borda em hover, inputs em foco neutro, cards ativos |
| `--edge-specular` | `rgba(255, 255, 255, 0.06)` | `inset 0 1px 0` no topo de cards e paineis elevados |

### 2.2 Texto e Contraste (Quartzo)

| Token | Hex | Contraste sobre `#16161D` | Uso |
|---|---|---|---|
| `--text-primary` | `#F3F3F8` | > 14:1 | Titulos, nomes de instancias, texto principal |
| `--text-secondary` | `#A2A2B8` | > 6.5:1 | Metadados, subtitulos, descricoes, labels |
| `--text-muted` | `#6E6E85` | > 3.5:1 | Placeholders, timestamps de log, hints de atalho |
| `--text-on-accent` | `#120D05` | > 9:1 | Texto/icone sobre o botao primario `--accent-primary` |

### 2.3 Acentos do Cristal Onyx (Sardonix + Quartzo)

A cor verde nao e utilizada como cor primaria nem em indicadores piscantes. O acento principal deriva da **Sardonix** (variedade natural do Onyx com veios dourados/ambar) combinado com **Quartzo Platinado** para acoes neutras de alto contraste.

| Token | Hex / Valor | Uso |
|---|---|---|
| `--accent-primary` | `#E0A958` | CTA primario ("Jogar", "Nova Instancia"), item ativo no Dock, barra de progresso |
| `--accent-primary-hover` | `#EEBA6D` | Hover do CTA primario |
| `--accent-primary-soft` | `rgba(224, 169, 88, 0.14)` | Fundo de destaque sutil, badges ativos, selecao na paleta `Ctrl+K` |
| `--accent-primary-border` | `rgba(224, 169, 88, 0.40)` | Borda de foco e destaque de instancia selecionada/ativa |
| `--accent-quartz` | `#E4E4EE` | Acoes secundarias invertidas e realce de foco neutro |

### 2.4 Cores Semanticas (Estados do Core Contract)

| Token | Hex | Soft Fill | Uso |
|---|---|---|---|
| `--status-running` | `#38BDF8` | `rgba(56, 189, 248, 0.14)` | Instancia em execucao (`running`), downloads ativos |
| `--status-preparing` | `#E0A958` | `rgba(224, 169, 88, 0.14)` | Preparando launch (`preparing`), validando arquivos/Java |
| `--status-warn` | `#F59E0B` | `rgba(245, 158, 11, 0.14)` | Logs `WARN`, aviso de pouca memoria (`lowMemWarning`), conta `expired` |
| `--status-danger` | `#EF4444` | `rgba(239, 68, 68, 0.14)` | Botao "Parar/Matar", estado `crashed`, logs `ERROR`/`FATAL`, exclusao |
| `--status-info` | `#818CF8` | `rgba(129, 140, 248, 0.14)` | Logs `LAUNCHER`, metadados do sistema |

### 2.5 Cores de Emblema por Loader (`LoaderKind`)

Usadas exclusivamente no icone/badge do loader (baixa area visual):
- `vanilla`: `#E4E4EE` (Quartzo)
- `fabric`: `#DBD0B4` (Pergaminho)
- `quilt`: `#C084FC` (Ametista suave)
- `forge`: `#60A5FA` (Aco azul)
- `neoforge`: `#F97316` (Cobre forjado)

### 2.6 Bloco de Tokens para `src/index.css` (Tailwind v4)

```css
@import "tailwindcss";

@theme {
  --color-onyx-canvas: #09090C;
  --color-onyx-dock: #101015;
  --color-onyx-surface: #16161D;
  --color-onyx-hover: #1E1E27;
  --color-onyx-raised: #252531;
  --color-onyx-console: #07070A;

  --color-onyx-border: #23232F;
  --color-onyx-border-strong: #343446;

  --color-onyx-ink: #F3F3F8;
  --color-onyx-secondary: #A2A2B8;
  --color-onyx-muted: #6E6E85;

  --color-onyx-accent: #E0A958;
  --color-onyx-accent-hover: #EEBA6D;
  --color-onyx-on-accent: #120D05;

  --color-status-running: #38BDF8;
  --color-status-warn: #F59E0B;
  --color-status-danger: #EF4444;
  --color-status-info: #818CF8;

  --font-sans: "Plus Jakarta Sans", "Segoe UI Variable", system-ui, -apple-system, sans-serif;
  --font-mono: "JetBrains Mono", "Cascadia Code", ui-monospace, Consolas, monospace;
  --font-pixel: "Silkscreen", monospace;

  --ease-out-craft: cubic-bezier(0.23, 1, 0.32, 1);
  --ease-spring: cubic-bezier(0.34, 1.45, 0.64, 1);
  --ease-drawer: cubic-bezier(0.32, 0.72, 0, 1);
}
```

---

## 3. Tipografia

| Papel | Familia | Peso | Tamanho / Altura | Regras |
|---|---|---|---|---|
| Wordmark / Identidade | `Silkscreen` (opcional) ou SVG pixel | `400` | `14px` / `1.0` | Apenas no logo `ONYX` (splash, topo da janela ou estado vazio). Nunca em listas, botoes ou corpo. |
| Page Title (`h1`) | `Plus Jakarta Sans` | `700` | `20px` (1.25rem) / `1.25` | Tracking `-0.02em`. Um `h1` por tela. |
| Section Heading (`h2`) | `Plus Jakarta Sans` | `600` | `14px` (0.875rem) / `1.3` | Sentence case, cor `--text-secondary` ou `--text-primary`. |
| Card Title (`h3`) | `Plus Jakarta Sans` | `600` | `14px` (0.875rem) / `1.35` | `truncate` com tooltip se exceder 1 linha. |
| Body / UI Label | `Plus Jakarta Sans` | `500` / `400` | `13px` (0.8125rem) / `1.45` | Padrao para botoes, itens de menu, descricoes. |
| Metadata / Caption | `Plus Jakarta Sans` | `500` | `12px` (0.75rem) / `1.4` | Nunca abaixo de `11px` exceto keycaps (`10px`). |
| Technical / Data | `JetBrains Mono` | `500` / `400` | `11px-12px` / `1.45` | Obrigatorio `font-variant-numeric: tabular-nums` em versoes MC, loader, RAM (`4096M`), tempo de jogo, PID, exit codes, flags JVM e console. |

---

## 4. Iconografia

- **Biblioteca base:** `lucide-react` com `strokeWidth={1.75}` e cantos arredondados (`strokeLinecap="round"`).
- **Emblemas customizados:** SVGs geometricos proprios para o cristal Onyx (logo), loaders (`Fabric`, `NeoForge`, `Forge`, `Quilt`, `Vanilla`) e icones de instancia (`iconKey`).
- **Escala de tamanhos:**
  - `12px-13px`: Metadados inline no rodape de cards (mods, RAM, relogio, versao Java), chips de filtro.
  - `15px-16px`: Botoes de acao, inputs, linhas da paleta `Ctrl+K`, cabecalhos de secao.
  - `18px-20px`: Icones do Dock lateral (64px) e emblemas de cards de instancia (dentro de container `36x36px` ou `40x40px`).
- **Icones obrigatorios por contexto:**
  - Dock: `LayoutGrid` (Instancias), `Package` (Modrinth), `Terminal` (Console), `Cpu` (Java Runtimes), `SlidersHorizontal` (Configuracoes), `Search` (Ctrl+K), Avatar da Conta (skin PNG ou iniciais).
  - Card de instancia: Emblema da instancia (`36px`), botao `Play`/`Square`, acoes rapidas no hover (`FolderOpen`, `Package`, `Terminal`, `Settings2`), rodape com `Package` (mods), `MemoryStick` (RAM), `Clock` (tempo jogado).
  - Console: `Play`/`Square`, `Trash2`, `Download` (exportar log anonimizado), `Copy`, filtros por `LogLevel` com icone proprio.

---

## 5. Sistema de Animacao e Micro-interacoes

Todas as animacoes devem ser **rapidas, simples, bonitas e executadas na GPU** (`transform` e `opacity` exclusivamente).

### 5.1 Curvas e Duracoes Padrao
- **Curva UI principal (`--ease-out-craft`):** `cubic-bezier(0.23, 1, 0.32, 1)` para entradas, hover, tabs e morphing.
- **Curva elastica (`--ease-spring`):** `cubic-bezier(0.34, 1.45, 0.64, 1)` apenas para ampliacao de icones no Dock e thumb de switches.
- **Curva de drawer (`--ease-drawer`):** `cubic-bezier(0.32, 0.72, 0, 1)` para paineis laterais e console acoplavel.
- **Teto de duracao:** `120ms-240ms` para interacoes frequentes; maximo `280ms` para drawers.

### 5.2 Catalogo de Animacoes por Componente

| Componente / Interacao | Propriedades | Curva e Duracao | Comportamento |
|---|---|---|---|
| **Dock lateral (Kinetic Prism)** | `transform`, `background-color`, `color` | `--ease-spring`, `180ms` | Hover no icone: `scale(1.12) translateY(-1px)`. Clique: `scale(0.95)`. Indicador lateral ativo (`3px` em `--accent-primary`) desliza entre itens. |
| **Tooltips do Dock** | `opacity`, `transform` | `--ease-out-craft`, `140ms` | Entra com `translateX(-4px) -> translateX(0)`. Delay de `350ms` no primeiro hover; `0ms` ao mover entre icones adjacentes. |
| **Botoes (tactile press)** | `transform`, `background-color`, `border-color` | `--ease-out-craft`, `150ms` | Hover: `translateY(-1px)`. Active: `scale(0.96)`. |
| **Cards de Instancia e Mod** | `transform`, `border-color`, `background-color` | `--ease-out-craft`, `180ms` | Hover: `translateY(-2px)`, borda muda para `--border-strong`, emblema faz micro-nudge (`scale(1.07) rotate(-3deg)`), botoes secundarios revelam com `opacity: 0 -> 1`. |
| **Botao Jogar (Morphing)** | `transform`, `opacity`, `background-color` | `--ease-out-craft`, `180ms` | `idle` (`Jogar` em Sardonix) -> `preparing` (barra de progresso animada preenchendo o fundo + spinner `0.7s linear`) -> `running` (`Parar` em `--status-danger` soft com icone `Square` estatico). |
| **Troca de tela / Grade** | `opacity`, `transform` | `--ease-out-craft`, `200ms` | Stagger de `35ms` por card (limitado aos primeiros 8 cards), entrando de `translateY(6px) scale(0.98)`. |
| **Switch de Mod (Toggle)** | `transform`, `background-color` | `--ease-spring`, `200ms` | Thumb desliza suavemente com overshoot sutil. |
| **Drawer Lateral / Modal** | `transform`, `opacity` | `--ease-drawer`, `240ms` | Drawer desliza de `translateX(100%)` com backdrop `opacity 0 -> 1`. Modal entra de `scale(0.96) translateY(-6px)` (nunca `scale(0)`). |
| **Paleta `Ctrl+K`** | `opacity`, `transform` | `--ease-out-craft`, `120ms` | Abertura ultra-rapida (`scale(0.98) -> 1`), sem atraso perceptivel na digitacao. |

### 5.3 Regras Inegociaveis de Motion
- **Proibido:** bolinhas verdes piscando ou qualquer indicador com `animate-pulse` / `pulse-ring`.
- **Proibido:** `transition: all`, animar `width`/`height`/`margin`/`padding`, `ease-in` em entradas, ou `scale(0)`.
- **Proibido:** animar linhas individuais no streaming de logs do Console (deve manter 60fps estavel com virtualizacao).
- **Obrigatorio:** respeitar `@media (prefers-reduced-motion: reduce)` removendo translacoes/escalas e mantendo apenas transicoes suaves de opacidade/cor.
- **Obrigatorio:** proteger hovers com `@media (hover: hover) and (pointer: fine)`.

---

## 6. Arquitetura de Layout e Navegacao

### 6.1 Estrutura da Janela Desktop (Tauri v2)
Largura minima recomendada: `960px` (alvo padrao `1200x760` ate `1920x1080`).

```
+------+------------------------------------------------------------+
|      | Top Utility Bar (52px)                                     |
| Dock | [Titulo da Tela]   [Trigger Ctrl+K]   [+ Nova Instancia]   |
| 64px +------------------------------------------------------------+
|      | Main Scroll Canvas (padding 24px, gutter 16px)             |
| Logo |                                                            |
| ---- |  [Faixa "Voltar a jogar" - 2 a 3 recentes]                 |
| Nav  |                                                            |
| Icons|  [Grupos colapsaveis + Grade de Cards (2 a 4 colunas)]     |
|      |                                                            |
| ---- |                                                            |
| CtrlK|                                  [Drawer Lateral 420px     |
| Acc  |                                   ao inspecionar instancia]|
+------+------------------------------------------------------------+
```

### 6.2 Kinetic Dock (Barra Lateral Esquerda - 64px)
- Largura fixa `64px`, fundo `--bg-dock`, borda direita `1px solid --border-subtle`.
- **Topo:** Monograma geometrico do cristal Onyx (`36x36px`), com badge opcional de versao no tooltip.
- **Centro (Navegacao principal):**
  1. `Instancias` (Biblioteca unificada)
  2. `Modrinth` (Explorar e instalar mods)
  3. `Console` (Logs ao vivo e crash reports)
  4. `Java` (Deteccao, validacao e download de runtimes)
  5. `Configuracoes` (GlobalSettings, memoria, rede, proxy)
- **Rodape:**
  - Botao rapido de `Busca / Comandos (Ctrl+K)`
  - Avatar da **Conta Ativa** (`36x36px`, skin PNG em cache ou iniciais com badge de tipo `MSA`/`Offline` no popover ao clicar).

### 6.3 Barra Superior (52px)
- Fundo `--bg-canvas` com borda inferior `1px solid --border-subtle`.
- **Esquerda:** `h1` da tela atual + contador contextual em monospace (ex.: `Biblioteca` `4 instancias`).
- **Centro/Direita:** Gatilho interativo de `Ctrl+K` (`Buscar instancias, mods ou acoes...` + keycap `Ctrl+K`), filtro rapido de loader/grupo quando na Biblioteca e botao primario `+ Nova Instancia` em `--accent-primary`.

### 6.4 Fluxo das Telas Principais
1. **Biblioteca (Home):**
   - **Faixa "Voltar a jogar":** Ate 3 instancias recentes em cards horizontais compactos com lancamento em 1 clique.
   - **Instancias agrupadas:** Grupos de `InstanceGroup` colapsaveis + grade responsiva (`grid-cols-2` em 960px, `grid-cols-3` em 1280px, `grid-cols-4` em 1600px+, gap `16px`).
   - **Drawer Lateral de Instancia (`420px`):** Ao clicar no corpo do card, abre sem sair da biblioteca com abas rapidas: `Resumo & Lancamento` (modos Normal/Offline/Demo, Quick Play), `Mods`, `Console` e `Overrides` (heranca vs sobrescrita de `GlobalSettings`).
2. **Modrinth (Conteudo):**
   - Barra de busca + seletor de instancia alvo (preenche `minecraftVersion` e `loader` automaticamente) + ordenacao (`relevance`, `downloads`, `follows`, `newest`, `updated`).
   - Lista/grade de resultados com icone do projeto, autor, downloads em monospace, categorias e botao `Instalar` com selecao de versao e barra de progresso em tempo real (`on_progress`).
3. **Console ao Vivo:**
   - Seletor de instancia ativa no topo, filtros por `LogLevel` (`TRACE`, `DEBUG`, `INFO`, `WARN`, `ERROR`, `FATAL`, `LAUNCHER`), campo de busca de texto, toggle de auto-scroll, botao `Exportar Anonimizado` (`launch_export_anonymized_log`) e banner de `CrashReportSummary` quando `runState === "crashed"`.
4. **Java & Runtimes:**
   - Lista de `JavaInstallation` detectadas (vendor, major, arch, source, badge estatico de validade), botao `Detectar Novamente`, validacao manual de caminho e instalacao gerenciada por major (`Java 8`, `Java 17`, `Java 21`) com progresso via `TaskProgressEvent`.
5. **Configuracoes e Contas:**
   - Navegacao interna por abas verticais ou segmentadas: `Memoria & Janela`, `Java Padrao`, `Console`, `Rede & Proxy`, `Contas (MSA Loopback, Device Code e Offline)`.

---

## 7. Especificacao de Componentes-Chave

### 7.1 Card de Instancia
- **Container:** `bg-onyx-surface`, `border border-onyx-border`, `rounded-[12px]`, `shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]`, padding `14px`.
- **Cabecalho:** Emblema `36x36px` (fundo `--bg-surface-raised`, borda `--border-subtle`) + Titulo (`14px` semibold) + Sublinha monospace (`1.21.4 · Fabric 0.16.10`) + Botao de Lancamento compacto a direita.
- **Indicacao de Estado (sem bolinhas piscantes):**
  - `idle`: borda padrao `--border-subtle`.
  - `preparing`: borda `--accent-primary-border`, barra de progresso sutil na base do card + texto `Preparando...`.
  - `running`: borda `rgba(56, 189, 248, 0.45)`, badge estatico `Rodando` com icone `Play` em `--status-running` (`#38BDF8`), botao muda para `Parar`.
  - `crashed`: borda `rgba(239, 68, 68, 0.45)`, badge estatico `Crash` com icone `AlertTriangle` em `--status-danger`.
- **Rodape:** Linha divisoria `1px solid --border-subtle` + metadados com icones `12px` em `JetBrains Mono`: quantidade de mods, RAM alocada (indicando se e override), tempo jogado. Acoes rapidas (`Pasta`, `Console`, `Ajustes`) aparecem com fade suave no hover.

### 7.2 Heranca de Configuracao (`InstanceOverrides`)
- Campos que herdam de `GlobalSettings` (`null`) exibem badge discreto `Global` em `--text-muted` com o valor herdado visivel como placeholder/preview.
- Campos sobrescritos exibem badge `Override` em `--accent-primary-soft` / `--accent-primary` e botao de 1 clique `Restaurar Global`.

### 7.3 Paleta de Comandos (`Ctrl+K`)
- Largura `540px`, centralizada a `14vh` do topo sobre backdrop `rgba(0,0,0,0.62)`.
- Input sem borda interna com icone `Search` em `--accent-primary` e keycap `ESC`.
- Resultados agrupados: `Instancias` (Enter inicia, Shift+Enter abre pasta), `Acoes Rapidas` (Nova instancia, Abrir console, Exportar log, Detectar Java), `Contas` (trocar conta ativa).
- Rodape de `32px` em `--bg-canvas` com hints de teclado (`Setas navegar`, `Enter executar`, `Ctrl+K fechar`).

### 7.4 Estados Vazios, Carregamento e Erros (`CoreError`)
- **Empty State:** Icone `32px` dentro de container facetado Onyx, titulo objetivo, 1 frase curta e botao de acao direta (ex.: "Nenhuma instancia criada" -> "+ Criar primeira instancia").
- **Loading:** Skeletons estaticos ou shimmer muito sutil (`opacity` apenas) no formato exato dos cards; nunca spinners soltos no meio da tela vazia.
- **Erros (`CoreError`):** Banners/toasts mapeados por `code` (`AUTH`, `JAVA`, `NETWORK`, `LAUNCH`, `CHECKSUM_MISMATCH`) com mensagem clara em portugues e acao de recuperacao quando aplicavel (ex.: `Java.IncompatibleMajor` oferece botao direto para instalar o Java requerido).

---

## 8. Checklist de Qualidade (Gate antes de concluir telas)

1. Zero cor verde como acento primario e zero bolinhas piscando em qualquer tela ou componente.
2. Todos os controles interativos possuem estados `default`, `hover`, `active` (`scale(0.96)`), `focus-visible` (ring `--accent-primary`), `disabled` e `loading`.
3. Todas as cifras tecnicas (versoes, RAM, tempo, downloads, exit codes) usam `JetBrains Mono` com `tabular-nums`.
4. Todas as animacoes usam apenas `transform` e `opacity`, curvas definidas na Secao 5 e respeitam `prefers-reduced-motion`.
5. Nenhum emoji em textos, labels, comentarios ou codigo.
6. Todos os overlays (`Ctrl+K`, popovers de conta, tooltips, menus de contexto) escapam containers com `overflow: hidden` via portal ou `position: fixed`.
