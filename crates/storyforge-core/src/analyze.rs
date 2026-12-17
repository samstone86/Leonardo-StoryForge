//! Voiceover analysis: duration probing, Whisper word-level transcription, chapter-pause
//! detection, and sibling `.srt` + `.ass` export.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use leonardo_core::models::{AnalysisCacheKey, TranscriptSegment, WhisperModelSize};
use leonardo_core::probe::probe_audio_duration_with_tools;
use leonardo_core::whisper::{export_srt_to_file, transcribe_media_with_whisper, SrtClipPlacement};
use leonardo_core::ToolPaths;

use crate::error::{Result, StoryforgeError};
use crate::schema::{save_transcript_analysis, ChapterPause, SubtitleConfig, TranscriptAnalysis};
use crate::subtitles::write_ass_subtitles;
use crate::tools::whisper_model_size_label;

/// Detects natural chapter/scene pauses (`gap >= min_pause_sec`) between consecutive spoken
/// [`TranscriptSegment`]s.
pub fn detect_chapter_pauses(
    segments: &[TranscriptSegment],
    min_pause_sec: f64,
) -> Vec<ChapterPause> {
    if !min_pause_sec.is_finite() || min_pause_sec <= 0.0 {
        return Vec::new();
    }

    let mut active: Vec<&TranscriptSegment> = segments
        .iter()
        .filter(|seg| {
            !seg.excluded
                && seg.start_secs.is_finite()
                && seg.end_secs.is_finite()
                && seg.end_secs >= seg.start_secs
        })
        .collect();
    active.sort_by(|a, b| a.start_secs.total_cmp(&b.start_secs));

    let mut pauses = Vec::new();
    let mut prev_end: Option<f64> = None;

    for seg in active {
        if let Some(last_end) = prev_end {
            let gap = seg.start_secs - last_end;
            if gap + 1e-6 >= min_pause_sec {
                pauses.push(ChapterPause {
                    start_sec: last_end,
                    end_sec: seg.start_secs,
                    duration_sec: gap,
                    suggested_anchor_sec: last_end + gap * 0.5,
                });
            }
        }
        prev_end = Some(prev_end.map_or(seg.end_secs, |e| e.max(seg.end_secs)));
    }

    pauses
}

/// Analyzes a master voiceover audio file:
/// 1. Probes exact duration via `leonardo_core::probe::probe_audio_duration_with_tools`.
/// 2. Transcribes word-level timestamps via `leonardo_core::whisper::transcribe_media_with_whisper`.
/// 3. Detects chapter pauses (`>= min_pause_sec`).
/// 4. Writes sibling `.srt` (via `leonardo_core::whisper::export_srt_to_file`), sibling `.ass`
///    (via [`crate::subtitles::write_ass_subtitles`]), and `out_transcript_path` atomically.
#[allow(clippy::too_many_arguments)]
pub fn analyze_voiceover(
    tools: &ToolPaths,
    voiceover_path: &Path,
    out_transcript_path: &Path,
    model_path: &Path,
    model_size: WhisperModelSize,
    language: &str,
    min_pause_sec: f64,
    cancel: &AtomicBool,
) -> Result<TranscriptAnalysis> {
    if cancel.load(Ordering::SeqCst) {
        return Err(StoryforgeError::Cancelled);
    }

    if !voiceover_path.is_file() {
        return Err(StoryforgeError::NotFound(format!(
            "Voiceover file not found: '{}'",
            voiceover_path.display()
        )));
    }
    if !model_path.is_file() {
        return Err(StoryforgeError::ModelNotFound(format!(
            "Whisper model file not found: '{}'",
            model_path.display()
        )));
    }

    let duration_sec = probe_audio_duration_with_tools(tools, voiceover_path)?;
    if cancel.load(Ordering::SeqCst) {
        return Err(StoryforgeError::Cancelled);
    }

    let meta =
        fs::metadata(voiceover_path).map_err(|err| StoryforgeError::io(voiceover_path, err))?;
    let modified_unix_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let cache_key = AnalysisCacheKey {
        source_path: voiceover_path.to_path_buf(),
        file_size: meta.len(),
        modified_unix_secs,
    };

    let transcript = transcribe_media_with_whisper(
        tools,
        voiceover_path,
        "voiceover",
        &cache_key,
        model_path,
        model_size,
        language,
        None,
        cancel,
    )?;

    if cancel.load(Ordering::SeqCst) {
        return Err(StoryforgeError::Cancelled);
    }

    let chapter_pauses = detect_chapter_pauses(&transcript.segments, min_pause_sec);

    let srt_path = out_transcript_path.with_extension("srt");
    let ass_path = out_transcript_path.with_extension("ass");

    let placement = SrtClipPlacement {
        timeline_start_secs: 0.0,
        source_in_secs: 0.0,
        source_out_secs: duration_sec,
        transcript: transcript.clone(),
    };
    export_srt_to_file(&srt_path, &[placement])?;

    write_ass_subtitles(
        &ass_path,
        &transcript.segments,
        &SubtitleConfig::default(),
        None,
        1080,
        1920,
        0.0,
        duration_sec,
    )?;

    let resolved_language = if transcript.language.trim().is_empty() {
        language.trim().to_string()
    } else {
        transcript.language
    };

    let analysis = TranscriptAnalysis {
        voiceover_path: voiceover_path.to_string_lossy().into_owned(),
        duration_sec,
        language: resolved_language,
        model: whisper_model_size_label(model_size).to_string(),
        srt_path: Some(srt_path.to_string_lossy().into_owned()),
        ass_path: Some(ass_path.to_string_lossy().into_owned()),
        chapter_pauses,
        segments: transcript.segments,
    };

    save_transcript_analysis(out_transcript_path, &analysis)?;
    Ok(analysis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_chapter_pauses_finds_gaps_above_threshold_and_ignores_excluded() {
        let segments = [
            TranscriptSegment {
                id: 0,
                start_secs: 0.0,
                end_secs: 4.0,
                text: "Intro".to_string(),
                words: Vec::new(),
                excluded: false,
            },
            TranscriptSegment {
                id: 1,
                start_secs: 4.5,
                end_secs: 5.0,
                text: "Excluded".to_string(),
                words: Vec::new(),
                excluded: true,
            },
            TranscriptSegment {
                id: 2,
                start_secs: 6.2,
                end_secs: 10.0,
                text: "Chapter 1".to_string(),
                words: Vec::new(),
                excluded: false,
            },
            TranscriptSegment {
                id: 3,
                start_secs: 10.8,
                end_secs: 14.0,
                text: "Short pause".to_string(),
                words: Vec::new(),
                excluded: false,
            },
            TranscriptSegment {
                id: 4,
                start_secs: 16.0,
                end_secs: 20.0,
                text: "Chapter 2".to_string(),
                words: Vec::new(),
                excluded: false,
            },
        ];

        let pauses = detect_chapter_pauses(&segments, 1.5);
        assert_eq!(pauses.len(), 2);
        assert!((pauses[0].start_sec - 4.0).abs() < 1e-6);
        assert!((pauses[0].end_sec - 6.2).abs() < 1e-6);
        assert!((pauses[0].duration_sec - 2.2).abs() < 1e-6);
        assert!((pauses[0].suggested_anchor_sec - 5.1).abs() < 1e-6);

        assert!((pauses[1].start_sec - 14.0).abs() < 1e-6);
        assert!((pauses[1].end_sec - 16.0).abs() < 1e-6);
        assert!((pauses[1].suggested_anchor_sec - 15.0).abs() < 1e-6);
    }
}
