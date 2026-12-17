//! ASS (Advanced SubStation Alpha) subtitle generator supporting `"karaoke"` and `"classic"` modes.
//!
//! Converts Whisper word-level timestamps from [`leonardo_core::models::TranscriptSegment`] into
//! styled `.ass` subtitle files for either full 16:9 episodes or time-windowed 9:16 Shorts shifted
//! to `0.0`.

use std::fmt::Write as _;
use std::path::Path;

use leonardo_core::fs_util::atomic_write;
use leonardo_core::models::{TranscriptSegment, TranscriptWord};

use crate::error::Result;
use crate::schema::{SubtitleConfig, SubtitleStyle};

/// Maximum gap in seconds between consecutive words in the same karaoke chunk to bridge seamlessly.
const KARAOKE_INTER_WORD_BRIDGE_SECS: f64 = 0.45;

/// Minimum dialogue display duration in seconds so libass never drops zero-length events.
const MIN_EVENT_DURATION_SECS: f64 = 0.04;

/// Converts a CSS hex color (`#RRGGBB` or `RRGGBB`) into an ASS BGR color string (`&H00BBGGRR`).
///
/// Falls back to `fallback` (or white `&H00FFFFFF`) if `hex` is malformed.
pub fn hex_to_ass_color(hex: &str, fallback: &str) -> String {
    let trimmed = hex.trim().trim_start_matches('#');
    if trimmed.len() == 6 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        let rr = &trimmed[0..2].to_ascii_uppercase();
        let gg = &trimmed[2..4].to_ascii_uppercase();
        let bb = &trimmed[4..6].to_ascii_uppercase();
        return format!("&H00{bb}{gg}{rr}");
    }
    fallback.to_string()
}

/// Formats a non-negative timestamp in seconds as an ASS timestamp (`H:MM:SS.cc`).
pub fn format_ass_timestamp(secs: f64) -> String {
    let clamped = if secs.is_finite() && secs > 0.0 {
        secs
    } else {
        0.0
    };
    let total_cs = (clamped * 100.0).round() as u64;
    let cs = total_cs % 100;
    let total_secs = total_cs / 100;
    let s = total_secs % 60;
    let total_mins = total_secs / 60;
    let m = total_mins % 60;
    let h = total_mins / 60;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

/// Escapes special ASS control characters inside dialogue text.
fn escape_ass_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\r' => {}
            '\n' => out.push_str("\\N"),
            other => out.push(other),
        }
    }
    out
}

#[derive(Debug, Clone)]
struct ShiftedWord {
    text: String,
    start_secs: f64,
    end_secs: f64,
}

/// Generates a complete `.ass` document covering `[window_start, window_end]` shifted to `0.0`.
///
/// - In [`SubtitleStyle::Karaoke`] mode, groups overlapping Whisper [`TranscriptWord`]s into
///   `words_per_chunk` (clamped to `2..=4`) chunks and emits one `Dialogue` event per active word
///   highlighting it with `config.highlight_color` (`{\c&H...&}`) while non-active words remain
///   `config.primary_color`. Falls back cleanly to segment text when `words` is empty.
/// - In [`SubtitleStyle::Classic`] mode, emits clean centered chunk/segment text without per-word
///   color highlights.
pub fn generate_ass_subtitles(
    segments: &[TranscriptSegment],
    config: &SubtitleConfig,
    style_override: Option<SubtitleStyle>,
    play_res_x: u32,
    play_res_y: u32,
    window_start: f64,
    window_end: f64,
) -> String {
    let style = style_override.unwrap_or(config.style);
    let primary_ass = hex_to_ass_color(&config.primary_color, "&H00FFFFFF");
    let highlight_ass = hex_to_ass_color(&config.highlight_color, "&H0015CCFA");
    let outline_ass = hex_to_ass_color(&config.outline_color, "&H00000000");
    let font_name = if config.font_name.trim().is_empty() {
        "Montserrat"
    } else {
        config.font_name.trim()
    };
    let font_size = config.font_size.max(12);
    let outline_width = config.outline_width;
    let margin_v = config.margin_bottom.min(play_res_y.saturating_div(2));
    let margin_lr = (play_res_x / 16).max(32);
    let chunk_size = config.words_per_chunk.clamp(2, 4);

    let mut ass = String::with_capacity(2048);
    let _ = writeln!(ass, "[Script Info]");
    let _ = writeln!(ass, "ScriptType: v4.00+");
    let _ = writeln!(ass, "WrapStyle: 0");
    let _ = writeln!(ass, "ScaledBorderAndShadow: yes");
    let _ = writeln!(ass, "PlayResX: {play_res_x}");
    let _ = writeln!(ass, "PlayResY: {play_res_y}");
    let _ = writeln!(ass);
    let _ = writeln!(ass, "[V4+ Styles]");
    let _ = writeln!(
        ass,
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding"
    );
    let _ = writeln!(
        ass,
        "Style: Default,{font_name},{font_size},{primary_ass},{highlight_ass},{outline_ass},\
         &H64000000,-1,0,0,0,100,100,0,0,1,{outline_width},2,2,{margin_lr},{margin_lr},{margin_v},1"
    );
    let _ = writeln!(ass);
    let _ = writeln!(ass, "[Events]");
    let _ = writeln!(
        ass,
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"
    );

    if !window_start.is_finite() || !window_end.is_finite() || window_end <= window_start {
        return ass;
    }

    let window_duration = window_end - window_start;

    for segment in segments {
        if segment.excluded {
            continue;
        }
        let seg_overlap_start = segment.start_secs.max(window_start);
        let seg_overlap_end = segment.end_secs.min(window_end);
        if seg_overlap_end <= seg_overlap_start + 1e-6 {
            continue;
        }

        let shifted_words = collect_shifted_words(&segment.words, window_start, window_end);

        if shifted_words.is_empty() {
            let trimmed = segment.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let start = (seg_overlap_start - window_start).max(0.0);
            let end = (seg_overlap_end - window_start)
                .max(start + MIN_EVENT_DURATION_SECS)
                .min(window_duration);
            if end > start + 1e-4 {
                push_dialogue(&mut ass, start, end, &escape_ass_text(trimmed));
            }
            continue;
        }

        for chunk in shifted_words.chunks(chunk_size) {
            if chunk.is_empty() {
                continue;
            }
            match style {
                SubtitleStyle::Karaoke => {
                    emit_karaoke_chunk(
                        &mut ass,
                        chunk,
                        &primary_ass,
                        &highlight_ass,
                        window_duration,
                    );
                }
                SubtitleStyle::Classic => {
                    let start = chunk[0].start_secs;
                    let last = &chunk[chunk.len() - 1];
                    let end = last
                        .end_secs
                        .max(start + MIN_EVENT_DURATION_SECS)
                        .min(window_duration);
                    if end > start + 1e-4 {
                        let line = chunk
                            .iter()
                            .map(|w| escape_ass_text(&w.text))
                            .collect::<Vec<_>>()
                            .join(" ");
                        push_dialogue(&mut ass, start, end, &line);
                    }
                }
            }
        }
    }

    ass
}

/// Atomically generates and writes an `.ass` subtitle file to `out_path`.
#[allow(clippy::too_many_arguments)]
pub fn write_ass_subtitles(
    out_path: &Path,
    segments: &[TranscriptSegment],
    config: &SubtitleConfig,
    style_override: Option<SubtitleStyle>,
    play_res_x: u32,
    play_res_y: u32,
    window_start: f64,
    window_end: f64,
) -> Result<()> {
    let content = generate_ass_subtitles(
        segments,
        config,
        style_override,
        play_res_x,
        play_res_y,
        window_start,
        window_end,
    );
    atomic_write(out_path, content.as_bytes())?;
    Ok(())
}

fn collect_shifted_words(
    words: &[TranscriptWord],
    window_start: f64,
    window_end: f64,
) -> Vec<ShiftedWord> {
    let mut result = Vec::new();
    for word in words {
        let trimmed = word.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let overlap_start = word.start_secs.max(window_start);
        let overlap_end = word.end_secs.min(window_end);
        if overlap_end <= overlap_start + 1e-6 {
            continue;
        }
        result.push(ShiftedWord {
            text: trimmed.to_string(),
            start_secs: (overlap_start - window_start).max(0.0),
            end_secs: (overlap_end - window_start).max(0.0),
        });
    }
    result
}

fn emit_karaoke_chunk(
    ass: &mut String,
    chunk: &[ShiftedWord],
    primary_ass: &str,
    highlight_ass: &str,
    window_duration: f64,
) {
    for (active_idx, word) in chunk.iter().enumerate() {
        let start = word.start_secs;
        let mut end = word.end_secs.max(start + MIN_EVENT_DURATION_SECS);
        if let Some(next) = chunk.get(active_idx + 1) {
            let gap = next.start_secs - end;
            if (gap > 0.0 && gap <= KARAOKE_INTER_WORD_BRIDGE_SECS)
                || (next.start_secs > start && end > next.start_secs)
            {
                end = next.start_secs;
            }
        }
        end = end.min(window_duration);
        if end <= start + 1e-4 {
            continue;
        }

        let mut line = String::new();
        for (idx, item) in chunk.iter().enumerate() {
            if idx > 0 {
                line.push(' ');
            }
            let escaped = escape_ass_text(&item.text);
            if idx == active_idx {
                let _ = write!(
                    line,
                    "{{\\c{highlight_ass}&}}{escaped}{{\\c{primary_ass}&}}"
                );
            } else {
                line.push_str(&escaped);
            }
        }

        push_dialogue(ass, start, end, &line);
    }
}

fn push_dialogue(ass: &mut String, start_secs: f64, end_secs: f64, text: &str) {
    let start_ts = format_ass_timestamp(start_secs);
    let end_ts = format_ass_timestamp(end_secs);
    let _ = writeln!(
        ass,
        "Dialogue: 0,{start_ts},{end_ts},Default,,0,0,0,,{text}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_segments() -> Vec<TranscriptSegment> {
        vec![TranscriptSegment {
            id: 0,
            start_secs: 10.0,
            end_secs: 13.0,
            text: "Rom fiel im Jahr 476".to_string(),
            words: vec![
                TranscriptWord {
                    text: "Rom".to_string(),
                    start_secs: 10.0,
                    end_secs: 10.5,
                    is_filler: false,
                },
                TranscriptWord {
                    text: "fiel".to_string(),
                    start_secs: 10.5,
                    end_secs: 11.0,
                    is_filler: false,
                },
                TranscriptWord {
                    text: "im".to_string(),
                    start_secs: 11.0,
                    end_secs: 11.4,
                    is_filler: false,
                },
                TranscriptWord {
                    text: "Jahr".to_string(),
                    start_secs: 11.5,
                    end_secs: 12.1,
                    is_filler: false,
                },
                TranscriptWord {
                    text: "476".to_string(),
                    start_secs: 12.1,
                    end_secs: 13.0,
                    is_filler: false,
                },
            ],
            excluded: false,
        }]
    }

    #[test]
    fn hex_to_ass_color_swaps_rgb_to_bgr() {
        assert_eq!(hex_to_ass_color("#FACC15", "&H00FFFFFF"), "&H0015CCFA");
        assert_eq!(hex_to_ass_color("#FFFFFF", "&H00000000"), "&H00FFFFFF");
        assert_eq!(hex_to_ass_color("#000000", "&H00FFFFFF"), "&H00000000");
        assert_eq!(hex_to_ass_color("invalid", "&H00FFFFFF"), "&H00FFFFFF");
    }

    #[test]
    fn format_ass_timestamp_formats_centiseconds() {
        assert_eq!(format_ass_timestamp(0.0), "0:00:00.00");
        assert_eq!(format_ass_timestamp(65.432), "0:01:05.43");
        assert_eq!(format_ass_timestamp(3661.05), "1:01:01.05");
    }

    #[test]
    fn karaoke_mode_chunks_words_highlights_active_word_and_shifts_window() {
        let segments = sample_segments();
        let config = SubtitleConfig {
            style: SubtitleStyle::Karaoke,
            words_per_chunk: 3,
            primary_color: "#FFFFFF".to_string(),
            highlight_color: "#FACC15".to_string(),
            ..SubtitleConfig::default()
        };

        let ass = generate_ass_subtitles(&segments, &config, None, 1080, 1920, 10.0, 15.0);
        assert!(ass.contains("PlayResX: 1080"));
        assert!(ass.contains("PlayResY: 1920"));
        assert!(ass.contains("&H0015CCFA"));

        let dialogues: Vec<&str> = ass
            .lines()
            .filter(|line| line.starts_with("Dialogue:"))
            .collect();
        // 5 words in chunks of 3 + 2 => 5 active-word dialogue events.
        assert_eq!(dialogues.len(), 5);
        assert!(dialogues[0].contains("0:00:00.00,0:00:00.50"));
        assert!(dialogues[0].contains("{\\c&H0015CCFA&}Rom{\\c&H00FFFFFF&} fiel im"));
        assert!(dialogues[1].contains("Rom {\\c&H0015CCFA&}fiel{\\c&H00FFFFFF&} im"));
        assert!(dialogues[3].contains("{\\c&H0015CCFA&}Jahr{\\c&H00FFFFFF&} 476"));
    }

    #[test]
    fn classic_mode_emits_clean_chunks_without_highlight_tags() {
        let segments = sample_segments();
        let config = SubtitleConfig::default();

        let ass = generate_ass_subtitles(
            &segments,
            &config,
            Some(SubtitleStyle::Classic),
            1080,
            1920,
            10.0,
            15.0,
        );
        let dialogues: Vec<&str> = ass
            .lines()
            .filter(|line| line.starts_with("Dialogue:"))
            .collect();
        // Chunks of 3 + 2 => 2 dialogue events without color override tags.
        assert_eq!(dialogues.len(), 2);
        assert!(!dialogues[0].contains("\\c&H"));
        assert!(dialogues[0].ends_with(",,Rom fiel im"));
        assert!(dialogues[1].ends_with(",,Jahr 476"));
    }

    #[test]
    fn falls_back_to_segment_text_when_words_are_empty() {
        let segments = [TranscriptSegment {
            id: 0,
            start_secs: 2.0,
            end_secs: 5.0,
            text: "Fallback text without words".to_string(),
            words: Vec::new(),
            excluded: false,
        }];
        let config = SubtitleConfig::default();

        let ass = generate_ass_subtitles(&segments, &config, None, 1920, 1080, 1.0, 6.0);
        let dialogues: Vec<&str> = ass
            .lines()
            .filter(|line| line.starts_with("Dialogue:"))
            .collect();
        assert_eq!(dialogues.len(), 1);
        assert!(dialogues[0].contains("0:00:01.00,0:00:04.00"));
        assert!(dialogues[0].ends_with(",,Fallback text without words"));
    }
}
