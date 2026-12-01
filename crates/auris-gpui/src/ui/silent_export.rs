//! The question an export asks when part of the song has nothing to play it.
//!
//! A render does not fail for want of a sound: the track is written as silence and the export
//! reports success. What is missing is known before a file is chosen, so it is said then. Whether
//! there is anything to ask, and the words it is asked in, are free functions so that they can be
//! tested without a window.

use auris_i18n::{Key, Language, messages};
use auris_session::prelude::{SilenceCause, SilentTrack};
use gpui::Context;

use crate::app::{AurisApp, ExportDialog};
use crate::ui::prompt::{Prompt, Question};

/// The export waiting for an answer, carried by the question so that Export Anyway can go on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PendingExport {
    /// A mix, a cycle or stems, with the choices already made for it.
    Audio(ExportDialog),
    /// A video, whose choices are the video window's own.
    Video,
}

/// The question to put before `export`, or `None` when every part that has notes has a sound.
pub(crate) fn silence_question(
    silent: Vec<SilentTrack>,
    export: PendingExport,
) -> Option<Question> {
    (!silent.is_empty()).then_some(Question::SilentExport {
        tracks: silent,
        export,
    })
}

/// The question's body: what exporting will do, then one line per cause.
pub(crate) fn silence_body(language: Language, silent: &[SilentTrack]) -> String {
    format!(
        "{}\n\n{}",
        Key::SilentExportBody.get(language),
        silence_lines(language, silent).join("\n")
    )
}

/// The silent tracks, gathered by what is missing, in track order of each cause's first track.
///
/// Gathered because one absent font usually silences most of a song, and its path repeated on a
/// line per track buries the names.
fn silence_lines(language: Language, silent: &[SilentTrack]) -> Vec<String> {
    let mut groups: Vec<(&SilentTrack, Vec<&str>)> = Vec::new();
    for track in silent {
        let same = groups
            .iter_mut()
            .find(|(first, _)| (first.cause, &first.soundfont) == (track.cause, &track.soundfont));
        match same {
            Some((_, names)) => names.push(&track.name),
            None => groups.push((track, vec![&track.name])),
        }
    }
    groups
        .into_iter()
        .map(|(first, names)| {
            let tracks = names.join(", ");
            match (first.cause, &first.soundfont) {
                (SilenceCause::MissingSoundfont, Some(path)) => {
                    messages::silent_export_soundfont(language, tracks, path.display().to_string())
                }
                (SilenceCause::MissingSoundfont, None) => {
                    messages::silent_export_no_sound(language, tracks)
                }
                (SilenceCause::MissingSample, _) => {
                    messages::silent_export_sample(language, tracks)
                }
                (SilenceCause::MissingInstrument, _) => {
                    messages::silent_export_instrument(language, tracks)
                }
            }
        })
        .collect()
}

impl AurisApp {
    /// Asks about the parts `export` would write as silence.
    ///
    /// Returns `true` when there was nothing to ask about and the caller may go ahead. When it
    /// returns `false` the sheet is open and will finish the command itself.
    pub(crate) fn confirm_silence(&mut self, export: PendingExport) -> bool {
        let Some(question) = silence_question(self.session.silent_tracks(), export) else {
            return true;
        };
        self.open_prompt(Prompt::ask(self.t(Key::SilentExportTitle), question));
        false
    }

    /// Goes on with an export whose silent parts are known, or had none.
    pub(crate) fn run_export(&mut self, export: PendingExport, cx: &mut Context<Self>) {
        match export {
            PendingExport::Audio(dialog) => self.choose_audio_destination(dialog, cx),
            PendingExport::Video => self.choose_video_destination(cx),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::actions;
    use crate::harness::{self, click, open, paint};
    use crate::ui::prompt::PromptBody;
    use auris_session::prelude::{Note, SAMPLER_ID, Ticks, TrackId};
    use gpui::{Entity, TestAppContext, VisualTestContext};
    use std::path::{Path, PathBuf};

    fn silent(id: u64, name: &str, cause: SilenceCause, font: Option<&str>) -> SilentTrack {
        SilentTrack {
            track: TrackId(id),
            name: name.into(),
            cause,
            soundfont: font.map(PathBuf::from),
        }
    }

    #[test]
    fn nothing_silent_is_nothing_to_ask() {
        assert_eq!(silence_question(Vec::new(), PendingExport::Video), None);
        let lost = silent(1, "Lead", SilenceCause::MissingInstrument, None);
        assert_eq!(
            silence_question(vec![lost.clone()], PendingExport::Video),
            Some(Question::SilentExport {
                tracks: vec![lost],
                export: PendingExport::Video,
            })
        );
    }

    #[test]
    fn the_body_names_every_track_and_the_font_they_lost_once() {
        let font = Some("C:/Downloads/Lost GM.sf2");
        let tracks = [
            silent(1, "Lead", SilenceCause::MissingSoundfont, font),
            silent(2, "Chops", SilenceCause::MissingSample, None),
            silent(3, "Bass", SilenceCause::MissingSoundfont, font),
            silent(4, "Pad", SilenceCause::MissingSoundfont, None),
            silent(5, "Synth", SilenceCause::MissingInstrument, None),
        ];
        for language in [Language::English, Language::Japanese] {
            let lines = silence_lines(language, &tracks);
            assert_eq!(lines.len(), 4, "{lines:?}");
            assert!(
                lines[0].contains("Lead, Bass") && lines[0].contains("Lost GM.sf2"),
                "{}",
                lines[0]
            );
            let mut reasons = std::collections::BTreeSet::new();
            for (line, name) in lines[1..].iter().zip(["Chops", "Pad", "Synth"]) {
                assert!(line.contains(name), "{line}");
                reasons.insert(line.replace(name, ""));
            }
            assert_eq!(reasons.len(), 3, "each cause is said in its own words");

            let body = silence_body(language, &tracks);
            assert!(lines.iter().all(|line| body.contains(line.as_str())));
        }
    }

    /// A window whose one part has a note and no sound, and a folder to export into.
    fn with_a_silent_part(
        cx: &mut TestAppContext,
    ) -> (Entity<AurisApp>, &mut VisualTestContext, tempfile::TempDir) {
        let (app, cx) = open(cx);
        app.update(cx, |this, _| add_part(this, "Lost Piano", SAMPLER_ID));
        paint(&app, cx);
        (app, cx, tempfile::tempdir().unwrap())
    }

    /// Adds a track playing `instrument`, with one note in it and the cycle around that note.
    pub(crate) fn add_part(app: &mut AurisApp, name: &str, instrument: &str) {
        let track = app.session.add_instrument_track(name, instrument).unwrap();
        let clip = app
            .session
            .add_midi_clip(track, "Riff", Ticks::ZERO, harness::CLIP_LENGTH)
            .unwrap();
        app.session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        app.session.set_loop_region(Ticks::ZERO, Ticks::QUARTER);
    }

    /// What the system's dialog will be taken to have answered.
    fn will_choose(app: &Entity<AurisApp>, cx: &mut VisualTestContext, path: &Path) {
        let path = path.to_path_buf();
        app.update(cx, |this, _| this.scripted_export_destination = Some(path));
    }

    /// The open question's words, or `None` when no sheet is open.
    pub(crate) fn asked(app: &Entity<AurisApp>, cx: &mut VisualTestContext) -> Option<String> {
        app.read_with(cx, |this, _| match &this.prompt.as_ref()?.body {
            PromptBody::Ask(Question::SilentExport { tracks, .. }) => {
                Some(silence_body(this.language(), tracks))
            }
            other => panic!("the sheet asks about silence: {other:?}"),
        })
    }

    pub(crate) fn is_empty(folder: &Path) -> bool {
        std::fs::read_dir(folder).unwrap().next().is_none()
    }

    /// The three commands that go through the audio export form.
    const COMMANDS: [&str; 3] = ["mix", "cycle", "stems"];

    /// Gives one of [`COMMANDS`] and presses Export on the form, with the destination its dialog
    /// will answer.
    fn export(
        command: &str,
        folder: &Path,
        app: &Entity<AurisApp>,
        cx: &mut VisualTestContext,
    ) -> PathBuf {
        let path = match command {
            "stems" => folder.to_path_buf(),
            name => folder.join(name).with_extension("wav"),
        };
        will_choose(app, cx, &path);
        match command {
            "mix" => cx.dispatch_action(actions::ExportAudio),
            "cycle" => cx.dispatch_action(actions::ExportCycle),
            _ => cx.dispatch_action(actions::ExportStems),
        }
        paint(app, cx);
        click("export-dialog-confirm", cx);
        paint(app, cx);
        path
    }

    #[gpui::test]
    fn stopping_at_the_question_writes_nothing(cx: &mut TestAppContext) {
        let (app, cx, folder) = with_a_silent_part(cx);
        for command in COMMANDS {
            export(command, folder.path(), &app, cx);
            let body = asked(&app, cx).expect("a question is open");
            assert!(body.contains("Lost Piano"), "{body}");
            assert!(is_empty(folder.path()), "{command}");

            click("prompt-cancel", cx);
            paint(&app, cx);
            app.read_with(cx, |this, _| {
                assert!(this.prompt.is_none());
                assert!(this.export.is_none() && !this.choosing_export);
                assert!(
                    this.scripted_export_destination.is_some(),
                    "no destination was asked for"
                );
            });
            assert!(is_empty(folder.path()), "{command}");
        }
    }

    #[gpui::test]
    fn exporting_anyway_writes_what_it_always_did(cx: &mut TestAppContext) {
        let (app, cx, folder) = with_a_silent_part(cx);
        for command in COMMANDS {
            let place = folder.path().join(command);
            std::fs::create_dir(&place).unwrap();
            let path = export(command, &place, &app, cx);
            assert!(asked(&app, cx).is_some(), "{command}");
            assert!(is_empty(&place), "{command}");

            click("prompt-ok", cx);
            paint(&app, cx);
            app.read_with(cx, |this, _| {
                assert!(this.prompt.is_none());
                let export = this.export.as_ref().expect("the export ran");
                assert_eq!(export.path, path);
                assert!(matches!(export.result, Some(Ok(_))), "{:?}", export.result);
            });
            assert!(!is_empty(&place), "{command}");
            // Closes the finished export, as a user would before the next one.
            click("export-cancel", cx);
            paint(&app, cx);
        }
    }

    #[gpui::test]
    fn a_song_that_all_sounds_is_exported_without_a_question(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        app.update(cx, |this, _| add_part(this, "Lead", "auris.synth.lead"));
        paint(&app, cx);
        let folder = tempfile::tempdir().unwrap();
        let path = export("mix", folder.path(), &app, cx);
        assert_eq!(asked(&app, cx), None);
        assert!(path.is_file());
    }

    /// Presses and releases a key. A focused button is pressed by the release.
    fn stroke(key: &str, app: &Entity<AurisApp>, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes(key);
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
        });
        paint(app, cx);
    }

    #[gpui::test]
    fn the_question_is_opened_and_answered_from_the_keyboard(cx: &mut TestAppContext) {
        let (app, cx, folder) = with_a_silent_part(cx);
        will_choose(&app, cx, &folder.path().join("Song.wav"));
        for answer in ["escape", "enter"] {
            cx.dispatch_action(actions::ExportAudio);
            paint(&app, cx);
            stroke("enter", &app, cx);
            assert!(asked(&app, cx).is_some(), "one stroke opens the question");
            assert!(is_empty(folder.path()), "and does not answer it");
            stroke(answer, &app, cx);
            assert_eq!(asked(&app, cx), None);
            assert_eq!(is_empty(folder.path()), answer == "escape");
        }
    }

    #[gpui::test]
    fn replacing_the_project_takes_its_question_away(cx: &mut TestAppContext) {
        let (app, cx, folder) = with_a_silent_part(cx);
        export("mix", folder.path(), &app, cx);
        assert!(asked(&app, cx).is_some());
        app.update(cx, |this, _| this.new_project());
        assert_eq!(asked(&app, cx), None);
    }
}
