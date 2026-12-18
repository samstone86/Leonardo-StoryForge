# Changelog

All notable changes to **Leonardo StoryForge** are documented in this file.

## [0.1.3] - 2026-12-18

### Changed
- Upgraded `leonardo-core` to `v0.2.0` and delegated Whisper CLI/model discovery, shared AppData directories (`leonardo`, `leonardo-storyforge`, `leonardo-precut`), `curl` downloads, and Tauri desktop model download progress to `leonardo_core::whisper_setup`.
- Supported shared `LEONARDO_WHISPER_CLI` and `LEONARDO_WHISPER_MODEL` environment overrides alongside `STORYFORGE_WHISPER_CLI` and `STORYFORGE_WHISPER_MODEL`.
- Replaced local/CI CMake compilation (`scripts/build-whisper-sidecar.mjs`) with the fast SHA-256-verified prebuilt fetcher `scripts/fetch-whisper-sidecar.mjs` (`npm run fetch:whisper`), fetching static `whisper-cli` binaries from `leonardo-core` (`whisper-v1.9.6`) and removing duplicate `whisper-cli-*` release uploads while keeping `whisper-cli` bundled in Tauri desktop installers.
- Updated `README.md` and `.agents/skills/leonardo-storyforge/SKILL.md` for centralized `leonardo-core` `whisper-v1.9.6` binaries and `LEONARDO_WHISPER_*` overrides.

## [0.1.2] - 2026-12-18

### Added
- Static `whisper.cpp` (`v1.9.6`, MIT) sidecar bundling in Tauri 2 desktop installers (`binaries/whisper-cli` in `tauri.conf.json` & capabilities) with Metal GPU acceleration on Apple Silicon and AVX2 CPU support on Windows.
- Cross-platform `scripts/build-whisper-sidecar.mjs` (`npm run fetch:whisper`) with MSVC static CRT (`MultiThreaded`), Apple Silicon embedded Metal, Linux static build, atomic installation, and standalone `--help` verification.
- Headless `storyforge setup` CLI subcommand (`--model`, `--install-whisper`, `--force`, `--json`) and `storyforge_core::setup` download helpers for GGML models and `whisper-cli` release binaries.
- Shared `whisper-cli` and GGML model discovery across `STORYFORGE_WHISPER_CLI`, `PATH`, bundled Tauri sidecars, and shared StoryForge/PreCut local & Tauri AppData directories.
- GitHub Actions CI caching (`actions/cache@v5`), multi-platform static `whisper-cli` builds, and `whisper-cli-*` GitHub Release assets.
- Updated Leonardo StoryForge Agent Skill (`.agents/skills/leonardo-storyforge/SKILL.md`) and `README.md` with Whisper sidecar, `storyforge setup`, and `STORYFORGE_WHISPER_CLI` documentation.

## [0.1.1] - 2026-12-17

### Added
- Custom **Leonardo StoryForge** brand logo matching the Leonardo design family (16:9 teal frame + 9:16 silver-white frame fused with a warm-gold forge spark inside the Vitruvian ring).
- Full desktop Tauri icon bundle (`icon.ico`, `icon.icns`, `icon.png`, `32x32.png`, `64x64.png`, `128x128.png`, `128x128@2x.png`) and UI integration in the studio toolbar, welcome screen, and favicon.

## [0.1.0] - 2026-12-17

### Added
- Initial Cargo workspace with `crates/storyforge-core`, `crates/storyforge-cli` (`storyforge`), and `src-tauri` (Tauri 2 desktop shell), powered by `leonardo-core` (`v0.1.2`, strictly LGPL).
- Headless CLI subcommands (`init`, `analyze`, `validate`, `render`, `shorts`) with `--json`, `--nvenc`, `--no-cache`, `--burn-subtitles`, and structured exit codes (`0`/`1`/`2`).
- 16:9 segment hash-caching pipeline (`build/` -> lossless `concat` -> audio mix with looped auto-ducked music + sidecar `.srt`) and native 9:16 `1080x1920` Shorts rendering with `karaoke` / `classic` `.ass` subtitle burn-in.
- Single-screen Vue 3 + TypeScript + Pinia + Tailwind CSS v4 + daisyUI v5 (`leonardo-dark`) desktop studio with real-time 16:9/9:16 preview (`<video playbackRate loop>`, CSS Ken Burns, Web Audio API live ducking, live subtitle overlay), Whisper model downloader, and DE/EN localization.
- GitHub Actions CI, cross-platform desktop + CLI builds, and automatic GitHub Release workflow.
