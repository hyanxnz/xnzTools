# 0003 FFmpeg as an optional, separate process

**Context.** Audio/video needs FFmpeg. Useful builds include x264/x265 and are GPL. They are also far larger than the rest of the app combined.

**Decision.** Never link FFmpeg. Run `ffmpeg`/`ffprobe` as child processes. Look first in our components folder, then on `PATH`. Offer one-click installation from a **versioned** release (Gyan.dev essentials build on GitHub) with the SHA-256 pinned in source. We do not redistribute the binary, so its license stays with its publisher, and the UI states it.

Rolling "latest" builds were rejected: their hash changes daily, so they cannot be verified.

**Consequences.** Media tools need a first-run step on machines without FFmpeg. A crash in a codec cannot take the app down. Hardware encoders are probed at runtime by actually encoding a tiny clip, because listing an encoder does not mean the GPU supports it.
