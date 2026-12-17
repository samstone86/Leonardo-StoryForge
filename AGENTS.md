# AGENTS.md — Leonardo StoryForge

Project rules, `storyboard.json` contract, and headless CLI workflow for AI agents and contributors.

## Strictly Forbidden
- **NEVER** use GPL/nonfree FFmpeg encoders (`libx264`, `libx265`, etc.) — strictly LGPL only via `leonardo-core::encoder` (`h264_nvenc`, `h264_mf`, `h264_videotoolbox`, `libopenh264`, `mpeg4`).
- **NEVER** use `unwrap()` or `expect()` in Rust production code (only allowed inside `#[cfg(test)]`).
- **NEVER** duplicate media primitives that belong in `leonardo-core` (`ToolPaths`, `probe`, `whisper`, `audio_mix`, `encoder`, `render`).

## Rust Formatting & Checks
- Always run `cargo fmt --all` and verify `cargo fmt --all -- --check` exits `0` before committing.
- Always verify `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.

## Headless CLI Workflow (`storyforge`)

Every episode directory is driven by a single `storyboard.json` shared identically by the CLI and the Tauri 2 desktop app.

1. **Initialize a new episode folder:**
   ```bash
   storyforge init ./episodes/rome-476 --title "Rom 476 n. Chr." --json
   ```
   Creates `assets/`, `build/`, `output/`, and a starter `storyboard.json`.

2. **Analyze voiceover (Whisper word timestamps, chapter pauses, `.srt` & `.ass`):**
   ```bash
   storyforge analyze \
     --voiceover ./episodes/rome-476/assets/voiceover.mp3 \
     --out ./episodes/rome-476/transcript.json \
     --model base \
     --language de \
     --json
   ```
   Model resolution order: `--model <file-path|tiny|base|small>` -> `STORYFORGE_WHISPER_MODEL` -> `<app_data_dir>/whisper-models/ggml-<size>.bin`.

3. **Author or edit `storyboard.json`, then validate:**
   ```bash
   storyforge validate --storyboard ./episodes/rome-476/storyboard.json --json
   ```
   Exit codes: `0` = valid, `2` = structured validation issues (including exact `delta_sec` for `DURATION_MISMATCH`), `1` = IO/parse error.

4. **Render 16:9 main video (segment hash cache in `build/` -> lossless `concat` -> audio mux + `.srt`):**
   ```bash
   storyforge render --storyboard ./episodes/rome-476/storyboard.json [--nvenc] [--no-cache] [--burn-subtitles] --json
   ```

5. **Render 9:16 YouTube Shorts (native `1080x1920` from original assets + burned-in `.ass` subtitles):**
   ```bash
   storyforge shorts --storyboard ./episodes/rome-476/storyboard.json [--nvenc] [--only <name>] --json
   ```

## `storyboard.json` Schema Reference

All relative paths resolve against the directory containing `storyboard.json`.

```json
{
  "schema_version": 1,
  "title": "Episode Title",
  "fps": 30,
  "resolution": { "width": 1920, "height": 1080 },
  "auto_fit_last": false,
  "voiceover": {
    "path": "assets/voiceover.mp3",
    "gain_db": 0.0,
    "transcript_path": "transcript.json"
  },
  "music": {
    "path": "assets/background.mp3",
    "enabled": true,
    "gain_db": -14.0,
    "fade_in_sec": 1.5,
    "fade_out_sec": 2.5,
    "crossfade_sec": 2.0,
    "ducking": {
      "enabled": true,
      "duck_db": -12.0,
      "lead_in_sec": 0.25,
      "tail_out_sec": 0.45,
      "ramp_sec": 0.3,
      "min_gap_bridge_sec": 1.2
    }
  },
  "subtitles": {
    "style": "karaoke",
    "words_per_chunk": 3,
    "font_name": "Montserrat",
    "font_size": 72,
    "primary_color": "#FFFFFF",
    "highlight_color": "#FACC15",
    "outline_color": "#000000",
    "outline_width": 4,
    "margin_bottom": 320,
    "burn_in_16x9": false
  },
  "segments": [
    {
      "id": "seg-001",
      "type": "clip",
      "path": "assets/flow_clip.mp4",
      "in_sec": 0.0,
      "out_sec": 5.0,
      "duration_sec": 10.0,
      "speed": 0.5,
      "loop": false,
      "mute": true,
      "audio_gain_db": -12.0,
      "label": "Intro Clip"
    },
    {
      "id": "seg-002",
      "type": "image",
      "path": "assets/still.png",
      "duration_sec": 8.0,
      "zoom": "in",
      "label": "Key Still"
    }
  ],
  "shorts": [
    {
      "name": "short-01-hook",
      "start_sec": 0.0,
      "end_sec": 15.0,
      "subtitle_style": null
    }
  ]
}
```

### Timing & Validation Rules
- **Voiceover is master:** `sum(segment.effective_duration_sec)` must match `voiceover_duration_sec` within `±0.5 s` unless `auto_fit_last: true` (in which case the last segment is adjusted during rendering).
- **`clip` segments:** `speed > 0.0`, default `mute: true`. If `loop: true`, `duration_sec` is required. If `duration_sec` is omitted (`loop: false`), effective duration is `(out_sec - in_sec) / speed` (defaulting `in_sec = 0.0`, `out_sec = probed clip duration`).
- **`image` segments:** `duration_sec > 0.0`, `zoom` is `"in" | "out" | "none"`.
- **`shorts` entries:** `0.0 <= start_sec < end_sec <= voiceover_duration_sec`, unique sanitized `name`.
- **Subtitle styles:** `"karaoke"` (2–4 word chunks with active-word color highlight from Whisper word timestamps) or `"classic"` (clean centered chunks).
