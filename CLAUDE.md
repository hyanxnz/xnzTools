# xnzTools

Offline-first Windows toolbox. Rust core + Tauri 2 / React UI. Free, MIT, no telemetry. Author hyanxnz, brand xnz.
Answer the owner in Brazilian Portuguese. Code, commits and contributor docs in English; owner docs (`docs/*.md` in lowercase) in Portuguese.

**Start here:** `docs/estado.md` says what is done, what is pending and what to do next. Keep it current.

## Commands
Project-local toolchain, nothing global. Activate first: `source scripts/env.sh` (Bash) or `. .\scripts\env.ps1` (PowerShell).
- Rust: `cargo test -p xnz-<crate>`, `cargo clippy --workspace --all-targets`, `cargo fmt`
- UI (in `apps/desktop`): `npx tsc --noEmit`, `npx vitest run`, `npx biome check .`
- App: `npm run tauri dev` in `apps/desktop`

## Map
`crates/core` contracts, engine, storage. `crates/{image,media,pdf,files,text,system}` tools. `crates/engine` registry + suggestions, presets, history. `crates/cli`. `apps/desktop/src` UI, `apps/desktop/src-tauri` shell. `locales/<lang>/*.json` every visible word.
Adding a tool: `docs/ADDING_A_TOOL.md`. Design rules: `docs/design-system.md`. Decisions: `docs/adr/`.

## Rules
- Never publish, push, buy, or change global system settings without the owner's explicit OK.
- No fake features, dead buttons, simulated data or tests that cannot fail.
- Destructive tests only on generated files in temp folders.
- Originals are preserved by default. Every file is hostile input. No GPL linking (FFmpeg is a separate process).
- A broken `Cargo.toml` anywhere breaks the whole workspace: run `cargo metadata --no-deps` after editing one.
