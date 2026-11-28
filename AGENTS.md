# Onyx Launcher

Minecraft desktop launcher (Windows-first, MC 1.6+) built for low RAM/CPU overhead, fast parallel downloads, and clean separation between core and UI.

## Stack
- Core: Rust 2024 (`crates/onyx-core`, Tokio, SQLite WAL, atomic JSON, Windows DPAPI)
- Shell/IPC: Tauri v2 (`src-tauri`) with typed commands/channels via `tauri-specta`
- Frontend: React 19, TypeScript (strict), Tailwind CSS v4, Vite, Bun

## Commands
- Install deps: `bun install`
- Frontend typecheck: `bun run typecheck`
- Frontend build: `bun run build`
- Rust check: `cargo check --workspace`
- Rust lint: `cargo clippy --workspace --all-targets -- -D warnings`
- Rust test (also regenerates `src/lib/bindings.ts`): `cargo test --workspace`
- Full desktop dev: `bun run tauri dev`

## Folder Map
- `crates/onyx-core/src/`: Pure Rust core (no Tauri/UI deps): `auth`, `meta`, `java`, `instance`, `launch`, `content`, `updater`, `storage`, `net`, `error.rs`
- `src-tauri/src/`: Thin Tauri v2 shell exposing typed commands (`commands/`) and `tauri-specta` setup
- `src/`: React + TypeScript UI (`lib/bindings.ts` is auto-generated from Rust)
- `docs/`: Technical specs (`prism-reference-spec.md`, `core-contract.md`)

## Architectural Rules
- Keep all business logic, I/O, network, and launch logic inside `crates/onyx-core`; `src-tauri` only delegates.
- Never write plain-text auth tokens to disk (encrypt with Windows DPAPI); write JSON atomically via `.onyx.tmp`.
- Follow `docs/core-contract.md` for all DTOs, `CoreError` variants, commands, and streaming channels.
