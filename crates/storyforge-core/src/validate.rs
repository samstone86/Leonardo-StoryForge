//! Storyboard schema, file existence, voiceover duration, and Shorts validation.

use std::collections::HashSet;
use std::path::Path;

use leonardo_core::probe::{probe_audio_duration_with_tools, probe_media_with_tools};
use leonardo_core::ToolPaths;

use crate::error::Result;
use crate::schema::{
    load_storyboard, resolve_storyboard_path, sanitize_filename_part, storyboard_base_dir, Segment,
    Storyboard, ValidationIssue, ValidationReport, STORYBOARD_SCHEMA_VERSION,
};

/// Maximum permitted duration mismatch between summed segments and master voiceover in seconds
/// when `storyboard.auto_fit_last` is `false`.
pub const DURATION_TOLERANCE_SEC: f64 = 0.5;

/// Loads `storyboard_path` and validates schema, file existence, clip/voiceover durations,
/// tolerance (`±0.5 s`), and Shorts boundaries.
pub fn validate_storyboard(
    tools_opt: Option<&ToolPaths>,
    storyboard_path: &Path,
) -> Result<ValidationReport> {
    let storyboard = load_storyboard(storyboard_path)?;
    let base_dir = storyboard_base_dir(storyboard_path);
    Ok(validate_storyboard_loaded(
        tools_opt,
        &storyboard,
        &base_dir,
    ))
}

/// Validates an already-loaded [`Storyboard`] resolved against `base_dir`.
pub fn validate_storyboard_loaded(
    tools_opt: Option<&ToolPaths>,
    storyboard: &Storyboard,
    base_dir: &Path,
) -> ValidationReport {
    let mut issues: Vec<ValidationIssue> = Vec::new();
    let has_ffprobe = tools_opt.is_some_and(|t| t.ffprobe.is_some());

    if storyboard.schema_version == 0 {
        push_error(
            &mut issues,
            "INVALID_SCHEMA_VERSION",
            "schema_version must be >= 1",
            Some("schema_version"),
        );
    } else if storyboard.schema_version != STORYBOARD_SCHEMA_VERSION {
        push_warning(
            &mut issues,
            "UNKNOWN_SCHEMA_VERSION",
            format!(
                "Expected schema_version {STORYBOARD_SCHEMA_VERSION}, got {}",
                storyboard.schema_version
            ),
            Some("schema_version"),
        );
    }

    if storyboard.fps == 0 {
        push_error(
            &mut issues,
            "INVALID_FPS",
            "fps must be greater than 0",
            Some("fps"),
        );
    }

    let w = storyboard.resolution.width;
    let h = storyboard.resolution.height;
    if w == 0 || h == 0 || !w.is_multiple_of(2) || !h.is_multiple_of(2) {
        push_error(
            &mut issues,
            "INVALID_RESOLUTION",
            format!("Resolution must be positive and even for yuv420p, got {w}x{h}"),
            Some("resolution"),
        );
    }

    // Voiceover validation & probing
    let mut voiceover_sec: Option<f64> = None;
    if storyboard.voiceover.path.trim().is_empty() {
        push_error(
            &mut issues,
            "MISSING_FILE",
            "voiceover.path must not be empty",
            Some("voiceover.path"),
        );
    } else {
        let vo_abs = resolve_storyboard_path(base_dir, &storyboard.voiceover.path);
        if !vo_abs.is_file() {
            push_error(
                &mut issues,
                "MISSING_FILE",
                format!("Voiceover file does not exist: '{}'", vo_abs.display()),
                Some("voiceover.path"),
            );
        } else if let Some(tools) = tools_opt.filter(|_| has_ffprobe) {
            match probe_audio_duration_with_tools(tools, &vo_abs) {
                Ok(dur) => voiceover_sec = Some(dur),
                Err(err) => push_error(
                    &mut issues,
                    "PROBE_FAILED",
                    format!("Failed to probe voiceover '{}': {err}", vo_abs.display()),
                    Some("voiceover.path"),
                ),
            }
        }
    }

    if !storyboard.voiceover.gain_db.is_finite() {
        push_error(
            &mut issues,
            "INVALID_GAIN",
            "voiceover.gain_db must be finite",
            Some("voiceover.gain_db"),
        );
    }

    // Optional background music validation
    if storyboard.music.enabled {
        if storyboard.music.path.trim().is_empty() {
            push_error(
                &mut issues,
                "MISSING_FILE",
                "music.path must not be empty when music.enabled is true",
                Some("music.path"),
            );
        } else {
            let music_abs = resolve_storyboard_path(base_dir, &storyboard.music.path);
            if !music_abs.is_file() {
                push_error(
                    &mut issues,
                    "MISSING_FILE",
                    format!(
                        "Background music file does not exist: '{}'",
                        music_abs.display()
                    ),
                    Some("music.path"),
                );
            }
        }
    }

    // Segments validation
    if storyboard.segments.is_empty() {
        push_error(
            &mut issues,
            "EMPTY_SEGMENTS",
            "Storyboard must contain at least one segment",
            Some("segments"),
        );
    }

    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut segments_total_sec = 0.0_f64;
    let mut last_segment_duration_sec: Option<f64> = None;

    for (idx, seg) in storyboard.segments.iter().enumerate() {
        let seg_field = format!("segments[{idx}]");
        let id = seg.id().trim();
        if id.is_empty() {
            push_error(
                &mut issues,
                "INVALID_SEGMENT_ID",
                format!("Segment #{idx} id must not be empty"),
                Some(&format!("{seg_field}.id")),
            );
        } else if !seen_ids.insert(id.to_string()) {
            push_error(
                &mut issues,
                "DUPLICATE_SEGMENT_ID",
                format!("Duplicate segment id '{id}'"),
                Some(&format!("{seg_field}.id")),
            );
        }

        let raw_path = seg.path().trim();
        let abs_path = if raw_path.is_empty() {
            push_error(
                &mut issues,
                "MISSING_FILE",
                format!("Segment '{id}' path must not be empty"),
                Some(&format!("{seg_field}.path")),
            );
            None
        } else {
            let resolved = resolve_storyboard_path(base_dir, raw_path);
            if !resolved.is_file() {
                push_error(
                    &mut issues,
                    "MISSING_FILE",
                    format!(
                        "Segment '{id}' media file does not exist: '{}'",
                        resolved.display()
                    ),
                    Some(&format!("{seg_field}.path")),
                );
                None
            } else {
                Some(resolved)
            }
        };

        let mut seg_effective: Option<f64> = None;
        match seg {
            Segment::Image { duration_sec, .. } => {
                if !duration_sec.is_finite() || *duration_sec <= 0.0 {
                    push_error(
                        &mut issues,
                        "INVALID_DURATION",
                        format!(
                            "Image segment '{id}' duration_sec must be > 0, got {duration_sec}"
                        ),
                        Some(&format!("{seg_field}.duration_sec")),
                    );
                } else {
                    seg_effective = Some(*duration_sec);
                }
            }
            Segment::Clip {
                in_sec,
                out_sec,
                duration_sec,
                speed,
                loop_clip,
                audio_gain_db,
                ..
            } => {
                if !speed.is_finite() || *speed <= 0.0 {
                    push_error(
                        &mut issues,
                        "INVALID_SPEED",
                        format!("Clip segment '{id}' speed must be > 0, got {speed}"),
                        Some(&format!("{seg_field}.speed")),
                    );
                }
                if !in_sec.is_finite() || *in_sec < 0.0 {
                    push_error(
                        &mut issues,
                        "INVALID_TIMING",
                        format!("Clip segment '{id}' in_sec must be >= 0, got {in_sec}"),
                        Some(&format!("{seg_field}.in_sec")),
                    );
                }
                if !audio_gain_db.is_finite() {
                    push_error(
                        &mut issues,
                        "INVALID_GAIN",
                        format!("Clip segment '{id}' audio_gain_db must be finite"),
                        Some(&format!("{seg_field}.audio_gain_db")),
                    );
                }
                if let Some(out) = out_sec {
                    if !out.is_finite() || *out <= *in_sec {
                        push_error(
                            &mut issues,
                            "INVALID_TIMING",
                            format!(
                                "Clip segment '{id}' out_sec ({out}) must be greater than in_sec ({in_sec})"
                            ),
                            Some(&format!("{seg_field}.out_sec")),
                        );
                    }
                }
                if let Some(dur) = duration_sec {
                    if !dur.is_finite() || *dur <= 0.0 {
                        push_error(
                            &mut issues,
                            "INVALID_DURATION",
                            format!("Clip segment '{id}' duration_sec must be > 0, got {dur}"),
                            Some(&format!("{seg_field}.duration_sec")),
                        );
                    }
                }
                if *loop_clip && duration_sec.is_none() {
                    push_error(
                        &mut issues,
                        "LOOP_REQUIRES_DURATION",
                        format!("Clip segment '{id}' has loop=true and requires duration_sec"),
                        Some(&format!("{seg_field}.duration_sec")),
                    );
                }

                let mut probed_clip_dur: Option<f64> = None;
                if let (Some(tools), Some(path)) = (tools_opt.filter(|_| has_ffprobe), &abs_path) {
                    match probe_media_with_tools(tools, path) {
                        Ok(meta) if meta.duration_secs > 0.0 => {
                            probed_clip_dur = Some(meta.duration_secs);
                            if *in_sec >= meta.duration_secs {
                                push_error(
                                    &mut issues,
                                    "INVALID_TIMING",
                                    format!(
                                        "Clip segment '{id}' in_sec ({in_sec:.2}s) exceeds clip duration ({:.2}s)",
                                        meta.duration_secs
                                    ),
                                    Some(&format!("{seg_field}.in_sec")),
                                );
                            }
                        }
                        Ok(_) => {}
                        Err(err) => push_error(
                            &mut issues,
                            "PROBE_FAILED",
                            format!("Failed to probe clip '{}': {err}", path.display()),
                            Some(&format!("{seg_field}.path")),
                        ),
                    }
                }

                seg_effective = seg.effective_duration_sec(probed_clip_dur);
                if seg_effective.is_none() && !(*loop_clip && duration_sec.is_none()) {
                    push_warning(
                        &mut issues,
                        "UNKNOWN_SEGMENT_DURATION",
                        format!(
                            "Could not determine effective duration for clip '{id}' without out_sec, duration_sec, or ffprobe"
                        ),
                        Some(&seg_field),
                    );
                }
            }
        }

        if let Some(dur) = seg_effective {
            segments_total_sec += dur;
            last_segment_duration_sec = Some(dur);
        }
    }

    // Master voiceover duration vs segments duration check (±0.5 s tolerance)
    let delta_sec = voiceover_sec.map(|vo| segments_total_sec - vo);
    if let (Some(vo_sec), Some(delta)) = (voiceover_sec, delta_sec) {
        if delta.abs() > DURATION_TOLERANCE_SEC {
            if !storyboard.auto_fit_last {
                push_error(
                    &mut issues,
                    "DURATION_MISMATCH",
                    format!(
                        "Segments total ({segments_total_sec:.2}s) differs from voiceover ({vo_sec:.2}s) by {delta:+.2}s (tolerance ±{DURATION_TOLERANCE_SEC:.1}s)"
                    ),
                    Some("segments"),
                );
            } else {
                let can_fit =
                    last_segment_duration_sec.is_some_and(|last_dur| (last_dur - delta) > 0.05);
                if !can_fit {
                    push_error(
                        &mut issues,
                        "DURATION_MISMATCH",
                        format!(
                            "auto_fit_last cannot absorb delta {delta:+.2}s on the final segment (voiceover={vo_sec:.2}s, segments={segments_total_sec:.2}s)"
                        ),
                        Some("segments"),
                    );
                } else {
                    push_warning(
                        &mut issues,
                        "AUTO_FIT_LAST_ACTIVE",
                        format!(
                            "auto_fit_last will adjust final segment by {:+.2}s to match voiceover ({vo_sec:.2}s)",
                            -delta
                        ),
                        Some("auto_fit_last"),
                    );
                }
            }
        }
    }

    // Shorts validation
    let mut seen_shorts: HashSet<String> = HashSet::new();
    for (idx, short) in storyboard.shorts.iter().enumerate() {
        let short_field = format!("shorts[{idx}]");
        let trimmed_name = short.name.trim();
        if trimmed_name.is_empty() {
            push_error(
                &mut issues,
                "INVALID_SHORT_NAME",
                format!("Short #{idx} name must not be empty"),
                Some(&format!("{short_field}.name")),
            );
        } else {
            let safe = sanitize_filename_part(trimmed_name);
            if !seen_shorts.insert(safe) {
                push_error(
                    &mut issues,
                    "DUPLICATE_SHORT_NAME",
                    format!("Duplicate short name '{trimmed_name}'"),
                    Some(&format!("{short_field}.name")),
                );
            }
        }

        if !short.start_sec.is_finite()
            || !short.end_sec.is_finite()
            || short.start_sec < 0.0
            || short.end_sec <= short.start_sec
        {
            push_error(
                &mut issues,
                "INVALID_SHORT_RANGE",
                format!(
                    "Short '{}' must satisfy 0.0 <= start_sec ({}) < end_sec ({})",
                    short.name, short.start_sec, short.end_sec
                ),
                Some(&short_field),
            );
        } else if let Some(vo_sec) = voiceover_sec {
            if short.end_sec > vo_sec + 1e-3 {
                push_error(
                    &mut issues,
                    "SHORT_OUT_OF_BOUNDS",
                    format!(
                        "Short '{}' end_sec ({:.2}s) exceeds voiceover duration ({vo_sec:.2}s)",
                        short.name, short.end_sec
                    ),
                    Some(&format!("{short_field}.end_sec")),
                );
            }
        }
    }

    let valid = !issues.iter().any(|i| i.severity == "error");
    ValidationReport {
        valid,
        voiceover_sec,
        segments_total_sec,
        delta_sec,
        issues,
    }
}

/// Helper that validates a storyboard with an externally provided voiceover duration (used by tests
/// and pure validation checks without invoking `ffprobe`).
pub fn validate_storyboard_with_known_voiceover(
    storyboard: &Storyboard,
    base_dir: &Path,
    known_voiceover_sec: f64,
) -> ValidationReport {
    let mut report = validate_storyboard_loaded(None, storyboard, base_dir);
    report.voiceover_sec = Some(known_voiceover_sec);
    let delta = report.segments_total_sec - known_voiceover_sec;
    report.delta_sec = Some(delta);

    if delta.abs() > DURATION_TOLERANCE_SEC {
        if !storyboard.auto_fit_last {
            push_error(
                &mut report.issues,
                "DURATION_MISMATCH",
                format!(
                    "Segments total ({:.2}s) differs from voiceover ({known_voiceover_sec:.2}s) by {delta:+.2}s (tolerance ±{DURATION_TOLERANCE_SEC:.1}s)",
                    report.segments_total_sec
                ),
                Some("segments"),
            );
        } else {
            let last_dur = storyboard
                .segments
                .last()
                .and_then(|seg| seg.effective_duration_sec(None));
            if !last_dur.is_some_and(|d| (d - delta) > 0.05) {
                push_error(
                    &mut report.issues,
                    "DURATION_MISMATCH",
                    format!("auto_fit_last cannot absorb delta {delta:+.2}s on the final segment"),
                    Some("segments"),
                );
            }
        }
    }

    for (idx, short) in storyboard.shorts.iter().enumerate() {
        if short.end_sec.is_finite() && short.end_sec > known_voiceover_sec + 1e-3 {
            push_error(
                &mut report.issues,
                "SHORT_OUT_OF_BOUNDS",
                format!(
                    "Short '{}' end_sec ({:.2}s) exceeds voiceover duration ({known_voiceover_sec:.2}s)",
                    short.name, short.end_sec
                ),
                Some(&format!("shorts[{idx}].end_sec")),
            );
        }
    }

    report.valid = !report.issues.iter().any(|i| i.severity == "error");
    report
}

fn push_error(
    issues: &mut Vec<ValidationIssue>,
    code: &str,
    message: impl Into<String>,
    field: Option<&str>,
) {
    issues.push(ValidationIssue {
        code: code.to_string(),
        severity: "error".to_string(),
        message: message.into(),
        field: field.map(str::to_string),
    });
}

fn push_warning(
    issues: &mut Vec<ValidationIssue>,
    code: &str,
    message: impl Into<String>,
    field: Option<&str>,
) {
    issues.push(ValidationIssue {
        code: code.to_string(),
        severity: "warning".to_string(),
        message: message.into(),
        field: field.map(str::to_string),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{KenBurnsZoom, Resolution, ShortSpec};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static VAL_SEQ: AtomicU64 = AtomicU64::new(0);

    fn make_episode_dir(label: &str) -> PathBuf {
        let seq = VAL_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "storyforge_validate_{label}_{}_{}",
            std::process::id(),
            seq
        ));
        fs::create_dir_all(dir.join("assets")).expect("create assets");
        fs::write(dir.join("assets/voiceover.mp3"), b"vo").expect("vo");
        fs::write(dir.join("assets/still.png"), b"img").expect("img");
        fs::write(dir.join("assets/clip.mp4"), b"vid").expect("vid");
        dir
    }

    #[test]
    fn validates_duration_mismatch_tolerance_and_auto_fit_last() {
        let dir = make_episode_dir("dur");
        let mut sb = Storyboard {
            segments: vec![
                Segment::Image {
                    id: "seg-1".to_string(),
                    path: "assets/still.png".to_string(),
                    duration_sec: 10.0,
                    zoom: KenBurnsZoom::In,
                    label: String::new(),
                },
                Segment::Clip {
                    id: "seg-2".to_string(),
                    path: "assets/clip.mp4".to_string(),
                    in_sec: 0.0,
                    out_sec: Some(5.0),
                    duration_sec: None,
                    speed: 1.0,
                    loop_clip: false,
                    mute: true,
                    audio_gain_db: -12.0,
                    label: String::new(),
                },
            ],
            ..Storyboard::default()
        };

        // Within ±0.5s tolerance -> valid
        let ok = validate_storyboard_with_known_voiceover(&sb, &dir, 15.4);
        assert!(ok.valid, "issues: {:?}", ok.issues);
        assert!((ok.delta_sec.expect("delta") - (-0.4)).abs() < 1e-6);

        // Outside ±0.5s tolerance without auto_fit_last -> DURATION_MISMATCH error
        let mismatch = validate_storyboard_with_known_voiceover(&sb, &dir, 18.0);
        assert!(!mismatch.valid);
        assert!(mismatch
            .issues
            .iter()
            .any(|i| i.code == "DURATION_MISMATCH" && i.severity == "error"));
        assert!((mismatch.delta_sec.expect("delta") - (-3.0)).abs() < 1e-6);

        // With auto_fit_last = true -> valid
        sb.auto_fit_last = true;
        let autofit = validate_storyboard_with_known_voiceover(&sb, &dir, 18.0);
        assert!(autofit.valid, "issues: {:?}", autofit.issues);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn catches_schema_loop_odd_resolution_and_shorts_errors() {
        let dir = make_episode_dir("errors");
        let sb = Storyboard {
            fps: 0,
            resolution: Resolution {
                width: 1921,
                height: 1080,
            },
            segments: vec![Segment::Clip {
                id: "seg-loop".to_string(),
                path: "assets/clip.mp4".to_string(),
                in_sec: 5.0,
                out_sec: Some(3.0),
                duration_sec: None,
                speed: 0.0,
                loop_clip: true,
                mute: true,
                audio_gain_db: -12.0,
                label: String::new(),
            }],
            shorts: vec![
                ShortSpec {
                    name: "s1".to_string(),
                    start_sec: 10.0,
                    end_sec: 5.0,
                    subtitle_style: None,
                },
                ShortSpec {
                    name: "s1".to_string(),
                    start_sec: 0.0,
                    end_sec: 25.0,
                    subtitle_style: None,
                },
            ],
            ..Storyboard::default()
        };

        let report = validate_storyboard_with_known_voiceover(&sb, &dir, 15.0);
        assert!(!report.valid);
        let codes: Vec<&str> = report.issues.iter().map(|i| i.code.as_str()).collect();
        assert!(codes.contains(&"INVALID_FPS"));
        assert!(codes.contains(&"INVALID_RESOLUTION"));
        assert!(codes.contains(&"INVALID_SPEED"));
        assert!(codes.contains(&"INVALID_TIMING"));
        assert!(codes.contains(&"LOOP_REQUIRES_DURATION"));
        assert!(codes.contains(&"INVALID_SHORT_RANGE"));
        assert!(codes.contains(&"DUPLICATE_SHORT_NAME"));
        assert!(codes.contains(&"SHORT_OUT_OF_BOUNDS"));

        let _ = fs::remove_dir_all(&dir);
    }
}
