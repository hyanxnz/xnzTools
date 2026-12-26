# Contributing

Issues and pull requests are welcome in English or Portuguese.

## Before you start

- A bug: open an issue with the tool, the options, the file type and what you expected. Don't attach private files; a generated one that fails the same way is better.
- A new tool: open an issue first. A tool gets in when it solves a real, recurring need, works offline and isn't already covered by an option of another tool.

## Setup

See [Build](README.md#build). `docs/ARCHITECTURE.md` shows where things live; `docs/ADDING_A_TOOL.md` walks through a new tool.

## Before a pull request

```powershell
.\scripts\check.ps1
```

It runs what CI runs: formatting, lints, types, tests, licences and the generated catalog.

- Tests check the content of results, and include one hostile input. Generate fixtures; don't commit binaries.
- Every visible word goes in `locales/en` **and** `locales/pt-BR`.
- Interface changes: attach screenshots in light and dark, and check that everything works from the keyboard.
- Dependencies need a licence that `scripts/licenses.mjs` accepts. No GPL code is linked.
- One subject per pull request. Commit messages say what changes, in the imperative.

By contributing you agree that your work is distributed under the MIT license.
