//! `auris` — the command line frontend.
//!
//! Every subcommand here drives the same [`Session`] the desktop application does, with no
//! window and no audio device. That is the point: if this compiles and works, the backend
//! really is independent of the UI rather than merely arranged to look that way.

#![warn(missing_docs)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use auris_i18n::{Key, Language, messages};
use auris_session::prelude::*;
use auris_session::{
    Ffmpeg, NoteColoring, Session, SessionOptions, TimelineFormat, VideoError, VideoSize,
};

/// The language every message is printed in.
///
/// English, whatever the system says and whatever the desktop application has been set to. This
/// used to follow [`Settings::language`](auris_session::Settings::language) so that choosing
/// Japanese in one place answered in Japanese in both, and a terminal is not a place that holds
/// up its end of that bargain: a Windows console on a code page other than UTF-8 turns Japanese
/// into mojibake, and a pipe into a tool that assumes ASCII does worse. A window draws its own
/// glyphs and can promise to render what it is given; here the last word belongs to whatever the
/// output happens to land in.
///
/// A constant rather than a parameter, so there is no per-command language to accidentally take
/// from somewhere else. Text that came out of a *document* — a project's name, a track's — is
/// still whatever the user typed, because that is their data and not this program's voice.
const LANGUAGE: Language = Language::English;
mod mcp_setup;
mod music_analysis;

fn main() -> ExitCode {
    if let Some(code) = auris_session::handle_drum_probe_worker() {
        std::process::exit(code);
    }
    if let Some(code) = auris_session::handle_plugin_discovery_worker() {
        std::process::exit(code);
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    // Nothing here reads the configuration, but this is still the frontend that may run first on
    // a machine, and an installation predating the move to `~/.config/auris-studio` only has its
    // settings carried across by whichever one does.

    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        print_usage();
        return ExitCode::FAILURE;
    };

    let result = match command {
        "plugins" => list_plugins(),
        "progressions" => list_progressions(),
        "soundfonts" => list_soundfonts(&args),
        "dictionary" => list_dictionary(&args),
        "info" => with_path(&args, info),
        "render" => render(&args),
        "video" => video(&args),
        "timeline" => timeline(&args),
        "convert-track-to-audio" => convert_track_to_audio(&args),
        "analyze-drums" => analyze_drums(&args),
        "analyze-chords" => music_analysis::run(&args),
        "sing" => sing(&args),
        "frames" => frames(&args),
        "sing-frames" => sing_frames(&args),
        "voice-range" => voice_range(&args),
        "voice-map" => voice_map(&args),
        "new" => new_project(&args),
        "collect" => with_path(&args, collect),
        "mcp" => mcp_setup::run(&args),
        "help" | "-h" | "--help" => {
            print_usage();
            Ok(())
        }
        other => Err(messages::unknown_command(LANGUAGE, other)),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            warned(format!("auris: {message}"));
            ExitCode::FAILURE
        }
    }
}

/// How many terminal columns `text` occupies.
///
/// `{:<12}` pads by counting *characters*, which lines a table up in English and ruins it the
/// moment a column holds anything wider. [`LANGUAGE`] took the interface's own text out of that
/// question and not the rest of it: `auris info` prints a project's name and its tracks' names,
/// and those are whatever the person who wrote the music called them.
///
/// The ranges below are the East Asian Wide and Fullwidth blocks — an approximation, and an exact
/// one for the scripts a name is most likely to be in.
fn display_width(text: &str) -> usize {
    text.chars()
        .map(|c| match c as u32 {
            0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x3FFFD => 2,
            _ => 1,
        })
        .sum()
}

/// `text` padded with spaces to `columns` terminal columns.
fn pad(text: &str, columns: usize) -> String {
    let width = display_width(text);
    format!("{text}{}", " ".repeat(columns.saturating_sub(width)))
}

fn print_usage() {
    // Ignored on purpose: usage goes to whoever is still listening, and a reader that has
    // gone away is not a failure worth reporting over the top of the one being explained.
    let _ = writeln!(std::io::stdout(), "{}", Key::CliUsage.get(LANGUAGE));
}

/// Converts one software instrument or singer, preserving the previous file in a checkpoint.
fn convert_track_to_audio(args: &[String]) -> Result<(), String> {
    let usage = "auris convert-track-to-audio <project.auris> --track <name|id:number>";
    if args.len() != 4 || args[2] != "--track" {
        return Err(usage.into());
    }
    let mut session = headless()?;
    session
        .open(Path::new(&args[1]))
        .map_err(|error| error.to_string())?;
    let selector = &args[3];
    let candidates: Vec<_> = session
        .project()
        .tracks
        .iter()
        .filter(|entry| match selector.strip_prefix("id:") {
            Some(id) => id.parse::<u64>().ok() == Some(entry.id.0),
            None => entry.name == *selector,
        })
        .map(|entry| entry.id)
        .collect();
    let [track] = candidates.as_slice() else {
        return Err(usage.into());
    };
    session
        .convert_track_to_audio(*track)
        .map_err(|error| error.to_string())?;
    session
        .save_from_tool()
        .map_err(|error| error.to_string())?;
    printed(writeln!(
        std::io::stdout(),
        "{}",
        Key::TrackConvertedToAudio.get(LANGUAGE)
    ))
}

/// Turns a listing's write errors into the command's verdict.
///
/// Every listing used to print through `println!`, which panics when the write fails — and
/// Rust ignores SIGPIPE on Unix, so `auris plugins | head` ended in a panic message and exit
/// code 101 the moment `head` closed its end. A closed pipe is the reader having heard
/// enough, which is a clean exit; any other write failure is a real error.
fn printed(result: std::io::Result<()>) -> Result<(), String> {
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

/// Writes a line of commentary to stderr, whether or not anyone is listening.
///
/// [`printed`]'s twin, and it exists for the same reason: `eprintln!` unwraps its write and so
/// panics on a closed pipe exactly as `println!` does, which `auris info Missing.auris 2>&1 | head`
/// used to demonstrate. The two differ in what they do about it. Stdout carries the command's
/// answer, so a write that fails for any reason other than a reader leaving is the command
/// failing. Stderr carries remarks *about* work that has already succeeded — an instrument
/// substituted, a file not found, how far a render has got — and none of them is worth turning a
/// finished job into a failure over, so this reports nothing at all.
fn warned(line: impl std::fmt::Display) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Writes to stderr without a newline, for a progress line that overwrites itself.
fn warned_partial(text: impl std::fmt::Display) {
    let _ = write!(std::io::stderr(), "{text}");
}

/// The door-side note, when the project just opened was saved by a different build.
///
/// On stderr like the missing-audio warning, and for the same reason: it is advice about the
/// document, not the output the command was asked for.
fn warn_foreign_build(session: &Session) {
    match session.saved_by_another_build() {
        Some("") => warned(messages::warning_saved_by_older_build(LANGUAGE)),
        Some(version) => warned(messages::warning_saved_by_build(LANGUAGE, version)),
        None => {}
    }
}

/// Says which of a project's files were not found, and which tracks that leaves without sound.
///
/// On stderr, once per file. A SoundFont is named as one and so is an audio file: the two are
/// found again in different places, and "missing audio file" over a font sent its reader to look
/// in the project's `Audio` folder for a file that was never there.
fn warn_missing(session: &Session, missing: &[auris_session::MissingAsset]) {
    for asset in missing {
        let path = asset.path.display().to_string();
        let tracks = asset
            .tracks
            .iter()
            .filter_map(|id| session.project().track(*id))
            .map(|track| track.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        warned(match asset.kind {
            auris_session::MissingAssetKind::SoundFont => {
                messages::warning_missing_soundfont(LANGUAGE, path, tracks)
            }
            auris_session::MissingAssetKind::Audio if tracks.is_empty() => {
                messages::warning_missing_audio(LANGUAGE, path)
            }
            auris_session::MissingAssetKind::Audio => {
                messages::warning_missing_audio_tracks(LANGUAGE, path, tracks)
            }
        });
    }
}

/// The tracks that have notes and no sound, one indented line each, with what each is missing.
fn silent_track_lines(silent: &[SilentTrack]) -> String {
    silent
        .iter()
        .map(|track| format!("  {}", track.describe()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Stops a render whose file would be missing parts, unless `allow` says to write it anyway.
///
/// An offline render does not fail when a sound is absent: the track is quiet, the file is
/// written, and the exit code is 0. A song whose every part plays one missing SoundFont came out
/// as three minutes at -120 dBFS that way, and a batch of sixteen renders carried seven of them
/// into a measurement before anybody looked. A warning on stderr was there the whole time. So the
/// default is to refuse before anything is written; `--allow-silent` is for the person who knows
/// the part is gone and wants the rest. What comes back is what to say once the file exists.
fn refuse_silent_tracks(session: &Session, allow: bool) -> Result<Vec<SilentTrack>, String> {
    let silent = session.silent_tracks();
    if silent.is_empty() || allow {
        return Ok(silent);
    }
    Err(messages::silent_tracks_refused(
        LANGUAGE,
        silent.len(),
        silent_track_lines(&silent),
    ))
}

/// The closing remark of a render that `--allow-silent` let through: which parts are not in it.
///
/// After the file is reported rather than before the progress line, so it is the last thing on
/// the screen instead of the first thing to scroll away.
fn warn_silent_tracks(silent: &[SilentTrack]) {
    if !silent.is_empty() {
        warned(messages::warning_silent_tracks(
            LANGUAGE,
            silent.len(),
            silent_track_lines(silent),
        ));
    }
}

/// Writes a project that did not exist a moment ago, the way the desktop application does.
///
/// [`Session::save`] writes at exactly the path it is handed, which its own doc points out is the
/// wrong call for a fresh location: it makes no folder and asks no questions. Both of the commands
/// that *create* a project were calling it, so `auris new Song.auris` run twice replaced the first
/// project without a word, and two projects made in one directory ended up sharing that
/// directory's `Audio/` — which is exactly what the one-folder-one-project rule exists to stop.
///
/// [`Session::save_as`] is what the interface uses. It nests the document in a folder of its own
/// and refuses a folder that already holds a different project; the refusal becomes `--force`
/// here, which is the same answer the interface gets by asking.
///
/// Returns the path actually written, which is a level below the one that was typed and so is the
/// one worth printing.
fn save_new_project(
    session: &mut Session,
    chosen: &Path,
    force: bool,
) -> Result<std::path::PathBuf, String> {
    let saved = match force {
        true => session.save_as_replacing(chosen),
        false => session.save_as(chosen),
    };
    match saved {
        Ok(report) => Ok(report.document),
        Err(SessionError::WouldReplace(path)) => Err(messages::project_folder_taken(
            LANGUAGE,
            path.display().to_string(),
        )),
        Err(error) => Err(error.to_string()),
    }
}

fn with_path(args: &[String], run: impl Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let path = args
        .get(1)
        .ok_or_else(|| Key::CliExpectedProjectPath.get(LANGUAGE).to_string())?;
    run(Path::new(path))
}

/// A session with no audio device and no GPU, which is all a batch tool needs.
///
/// Enables optional GM discovery and the Japanese dictionary, so the CLI and window share
/// their asset policy. Tests opt out to make their sessions independent of installed files.
fn headless() -> Result<Session, String> {
    let mut options = SessionOptions::headless()
        .with_shipped_fonts(true)
        .with_soundfont_library(auris_session::config_dir().join("soundfonts.json"))
        .with_shipped_dictionary(true)
        .with_plugin_paths(auris_session::Settings::load().plugin_paths)
        .with_voice_ranges(auris_session::voice_ranges::VoiceRangeBook::path())
        .with_voice_timbres(auris_session::voice_timbres::VoiceTimbreBook::path());
    if cfg!(test) {
        options.soundfont_library = None;
        options.voice_ranges = None;
        options.voice_timbres = None;
    }
    Session::new(options).map_err(|error| error.to_string())
}

/// Measures one instrument using a private worker process; applying its map is explicit.
fn analyze_drums(args: &[String]) -> Result<(), String> {
    let usage = "auris analyze-drums <project.auris> --track <name|id:number> [--first-note 0] [--last-note 127] [--apply] [--remap-clips]";
    let path = args.get(1).ok_or(usage)?;
    let mut track = None;
    let mut first = 0u8;
    let mut last = 127u8;
    let mut apply = false;
    let mut remap = false;
    let mut at = 2;
    while at < args.len() {
        match args[at].as_str() {
            "--apply" => apply = true,
            "--remap-clips" => remap = true,
            "--track" | "--first-note" | "--last-note" => {
                let option = &args[at];
                at += 1;
                let value = args.get(at).ok_or(usage)?;
                match option.as_str() {
                    "--track" => track = Some(value.as_str()),
                    "--first-note" => first = value.parse().map_err(|_| usage)?,
                    _ => last = value.parse().map_err(|_| usage)?,
                }
            }
            _ => return Err(usage.into()),
        }
        at += 1;
    }
    if first > last || last > 127 || (remap && !apply) {
        return Err(usage.into());
    }
    let name = track.ok_or(usage)?;
    let mut session = headless()?;
    session
        .open(Path::new(path))
        .map_err(|error| error.to_string())?;
    let candidates: Vec<_> = session
        .project()
        .tracks
        .iter()
        .filter(|entry| {
            match name
                .strip_prefix("id:")
                .and_then(|id| id.parse::<u64>().ok())
            {
                Some(id) => entry.id.0 == id,
                None => entry.name == name,
            }
        })
        .map(|entry| entry.id)
        .collect();
    let [track] = candidates.as_slice() else {
        return Err("select one instrument track by its exact name or id:<number>".into());
    };
    let options = auris_session::DrumScanOptions {
        notes: (first..=last).collect(),
        ..Default::default()
    };
    let request = session
        .drum_probe_request(*track, &options)
        .map_err(|error| error.to_string())?;
    let report = auris_session::run_drum_probe_isolated(
        &request,
        &std::sync::atomic::AtomicBool::new(false),
        std::time::Duration::from_secs(600),
    )
    .map_err(|error| error.to_string())?;
    if apply {
        session
            .apply_drum_map(&report, remap)
            .map_err(|error| error.to_string())?;
        session
            .save_from_tool()
            .map_err(|error| error.to_string())?;
    }
    let json = serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?;
    printed(writeln!(std::io::stdout().lock(), "{json}"))
}

/// Lists the chord progressions the composer knows by name.
fn list_progressions() -> Result<(), String> {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let print = (|| {
        writeln!(out, "{}", Key::CliProgressions.get(LANGUAGE))?;
        for entry in auris_session::prelude::progression_catalog() {
            // Through the same lookup the desktop's menu uses: the descriptions all have
            // Japanese translations, pinned complete by a test, and this listing printed the
            // raw English under a translated heading.
            writeln!(
                out,
                "  @{:<14} {}",
                entry.name,
                auris_i18n::audio::theory_description(entry.description, LANGUAGE)
            )?;
            writeln!(out, "  {:<15} {}", "", entry.chart)?;
        }
        // Then the ones this installation has been taught. Listed under a heading of their own
        // rather than mixed in, because the difference matters: a document quotes a built-in by
        // name and carries a kept one as *chords*, so a document referring to one of these is
        // portable and a document saying `@axis` needs the reader to have the same catalogue.
        let book = auris_session::progressions::ProgressionBook::load();
        if !book.entries().is_empty() {
            writeln!(out)?;
            writeln!(out, "{}", Key::CliKeptProgressions.get(LANGUAGE))?;
            for entry in book.entries() {
                writeln!(out, "  {} {}", pad(&entry.name, 15), entry.chart)?;
            }
        }
        Ok(())
    })();
    printed(print)
}

/// Lists known optional SoundFonts and whether they are installed.
///
/// With `--manifest`, prints the same list as tab-separated fields instead:
/// `id`, `file`, `bytes`, `sha256`, `url`, `license_url`. That form is what `tools/fetch-soundfonts.sh`
/// downloads from, which is the point of it — the manifest lives in
/// [`auris_session::library`] and nowhere else, so a font that is added or a digest that
/// changes cannot leave the script quietly fetching last month's file.
fn list_soundfonts(args: &[String]) -> Result<(), String> {
    let manifest = args.iter().any(|arg| arg == "--manifest");
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let print = (|| {
        if manifest {
            for font in auris_session::library::KNOWN_FONTS {
                writeln!(
                    out,
                    "{}\t{}\t{}\t{}\t{}\t{}",
                    font.id, font.file, font.bytes, font.sha256, font.url, font.license_url
                )?;
            }
            return Ok(());
        }
        writeln!(out, "{}", Key::CliSoundFonts.get(LANGUAGE))?;
        for font in auris_session::library::KNOWN_FONTS {
            let state = match auris_session::library::installed(font) {
                Some(path) => path.display().to_string(),
                None => Key::CliSoundFontMissing.get(LANGUAGE).to_string(),
            };
            writeln!(out, "  {} {}", pad(font.name, 22), font.license)?;
            writeln!(out, "  {} {state}", pad("", 22))?;
        }
        Ok(())
    })();
    printed(print)
}

/// Shows the Japanese dictionary this build ships with, and whether it is installed.
///
/// With `--manifest`, prints tab-separated fields instead: `id`, `folder`, `bytes`, `sha256`,
/// `url`, `license_url` — what `tools/fetch-dictionary.sh` downloads from, for the SoundFont
/// manifest's reason: the record lives in [`auris_session::library`] and nowhere else.
fn list_dictionary(args: &[String]) -> Result<(), String> {
    let manifest = args.iter().any(|arg| arg == "--manifest");
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let print = (|| {
        let dictionary = auris_session::library::JAPANESE_DICTIONARY;
        if manifest {
            writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}\t{}",
                dictionary.id,
                dictionary.folder,
                dictionary.bytes,
                dictionary.sha256,
                dictionary.url,
                dictionary.license_url
            )?;
            return Ok(());
        }
        writeln!(out, "{}", Key::CliDictionary.get(LANGUAGE))?;
        let state = match auris_session::library::installed_dictionary() {
            Some(path) => path.display().to_string(),
            None => Key::CliDictionaryMissing.get(LANGUAGE).to_string(),
        };
        writeln!(out, "  {} {}", pad(dictionary.name, 22), dictionary.license)?;
        writeln!(out, "  {} {state}", pad("", 22))?;
        Ok(())
    })();
    printed(print)
}

fn list_plugins() -> Result<(), String> {
    let session = headless()?;
    let registry = session.registry();

    // The registry id stays as it is: it is what a project file stores and what a script types.
    fn describe(out: &mut impl Write, descriptor: &PluginDescriptor) -> std::io::Result<()> {
        writeln!(
            out,
            "  {:<26} {} {}",
            descriptor.id,
            pad(
                auris_i18n::audio::category(descriptor.category.label(), LANGUAGE),
                14
            ),
            auris_i18n::audio::plugin_name(&descriptor.name, LANGUAGE)
        )?;
        writeln!(
            out,
            "  {:<26} {:<14} {}",
            "",
            "",
            auris_i18n::audio::plugin_description(&descriptor.description, LANGUAGE)
        )
    }

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let print = (|| {
        writeln!(out, "{}", Key::CliInstruments.get(LANGUAGE))?;
        for descriptor in registry.instruments() {
            describe(&mut out, descriptor)?;
        }
        writeln!(out, "\n{}", Key::CliEffects.get(LANGUAGE))?;
        for descriptor in registry.effects() {
            describe(&mut out, descriptor)?;
        }
        Ok(())
    })();
    printed(print)
}

/// Measures where a voice sings, speaker by speaker, and keeps the answer for every door.
///
/// One line per speaker: its name, the span it sings in tune and the span it also sings clean.
fn voice_range(args: &[String]) -> Result<(), String> {
    let voice = args
        .get(1)
        .filter(|arg| !arg.starts_with('-'))
        .ok_or_else(|| Key::CliNeedsPath.get(LANGUAGE).to_string())?;
    let voice = std::path::absolute(voice).map_err(|error| error.to_string())?;
    let mut speakers = Vec::new();
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--speaker" => {
                index += 1;
                speakers.push(
                    args.get(index)
                        .ok_or_else(|| {
                            messages::option_needs_value(
                                LANGUAGE,
                                "--speaker",
                                Key::CliNeedsValue.get(LANGUAGE),
                            )
                        })?
                        .clone(),
                );
            }
            other => return Err(messages::unknown_option(LANGUAGE, other)),
        }
        index += 1;
    }
    let mut session = headless()?;
    let entries = session
        .measure_voice_range(
            &voice,
            (!speakers.is_empty()).then_some(speakers.as_slice()),
        )
        .map_err(|error| error.to_string())?;
    let span = |range: Option<(u8, u8)>| {
        range.map_or_else(
            || "-".to_string(),
            |(low, high)| {
                format!(
                    "{}-{}",
                    auris_session::prelude::midi_name(low.into()),
                    auris_session::prelude::midi_name(high.into())
                )
            },
        )
    };
    let width = entries
        .iter()
        .map(|entry| display_width(&entry.speaker))
        .max()
        .unwrap_or(0);
    let mut stdout = std::io::stdout().lock();
    printed((|| {
        for entry in &entries {
            writeln!(
                stdout,
                "{}  {:<8} {}",
                pad(&entry.speaker, width),
                span(entry.range.usable),
                span(entry.range.comfortable)
            )?;
        }
        Ok(())
    })())
}

/// Measures every installed voice's timbre, keeping it for every door, and lists the map.
///
/// One line per speaker: its name, its group, its three axes (brightness, breathiness, depth,
/// each −1 to +1) and its nearest speaker by every feature. A speaker the book already holds is
/// read rather than sung again, unless `--rescan` is given.
fn voice_map(args: &[String]) -> Result<(), String> {
    let mut refresh = false;
    for arg in &args[1..] {
        match arg.as_str() {
            "--rescan" => refresh = true,
            other => return Err(messages::unknown_option(LANGUAGE, other)),
        }
    }
    let mut session = headless()?;
    let job = session.voice_map_job(&auris_session::Settings::load(), refresh);
    let result = job
        .run(&auris_session::voice_timbres::VoiceMapControl::default())
        .map_err(|error| error.to_string())?;
    let map = session.finish_voice_map(result);
    let width = map
        .points()
        .iter()
        .map(|point| display_width(point.name()))
        .max()
        .unwrap_or(0);
    let mut stdout = std::io::stdout().lock();
    printed((|| {
        for (index, point) in map.points().iter().enumerate() {
            let nearest = map
                .nearest(index, 1)
                .first()
                .map_or("-", |(other, _)| map.points()[*other].name());
            writeln!(
                stdout,
                "{}  #{:<2} {:+.2} {:+.2} {:+.2}  {}",
                pad(point.name(), width),
                map.clusters()[index],
                point.axes.brightness,
                point.axes.breathiness,
                point.axes.depth,
                nearest
            )?;
        }
        Ok(())
    })())?;
    for failure in map.failures() {
        warned(format_args!(
            "{}{}: {}",
            failure.voice,
            failure
                .speaker
                .as_ref()
                .map_or_else(String::new, |speaker| format!(" / {speaker}")),
            failure.reason
        ));
    }
    Ok(())
}

/// Renders a singer track through its voice model and keeps the take in the project.
///
/// The document is saved afterwards, because the take *is* a document change: a render whose
/// pointer evaporated with the process would be a file in `Audio/` nothing plays.
fn sing(args: &[String]) -> Result<(), String> {
    let source = args
        .get(1)
        .filter(|arg| !arg.starts_with('-'))
        .ok_or_else(|| Key::CliExpectedProjectPath.get(LANGUAGE).to_string())?;
    let source = PathBuf::from(source);
    let mut track_name: Option<String> = None;
    let mut voice: Option<PathBuf> = None;
    let mut speaker: Option<String> = None;
    let mut seed: Option<u64> = None;

    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--speaker" => {
                index += 1;
                speaker = Some(
                    args.get(index)
                        .ok_or_else(|| {
                            messages::option_needs_value(
                                LANGUAGE,
                                "--speaker",
                                Key::CliNeedsValue.get(LANGUAGE),
                            )
                        })?
                        .clone(),
                );
            }
            "--track" => {
                index += 1;
                track_name = Some(
                    args.get(index)
                        .ok_or_else(|| {
                            messages::option_needs_value(
                                LANGUAGE,
                                "--track",
                                Key::CliNeedsValue.get(LANGUAGE),
                            )
                        })?
                        .clone(),
                );
            }
            "--voice" => {
                index += 1;
                voice = Some(PathBuf::from(args.get(index).ok_or_else(|| {
                    messages::option_needs_value(
                        LANGUAGE,
                        "--voice",
                        Key::CliNeedsPath.get(LANGUAGE),
                    )
                })?));
            }
            "--seed" => {
                index += 1;
                seed = Some(
                    args.get(index)
                        .and_then(|value| value.parse().ok())
                        .ok_or_else(|| {
                            messages::option_needs_value(
                                LANGUAGE,
                                "--seed",
                                Key::CliNeedsNumber.get(LANGUAGE),
                            )
                        })?,
                );
            }
            other => return Err(messages::unknown_option(LANGUAGE, other)),
        }
        index += 1;
    }

    let mut session = headless()?;
    let missing = session.open(&source).map_err(|error| error.to_string())?;
    warn_missing(&session, &missing);
    warn_foreign_build(&session);

    let target = singer_track(&session, track_name.as_deref())?;
    if let Some(voice) = &voice {
        session
            .set_singer_voice(target, Some(voice))
            .map_err(|error| error.to_string())?;
    }
    if speaker.is_some() {
        session
            .set_singer_speaker(target, speaker.as_deref())
            .map_err(|error| error.to_string())?;
    }
    let name = session
        .singer_voice(target)
        .map_err(|error| error.to_string())?
        .map(|voice| match &voice.speaker {
            Some(speaker) => format!("{} · {speaker}", voice.name),
            None => voice.name.clone(),
        })
        .unwrap_or_default();

    let seconds = session
        .sing(target, seed)
        .map_err(|error| error.to_string())?;
    session.save_in_place().map_err(|error| error.to_string())?;
    printed(writeln!(
        std::io::stdout(),
        "{}",
        messages::take_sung(LANGUAGE, &name, seconds)
    ))?;
    Ok(())
}

/// The singer track a command was pointed at: the named one, or the project's only singer.
///
/// The ordinary one-singer song never asks; a project with two singers has to be told, and a
/// name that is not a singer's is refused rather than guessed at.
fn singer_track(session: &Session, name: Option<&str>) -> Result<TrackId, String> {
    match name {
        Some(name) => session
            .project()
            .tracks
            .iter()
            .find(|track| track.kind.is_singer() && track.name == name)
            .map(|track| track.id)
            .ok_or_else(|| messages::no_singer_named(LANGUAGE, name)),
        None => {
            let mut singers = session
                .project()
                .tracks
                .iter()
                .filter(|track| track.kind.is_singer());
            let only = singers.next().map(|track| track.id);
            match (only, singers.next()) {
                (Some(track), None) => Ok(track),
                _ => Err(Key::ErrorNoSingerTrack.get(LANGUAGE).to_string()),
            }
        }
    }
}

/// Writes the frames a singer track's voice is fed, as JSON, for reading outside the program.
///
/// The frames are what `sing` hands the model *before* the model: one phoneme, one pitch and
/// one energy per hop, laid out by the timing rules from the notes and their words. Written out,
/// they are what a model is developed against, and what `sing-frames` reads back in.
fn frames(args: &[String]) -> Result<(), String> {
    let source = args
        .get(1)
        .filter(|arg| !arg.starts_with('-'))
        .ok_or_else(|| Key::CliExpectedProjectPath.get(LANGUAGE).to_string())?;
    let source = PathBuf::from(source);
    let mut track_name: Option<String> = None;
    let mut output: Option<PathBuf> = None;

    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--track" => {
                index += 1;
                track_name = Some(
                    args.get(index)
                        .ok_or_else(|| {
                            messages::option_needs_value(
                                LANGUAGE,
                                "--track",
                                Key::CliNeedsValue.get(LANGUAGE),
                            )
                        })?
                        .clone(),
                );
            }
            "-o" | "--output" => {
                index += 1;
                output = Some(PathBuf::from(args.get(index).ok_or_else(|| {
                    messages::option_needs_value(
                        LANGUAGE,
                        "--output",
                        Key::CliNeedsPath.get(LANGUAGE),
                    )
                })?));
            }
            other => return Err(messages::unknown_option(LANGUAGE, other)),
        }
        index += 1;
    }

    let mut session = headless()?;
    let missing = session.open(&source).map_err(|error| error.to_string())?;
    warn_missing(&session, &missing);
    warn_foreign_build(&session);
    let target = singer_track(&session, track_name.as_deref())?;
    let output = output.unwrap_or_else(|| source.with_extension("frames.json"));
    let count = session
        .export_singer_frames(target, &output)
        .map_err(|error| error.to_string())?;
    printed(writeln!(
        std::io::stdout(),
        "{}",
        messages::frames_exported(LANGUAGE, &output.display().to_string(), count)
    ))?;
    Ok(())
}

/// Sings a frames file through a voice model into a WAV file, with no project in between.
///
/// The measuring instrument's door: the frames can be a track's, written by `frames`, or a
/// corpus's — the curves a recording was made with, laid on the model's clock — and what comes
/// back went through exactly the inference a take goes through: the same chunking, the same
/// stitching, the same recorder. `--report` writes the session's own account of the render
/// beside the audio, so a timing is read off a file rather than a status line.
fn sing_frames(args: &[String]) -> Result<(), String> {
    let source = args
        .get(1)
        .filter(|arg| !arg.starts_with('-'))
        .ok_or_else(|| Key::CliExpectedFramesPath.get(LANGUAGE).to_string())?;
    let source = PathBuf::from(source);
    let mut voice: Option<PathBuf> = None;
    let mut speaker: Option<String> = None;
    let mut seed: u64 = 0;
    let mut acceleration = auris_session::Acceleration::Auto;
    let mut output: Option<PathBuf> = None;
    let mut report: Option<PathBuf> = None;

    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--voice" => {
                index += 1;
                voice = Some(PathBuf::from(args.get(index).ok_or_else(|| {
                    messages::option_needs_value(
                        LANGUAGE,
                        "--voice",
                        Key::CliNeedsPath.get(LANGUAGE),
                    )
                })?));
            }
            "--seed" => {
                index += 1;
                seed = args
                    .get(index)
                    .and_then(|value| value.parse().ok())
                    .ok_or_else(|| {
                        messages::option_needs_value(
                            LANGUAGE,
                            "--seed",
                            Key::CliNeedsNumber.get(LANGUAGE),
                        )
                    })?;
            }
            "--acceleration" => {
                index += 1;
                acceleration = match args.get(index).map(String::as_str) {
                    Some("auto") => auris_session::Acceleration::Auto,
                    Some("gpu") => auris_session::Acceleration::Gpu,
                    Some("cpu") => auris_session::Acceleration::Cpu,
                    other => {
                        return Err(messages::bad_acceleration(
                            LANGUAGE,
                            other.unwrap_or_default(),
                        ));
                    }
                };
            }
            "-o" | "--output" => {
                index += 1;
                output = Some(PathBuf::from(args.get(index).ok_or_else(|| {
                    messages::option_needs_value(
                        LANGUAGE,
                        "--output",
                        Key::CliNeedsPath.get(LANGUAGE),
                    )
                })?));
            }
            "--speaker" => {
                index += 1;
                speaker = Some(
                    args.get(index)
                        .ok_or_else(|| {
                            messages::option_needs_value(
                                LANGUAGE,
                                "--speaker",
                                Key::CliNeedsValue.get(LANGUAGE),
                            )
                        })?
                        .clone(),
                );
            }
            "--report" => {
                index += 1;
                report = Some(PathBuf::from(args.get(index).ok_or_else(|| {
                    messages::option_needs_value(
                        LANGUAGE,
                        "--report",
                        Key::CliNeedsPath.get(LANGUAGE),
                    )
                })?));
            }
            other => return Err(messages::unknown_option(LANGUAGE, other)),
        }
        index += 1;
    }
    let voice = voice.ok_or_else(|| Key::CliNeedsVoice.get(LANGUAGE).to_string())?;

    let frames = Session::read_singer_frames(&source).map_err(|error| error.to_string())?;
    // A bare headless session, not [`headless`]: no document is opened, so the shipped fonts
    // and dictionary would be loaded for nothing — and this command is run once per utterance
    // of a corpus, where that nothing adds up.
    let mut session =
        Session::new(SessionOptions::headless()).map_err(|error| error.to_string())?;
    session.set_singer_acceleration(acceleration);
    let output = output.unwrap_or_else(|| source.with_extension("wav"));
    let sung = session
        .sing_frames(&voice, &frames, speaker.as_deref(), seed, &output)
        .map_err(|error| error.to_string())?;
    printed(writeln!(
        std::io::stdout(),
        "{}",
        messages::frames_sung(
            LANGUAGE,
            &sung.voice,
            sung.seconds,
            output.display().to_string()
        )
    ))?;
    if let Some(report) = report {
        match serde_json::to_string_pretty(&sung)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                std::fs::write(&report, text)
                    .map_err(|error| format!("{}: {error}", report.display()))
            }) {
            Ok(()) => {}
            Err(error) => warned(error),
        }
    }
    Ok(())
}

/// Copies every file a project refers to into its folder, and saves it.
///
/// The command for archiving a project or handing it to someone else, from a script. Audio is
/// already collected as a matter of course; what this adds is the SoundFonts, which are left in
/// place on an ordinary save because one font is shared by every project that uses it.
fn collect(path: &Path) -> Result<(), String> {
    let mut session = headless()?;
    let missing = session.open(path).map_err(|error| error.to_string())?;
    warn_missing(&session, &missing);
    warn_foreign_build(&session);
    let collected = session
        .collect_assets()
        .map_err(|error| error.to_string())?;
    session.save_in_place().map_err(|error| error.to_string())?;
    printed(writeln!(
        std::io::stdout(),
        "{}",
        messages::assets_collected(LANGUAGE, collected)
    ))?;
    Ok(())
}

fn info(path: &Path) -> Result<(), String> {
    let mut session = headless()?;
    let missing = session.open(path).map_err(|error| error.to_string())?;
    warn_foreign_build(&session);
    let project = session.project();
    let field = |key: Key| Key::get(key, LANGUAGE);

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let print = (|| {
        writeln!(out, "{}", project.name)?;
        let label = |key: Key| pad(field(key), 14);
        writeln!(out, "  {} {}", label(Key::CliFieldPath), path.display())?;
        writeln!(
            out,
            "  {} {:.2} BPM",
            label(Key::CliFieldTempo),
            project.bpm()
        )?;
        // The meter, and where it changes if it does. A song in one meter reads as it always
        // did; one that changes says so, because a bare `4/4` over a piece that spends its
        // second half in 7/8 is the field lying about the document.
        let meters = project
            .signatures
            .points()
            .iter()
            .map(|point| match point.tick {
                Ticks::ZERO => point.signature.to_string(),
                tick => format!("{} @ {}", point.signature, project.signatures.bar_of(tick)),
            })
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(out, "  {} {meters}", label(Key::CliFieldSignature))?;
        writeln!(
            out,
            "  {} {:.0} Hz",
            label(Key::CliFieldSampleRate),
            project.sample_rate
        )?;
        writeln!(
            out,
            "  {} {}",
            label(Key::CliFieldDuration),
            Seconds(project.duration_seconds()).format_clock()
        )?;
        writeln!(
            out,
            "  {} {}",
            label(Key::CliFieldTracks),
            project.tracks.len()
        )?;

        for track in &project.tracks {
            let clips = field(Key::CliClipCount);
            let detail = match &track.kind {
                TrackKind::Instrument(inner) => format!(
                    "{} {:<24} {} {clips}",
                    pad(field(Key::CliKindInstrument), 12),
                    inner.instrument_id,
                    inner.clips.len()
                ),
                TrackKind::Drum(inner) => format!(
                    "{} {:<24} {} {clips}",
                    pad(field(Key::TrackKindDrum), 12),
                    inner.instrument_id,
                    inner.clips.len()
                ),
                TrackKind::Singer(inner) => format!(
                    "{} {:<24} {} {clips}",
                    pad(field(Key::CliKindSinger), 12),
                    inner.instrument_id,
                    inner.clips.len()
                ),
                TrackKind::Audio(inner) => format!(
                    "{} {:<24} {} {clips}",
                    pad(field(Key::CliKindAudio), 12),
                    "",
                    inner.clips.len()
                ),
                // A bus holds no clips at all, so the count would be a nought that means nothing.
                TrackKind::Bus => format!("{} {:<24}", pad(field(Key::CliKindBus), 12), ""),
            };
            writeln!(out, "    {} {detail}", pad(&track.name, 18))?;
            if !track.mixer.effects.is_empty() {
                let chain: Vec<&str> = track
                    .mixer
                    .effects
                    .iter()
                    .map(|slot| slot.effect_id.as_str())
                    .collect();
                writeln!(out, "    {:<18} {:<10} {}", "", "fx", chain.join(" -> "))?;
            }
            // Where the track goes, said only when it is somewhere other than the obvious place.
            // A line reading "-> master" against every track in a project with no buses at all
            // would be noise on the one command whose whole job is a short answer.
            let name_of = |id: TrackId| {
                project
                    .track(id)
                    .map(|bus| bus.name.clone())
                    .unwrap_or_else(|| format!("#{}", id.0))
            };
            // The ordinary case — the master alone, at unity after the fader — says nothing;
            // anything else lists every output, each with its level and tap once those differ
            // from the default.
            let ordinary = matches!(track.outputs.as_slice(), [only] if *only == Output::master());
            let mut routing: Vec<String> = if ordinary {
                Vec::new()
            } else {
                track
                    .outputs
                    .iter()
                    .map(|output| {
                        let to = match output.to {
                            Destination::Master => field(Key::Master).to_string(),
                            Destination::Bus(bus) => name_of(bus),
                        };
                        let level = if output.gain_db == 0.0 {
                            String::new()
                        } else {
                            format!(" {:+.1} dB", output.gain_db)
                        };
                        let tap = if output.tap == Tap::PreFader {
                            " pre"
                        } else {
                            ""
                        };
                        format!("-> {to}{level}{tap}")
                    })
                    .collect()
            };
            if track.outputs.is_empty() {
                routing.push(format!("-> {}", field(Key::MixerNoOutput)));
            }
            if !routing.is_empty() {
                writeln!(
                    out,
                    "    {:<18} {:<10} {}",
                    "",
                    field(Key::CliFieldRouting),
                    routing.join(", ")
                )?;
            }
        }

        if !project.master.effects.is_empty() {
            let chain: Vec<&str> = project
                .master
                .effects
                .iter()
                .map(|slot| slot.effect_id.as_str())
                .collect();
            writeln!(
                out,
                "    {} {:<10} {}",
                pad(field(Key::CliMaster), 18),
                "fx",
                chain.join(" -> ")
            )?;
        }
        Ok(())
    })();

    warn_missing(&session, &missing);
    printed(print)
}

fn render(args: &[String]) -> Result<(), String> {
    let source = args
        .get(1)
        .filter(|arg| !arg.starts_with('-'))
        .ok_or_else(|| Key::CliExpectedProjectPath.get(LANGUAGE).to_string())?;
    let source = PathBuf::from(source);

    let mut output: Option<PathBuf> = None;
    let mut settings = WavExportSettings::default();
    let mut options = OfflineOptions::whole_project();
    let mut loop_only = false;
    let mut stems: Option<PathBuf> = None;
    let mut format: Option<AudioExportFormat> = None;
    let mut shaping = auris_session::DeliveryShaping::default();
    let mut sections: Option<PathBuf> = None;
    let mut intro_loop = false;
    let mut force = false;
    let mut allow_silent = false;

    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "-o" | "--output" => {
                index += 1;
                output = Some(PathBuf::from(args.get(index).ok_or_else(|| {
                    messages::option_needs_value(
                        LANGUAGE,
                        "--output",
                        Key::CliNeedsPath.get(LANGUAGE),
                    )
                })?));
            }
            "--format" => {
                index += 1;
                let given = args.get(index).map(String::as_str).unwrap_or_default();
                format = Some(
                    AudioExportFormat::from_extension(given)
                        .ok_or_else(|| messages::bad_export_format(LANGUAGE, given))?,
                );
            }
            "--trim-silence" => shaping.trim_silence = true,
            "--mono" => shaping.mono = true,
            "--normalize-peak" => {
                index += 1;
                let dbfs = level_value(args.get(index), "--normalize-peak")?;
                shaping.normalize = Some(auris_session::Normalize::Peak { dbfs });
            }
            "--normalize-lufs" => {
                index += 1;
                let lufs = level_value(args.get(index), "--normalize-lufs")?;
                shaping.normalize = Some(auris_session::Normalize::Loudness { lufs });
            }
            "--intro-loop" => intro_loop = true,
            "--sections" => {
                index += 1;
                sections = Some(PathBuf::from(args.get(index).ok_or_else(|| {
                    messages::option_needs_value(
                        LANGUAGE,
                        "--sections",
                        Key::CliNeedsPath.get(LANGUAGE),
                    )
                })?));
            }
            "--bit-depth" => {
                index += 1;
                settings.bit_depth = match args.get(index).map(String::as_str) {
                    Some("16") => WavBitDepth::Int16,
                    Some("24") => WavBitDepth::Int24,
                    Some("32") => WavBitDepth::Float32,
                    other => {
                        return Err(messages::bad_bit_depth(LANGUAGE, other.unwrap_or_default()));
                    }
                };
            }
            "--sample-rate" => {
                index += 1;
                options.sample_rate = Some(sample_rate_value(args.get(index))?);
            }
            "--dither" => settings.dither = true,
            "--no-tail" => options.include_tail = false,
            "--loop" => loop_only = true,
            "--force" => force = true,
            "--allow-silent" => allow_silent = true,
            "--stems" => {
                index += 1;
                stems = Some(PathBuf::from(args.get(index).ok_or_else(|| {
                    messages::option_needs_value(
                        LANGUAGE,
                        "--stems",
                        Key::CliNeedsPath.get(LANGUAGE),
                    )
                })?));
            }
            other => return Err(messages::unknown_option(LANGUAGE, other)),
        }
        index += 1;
    }
    // The format is the one asked for, else the output's extension, else WAV; a default output
    // then takes the format's extension.
    let format = format
        .or_else(|| {
            output
                .as_ref()
                .and_then(|path| path.extension())
                .and_then(|extension| {
                    AudioExportFormat::from_extension(&extension.to_string_lossy())
                })
        })
        .unwrap_or(AudioExportFormat::Wav);
    let output = output.unwrap_or_else(|| source.with_extension(format.extension()));
    let delivery = format != AudioExportFormat::Wav
        || sections.is_some()
        || intro_loop
        || shaping != auris_session::DeliveryShaping::default();
    // Asked before the project is even opened, so a refusal costs nothing. `compose` and `new`
    // refuse an existing destination the same way, and stems already refuse existing files.
    if stems.is_none() && sections.is_none() && !force && output.exists() {
        return Err(messages::output_exists(
            LANGUAGE,
            output.display().to_string(),
        ));
    }

    let mut session = headless()?;
    let missing = session.open(&source).map_err(|error| error.to_string())?;
    warn_missing(&session, &missing);
    warn_foreign_build(&session);
    let silent = refuse_silent_tracks(&session, allow_silent)?;

    // The rate is given to the job as well as to the render, because hosted plugins hear their
    // rate only when they are activated, and the job is where that happens. The file is then
    // written at the rate the mix was rendered at: asking for 96 kHz renders at 96 kHz rather
    // than labelling a 48 kHz render with it.
    let mut job = session.render_job_at(options.sample_rate);
    let khz = options.sample_rate.unwrap_or(job.project().sample_rate) / 1000.0;
    if loop_only {
        // Resolved through the job so the region is converted exactly as the GUI converts
        // it; a project without one is an error, not a silent whole-project render.
        options = job
            .loop_options(options)
            .ok_or_else(|| Key::CliNoCycle.get(LANGUAGE).to_string())?;
    }
    if delivery && stems.is_none() {
        let export = AudioExportSettings {
            format,
            ..AudioExportSettings::from(settings)
        };
        let result = render_delivery(
            &mut job,
            &output,
            sections.as_deref(),
            &export,
            &options,
            &shaping,
            intro_loop,
        );
        let written = result?;
        for file in &written {
            let mut line = messages::wrote_delivery(
                LANGUAGE,
                file.path.display().to_string(),
                Seconds(file.seconds).format_clock(),
                file.channels,
                khz,
                file.shaping.peak_db,
            );
            if let Some(lufs) = file.shaping.loudness_lufs {
                line.push_str(&messages::delivery_loudness(LANGUAGE, lufs));
            }
            if file.shaping.ceiling_limited {
                line.push_str(&format!(" {}", Key::CliDeliveryCeiling.get(LANGUAGE)));
            }
            if let Some(start) = file.loop_start_frames {
                let seconds = start as f64 / (khz * 1000.0);
                line.push_str(&messages::delivery_loop(LANGUAGE, seconds));
            }
            printed(writeln!(std::io::stdout(), "{line}"))?;
        }
        warn_silent_tracks(&silent);
        return Ok(());
    }
    // Each stem reports its own line, so the whole set reads as a list of files rather than as
    // one number that went round eight times.
    if let Some(folder) = stems {
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let mut last_percent = -1i32;
        let written = job
            .render_stems(
                &folder,
                &settings,
                &options,
                &mut auris_session::prelude::RenderProgress::reporting(&mut |fraction| {
                    let percent = (fraction * 100.0) as i32;
                    if percent != last_percent {
                        last_percent = percent;
                        warned_partial(format!(
                            "\r{}",
                            messages::render_progress(LANGUAGE, percent)
                        ));
                    }
                }),
            )
            .map_err(|error| error.to_string())?;
        warned("");
        for stem in &written {
            printed(writeln!(
                std::io::stdout(),
                "{}",
                messages::wrote_file(
                    LANGUAGE,
                    stem.path.display().to_string(),
                    Seconds(stem.summary.seconds).format_clock(),
                    stem.summary.channels,
                    khz,
                    settings.bit_depth.bits(),
                    stem.summary.peak_db,
                )
            ))?;
        }
        warn_silent_tracks(&silent);
        return Ok(());
    }

    let mut last_percent = -1i32;
    let summary = job
        .render_to_wav(
            &output,
            &settings,
            &options,
            &mut auris_session::prelude::RenderProgress::reporting(&mut |fraction| {
                // Only redraw when the number actually changes; repainting per block spends more
                // time on the terminal than on the audio.
                let percent = (fraction * 100.0) as i32;
                if percent != last_percent {
                    last_percent = percent;
                    warned_partial(format!(
                        "\r{}",
                        messages::render_progress(LANGUAGE, percent)
                    ));
                }
            }),
        )
        .map_err(|error| error.to_string())?;
    warned("");

    printed(writeln!(
        std::io::stdout(),
        "{}",
        messages::wrote_file(
            LANGUAGE,
            output.display().to_string(),
            Seconds(summary.seconds).format_clock(),
            summary.channels,
            khz,
            settings.bit_depth.bits(),
            summary.peak_db,
        )
    ))?;
    warn_silent_tracks(&silent);
    Ok(())
}

/// Writes where the song's sections, bars, tempo and words fall in seconds.
///
/// What is written is named by the output's extension: `.json` is everything, `.srt` and `.lrc`
/// the lyric lines alone.
fn timeline(args: &[String]) -> Result<(), String> {
    let source = args
        .get(1)
        .filter(|arg| !arg.starts_with('-'))
        .ok_or_else(|| Key::CliExpectedProjectPath.get(LANGUAGE).to_string())?;
    let source = PathBuf::from(source);
    let mut output = source.with_extension("timeline.json");
    let mut fps: Option<f64> = None;
    let mut audio: Option<PathBuf> = None;
    let mut force = false;

    let mut index = 2;
    let value = |index: &mut usize, option: &str, what: Key| {
        *index += 1;
        args.get(*index)
            .cloned()
            .ok_or_else(|| messages::option_needs_value(LANGUAGE, option, what.get(LANGUAGE)))
    };
    while index < args.len() {
        let option = args[index].as_str();
        match option {
            "-o" | "--output" => {
                output = PathBuf::from(value(&mut index, option, Key::CliNeedsPath)?)
            }
            "--fps" => {
                let text = value(&mut index, option, Key::CliNeedsValue)?;
                fps =
                    Some(text.parse().map_err(|_| {
                        messages::unknown_option(LANGUAGE, format!("{option} {text}"))
                    })?);
            }
            "--audio" => audio = Some(PathBuf::from(value(&mut index, option, Key::CliNeedsPath)?)),
            "--force" => force = true,
            other => return Err(messages::unknown_option(LANGUAGE, other)),
        }
        index += 1;
    }
    TimelineFormat::from_path(&output).map_err(|error| error.to_string())?;
    if !force && output.exists() {
        return Err(messages::output_exists(
            LANGUAGE,
            output.display().to_string(),
        ));
    }

    let mut session = headless()?;
    let missing = session.open(&source).map_err(|error| error.to_string())?;
    warn_missing(&session, &missing);
    warn_foreign_build(&session);
    let mut timeline = session
        .song_timeline(fps)
        .map_err(|error| error.to_string())?;
    if let Some(audio) = audio {
        timeline
            .attach_audio(&audio)
            .map_err(|error| error.to_string())?;
    }
    session
        .export_timeline(&timeline, &output, force)
        .map_err(|error| error.to_string())?;
    for warning in &timeline.warnings {
        warned(warning);
    }
    printed(writeln!(
        std::io::stdout(),
        "{}",
        messages::wrote_timeline(
            LANGUAGE,
            output.display().to_string(),
            timeline.sections.len(),
            timeline.lyrics.lines.len(),
        )
    ))
}

/// Renders a note-roll video through an installed ffmpeg.
///
/// Starts from the look last chosen in the desktop application, so a style worked out with a
/// preview can be reused from a script; each option overrides one part of it.
fn video(args: &[String]) -> Result<(), String> {
    let source = args
        .get(1)
        .filter(|arg| !arg.starts_with('-'))
        .ok_or_else(|| Key::CliExpectedProjectPath.get(LANGUAGE).to_string())?;
    let source = PathBuf::from(source);
    let mut output = source.with_extension("mp4");
    let mut style = auris_session::Settings::load().video;
    let mut allow_silent = false;

    let mut index = 2;
    let value = |index: &mut usize, option: &str, what: Key| {
        *index += 1;
        args.get(*index)
            .cloned()
            .ok_or_else(|| messages::option_needs_value(LANGUAGE, option, what.get(LANGUAGE)))
    };
    while index < args.len() {
        let option = args[index].as_str();
        match option {
            "-o" | "--output" => {
                output = PathBuf::from(value(&mut index, option, Key::CliNeedsPath)?)
            }
            "--background" => {
                style.background_image =
                    Some(PathBuf::from(value(&mut index, option, Key::CliNeedsPath)?));
            }
            "--drums" => style.include_drums = true,
            "--no-audio-waveforms" => style.audio_waveforms = false,
            "--no-velocity" => style.velocity = false,
            "--no-pitch-bend" => style.pitch_bend = false,
            "--no-spectrum" => style.spectrum = false,
            "--no-stereogram" => style.stereogram = false,
            "--no-chords" => style.chords = false,
            "--no-lyrics" => style.lyrics = false,
            "--no-tempo" => style.tempo = false,
            "--no-beats" => style.beat_counter = false,
            "--allow-silent" => allow_silent = true,
            "--size" => {
                let text = value(&mut index, option, Key::CliNeedsValue)?;
                let (width, height) = text
                    .split_once(['x', 'X'])
                    .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
                    .ok_or_else(|| {
                        messages::unknown_option(LANGUAGE, format!("{option} {text}"))
                    })?;
                style.size = VideoSize::new(width, height);
            }
            "--fps" => {
                let text = value(&mut index, option, Key::CliNeedsValue)?;
                style.fps = text
                    .parse()
                    .map_err(|_| messages::unknown_option(LANGUAGE, format!("{option} {text}")))?;
            }
            "--seconds" => {
                let text = value(&mut index, option, Key::CliNeedsValue)?;
                style.seconds_visible = text
                    .parse()
                    .map_err(|_| messages::unknown_option(LANGUAGE, format!("{option} {text}")))?;
            }
            "--lead-in" | "--tail" => {
                let text = value(&mut index, option, Key::CliNeedsValue)?;
                let seconds: f32 = text
                    .parse()
                    .map_err(|_| messages::unknown_option(LANGUAGE, format!("{option} {text}")))?;
                if option == "--lead-in" {
                    style.lead_in = seconds;
                } else {
                    style.tail = seconds;
                }
            }
            "--sink" => {
                let text = value(&mut index, option, Key::CliNeedsValue)?;
                style.sink = text
                    .parse()
                    .map_err(|_| messages::unknown_option(LANGUAGE, format!("{option} {text}")))?;
            }
            "--parallax" => {
                let text = value(&mut index, option, Key::CliNeedsValue)?;
                style.parallax = text
                    .parse()
                    .map_err(|_| messages::unknown_option(LANGUAGE, format!("{option} {text}")))?;
            }
            "--particles" => {
                let text = value(&mut index, option, Key::CliNeedsValue)?;
                style.particles = text
                    .parse()
                    .map_err(|_| messages::unknown_option(LANGUAGE, format!("{option} {text}")))?;
            }
            "--colors" => {
                let text = value(&mut index, option, Key::CliNeedsValue)?;
                style.coloring = match text.as_str() {
                    "track" => NoteColoring::Track,
                    "palette" => NoteColoring::Palette,
                    "pitch" => NoteColoring::Pitch,
                    "single" => NoteColoring::Single,
                    _ => {
                        return Err(messages::unknown_option(
                            LANGUAGE,
                            format!("{option} {text}"),
                        ));
                    }
                };
            }
            other => return Err(messages::unknown_option(LANGUAGE, other)),
        }
        index += 1;
    }

    // Asked before the project is opened, so a machine without ffmpeg hears so at once.
    let ffmpeg = Ffmpeg::detect().map_err(|error| match error {
        VideoError::FfmpegMissing(_) => messages::ffmpeg_missing(
            LANGUAGE,
            auris_session::ffmpeg_install_command(),
            auris_session::ffmpeg_install_page(),
        ),
        other => other.to_string(),
    })?;
    let mut session = headless()?;
    let missing = session.open(&source).map_err(|error| error.to_string())?;
    warn_missing(&session, &missing);
    warn_foreign_build(&session);
    let silent = refuse_silent_tracks(&session, allow_silent)?;

    let mut job = session.video_job(style);
    let mut last_percent = -1i32;
    let summary = job
        .render(
            &ffmpeg,
            &output,
            &mut RenderProgress::reporting(&mut |fraction| {
                let percent = (fraction * 100.0) as i32;
                if percent != last_percent {
                    last_percent = percent;
                    warned_partial(format!(
                        "\r{}",
                        messages::render_progress(LANGUAGE, percent)
                    ));
                }
            }),
        )
        .map_err(|error| error.to_string())?;
    warned("");
    printed(writeln!(
        std::io::stdout(),
        "{}",
        messages::wrote_video(
            LANGUAGE,
            output.display().to_string(),
            Seconds(summary.seconds).format_clock(),
            summary.frames,
            summary.codec.encoder(),
        )
    ))?;
    warn_silent_tracks(&silent);
    Ok(())
}

/// The value of a `--sample-rate` option, in hertz.
///
/// `parse::<f64>` happily accepts `inf`, `NaN` and overflowing literals like `1e999`, and a
/// project stored with one serialises its rate as JSON null — a file this very tool can never read
/// back — and an enormous finite one sizes every delay line past what memory holds. The document's
/// own range is the one the file loader enforces too, and a render is held to it for the second
/// reason.
/// Renders the delivery files `render` was asked for: one file, or one per section.
fn render_delivery(
    job: &mut auris_session::render::RenderJob,
    output: &Path,
    sections: Option<&Path>,
    settings: &AudioExportSettings,
    options: &OfflineOptions,
    shaping: &auris_session::DeliveryShaping,
    intro_loop: bool,
) -> Result<Vec<auris_session::DeliveredFile>, String> {
    let mut last_percent = -1i32;
    let mut report = |fraction: f32| {
        let percent = (fraction * 100.0) as i32;
        if percent != last_percent {
            last_percent = percent;
            warned_partial(format!(
                "\r{}",
                messages::render_progress(LANGUAGE, percent)
            ));
        }
    };
    let mut progress = auris_session::prelude::RenderProgress::reporting(&mut report);
    let written = match sections {
        Some(folder) => {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
            job.render_sections(folder, settings, options, shaping, &mut progress)
        }
        None => job
            .render_delivery(
                output,
                settings,
                options,
                shaping,
                intro_loop,
                &mut progress,
            )
            .map(|file| vec![file]),
    }
    .map_err(|error| error.to_string());
    warned("");
    written
}

/// A level in decibels, which may be negative.
fn level_value(value: Option<&String>, option: &str) -> Result<f32, String> {
    value
        .and_then(|value| value.parse().ok())
        .filter(|level: &f32| level.is_finite())
        .ok_or_else(|| {
            messages::option_needs_value(LANGUAGE, option, Key::CliNeedsNumber.get(LANGUAGE))
        })
}

fn sample_rate_value(value: Option<&String>) -> Result<f64, String> {
    value
        .and_then(|value| value.parse().ok())
        .filter(|rate: &f64| Project::is_supported_sample_rate(*rate))
        .ok_or_else(|| {
            messages::option_needs_value(
                LANGUAGE,
                "--sample-rate",
                Key::CliNeedsNumber.get(LANGUAGE),
            )
        })
}

fn new_project(args: &[String]) -> Result<(), String> {
    let target = args
        .get(1)
        .filter(|arg| !arg.starts_with('-'))
        .ok_or_else(|| Key::CliExpectedNewPath.get(LANGUAGE).to_string())?;
    let target = PathBuf::from(target);

    let mut bpm = 120.0;
    let mut sample_rate = 48_000.0;
    let mut force = false;
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--bpm" => {
                index += 1;
                bpm = args
                    .get(index)
                    .and_then(|value| value.parse().ok())
                    .filter(|bpm: &f64| bpm.is_finite() && *bpm > 0.0)
                    .ok_or_else(|| {
                        messages::option_needs_value(
                            LANGUAGE,
                            "--bpm",
                            Key::CliNeedsNumber.get(LANGUAGE),
                        )
                    })?;
            }
            "--sample-rate" => {
                index += 1;
                sample_rate = sample_rate_value(args.get(index))?;
            }
            "--force" => force = true,
            other => return Err(messages::unknown_option(LANGUAGE, other)),
        }
        index += 1;
    }

    let mut options = SessionOptions::headless()
        .with_sample_rate(sample_rate)
        .with_shipped_fonts(true)
        .with_soundfont_library(auris_session::config_dir().join("soundfonts.json"))
        .with_shipped_dictionary(true)
        .with_plugin_paths(auris_session::Settings::load().plugin_paths);
    if cfg!(test) {
        options.soundfont_library = None;
    }
    let mut session = Session::new(options).map_err(|error| error.to_string())?;
    session.set_bpm(bpm);
    session
        .add_default_instrument_track(messages::new_track_name(LANGUAGE, 1))
        .map_err(|error| error.to_string())?;
    let written = save_new_project(&mut session, &target, force)?;

    printed(writeln!(
        std::io::stdout(),
        "{}",
        messages::created_project(
            LANGUAGE,
            written.display().to_string(),
            session.project().bpm(),
            session.project().sample_rate,
        )
    ))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_keeps_an_existing_file_unless_forced() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("Song.auris");
        let arg = |path: &Path| path.display().to_string();
        new_project(&["new".into(), arg(&project)]).unwrap();
        let document = folder.path().join("Song").join("Song.auris");
        let master = folder.path().join("master.wav");
        std::fs::write(&master, b"the delivered master").unwrap();

        let render_to = |extra: &[&str]| {
            let mut args = vec!["render".into(), arg(&document), "-o".into(), arg(&master)];
            args.extend(extra.iter().map(|value| value.to_string()));
            render(&args)
        };
        let error = render_to(&[]).unwrap_err();
        assert!(error.contains("--force"), "{error}");
        assert_eq!(std::fs::read(&master).unwrap(), b"the delivered master");

        render_to(&["--force"]).unwrap();
        assert!(std::fs::read(&master).unwrap().starts_with(b"RIFF"));
    }

    #[test]
    fn render_writes_at_the_asked_for_rate() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("Song.auris");
        let arg = |path: &Path| path.display().to_string();
        new_project(&["new".into(), arg(&project)]).unwrap();
        let document = folder.path().join("Song").join("Song.auris");
        // Two seconds at the default 120 BPM, so `--loop` has something to measure.
        let mut session = headless().unwrap();
        session.open(&document).unwrap();
        session.set_loop_region(Ticks::ZERO, Ticks::from_beats(4.0));
        session.save(&document).unwrap();
        drop(session);
        // A WAV header's rate is the four bytes at offset 24 of the `fmt ` chunk, which the
        // writer puts first.
        let rate_of = |path: &Path| {
            let bytes = std::fs::read(path).unwrap();
            u32::from_le_bytes(bytes[24..28].try_into().unwrap())
        };

        let project_rate = folder.path().join("project-rate.wav");
        render(&[
            "render".into(),
            arg(&document),
            "-o".into(),
            arg(&project_rate),
            "--loop".into(),
        ])
        .unwrap();
        assert_eq!(rate_of(&project_rate), 48_000);

        let hi_res = folder.path().join("hi-res.wav");
        render(&[
            "render".into(),
            arg(&document),
            "-o".into(),
            arg(&hi_res),
            "--sample-rate".into(),
            "96000".into(),
            "--loop".into(),
        ])
        .unwrap();
        assert_eq!(rate_of(&hi_res), 96_000);
        // Rendered at that rate, not relabelled: the same two seconds hold twice the frames.
        let data = |path: &Path| std::fs::metadata(path).unwrap().len();
        let ratio = data(&hi_res) as f64 / data(&project_rate) as f64;
        assert!(data(&project_rate) > 48_000 * 2, "{}", data(&project_rate));
        assert!((ratio - 2.0).abs() < 0.01, "{ratio}");

        for refused in ["0", "1e999", "NaN", "fast"] {
            let error = render(&[
                "render".into(),
                arg(&document),
                "-o".into(),
                arg(&folder.path().join("refused.wav")),
                "--sample-rate".into(),
                refused.into(),
            ])
            .unwrap_err();
            assert!(error.contains("--sample-rate"), "{refused}: {error}");
        }
    }

    #[test]
    fn render_writes_one_ogg_per_section_and_a_single_ogg_by_extension() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("Effects.auris");
        let arg = |path: &Path| path.display().to_string();
        new_project(&["new".into(), arg(&project)]).unwrap();
        let document = folder.path().join("Effects").join("Effects.auris");
        let mut session = headless().unwrap();
        session.open(&document).unwrap();
        let track = session.project().tracks[0].id;
        session
            .add_midi_clip(track, "Cues", Ticks::ZERO, Ticks::from_beats(8.0))
            .unwrap();
        session.set_section(Ticks::ZERO, Some("Coin".into()));
        session.set_section(Ticks::from_beats(4.0), Some("Laser".into()));
        session.save(&document).unwrap();
        drop(session);

        let cues = folder.path().join("cues");
        render(&[
            "render".into(),
            arg(&document),
            "--sections".into(),
            arg(&cues),
            "--format".into(),
            "ogg".into(),
            "--mono".into(),
        ])
        .unwrap();
        for name in ["Coin.ogg", "Laser.ogg"] {
            let bytes = std::fs::read(cues.join(name)).unwrap();
            assert_eq!(&bytes[..4], b"OggS", "{name}");
        }

        let single = folder.path().join("mix.ogg");
        render(&["render".into(), arg(&document), "-o".into(), arg(&single)]).unwrap();
        assert_eq!(&std::fs::read(&single).unwrap()[..4], b"OggS");

        let error = render(&[
            "render".into(),
            arg(&document),
            "-o".into(),
            arg(&folder.path().join("loop.ogg")),
            "--intro-loop".into(),
        ])
        .unwrap_err();
        assert!(error.contains("loop"), "{error}");
    }

    #[test]
    fn japanese_characters_count_as_two_columns() {
        assert_eq!(display_width("path"), 4);
        assert_eq!(display_width("パス"), 4);
        assert_eq!(display_width("サンプルレート"), 14);
        assert_eq!(display_width("128 BPM"), 7);
    }

    #[test]
    fn padding_lines_both_languages_up_to_the_same_column() {
        assert_eq!(display_width(&pad("path", 14)), 14);
        assert_eq!(display_width(&pad("パス", 14)), 14);
        // Something already too wide is never truncated: a clipped label is worse than a
        // ragged column.
        assert_eq!(pad("サンプルレート", 4), "サンプルレート");
    }

    #[test]
    fn every_option_the_parser_takes_is_in_the_usage_text() {
        // `--groove`, `--scale` and `--swing` were accepted for as long as they had been
        // undocumented, so the only way to find them was to read this file. The usage text is the
        // whole of what a user can discover, and this is the check that keeps the two together —
        // in both languages, since a Japanese reader gets no fallback to the English list.
        let source = include_str!("main.rs");
        let mut accepted: Vec<&str> = source
            .match_indices("\"--")
            .filter_map(|(at, _)| {
                let rest = &source[at + 1..];
                let end = rest.find('"')?;
                Some(&rest[..end])
            })
            .filter(|flag| *flag != "--help")
            .collect();
        accepted.sort_unstable();
        accepted.dedup();
        assert!(
            accepted.len() > 10,
            "the scan found almost nothing, so it is measuring itself: {accepted:?}"
        );

        for language in [Language::English, Language::Japanese] {
            let usage = Key::CliUsage.get(language);
            for flag in &accepted {
                assert!(
                    usage.contains(flag),
                    "`{flag}` is accepted but absent from the {language:?} usage text"
                );
            }
        }
    }

    #[test]
    fn nothing_writes_to_a_stream_through_a_macro_that_would_panic_on_it() {
        // `println!` and `eprintln!` both unwrap their write, and Rust ignores SIGPIPE, so either
        // ends a piped run in a panic and exit code 101 the moment the reader leaves. `printed`
        // was built for the first and every listing goes through it; the warnings on stderr were
        // still bare macros, which is what `auris info Missing.auris 2>&1 | head` found.
        let source = include_str!("main.rs");
        // Only what ships. Below this the macro names appear as prose and as the list being
        // checked, and a test that counts its own mentions measures nothing.
        let shipped = source
            .split_once("#[cfg(test)]")
            .map_or(source, |(before, _)| before);
        for line in shipped.lines() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            for macro_name in ["println!", "eprintln!", "eprint!", "print!"] {
                assert!(
                    !code.contains(macro_name),
                    "`{macro_name}` writes through a macro that panics on a closed pipe; \
                     use `printed` or `warned` instead — at: {code}"
                );
            }
        }
    }
}
