use crate::gpui;
use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
#[path = "../../auris-gpui/src/ui/singer_artwork.rs"]
mod artwork;
#[path = "../../auris-gpui/src/settings_window/voice_banks.rs"]
mod voice_banks;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::TryRecvError,
    },
    time::Duration,
};

use auris_i18n::{Key, messages};
use auris_session::{
    BackendKind, SessionError, SingPlan, SingerLandingJob, SingerTakeState, SingerVoiceLoadResult,
    StagedVoiceBank, VoicevoxConnection, library::installed_voices_in, prelude::TrackId,
    stage_project_voice_bank,
};

use crate::{
    editor::{Editor, Result, RollNote},
    gpui::{AnyElement, Context, Div, Stateful, div, prelude::*, px},
};

use super::{PianoRoll, button, singer_labels};

#[path = "gpui_singer/diff.rs"]
mod diff;
#[path = "../../auris-gpui/src/ui/diffsinger_form.rs"]
mod diffsinger_form;
#[path = "gpui_singer/finder.rs"]
pub(super) mod finder;
#[path = "gpui_singer/leap.rs"]
mod leap;
#[cfg(target_os = "android")]
#[path = "gpui_singer/models.rs"]
mod models;
#[path = "gpui_singer/voicevox.rs"]
mod voicevox;

const MODEL_LOADING: u32 = u32::MAX;
const CHECKING_SYNTHESIS: u32 = u32::MAX - 1;

#[derive(Default)]
enum Menu {
    #[default]
    Hidden,
    Voices(Vec<auris_session::ShelfVoice>),
    Finder(Box<finder::Finder>),
    Speakers,
    #[cfg(target_os = "android")]
    CoreModels(TrackId, bool),
    Diff(Box<diff::Form>),
    Leap(Box<leap::Form>),
    Voicevox(Box<voicevox::Setup>),
    VoicevoxStyles(Box<voicevox::Styles>),
    VoicevoxConfirm(TrackId, Box<VoicevoxConnection>),
    Portrait(auris_session::SingerPortraitSource, Box<VoicevoxConnection>),
}

// Keep distinct gesture tokens for nested surfaces, including the two
// confirmation steps. A delayed Back must not close their parent as well.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct BackTarget(TrackId, Surface);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Finder,
    Voices,
    Speakers,
    Portrait,
    Confirm,
    Core,
    DeleteCore,
    Diff,
    Leap,
    Setup,
    Melody,
    Singing,
    Advanced,
    Styles,
    Policy(u32),
    Saving,
}

impl PianoRoll {
    pub(super) fn singer_back_target(&self) -> Option<BackTarget> {
        let editor = self.editor.as_ref().ok()?;
        if !editor.is_singer() || self.singer.work.is_some() {
            return None;
        }
        let track = editor.track();
        let surface = match &self.singer.menu {
            Menu::Finder(finder) if finder.track == track => Surface::Finder,
            Menu::Voices(_) => Surface::Voices,
            Menu::Speakers => Surface::Speakers,
            Menu::Portrait(..) => Surface::Portrait,
            Menu::VoicevoxConfirm(id, _) if *id == track => Surface::Confirm,
            Menu::CoreModels(id, confirm) if *id == track => {
                if *confirm {
                    Surface::DeleteCore
                } else {
                    Surface::Core
                }
            }
            Menu::Diff(form) if form.track == Some(track) => {
                if form.saving {
                    Surface::Saving
                } else {
                    Surface::Diff
                }
            }
            Menu::Leap(form) if form.track == Some(track) => {
                if form.pending.is_some() {
                    Surface::Saving
                } else {
                    Surface::Leap
                }
            }
            Menu::Voicevox(form) if form.track == Some(track) => form.surface(),
            Menu::VoicevoxStyles(styles) if styles.track == track => styles.surface(),
            _ => return None,
        };
        Some(BackTarget(track, surface))
    }

    pub(super) fn dismiss_singer(&mut self, BackTarget(track, surface): BackTarget) {
        if matches!(surface, Surface::Finder) {
            self.close_voice_finder();
        }
        self.singer.menu = match surface {
            Surface::Saving => return,
            Surface::DeleteCore => Menu::CoreModels(track, false),
            Surface::Finder | Surface::Core | Surface::Diff | Surface::Leap => {
                Menu::Voices(self.voice_choices())
            }
            Surface::Styles => Menu::Speakers,
            Surface::Policy(_)
            | Surface::Melody
            | Surface::Singing
            | Surface::Advanced
            | Surface::Setup => match &mut self.singer.menu {
                Menu::Voicevox(form) => match form.dismiss(surface) {
                    Some(parent) => parent,
                    None => return,
                },
                Menu::VoicevoxStyles(styles) => {
                    styles.policy = Default::default();
                    return;
                }
                _ => return,
            },
            Surface::Voices | Surface::Speakers | Surface::Portrait | Surface::Confirm => {
                Menu::Hidden
            }
        };
    }
}

enum LyricField {
    Note,
    Phonemes,
    Line,
    Reading(String),
}

struct LyricPrompt {
    notes: Vec<RollNote>,
    document: PathBuf,
    revision: u64,
    field: LyricField,
}

struct Work {
    track: TrackId,
    automatic: bool,
    singing: bool,
    cancelled: AtomicBool,
    progress: AtomicU32,
    revision: u64,
}

#[derive(Default)]
pub(super) struct SingerPanel {
    dictionary_open: bool,
    catalogs: crate::voice_catalog::Catalogs,
    // Keep ownership until the worker hands back completed speakers, even after Back.
    range_worker: crate::range_worker::RangeWorker,
    portraits: artwork::ArtworkCache<4>,
    icons: artwork::ArtworkCache<256>,
    auto: crate::auto_sing::AutoSing,
    failures: std::collections::HashMap<TrackId, super::singer_schedule::SingerFailure>,
    timer: Option<(TrackId, u64, crate::gpui::Task<()>)>,
    #[cfg(target_os = "android")]
    library: models::Library,
    connections: Vec<auris_session::VoicevoxSetup>,
    banks: voice_banks::Banks,
    settings_form: Option<Box<voicevox::Setup>>,
    settings_bank: Option<Box<Menu>>,
    menu: Menu,
    work: Option<Arc<Work>>,
    badges: std::cell::RefCell<TakeBadges>,
}

#[derive(Default)]
struct TakeBadges {
    revision: u64,
    states: std::collections::HashMap<TrackId, SingerTakeState>,
}

impl SingerPanel {
    fn take_state(&self, editor: &Editor, track: TrackId) -> SingerTakeState {
        let session = editor.session();
        let mut cache = self.badges.borrow_mut();
        if cache.revision != session.revision() {
            cache.states.clear();
            cache.revision = session.revision();
        }
        *cache.states.entry(track).or_insert_with(|| {
            session
                .singer_take_state(track)
                .unwrap_or(SingerTakeState::Behind)
        })
    }

    pub(super) fn header_badge(&self, editor: &Editor, track: TrackId) -> Option<Div> {
        editor.project().track(track)?.kind.as_singer()?;
        let singing = self
            .work
            .as_ref()
            .is_some_and(|w| w.track == track && w.singing && !w.cancelled.load(Ordering::Relaxed));
        let key = singer_labels::header_key(singing, self.take_state(editor, track))?;
        Some(
            div()
                .text_xs()
                .truncate()
                .text_color(gpui::rgb(if singing {
                    palette().accent_text
                } else {
                    palette().warning
                }))
                .child(key.get(ui_language())),
        )
    }

    #[cfg(target_os = "android")]
    pub(super) fn busy(&self) -> bool {
        self.work.is_some() || matches!(self.menu, Menu::Finder(_))
    }

    pub(super) fn cancel(&mut self) {
        self.dictionary_open = false;
        self.portraits.invalidate();
        self.icons.invalidate();
        self.auto = Default::default();
        self.catalogs.clear();
        self.range_worker.reset();
        self.failures.clear();
        self.timer = None;
        if let Some(work) = &self.work {
            work.cancelled.store(true, Ordering::Relaxed);
        }
        self.menu = Menu::Hidden;
        self.badges.get_mut().states.clear();
    }

    // Keep the job visible even when a different instrument is selected.
    pub(super) fn active_job(&self, editor: &Editor, cx: &Context<PianoRoll>) -> Option<Div> {
        let work = self.work.as_ref()?;
        let lang = ui_language();
        let cancelled = work.cancelled.load(Ordering::Relaxed);
        let progress = work.progress.load(Ordering::Relaxed);
        let status = if cancelled {
            Key::SingerCancelling.get(ui_language()).to_string()
        } else if progress == CHECKING_SYNTHESIS {
            Key::VoiceSetupTestingSynthesis.get(lang).to_string()
        } else if progress == MODEL_LOADING {
            Key::SingerLoadingModel.get(ui_language()).to_string()
        } else {
            format!(
                "{} {:.0}%",
                Key::TakeRendering.get(ui_language()),
                f32::from_bits(progress) * 100.0
            )
        };
        let track = work.track;
        let active = editor.project().track(track);
        let name = active.map_or_else(|| format!("#{}", track.0), |t| t.name.clone());
        let displayed = Arc::clone(work);
        let cancel_target = Arc::clone(work);
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .flex_shrink_0()
                .child(format!("{} · {}", Key::SingerActiveJob.get(lang), name))
                .child(
                    singer_labels::TakeStatus::Rendering(status)
                        .row(
                            lang,
                            gpui::rgb(palette().accent_text).into(),
                            gpui::rgb(palette().warning).into(),
                            None,
                        )
                        .text_sm()
                        .w_full(),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .children((track != editor.track() && active.is_some()).then(|| {
                            button("show-active-singer", Key::SingerShowTrack.get(lang))
                                .min_h(px(44.))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    if !view.singer_is_working(&displayed) {
                                        return;
                                    }
                                    view.edit(
                                        |editor| {
                                            if let Some(index) = editor
                                                .project()
                                                .tracks
                                                .iter()
                                                .position(|t| t.id == track)
                                            {
                                                editor.select(index as i32)?;
                                            }
                                            Ok(())
                                        },
                                        cx,
                                    );
                                }))
                        }))
                        .children((!cancelled).then(|| {
                            button("cancel-singer", Key::Cancel.get(lang))
                                .min_h(px(44.))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    if !view.singer_is_working(&cancel_target) {
                                        return;
                                    }
                                    cancel_target.cancelled.store(true, Ordering::Relaxed);
                                    view.singer.auto.disable(track);
                                    view.message =
                                        Some(Key::SingerCancelling.get(ui_language()).into());
                                    cx.notify();
                                }))
                        })),
                ),
        )
    }

    pub(super) fn controls(
        &mut self,
        content: Stateful<Div>,
        editor: &Editor,
        cx: &Context<PianoRoll>,
    ) -> Stateful<Div> {
        let track = editor.track();
        let session = editor.session();
        let info = session.singer_voice_info(track).ok().flatten();
        let voice_label = info.as_ref().map_or_else(
            || Key::CmdChooseVoice.get(ui_language()).to_string(),
            |info| info.name.clone(),
        );
        let lang = ui_language();
        let active = session.japanese_dictionary();
        let custom = active.is_some_and(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("custom-"))
        });
        let label = singer_labels::dictionary_label(
            custom.then(|| Key::ValueCustomDictionary.get(lang).to_owned()),
            active.is_some(),
            lang,
        );
        let content = content
            .child(
                button(
                    "dictionary-toggle",
                    format!("{} · {label}", Key::JapaneseDictionaryHeading.get(lang)),
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.singer.dictionary_open = !view.singer.dictionary_open;
                    cx.notify();
                })),
            )
            .when(self.dictionary_open, |content| {
                content.child(Key::JapaneseDictionaryNote.get(lang)).child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .flex_wrap()
                        .child(
                            button("dictionary-choose", Key::MenuChoose.get(lang)).on_click(
                                cx.listener(|view, _, _, cx| view.choose_dictionary(false, cx)),
                            ),
                        )
                        .when(custom, |row| {
                            row.child(
                                button("dictionary-clear", Key::MenuClear.get(lang)).on_click(
                                    cx.listener(|view, _, _, cx| view.choose_dictionary(true, cx)),
                                ),
                            )
                        }),
                )
            })
            .child(Key::SingerVoiceLabel.get(lang));
        let status_row = |status: &singer_labels::TakeStatus| {
            status
                .row(
                    lang,
                    gpui::rgb(palette().muted).into(),
                    gpui::rgb(palette().warning).into(),
                    None,
                )
                .w_full()
                .flex_shrink_0()
                .text_sm()
        };
        if let Some(work) = &self.work {
            let content = content.child(voice_label);
            if work.track == track {
                return content;
            }
            let status = singer_labels::TakeStatus::idle(
                false,
                self.failures
                    .get(&track)
                    .map(|failure| failure.message.clone()),
                || info.as_ref().map(|_| self.take_state(editor, track)),
            );
            return content.child(status_row(&status));
        }

        let extra = match &self.menu {
            #[cfg(target_os = "android")]
            Menu::CoreModels(id, confirm) if *id == track => {
                Some(core_controls(track, *confirm, cx))
            }
            Menu::Diff(form) if form.track == Some(track) => Some(form.render(cx)),
            Menu::Leap(form) if form.track == Some(track) => Some(form.render(cx)),
            Menu::Voicevox(form) if form.track == Some(track) => Some(form.render(cx)),
            Menu::VoicevoxStyles(styles) if styles.track == track => Some(
                styles.render(
                    editor
                        .project()
                        .track(track)
                        .map_or("", |t| t.name.as_str()),
                    cx,
                ),
            ),
            Menu::Portrait(source, connection)
                if session
                    .singer_portrait_source(track)
                    .ok()
                    .flatten()
                    .as_ref()
                    == Some(source) =>
            {
                let source = source.clone();
                let connection = connection.clone();
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(connection.url.clone())
                        .child(connection.speaker.clone())
                        .child(
                            button("portrait-confirm", Key::SingerPortraitRetry.get(lang))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.singer.menu = Menu::Hidden;
                                    view.request_portrait(
                                        source.clone(),
                                        Some(connection.clone()),
                                        cx,
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(button("portrait-close", Key::Cancel.get(lang)).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.singer.menu = Menu::Hidden;
                                cx.notify();
                            }),
                        )),
                )
            }
            Menu::VoicevoxConfirm(selected_track, connection) if *selected_track == track => {
                Some(voicevox::confirm(track, connection, cx))
            }
            _ => None,
        };
        if let Some(extra) = extra {
            return content.child(extra);
        }
        let content = content.child(
            button("singer-voice", voice_label)
                .flex_shrink_0()
                .on_click(cx.listener(|view, _, _, cx| view.show_singer_voices(cx))),
        );
        // Keep selection lists independent of the current portrait and render controls.
        if let Some(voices) = self.voice_buttons(
            track,
            session
                .project()
                .track(track)
                .map_or("", |t| t.name.as_str()),
            info.as_ref(),
            cx,
        ) {
            return content.child(voices.flex_shrink_0());
        }
        let content = content.children(
            session
                .singer_portrait_source(track)
                .ok()
                .flatten()
                .and_then(|source| match self.portraits.get(&source)? {
                    Ok(_) => self.portraits.card(&source),
                    Err(_) => Some(
                        button("singer-portrait-retry", Key::SingerPortraitRetry.get(lang))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let Ok(editor) = &view.editor else { return };
                                match editor.session().singer_voicevox_connection(track) {
                                    Ok(connection) => {
                                        view.singer.menu =
                                            Menu::Portrait(source.clone(), Box::new(connection))
                                    }
                                    Err(error) => view.report_singer_error(error, cx),
                                }
                                cx.notify();
                            }))
                            .into_any_element(),
                    ),
                }),
        );
        let content = content.children(singer_labels::take_voice_row(
            session.project(),
            track,
            lang,
        ));
        let frames = button("export-singer-frames", Key::CmdExportSingerFrames.get(lang))
            .h_auto()
            .min_h(px(44.))
            .py_2()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.report_project_operation(cx, |v, cx| v.export_singer_frames(track, cx));
            }));
        let Some(info) = info else {
            return content
                .child(status_row(&singer_labels::TakeStatus::NoVoice))
                .child(frames);
        };

        let revision = session.revision();
        let badge = self.take_state(editor, track);
        let speaker = self
            .catalogs
            .get(&info.path)
            .and_then(|(connection, catalog)| {
                singer_labels::live_speaker(&info, connection, catalog)
            })
            .or_else(|| info.speaker.clone())
            .unwrap_or_else(|| Key::SingerDefaultSpeaker.get(ui_language()).to_string());
        let content = content
            .child(singer_labels::backend_key(info.backend).get(ui_language()))
            .child(Key::SingerSpeakerLabel.get(ui_language()))
            .child(
                button("singer-speaker", speaker)
                    .h_auto()
                    .min_h(px(44.))
                    .py_2()
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.show_singer_speakers(track, cx)),
                    ),
            )
            .children((info.speakers.len() > 1).then(|| {
                button("singer-next-speaker", Key::CmdNextSpeaker.get(lang))
                    .min_h(px(44.))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit(
                            |editor| {
                                let session = editor.singer_session();
                                let next = session
                                    .next_singer_speaker(track)?
                                    .ok_or(Key::ErrorOneSpeaker.get(ui_language()))?;
                                session.set_singer_speaker(track, Some(&next))?;
                                Ok(())
                            },
                            cx,
                        );
                    }))
            }));
        if matches!(self.menu, Menu::Speakers) {
            return content
                .children((info.backend == BackendKind::Voicevox).then(|| {
                    button(
                        "voicevox-refresh-singers",
                        Key::VoiceSetupLoadSingers.get(ui_language()),
                    )
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.load_voicevox_styles(track, cx)),
                    )
                }))
                .children(
                    info.speakers
                        .into_iter()
                        .enumerate()
                        .map(|(index, speaker)| {
                            button(("singer-speaker-choice", index), speaker.clone())
                                .when(info.speaker.as_ref() == Some(&speaker), |row| {
                                    row.bg(gpui::rgb(palette().selected))
                                })
                                .h_auto()
                                .py_2()
                                .min_h(px(44.))
                                .flex_shrink_0()
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.edit(
                                        |editor| {
                                            Ok(editor
                                                .singer_session()
                                                .set_singer_speaker(track, Some(&speaker))?)
                                        },
                                        cx,
                                    );
                                    view.singer.menu = Menu::Hidden;
                                }))
                        }),
                );
        }
        let queued = self
            .timer
            .as_ref()
            .is_some_and(|(id, rev, _)| *id == track && *rev == revision)
            && badge != SingerTakeState::Current;
        let failure = self.failures.get(&track).filter(|_| !queued);
        let status =
            singer_labels::TakeStatus::idle(queued, failure.map(|f| f.message.clone()), || {
                Some(badge)
            });
        let is_voicevox = info.backend == BackendKind::Voicevox;
        content
            .children(
                singer_labels::capability_rows(session, track, &info.capabilities, lang)
                    .map(|row| row.text_sm().text_color(gpui::rgb(palette().muted))),
            )
            .children((info.backend == BackendKind::LeapSinger).then(|| {
                button("leap-check", Key::VoiceSetupTestSynthesis.get(lang))
                    .h_auto()
                    .min_h(px(44.))
                    .py_2()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.run_singer_action(track, Action::CheckLeapSinger, cx);
                    }))
            }))
            .children(is_voicevox.then(|| {
                button(
                    "voicevox-edit-connection",
                    Key::BrowserSetupVoicevox.get(ui_language()),
                )
                .on_click(cx.listener(move |view, _, _, cx| view.open_voicevox_setup(track, cx)))
            }))
            .child(status_row(&status))
            .children(failure.and_then(|f| f.note).map(|(clip, index)| {
                button("reveal-singer-lyric", Key::SingerRevealLyric.get(lang))
                    .h_auto()
                    .min_h(px(44.))
                    .py_2()
                    .on_click(cx.listener(move |v, _, _, cx| {
                        let Ok(editor) = &mut v.editor else { return };
                        let Some(start) = editor.select_failed_lyric(revision, track, clip, index)
                        else {
                            v.message = Some(Key::MobileLyricsChanged.get(ui_language()).into());
                            cx.notify();
                            return;
                        };
                        v.arrangement.reveal_bar(editor.signatures().bar_of(start));
                        v.grid.reveal_notes(
                            editor,
                            &std::collections::BTreeSet::from([index]),
                            index,
                        );
                        v.event_list.suspended = true;
                        v.curve_lane = Default::default();
                        v.show_panel(super::Panel::Roll, cx);
                    }))
            }))
            .children(status.action().map(|action| {
                button("sing", action.get(lang)).on_click(cx.listener(move |view, _, _, cx| {
                    if is_voicevox {
                        view.confirm_voicevox(track, cx);
                    } else {
                        view.run_singer_action(track, Action::Sing(None), cx);
                    }
                }))
            }))
            .child(
                button(
                    "auto-sing",
                    if self.auto.enabled(track) {
                        Key::MobileAutoSingOn
                    } else {
                        Key::MobileAutoSingOff
                    }
                    .get(lang),
                )
                .h_auto()
                .min_h(px(44.))
                .py_2()
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.singer.auto.toggle(track);
                    v.singer.timer = None;
                    cx.notify();
                })),
            )
            .child(frames)
    }

    fn voice_buttons(
        &self,
        track: TrackId,
        target: &str,
        current: Option<&auris_session::SingerVoiceInfo>,
        cx: &Context<PianoRoll>,
    ) -> Option<Div> {
        let Menu::Voices(voices) = &self.menu else {
            return None;
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(messages::voice_target(ui_language(), target))
                .child(
                    button("find-singing-voices", Key::VoiceMap.get(ui_language()))
                        .min_h(px(44.))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.open_voice_finder(track, false, cx)
                        })),
                )
                .children(core_button(track, cx))
                .children(voices.iter().enumerate().map(|(index, voice)| {
                    let path = voice.path.clone();
                    let entry = path.clone();
                    let title = voice.name.clone();
                    let speaker = voice.style.as_ref().map(|s| s.choice.name.clone());
                    let selected = singer_labels::voice_selected(voice, current);
                    let choice = voice.clone();
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.))
                        .flex_shrink_0()
                        .children(
                            self.icons
                                .get(&auris_session::SingerPortraitSource::for_library_voice(
                                    path.clone(),
                                    speaker.clone(),
                                ))
                                .and_then(|result| result.as_ref().ok()?.as_ref())
                                .map(|image| {
                                    gpui::img(Arc::clone(image))
                                        .size(px(24.))
                                        .object_fit(gpui::ObjectFit::Contain)
                                }),
                        )
                        .child(
                            button(("singer-voice-choice", index), voice.name.clone())
                                .when(selected, |row| row.bg(gpui::rgb(palette().selected)))
                                .min_h(px(44.))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.choose_library_voice(track, &choice, cx);
                                })),
                        )
                        .when(
                            matches!(
                                BackendKind::from_path(&entry),
                                Some(BackendKind::DiffSinger | BackendKind::LeapSinger)
                            ),
                            |row| {
                                row.child(
                                    button(
                                        ("voice-documents", index),
                                        Key::SingerDocuments.get(ui_language()),
                                    )
                                    .min_h(px(44.))
                                    .on_click(cx.listener(
                                        move |v, _, _, cx| {
                                            v.read_voice_documents(title.clone(), &entry, cx);
                                        },
                                    )),
                                )
                            },
                        )
                }))
                .child(
                    button(
                        "voicevox-setup",
                        Key::BrowserSetupVoicevox.get(ui_language()),
                    )
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.open_voicevox_setup(track, cx)),
                    ),
                )
                .child(
                    button("diff-setup", Key::BrowserSetupDiffSinger.get(ui_language()))
                        .min_h(px(44.))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Err(error) = view.start_voice_import(track, ImportMode::Diff, cx)
                            {
                                view.report_singer_error(error, cx);
                            }
                        })),
                )
                .child(
                    button("leap-setup", Key::BrowserSetupLeapSinger.get(ui_language()))
                        .min_h(px(44.))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Err(error) = view.start_voice_import(track, ImportMode::Leap, cx)
                            {
                                view.report_singer_error(error, cx);
                            }
                        })),
                )
                .child(
                    button(
                        "import-voice-folder",
                        Key::SingerImportFolder.get(ui_language()),
                    )
                    .on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.import_voice_folder(track, false, cx)
                        }),
                    ),
                )
                .child(
                    button(
                        "import-project-voice-folder",
                        Key::SingerImportProjectFolder.get(ui_language()),
                    )
                    .on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.import_voice_folder(track, true, cx)
                        }),
                    ),
                ),
        )
    }
}

fn core_button(track: TrackId, cx: &Context<PianoRoll>) -> Option<Stateful<Div>> {
    #[cfg(target_os = "android")]
    if auris_session::voice_setup::voicevox_core_installed() {
        return Some(button("core-models", "VOICEVOX CORE").on_click(cx.listener(
            move |view, _, _, cx| {
                view.singer.menu = Menu::CoreModels(track, false);
                cx.notify();
            },
        )));
    }
    let _ = (track, cx);
    None
}

#[cfg(target_os = "android")]
fn core_controls(track: TrackId, confirm: bool, cx: &Context<PianoRoll>) -> Div {
    let lang = ui_language();
    let panel = div().flex().flex_col().gap(px(6.)).child("VOICEVOX CORE");
    let panel = if confirm {
        panel.child(Key::SingerCoreDeletePrompt.get(lang)).child(
            button("core-delete-confirm", Key::SingerCoreDelete.get(lang)).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.remove_core_models(track, cx);
                },
            )),
        )
    } else {
        panel
            .child(
                button("core-select", Key::BrowserSetupVoicevox.get(lang)).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.open_local_voicevox_setup(track, cx);
                    },
                )),
            )
            .child(
                button("core-replace", Key::SingerCoreReplace.get(lang)).on_click(cx.listener(
                    move |view, _, _, cx| {
                        if let Err(error) =
                            view.start_voice_import(track, ImportMode::ReplaceCore, cx)
                        {
                            view.report_singer_error(error, cx);
                        }
                    },
                )),
            )
            .child(
                button("core-delete", Key::SingerCoreDelete.get(lang)).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.singer.menu = Menu::CoreModels(track, true);
                        cx.notify();
                    },
                )),
            )
    };
    panel.child(
        button("core-cancel", Key::Cancel.get(lang)).on_click(cx.listener(|view, _, _, cx| {
            if let Some(target) = view.singer_back_target() {
                view.dismiss_singer(target);
            }
            cx.notify();
        })),
    )
}

enum Action {
    Choose(PathBuf, Option<String>),
    ChooseProject(StagedVoiceBank),
    Speakers,
    CheckLeapSinger,
    Sing(Option<Box<VoicevoxConnection>>),
    Auto,
}

#[derive(Clone, Copy, PartialEq)]
enum ImportMode {
    Library,
    Project,
    ReplaceCore,
    Diff,
    Leap,
}

/// Keep the current staged form until a replacement folder has loaded successfully.
fn setup_folder_actions(track: Option<TrackId>, mode: ImportMode, cx: &Context<PianoRoll>) -> Div {
    let lang = ui_language();
    div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .child(
            button("voice-setup-folder", Key::VoiceSetupChooseFolder.get(lang))
                .h_auto()
                .min_h(px(44.))
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Err(error) = view.pick_voice_folder(track, mode, cx) {
                        view.report_singer_error(error, cx);
                    }
                })),
        )
        .child(
            button("voice-setup-close", Key::Cancel.get(lang))
                .h_auto()
                .min_h(px(44.))
                .on_click(cx.listener(|view, _, _, cx| {
                    if view.document_transfer.is_none() {
                        view.finish_bank_setup(false);
                        cx.notify();
                    }
                })),
        )
}

enum ImportedVoice {
    Diff(Box<diff::Form>),
    Leap(Box<leap::Form>),
    #[cfg(target_os = "android")]
    Core,
    Library,
    Project(StagedVoiceBank),
}

impl PianoRoll {
    pub(super) fn poll_singer_portrait(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.singer.icons.release_images(window);
        if self.panel == super::Panel::Sound
            && self.editor.as_ref().is_ok_and(|e| e.is_singer())
            && let Menu::Voices(voices) = &self.singer.menu
            && self.singer.icons.pending.is_none()
            && let Some(source) = voices
                .iter()
                .map(|voice| {
                    auris_session::SingerPortraitSource::for_library_voice(
                        voice.path.clone(),
                        voice.style.as_ref().map(|s| s.choice.name.clone()),
                    )
                })
                .filter(|source| source.backend() == Some(BackendKind::Voicevox))
                .take(256)
                .find(|source| self.singer.icons.get(source).is_none())
        {
            let generation = self.singer.icons.generation;
            self.singer.icons.pending = Some((source.clone(), generation));
            cx.spawn(async move |view, cx| {
                let worker = source.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { artwork::icon(&worker) })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    view.singer.icons.finish(source, generation, result);
                    cx.notify();
                });
            })
            .detach();
        }
        let cache = &mut self.singer.portraits;
        cache.release_images(window);
        if self.panel != super::Panel::Sound
            || cache.pending.is_some()
            || !matches!(self.singer.menu, Menu::Hidden)
        {
            return;
        }
        let Ok(editor) = &self.editor else { return };
        if !editor.is_singer() {
            return;
        }
        let Ok(Some(source)) = editor.session().singer_portrait_source(editor.track()) else {
            return;
        };
        if cache.get(&source).is_some() {
            return;
        }
        self.request_portrait(source, None, cx);
    }

    fn request_portrait(
        &mut self,
        source: auris_session::SingerPortraitSource,
        confirmed: Option<Box<VoicevoxConnection>>,
        cx: &mut Context<Self>,
    ) {
        let cache = &mut self.singer.portraits;
        if cache.pending.is_some() {
            return;
        }
        if confirmed.is_some() {
            // A failed shelf icon may have been cached while the Engine was offline.
            let icon = auris_session::SingerPortraitSource::for_library_voice(
                source.path().to_owned(),
                None,
            );
            if matches!(self.singer.icons.get(&icon), Some(Err(_))) {
                self.singer.icons.forget(&icon);
            }
        }
        cache.forget(&source);
        let generation = cache.generation;
        cache.pending = Some((source.clone(), generation));
        cx.spawn(async move |view, cx| {
            let worker = source.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    match confirmed {
                        Some(connection) => artwork::confirmed(&connection),
                        None => artwork::load(&worker),
                    }
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.singer.portraits.finish(source, generation, result);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn add_singer(&mut self, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let name =
            messages::new_singer_track_name(ui_language(), editor.project().tracks.len() + 1);
        self.edit(|editor| editor.add_singer_track(&name), cx);
        if self.message.is_none() {
            self.show_panel(super::Panel::Sound, cx);
        }
    }

    fn read_voice_documents(&mut self, title: String, entry: &Path, cx: &mut Context<Self>) {
        let (Ok(editor), Ok(projects)) = (&self.editor, self.project_library()) else {
            return;
        };
        let lang = ui_language();
        let Some(read) = editor
            .session()
            .voice_notice_reader(entry, &projects.voices_directory())
        else {
            self.show_voice_notice(title, Key::MobileZipMissing.get(lang).into(), cx);
            return;
        };
        self.document_transfer = Some(Key::MobileZipReading);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let text = cx
                .background_executor()
                .spawn(async move {
                    let docs = read();
                    if docs.is_empty() {
                        return Key::MobileZipMissing.get(lang).to_owned();
                    }
                    docs.into_iter()
                        .map(|(name, text)| {
                            format!(
                                "{}\n\n{}",
                                name.display(),
                                text.unwrap_or_else(|| Key::MobileZipUnreadable.get(lang).into())
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n\n")
                })
                .await;
            let _ = view.update(cx, |v, cx| {
                v.document_transfer = None;
                v.show_voice_notice(title, text, cx);
            });
        })
        .detach();
    }

    fn choose_dictionary(&mut self, clear: bool, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| {
            if view.document_transfer.is_some() || view.singer.busy() || view.agent.busy {
                return Err(auris_i18n::Key::MobileRequestInProgress
                    .get(crate::gpui_roll::ui_language())
                    .into());
            }
            let root = view.project_library()?.dictionary_shelf();
            let selection = if clear {
                None
            } else {
                let staging = crate::dictionary::stage(&root)?;
                let receiver = crate::gpui_project_picker::request_dictionary(staging.path())?;
                Some((staging, receiver))
            };
            view.document_transfer = Some(Key::JapaneseDictionaryHeading);
            let executor = cx.background_executor().clone();
            cx.spawn(async move |view, cx| {
                let result = async {
                    let staging = if let Some((dir, reply)) = selection {
                        if !crate::gpui_project_picker::picked_folder(&executor, reply).await? {
                            return Ok(None);
                        }
                        Some(dir)
                    } else {
                        None
                    };
                    executor
                        .spawn(async move {
                            let shipped = auris_session::library::installed_dictionary();
                            crate::dictionary::select(&root, staging, shipped.as_deref()).map(Some)
                        })
                        .await
                }
                .await;
                let _ = view.update(cx, |view, cx| {
                    view.document_transfer = None;
                    view.report_project_operation(cx, |view, _| {
                        if let Some((custom, loaded)) = result? {
                            view.projects
                                .as_mut()
                                .ok_or(
                                    auris_i18n::Key::MobileStorageUnavailable
                                        .get(crate::gpui_roll::ui_language()),
                                )?
                                .dictionary_preference(custom);
                            let editor = view
                                .editor
                                .as_mut()
                                .map_err(|_| crate::gpui_roll::open_project_first())?;
                            editor.singer_session().apply_prepared_dictionary(loaded);
                            view.singer.dictionary_open = false;
                        }
                        Ok(())
                    });
                });
            })
            .detach();
            Ok(())
        });
    }

    fn show_singer_voices(&mut self, cx: &mut Context<Self>) {
        self.singer.menu = if matches!(self.singer.menu, Menu::Voices(_)) {
            Menu::Hidden
        } else {
            Menu::Voices(self.voice_choices())
        };
        cx.notify();
    }

    fn voice_choices(&self) -> Vec<auris_session::ShelfVoice> {
        let Ok(editor) = &self.editor else {
            return Vec::new();
        };
        let mut rows: Vec<_> = editor
            .session()
            .project_voice_banks()
            .into_iter()
            .map(|(name, path)| auris_session::ShelfVoice::voice(name, path))
            .collect();
        if let Ok(library) = self.project_library() {
            let installed = installed_voices_in(&[library.voices_directory()]);
            rows.extend(crate::voice_catalog::rows(
                editor.session(),
                &self.singer.catalogs,
                &installed,
            ));
        }
        rows
    }

    fn choose_library_voice(
        &mut self,
        track: TrackId,
        voice: &auris_session::ShelfVoice,
        cx: &mut Context<Self>,
    ) {
        let Ok(editor) = &mut self.editor else { return };
        if editor.track() != track || self.singer.busy() {
            return;
        }
        let speaker = match crate::voice_catalog::select(
            editor.singer_session(),
            &self.singer.catalogs,
            voice,
        ) {
            Ok(None) if voice.style.is_some() => {
                self.singer.menu = Menu::Voices(self.voice_choices());
                self.report_singer_error(Key::VoicevoxConnectionChanged.get(ui_language()), cx);
                return;
            }
            Ok(speaker) => speaker,
            Err(error) => return self.report_singer_error(error, cx),
        };
        self.run_singer_action(track, Action::Choose(voice.path.clone(), speaker), cx);
    }

    fn show_singer_speakers(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        if matches!(self.singer.menu, Menu::Speakers) {
            self.singer.menu = Menu::Hidden;
            cx.notify();
        } else if editor
            .session()
            .singer_voice_info(track)
            .ok()
            .flatten()
            .is_some_and(|info| !info.speakers.is_empty())
        {
            self.singer.menu = Menu::Speakers;
            cx.notify();
        } else {
            self.run_singer_action(track, Action::Speakers, cx);
        }
    }

    fn confirm_voicevox(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        match editor.session().singer_voicevox_connection(track) {
            Ok(connection) => {
                self.singer.menu = Menu::VoicevoxConfirm(track, Box::new(connection));
                self.message = None;
                cx.notify();
            }
            Err(error) => self.report_singer_error(error, cx),
        }
    }

    fn auto_ready(&self) -> bool {
        self.document_transfer.is_none()
            && !self.agent.busy
            && !self.singer.busy()
            && matches!(self.singer.menu, Menu::Hidden)
            && self.editor.as_ref().is_ok_and(|editor| {
                !editor.session().is_recording() && !editor.session().is_playing()
            })
    }

    pub(super) fn schedule_auto_sing(&mut self, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let revision = editor.session().revision();
        self.singer
            .failures
            .retain(|id, failure| failure.still_applies(editor.session(), *id));
        if let Some(work) = &self.singer.work
            && work.automatic
            && work.revision != revision
        {
            work.cancelled.store(true, Ordering::Relaxed);
        }
        let Some(track) = self.singer.auto.next(
            revision,
            |id| {
                editor
                    .project()
                    .track(id)
                    .is_some_and(|t| t.kind.is_singer())
            },
            |id| {
                self.singer.failures.contains_key(&id)
                    || !editor
                        .project()
                        .track(id)
                        .is_some_and(super::singer_schedule::eligible)
            },
        ) else {
            self.singer.timer = None;
            return;
        };
        if !self.auto_ready() {
            self.singer.timer = None;
            return;
        }
        if self
            .singer
            .timer
            .as_ref()
            .is_some_and(|(id, rev, _)| (*id, *rev) == (track, revision))
        {
            return;
        }
        let executor = cx.background_executor().clone();
        let task = cx.spawn(async move |view, cx| {
            executor
                .timer(super::singer_schedule::AUTO_SING_DEBOUNCE)
                .await;
            let _ = view.update(cx, |v, cx| {
                v.singer.timer = None;
                cx.notify();
                if !v.auto_ready() {
                    return;
                }
                let Ok(editor) = &v.editor else { return };
                let session = editor.session();
                let failures = &v.singer.failures;
                if let Some(track) = v.singer.auto.claim_ready(
                    track,
                    revision,
                    session.revision(),
                    |id| failures.contains_key(&id),
                    |id| {
                        editor
                            .project()
                            .track(id)
                            .is_some_and(super::singer_schedule::eligible)
                            && matches!(
                                session.singer_take_state(id),
                                Ok(SingerTakeState::Absent | SingerTakeState::Behind)
                            )
                    },
                ) {
                    v.run_singer_action(track, Action::Auto, cx);
                }
            });
        });
        self.singer.timer = Some((track, revision, task));
    }

    fn run_singer_action(&mut self, track: TrackId, action: Action, cx: &mut Context<Self>) {
        if self.singer.work.is_some() {
            return;
        }
        let singing = matches!(action, Action::Auto | Action::Sing(_));
        if singing {
            self.singer.failures.remove(&track);
        }
        if let Err(error) = self.start_singer_work(track, action, cx) {
            self.singer_failure(track, singing, error.as_ref(), cx);
        }
    }

    fn start_singer_work(
        &mut self,
        track: TrackId,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let editor = self
            .editor
            .as_mut()
            .map_err(|_| crate::gpui_roll::open_project_first())?;
        if editor.track() != track && !matches!(action, Action::Auto) {
            return Ok(());
        }
        let session = editor.singer_session();
        let automatic = matches!(action, Action::Auto);
        let singing = automatic || matches!(action, Action::Sing(_));
        let path = match &action {
            Action::Auto => {
                let info = session
                    .singer_voice_info(track)?
                    .ok_or(Key::SingerNoVoice.get(ui_language()))?;
                // Leave manifest reads to the automatic-access worker. Explicit
                // connection lookup here would bypass its path checks.
                session.preflight_singer_plan(track)?;
                info.path
            }
            Action::Choose(path, _) => path.clone(),
            Action::ChooseProject(bank) => bank.entry().to_owned(),
            Action::Sing(confirmation) => {
                let info = session
                    .singer_voice_info(track)?
                    .ok_or(Key::SingerNoVoice.get(ui_language()))?;
                if info.backend == BackendKind::Voicevox {
                    let connection = session.singer_voicevox_connection(track)?;
                    if confirmation.as_deref() != Some(&connection) {
                        self.singer.menu = Menu::VoicevoxConfirm(track, Box::new(connection));
                        return Err(Key::VoicevoxConnectionChanged.get(ui_language()).into());
                    }
                }
                session.preflight_singer_plan(track)?;
                info.path
            }
            Action::Speakers | Action::CheckLeapSinger => {
                session
                    .singer_voice_info(track)?
                    .ok_or(Key::SingerNoVoice.get(ui_language()))?
                    .path
            }
        };
        let release = session.release_other_singer_models(&path);
        let job = match action {
            Action::Auto => session.begin_singer_voice_load_for_automatic_access(track)?,
            Action::Choose(..) | Action::ChooseProject(_) => {
                session.begin_local_singer_voice_load(&path)
            }
            Action::Speakers | Action::CheckLeapSinger | Action::Sing(_) => {
                session.begin_singer_track_voice_load(track)?
            }
        };
        let work = Arc::new(Work {
            track,
            automatic,
            singing,
            cancelled: AtomicBool::new(false),
            progress: AtomicU32::new(MODEL_LOADING),
            revision: session.revision(),
        });
        self.singer.menu = Menu::Hidden;
        self.singer.work = Some(Arc::clone(&work));
        self.message = None;
        let update = Arc::clone(&work);
        cx.spawn(async move |view, cx| {
            let loader = Arc::clone(&work);
            let testing = matches!(action, Action::CheckLeapSinger);
            let (loaded, check) = cx
                .background_executor()
                .spawn(async move {
                    drop(release);
                    let loaded = job.run(&loader.cancelled);
                    let check = if testing && let Ok(Some(load)) = &loaded {
                        loader.progress.store(CHECKING_SYNTHESIS, Ordering::Relaxed);
                        Some(load.check_leapsinger())
                    } else {
                        None
                    };
                    (loaded, check)
                })
                .await;
            let submission = view
                .update(cx, |view, cx| {
                    view.singer_model_loaded(track, action, loaded, check, &work, cx)
                })
                .ok()
                .flatten();
            if let Some((load, plan, landing, voice_name)) = submission {
                work.progress.store(0.0_f32.to_bits(), Ordering::Relaxed);
                let worker = Arc::clone(&work);
                let rendered = cx
                    .background_executor()
                    .spawn(async move {
                        landing.render(&plan, &load.model(), &worker.cancelled, |done, total| {
                            let fraction = done as f32 / total.max(1) as f32;
                            worker.progress.store(fraction.to_bits(), Ordering::Relaxed);
                        })
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    if !view.finish_singer_work(&work, cx) {
                        drop(rendered);
                        return;
                    }
                    let result = rendered.and_then(|result| {
                        result.map_or(Ok(None), |result| {
                            view.editor.as_mut().ok().map_or(Ok(None), |editor| {
                                editor.singer_session().continue_singer_landing(result)
                            })
                        })
                    });
                    match result {
                        Ok(Some(seconds)) => {
                            view.message = Some(
                                messages::take_sung(ui_language(), &voice_name, seconds).into(),
                            );
                        }
                        Ok(None) => {
                            view.message = Some(Key::SingCancelled.get(ui_language()).into())
                        }
                        Err(error) if error.is_cancellation() => {
                            view.message = Some(Key::SingCancelled.get(ui_language()).into());
                        }
                        Err(error) => {
                            if view
                                .editor
                                .as_ref()
                                .is_ok_and(|e| e.session().revision() == work.revision)
                            {
                                view.singer_failure(track, true, &error, cx);
                            }
                        }
                    }
                });
            }
        })
        .detach();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(160))
                    .await;
                let active = view
                    .update(cx, |view, cx| {
                        let active = view.singer_is_working(&update);
                        if active && view.panel == super::Panel::Sound {
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
        Ok(())
    }

    fn singer_model_loaded(
        &mut self,
        track: TrackId,
        action: Action,
        loaded: std::result::Result<Option<SingerVoiceLoadResult>, SessionError>,
        check: Option<
            std::result::Result<auris_session::LeapSingerCheck, auris_session::VoiceSetupError>,
        >,
        work: &Arc<Work>,
        cx: &mut Context<Self>,
    ) -> Option<(SingerVoiceLoadResult, SingPlan, SingerLandingJob, String)> {
        if !self.singer_is_working(work)
            || work.cancelled.load(Ordering::Relaxed)
            || !self
                .editor
                .as_ref()
                .is_ok_and(|editor| editor.session().revision() == work.revision)
        {
            cx.background_executor()
                .spawn(async move { drop(loaded) })
                .detach();
            self.finish_singer_work(work, cx);
            return None;
        }
        let outcome = (|| -> Result<_> {
            let Some(loaded) = loaded? else {
                return Ok(None);
            };
            let Ok(editor) = &mut self.editor else {
                return Ok(None);
            };
            let session = editor.singer_session();
            let Some(load) = session.continue_singer_voice_load(loaded) else {
                self.message = Some(Key::SingCancelled.get(ui_language()).into());
                return Ok(None);
            };
            match action {
                Action::Choose(_, speaker) => session.set_singer_voice_selection_from_load(
                    track,
                    &load,
                    speaker.as_deref(),
                )?,
                Action::ChooseProject(bank) => {
                    session.set_singer_voice_from_load(track, &load)?;
                    bank.publish();
                }
                Action::Speakers => self.singer.menu = Menu::Speakers,
                Action::CheckLeapSinger => {
                    let result = check.ok_or(Key::SingCancelled.get(ui_language()))??;
                    self.message = Some(
                        messages::leapsinger_voice_checked(
                            ui_language(),
                            result.speakers.len(),
                            result.sample_rate,
                        )
                        .into(),
                    );
                }
                Action::Auto | Action::Sing(_) => {
                    if work.automatic {
                        let model = load.model();
                        let model = model
                            .try_lock()
                            .map_err(|_| Key::SingerLoadingModel.get(ui_language()))?;
                        if model.backend_kind() == BackendKind::Voicevox
                            && !model.uses_voicevox_core()
                        {
                            return Err(Key::MobileAutoSingRemote.get(ui_language()).into());
                        }
                    }
                    if let Action::Sing(Some(connection)) = action
                        && session.singer_voicevox_connection(track)? != *connection
                    {
                        return Err(Key::VoicevoxConnectionChanged.get(ui_language()).into());
                    }
                    let plan = session.sing_plan_from_voice_load(track, None, &load)?;
                    let landing = session.begin_singer_landing(&plan)?;
                    let name = session
                        .singer_voice(track)?
                        .map_or_else(String::new, |v| v.name.clone());
                    return Ok(Some((load, plan, landing, name)));
                }
            }
            Ok(None)
        })();
        match outcome {
            Ok(Some(submission)) => Some(submission),
            Ok(None) => {
                self.finish_singer_work(work, cx);
                None
            }
            Err(error) => {
                if self.finish_singer_work(work, cx) {
                    self.singer_failure(track, work.singing, error.as_ref(), cx);
                }
                None
            }
        }
    }

    fn singer_is_working(&self, work: &Arc<Work>) -> bool {
        self.singer
            .work
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, work))
    }

    fn finish_singer_work(&mut self, work: &Arc<Work>, cx: &mut Context<Self>) -> bool {
        if !self.singer_is_working(work) {
            return false;
        }
        self.singer.work = None;
        self.singer.badges.get_mut().states.clear();
        let cancelled = work.cancelled.load(Ordering::Relaxed);
        if cancelled && self.message.as_deref() == Some(Key::SingerCancelling.get(ui_language())) {
            self.message = Some(Key::SingCancelled.get(ui_language()).into());
        }
        cx.notify();
        !cancelled
    }

    fn singer_failure(
        &mut self,
        track: TrackId,
        singing: bool,
        error: &(dyn std::error::Error + 'static),
        cx: &mut Context<Self>,
    ) {
        let message = super::failure_text(error);
        if singing && let Ok(editor) = &self.editor {
            let session = editor.session();
            if let Ok(fingerprint) = session.singer_input_fingerprint(track) {
                self.singer.failures.insert(
                    track,
                    super::singer_schedule::SingerFailure {
                        note: error
                            .downcast_ref::<SessionError>()
                            .and_then(super::singer_schedule::SingerFailure::lyric_note),
                        fingerprint,
                        revision: session.revision(),
                        folder: session.project_folder().map(Path::to_owned),
                        message: message.clone(),
                    },
                );
            }
        }
        self.report_singer_error(message, cx);
    }

    fn report_singer_error(&mut self, error: impl std::fmt::Display, cx: &mut Context<Self>) {
        self.message = Some(error.to_string().into());
        cx.notify();
    }

    #[cfg(target_os = "android")]
    fn remove_core_models(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if self.document_transfer.is_some()
            || self.singer.work.is_some()
            || !matches!(self.singer.menu,Menu::CoreModels(id,true) if id==track)
        {
            return;
        }
        let Ok(lib) = self.project_library() else {
            return;
        };
        let shelf = lib.voices_directory();
        self.singer.menu = Menu::Hidden;
        self.document_transfer = Some(Key::SingerCoreRemoving);
        cx.notify();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let result = executor
                .spawn(async move {
                    auris_session::voice_setup::remove_voicevox_core_models()
                        .map_err(|e| e.to_string())?;
                    auris_session::voice_setup::sync_core_library(&shelf, true)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.document_transfer = None;
                view.singer.catalogs.clear();
                if let Err(error) = result {
                    view.report_singer_error(error, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_voice_folder(&mut self, track: TrackId, into_project: bool, cx: &mut Context<Self>) {
        let result = self.start_voice_import(
            track,
            if into_project {
                ImportMode::Project
            } else {
                ImportMode::Library
            },
            cx,
        );
        if let Err(error) = result {
            self.report_singer_error(error, cx);
        }
    }

    fn start_voice_import(
        &mut self,
        track: TrackId,
        mode: ImportMode,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.pick_voice_folder(Some(track), mode, cx)
    }

    fn pick_voice_folder(
        &mut self,
        track: Option<TrackId>,
        mode: ImportMode,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.document_transfer.is_some() || self.singer.work.is_some() {
            return Err(auris_i18n::Key::MobileVoiceLibraryBusy
                .get(crate::gpui_roll::ui_language())
                .into());
        }
        let replace_core = mode == ImportMode::ReplaceCore;
        let shelf = self.project_library()?.voices_directory();
        // Settings write only to the shared shelf, even before opening a project.
        let document = if track.is_some() {
            Some(
                self.editor
                    .as_ref()
                    .map_err(|_| crate::gpui_roll::open_project_first())?
                    .document()
                    .to_owned(),
            )
        } else {
            None
        };
        let project_folder = self
            .editor
            .as_ref()
            .ok()
            .and_then(|editor| editor.session().project_folder())
            .map(Path::to_owned);
        let staging = tempfile::tempdir()?;
        let receiver = crate::gpui_project_picker::request_voice(staging.path())?;
        self.document_transfer = Some(Key::SingerImportingFolder);
        self.message = None;
        cx.notify();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completion = loop {
                match receiver.try_recv() {
                    Ok(Ok(true)) => {
                        break executor
                            .spawn(async move {
                                if mode == ImportMode::Diff {
                                    return diff::Form::open(track, staging, shelf)
                                        .map(|form| Some(ImportedVoice::Diff(Box::new(form))));
                                }
                                if mode == ImportMode::Leap {
                                    return leap::Form::open(track, staging, shelf)
                                        .map(|form| Some(ImportedVoice::Leap(Box::new(form))));
                                }
                                if mode == ImportMode::Project {
                                    let folder = picked_voice_folder(staging.path())?;
                                    let bank = stage_project_voice_bank(
                                        &folder,
                                        project_folder.as_deref().ok_or(Key::MobileNoProjectFolder.get(ui_language()))?,
                                        &AtomicBool::new(false),
                                    )
                                    .map_err(|error| error.to_string())?;
                                    Ok(bank.map(ImportedVoice::Project))
                                } else {
                                    #[cfg(target_os="android")]
                                    {
                                        let folder=picked_voice_folder(staging.path())?;
                                        if replace_core || folder.join("open_jtalk_dic").is_dir() {
                                            auris_session::voice_setup::install_voicevox_core_models(&folder,replace_core)?;
                                            auris_session::voice_setup::sync_core_library(&shelf,true)?;
                                            return Ok(Some(ImportedVoice::Core));
                                        }
                                    }
                                    install_voice_folder(staging.path(), &shelf)?;
                                    Ok(Some(ImportedVoice::Library))
                                }
                            })
                            .await;
                    }
                    Ok(Ok(false)) => break Ok(None),
                    Ok(Err(error)) => break Err(error),
                    Err(TryRecvError::Disconnected) => {
                        break Err(auris_i18n::Key::MobileFolderPickerClosed.get(crate::gpui_roll::ui_language()).into());
                    }
                    Err(TryRecvError::Empty) => executor.timer(Duration::from_millis(55)).await,
                }
            };
            let _ = view.update(cx, |view, cx| {
                view.document_transfer = None;
                if matches!(&completion, Ok(Some(_))) {
                    view.singer.portraits.invalidate();
                    view.singer.icons.invalidate();
                }
                match completion {
                    #[cfg(target_os="android")]
                    Ok(Some(ImportedVoice::Core)) => {
                        if let Some(track) = track && view.editor.as_ref().is_ok_and(|editor|Some(editor.document())==document.as_deref()) {
                            view.open_local_voicevox_setup(track,cx);
                        }
                    }
                    Ok(Some(ImportedVoice::Diff(form))) => {
                        if track.is_none() {
                            view.singer.settings_bank = Some(Box::new(Menu::Diff(form)));
                        } else if view.editor.as_ref().is_ok_and(|editor| Some(editor.document()) == document.as_deref() && Some(editor.track()) == track) {
                            view.singer.menu = Menu::Diff(form);
                        }
                    }
                    Ok(Some(ImportedVoice::Leap(form))) => {
                        if track.is_none() {
                            view.singer.settings_bank = Some(Box::new(Menu::Leap(form)));
                        } else if view.editor.as_ref().is_ok_and(|editor| Some(editor.document()) == document.as_deref() && Some(editor.track()) == track) {
                            view.singer.menu = Menu::Leap(form);
                        }
                    }
                    Ok(Some(ImportedVoice::Library)) => {
                        view.singer.menu = Menu::Voices(view.voice_choices())
                    }
                    Ok(Some(ImportedVoice::Project(bank))) => {
                        if let Some(track) = track && view.editor.as_ref().is_ok_and(|editor| Some(editor.document()) == document.as_deref()) {
                            view.run_singer_action(track, Action::ChooseProject(bank), cx);
                        }
                    }
                    Ok(None) => {}
                    Err(error) => view.report_singer_error(error, cx),
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    fn write_singer_reading(&mut self, notes: &[RollNote], cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let document = editor.document().to_owned();
        let revision = editor.session().revision();
        let notes = notes.to_vec();
        self.request_text_with_mode(
            crate::gpui_text_input::DialogTitle::new(|lang| {
                super::roll_singing::lyric_phrase_title(Key::MobileWrittenLyrics, lang, notes.len())
            }),
            "",
            true,
            move |view, text, cx| {
                if !text.trim().is_empty() {
                    view.lyric_prompt(
                        LyricPrompt {
                            notes,
                            document,
                            revision,
                            field: LyricField::Reading(text.to_owned()),
                        },
                        "",
                        None,
                        cx,
                    );
                }
            },
            cx,
        );
    }

    pub(super) fn edit_note_lyric(&mut self, note: RollNote, cx: &mut Context<Self>) {
        self.edit_singer_lyrics(vec![note], LyricField::Note, cx);
    }

    fn edit_singer_lyrics(
        &mut self,
        notes: Vec<RollNote>,
        field: LyricField,
        cx: &mut Context<Self>,
    ) {
        let (Ok(editor), Some(first)) = (&self.editor, notes.first()) else {
            return;
        };
        let Some(note) = editor
            .project()
            .midi_clip(first.clip)
            .and_then(|(_, clip)| clip.notes.get(first.index))
        else {
            return;
        };
        let initial = match field {
            LyricField::Note => note.lyric.clone(),
            LyricField::Phonemes => note.phonemes.join(" "),
            _ => String::new(),
        };
        let prompt = LyricPrompt {
            notes,
            document: editor.document().to_owned(),
            revision: editor.session().revision(),
            field,
        };
        self.lyric_prompt(prompt, &initial, None, cx);
    }

    fn lyric_prompt(
        &mut self,
        prompt: LyricPrompt,
        initial: &str,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (key, multiline) = match prompt.field {
            LyricField::Note => (Key::PromptLyric, false),
            LyricField::Line => (Key::PromptLyrics, true),
            LyricField::Phonemes => (Key::PromptPhonemes, false),
            LyricField::Reading(_) => (Key::MobileKanaReading, true),
        };
        let title = crate::gpui_text_input::DialogTitle::new(|lang| {
            let mut title = if multiline {
                super::roll_singing::lyric_phrase_title(key, lang, prompt.notes.len())
            } else {
                key.get(lang).to_owned()
            };
            if let Some(reason) = &error {
                title.push('\n');
                title.push_str(reason);
            }
            if let LyricField::Reading(written) = &prompt.field {
                title.push('\n');
                title.push_str(written.trim());
            }
            title
        });
        let request = if matches!(prompt.field, LyricField::Note) {
            let first = prompt.notes[0];
            let has_next = self.editor.as_ref().is_ok_and(|editor| {
                editor
                    .session()
                    .next_sung_note(first.clip, first.index)
                    .is_some()
            });
            crate::gpui_text_input::request_advancing_field(title, initial, has_next)
        } else {
            crate::gpui_text_input::request_text(title, initial, multiline)
        };
        self.await_text(
            request,
            move |view, text, cx| {
                let _advance = matches!(prompt.field, LyricField::Note)
                    .then(|| crate::gpui_text_input::FieldAdvance);
                let Ok(editor) = &mut view.editor else { return };
                if !editor.singer_prompt_matches(&prompt.document, prompt.revision, &prompt.notes) {
                    view.message = Some(Key::MobileLyricsChanged.get(ui_language()).into());
                    cx.notify();
                    return;
                }
                let first = prompt.notes[0];
                let indices: Vec<_> = prompt.notes.iter().map(|n| n.index).collect();
                let result: Result<Option<usize>> = (|| {
                    match &prompt.field {
                        LyricField::Note => {
                            editor
                                .singer_session()
                                .set_note_lyric(first.clip, first.index, text)?
                        }
                        LyricField::Phonemes => editor.singer_session().set_note_phonemes(
                            first.clip,
                            first.index,
                            text.split_whitespace().map(str::to_owned).collect(),
                        )?,
                        LyricField::Line => {
                            return Ok(Some(
                                editor
                                    .singer_session()
                                    .write_lyrics(first.clip, &indices, text)?,
                            ));
                        }
                        LyricField::Reading(written) => {
                            return editor
                                .write_singer_reading(first.clip, &indices, written, text)
                                .map(Some);
                        }
                    }
                    Ok(None)
                })();
                match result {
                    Err(error) => {
                        let reason = super::failure_text(error.as_ref());
                        view.message = Some(reason.clone().into());
                        if editor.singer_prompt_matches(
                            &prompt.document,
                            prompt.revision,
                            &prompt.notes,
                        ) {
                            view.lyric_prompt(prompt, text, Some(reason), cx);
                        }
                    }
                    Ok(filled) => {
                        view.message = filled
                            .map(|count| messages::lyrics_written(ui_language(), count).into());
                        if matches!(prompt.field, LyricField::Note)
                            && let Some(index) =
                                editor.session().next_sung_note(first.clip, first.index)
                        {
                            let Some(note) = editor.roll_notes().nth(index) else {
                                cx.notify();
                                return;
                            };
                            view.grid.reveal_notes(
                                editor,
                                &std::collections::BTreeSet::from([index]),
                                index,
                            );
                            view.edit_note_lyric(note, cx);
                        }
                    }
                }
                cx.notify();
            },
            cx,
        );
    }
}

pub(super) fn lyric_button(
    editor: Option<&Editor>,
    notes: &[RollNote],
    cx: &Context<PianoRoll>,
) -> Option<AnyElement> {
    let editor = editor.filter(|editor| editor.is_singer())?;
    if notes.is_empty() {
        return None;
    }
    let single = notes.len() == 1;
    let phoneme_note = notes.first().copied();
    let manual_phonemes =
        single && super::roll_singing::clip_accepts_phonemes(editor.session(), notes[0].clip);
    let pinned = phoneme_note.filter(|note| {
        manual_phonemes
            && super::roll_singing::has_timing_pin(editor.session(), note.clip, note.index)
    });
    let reading_notes = notes.to_vec();
    let notes = notes.to_vec();
    Some(
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(phoneme_note.filter(|_| single).map(|note| {
                button("singer-lyric", Key::MenuEditLyric.get(ui_language()))
                    .on_click(cx.listener(move |view, _, _, cx| view.edit_note_lyric(note, cx)))
            }))
            .child(
                button("singer-lyrics", Key::MenuWriteLyrics.get(ui_language())).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.edit_singer_lyrics(notes.clone(), LyricField::Line, cx)
                    }),
                ),
            )
            .child(
                button(
                    "singer-explicit-reading",
                    Key::MobileLyricsWithReading.get(ui_language()),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.write_singer_reading(&reading_notes, cx);
                })),
            )
            .children((single && !manual_phonemes).then(|| {
                div()
                    .text_sm()
                    .text_color(gpui::rgb(palette().muted))
                    .child(Key::VoicevoxPhonemesMenu.get(ui_language()))
            }))
            .children(pinned.map(|note| {
                let document = editor.document().to_owned();
                let revision = editor.session().revision();
                button(
                    "singer-reset-timing",
                    Key::MenuResetPhonemeTiming.get(ui_language()),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(
                        |editor| {
                            editor.reset_singer_timing(&document, revision, note, ui_language())
                        },
                        cx,
                    );
                }))
            }))
            .children(phoneme_note.filter(|_| manual_phonemes).map(|note| {
                button("singer-phonemes", Key::MenuEditPhonemes.get(ui_language())).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.edit_singer_lyrics(vec![note], LyricField::Phonemes, cx)
                    }),
                )
            }))
            .into_any_element(),
    )
}

fn install_voice_folder(staging: &Path, shelf: &Path) -> std::result::Result<(), String> {
    if installed_voices_in(&[staging.to_owned()]).is_empty() {
        return Err(auris_i18n::Key::MobileChooseVoiceFolder
            .get(crate::gpui_roll::ui_language())
            .into());
    }
    let folder = picked_voice_folder(staging)?;
    fs::create_dir_all(shelf).map_err(|error| error.to_string())?;
    let name = folder
        .file_name()
        .ok_or(auris_i18n::Key::MobileInvalidVoiceFolder.get(crate::gpui_roll::ui_language()))?;
    let mut destination = shelf.join(name);
    let mut suffix = 2;
    while destination
        .try_exists()
        .map_err(|error| error.to_string())?
    {
        destination = shelf.join(format!("{} ({suffix})", name.to_string_lossy()));
        suffix += 1;
    }
    fs::rename(folder, destination).map_err(|error| error.to_string())
}

fn picked_voice_folder(staging: &Path) -> std::result::Result<PathBuf, String> {
    let folder = fs::read_dir(staging)
        .map_err(|error| error.to_string())?
        .next()
        .ok_or(auris_i18n::Key::MobileEmptyVoiceFolder.get(crate::gpui_roll::ui_language()))?
        .map_err(|error| error.to_string())?;
    Ok(folder.path())
}

impl PianoRoll {
    pub(super) fn refresh_connections(&mut self) {
        #[cfg(target_os = "android")]
        self.refresh_models();
        use auris_session::library::{VoiceSourceKind, voice_source_kind};
        let entries = self
            .project_library()
            .map(|library| installed_voices_in(&[library.voices_directory()]))
            .unwrap_or_default();
        self.singer.banks = voice_banks::Banks::from_entries(&entries);
        self.singer.connections = entries
            .into_iter()
            .filter(|(_, path)| voice_source_kind(path) == Some(VoiceSourceKind::Voicevox))
            .filter(|(_, path)| {
                #[cfg(target_os = "android")]
                {
                    path.file_name()
                        .is_none_or(|n| n != auris_session::voice_setup::CORE_CONNECTION)
                }
                #[cfg(not(target_os = "android"))]
                {
                    let _ = path;
                    true
                }
            })
            .filter_map(|(_, path)| auris_session::voice_setup::read_voicevox_setup(&path).ok())
            .collect();
    }

    fn finish_bank_setup(&mut self, saved: bool) {
        self.message = None;
        if self.singer.settings_bank.take().is_some() {
            if saved {
                self.refresh_connections();
                self.message = Some(Key::MobileBankSaved.get(ui_language()).into());
            }
        } else {
            self.singer.menu = Menu::Voices(self.voice_choices());
        }
    }

    pub(super) fn singing_back(&mut self) -> bool {
        #[cfg(target_os = "android")]
        if self.singer.library.deleting.take().is_some() {
            return true;
        }
        if self.document_transfer.is_some() {
            return true;
        }
        self.message = None;
        if self.singer.settings_bank.take().is_some() {
            return true;
        }
        if let Some(form) = self.singer.settings_form.as_mut() {
            if form.dismiss(form.surface()).is_some() {
                self.singer.settings_form = None;
            }
            return true;
        }
        false
    }
    pub(super) fn singing_settings(&self, cx: &Context<Self>) -> Div {
        let lang = ui_language();
        let content = div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .max_w(px(640.))
            .gap(px(12.))
            .children(self.message.clone().map(super::panel_message));
        if let Some(key) = self.document_transfer {
            return content.child(key.get(lang));
        }
        match self.singer.settings_bank.as_deref() {
            Some(Menu::Diff(form)) => return content.child(form.render(cx)),
            Some(Menu::Leap(form)) => return content.child(form.render(cx)),
            _ => {}
        }
        if let Some(form) = &self.singer.settings_form {
            return content.child(form.render(cx));
        }
        if self.singer.work.is_some() {
            return content.child(Key::MobileVoiceBusy.get(lang));
        }
        let content = content.children(self.finder_rescan_button(cx));
        let content =
            content
                .child(format!(
                    "VOICEVOX · {}",
                    Key::VoicevoxConnectionHeading.get(lang)
                ))
                .child(Key::VoicevoxConnectionNote.get(lang))
                .when(self.singer.connections.is_empty(), |p| {
                    p.child(Key::VoicevoxConnectionsNone.get(lang))
                })
                .children(
                    self.singer
                        .connections
                        .iter()
                        .cloned()
                        .enumerate()
                        .map(|(i, draft)| {
                            button(("settings-connection", i), draft.name.clone())
                                .min_h(px(44.))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.edit_connection(draft.clone(), cx)
                                }))
                        }),
                )
                .child(
                    button("settings-engine", Key::VoiceSetupVoicevox.get(lang))
                        .min_h(px(44.))
                        .on_click(cx.listener(|v, _, _, cx| v.settings_setup(false, cx))),
                );
        #[cfg(target_os = "android")]
        let content = self.model_controls(content, cx);
        content
            .child(Key::SingingLocalBackends.get(lang))
            .child(Key::SingingLocalBackendsNote.get(lang))
            .child(self.singer.banks.summary(lang))
            .children(
                [
                    (
                        "settings-diff",
                        Key::BrowserSetupDiffSinger,
                        ImportMode::Diff,
                    ),
                    (
                        "settings-leap",
                        Key::BrowserSetupLeapSinger,
                        ImportMode::Leap,
                    ),
                ]
                .map(|(id, key, mode)| {
                    button(id, key.get(lang))
                        .h_auto()
                        .min_h(px(44.))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Err(error) = view.pick_voice_folder(None, mode, cx) {
                                view.report_singer_error(error, cx);
                            }
                        }))
                }),
            )
    }
}

impl SingerPanel {
    fn bank_menu_mut(&mut self) -> &mut Menu {
        self.settings_bank.as_deref_mut().unwrap_or(&mut self.menu)
    }
}
