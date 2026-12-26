# Architecture

```
            ┌────────────── apps/desktop ──────────────┐    crates/cli
            │ React UI ── IPC ── src-tauri (thin shell) │   (xnz binary)
            └───────────────────────┬──────────────────┘        │
                                    ▼                           ▼
                             crates/engine  (registry assembly, i18n, search,
                                    │        Smart Drop, presets, history)
     ┌─────────┬─────────┬─────────┼─────────┬──────────┐
     ▼         ▼         ▼         ▼         ▼          ▼
   image      pdf      media     files      text      system     domain crates
     └─────────┴─────────┴────┬────┴─────────┴──────────┘
                              ▼
                        crates/core   (contracts, jobs, safe output, storage)
```

Dependencies only point down. Domain crates never depend on each other; shared needs move to `core`.
`core` and the domain crates do not know about Tauri, React or the CLI.

## The registry

Every tool is declared once as a `ToolSpec` and registered with the function that runs it ([ADR 0002](adr/0002-registry.md)):

| Registered with | Function | Screen |
|---|---|---|
| `Registry::each` | `fn(&Ctx, &Path, &Params) -> Result<Outcome>` | generic file workbench, one run per file |
| `Registry::collect` | `fn(&Ctx, &[PathBuf], &Params) -> Result<Outcome>` | generic file workbench, one run for all files |
| `Registry::text` | `fn(&str, &Params) -> Result<TextOut>` | generic text workbench |
| `Registry::ui` | none; may use `Registry::call` functions | dedicated React screen |

`.own_screen()` on a file tool keeps batch, CLI and workflow support while replacing the generic screen.

## Life of a file job

1. The front end sends a `JobRequest` (tool, inputs, params, output options). Params are validated against the spec; unknown keys are errors.
2. `Engine::submit` starts a job thread and returns an id. Items are spread over worker threads; a semaphore shared by all jobs limits total load by `Cost`, and `Ctx::reserve` limits memory.
3. Each item runs inside `catch_unwind` and writes only to a **staging folder on the destination volume**.
4. On success the `Committer` moves results into place under a lock, applying the conflict policy. A result never lands on top of its own source unless the user chose "replace original", which sends the original to the recycle bin.
5. Progress and results stream out as `JobEvent`s. `Engine::undo` reverses a finished job.

Cancelling sets a token that tools check through `ctx.step(..)`.

## Workflows

A `Workflow` is a list of steps, each a tool id plus params. Steps before the first *collect* tool run per file in parallel; from there on they run once over everything. A step that yields several files feeds each one to the next step.

## UI

- `src/app`: shell, navigation, command search, stores.
- `src/ui`: design-system primitives. No tool knows about colors or spacing outside of them.
- `src/workbench`: the generic file and text screens, driven entirely by `ToolSpec`.
- `src/tools`: dedicated screens, one lazily loaded module each.

Words live in `locales/<lang>/*.json`, embedded in both Rust and the UI. A test fails if a registered tool, parameter or option has no text in either language.

## Boundaries worth keeping

- The UI has no filesystem or shell permission; everything goes through commands in `src-tauri/src/commands.rs`.
- `ffmpeg` is a separate process, built from argument vectors, never a shell string.
- Anything that opens a network connection is declared with `.network()`.
