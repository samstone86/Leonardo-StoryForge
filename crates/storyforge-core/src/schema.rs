//! Storyboard, transcript analysis, validation, and render result domain types.
//!
//! All StoryForge domain structs serialize using `snake_case` JSON fields matching `AGENTS.md`,
//! while embedded `leonardo_core::models::TranscriptSegment` entries preserve their `camelCase`
//! representation.

use std::fs;
use std::path::{Path, PathBuf};

use leonardo_core::fs_util::atomic_write;
use leonardo_core::models::{MusicRules, TranscriptSegment};
use leonardo_core::render::KenBurnsMode;
use serde::{Deserialize, Deserializer, Serialize};

use crate::error::{Result, StoryforgeError};

/// Current `storyboard.json` schema version.
pub const STORYBOARD_SCHEMA_VERSION: u32 = 1;

fn deserialize_null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

const fn default_schema_version() -> u32 {
    STORYBOARD_SCHEMA_VERSION
}

const fn default_fps() -> u32 {
    30
}

const fn default_true() -> bool {
    true
}

const fn default_speed() -> f32 {
    1.0
}

const fn default_clip_audio_gain_db() -> f32 {
    -12.0
}

const fn default_music_gain_db() -> f32 {
    -14.0
}

const fn default_music_fade_in_sec() -> f64 {
    1.5
}

const fn default_music_fade_out_sec() -> f64 {
    2.5
}

const fn default_music_crossfade_sec() -> f64 {
    2.0
}

const fn default_duck_db() -> f32 {
    -12.0
}

const fn default_lead_in_sec() -> f64 {
    0.25
}

const fn default_tail_out_sec() -> f64 {
    0.45
}

const fn default_ramp_sec() -> f64 {
    0.3
}

const fn default_min_gap_bridge_sec() -> f64 {
    1.2
}

const fn default_words_per_chunk() -> usize {
    3
}

fn default_font_name() -> String {
    "Montserrat".to_string()
}

const fn default_font_size() -> u32 {
    72
}

fn default_primary_color() -> String {
    "#FFFFFF".to_string()
}

fn default_highlight_color() -> String {
    "#FACC15".to_string()
}

fn default_outline_color() -> String {
    "#000000".to_string()
}

const fn default_outline_width() -> u32 {
    4
}

const fn default_margin_bottom() -> u32 {
    320
}

/// Output pixel resolution for the main 16:9 render.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    /// Width in pixels (must be positive and even).
    pub width: u32,
    /// Height in pixels (must be positive and even).
    pub height: u32,
}

impl Default for Resolution {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
        }
    }
}

/// Voiceover master audio configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceoverConfig {
    /// Relative (to storyboard directory) or absolute path to the master voiceover audio file.
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub path: String,
    /// Voiceover volume gain trim in dB (default `0.0`).
    #[serde(default)]
    pub gain_db: f32,
    /// Optional relative or absolute path to `transcript.json`.
    #[serde(default)]
    pub transcript_path: Option<String>,
}

impl Default for VoiceoverConfig {
    fn default() -> Self {
        Self {
            path: "assets/voiceover.mp3".to_string(),
            gain_db: 0.0,
            transcript_path: Some("transcript.json".to_string()),
        }
    }
}

/// Speech-aware music ducking settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DuckingConfig {
    /// Whether automatic ducking under speech is enabled.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Target attenuation in dB while speech is active (e.g. `-12.0`).
    #[serde(default = "default_duck_db")]
    pub duck_db: f32,
    /// Seconds before speech starts to begin ducking.
    #[serde(default = "default_lead_in_sec")]
    pub lead_in_sec: f64,
    /// Seconds after speech ends to remain ducked.
    #[serde(default = "default_tail_out_sec")]
    pub tail_out_sec: f64,
    /// Smooth ramp duration in seconds for ducking down and up.
    #[serde(default = "default_ramp_sec")]
    pub ramp_sec: f64,
    /// Maximum pause between speech segments to bridge without raising volume.
    #[serde(default = "default_min_gap_bridge_sec")]
    pub min_gap_bridge_sec: f64,
}

impl Default for DuckingConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            duck_db: default_duck_db(),
            lead_in_sec: default_lead_in_sec(),
            tail_out_sec: default_tail_out_sec(),
            ramp_sec: default_ramp_sec(),
            min_gap_bridge_sec: default_min_gap_bridge_sec(),
        }
    }
}

/// Background music track and fade/ducking configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusicConfig {
    /// Relative or absolute path to the background music audio file.
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub path: String,
    /// Whether background music is included in the mix.
    #[serde(default)]
    pub enabled: bool,
    /// Base background music gain in dB (default `-14.0`).
    #[serde(default = "default_music_gain_db")]
    pub gain_db: f32,
    /// Fade-in duration at timeline start in seconds.
    #[serde(default = "default_music_fade_in_sec")]
    pub fade_in_sec: f64,
    /// Fade-out duration at timeline end in seconds.
    #[serde(default = "default_music_fade_out_sec")]
    pub fade_out_sec: f64,
    /// Crossfade duration between looped iterations in seconds.
    #[serde(default = "default_music_crossfade_sec")]
    pub crossfade_sec: f64,
    /// Speech-aware ducking settings.
    #[serde(default)]
    pub ducking: DuckingConfig,
}

impl Default for MusicConfig {
    fn default() -> Self {
        Self {
            path: "assets/background.mp3".to_string(),
            enabled: false,
            gain_db: default_music_gain_db(),
            fade_in_sec: default_music_fade_in_sec(),
            fade_out_sec: default_music_fade_out_sec(),
            crossfade_sec: default_music_crossfade_sec(),
            ducking: DuckingConfig::default(),
        }
    }
}

impl MusicConfig {
    /// Converts this StoryForge [`MusicConfig`] into [`leonardo_core::models::MusicRules`].
    pub fn to_music_rules(&self) -> MusicRules {
        MusicRules {
            enabled: self.enabled,
            fade_in_secs: self.fade_in_sec,
            fade_out_secs: self.fade_out_sec,
            crossfade_secs: self.crossfade_sec,
            ducking_enabled: self.ducking.enabled,
            duck_db: self.ducking.duck_db,
            duck_lead_in_secs: self.ducking.lead_in_sec,
            duck_hold_out_secs: self.ducking.tail_out_sec,
            duck_ramp_secs: self.ducking.ramp_sec,
            gap_bridge_secs: self.ducking.min_gap_bridge_sec,
            non_speech_clip_gain_db: 0.0,
        }
    }
}

/// Subtitle visual style mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleStyle {
    /// 2–4 word chunks highlighting the active spoken word from Whisper timestamps.
    #[default]
    Karaoke,
    /// Clean centered chunk/segment subtitles without active-word highlighting.
    Classic,
}

/// Subtitle appearance and burn-in configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleConfig {
    /// Default subtitle rendering mode (`"karaoke"` or `"classic"`).
    #[serde(default)]
    pub style: SubtitleStyle,
    /// Target number of words per karaoke/classic chunk (clamped to `2..=4` when rendering).
    #[serde(default = "default_words_per_chunk")]
    pub words_per_chunk: usize,
    /// ASS font family name.
    #[serde(default = "default_font_name")]
    pub font_name: String,
    /// ASS font size in virtual script coordinates (`PlayResY = 1920` for 9:16).
    #[serde(default = "default_font_size")]
    pub font_size: u32,
    /// Primary text hex color (`#RRGGBB`).
    #[serde(default = "default_primary_color")]
    pub primary_color: String,
    /// Active-word highlight hex color (`#RRGGBB`) used in `"karaoke"` mode.
    #[serde(default = "default_highlight_color")]
    pub highlight_color: String,
    /// Outline hex color (`#RRGGBB`).
    #[serde(default = "default_outline_color")]
    pub outline_color: String,
    /// Outline stroke thickness in pixels.
    #[serde(default = "default_outline_width")]
    pub outline_width: u32,
    /// Vertical bottom margin in script pixels (`MarginV`).
    #[serde(default = "default_margin_bottom")]
    pub margin_bottom: u32,
    /// If `true`, burn `.ass` subtitles directly into the 16:9 main video render.
    #[serde(default)]
    pub burn_in_16x9: bool,
}

impl Default for SubtitleConfig {
    fn default() -> Self {
        Self {
            style: SubtitleStyle::Karaoke,
            words_per_chunk: default_words_per_chunk(),
            font_name: default_font_name(),
            font_size: default_font_size(),
            primary_color: default_primary_color(),
            highlight_color: default_highlight_color(),
            outline_color: default_outline_color(),
            outline_width: default_outline_width(),
            margin_bottom: default_margin_bottom(),
            burn_in_16x9: false,
        }
    }
}

/// Ken Burns camera zoom direction for still image segments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KenBurnsZoom {
    /// Slow smooth zoom-in.
    In,
    /// Slow smooth zoom-out.
    Out,
    /// Static still image.
    #[default]
    None,
}

impl From<KenBurnsZoom> for KenBurnsMode {
    fn from(value: KenBurnsZoom) -> Self {
        match value {
            KenBurnsZoom::In => Self::ZoomIn,
            KenBurnsZoom::Out => Self::ZoomOut,
            KenBurnsZoom::None => Self::None,
        }
    }
}

/// Visual timeline segment inside [`Storyboard::segments`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Segment {
    /// Video clip segment (e.g. AI-generated Flow clip or stock footage).
    Clip {
        /// Unique segment identifier (e.g. `"seg-001"`).
        id: String,
        /// Relative or absolute path to the video file.
        path: String,
        /// Trim in-point in seconds within the source clip (default `0.0`).
        #[serde(default)]
        in_sec: f64,
        /// Optional trim out-point in seconds within the source clip.
        #[serde(default)]
        out_sec: Option<f64>,
        /// Optional explicit target timeline duration in seconds (required when `loop: true`).
        #[serde(default)]
        duration_sec: Option<f64>,
        /// Playback speed multiplier (`> 0.0`; e.g. `0.5` for 2x slow motion).
        #[serde(default = "default_speed")]
        speed: f32,
        /// If `true`, seamlessly loop the clip to fill `duration_sec`.
        #[serde(default, rename = "loop")]
        loop_clip: bool,
        /// If `true`, mute the clip's embedded audio stream (default `true`).
        #[serde(default = "default_true")]
        mute: bool,
        /// Relative audio gain in dB when `mute` is `false`.
        #[serde(default = "default_clip_audio_gain_db")]
        audio_gain_db: f32,
        /// Optional human-readable label.
        #[serde(default, deserialize_with = "deserialize_null_default")]
        label: String,
    },
    /// Still image segment with optional Ken Burns zoom.
    Image {
        /// Unique segment identifier (e.g. `"seg-002"`).
        id: String,
        /// Relative or absolute path to the image file.
        path: String,
        /// Display duration on the timeline in seconds (`> 0.0`).
        duration_sec: f64,
        /// Optional Ken Burns zoom animation (`"in" | "out" | "none"`).
        #[serde(default)]
        zoom: KenBurnsZoom,
        /// Optional human-readable label.
        #[serde(default, deserialize_with = "deserialize_null_default")]
        label: String,
    },
}

impl Segment {
    /// Returns the segment identifier.
    pub fn id(&self) -> &str {
        match self {
            Self::Clip { id, .. } | Self::Image { id, .. } => id,
        }
    }

    /// Returns the raw relative or absolute media path string.
    pub fn path(&self) -> &str {
        match self {
            Self::Clip { path, .. } | Self::Image { path, .. } => path,
        }
    }

    /// Returns the human-readable segment label.
    pub fn label(&self) -> &str {
        match self {
            Self::Clip { label, .. } | Self::Image { label, .. } => label,
        }
    }

    /// Resolves the effective timeline duration of this segment given an optional probed
    /// source duration (for video clips whose `duration_sec` and `out_sec` are omitted).
    pub fn effective_duration_sec(&self, probed_source_duration_sec: Option<f64>) -> Option<f64> {
        match self {
            Self::Image { duration_sec, .. } => {
                if duration_sec.is_finite() && *duration_sec > 0.0 {
                    Some(*duration_sec)
                } else {
                    None
                }
            }
            Self::Clip {
                in_sec,
                out_sec,
                duration_sec,
                speed,
                loop_clip,
                ..
            } => {
                if !speed.is_finite() || *speed <= 0.0 || !in_sec.is_finite() || *in_sec < 0.0 {
                    return None;
                }
                if let Some(dur) = duration_sec {
                    return (dur.is_finite() && *dur > 0.0).then_some(*dur);
                }
                if *loop_clip {
                    return None;
                }
                let effective_out = out_sec.or(probed_source_duration_sec)?;
                if !effective_out.is_finite() || effective_out <= *in_sec {
                    return None;
                }
                Some((effective_out - in_sec) / f64::from(*speed))
            }
        }
    }
}

/// 9:16 YouTube Short slice definition within the master episode timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortSpec {
    /// Unique short identifier used for output filename (`output/shorts/<safe_name>.mp4`).
    pub name: String,
    /// Slice start timestamp on the episode timeline in seconds.
    pub start_sec: f64,
    /// Slice end timestamp on the episode timeline in seconds.
    pub end_sec: f64,
    /// Optional per-short subtitle style override (`None` inherits `storyboard.subtitles.style`).
    #[serde(default)]
    pub subtitle_style: Option<SubtitleStyle>,
}

/// Complete declarative StoryForge episode storyboard (`storyboard.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Storyboard {
    /// Schema version (currently `1`).
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Human-readable episode title.
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub title: String,
    /// Target video frame rate (e.g. `30`).
    #[serde(default = "default_fps")]
    pub fps: u32,
    /// Target main-video resolution (default `1920x1080`).
    #[serde(default)]
    pub resolution: Resolution,
    /// When `true`, automatically adjusts the final segment's duration to match voiceover length.
    #[serde(default)]
    pub auto_fit_last: bool,
    /// Voiceover master audio configuration.
    #[serde(default)]
    pub voiceover: VoiceoverConfig,
    /// Background music and ducking configuration.
    #[serde(default)]
    pub music: MusicConfig,
    /// Subtitle styling and 16:9 burn-in configuration.
    #[serde(default)]
    pub subtitles: SubtitleConfig,
    /// Ordered visual segments covering the episode timeline.
    #[serde(default)]
    pub segments: Vec<Segment>,
    /// Optional 9:16 Shorts definitions derived from this storyboard.
    #[serde(default)]
    pub shorts: Vec<ShortSpec>,
}

impl Default for Storyboard {
    fn default() -> Self {
        Self {
            schema_version: STORYBOARD_SCHEMA_VERSION,
            title: "Untitled Episode".to_string(),
            fps: default_fps(),
            resolution: Resolution::default(),
            auto_fit_last: false,
            voiceover: VoiceoverConfig::default(),
            music: MusicConfig::default(),
            subtitles: SubtitleConfig::default(),
            segments: Vec::new(),
            shorts: Vec::new(),
        }
    }
}

/// Significant silence gap detected in the voiceover transcript (useful as chapter/scene anchor).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChapterPause {
    /// Start timestamp of the silence gap in seconds.
    pub start_sec: f64,
    /// End timestamp of the silence gap in seconds.
    pub end_sec: f64,
    /// Duration of the silence gap in seconds.
    pub duration_sec: f64,
    /// Midpoint timestamp suggested as a clean cut or chapter anchor.
    pub suggested_anchor_sec: f64,
}

/// Complete voiceover transcription and chapter-pause analysis (`transcript.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptAnalysis {
    /// Path to the analyzed voiceover file.
    pub voiceover_path: String,
    /// Probed voiceover duration in seconds.
    pub duration_sec: f64,
    /// Detected or configured ISO language code (e.g. `"de"`, `"en"`).
    pub language: String,
    /// Whisper model name or size used (e.g. `"base"`).
    pub model: String,
    /// Path to the generated `.srt` subtitle file, if written.
    #[serde(default)]
    pub srt_path: Option<String>,
    /// Path to the generated `.ass` subtitle file, if written.
    #[serde(default)]
    pub ass_path: Option<String>,
    /// Detected chapter pauses (`>= min_pause_sec`) between spoken segments.
    #[serde(default)]
    pub chapter_pauses: Vec<ChapterPause>,
    /// Ordered Whisper speech segments with word-level timestamps (`camelCase` from `leonardo-core`).
    #[serde(default)]
    pub segments: Vec<TranscriptSegment>,
}

/// Single structured validation finding emitted by [`crate::validate::validate_storyboard`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    /// Machine-readable issue code (e.g. `"DURATION_MISMATCH"`, `"MISSING_FILE"`).
    pub code: String,
    /// Severity level (`"error"` or `"warning"`).
    pub severity: String,
    /// Human-readable explanation of the issue.
    pub message: String,
    /// Optional JSON field path where the issue occurred (e.g. `"segments[0].path"`).
    #[serde(default)]
    pub field: Option<String>,
}

/// Result of validating a `storyboard.json` file against schema, files, and voiceover duration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidationReport {
    /// `true` when zero `"error"` issues were detected.
    pub valid: bool,
    /// Probed master voiceover duration in seconds (when `ffprobe` was available and succeeded).
    #[serde(default)]
    pub voiceover_sec: Option<f64>,
    /// Sum of resolved segment durations in seconds.
    pub segments_total_sec: f64,
    /// Signed difference `segments_total_sec - voiceover_sec` in seconds, if voiceover was probed.
    #[serde(default)]
    pub delta_sec: Option<f64>,
    /// All structured errors and warnings discovered during validation.
    #[serde(default)]
    pub issues: Vec<ValidationIssue>,
}

/// Live progress event emitted by long-running StoryForge jobs (render, shorts, analyze).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobProgressUpdate {
    /// Job category (`"render"`, `"shorts"`, `"analyze"`).
    pub job_type: String,
    /// Current pipeline phase (e.g. `"segment"`, `"concat"`, `"mux"`, `"short"`, `"done"`, `"cancelled"`).
    pub phase: String,
    /// Overall completion percentage in `0.0..=100.0`.
    pub percent: f32,
    /// 1-based or 0-based completed/active step counter.
    pub current_step: usize,
    /// Total number of steps in this job.
    pub total_steps: usize,
    /// Human-readable name/id of the active segment or short, if any.
    #[serde(default)]
    pub current_item: Option<String>,
    /// Whether the job was cancelled.
    pub cancelled: bool,
}

/// Summary returned after rendering the main 16:9 episode video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderSummary {
    /// Final output MP4 file path.
    pub output_path: PathBuf,
    /// Sidecar `.srt` subtitle path when written (non-burned-in renders with transcript).
    #[serde(default)]
    pub srt_path: Option<PathBuf>,
    /// Strictly-LGPL FFmpeg video encoder used (e.g. `"h264_nvenc"`, `"h264_mf"`, `"libopenh264"`).
    pub encoder_used: String,
    /// Total rendered timeline duration in seconds.
    pub duration_secs: f64,
    /// Number of segments freshly encoded during this run.
    pub segments_rendered: usize,
    /// Number of segments reused from the SHA-256 segment cache.
    pub segments_cached: usize,
}

/// Summary for a single rendered 9:16 YouTube Short.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortOutput {
    /// Short name from [`ShortSpec::name`].
    pub name: String,
    /// Final output 9:16 MP4 path.
    pub output_path: PathBuf,
    /// Strictly-LGPL FFmpeg video encoder used.
    pub encoder_used: String,
    /// Rendered short duration in seconds.
    pub duration_secs: f64,
}

/// Aggregate summary returned after rendering one or more 9:16 Shorts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortsRenderSummary {
    /// Rendered short outputs in order.
    pub outputs: Vec<ShortOutput>,
}

/// Resolves a storyboard-relative or absolute path string against `base_dir`.
pub fn resolve_storyboard_path(base_dir: &Path, raw: &str) -> PathBuf {
    let candidate = Path::new(raw);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base_dir.join(candidate)
    }
}

/// Returns the parent directory containing `storyboard_path`, defaulting to `.` if none.
pub fn storyboard_base_dir(storyboard_path: &Path) -> PathBuf {
    match storyboard_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Loads and deserializes a [`Storyboard`] from disk.
pub fn load_storyboard(path: &Path) -> Result<Storyboard> {
    let content = fs::read_to_string(path).map_err(|err| StoryforgeError::io(path, err))?;
    serde_json::from_str(&content)
        .map_err(|err| StoryforgeError::json(format!("parsing '{}'", path.display()), err))
}

/// Serializes and atomically writes a [`Storyboard`] as pretty-printed JSON.
pub fn save_storyboard(path: &Path, storyboard: &Storyboard) -> Result<()> {
    let mut json = serde_json::to_string_pretty(storyboard)
        .map_err(|err| StoryforgeError::json(format!("serializing '{}'", path.display()), err))?;
    json.push('\n');
    atomic_write(path, json.as_bytes())?;
    Ok(())
}

/// Loads and deserializes a [`TranscriptAnalysis`] from disk.
pub fn load_transcript_analysis(path: &Path) -> Result<TranscriptAnalysis> {
    let content = fs::read_to_string(path).map_err(|err| StoryforgeError::io(path, err))?;
    serde_json::from_str(&content)
        .map_err(|err| StoryforgeError::json(format!("parsing '{}'", path.display()), err))
}

/// Serializes and atomically writes a [`TranscriptAnalysis`] as pretty-printed JSON.
pub fn save_transcript_analysis(path: &Path, analysis: &TranscriptAnalysis) -> Result<()> {
    let mut json = serde_json::to_string_pretty(analysis)
        .map_err(|err| StoryforgeError::json(format!("serializing '{}'", path.display()), err))?;
    json.push('\n');
    atomic_write(path, json.as_bytes())?;
    Ok(())
}

/// Produces a filesystem-safe lowercase slug from an arbitrary title or name.
pub fn slugify(input: &str) -> String {
    let mut slug = String::with_capacity(input.len());
    let mut prev_dash = false;
    for ch in input.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_end_matches('-').to_string();
    if trimmed.is_empty() {
        "episode".to_string()
    } else {
        trimmed
    }
}

/// Sanitizes an identifier for safe use in filenames (`[a-zA-Z0-9_-]`).
pub fn sanitize_filename_part(input: &str) -> String {
    let sanitized: String = input
        .trim()
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "item".to_string()
    } else {
        sanitized
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storyboard_round_trips_agents_md_schema_verbatim() {
        let json = r##"{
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
        }"##;

        let sb: Storyboard = serde_json::from_str(json).expect("deserialize AGENTS.md storyboard");
        assert_eq!(sb.schema_version, 1);
        assert_eq!(sb.title, "Episode Title");
        assert_eq!(sb.fps, 30);
        assert_eq!(sb.resolution.width, 1920);
        assert_eq!(sb.resolution.height, 1080);
        assert_eq!(sb.subtitles.style, SubtitleStyle::Karaoke);
        assert_eq!(sb.segments.len(), 2);
        assert_eq!(sb.shorts.len(), 1);

        let reserialized = serde_json::to_string(&sb).expect("reserialize storyboard");
        assert!(reserialized.contains("\"type\":\"clip\""));
        assert!(reserialized.contains("\"type\":\"image\""));
        assert!(reserialized.contains("\"loop\":false"));
        assert!(reserialized.contains("\"zoom\":\"in\""));
        assert!(reserialized.contains("\"style\":\"karaoke\""));

        let decoded: Storyboard = serde_json::from_str(&reserialized).expect("round-trip decode");
        assert_eq!(decoded, sb);
    }

    #[test]
    fn slugify_and_sanitize_handle_unicode_and_symbols() {
        assert_eq!(slugify("Rom 476 n. Chr."), "rom-476-n-chr");
        assert_eq!(slugify("   !!!  "), "episode");
        assert_eq!(
            sanitize_filename_part("short 01 / hook!"),
            "short_01___hook_"
        );
    }

    #[test]
    fn segment_effective_duration_handles_speed_loop_and_probed_fallback() {
        let clip_explicit = Segment::Clip {
            id: "c1".to_string(),
            path: "a.mp4".to_string(),
            in_sec: 1.0,
            out_sec: Some(5.0),
            duration_sec: Some(10.0),
            speed: 0.5,
            loop_clip: false,
            mute: true,
            audio_gain_db: -12.0,
            label: String::new(),
        };
        assert_eq!(clip_explicit.effective_duration_sec(Some(6.0)), Some(10.0));

        let clip_slowmo = Segment::Clip {
            id: "c2".to_string(),
            path: "a.mp4".to_string(),
            in_sec: 1.0,
            out_sec: None,
            duration_sec: None,
            speed: 0.5,
            loop_clip: false,
            mute: true,
            audio_gain_db: -12.0,
            label: String::new(),
        };
        assert_eq!(clip_slowmo.effective_duration_sec(Some(6.0)), Some(10.0));

        let loop_missing_dur = Segment::Clip {
            id: "c3".to_string(),
            path: "a.mp4".to_string(),
            in_sec: 0.0,
            out_sec: Some(5.0),
            duration_sec: None,
            speed: 1.0,
            loop_clip: true,
            mute: true,
            audio_gain_db: -12.0,
            label: String::new(),
        };
        assert_eq!(loop_missing_dur.effective_duration_sec(Some(5.0)), None);
    }
}
