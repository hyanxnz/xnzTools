# 0002 One declarative registry drives every surface

**Context.** With 100+ tools, hand-writing a screen, a CLI command, a workflow step and a drop suggestion per tool would guarantee drift.

**Decision.** Each tool is a `ToolDef`: a serializable `ToolSpec` (inputs accepted, parameters, cost, requirements) plus a Rust function. From that one declaration we derive:

- the options panel, validation and defaults in the UI;
- `xnz run <tool> --param value` in the CLI;
- workflow steps and the check that step N's output fits step N+1;
- Smart Drop suggestions;
- `docs/catalogo.md`.

Tools whose interaction *is* the product (regex tester, color picker, page organizer) use a dedicated React screen, but still register here so search, favorites and docs stay complete.

**Consequences.** A new batch tool needs no UI code. Parameter kinds are a closed set; adding one means touching the UI and CLI renderers.
