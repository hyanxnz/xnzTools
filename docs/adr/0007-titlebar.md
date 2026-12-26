# 0007 Custom title bar

**Context.** Search is the main way in. A native title bar would add 32 px of empty chrome above it.

**Decision.** Undecorated window with our own bar: brand, search, activity and window buttons in one row. Windows keeps the shadow, resize borders, drag-to-snap and `Win+Arrow`/`Win+Z`.

**Consequences.** The Windows 11 snap flyout does not appear when hovering our maximize button, because hit-testing happens inside the webview. Tracked in `docs/estado.md`.
