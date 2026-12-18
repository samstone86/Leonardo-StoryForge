---
name: leonardo-storyforge
description: >-
  Produce 16:9 documentary videos and native 9:16 YouTube Shorts via the
  cross-platform `storyforge` CLI (Leonardo StoryForge). Use whenever the user
  wants to create, edit, transcribe, validate, or render a video episode from a
  voiceover, Google Flow clips, still images, and background music using
  `storyboard.json`, or when running `storyforge` (`setup`, `init`, `analyze`,
  `validate`, `render`, `shorts`).
---

# Leonardo StoryForge — Headless Production Skill

Use this skill to produce complete **16:9 documentary episodes** and **native 9:16 YouTube Shorts** via the cross-platform `storyforge` CLI on Windows, macOS, or Linux.

Both the desktop app (**Leonardo StoryForge**) and the headless CLI (`storyforge`) share the exact same `storyboard.json` contract.

---

## Step 0: Pre-Check (`storyforge` & Tooling Setup)

Run a quick check before doing anything else:

```bash
storyforge --version
storyforge setup --json
```

- **If `storyforge` is missing:** stop and give the user the install command for their OS:
  - **From source (Rust/Cargo):** `cargo install --git https://github.com/samstone86/Leonardo-StoryForge.git storyforge-cli`
  - **Prebuilt binaries (Windows / macOS):** Download `storyforge-windows-x64.exe`, `storyforge-macos-arm64`, or `storyforge-macos-x64` from https://github.com/samstone86/Leonardo-StoryForge/releases/latest and add it to `PATH` as `storyforge`.
  - **Desktop app:** The **Leonardo StoryForge** Desktop installer bundles `whisper-cli` out-of-the-box (MIT-licensed, static single binary — Metal GPU on Apple Silicon, AVX2 CPU on Windows; GGML models are downloaded on demand and shared with the CLI).
- **If `whisper_cli` or a GGML model (`tiny` / `base` / `small`) is missing in `storyforge setup --json`:** run the 1-command headless setup before `analyze`:

```bash
storyforge setup --model base --install-whisper --json
```

- This downloads the prebuilt static `whisper-cli` binary (from `samstone86/leonardo-core` `whisper-v1.9.6`) into the local StoryForge `bin/` directory and downloads the requested GGML model (`tiny` / `base` / `small`) into the shared `whisper-models/` directory (shared across StoryForge, PreCut, and `leonardo/whisper-models`).
- **Custom binary override:** Set `STORYFORGE_WHISPER_CLI=/path/to/whisper-cli` (or shared `LEONARDO_WHISPER_CLI`) to point both the CLI and Desktop app at a specific `whisper-cli` executable.
- Also ensure `ffmpeg` and `ffprobe` (strictly LGPL) are available on `PATH` (check `ffmpeg` / `ffprobe` in `storyforge setup --json`).

Always pass **`--json`** to every `storyforge` command so output is deterministic and machine-readable.

---

## Step 1: Inspect Episode Folder & Initialize

1. Inspect the target episode folder (`assets/`, existing `storyboard.json`, existing `transcript.json`, available audio/video/image files).
2. If no `storyboard.json` exists yet, initialize the episode folder:

```bash
storyforge init <episode-dir> --title "<Episode Title>" --json
```

Creates `<episode-dir>/assets/`, `build/`, `output/`, and a starter `storyboard.json`.

- **Path convention (cross-platform):** Always write paths in `storyboard.json` relative to `<episode-dir>` using **forward slashes** (e.g. `assets/voiceover.mp3`, `assets/flow_rome.mp4`).

---

## Step 2: Analyze Voiceover (`whisper.cpp`)

If `transcript.json` does not exist yet (or the voiceover changed), run:

```bash
storyforge analyze \
  --voiceover <episode-dir>/assets/<voiceover-file> \
  --out <episode-dir>/transcript.json \
  --model base \
  --language auto \
  --min-pause-sec 1.2 \
  --json
```

- `--model`: accepts `tiny`, `base`, `small`, or a direct path to a `.bin` GGML model file (falls back to `STORYFORGE_WHISPER_MODEL` / `LEONARDO_WHISPER_MODEL` env vars and standard shared AppData `whisper-models/` directories). If `whisper-cli` or the model is not installed yet, run `storyforge setup --model base --install-whisper --json` (or override the binary path via `STORYFORGE_WHISPER_CLI` / `LEONARDO_WHISPER_CLI`).
- `--language`: set explicitly (`de`, `en`, etc.) when the language is known for higher accuracy; otherwise use `auto`.
- Output includes:
  - `duration_sec`: master duration of the episode.
  - `chapter_pauses[]`: `{ start_sec, end_sec, duration_sec, suggested_anchor_sec }` — natural editorial cut points.
  - `segments[]`: speech segments with word-level timestamps (`words[]`) used for karaoke subtitles and auto-ducking.
  - Sibling `.srt` and `.ass` subtitle files written alongside `transcript.json`.

---

## Step 3: Author `storyboard.json` (Editorial & Technical Rules)

Read `transcript.json` and map the user's available visual assets (`assets/`) into `segments[]` and `shorts[]`.

### Editorial Best Practices
1. **Voiceover is master:** The sum of all segment durations MUST match `transcript.duration_sec` within **`±0.5 s`** (unless `auto_fit_last: true` is explicitly desired).
2. **Cut on chapter pauses:** Align segment boundaries to `chapter_pauses[].suggested_anchor_sec` or sentence ends whenever possible.
3. **Visual rhythm & variety:**
   - Alternate between `clip` (Google Flow / video) and `image` (still) segments where assets allow.
   - Alternate Ken Burns `zoom` directions (`"in"` → `"out"` → `"in"`) across consecutive still images so motion feels natural rather than repetitive.
   - For short AI video clips (e.g. 4–5 s Google Flow clips), use `speed: 0.5` (cinematic slow-motion) or `loop: true` with an explicit `duration_sec`.
   - Keep `mute: true` on video clips by default so only the voiceover and auto-ducked background music play.
4. **Propose 9:16 YouTube Shorts (`shorts[]`):**
   - Pick 1–3 self-contained, high-hook moments from `transcript.json` (**20–55 s** each).
   - Start and end cleanly on sentence/pause boundaries (`0.0 <= start_sec < end_sec <= duration_sec`).
   - Use short, URL-safe unique names (`short-01-hook`, `short-02-climax`).
   - Default `subtitles.style` is `"karaoke"` (2–4 word chunks with active-word highlight); use `"classic"` if the user prefers clean centered captions without word highlighting.

### `storyboard.json` Schema Reference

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
      "label": "Opening Scene"
    },
    {
      "id": "seg-002",
      "type": "image",
      "path": "assets/still.png",
      "duration_sec": 8.0,
      "zoom": "in",
      "label": "Key Illustration"
    }
  ],
  "shorts": [
    {
      "name": "short-01-hook",
      "start_sec": 0.0,
      "end_sec": 30.0,
      "subtitle_style": null
    }
  ]
}
```

> If no background music file is present, set `"music": { "path": "", "enabled": false, ... }`.

---

## Step 4: Self-Healing Validation Loop

Always validate before rendering:

```bash
storyforge validate --storyboard <episode-dir>/storyboard.json --json
```

### Exit Codes & Auto-Repair
- **Exit `0` (`valid: true`):** Ready for review / rendering.
- **Exit `2` (`valid: false`):** Read `issues[]`, `voiceover_sec`, `segments_total_sec`, and `delta_sec`:
  - **`DURATION_MISMATCH`:** `delta_sec = segments_total_sec - voiceover_sec`. Subtract `delta_sec` across one or more flexible segments (typically still images or looped clips, never making any segment `<= 0.5 s`), save `storyboard.json`, and re-run `validate`.
  - **Missing file / invalid range / duplicate short name:** Fix the exact `field` reported in `issues[]` and re-run `validate`.
  - Repeat until exit code is `0` (max 3 repair passes before reporting an unresolvable missing asset to the user).
- **Exit `1`:** Runtime, JSON parse, or missing-tool (`ffprobe`) error — inspect the JSON error message and fix or report.

---

## Step 5: Smart Approval Gate (Before Rendering)

Once `validate` exits `0`:
- **Default behavior:** Show a compact summary table to the user and wait for a quick confirmation ("Go") before running `render` / `shorts`:
  - Total duration (`voiceover_sec`, `delta_sec`), music status, encoder mode.
  - Compact scene list (`#`, `type`, `duration`, `effect`, `label`).
  - Proposed 9:16 Shorts (`name`, `start_sec`–`end_sec`, duration, opening quote/hook, subtitle style).
- **Skip the pause** when the user explicitly asked to run straight through (e.g. *"direkt durchrendern"*, *"render everything automatically"*, *"run end-to-end"*).

---

## Step 6: Render 16:9 Main Video & 9:16 Shorts

### 16:9 Main Video
```bash
storyforge render --storyboard <episode-dir>/storyboard.json --json
```
Optional flags:
- `--nvenc`: Prefer NVIDIA NVENC (`h264_nvenc`) strictly-LGPL hardware encoder (omit by default so `leonardo-core` picks the best available LGPL encoder for the host OS: `h264_nvenc` / `h264_mf` / `h264_videotoolbox` / `libopenh264` / `mpeg4`; pass `--nvenc` when the user asks for NVENC or is on an NVIDIA GPU).
- `--no-cache`: Ignore cached segment MP4s in `build/` and re-encode every segment.
- `--burn-subtitles`: Burn `.ass` subtitles directly into the 16:9 video instead of the fast `-c:v copy` mux + sidecar `.srt`.
- `--out <path>`: Custom output MP4 path.

### 9:16 YouTube Shorts
```bash
storyforge shorts --storyboard <episode-dir>/storyboard.json --json
```
Optional flags:
- `--nvenc`: Prefer NVIDIA NVENC (`h264_nvenc`).
- `--only <name>`: Render only one specific short from `shorts[]`.
- `--out-dir <dir>`: Custom output directory (defaults to `<episode-dir>/output/shorts/`).

### Final Report
Report cleanly to the user:
- 16:9 output path, sidecar `.srt` path (if generated), duration, encoder used, and `segments_rendered` vs. `segments_cached`.
- List of rendered 9:16 Shorts (`name`, path, duration).
- Note that iterating on a single segment is fast because unchanged segments are reused from `build/` via SHA-256 hash caching.

---

## Guardrails & Constraints
- **Strictly LGPL:** Never suggest or pass GPL encoders (`libx264`, `libx265`). `storyforge` enforces strictly-LGPL encoders automatically via `leonardo-core`.
- **Never delete user source media** in `assets/`. Only modify `storyboard.json` (and let `storyforge` manage `build/` and `output/`).
- **Desktop handoff:** Remind the user when helpful that the exact same episode folder can be opened directly in the **Leonardo StoryForge** desktop app for live visual preview and manual tweaking.
