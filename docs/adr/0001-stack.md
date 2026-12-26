# 0001 Stack: Rust core, Tauri 2, React + TypeScript

**Context.** The app must start fast, stay small, process untrusted files safely, look exceptional, and later run on Linux and macOS.

**Options considered**

| Option | For | Against |
|---|---|---|
| Tauri 2 + web UI | Uses the system WebView2; small installer; Rust core in process; mature typography, text input and accessibility | Rendering differs per OS; WebView2 processes dominate idle memory |
| Electron | Identical rendering everywhere | Ships Chromium (100+ MB installer); Rust becomes a side process |
| Slint / egui | Lowest memory; all Rust | Rich text, IME, screen reader and code-editing support lag behind; Slint licensing adds conditions for distributors |
| WinUI 3 | Most native on Windows | Windows only; contradicts the portability goal |

**Decision.** Tauri 2 with React 19 and TypeScript. All processing lives in Rust crates that do not know Tauri exists, so the CLI and tests use the same code and the UI layer can be replaced.

React was chosen over Svelte/Solid for contributor reach; bundle cost is contained by lazy-loading every dedicated tool screen.

**Consequences.** We test through the real WebView2 (Playwright over CDP), not only in a browser. Idle memory is tracked as a budget.
