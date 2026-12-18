//! Headless CLI (`storyforge`) for Leonardo StoryForge AI documentary & Shorts production.
//!
//! Exit codes:
//! - `0`: Success
//! - `2`: Storyboard validation failed (structured `ValidationReport` printed to stdout/stderr)
//! - `1`: Runtime, I/O, tool, or parsing error

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use clap::{Parser, Subcommand};
use serde::Serialize;
use storyforge_core::{
    analyze_voiceover, collect_setup_status, default_storyforge_bin_dir,
    default_storyforge_models_dir, discover_tools, download_whisper_binary_to_dir,
    download_whisper_model_to_dir, init_episode, parse_whisper_model_size, render_main_video,
    render_shorts, resolve_whisper_model, validate_storyboard, RenderMainOptions,
    RenderShortsOptions, SetupReport, StoryforgeError,
};

#[derive(Debug, Parser)]
#[command(
    name = "storyforge",
    version,
    about = "Leonardo StoryForge — headless AI documentary & 9:16 Shorts production CLI"
)]
struct Cli {
    /// Emit machine-readable JSON output on stdout.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Initialize a new episode directory with assets/, build/, output/, and starter storyboard.json.
    Init {
        /// Target episode directory to create.
        dir: PathBuf,

        /// Episode title written to storyboard.json.
        #[arg(long)]
        title: Option<String>,
    },

    /// Analyze a voiceover file with Whisper (word timestamps, chapter pauses, .srt & .ass).
    Analyze {
        /// Path to the master voiceover audio file.
        #[arg(long)]
        voiceover: PathBuf,

        /// Output path for transcript.json (sibling .srt and .ass are written alongside it).
        #[arg(long)]
        out: Option<PathBuf>,

        /// Whisper GGML model file path or size preset (tiny | base | small).
        #[arg(long)]
        model: Option<String>,

        /// ISO language code passed to whisper-cli (e.g. "de", "en", or "auto").
        #[arg(long, default_value = "auto")]
        language: String,

        /// Minimum silence gap in seconds to report as a chapter pause.
        #[arg(long, default_value_t = 1.5)]
        min_pause_sec: f64,
    },

    /// Validate storyboard.json schema, files, voiceover duration tolerance, and Shorts ranges.
    Validate {
        /// Path to storyboard.json.
        #[arg(long)]
        storyboard: PathBuf,
    },

    /// Render the main 16:9 episode video using segment hash caching, lossless concat, and audio mix.
    Render {
        /// Path to storyboard.json.
        #[arg(long)]
        storyboard: PathBuf,

        /// Prefer NVIDIA NVENC (h264_nvenc) strictly-LGPL hardware encoder when available.
        #[arg(long)]
        nvenc: bool,

        /// Ignore cached segment MP4s in build/ and re-encode every segment.
        #[arg(long)]
        no_cache: bool,

        /// Burn .ass subtitles into the 16:9 video instead of writing a sidecar .srt file.
        #[arg(long)]
        burn_subtitles: bool,

        /// Optional custom output MP4 path.
        #[arg(long)]
        out: Option<PathBuf>,
    },

    /// Render native 9:16 YouTube Shorts from original storyboard assets with burned-in .ass subtitles.
    Shorts {
        /// Path to storyboard.json.
        #[arg(long)]
        storyboard: PathBuf,

        /// Prefer NVIDIA NVENC (h264_nvenc) strictly-LGPL hardware encoder when available.
        #[arg(long)]
        nvenc: bool,

        /// Render only the named short from storyboard.shorts[].
        #[arg(long)]
        only: Option<String>,

        /// Optional custom output directory for rendered Shorts.
        #[arg(long)]
        out_dir: Option<PathBuf>,
    },

    /// Check FFmpeg/Whisper availability and optionally install whisper-cli or a GGML model.
    Setup {
        /// Download a Whisper GGML model (tiny | base | small) into StoryForge's models directory.
        #[arg(long)]
        model: Option<String>,

        /// Download the prebuilt whisper-cli binary into StoryForge's bin directory.
        #[arg(long)]
        install_whisper: bool,

        /// Re-download requested assets even if they already exist on disk.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Serialize)]
struct JsonErrorPayload {
    error: String,
    code: String,
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    run_cli(cli)
}

fn run_cli(cli: Cli) -> ExitCode {
    let json_mode = cli.json;
    let cancel = AtomicBool::new(false);
    let extra_bins = discover_extra_bin_dirs();
    let tools = discover_tools(&extra_bins);

    match cli.command {
        Commands::Init { dir, title } => match init_episode(&dir, title.as_deref()) {
            Ok(result) => {
                if json_mode {
                    print_json(&result)
                } else {
                    println!(
                        "Initialized episode '{}' at {}",
                        result.storyboard.title,
                        result.storyboard_path.display()
                    );
                    ExitCode::SUCCESS
                }
            }
            Err(err) => handle_error(err, json_mode),
        },

        Commands::Analyze {
            voiceover,
            out,
            model,
            language,
            min_pause_sec,
        } => {
            let out_path = out.unwrap_or_else(|| default_transcript_output_path(&voiceover));
            let resolved_model = match resolve_whisper_model(model.as_deref(), &[]) {
                Ok(pair) => pair,
                Err(err) => return handle_error(err, json_mode),
            };

            match analyze_voiceover(
                &tools,
                &voiceover,
                &out_path,
                &resolved_model.0,
                resolved_model.1,
                &language,
                min_pause_sec,
                &cancel,
            ) {
                Ok(analysis) => {
                    if json_mode {
                        print_json(&analysis)
                    } else {
                        println!(
                            "Analyzed voiceover ({:.2}s, {} segments, {} chapter pauses) -> {}",
                            analysis.duration_sec,
                            analysis.segments.len(),
                            analysis.chapter_pauses.len(),
                            out_path.display()
                        );
                        ExitCode::SUCCESS
                    }
                }
                Err(err) => handle_error(err, json_mode),
            }
        }

        Commands::Validate { storyboard } => match validate_storyboard(Some(&tools), &storyboard) {
            Ok(report) => {
                let code = if report.valid {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(2)
                };
                if json_mode {
                    if print_json(&report) != ExitCode::SUCCESS {
                        return ExitCode::from(1);
                    }
                    code
                } else {
                    print_validation_human(&report);
                    code
                }
            }
            Err(err) => handle_error(err, json_mode),
        },

        Commands::Render {
            storyboard,
            nvenc,
            no_cache,
            burn_subtitles,
            out,
        } => {
            let options = RenderMainOptions {
                use_nvenc: nvenc,
                no_cache,
                burn_subtitles,
                output_override: out,
            };

            match render_main_video(&tools, &storyboard, &options, &cancel, |prog| {
                if !json_mode {
                    eprintln!(
                        "[{:.0}%] {} ({}/{}) {}",
                        prog.percent,
                        prog.phase,
                        prog.current_step,
                        prog.total_steps,
                        prog.current_item.as_deref().unwrap_or("")
                    );
                }
            }) {
                Ok(summary) => {
                    if json_mode {
                        print_json(&summary)
                    } else {
                        println!(
                            "Rendered 16:9 video -> {} ({:.2}s, encoder={}, rendered={}, cached={})",
                            summary.output_path.display(),
                            summary.duration_secs,
                            summary.encoder_used,
                            summary.segments_rendered,
                            summary.segments_cached
                        );
                        ExitCode::SUCCESS
                    }
                }
                Err(err) => handle_error(err, json_mode),
            }
        }

        Commands::Shorts {
            storyboard,
            nvenc,
            only,
            out_dir,
        } => {
            let options = RenderShortsOptions {
                use_nvenc: nvenc,
                only_name: only,
                out_dir_override: out_dir,
            };

            match render_shorts(&tools, &storyboard, &options, &cancel, |prog| {
                if !json_mode {
                    eprintln!(
                        "[{:.0}%] {} ({}/{}) {}",
                        prog.percent,
                        prog.phase,
                        prog.current_step,
                        prog.total_steps,
                        prog.current_item.as_deref().unwrap_or("")
                    );
                }
            }) {
                Ok(summary) => {
                    if json_mode {
                        print_json(&summary)
                    } else {
                        for item in &summary.outputs {
                            println!(
                                "Rendered Short '{}' -> {} ({:.2}s, encoder={})",
                                item.name,
                                item.output_path.display(),
                                item.duration_secs,
                                item.encoder_used
                            );
                        }
                        ExitCode::SUCCESS
                    }
                }
                Err(err) => handle_error(err, json_mode),
            }
        }

        Commands::Setup {
            model,
            install_whisper,
            force,
        } => {
            let mut downloaded_model = None;
            let mut installed_whisper_cli = None;

            if let Some(raw_model) = model {
                let Some(size) = parse_whisper_model_size(&raw_model) else {
                    return handle_error(
                        StoryforgeError::InvalidInput(format!(
                            "Unrecognized Whisper model '{raw_model}'. Expected one of: tiny, base, small."
                        )),
                        json_mode,
                    );
                };
                let models_dir = default_storyforge_models_dir();
                if !json_mode {
                    eprintln!(
                        "Ensuring Whisper model '{}' ({}) in {}...",
                        raw_model,
                        size.file_name(),
                        models_dir.display()
                    );
                }
                match download_whisper_model_to_dir(size, &models_dir, force, &cancel) {
                    Ok(path) => downloaded_model = Some(path),
                    Err(err) => return handle_error(err, json_mode),
                }
            }

            if install_whisper {
                let bin_dir = default_storyforge_bin_dir();
                if !json_mode {
                    eprintln!("Ensuring whisper-cli in {}...", bin_dir.display());
                }
                match download_whisper_binary_to_dir(&bin_dir, force, &cancel) {
                    Ok(path) => installed_whisper_cli = Some(path),
                    Err(err) => return handle_error(err, json_mode),
                }
            }

            let refreshed_tools = discover_tools(&extra_bins);
            let status = collect_setup_status(&refreshed_tools);
            let report = SetupReport {
                status,
                downloaded_model,
                installed_whisper_cli,
            };

            if json_mode {
                print_json(&report)
            } else {
                print_setup_human(&report);
                ExitCode::SUCCESS
            }
        }
    }
}

fn default_transcript_output_path(voiceover: &Path) -> PathBuf {
    let parent = voiceover.parent().unwrap_or_else(|| Path::new("."));
    let is_assets_dir = parent
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("assets"));
    if is_assets_dir {
        if let Some(grandparent) = parent.parent() {
            if !grandparent.as_os_str().is_empty() {
                return grandparent.join("transcript.json");
            }
        }
    }
    parent.join("transcript.json")
}

fn discover_extra_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            dirs.push(exe_dir.to_path_buf());
        }
    }
    if let Ok(cwd) = env::current_dir() {
        let tauri_bins = cwd.join("src-tauri").join("binaries");
        if tauri_bins.is_dir() {
            dirs.push(tauri_bins);
        }
    }
    dirs
}

fn print_json<T: Serialize>(value: &T) -> ExitCode {
    match serde_json::to_string_pretty(value) {
        Ok(serialized) => {
            println!("{serialized}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Failed to serialize JSON output: {err}");
            ExitCode::from(1)
        }
    }
}

fn print_setup_human(report: &SetupReport) {
    let status = &report.status;
    let fmt_opt = |opt: &Option<PathBuf>| -> String {
        opt.as_ref()
            .map_or_else(|| "MISSING".to_string(), |p| p.display().to_string())
    };
    let models_summary = if status.installed_models.is_empty() {
        "none".to_string()
    } else {
        status.installed_models.join(", ")
    };

    println!("StoryForge Setup Status:");
    println!("  ffmpeg:           {}", fmt_opt(&status.ffmpeg));
    println!("  ffprobe:          {}", fmt_opt(&status.ffprobe));
    println!("  whisper-cli:      {}", fmt_opt(&status.whisper_cli));
    println!("  models_dir:       {}", status.models_dir.display());
    println!("  bin_dir:          {}", status.bin_dir.display());
    println!("  installed_models: {models_summary}");
    if let Some(model_path) = &report.downloaded_model {
        println!("  downloaded_model: {}", model_path.display());
    }
    if let Some(whisper_path) = &report.installed_whisper_cli {
        println!("  installed_whisper: {}", whisper_path.display());
    }
}

fn print_validation_human(report: &storyforge_core::ValidationReport) {
    let status = if report.valid { "VALID" } else { "INVALID" };
    println!(
        "Storyboard validation: {status} (segments={:.2}s, voiceover={}, delta={})",
        report.segments_total_sec,
        report
            .voiceover_sec
            .map_or_else(|| "n/a".to_string(), |v| format!("{v:.2}s")),
        report
            .delta_sec
            .map_or_else(|| "n/a".to_string(), |d| format!("{d:+.2}s"))
    );
    for issue in &report.issues {
        let field = issue.field.as_deref().unwrap_or("-");
        println!(
            "  [{}] {} ({}): {}",
            issue.severity.to_uppercase(),
            issue.code,
            field,
            issue.message
        );
    }
}

fn handle_error(err: StoryforgeError, json_mode: bool) -> ExitCode {
    match err {
        StoryforgeError::ValidationFailed { report } => {
            if json_mode {
                let _ = print_json(&report);
            } else {
                print_validation_human(&report);
            }
            ExitCode::from(2)
        }
        other => {
            if json_mode {
                let payload = JsonErrorPayload {
                    error: other.to_string(),
                    code: error_code(&other).to_string(),
                };
                if let Ok(serialized) = serde_json::to_string_pretty(&payload) {
                    println!("{serialized}");
                } else {
                    eprintln!("Error: {other}");
                }
            } else {
                eprintln!("Error: {other}");
            }
            ExitCode::from(1)
        }
    }
}

fn error_code(err: &StoryforgeError) -> &'static str {
    match err {
        StoryforgeError::Io { .. } => "IO_ERROR",
        StoryforgeError::Json { .. } => "JSON_ERROR",
        StoryforgeError::Media(_) => "MEDIA_ERROR",
        StoryforgeError::ValidationFailed { .. } => "VALIDATION_FAILED",
        StoryforgeError::ModelNotFound(_) => "MODEL_NOT_FOUND",
        StoryforgeError::NotFound(_) => "NOT_FOUND",
        StoryforgeError::InvalidInput(_) => "INVALID_INPUT",
        StoryforgeError::RenderFailed(_) => "RENDER_FAILED",
        StoryforgeError::Cancelled => "CANCELLED",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_all_documented_subcommands_and_flags() {
        let init_cli = Cli::try_parse_from([
            "storyforge",
            "init",
            "./episodes/rome-476",
            "--title",
            "Rom 476 n. Chr.",
            "--json",
        ])
        .expect("parse init");
        assert!(init_cli.json);
        assert!(matches!(init_cli.command, Commands::Init { .. }));

        let analyze_cli = Cli::try_parse_from([
            "storyforge",
            "analyze",
            "--voiceover",
            "./episodes/rome-476/assets/voiceover.mp3",
            "--out",
            "./episodes/rome-476/transcript.json",
            "--model",
            "base",
            "--language",
            "de",
            "--min-pause-sec",
            "2.0",
            "--json",
        ])
        .expect("parse analyze");
        assert!(analyze_cli.json);
        assert!(matches!(analyze_cli.command, Commands::Analyze { .. }));

        let validate_cli = Cli::try_parse_from([
            "storyforge",
            "validate",
            "--storyboard",
            "./episodes/rome-476/storyboard.json",
            "--json",
        ])
        .expect("parse validate");
        assert!(validate_cli.json);
        assert!(matches!(validate_cli.command, Commands::Validate { .. }));

        let render_cli = Cli::try_parse_from([
            "storyforge",
            "render",
            "--storyboard",
            "./episodes/rome-476/storyboard.json",
            "--nvenc",
            "--no-cache",
            "--burn-subtitles",
            "--out",
            "./custom.mp4",
            "--json",
        ])
        .expect("parse render");
        assert!(render_cli.json);
        assert!(matches!(
            render_cli.command,
            Commands::Render {
                nvenc: true,
                no_cache: true,
                burn_subtitles: true,
                ..
            }
        ));

        let shorts_cli = Cli::try_parse_from([
            "storyforge",
            "shorts",
            "--storyboard",
            "./episodes/rome-476/storyboard.json",
            "--nvenc",
            "--only",
            "short-01-hook",
            "--out-dir",
            "./out_shorts",
            "--json",
        ])
        .expect("parse shorts");
        assert!(shorts_cli.json);
        assert!(matches!(
            shorts_cli.command,
            Commands::Shorts { nvenc: true, .. }
        ));

        let setup_cli = Cli::try_parse_from([
            "storyforge",
            "setup",
            "--model",
            "base",
            "--install-whisper",
            "--force",
            "--json",
        ])
        .expect("parse setup");
        assert!(setup_cli.json);
        assert!(matches!(
            setup_cli.command,
            Commands::Setup {
                model: Some(ref m),
                install_whisper: true,
                force: true,
            } if m == "base"
        ));

        let setup_status_cli =
            Cli::try_parse_from(["storyforge", "setup"]).expect("parse bare setup");
        assert!(!setup_status_cli.json);
        assert!(matches!(
            setup_status_cli.command,
            Commands::Setup {
                model: None,
                install_whisper: false,
                force: false,
            }
        ));
    }

    #[test]
    fn default_transcript_output_path_resolves_episode_root_from_assets() {
        let p = default_transcript_output_path(Path::new("/ep/rome/assets/voiceover.mp3"));
        assert_eq!(p, PathBuf::from("/ep/rome/transcript.json"));

        let p2 = default_transcript_output_path(Path::new("/ep/rome/voiceover.mp3"));
        assert_eq!(p2, PathBuf::from("/ep/rome/transcript.json"));
    }
}
