//! VOICEVOX shelf registration, named styles, and confirmation of remote synthesis.

use crate::gpui_roll::ui_language;
use std::sync::Arc;

use auris_i18n::{Key, messages};
use auris_session::{
    VoicevoxCatalog, VoicevoxConnection, VoicevoxSetup, VoicevoxSpeakerChoice, VoicevoxStyle,
    fetch_voicevox_catalog, prelude::TrackId, write_voicevox_connection_in,
};

use crate::gpui::{Context, Div, div, prelude::*, px};

use super::super::voice_policy::Policy;
use super::{Action, Menu, PianoRoll, button};

fn read_policy(view: &mut PianoRoll, style: VoicevoxStyle, cx: &mut Context<PianoRoll>) {
    let url = match &view.singer.menu {
        Menu::Voicevox(form) => form.draft.url.clone(),
        Menu::VoicevoxStyles(styles) => styles.connection.url.clone(),
        _ => return,
    };
    Policy::request(
        url,
        style,
        |v| match &mut v.singer.menu {
            Menu::Voicevox(form) => Some(&mut form.policy),
            Menu::VoicevoxStyles(styles) => Some(&mut styles.policy),
            _ => None,
        },
        view,
        cx,
    );
}

#[derive(Clone, Copy)]
enum Field {
    Name,
    Url,
    SampleRate,
    FrameRate,
}

impl Field {
    fn label(self) -> Key {
        match self {
            Self::Name => Key::VoiceSetupName,
            Self::Url => Key::VoiceSetupUrl,
            Self::SampleRate => Key::VoiceSetupSampleRate,
            Self::FrameRate => Key::VoiceSetupFrameRate,
        }
    }

    fn value(self, setup: &VoicevoxSetup) -> String {
        match self {
            Self::Name => setup.name.clone(),
            Self::Url => setup.url.clone(),
            Self::SampleRate => setup.sample_rate.to_string(),
            Self::FrameRate => setup.frame_rate.to_string(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum StyleSlot {
    Melody,
    Singing,
}

impl StyleSlot {
    fn label(self) -> Key {
        match self {
            Self::Melody => Key::VoicevoxMelodyStyle,
            Self::Singing => Key::VoicevoxSingingStyle,
        }
    }

    fn list(self, catalog: &VoicevoxCatalog) -> &[VoicevoxStyle] {
        match self {
            Self::Melody => &catalog.query,
            Self::Singing => &catalog.decode,
        }
    }
}

pub(super) struct Setup {
    pub(super) track: TrackId,
    identity: Arc<()>,
    draft: VoicevoxSetup,
    policy: Policy,
    catalog: Option<VoicevoxCatalog>,
    menu: Option<StyleSlot>,
    advanced: bool,
    selection_set: bool,
    pending: Option<Key>,
}

impl Setup {
    pub(super) fn render(&self, cx: &Context<PianoRoll>) -> Div {
        let track = self.track;
        let field = |id: &'static str, field: Field| {
            button(
                id,
                format!(
                    "{} · {}",
                    field.label().get(ui_language()),
                    field.value(&self.draft)
                ),
            )
            .on_click(cx.listener(move |view, _, _, cx| view.edit_voicevox_field(track, field, cx)))
        };
        let pane = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(Key::VoiceSetupVoicevox.get(ui_language()))
            .child(close(cx));
        if let Some(label) = self.pending {
            return pane.child(label.get(ui_language()));
        }
        let pane = pane
            .child(Key::VoicevoxRemoteSetupHelp.get(ui_language()))
            .child(field("voicevox-name", Field::Name))
            .child(field("voicevox-url", Field::Url))
            .child(
                button("voicevox-check", Key::VoiceSetupCheck.get(ui_language()))
                    .on_click(cx.listener(move |view, _, _, cx| view.check_voicevox(track, cx))),
            );
        let Some(catalog) = &self.catalog else {
            return pane.child(Key::VoiceSetupChooseSingers.get(ui_language()));
        };
        let style =
            |id: &'static str, slot: StyleSlot, selected: u32| {
                let label = slot
                    .list(catalog)
                    .iter()
                    .find(|style| style.id == selected)
                    .map_or_else(|| selected.to_string(), VoicevoxStyle::label);
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .child(
                        button(id, format!("{} · {label}", slot.label().get(ui_language())))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if let Some(form) = view.voicevox_setup(track) {
                                    form.menu = if form.menu == Some(slot) {
                                        None
                                    } else {
                                        Some(slot)
                                    };
                                    cx.notify();
                                }
                            })),
                    )
                    .children(
                        slot.list(catalog)
                            .iter()
                            .find(|s| s.id == selected)
                            .map(|style| {
                                let style = style.clone();
                                button((id, 0usize), Key::VoicePolicyOpen.get(ui_language()))
                                    .min_h(px(44.))
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        read_policy(v, style.clone(), cx)
                                    }))
                            }),
                    )
            };
        pane.child(messages::voicevox_engine_connected(
            ui_language(),
            &catalog.version,
        ))
        .child(style(
            "voicevox-melody",
            StyleSlot::Melody,
            self.draft.query_style_id,
        ))
        .child(style(
            "voicevox-singing",
            StyleSlot::Singing,
            self.draft.decode_style_id,
        ))
        .children(self.policy.render(&self.draft.url, ui_language()))
        .children(self.menu.map(|slot| {
            div()
                .id("voicevox-setup-style-list")
                .max_h(px(216.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(slot.list(catalog).iter().enumerate().map(|(index, style)| {
                    let style = style.clone();
                    button(("voicevox-setup-style", index), style.label())
                        .flex_shrink_0()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(form) = view.voicevox_setup(track) {
                                form.set_style(slot, &style);
                                form.menu = None;
                                cx.notify();
                            }
                        }))
                }))
        }))
        .child(
            button(
                "voicevox-advanced",
                Key::VoiceSetupAdvanced.get(ui_language()),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                if let Some(form) = view.voicevox_setup(track) {
                    form.advanced = !form.advanced;
                    cx.notify();
                }
            })),
        )
        .children(
            self.advanced
                .then(|| field("voicevox-sample-rate", Field::SampleRate)),
        )
        .children(
            self.advanced
                .then(|| field("voicevox-frame-rate", Field::FrameRate)),
        )
        .child(
            button("voicevox-save", Key::VoiceSetupSave.get(ui_language()))
                .on_click(cx.listener(move |view, _, _, cx| view.save_voicevox(track, cx))),
        )
    }

    fn set_style(&mut self, slot: StyleSlot, selected: &VoicevoxStyle) {
        self.policy = Default::default();
        match slot {
            StyleSlot::Melody => self.draft.query_style_id = selected.id,
            StyleSlot::Singing => {
                let previous = self.catalog.as_ref().and_then(|catalog| {
                    catalog
                        .decode
                        .iter()
                        .find(|style| style.id == self.draft.decode_style_id)
                });
                if self.draft.name == VoicevoxSetup::default().name
                    || previous.is_some_and(|style| style.singer == self.draft.name)
                {
                    self.draft.name = selected.singer.clone();
                }
                self.draft.decode_style_id = selected.id;
                self.draft.style_name = selected.label();
            }
        }
    }
}

pub(super) struct Styles {
    pub(super) track: TrackId,
    connection: Arc<VoicevoxConnection>,
    identity: Arc<()>,
    policy: Policy,
    choices: Option<Vec<(VoicevoxSpeakerChoice, VoicevoxStyle)>>,
}

impl Styles {
    pub(super) fn render(&self, cx: &Context<PianoRoll>) -> Div {
        let track = self.track;
        let pane = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(Key::VoiceSetupSingers.get(ui_language()))
            .child(self.connection.url.clone())
            .child(close(cx));
        let Some(choices) = &self.choices else {
            return pane.child(Key::VoiceSetupChecking.get(ui_language()));
        };
        let connection = Arc::clone(&self.connection);
        pane.children(self.policy.render(&connection.url, ui_language()))
            .child(
                div()
                    .id("voicevox-track-styles")
                    .max_h(px(300.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(choices.iter().enumerate().map(|(index, (choice, style))| {
                        let snapshot = Arc::clone(&connection);
                        let selected = choice.clone();
                        let style = style.clone();
                        div()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .child(
                                button(("voicevox-track-style", index), choice.name.clone())
                                    .flex_shrink_0()
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.singer.menu = Menu::Hidden;
                                        view.edit(
                                            |editor| {
                                                if editor.track() == track {
                                                    editor.singer_session().set_voicevox_speaker(
                                                        track, &snapshot, &selected,
                                                    )?;
                                                }
                                                Ok(())
                                            },
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                button(
                                    ("voicevox-style-policy", index),
                                    Key::VoicePolicyOpen.get(ui_language()),
                                )
                                .min_h(px(44.))
                                .on_click(
                                    cx.listener(move |v, _, _, cx| {
                                        read_policy(v, style.clone(), cx)
                                    }),
                                ),
                            )
                    })),
            )
    }
}

fn close(cx: &Context<PianoRoll>) -> impl IntoElement {
    button("voicevox-close", Key::Close.get(ui_language())).on_click(cx.listener(
        |view, _, _, cx| {
            view.singer.menu = Menu::Hidden;
            view.message = None;
            cx.notify();
        },
    ))
}

pub(super) fn confirm(
    track: TrackId,
    connection: &VoicevoxConnection,
    cx: &Context<PianoRoll>,
) -> Div {
    let snapshot = connection.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(Key::VoicevoxSendScore.get(ui_language()))
        .child(connection.url.clone())
        .child(connection.speaker.clone())
        .child(
            button(
                "voicevox-confirm",
                Key::VoicevoxConfirmSynthesis.get(ui_language()),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                view.run_singer_action(track, Action::Sing(Some(Box::new(snapshot.clone()))), cx);
            })),
        )
        .child(close(cx))
}

impl PianoRoll {
    pub(super) fn open_voicevox_setup(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if self.singer.work.is_some() {
            return;
        }
        let previous = self
            .editor
            .as_ref()
            .ok()
            .and_then(|editor| editor.session().singer_voicevox_connection(track).ok());
        let selection_set = previous.is_some();
        let draft = previous
            .map(|connection| VoicevoxSetup {
                name: connection.name,
                url: connection.url,
                sample_rate: connection.sample_rate,
                frame_rate: connection.frame_rate,
                style_name: connection.speaker,
                query_style_id: connection.query_style_id,
                decode_style_id: connection.decode_style_id,
            })
            .unwrap_or_default();
        self.singer.menu = Menu::Voicevox(Box::new(Setup {
            track,
            identity: Arc::new(()),
            draft,
            policy: Default::default(),
            catalog: None,
            menu: None,
            advanced: false,
            selection_set,
            pending: None,
        }));
        self.message = None;
        cx.notify();
    }

    fn voicevox_setup(&mut self, track: TrackId) -> Option<&mut Setup> {
        match &mut self.singer.menu {
            Menu::Voicevox(form) if form.track == track => Some(form),
            _ => None,
        }
    }

    fn edit_voicevox_field(&mut self, track: TrackId, field: Field, cx: &mut Context<Self>) {
        let Some(form) = self.voicevox_setup(track) else {
            return;
        };
        let initial = field.value(&form.draft);
        let identity = Arc::clone(&form.identity);
        self.request_text(
            field.label().get(ui_language()),
            &initial,
            move |view, input, cx| {
                let Some(form) = view
                    .voicevox_setup(track)
                    .filter(|form| Arc::ptr_eq(&form.identity, &identity))
                else {
                    return;
                };
                let value = input.trim();
                let clock_error = match field {
                    Field::Name => {
                        form.draft.name = value.into();
                        false
                    }
                    Field::Url => {
                        if form.draft.url != value {
                            form.policy = Default::default();
                            form.draft.url = value.into();
                            form.catalog = None;
                            form.menu = None;
                        }
                        false
                    }
                    Field::SampleRate => value
                        .parse()
                        .map(|rate| form.draft.sample_rate = rate)
                        .is_err(),
                    Field::FrameRate => value
                        .parse()
                        .map(|rate| form.draft.frame_rate = rate)
                        .is_err(),
                };
                view.message =
                    clock_error.then(|| Key::VoicevoxInvalidClock.get(ui_language()).into());
                cx.notify();
            },
            cx,
        );
    }

    fn check_voicevox(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Some(form) = self.voicevox_setup(track) else {
            return;
        };
        if form.pending.is_some() {
            return;
        }
        let url = form.draft.url.clone();
        let identity = Arc::clone(&form.identity);
        form.pending = Some(Key::VoiceSetupChecking);
        form.menu = None;
        self.message = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { fetch_voicevox_catalog(&url) })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Some(form) = view
                    .voicevox_setup(track)
                    .filter(|form| Arc::ptr_eq(&form.identity, &identity))
                else {
                    return;
                };
                form.pending = None;
                match result {
                    Ok(catalog) => {
                        if !form.selection_set
                            && let Some((melody, singing)) = catalog.initial_style_pair()
                        {
                            form.set_style(StyleSlot::Melody, melody);
                            form.set_style(StyleSlot::Singing, singing);
                        }
                        form.selection_set = true;
                        let selection_error = catalog.validate_styles(&form.draft).err();
                        form.policy = Default::default();
                        form.catalog = Some(catalog);
                        view.message = selection_error.map(|error| error.to_string().into());
                    }
                    Err(error) => {
                        form.catalog = None;
                        view.message = Some(
                            messages::voicevox_connection_failed(ui_language(), error.to_string())
                                .into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_voicevox(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Some(form) = self.voicevox_setup(track) else {
            return;
        };
        let Some(catalog) = &form.catalog else { return };
        if let Err(error) = catalog.validate_styles(&form.draft) {
            self.report_singer_error(error, cx);
            return;
        }
        let draft = form.draft.clone();
        let identity = Arc::clone(&form.identity);
        form.pending = Some(Key::VoiceSetupRegisteringVoice);
        let shelf = match self.project_library() {
            Ok(projects) => projects.voices_directory(),
            Err(_) => {
                self.singer.menu = Menu::Hidden;
                self.report_singer_error("Open a project first", cx);
                return;
            }
        };
        self.message = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move { write_voicevox_connection_in(&draft, &shelf) })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Some(form) = view
                    .voicevox_setup(track)
                    .filter(|form| Arc::ptr_eq(&form.identity, &identity))
                else {
                    return;
                };
                form.pending = None;
                match saved {
                    Ok(path)
                        if view
                            .editor
                            .as_ref()
                            .is_ok_and(|editor| editor.track() == track) =>
                    {
                        view.run_singer_action(track, Action::Choose(path), cx)
                    }
                    Ok(_) => {
                        view.singer.menu = Menu::Hidden;
                        cx.notify();
                    }
                    Err(error) => view.report_singer_error(error, cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn load_voicevox_styles(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let connection = match editor.session().singer_voicevox_connection(track) {
            Ok(connection) => connection,
            Err(error) => {
                self.report_singer_error(error, cx);
                return;
            }
        };
        let identity = Arc::new(());
        let url = connection.url.clone();
        self.singer.menu = Menu::VoicevoxStyles(Box::new(Styles {
            track,
            connection: Arc::new(connection),
            identity: Arc::clone(&identity),
            policy: Default::default(),
            choices: None,
        }));
        self.message = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { fetch_voicevox_catalog(&url) })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Menu::VoicevoxStyles(styles) = &mut view.singer.menu else {
                    return;
                };
                if !Arc::ptr_eq(&styles.identity, &identity) {
                    return;
                }
                match result {
                    Ok(catalog) => {
                        styles.choices = Some(
                            catalog
                                .speaker_choices(&styles.connection)
                                .into_iter()
                                .filter_map(|choice| {
                                    let style = catalog
                                        .decode
                                        .iter()
                                        .find(|s| s.id == choice.decode_style_id)?;
                                    Some((choice, style.clone()))
                                })
                                .collect(),
                        );
                        cx.notify();
                    }
                    Err(error) => {
                        view.singer.menu = Menu::Speakers;
                        view.report_singer_error(error, cx);
                    }
                }
            });
        })
        .detach();
    }
}
