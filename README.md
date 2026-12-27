<p align="center"><img src="docs/images/mark.svg" width="72" alt=""></p>
<h1 align="center">xnzTools</h1>
<p align="center">150+ tools for files, images, video, audio, PDF, text and code. In one Windows app that works offline.</p>
<h3 align="center"><a href="https://github.com/hyanxnz/xnzTools/releases/latest">⬇ Download for Windows</a></h3>
<p align="center"><a href="README.pt-BR.md">Português</a></p>

![Compressing photos, with the original and the result side by side](docs/images/compress.png)

Free and open source. No account, no ads, no telemetry, no uploads.

## What makes it different

- **Drop first, decide later.** Drop files anywhere and the app suggests what fits them: a photo over 1 MB, an iPhone HEIC, two folders to compare.
- **Search in plain words.** `make photo smaller`, `15% of 200`, `10 km in miles`, `mp4 to mp3`. A global shortcut (`Alt+Shift+Space`) opens the search over any program.
- **Workflows.** Chain tools and run them over thousands of files: resize, remove metadata, convert to WebP, keep under 1 MB, save to a folder. No scripting.
- **Your originals are safe.** Results are new files, delivered only when complete. Replacing an original sends it to the recycle bin, and finished jobs can be undone.
- **Everywhere.** The same tools in the app, in Explorer's context menu, in "Send to" and in the `xnz` command line.

![A workflow over 100 photos](docs/images/workflow.png)

The full list is in the [catalog](docs/catalogo.md).

## Install

Download it from the [latest release](https://github.com/hyanxnz/xnzTools/releases/latest), under *Assets*.

| File | For |
|---|---|
| `xnzTools_x.y.z_x64-setup.exe` | Installs for the current user, no administrator needed |
| `xnzTools_x.y.z_x64-portable.zip` | Runs from any folder and keeps its data there |
| `xnz_x.y.z_x64.zip` | Only the command line |

Windows 10 or 11, 64-bit. Releases are not code-signed yet, so SmartScreen may warn on the first run; compare the file with `SHA256SUMS.txt`.

Video and most audio tools need [FFmpeg](https://ffmpeg.org). The app uses the one you have or offers to download it, showing size, origin and licence first.

## Command line

```
xnz search compress
xnz info image.compress
xnz run image.compress -p mode=max_size -p max_size=1MB -o out *.jpg
xnz text dev.json -p mode=minify < data.json
xnz workflow run web_images photos -o site
```

Exit codes: 0 done, 1 something failed, 2 wrong usage, 130 cancelled. `--json` prints a summary for scripts.

## Privacy

Everything runs on your computer. The app goes online only when you use a network tool or install FFmpeg, and those screens say where they connect. History keeps names and options, never contents or passwords, and can be turned off. Details in [security and privacy](docs/seguranca-privacidade.md) (Portuguese).

## Build

Needs [Rust](https://rustup.rs), [Node](https://nodejs.org) 22+, [NASM](https://www.nasm.us) and the Visual Studio C++ build tools.

```
cd apps/desktop
npm ci
npm run tauri dev      # run
npm run tauri build    # installer in target/release/bundle
```

Rust core, [Tauri](https://tauri.app) shell, React interface. Start with [ARCHITECTURE.md](docs/ARCHITECTURE.md); most new tools need [no interface code](docs/ADDING_A_TOOL.md). See also [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE). Made by hyanxnz.
