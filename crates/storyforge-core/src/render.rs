//! 16:9 segment-cached FFmpeg rendering pipeline with lossless concat, audio mix, and muxing.
//!
//! Strictly LGPL encoders only via [`leonardo_core::encoder`] (`h264_nvenc`, `h264_mf`,
//! `h264_videotoolbox`, `libopenh264`, `mpeg4`). GPL encoders such as `libx264` or `libx265`
//! are never emitted.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::UNIX_EPOCH;

use leonardo_core::audio_mix::{compute_music_ducking, plan_music_sequence_looped, SpeechInterval};
use leonardo_core::encoder::{
    encoder_args, probe_available_encoders, select_lgpl_video_encoder_with_preference,
    LgplVideoEncoder,
};
use leonardo_core::fs_util::atomic_write;
use leonardo_core::models::{ClipTranscript, MusicTrack, WhisperModelSize};
use leonardo_core::probe::{probe_audio_duration_with_tools, probe_media_with_tools};
use leonardo_core::render::{
    build_atempo_filters, build_ducking_volume_expr, escape_ffmpeg_filter_path,
};
use leonardo_core::whisper::{export_srt_to_file, SrtClipPlacement};
use leonardo_core::ToolPaths;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{Result, StoryforgeError};
use crate::schema::{
    load_storyboard, load_transcript_analysis, resolve_storyboard_path, sanitize_filename_part,
    slugify, storyboard_base_dir, JobProgressUpdate, KenBurnsZoom, RenderSummary, Segment,
    Storyboard, TranscriptAnalysis,
};
use crate::subtitles::write_ass_subtitles;
use crate::validate::validate_storyboard_loaded;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Default video bitrate in kbps for 16:9 segment & burn-in encoding.
const MAIN_VIDEO_BITRATE_KBPS: u32 = 8000;

/// Default AAC audio bitrate in kbps for final mux.
const MAIN_AUDIO_BITRATE_KBPS: u32 = 192;

/// Output audio sample rate in Hz.
const MAIN_AUDIO_SAMPLE_RATE_HZ: u32 = 48_000;

/// Consistent MP4 timescale across cached segments so `-f concat -c copy` stays drift-free.
const SEGMENT_VIDEO_TIMESCALE: u32 = 90_000;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Options controlling the 16:9 main episode render pipeline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenderMainOptions {
    /// Prefer NVIDIA NVENC (`h264_nvenc`) when available.
    pub use_nvenc: bool,
    /// Ignore cached segment MP4s in `build/` and re-encode every segment.
    pub no_cache: bool,
    /// Force `.ass` subtitle burn-in into the 16:9 video even if `subtitles.burn_in_16x9` is `false`.
    pub burn_subtitles: bool,
    /// Optional explicit output MP4 path (defaults to `output/<slug>_16x9.mp4`).
    pub output_override: Option<PathBuf>,
}

/// On-disk SHA-256 segment cache manifest stored at `build/manifest.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentManifest {
    /// Schema version for cache compatibility.
    pub version: u32,
    /// Map of cached segment filename (`seg_000_id.mp4`) to its SHA-256 hex digest.
    #[serde(default)]
    pub entries: HashMap<String, String>,
}

/// Resolved timeline segment with concrete source paths, effective duration, and timeline span.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ResolvedSegment {
    pub id: String,
    pub timeline_start_sec: f64,
    pub duration_sec: f64,
    pub kind: ResolvedSegmentKind,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ResolvedSegmentKind {
    Clip {
        source_path: PathBuf,
        in_sec: f64,
        out_sec: f64,
        speed: f32,
        loop_clip: bool,
        mute: bool,
        audio_gain_db: f32,
        has_audio: bool,
    },
    Image {
        source_path: PathBuf,
        zoom: KenBurnsZoom,
    },
}

/// Renders the main 16:9 episode video:
/// 1. Validates storyboard & resolves effective segment durations (applying `auto_fit_last`).
/// 2. Selects a strictly-LGPL encoder via [`leonardo_core::encoder`].
/// 3. Computes SHA-256 hashes per segment against `build/manifest.json` and renders only stale
///    video-only MP4 segments into `build/`.
/// 4. Concatenates cached segments losslessly via `ffmpeg -f concat -safe 0 -c copy`.
/// 5. Mixes master voiceover (unducked), looped/ducked background music, and optional unmuted clip
///    audio, muxing into `output/<slug>_16x9.mp4` (with `-c:v copy` + sidecar `.srt` by default,
///    or `.ass` burn-in when requested).
pub fn render_main_video<F>(
    tools: &ToolPaths,
    storyboard_path: &Path,
    options: &RenderMainOptions,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<RenderSummary>
where
    F: FnMut(JobProgressUpdate),
{
    if cancel.load(Ordering::SeqCst) {
        return Err(StoryforgeError::Cancelled);
    }

    let storyboard = load_storyboard(storyboard_path)?;
    let base_dir = storyboard_base_dir(storyboard_path);
    let report = validate_storyboard_loaded(Some(tools), &storyboard, &base_dir);
    if !report.valid {
        return Err(StoryforgeError::ValidationFailed { report });
    }

    let ffmpeg_bin = tools.require_ffmpeg()?;
    let available_encoders = probe_available_encoders(ffmpeg_bin)?;
    let preferred = if options.use_nvenc {
        Some(LgplVideoEncoder::H264Nvenc)
    } else {
        None
    };
    let encoder = select_lgpl_video_encoder_with_preference(&available_encoders, preferred)
        .ok_or_else(|| {
            StoryforgeError::RenderFailed(
                "No strictly-LGPL video encoder available in ffmpeg (h264_nvenc, h264_mf, \
                 h264_videotoolbox, libopenh264, mpeg4)"
                    .to_string(),
            )
        })?;

    let voiceover_abs = resolve_storyboard_path(&base_dir, &storyboard.voiceover.path);
    let voiceover_sec = match report.voiceover_sec {
        Some(dur) => dur,
        None => probe_audio_duration_with_tools(tools, &voiceover_abs)?,
    };

    let resolved =
        resolve_timeline_segments(Some(tools), &storyboard, &base_dir, Some(voiceover_sec))?;
    let total_duration: f64 = resolved.iter().map(|s| s.duration_sec).sum();

    let transcript_opt = load_optional_transcript(&storyboard, &base_dir);
    let speech_intervals = extract_speech_intervals(transcript_opt.as_ref());

    let build_dir = base_dir.join("build");
    let output_dir = base_dir.join("output");
    fs::create_dir_all(&build_dir).map_err(|err| StoryforgeError::io(&build_dir, err))?;
    fs::create_dir_all(&output_dir).map_err(|err| StoryforgeError::io(&output_dir, err))?;

    let manifest_path = build_dir.join("manifest.json");
    let mut manifest = load_manifest(&manifest_path);

    let total_steps = resolved.len() + 2; // segments + concat + mux
    let mut segment_paths: Vec<PathBuf> = Vec::with_capacity(resolved.len());
    let mut segments_rendered = 0usize;
    let mut segments_cached = 0usize;

    for (idx, seg) in resolved.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            emit_cancelled(
                &mut on_progress,
                "render",
                idx,
                total_steps,
                Some(seg.id.clone()),
            );
            return Err(StoryforgeError::Cancelled);
        }

        let safe_id = sanitize_filename_part(&seg.id);
        let file_name = format!("seg_{idx:03}_{safe_id}.mp4");
        let seg_path = build_dir.join(&file_name);
        let hash = compute_segment_hash(
            seg,
            storyboard.resolution.width,
            storyboard.resolution.height,
            storyboard.fps,
            encoder,
        )?;

        let cache_hit = !options.no_cache
            && manifest.entries.get(&file_name) == Some(&hash)
            && is_non_empty_file(&seg_path);

        if cache_hit {
            segments_cached += 1;
            let pct = ((idx + 1) as f32 / total_steps as f32) * 100.0;
            on_progress(JobProgressUpdate {
                job_type: "render".to_string(),
                phase: "segment_cached".to_string(),
                percent: pct.min(99.0),
                current_step: idx + 1,
                total_steps,
                current_item: Some(seg.id.clone()),
                cancelled: false,
            });
        } else {
            let temp_seg = temp_sibling_path(&seg_path);
            let args = build_segment_ffmpeg_args(
                seg,
                storyboard.resolution.width,
                storyboard.resolution.height,
                storyboard.fps,
                encoder,
                &temp_seg,
            );

            let seg_dur = seg.duration_sec.max(0.01);
            let seg_id_for_cb = seg.id.clone();
            run_ffmpeg_with_progress(ffmpeg_bin, &args, seg_dur, cancel, |seg_frac| {
                let overall =
                    ((idx as f32 + seg_frac.clamp(0.0, 1.0)) / total_steps as f32) * 100.0;
                on_progress(JobProgressUpdate {
                    job_type: "render".to_string(),
                    phase: "segment".to_string(),
                    percent: overall.min(99.0),
                    current_step: idx + 1,
                    total_steps,
                    current_item: Some(seg_id_for_cb.clone()),
                    cancelled: false,
                });
            })
            .inspect_err(|_| {
                let _ = fs::remove_file(&temp_seg);
            })?;

            commit_temp_file(&temp_seg, &seg_path)?;
            manifest.version = 1;
            manifest.entries.insert(file_name, hash);
            save_manifest(&manifest_path, &manifest)?;
            segments_rendered += 1;
        }

        segment_paths.push(seg_path);
    }

    if cancel.load(Ordering::SeqCst) {
        emit_cancelled(
            &mut on_progress,
            "render",
            resolved.len(),
            total_steps,
            None,
        );
        return Err(StoryforgeError::Cancelled);
    }

    // Step N+1: Lossless concat of cached segment MP4s
    let concat_list_path = build_dir.join("concat.txt");
    let concat_content = format_concat_list(&segment_paths);
    atomic_write(&concat_list_path, concat_content.as_bytes())?;

    let video_only_path = build_dir.join("video_only.mp4");
    let temp_video_only = temp_sibling_path(&video_only_path);
    let concat_args = build_concat_ffmpeg_args(&concat_list_path, &temp_video_only);

    on_progress(JobProgressUpdate {
        job_type: "render".to_string(),
        phase: "concat".to_string(),
        percent: ((resolved.len() as f32 + 0.5) / total_steps as f32) * 100.0,
        current_step: resolved.len() + 1,
        total_steps,
        current_item: Some("concat".to_string()),
        cancelled: false,
    });

    run_ffmpeg_with_progress(
        ffmpeg_bin,
        &concat_args,
        total_duration.max(0.1),
        cancel,
        |_| {},
    )
    .inspect_err(|_| {
        let _ = fs::remove_file(&temp_video_only);
    })?;
    commit_temp_file(&temp_video_only, &video_only_path)?;

    if cancel.load(Ordering::SeqCst) {
        emit_cancelled(
            &mut on_progress,
            "render",
            resolved.len() + 1,
            total_steps,
            None,
        );
        return Err(StoryforgeError::Cancelled);
    }

    // Step N+2: Audio mix + mux (with optional .ass burn-in)
    let should_burn = options.burn_subtitles || storyboard.subtitles.burn_in_16x9;
    let burn_ass_path = if should_burn {
        if let Some(transcript) = transcript_opt.as_ref() {
            let ass_path = build_dir.join("main_16x9.ass");
            write_ass_subtitles(
                &ass_path,
                &transcript.segments,
                &storyboard.subtitles,
                None,
                storyboard.resolution.width,
                storyboard.resolution.height,
                0.0,
                total_duration,
            )?;
            Some(ass_path)
        } else {
            None
        }
    } else {
        None
    };

    let music_placements = if storyboard.music.enabled {
        let music_abs = resolve_storyboard_path(&base_dir, &storyboard.music.path);
        let music_dur = probe_audio_duration_with_tools(tools, &music_abs)?;
        let music_track = MusicTrack {
            id: "bgm".to_string(),
            source_path: music_abs,
            duration_secs: music_dur,
            gain_db: storyboard.music.gain_db,
            beats_secs: Vec::new(),
        };
        let rules = storyboard.music.to_music_rules();
        plan_music_sequence_looped(&[music_track], &rules, total_duration)
    } else {
        Vec::new()
    };

    let ducking_expr = if storyboard.music.enabled && storyboard.music.ducking.enabled {
        let rules = storyboard.music.to_music_rules();
        let (keyframes, _, _) = compute_music_ducking(&speech_intervals, &rules, total_duration);
        if keyframes.is_empty() {
            None
        } else {
            Some(build_ducking_volume_expr(&keyframes))
        }
    } else {
        None
    };

    let output_path = match &options.output_override {
        Some(custom) => custom.clone(),
        None => output_dir.join(format!("{}_16x9.mp4", slugify(&storyboard.title))),
    };
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| StoryforgeError::io(parent, err))?;
        }
    }

    let temp_output = temp_sibling_path(&output_path);
    let mux_args = build_mux_ffmpeg_args(
        &video_only_path,
        &voiceover_abs,
        storyboard.voiceover.gain_db,
        &music_placements,
        ducking_expr.as_deref(),
        &resolved,
        total_duration,
        storyboard.fps,
        burn_ass_path.as_deref(),
        encoder,
        &temp_output,
    );

    run_ffmpeg_with_progress(
        ffmpeg_bin,
        &mux_args,
        total_duration.max(0.1),
        cancel,
        |mux_frac| {
            let overall = ((resolved.len() as f32 + 1.0 + mux_frac.clamp(0.0, 1.0))
                / total_steps as f32)
                * 100.0;
            on_progress(JobProgressUpdate {
                job_type: "render".to_string(),
                phase: "mux".to_string(),
                percent: overall.min(99.5),
                current_step: total_steps,
                total_steps,
                current_item: Some("mux".to_string()),
                cancelled: false,
            });
        },
    )
    .inspect_err(|_| {
        let _ = fs::remove_file(&temp_output);
    })?;

    commit_temp_file(&temp_output, &output_path)?;

    // Sidecar .srt when not burning subtitles into 16:9
    let srt_path = if !should_burn {
        if let Some(transcript) = transcript_opt.as_ref() {
            let sidecar = output_path.with_extension("srt");
            let clip_transcript = ClipTranscript {
                language: transcript.language.clone(),
                model: WhisperModelSize::Base,
                segments: transcript.segments.clone(),
            };
            let placement = SrtClipPlacement {
                timeline_start_secs: 0.0,
                source_in_secs: 0.0,
                source_out_secs: total_duration,
                transcript: clip_transcript,
            };
            export_srt_to_file(&sidecar, &[placement])?;
            Some(sidecar)
        } else {
            None
        }
    } else {
        None
    };

    on_progress(JobProgressUpdate {
        job_type: "render".to_string(),
        phase: "done".to_string(),
        percent: 100.0,
        current_step: total_steps,
        total_steps,
        current_item: None,
        cancelled: false,
    });

    Ok(RenderSummary {
        output_path,
        srt_path,
        encoder_used: encoder.ffmpeg_name().to_string(),
        duration_secs: total_duration,
        segments_rendered,
        segments_cached,
    })
}

/// Resolves all storyboard segments with concrete paths, probed metadata, effective durations,
/// timeline start offsets, and optional `auto_fit_last` adjustment.
pub(crate) fn resolve_timeline_segments(
    tools_opt: Option<&ToolPaths>,
    storyboard: &Storyboard,
    base_dir: &Path,
    voiceover_sec: Option<f64>,
) -> Result<Vec<ResolvedSegment>> {
    let has_ffprobe = tools_opt.is_some_and(|t| t.ffprobe.is_some());
    let mut resolved: Vec<ResolvedSegment> = Vec::with_capacity(storyboard.segments.len());

    for seg in &storyboard.segments {
        match seg {
            Segment::Image {
                id,
                path,
                duration_sec,
                zoom,
                ..
            } => {
                if !duration_sec.is_finite() || *duration_sec <= 0.0 {
                    return Err(StoryforgeError::InvalidInput(format!(
                        "Image segment '{id}' must have positive duration_sec"
                    )));
                }
                resolved.push(ResolvedSegment {
                    id: id.clone(),
                    timeline_start_sec: 0.0,
                    duration_sec: *duration_sec,
                    kind: ResolvedSegmentKind::Image {
                        source_path: resolve_storyboard_path(base_dir, path),
                        zoom: *zoom,
                    },
                });
            }
            Segment::Clip {
                id,
                path,
                in_sec,
                out_sec,
                duration_sec,
                speed,
                loop_clip,
                mute,
                audio_gain_db,
                ..
            } => {
                let source_path = resolve_storyboard_path(base_dir, path);
                let probed_meta = if let Some(tools) = tools_opt.filter(|_| has_ffprobe) {
                    probe_media_with_tools(tools, &source_path).ok()
                } else {
                    None
                };

                let probed_dur = probed_meta.as_ref().map(|m| m.duration_secs);
                let has_audio = probed_meta.as_ref().is_some_and(|m| m.has_audio);

                let eff_dur = seg.effective_duration_sec(probed_dur).ok_or_else(|| {
                    StoryforgeError::InvalidInput(format!(
                        "Cannot determine duration for clip segment '{id}'"
                    ))
                })?;

                let resolved_out = match out_sec {
                    Some(o) => *o,
                    None => match probed_dur {
                        Some(pd) if pd > *in_sec => pd,
                        _ => *in_sec + eff_dur * f64::from(*speed),
                    },
                };

                let natural_dur = (resolved_out - in_sec) / f64::from(*speed);
                let needs_loop =
                    *loop_clip || (duration_sec.is_some() && eff_dur > natural_dur + 1e-3);

                resolved.push(ResolvedSegment {
                    id: id.clone(),
                    timeline_start_sec: 0.0,
                    duration_sec: eff_dur,
                    kind: ResolvedSegmentKind::Clip {
                        source_path,
                        in_sec: *in_sec,
                        out_sec: resolved_out,
                        speed: *speed,
                        loop_clip: needs_loop,
                        mute: *mute,
                        audio_gain_db: *audio_gain_db,
                        has_audio,
                    },
                });
            }
        }
    }

    if storyboard.auto_fit_last {
        let total: f64 = resolved.iter().map(|s| s.duration_sec).sum();
        if let (Some(vo_sec), Some(last)) = (voiceover_sec, resolved.last_mut()) {
            let delta = total - vo_sec;
            if delta.abs() > 1e-3 {
                let adjusted = last.duration_sec - delta;
                if adjusted <= 0.05 {
                    return Err(StoryforgeError::InvalidInput(format!(
                        "auto_fit_last would shrink final segment '{}' to non-positive duration ({adjusted:.2}s)",
                        last.id
                    )));
                }
                last.duration_sec = adjusted;
                if let ResolvedSegmentKind::Clip {
                    in_sec,
                    out_sec,
                    speed,
                    loop_clip,
                    ..
                } = &mut last.kind
                {
                    let natural_dur = (*out_sec - *in_sec) / f64::from(*speed);
                    if adjusted > natural_dur + 1e-3 {
                        *loop_clip = true;
                    }
                }
            }
        }
    }

    let mut cursor = 0.0_f64;
    for seg in &mut resolved {
        seg.timeline_start_sec = cursor;
        cursor += seg.duration_sec;
    }

    Ok(resolved)
}

/// Loads `transcript.json` referenced by `storyboard.voiceover.transcript_path` if present on disk.
pub(crate) fn load_optional_transcript(
    storyboard: &Storyboard,
    base_dir: &Path,
) -> Option<TranscriptAnalysis> {
    let raw = storyboard
        .voiceover
        .transcript_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("transcript.json");
    let abs = resolve_storyboard_path(base_dir, raw);
    if !abs.is_file() {
        return None;
    }
    match load_transcript_analysis(&abs) {
        Ok(parsed) => Some(parsed),
        Err(err) => {
            tracing::warn!(
                path = %abs.display(),
                error = %err,
                "Ignoring unreadable transcript.json"
            );
            None
        }
    }
}

/// Extracts non-excluded [`SpeechInterval`] regions from an optional [`TranscriptAnalysis`].
pub(crate) fn extract_speech_intervals(
    transcript: Option<&TranscriptAnalysis>,
) -> Vec<SpeechInterval> {
    let Some(t) = transcript else {
        return Vec::new();
    };
    t.segments
        .iter()
        .filter(|seg| !seg.excluded && seg.end_secs > seg.start_secs)
        .map(|seg| SpeechInterval::new(seg.start_secs, seg.end_secs))
        .collect()
}

/// Computes a deterministic SHA-256 hex digest for segment caching.
pub(crate) fn compute_segment_hash(
    seg: &ResolvedSegment,
    width: u32,
    height: u32,
    fps: u32,
    encoder: LgplVideoEncoder,
) -> Result<String> {
    let source_path = match &seg.kind {
        ResolvedSegmentKind::Clip { source_path, .. }
        | ResolvedSegmentKind::Image { source_path, .. } => source_path,
    };

    let meta = fs::metadata(source_path).map_err(|err| StoryforgeError::io(source_path, err))?;
    let file_size = meta.len();
    let (mtime_secs, mtime_nanos) = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs(), d.subsec_nanos()))
        .unwrap_or((0, 0));

    let mut hasher = Sha256::new();
    hasher.update(b"storyforge-seg-v1|");
    hasher.update(seg.id.as_bytes());
    hasher.update(
        format!(
            "|{width}x{height}@{fps}|{}|{MAIN_VIDEO_BITRATE_KBPS}|",
            encoder.ffmpeg_name()
        )
        .as_bytes(),
    );
    hasher.update(
        format!(
            "size={file_size}|mtime={mtime_secs}.{mtime_nanos}|dur={:.6}|",
            seg.duration_sec
        )
        .as_bytes(),
    );

    match &seg.kind {
        ResolvedSegmentKind::Image { zoom, .. } => {
            hasher.update(format!("image|zoom={zoom:?}").as_bytes());
        }
        ResolvedSegmentKind::Clip {
            in_sec,
            out_sec,
            speed,
            loop_clip,
            ..
        } => {
            hasher.update(
                format!("clip|in={in_sec:.6}|out={out_sec:.6}|speed={speed:.6}|loop={loop_clip}")
                    .as_bytes(),
            );
        }
    }

    let digest = hasher.finalize();
    Ok(hex_encode(&digest))
}

/// Builds deterministic FFmpeg CLI arguments for rendering a single video-only cached segment MP4.
pub(crate) fn build_segment_ffmpeg_args(
    seg: &ResolvedSegment,
    width: u32,
    height: u32,
    fps: u32,
    encoder: LgplVideoEncoder,
    output_path: &Path,
) -> Vec<String> {
    let mut args = vec![
        "-v".to_string(),
        "error".to_string(),
        "-y".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
    ];

    let vf = match &seg.kind {
        ResolvedSegmentKind::Image {
            source_path,
            zoom: zoom @ (KenBurnsZoom::In | KenBurnsZoom::Out),
        } => {
            args.push("-i".to_string());
            args.push(source_path.to_string_lossy().into_owned());

            let up_w = width.saturating_mul(4);
            let up_h = height.saturating_mul(4);
            let total_frames = (seg.duration_sec * f64::from(fps)).round().max(1.0) as u64;
            let zoom_expr = match zoom {
                KenBurnsZoom::In => format!("min(1.0+0.12*on/{total_frames},1.12)"),
                KenBurnsZoom::Out => format!("max(1.12-0.12*on/{total_frames},1.0)"),
                KenBurnsZoom::None => "1.0".to_string(),
            };
            format!(
                "scale={up_w}:{up_h}:force_original_aspect_ratio=increase,crop={up_w}:{up_h},\
                 zoompan=z='{zoom_expr}':x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)':\
                 d={total_frames}:s={width}x{height}:fps={fps},setsar=1,format=yuv420p"
            )
        }
        ResolvedSegmentKind::Image {
            source_path,
            zoom: KenBurnsZoom::None,
        } => {
            args.push("-loop".to_string());
            args.push("1".to_string());
            args.push("-t".to_string());
            args.push(format_secs(seg.duration_sec));
            args.push("-i".to_string());
            args.push(source_path.to_string_lossy().into_owned());

            format!(
                "scale={width}:{height}:force_original_aspect_ratio=increase,\
                 crop={width}:{height},setsar=1,fps={fps},format=yuv420p"
            )
        }
        ResolvedSegmentKind::Clip {
            source_path,
            in_sec,
            out_sec,
            speed,
            loop_clip,
            ..
        } => {
            if *loop_clip {
                let source_needed = seg.duration_sec * f64::from(*speed);
                args.push("-stream_loop".to_string());
                args.push("-1".to_string());
                if *in_sec > 1e-4 {
                    args.push("-ss".to_string());
                    args.push(format_secs(*in_sec));
                }
                args.push("-t".to_string());
                args.push(format_secs(source_needed));
            } else {
                args.push("-ss".to_string());
                args.push(format_secs(*in_sec));
                args.push("-to".to_string());
                args.push(format_secs(*out_sec));
            }
            args.push("-i".to_string());
            args.push(source_path.to_string_lossy().into_owned());

            let mut chain = vec![format!(
                "scale={width}:{height}:force_original_aspect_ratio=increase,crop={width}:{height}"
            )];
            if (speed - 1.0).abs() > 1e-4 {
                let pts_scale = 1.0 / f64::from(*speed);
                chain.push(format!("setpts={pts_scale:.6}*PTS"));
            }
            chain.push(format!(
                "trim=duration={},setpts=PTS-STARTPTS",
                format_secs(seg.duration_sec)
            ));
            chain.push("setsar=1".to_string());
            chain.push(format!("fps={fps}"));
            chain.push("format=yuv420p".to_string());
            chain.join(",")
        }
    };

    let video_bitrate = format!("{MAIN_VIDEO_BITRATE_KBPS}k");
    let gop_size = fps.max(1).saturating_mul(2);

    args.push("-vf".to_string());
    args.push(vf);
    args.push("-an".to_string());
    args.extend(encoder_args(
        encoder,
        Some(video_bitrate.as_str()),
        Some(gop_size),
    ));
    args.extend([
        "-video_track_timescale".to_string(),
        SEGMENT_VIDEO_TIMESCALE.to_string(),
        "-movflags".to_string(),
        "+faststart".to_string(),
        output_path.to_string_lossy().into_owned(),
    ]);

    args
}

/// Formats an FFmpeg concat demuxer file (`concat.txt`) with safely escaped paths.
pub(crate) fn format_concat_list(segment_paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for path in segment_paths {
        let normalized = path.to_string_lossy().replace('\\', "/");
        let escaped = normalized.replace('\'', "'\\''");
        out.push_str(&format!("file '{escaped}'\n"));
    }
    out
}

/// Builds FFmpeg CLI arguments for lossless segment concatenation (`-c copy`).
pub(crate) fn build_concat_ffmpeg_args(concat_list: &Path, output_path: &Path) -> Vec<String> {
    vec![
        "-v".to_string(),
        "error".to_string(),
        "-y".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        "-f".to_string(),
        "concat".to_string(),
        "-safe".to_string(),
        "0".to_string(),
        "-i".to_string(),
        concat_list.to_string_lossy().into_owned(),
        "-c".to_string(),
        "copy".to_string(),
        "-movflags".to_string(),
        "+faststart".to_string(),
        output_path.to_string_lossy().into_owned(),
    ]
}

/// Builds FFmpeg CLI arguments for final 16:9 audio mixing and muxing (or `.ass` burn-in).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_mux_ffmpeg_args(
    video_only_path: &Path,
    voiceover_path: &Path,
    voiceover_gain_db: f32,
    music_placements: &[leonardo_core::audio_mix::MusicPlacement],
    ducking_expr: Option<&str>,
    resolved_segments: &[ResolvedSegment],
    total_duration: f64,
    fps: u32,
    burn_ass_path: Option<&Path>,
    encoder: LgplVideoEncoder,
    output_path: &Path,
) -> Vec<String> {
    let sr = MAIN_AUDIO_SAMPLE_RATE_HZ;
    let dur_str = format_secs(total_duration);

    let mut args = vec![
        "-v".to_string(),
        "error".to_string(),
        "-y".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
        "-i".to_string(),
        video_only_path.to_string_lossy().into_owned(),
        "-ss".to_string(),
        "0.000000".to_string(),
        "-t".to_string(),
        dur_str.clone(),
        "-i".to_string(),
        voiceover_path.to_string_lossy().into_owned(),
    ];

    let mut next_input_idx: usize = 2;
    let mut filter_parts: Vec<String> = Vec::new();
    let mut audio_labels: Vec<String> = Vec::new();

    // Voiceover (input 1, never ducked)
    let mut vo_chain = vec![
        format!("aresample={sr}"),
        "aformat=sample_fmts=fltp:channel_layouts=stereo".to_string(),
    ];
    if voiceover_gain_db.abs() > 1e-4 {
        vo_chain.push(format!("volume={voiceover_gain_db:.2}dB"));
    }
    filter_parts.push(format!("[1:a]{}[avo]", vo_chain.join(",")));
    audio_labels.push("[avo]".to_string());

    // Looped background music placements (ducked when ducking_expr is present)
    for (idx, placement) in music_placements.iter().enumerate() {
        let input_idx = next_input_idx;
        next_input_idx += 1;

        args.push("-ss".to_string());
        args.push(format_secs(placement.source_start_secs));
        args.push("-t".to_string());
        args.push(format_secs(placement.duration_secs));
        args.push("-i".to_string());
        args.push(placement.source_path.to_string_lossy().into_owned());

        let mut chain = vec![
            format!("aresample={sr}"),
            "aformat=sample_fmts=fltp:channel_layouts=stereo".to_string(),
        ];
        if placement.gain_db.abs() > 1e-4 {
            chain.push(format!("volume={:.2}dB", placement.gain_db));
        }
        if placement.fade_in_secs > 1e-4 {
            let fade_in = placement.fade_in_secs.min(placement.duration_secs);
            chain.push(format!("afade=t=in:st=0:d={}", format_secs(fade_in)));
        }
        if placement.fade_out_secs > 1e-4 {
            let fade_out = placement.fade_out_secs.min(placement.duration_secs);
            let fade_start = (placement.duration_secs - fade_out).max(0.0);
            chain.push(format!(
                "afade=t=out:st={}:d={}",
                format_secs(fade_start),
                format_secs(fade_out)
            ));
        }
        if placement.timeline_start_secs > 1e-4 {
            let delay_ms = (placement.timeline_start_secs * 1000.0).round() as u64;
            if delay_ms > 0 {
                chain.push(format!("adelay={delay_ms}|{delay_ms}"));
            }
        }
        if let Some(expr) = ducking_expr {
            chain.push(format!("volume=volume='{expr}':eval=frame"));
        }

        let label = format!("[amus{idx}]");
        filter_parts.push(format!("[{input_idx}:a]{}{label}", chain.join(",")));
        audio_labels.push(label);
    }

    // Optional unmuted clip audio tracks
    for (idx, seg) in resolved_segments.iter().enumerate() {
        let ResolvedSegmentKind::Clip {
            source_path,
            in_sec,
            out_sec,
            speed,
            loop_clip,
            mute: false,
            audio_gain_db,
            has_audio: true,
        } = &seg.kind
        else {
            continue;
        };

        let input_idx = next_input_idx;
        next_input_idx += 1;

        if *loop_clip {
            let source_needed = seg.duration_sec * f64::from(*speed);
            args.push("-stream_loop".to_string());
            args.push("-1".to_string());
            if *in_sec > 1e-4 {
                args.push("-ss".to_string());
                args.push(format_secs(*in_sec));
            }
            args.push("-t".to_string());
            args.push(format_secs(source_needed));
        } else {
            args.push("-ss".to_string());
            args.push(format_secs(*in_sec));
            args.push("-to".to_string());
            args.push(format_secs(*out_sec));
        }
        args.push("-i".to_string());
        args.push(source_path.to_string_lossy().into_owned());

        let mut chain = vec![
            format!("aresample={sr}"),
            "aformat=sample_fmts=fltp:channel_layouts=stereo".to_string(),
        ];
        chain.extend(build_atempo_filters(*speed));
        chain.push(format!(
            "atrim=duration={},asetpts=PTS-STARTPTS",
            format_secs(seg.duration_sec)
        ));
        if audio_gain_db.abs() > 1e-4 {
            chain.push(format!("volume={audio_gain_db:.2}dB"));
        }
        if seg.timeline_start_sec > 1e-4 {
            let delay_ms = (seg.timeline_start_sec * 1000.0).round() as u64;
            if delay_ms > 0 {
                chain.push(format!("adelay={delay_ms}|{delay_ms}"));
            }
        }
        let label = format!("[aclip{idx}]");
        filter_parts.push(format!("[{input_idx}:a]{}{label}", chain.join(",")));
        audio_labels.push(label);
    }

    let joined_audio = audio_labels.concat();
    filter_parts.push(format!(
        "{joined_audio}amix=inputs={}:duration=longest:normalize=0,\
         apad=whole_dur={dur_str},atrim=duration={dur_str},alimiter=limit=0.95[aout]",
        audio_labels.len()
    ));

    if let Some(ass_path) = burn_ass_path {
        let escaped_ass = escape_ffmpeg_filter_path(ass_path);
        filter_parts.push(format!("[0:v]ass='{escaped_ass}',format=yuv420p[vout]"));
    }

    args.push("-filter_complex".to_string());
    args.push(filter_parts.join(";"));

    if burn_ass_path.is_some() {
        let video_bitrate = format!("{MAIN_VIDEO_BITRATE_KBPS}k");
        let gop_size = fps.max(1).saturating_mul(2);
        args.push("-map".to_string());
        args.push("[vout]".to_string());
        args.push("-map".to_string());
        args.push("[aout]".to_string());
        args.extend(encoder_args(
            encoder,
            Some(video_bitrate.as_str()),
            Some(gop_size),
        ));
    } else {
        args.push("-map".to_string());
        args.push("0:v:0".to_string());
        args.push("-map".to_string());
        args.push("[aout]".to_string());
        args.push("-c:v".to_string());
        args.push("copy".to_string());
    }

    args.extend([
        "-c:a".to_string(),
        "aac".to_string(),
        "-b:a".to_string(),
        format!("{MAIN_AUDIO_BITRATE_KBPS}k"),
        "-ar".to_string(),
        sr.to_string(),
        "-movflags".to_string(),
        "+faststart".to_string(),
        output_path.to_string_lossy().into_owned(),
    ]);

    args
}

fn run_ffmpeg_with_progress<F>(
    ffmpeg_bin: &Path,
    args: &[String],
    expected_duration_secs: f64,
    cancel: &AtomicBool,
    mut on_fraction: F,
) -> Result<()>
where
    F: FnMut(f32),
{
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|err| StoryforgeError::io(ffmpeg_bin, err))?;

    let stderr_handle = child.stderr.take().map(|mut pipe| {
        thread::spawn(move || {
            let mut buf = String::new();
            let _ = pipe.read_to_string(&mut buf);
            buf
        })
    });

    if let Some(stdout_pipe) = child.stdout.take() {
        let reader = BufReader::new(stdout_pipe);
        for line_res in reader.lines() {
            if cancel.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(handle) = stderr_handle {
                    let _ = handle.join();
                }
                return Err(StoryforgeError::Cancelled);
            }
            let Ok(line) = line_res else {
                break;
            };
            if let Some(secs) = parse_out_time_us(&line) {
                let frac = (secs / expected_duration_secs.max(0.01)).clamp(0.0, 1.0) as f32;
                on_fraction(frac);
            }
        }
    }

    let status = child
        .wait()
        .map_err(|err| StoryforgeError::io(ffmpeg_bin, err))?;
    let stderr_text = stderr_handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();

    if cancel.load(Ordering::SeqCst) {
        return Err(StoryforgeError::Cancelled);
    }

    if !status.success() {
        let trimmed = stderr_text.trim();
        let reason = if trimmed.is_empty() {
            format!("ffmpeg exited with status {status}")
        } else {
            format!("ffmpeg exited with status {status}: {trimmed}")
        };
        return Err(StoryforgeError::RenderFailed(reason));
    }

    Ok(())
}

fn parse_out_time_us(line: &str) -> Option<f64> {
    let val = line.trim().strip_prefix("out_time_us=")?;
    let micros: i64 = val.trim().parse().ok()?;
    if micros < 0 {
        return None;
    }
    Some(micros as f64 / 1_000_000.0)
}

fn load_manifest(path: &Path) -> SegmentManifest {
    let Ok(raw) = fs::read_to_string(path) else {
        return SegmentManifest {
            version: 1,
            entries: HashMap::new(),
        };
    };
    serde_json::from_str(&raw).unwrap_or_else(|_| SegmentManifest {
        version: 1,
        entries: HashMap::new(),
    })
}

fn save_manifest(path: &Path, manifest: &SegmentManifest) -> Result<()> {
    let mut json = serde_json::to_string_pretty(manifest)
        .map_err(|err| StoryforgeError::json("serializing build/manifest.json", err))?;
    json.push('\n');
    atomic_write(path, json.as_bytes())?;
    Ok(())
}

fn temp_sibling_path(target: &Path) -> PathBuf {
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("render");
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .unwrap_or("mp4");
    let name = format!("{stem}.{}.{seq}.tmp.{ext}", std::process::id());
    match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(name),
        _ => PathBuf::from(name),
    }
}

fn commit_temp_file(temp_path: &Path, final_path: &Path) -> Result<()> {
    if !is_non_empty_file(temp_path) {
        let _ = fs::remove_file(temp_path);
        return Err(StoryforgeError::RenderFailed(format!(
            "ffmpeg produced missing or empty output '{}'",
            temp_path.display()
        )));
    }
    if let Err(rename_err) = fs::rename(temp_path, final_path) {
        if final_path.exists() {
            let _ = fs::remove_file(final_path);
            fs::rename(temp_path, final_path).map_err(|err| {
                let _ = fs::remove_file(temp_path);
                StoryforgeError::io(final_path, err)
            })?;
        } else {
            let _ = fs::remove_file(temp_path);
            return Err(StoryforgeError::io(final_path, rename_err));
        }
    }
    Ok(())
}

fn is_non_empty_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| meta.is_file() && meta.len() > 0)
        .unwrap_or(false)
}

fn emit_cancelled<F>(
    on_progress: &mut F,
    job_type: &str,
    current_step: usize,
    total_steps: usize,
    current_item: Option<String>,
) where
    F: FnMut(JobProgressUpdate),
{
    on_progress(JobProgressUpdate {
        job_type: job_type.to_string(),
        phase: "cancelled".to_string(),
        percent: 0.0,
        current_step,
        total_steps,
        current_item,
        cancelled: true,
    });
}

fn format_secs(secs: f64) -> String {
    format!("{secs:.6}")
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use leonardo_core::audio_mix::MusicPlacement;

    #[test]
    fn segment_ffmpeg_args_never_emit_gpl_encoders_and_support_ken_burns_and_slowmo() {
        let img_seg = ResolvedSegment {
            id: "seg-img".to_string(),
            timeline_start_sec: 0.0,
            duration_sec: 6.0,
            kind: ResolvedSegmentKind::Image {
                source_path: PathBuf::from("/ep/assets/still.png"),
                zoom: KenBurnsZoom::In,
            },
        };
        let img_args = build_segment_ffmpeg_args(
            &img_seg,
            1920,
            1080,
            30,
            LgplVideoEncoder::H264Nvenc,
            Path::new("/ep/build/seg_000_seg-img.mp4"),
        );
        let joined_img = img_args.join(" ");
        assert!(joined_img.contains("-c:v h264_nvenc"));
        assert!(!joined_img.contains("libx264"));
        assert!(!joined_img.contains("libx265"));
        assert!(joined_img.contains("scale=7680:4320"));
        assert!(joined_img.contains("zoompan="));
        assert!(joined_img.contains("setsar=1"));
        assert!(joined_img.contains("yuv420p"));

        let clip_seg = ResolvedSegment {
            id: "seg-clip".to_string(),
            timeline_start_sec: 6.0,
            duration_sec: 10.0,
            kind: ResolvedSegmentKind::Clip {
                source_path: PathBuf::from("/ep/assets/flow.mp4"),
                in_sec: 0.0,
                out_sec: 5.0,
                speed: 0.5,
                loop_clip: true,
                mute: true,
                audio_gain_db: -12.0,
                has_audio: false,
            },
        };
        let clip_args = build_segment_ffmpeg_args(
            &clip_seg,
            1920,
            1080,
            30,
            LgplVideoEncoder::LibOpenH264,
            Path::new("/ep/build/seg_001_seg-clip.mp4"),
        );
        let joined_clip = clip_args.join(" ");
        assert!(joined_clip.contains("-stream_loop -1"));
        assert!(joined_clip.contains("setpts=2.000000*PTS"));
        assert!(joined_clip.contains("-c:v libopenh264"));
        assert!(!joined_clip.contains("libx264"));
    }

    #[test]
    fn mux_ffmpeg_args_uses_stream_copy_by_default_and_lgpl_encoder_for_burn_in() {
        let music = [MusicPlacement {
            track_id: "bgm".to_string(),
            source_path: PathBuf::from("/ep/assets/bgm.mp3"),
            timeline_start_secs: 0.0,
            timeline_end_secs: 20.0,
            source_start_secs: 0.0,
            duration_secs: 20.0,
            gain_db: -14.0,
            fade_in_secs: 1.5,
            fade_out_secs: 2.5,
        }];

        let copy_args = build_mux_ffmpeg_args(
            Path::new("/ep/build/video_only.mp4"),
            Path::new("/ep/assets/voiceover.mp3"),
            0.0,
            &music,
            Some("0.250000"),
            &[],
            20.0,
            30,
            None,
            LgplVideoEncoder::H264Mf,
            Path::new("/ep/output/ep_16x9.mp4"),
        );
        let joined_copy = copy_args.join(" ");
        assert!(joined_copy.contains("-c:v copy"));
        assert!(joined_copy.contains("volume=volume='0.250000':eval=frame"));
        assert!(!joined_copy.contains("libx264"));

        let burn_args = build_mux_ffmpeg_args(
            Path::new("/ep/build/video_only.mp4"),
            Path::new("/ep/assets/voiceover.mp3"),
            0.0,
            &music,
            Some("0.250000"),
            &[],
            20.0,
            30,
            Some(Path::new("C:/ep/build/main_16x9.ass")),
            LgplVideoEncoder::H264Mf,
            Path::new("/ep/output/ep_16x9.mp4"),
        );
        let joined_burn = burn_args.join(" ");
        assert!(joined_burn.contains("ass='C\\:/ep/build/main_16x9.ass'"));
        assert!(joined_burn.contains("-c:v h264_mf"));
        assert!(!joined_burn.contains("-c:v copy"));
        assert!(!joined_burn.contains("libx264"));
    }

    #[test]
    fn segment_cache_hash_changes_when_parameters_or_encoder_change() {
        let dir = std::env::temp_dir().join(format!("storyforge_hash_{}", std::process::id()));
        fs::create_dir_all(&dir).expect("create dir");
        let file = dir.join("still.png");
        fs::write(&file, b"pngdata").expect("write file");

        let seg_a = ResolvedSegment {
            id: "s1".to_string(),
            timeline_start_sec: 0.0,
            duration_sec: 5.0,
            kind: ResolvedSegmentKind::Image {
                source_path: file.clone(),
                zoom: KenBurnsZoom::In,
            },
        };
        let seg_b = ResolvedSegment {
            id: "s1".to_string(),
            timeline_start_sec: 0.0,
            duration_sec: 6.0,
            kind: ResolvedSegmentKind::Image {
                source_path: file,
                zoom: KenBurnsZoom::In,
            },
        };

        let h1 =
            compute_segment_hash(&seg_a, 1920, 1080, 30, LgplVideoEncoder::H264Mf).expect("hash 1");
        let h2 =
            compute_segment_hash(&seg_a, 1920, 1080, 30, LgplVideoEncoder::H264Mf).expect("hash 2");
        let h3 =
            compute_segment_hash(&seg_b, 1920, 1080, 30, LgplVideoEncoder::H264Mf).expect("hash 3");
        let h4 = compute_segment_hash(&seg_a, 1920, 1080, 30, LgplVideoEncoder::H264Nvenc)
            .expect("hash 4");

        assert_eq!(h1, h2);
        assert_ne!(h1, h3);
        assert_ne!(h1, h4);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concat_list_escapes_backslashes_and_single_quotes() {
        let list = format_concat_list(&[PathBuf::from(r"C:\ep\build\seg_000_o'neil.mp4")]);
        assert_eq!(list, "file 'C:/ep/build/seg_000_o'\\''neil.mp4'\n");
    }
}
