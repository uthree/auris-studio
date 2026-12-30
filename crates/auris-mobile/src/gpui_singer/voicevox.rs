//! VOICEVOX shelf registration, named styles, and confirmation of remote synthesis.

use crate::gpui_roll::access::{Frame, control};
use crate::gpui_roll::palette;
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
    if let Some(form) = &view.singer.settings_form {
        return Policy::request(
            form.draft.url.clone(),
            style,
            |v| Some(&mut v.singer.settings_form.as_mut()?.policy),
            view,
            cx,
        );
    }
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

use super::super::voicevox_form::{self, Field};

struct Draft {
    name: String,
    url: String,
    style: String,
    query: String,
    decode: String,
    sample_rate: String,
    frame_rate: String,
}

impl From<VoicevoxSetup> for Draft {
    fn from(setup: VoicevoxSetup) -> Self {
        Self {
            name: setup.name,
            url: setup.url,
            style: setup.style_name,
            query: setup.query_style_id.to_string(),
            decode: setup.decode_style_id.to_string(),
            sample_rate: setup.sample_rate.to_string(),
            frame_rate: setup.frame_rate.to_string(),
        }
    }
}

impl Draft {
    fn value(&self, field: Field) -> &str {
        match field {
            Field::Name => &self.name,
            Field::Url => &self.url,
            Field::Style => &self.style,
            Field::Query => &self.query,
            Field::Decode => &self.decode,
            Field::SampleRate => &self.sample_rate,
            Field::FrameRate => &self.frame_rate,
        }
    }
    fn parse(&self) -> Result<VoicevoxSetup, String> {
        voicevox_form::parse(ui_language(), |field| self.value(field))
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
            Self::Melody => Key::VoiceSetupQueryVoice,
            Self::Singing => Key::VoiceSetupDecodeVoice,
        }
    }

    fn list(self, catalog: &VoicevoxCatalog) -> &[VoicevoxStyle] {
        match self {
            Self::Melody => &catalog.query,
            Self::Singing => &catalog.decode,
        }
    }
}

use super::Surface;

pub(super) struct Setup {
    parent: Menu,
    pub(super) track: Option<TrackId>,
    identity: Arc<()>,
    draft: Draft,
    policy: Policy,
    catalog: Option<VoicevoxCatalog>,
    menu: Option<StyleSlot>,
    advanced: bool,
    selection_set: bool,
    pending: Option<Key>,
}

impl Setup {
    pub(super) fn surface(&self) -> Surface {
        if self.pending == Some(Key::VoiceSetupRegisteringVoice) {
            return Surface::Saving;
        }
        if self.pending.is_none() {
            if let Some(style) = self.policy.visible_style(&self.draft.url) {
                return Surface::Policy(style.id);
            }
            if let Some(slot) = self.menu {
                return match slot {
                    StyleSlot::Melody => Surface::Melody,
                    StyleSlot::Singing => Surface::Singing,
                };
            }
            if self.advanced {
                return Surface::Advanced;
            }
        }
        Surface::Setup
    }

    pub(super) fn dismiss(&mut self, surface: Surface) -> Option<Menu> {
        match surface {
            Surface::Policy(_) => self.policy = Default::default(),
            Surface::Melody | Surface::Singing => self.menu = None,
            Surface::Advanced => self.advanced = false,
            Surface::Setup => return Some(std::mem::take(&mut self.parent)),
            _ => {}
        }
        None
    }

    pub(super) fn render(&self, access: Option<&Frame>, cx: &Context<PianoRoll>) -> Div {
        let track = self.track;
        let field = |id: &'static str, field: Field| {
            control(
                access,
                button(
                    id,
                    format!(
                        "{} · {}",
                        field.label().get(ui_language()),
                        self.draft.value(field)
                    ),
                ),
                field.label() as usize,
                field.label().get(ui_language()).to_owned(),
                false,
                cx,
                move |view, cx| view.edit_voicevox_field(track, field, cx),
            )
        };
        let pane = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(if self.draft.url == "voicevox://local" {
                "VOICEVOX CORE"
            } else {
                Key::VoiceSetupVoicevox.get(ui_language())
            })
            .when(track.is_some(), |pane| pane.child(close(cx)));
        if let Some(label) = self.pending {
            return match access {
                Some(frame) => pane.child(frame.status(label)),
                None => pane.child(label.get(ui_language())),
            };
        }
        let pane = pane
            .when(self.draft.url != "voicevox://local", |pane| {
                pane.child(Key::VoicevoxRemoteSetupHelp.get(ui_language()))
            })
            .child(field("voicevox-name", Field::Name))
            .child(field("voicevox-url", Field::Url))
            .child(control(
                access,
                button("voicevox-check", Key::VoiceSetupCheck.get(ui_language())),
                Key::VoiceSetupCheck as usize,
                Key::VoiceSetupCheck.get(ui_language()).to_owned(),
                false,
                cx,
                move |view, cx| view.check_voicevox(track, cx),
            ));
        let mut advanced_teacher = None;
        let pane = if let Some(catalog) = &self.catalog {
            let style = |id: &'static str, slot: StyleSlot, selected: &str| {
                let current = voicevox_form::selected_style(slot.list(catalog), selected);
                let label = current.map_or_else(|| selected.to_string(), VoicevoxStyle::label);
                let role = slot.label().get(ui_language());
                let title = format!("{role} · {label}");
                // Engine IDs can span u32. Keep Android peer IDs positive and
                // separate the teacher and decoder even for shared styles.
                let base = (2 + slot as usize) << 28;
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .child(control(
                        access,
                        button(id, title.clone()),
                        slot.label() as usize,
                        title,
                        self.menu == Some(slot),
                        cx,
                        move |view, cx| {
                            if let Some(form) = view.voicevox_setup(track) {
                                form.menu = if form.menu == Some(slot) {
                                    None
                                } else {
                                    Some(slot)
                                };
                                cx.notify();
                            }
                        },
                    ))
                    .children((self.menu == Some(slot)).then(|| {
                        voicevox_form::style_list(
                            "voicevox-setup-style-list",
                            slot.list(catalog),
                            selected,
                            access.is_none().then_some(216.),
                            |index, style, active| {
                                let style = style.clone();
                                control(
                                    access,
                                    button(
                                        ("voicevox-setup-style", style.id as usize),
                                        style.label(),
                                    )
                                    .when(active, |row| {
                                        row.bg(crate::gpui::rgb(palette().selected))
                                    })
                                    .min_h(px(44.))
                                    .mb(px(4.))
                                    .flex_shrink_0(),
                                    base + index + 1,
                                    format!("{role} · {}", style.label()),
                                    active,
                                    cx,
                                    move |view, cx| {
                                        if let Some(form) = view.voicevox_setup(track) {
                                            form.set_style(slot, &style);
                                            form.menu = None;
                                            view.message =
                                                form.validated_draft().err().map(Into::into);
                                            cx.notify();
                                        }
                                    },
                                )
                            },
                        )
                    }))
                    .children(current.map(|style| {
                        let style = style.clone();
                        let policy = Key::VoicePolicyOpen.get(ui_language());
                        control(
                            access,
                            button((id, 0usize), policy).min_h(px(44.)),
                            base,
                            format!("{policy} · {role} · {}", style.label()),
                            false,
                            cx,
                            move |v, cx| read_policy(v, style.clone(), cx),
                        )
                    }))
            };
            pane.child(messages::voicevox_engine_connected(
                ui_language(),
                &catalog.version,
            ))
            .child(style(
                "voicevox-singing",
                StyleSlot::Singing,
                &self.draft.decode,
            ))
            .when(!catalog.query.is_empty(), |pane| {
                let basic = voicevox_form::query_in_basic(&catalog.query, &self.draft.query);
                if !basic && !self.advanced {
                    return pane;
                }
                let teacher = style("voicevox-melody", StyleSlot::Melody, &self.draft.query)
                    .child(Key::VoiceSetupQueryVoiceNote.get(ui_language()));
                if basic {
                    pane.child(teacher)
                } else {
                    advanced_teacher = Some(teacher);
                    pane
                }
            })
            .children(self.policy.render(&self.draft.url, ui_language()))
        } else {
            pane
        };
        let pane = pane
            .child(control(
                access,
                button(
                    "voicevox-advanced",
                    Key::VoiceSetupAdvanced.get(ui_language()),
                ),
                Key::VoiceSetupAdvanced as usize,
                Key::VoiceSetupAdvanced.get(ui_language()).to_owned(),
                self.advanced,
                cx,
                move |view, cx| {
                    if let Some(form) = view.voicevox_setup(track) {
                        form.advanced = !form.advanced;
                        if !form.advanced && form.menu == Some(StyleSlot::Melody) {
                            form.menu = None;
                        }
                        cx.notify();
                    }
                },
            ))
            .when(self.advanced, |pane| {
                pane.children(advanced_teacher)
                    .children(Field::ADVANCED.map(|item| {
                        field(
                            match item {
                                Field::Style => "voicevox-style-name",
                                Field::Query => "voicevox-query-id",
                                Field::Decode => "voicevox-decode-id",
                                Field::SampleRate => "voicevox-sample-rate",
                                Field::FrameRate => "voicevox-frame-rate",
                                Field::Name => "voicevox-name",
                                Field::Url => "voicevox-url",
                            },
                            item,
                        )
                    }))
            });
        pane.when(self.advanced || self.catalog.is_some(), |pane| {
            pane.child(control(
                access,
                button("voicevox-save", Key::VoiceSetupSave.get(ui_language())),
                Key::VoiceSetupSave as usize,
                Key::VoiceSetupSave.get(ui_language()).to_owned(),
                false,
                cx,
                move |view, cx| view.save_voicevox(track, cx),
            ))
        })
    }

    fn validated_draft(&self) -> Result<VoicevoxSetup, String> {
        let draft = self.draft.parse()?;
        if let Some(catalog) = &self.catalog {
            catalog
                .validate_styles(&draft)
                .map_err(|error| error.to_string())?;
        }
        Ok(draft)
    }

    fn set_style(&mut self, slot: StyleSlot, selected: &VoicevoxStyle) {
        self.policy = Default::default();
        self.selection_set = true;
        match slot {
            StyleSlot::Melody => self.draft.query = selected.id.to_string(),
            StyleSlot::Singing => {
                if let Some(name) = voicevox_form::suggested_name(
                    &self.draft.name,
                    self.catalog.as_ref(),
                    &self.draft.decode,
                    selected,
                ) {
                    self.draft.name = name;
                }
                self.draft.decode = selected.id.to_string();
                self.draft.style = selected.label();
            }
        }
    }
}

pub(super) struct Styles {
    pub(super) track: TrackId,
    connection: Arc<VoicevoxConnection>,
    identity: Arc<()>,
    pub(super) policy: Policy,
    choices: Option<Vec<(VoicevoxSpeakerChoice, VoicevoxStyle)>>,
}

impl Styles {
    pub(super) fn surface(&self) -> Surface {
        self.policy
            .visible_style(&self.connection.url)
            .map_or(Surface::Styles, |style| Surface::Policy(style.id))
    }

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
        pane.child(
            button(
                "voicevox-reload-styles",
                Key::VoiceSetupLoadSingers.get(ui_language()),
            )
            .min_h(px(44.))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.load_voicevox_styles(track, cx);
            })),
        )
        .children(self.policy.render(&connection.url, ui_language()))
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
                                .when(
                                    super::singer_labels::style_selected(choice, &connection),
                                    |row| row.bg(crate::gpui::rgb(palette().selected)),
                                )
                                .flex_shrink_0()
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.singer.menu = Menu::Hidden;
                                    let mut updated = None;
                                    view.edit(
                                        |editor| {
                                            if editor.track() == track {
                                                editor.singer_session().set_voicevox_speaker(
                                                    track, &snapshot, &selected,
                                                )?;
                                                updated = editor
                                                    .session()
                                                    .singer_voicevox_connection(track)
                                                    .ok();
                                            }
                                            Ok(())
                                        },
                                        cx,
                                    );
                                    if let Some(updated) = updated
                                        && let Some((known, _)) =
                                            view.singer.catalogs.get_mut(&track)
                                        && Arc::ptr_eq(known, &snapshot)
                                    {
                                        *known = Arc::new(updated);
                                    }
                                })),
                        )
                        .child(
                            button(
                                ("voicevox-style-policy", index),
                                Key::VoicePolicyOpen.get(ui_language()),
                            )
                            .min_h(px(44.))
                            .on_click(
                                cx.listener(move |v, _, _, cx| read_policy(v, style.clone(), cx)),
                            ),
                        )
                })),
        )
    }
}

fn close(cx: &Context<PianoRoll>) -> impl IntoElement {
    button("voicevox-close", Key::Close.get(ui_language())).on_click(cx.listener(
        |view, _, _, cx| {
            view.singer.menu = match &mut view.singer.menu {
                Menu::Voicevox(form) if form.surface() == Surface::Saving => return,
                Menu::Voicevox(form) => std::mem::take(&mut form.parent),
                Menu::VoicevoxStyles(_) => Menu::Speakers,
                _ => Menu::Hidden,
            };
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
        let draft = previous.map(VoicevoxSetup::from).unwrap_or_default();
        let parent = match std::mem::take(&mut self.singer.menu) {
            menu @ (Menu::Voices(_) | Menu::CoreModels(_, false)) => menu,
            _ => Menu::Hidden,
        };
        self.singer.menu = Menu::Voicevox(Box::new(Self::make_setup(
            Some(track),
            parent,
            draft,
            selection_set,
        )));
        self.message = None;
        cx.notify();
    }

    fn make_setup(
        track: Option<TrackId>,
        parent: Menu,
        draft: VoicevoxSetup,
        selection_set: bool,
    ) -> Setup {
        Setup {
            parent,
            track,
            identity: Arc::new(()),
            draft: draft.into(),
            policy: Default::default(),
            catalog: None,
            menu: None,
            advanced: false,
            selection_set,
            pending: None,
        }
    }

    pub(super) fn edit_connection(&mut self, draft: VoicevoxSetup, cx: &mut Context<Self>) {
        self.message = None;
        self.singer.settings_form =
            Some(Box::new(Self::make_setup(None, Menu::Hidden, draft, true)));
        cx.notify();
    }

    pub(super) fn settings_setup(&mut self, local: bool, cx: &mut Context<Self>) {
        if self.singer.work.is_some() || self.document_transfer.is_some() {
            return;
        }
        let mut draft = VoicevoxSetup::default();
        if local {
            draft.name = "VOICEVOX CORE".into();
            draft.url = "voicevox://local".into();
        }
        self.singer.settings_form =
            Some(Box::new(Self::make_setup(None, Menu::Hidden, draft, false)));
        if local {
            self.check_voicevox(None, cx);
        }
        self.message = None;
        cx.notify();
    }

    #[cfg(target_os = "android")]
    pub(super) fn open_local_voicevox_setup(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if self.singer.work.is_some() {
            return;
        }
        self.open_voicevox_setup(track, cx);
        if let Some(form) = self.voicevox_setup(Some(track)) {
            form.selection_set = false;
            form.draft = VoicevoxSetup {
                name: "VOICEVOX CORE".into(),
                url: "voicevox://local".into(),
                ..Default::default()
            }
            .into();
            self.check_voicevox(Some(track), cx);
        }
    }

    fn voicevox_setup(&mut self, track: Option<TrackId>) -> Option<&mut Setup> {
        if track.is_none() {
            return self.singer.settings_form.as_deref_mut();
        }
        match &mut self.singer.menu {
            Menu::Voicevox(form) if form.track == track => Some(form),
            _ => None,
        }
    }

    fn edit_voicevox_field(
        &mut self,
        track: Option<TrackId>,
        field: Field,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.voicevox_setup(track) else {
            return;
        };
        let initial = form.draft.value(field).to_owned();
        let identity = Arc::clone(&form.identity);
        self.request_text(
            field.label(),
            &initial,
            move |view, input, cx| {
                let Some(form) = view
                    .voicevox_setup(track)
                    .filter(|form| Arc::ptr_eq(&form.identity, &identity))
                else {
                    return;
                };
                let value = input.trim();
                match field {
                    Field::Name => form.draft.name = value.into(),
                    Field::Url => {
                        if value != form.draft.url {
                            form.draft.url = value.into();
                            form.catalog = None;
                            form.menu = None;
                            form.policy = Default::default();
                        }
                    }
                    Field::Style | Field::Query | Field::Decode => {
                        form.selection_set = true;
                        form.policy = Default::default();
                        form.menu = None;
                        match field {
                            Field::Style => form.draft.style = value.into(),
                            Field::Query => form.draft.query = value.into(),
                            _ => form.draft.decode = value.into(),
                        }
                    }
                    Field::SampleRate => form.draft.sample_rate = value.into(),
                    Field::FrameRate => form.draft.frame_rate = value.into(),
                }
                view.message = form.validated_draft().err().map(Into::into);
                cx.notify();
            },
            cx,
        );
    }

    fn check_voicevox(&mut self, track: Option<TrackId>, cx: &mut Context<Self>) {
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
                        form.policy = Default::default();
                        form.catalog = Some(catalog);
                        view.message = form.validated_draft().err().map(Into::into);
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

    fn save_voicevox(&mut self, track: Option<TrackId>, cx: &mut Context<Self>) {
        let Some(form) = self.voicevox_setup(track) else {
            return;
        };
        if form.pending.is_some() || (form.catalog.is_none() && !form.advanced) {
            return;
        }
        let draft = match form.validated_draft() {
            Ok(draft) => draft,
            Err(error) => {
                self.report_singer_error(error, cx);
                return;
            }
        };
        let identity = Arc::clone(&form.identity);
        form.pending = Some(Key::VoiceSetupRegisteringVoice);
        let shelf = match self.project_library() {
            Ok(projects) => projects.voices_directory(),
            Err(_) => {
                if track.is_none() {
                    self.singer.settings_form = None;
                } else {
                    self.singer.menu = Menu::Hidden;
                }
                self.report_singer_error(crate::gpui_roll::open_project_first(), cx);
                return;
            }
        };
        self.message = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let speaker = draft.style_name.trim().to_owned();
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
                match (saved, track) {
                    (Ok(_), None) => {
                        view.singer.settings_form = None;
                        view.refresh_connections();
                        view.message = Some(Key::MobileVoiceSaved.get(ui_language()).into());
                        cx.notify();
                    }
                    (Ok(path), Some(track))
                        if view
                            .editor
                            .as_ref()
                            .is_ok_and(|editor| editor.track() == track) =>
                    {
                        view.run_singer_action(track, Action::Choose(path, Some(speaker)), cx)
                    }
                    (Ok(_), Some(_)) => {
                        view.singer.menu = Menu::Hidden;
                        cx.notify();
                    }
                    (Err(error), _) => view.report_singer_error(error, cx),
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
        self.singer.catalogs.remove(&track);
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
                        view.singer
                            .catalogs
                            .insert(track, (Arc::clone(&styles.connection), catalog));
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
