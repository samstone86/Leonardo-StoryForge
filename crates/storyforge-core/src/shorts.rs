//! 9:16 native YouTube Shorts renderer powered by `leonardo_core::render::render_mp4`.
//!
//! Slices original storyboard assets cleanly to each short's `[start_sec, end_sec]` window
//! (without re-cropping an already-rendered 16:9 master), generates shifted `1080x1920` `.ass`
//! karaoke/classic subtitles from `transcript.json`, mixes voiceover + ducked looped background
//! music, and renders native vertical MP4s using strictly-LGPL encoders.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use leonardo_core::audio_mix::{compute_music_ducking, plan_music_sequence_looped, SpeechInterval};
use leonardo_core::encoder::LgplVideoEncoder;
use leonardo_core::models::MusicTrack;
use leonardo_core::probe::probe_audio_duration_with_tools;
use leonardo_core::render::{
    render_mp4, FitMode, RenderAudioTrack, RenderConfig, RenderSpec, RenderVisualItem,
    ResolutionPreset, SubtitleBurnIn,
};
use leonardo_core::ToolPaths;

use crate::error::{Result, StoryforgeError};
use crate::render::{
    extract_speech_intervals, load_optional_transcript, resolve_timeline_segments, ResolvedSegment,
    ResolvedSegmentKind,
};
use crate::schema::{
    load_storyboard, resolve_storyboard_path, sanitize_filename_part, storyboard_base_dir,
    JobProgressUpdate, ShortOutput, ShortSpec, ShortsRenderSummary,
};
use crate::subtitles::write_ass_subtitles;
use crate::validate::validate_storyboard_loaded;

/// Target video bitrate in kbps for 9:16 vertical Shorts.
const SHORTS_VIDEO_BITRATE_KBPS: u32 = 8000;

/// Target AAC audio bitrate in kbps for 9:16 Shorts.
const SHORTS_AUDIO_BITRATE_KBPS: u32 = 192;

/// Options controlling 9:16 Shorts rendering.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenderShortsOptions {
    /// Prefer NVIDIA NVENC (`h264_nvenc`) when available.
    pub use_nvenc: bool,
    /// Optional single short name filter (renders all shorts when `None`).
    pub only_name: Option<String>,
    /// Optional output directory override (defaults to `<episode_dir>/output/shorts`).
    pub out_dir_override: Option<PathBuf>,
}

/// Slices resolved storyboard segments into [`RenderVisualItem`] entries covering
/// `[window_start, window_end]` while preserving Ken Burns zoom, clip speed, looping, and
/// accurate in-point adjustments.
pub(crate) fn slice_segments_for_window(
    resolved: &[ResolvedSegment],
    window_start: f64,
    window_end: f64,
) -> Vec<RenderVisualItem> {
    let mut visuals = Vec::new();
    if !window_start.is_finite() || !window_end.is_finite() || window_end <= window_start {
        return visuals;
    }

    for seg in resolved {
        let seg_start = seg.timeline_start_sec;
        let seg_end = seg_start + seg.duration_sec;

        let overlap_start = seg_start.max(window_start);
        let overlap_end = seg_end.min(window_end);
        let overlap_dur = overlap_end - overlap_start;
        if overlap_dur <= 1e-4 {
            continue;
        }

        let offset_into_seg = (overlap_start - seg_start).max(0.0);

        match &seg.kind {
            ResolvedSegmentKind::Image { source_path, zoom } => {
                visuals.push(RenderVisualItem::StillImage {
                    source_path: source_path.clone(),
                    duration_secs: overlap_dur,
                    ken_burns: (*zoom).into(),
                });
            }
            ResolvedSegmentKind::Clip {
                source_path,
                in_sec,
                out_sec,
                speed,
                loop_clip,
                mute,
                audio_gain_db,
                has_audio,
            } => {
                let source_offset = offset_into_seg * f64::from(*speed);
                let source_span = (out_sec - in_sec).max(0.05);

                if *loop_clip {
                    let wrapped_in = in_sec + (source_offset % source_span);
                    visuals.push(RenderVisualItem::VideoClip {
                        source_path: source_path.clone(),
                        in_secs: wrapped_in,
                        out_secs: *out_sec,
                        gain_db: *audio_gain_db,
                        mute_audio: *mute || !*has_audio,
                        speed: *speed,
                        loop_clip: true,
                        target_duration_secs: Some(overlap_dur),
                    });
                } else {
                    let mut adj_in = in_sec + source_offset;
                    let mut adj_out = (adj_in + overlap_dur * f64::from(*speed)).min(*out_sec);
                    if adj_out <= adj_in + 1e-4 {
                        adj_in = (*out_sec - 0.05).max(*in_sec);
                        adj_out = *out_sec;
                    }
                    visuals.push(RenderVisualItem::VideoClip {
                        source_path: source_path.clone(),
                        in_secs: adj_in,
                        out_secs: adj_out,
                        gain_db: *audio_gain_db,
                        mute_audio: *mute || !*has_audio,
                        speed: *speed,
                        loop_clip: false,
                        target_duration_secs: Some(overlap_dur),
                    });
                }
            }
        }
    }

    visuals
}

/// Shifts full-timeline speech intervals into `[0.0, window_end - window_start]`.
pub(crate) fn slice_speech_intervals_for_window(
    speech: &[SpeechInterval],
    window_start: f64,
    window_end: f64,
) -> Vec<SpeechInterval> {
    let mut shifted = Vec::new();
    for interval in speech {
        let s = interval.start_secs.max(window_start);
        let e = interval.end_secs.min(window_end);
        if e > s + 1e-4 {
            shifted.push(SpeechInterval::new(s - window_start, e - window_start));
        }
    }
    shifted
}

/// Renders one or all 9:16 YouTube Shorts defined in `storyboard.json`.
pub fn render_shorts<F>(
    tools: &ToolPaths,
    storyboard_path: &Path,
    options: &RenderShortsOptions,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<ShortsRenderSummary>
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

    let selected_shorts: Vec<&ShortSpec> = match options.only_name.as_deref() {
        Some(target) => {
            let matches: Vec<&ShortSpec> = storyboard
                .shorts
                .iter()
                .filter(|s| s.name == target)
                .collect();
            if matches.is_empty() {
                return Err(StoryforgeError::NotFound(format!(
                    "Short '{target}' not found in storyboard"
                )));
            }
            matches
        }
        None => storyboard.shorts.iter().collect(),
    };

    if selected_shorts.is_empty() {
        on_progress(JobProgressUpdate {
            job_type: "shorts".to_string(),
            phase: "done".to_string(),
            percent: 100.0,
            current_step: 0,
            total_steps: 0,
            current_item: None,
            cancelled: false,
        });
        return Ok(ShortsRenderSummary {
            outputs: Vec::new(),
        });
    }

    let voiceover_abs = resolve_storyboard_path(&base_dir, &storyboard.voiceover.path);
    let voiceover_sec = match report.voiceover_sec {
        Some(dur) => dur,
        None => probe_audio_duration_with_tools(tools, &voiceover_abs)?,
    };

    let resolved_segments =
        resolve_timeline_segments(Some(tools), &storyboard, &base_dir, Some(voiceover_sec))?;

    let transcript_opt = load_optional_transcript(&storyboard, &base_dir);
    let all_speech = extract_speech_intervals(transcript_opt.as_ref());

    let music_track_opt = if storyboard.music.enabled {
        let music_abs = resolve_storyboard_path(&base_dir, &storyboard.music.path);
        let music_dur = probe_audio_duration_with_tools(tools, &music_abs)?;
        Some(MusicTrack {
            id: "bgm".to_string(),
            source_path: music_abs,
            duration_secs: music_dur,
            gain_db: storyboard.music.gain_db,
            beats_secs: Vec::new(),
        })
    } else {
        None
    };

    let build_dir = base_dir.join("build");
    let shorts_dir = match &options.out_dir_override {
        Some(custom) => custom.clone(),
        None => base_dir.join("output").join("shorts"),
    };
    fs::create_dir_all(&build_dir).map_err(|err| StoryforgeError::io(&build_dir, err))?;
    fs::create_dir_all(&shorts_dir).map_err(|err| StoryforgeError::io(&shorts_dir, err))?;

    let preferred_encoder = if options.use_nvenc {
        Some(LgplVideoEncoder::H264Nvenc)
    } else {
        None
    };

    let total_steps = selected_shorts.len();
    let mut outputs: Vec<ShortOutput> = Vec::with_capacity(total_steps);

    for (idx, short) in selected_shorts.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            on_progress(JobProgressUpdate {
                job_type: "shorts".to_string(),
                phase: "cancelled".to_string(),
                percent: 0.0,
                current_step: idx,
                total_steps,
                current_item: Some(short.name.clone()),
                cancelled: true,
            });
            return Err(StoryforgeError::Cancelled);
        }

        let short_dur = short.end_sec - short.start_sec;
        let visuals = slice_segments_for_window(&resolved_segments, short.start_sec, short.end_sec);
        if visuals.is_empty() {
            return Err(StoryforgeError::RenderFailed(format!(
                "Short '{}' ({:.2}s..{:.2}s) does not overlap any storyboard visual segments",
                short.name, short.start_sec, short.end_sec
            )));
        }

        let safe_name = sanitize_filename_part(&short.name);
        let (play_w, play_h) = ResolutionPreset::Vertical9x16.dimensions();

        let subtitle_burn_in = if let Some(transcript) = transcript_opt.as_ref() {
            let ass_path = build_dir.join(format!("short_{safe_name}.ass"));
            let effective_style = short.subtitle_style.unwrap_or(storyboard.subtitles.style);
            write_ass_subtitles(
                &ass_path,
                &transcript.segments,
                &storyboard.subtitles,
                Some(effective_style),
                play_w,
                play_h,
                short.start_sec,
                short.end_sec,
            )?;
            Some(SubtitleBurnIn {
                path: ass_path,
                force_style: None,
            })
        } else {
            None
        };

        let mut audio_tracks: Vec<RenderAudioTrack> = vec![RenderAudioTrack {
            source_path: voiceover_abs.clone(),
            timeline_start_secs: 0.0,
            source_start_secs: short.start_sec,
            duration_secs: short_dur,
            gain_db: storyboard.voiceover.gain_db,
            fade_in_secs: 0.0,
            fade_out_secs: 0.0,
            apply_ducking: false,
        }];

        let mut ducking_keyframes = Vec::new();
        if let Some(music_track) = music_track_opt.as_ref() {
            let rules = storyboard.music.to_music_rules();
            let placements =
                plan_music_sequence_looped(std::slice::from_ref(music_track), &rules, short_dur);
            for p in placements {
                audio_tracks.push(RenderAudioTrack {
                    source_path: p.source_path,
                    timeline_start_secs: p.timeline_start_secs,
                    source_start_secs: p.source_start_secs,
                    duration_secs: p.duration_secs,
                    gain_db: p.gain_db,
                    fade_in_secs: p.fade_in_secs,
                    fade_out_secs: p.fade_out_secs,
                    apply_ducking: true,
                });
            }

            if storyboard.music.ducking.enabled {
                let shifted_speech =
                    slice_speech_intervals_for_window(&all_speech, short.start_sec, short.end_sec);
                let (kfs, _, _) = compute_music_ducking(&shifted_speech, &rules, short_dur);
                ducking_keyframes = kfs;
            }
        }

        let output_path = shorts_dir.join(format!("{safe_name}.mp4"));
        let spec = RenderSpec {
            visuals,
            audio_tracks,
            ducking_keyframes,
            subtitle_burn_in,
            config: RenderConfig {
                resolution: ResolutionPreset::Vertical9x16,
                fps_num: storyboard.fps,
                fps_den: 1,
                fit_mode: FitMode::CoverCrop,
                video_bitrate_kbps: SHORTS_VIDEO_BITRATE_KBPS,
                audio_bitrate_kbps: SHORTS_AUDIO_BITRATE_KBPS,
                audio_sample_rate_hz: 48_000,
                preferred_encoder,
            },
            output_path,
        };

        let short_name_cb = short.name.clone();
        let rendered = render_mp4(tools, &spec, cancel, |prog| {
            let item_frac = (prog.percent / 100.0).clamp(0.0, 1.0);
            let overall = ((idx as f32 + item_frac) / total_steps as f32) * 100.0;
            on_progress(JobProgressUpdate {
                job_type: "shorts".to_string(),
                phase: if prog.cancelled {
                    "cancelled".to_string()
                } else {
                    "short".to_string()
                },
                percent: overall.min(99.5),
                current_step: idx + 1,
                total_steps,
                current_item: Some(short_name_cb.clone()),
                cancelled: prog.cancelled,
            });
        })?;

        outputs.push(ShortOutput {
            name: short.name.clone(),
            output_path: rendered.output_path,
            encoder_used: rendered.encoder_used,
            duration_secs: rendered.duration_secs,
        });
    }

    on_progress(JobProgressUpdate {
        job_type: "shorts".to_string(),
        phase: "done".to_string(),
        percent: 100.0,
        current_step: total_steps,
        total_steps,
        current_item: None,
        cancelled: false,
    });

    Ok(ShortsRenderSummary { outputs })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::KenBurnsZoom;
    use leonardo_core::render::KenBurnsMode;

    #[test]
    fn slice_segments_for_window_splits_clips_and_images_accurately() {
        let resolved = [
            ResolvedSegment {
                id: "seg-1".to_string(),
                timeline_start_sec: 0.0,
                duration_sec: 10.0,
                kind: ResolvedSegmentKind::Clip {
                    source_path: PathBuf::from("/ep/assets/flow.mp4"),
                    in_sec: 0.0,
                    out_sec: 5.0,
                    speed: 0.5,
                    loop_clip: false,
                    mute: true,
                    audio_gain_db: -12.0,
                    has_audio: false,
                },
            },
            ResolvedSegment {
                id: "seg-2".to_string(),
                timeline_start_sec: 10.0,
                duration_sec: 8.0,
                kind: ResolvedSegmentKind::Image {
                    source_path: PathBuf::from("/ep/assets/still.png"),
                    zoom: KenBurnsZoom::In,
                },
            },
        ];

        // Short window [4.0, 14.0]:
        // - 6.0s from seg-1 starting at timeline offset 4.0 -> source offset 4.0 * 0.5 = 2.0s, out = 5.0s
        // - 4.0s from seg-2 with ZoomIn
        let visuals = slice_segments_for_window(&resolved, 4.0, 14.0);
        assert_eq!(visuals.len(), 2);

        match &visuals[0] {
            RenderVisualItem::VideoClip {
                in_secs,
                out_secs,
                speed,
                target_duration_secs,
                loop_clip,
                ..
            } => {
                assert!((*in_secs - 2.0).abs() < 1e-6);
                assert!((*out_secs - 5.0).abs() < 1e-6);
                assert!((*speed - 0.5).abs() < 1e-6);
                assert_eq!(*target_duration_secs, Some(6.0));
                assert!(!*loop_clip);
            }
            other => panic!("expected VideoClip, got {other:?}"),
        }

        match &visuals[1] {
            RenderVisualItem::StillImage {
                duration_secs,
                ken_burns,
                ..
            } => {
                assert!((*duration_secs - 4.0).abs() < 1e-6);
                assert_eq!(*ken_burns, KenBurnsMode::ZoomIn);
            }
            other => panic!("expected StillImage, got {other:?}"),
        }
    }

    #[test]
    fn slice_speech_intervals_clamps_and_shifts_to_zero() {
        let speech = [
            SpeechInterval::new(1.0, 6.0),
            SpeechInterval::new(8.0, 12.0),
            SpeechInterval::new(15.0, 20.0),
        ];

        let shifted = slice_speech_intervals_for_window(&speech, 4.0, 14.0);
        assert_eq!(shifted.len(), 2);
        assert!((shifted[0].start_secs - 0.0).abs() < 1e-6);
        assert!((shifted[0].end_secs - 2.0).abs() < 1e-6);
        assert!((shifted[1].start_secs - 4.0).abs() < 1e-6);
        assert!((shifted[1].end_secs - 8.0).abs() < 1e-6);
    }
}
