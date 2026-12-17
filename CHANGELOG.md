# Changelog

All notable changes to **Leonardo StoryForge** are documented in this file.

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
