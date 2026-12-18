# Leonardo StoryForge

Desktop (**Tauri 2 + Vue 3 + daisyUI v5**) and headless **CLI (`storyforge`)** studio for producing AI history & documentary videos (**16:9** main episodes + **9:16** YouTube Shorts) from a voiceover, Google Flow video clips, AI still images, and background music — driven by a single shared `storyboard.json` and powered by [`leonardo-core`](https://github.com/samstone86/leonardo-core).

## Features

- **Dual-Mode Workflow:** Full visual Tauri 2 Studio UI and headless `storyforge` CLI operate on the exact same `storyboard.json`.
- **Whisper Voiceover Analysis (Bundled Sidecar):** Word-level timestamps, automatic chapter pause detection, `.srt` and styled `.ass` subtitle generation (`karaoke` active-word highlighting or `classic` centered style). The Desktop installer bundles `whisper-cli` out-of-the-box (MIT-licensed, static single binary — Metal GPU on Apple Silicon, AVX2 CPU on Windows; GGML models downloaded on demand and shared with the CLI).
- **Strict Validation for AI Agents:** `storyforge validate --json` checks file paths, schema invariants, and voiceover duration alignment (`±0.5 s` tolerance with exact `delta_sec`).
- **Fast 16:9 Segment Pipeline:** Per-segment SHA-256 hash caching in `build/` → lossless FFmpeg `concat` → audio mix with voiceover master + looped, auto-ducked background music + sidecar `.srt`.
- **Crisp Native 9:16 Shorts:** Renders directly from original source assets at `1080×1920` (`CoverCrop`, fresh Ken Burns zoom, burned-in `.ass` subtitles).
- **Real-Time Desktop Preview:** Instant 16:9 / 9:16 live playback without pre-rendering (`<video playbackRate loop>`, CSS Ken Burns, Web Audio API live ducking, live subtitle overlay).
- **Strictly LGPL Encoders:** Uses `h264_nvenc`, `h264_mf`, `h264_videotoolbox`, `libopenh264`, or `mpeg4` via `leonardo-core` — never `libx264` or `libx265`.

## Quick Start

```bash
# Install frontend dependencies
npm install

# Fetch strictly-LGPL FFmpeg/FFprobe sidecars (Windows/Linux)
npm run fetch:sidecars

# Fetch prebuilt static MIT-licensed whisper-cli sidecar (from leonardo-core releases)
npm run fetch:whisper

# Check tool status & install whisper-cli + GGML model in one command (CLI / headless)
cargo run -p storyforge-cli -- setup --json
cargo run -p storyforge-cli -- setup --model base --install-whisper --json

# Run CLI workflow
cargo run -p storyforge-cli -- init ./episodes/rome-476 --title "Rom 476 n. Chr."
cargo run -p storyforge-cli -- validate --storyboard ./episodes/rome-476/storyboard.json --json
cargo run -p storyforge-cli -- render --storyboard ./episodes/rome-476/storyboard.json --nvenc
cargo run -p storyforge-cli -- shorts --storyboard ./episodes/rome-476/storyboard.json --nvenc

# Run Desktop App in dev mode
npx @tauri-apps/cli@2 dev
```

## AI Agent Skill (Cross-Platform)

Leonardo StoryForge ships a cross-platform Agent Skill at [`.agents/skills/leonardo-storyforge/SKILL.md`](./.agents/skills/leonardo-storyforge/SKILL.md) (compatible with Antigravity, Claude Code, Codex, Cursor, Gemini CLI, and `npx skills`) so AI agents can autonomously produce 16:9 episodes and 9:16 Shorts from any episode folder on Windows, macOS, or Linux.

```bash
# 1. Install the `storyforge` CLI into PATH (or download a prebuilt binary from Releases)
cargo install --git https://github.com/samstone86/Leonardo-StoryForge.git storyforge-cli

# 2. One-command headless setup: install static whisper-cli + GGML base model (or check status via `storyforge setup --json`)
storyforge setup --model base --install-whisper --json

# 3. Install the skill globally for your AI agent
npx skills add samstone86/Leonardo-StoryForge -g
```

> **Custom Whisper binary / model:** Set `STORYFORGE_WHISPER_CLI=/path/to/whisper-cli` (or shared `LEONARDO_WHISPER_CLI`) and `STORYFORGE_WHISPER_MODEL` (or `LEONARDO_WHISPER_MODEL`) to override Whisper paths for both the CLI and Desktop app. Prebuilt static `whisper-cli` binaries are hosted centrally in [`leonardo-core` (`whisper-v1.9.6`)](https://github.com/samstone86/leonardo-core/releases/tag/whisper-v1.9.6).

See [AGENTS.md](./AGENTS.md) for repository conventions and the full `storyboard.json` schema.
