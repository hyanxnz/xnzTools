# 0005 Plain JSON files instead of a database

**Context.** We persist settings, favorites, presets, workflows and a short history: a few hundred kilobytes at most.

**Decision.** One JSON file per concern, written to a temporary file and atomically renamed. Unknown fields are kept, corrupt files are set aside as `*.corrupt` and defaults are used.

**Consequences.** Users can read, back up and version their workflows. Export/import is a file copy. If history ever needs querying at scale, only that store moves to SQLite.
