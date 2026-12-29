//! The setup window for external singing backends.
//!
//! It edits small connection/deployment files, never a project. The actual validation, process
//! launch and file writing live in `auris-session`; this window only gathers and presents values.

use crate::ui::singer_labels;
use std::path::PathBuf;

use atelier::{Edge, IconName, ListItem, SectionHeader, Sidebar, StatusBar, TextInputEvent};
use auris_i18n::{Key, Language, messages};
use auris_session::{
    DiffSingerSetup, LeapSingerCheck, LeapSingerSetup, VoicevoxCatalog, VoicevoxEngineError,
    VoicevoxSetup, VoicevoxStyle, VoicevoxSupervisor, check_leapsinger_setup,
    fetch_voicevox_catalog, read_leapsinger_setup, write_diffsinger_config,
    write_leapsinger_manifest, write_voicevox_connection, write_voicevox_connection_with_catalog,
};
use gpui::{
    AnyElement, App, Bounds, Context, FocusHandle, Focusable, IntoElement, KeyDownEvent, Render,
    WeakEntity, Window, WindowBounds, WindowHandle, WindowOptions, div, prelude::*, px, size,
};

use crate::app::AurisApp;
use crate::theme::{Metrics, Theme};
use crate::titlebar;
use crate::ui::text_field::TextField;
use crate::ui::text_input::MirroredInput;
use crate::ui::widgets::{ButtonState, ButtonStyle, button, button_enabled, disclosure};

/// Which external backend is being configured.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum VoiceSetupTab {
    /// A connection to VOICEVOX Engine.
    Voicevox,
    /// An OpenUtau-compatible DiffSinger deployment.
    DiffSinger,
    /// An exported LeapSinger acoustic model and NHVSing vocoder.
    LeapSinger,
}

use crate::ui::voicevox_form::{self, Field as VoiceField};
impl From<VoiceField> for Field {
    fn from(field: VoiceField) -> Self {
        match field {
            VoiceField::Name => Self::VoicevoxName,
            VoiceField::Url => Self::VoicevoxUrl,
            VoiceField::Style => Self::VoicevoxStyle,
            VoiceField::Query => Self::VoicevoxQuery,
            VoiceField::Decode => Self::VoicevoxDecode,
            VoiceField::SampleRate => Self::VoicevoxSampleRate,
            VoiceField::FrameRate => Self::VoicevoxFrameRate,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Field {
    VoicevoxName,
    VoicevoxUrl,
    VoicevoxStyle,
    VoicevoxQuery,
    VoicevoxDecode,
    VoicevoxSampleRate,
    VoicevoxFrameRate,
    DiffFolder,
    DiffPhonemes,
    DiffAcoustic,
    DiffVocoder,
    DiffSampleRate,
    DiffHop,
    DiffMelBins,
    DiffMelBase,
    LeapEntry,
    LeapName,
    LeapAcoustic,
    LeapVocoder,
    LeapPhonemes,
}

impl Field {
    /// Every field, in the order of the enum, so `Field as usize` indexes it.
    const ALL: [Self; 20] = [
        Self::VoicevoxName,
        Self::VoicevoxUrl,
        Self::VoicevoxStyle,
        Self::VoicevoxQuery,
        Self::VoicevoxDecode,
        Self::VoicevoxSampleRate,
        Self::VoicevoxFrameRate,
        Self::DiffFolder,
        Self::DiffPhonemes,
        Self::DiffAcoustic,
        Self::DiffVocoder,
        Self::DiffSampleRate,
        Self::DiffHop,
        Self::DiffMelBins,
        Self::DiffMelBase,
        Self::LeapEntry,
        Self::LeapName,
        Self::LeapAcoustic,
        Self::LeapVocoder,
        Self::LeapPhonemes,
    ];

    fn first(tab: VoiceSetupTab) -> Self {
        match tab {
            VoiceSetupTab::Voicevox => Self::VoicevoxName,
            VoiceSetupTab::DiffSinger => Self::DiffFolder,
            VoiceSetupTab::LeapSinger => Self::LeapEntry,
        }
    }
}

const VOICEVOX_BASIC_FIELDS: &[Field] = &[Field::VoicevoxName, Field::VoicevoxUrl];
const VOICEVOX_ADVANCED_FIELDS: &[Field] = &[
    Field::VoicevoxName,
    Field::VoicevoxUrl,
    Field::VoicevoxStyle,
    Field::VoicevoxQuery,
    Field::VoicevoxDecode,
    Field::VoicevoxSampleRate,
    Field::VoicevoxFrameRate,
];
const DIFFSINGER_FIELDS: &[Field] = &[
    Field::DiffFolder,
    Field::DiffPhonemes,
    Field::DiffAcoustic,
    Field::DiffVocoder,
    Field::DiffSampleRate,
    Field::DiffHop,
    Field::DiffMelBins,
    Field::DiffMelBase,
];
const LEAPSINGER_FIELDS: &[Field] = &[
    Field::LeapEntry,
    Field::LeapName,
    Field::LeapAcoustic,
    Field::LeapVocoder,
    Field::LeapPhonemes,
];

struct VoicevoxFields {
    name: TextField,
    url: TextField,
    style: TextField,
    query: TextField,
    decode: TextField,
    sample_rate: TextField,
    frame_rate: TextField,
}

impl Default for VoicevoxFields {
    fn default() -> Self {
        let setup = VoicevoxSetup::default();
        Self {
            name: TextField::new(setup.name),
            url: TextField::new(setup.url),
            style: TextField::new(setup.style_name),
            query: TextField::new(setup.query_style_id.to_string()),
            decode: TextField::new(setup.decode_style_id.to_string()),
            sample_rate: TextField::new(setup.sample_rate.to_string()),
            frame_rate: TextField::new(setup.frame_rate.to_string()),
        }
    }
}

type DiffSingerFields = crate::ui::diffsinger_form::Fields<TextField>;

struct LeapSingerFields {
    setup: LeapSingerSetup,
    entry: TextField,
    name: TextField,
    acoustic: TextField,
    vocoder: TextField,
    phonemes: TextField,
}

impl From<LeapSingerSetup> for LeapSingerFields {
    fn from(setup: LeapSingerSetup) -> Self {
        Self {
            entry: TextField::new(setup.path.display().to_string()),
            name: TextField::new(setup.manifest.name.clone()),
            acoustic: TextField::new(setup.manifest.acoustic.display().to_string()),
            vocoder: TextField::new(setup.manifest.vocoder.display().to_string()),
            phonemes: TextField::new(setup.manifest.phonemes.display().to_string()),
            setup,
        }
    }
}

/// A separate window for creating external-backend configuration files.
pub struct VoiceSetupWindow {
    app: WeakEntity<AurisApp>,
    theme: Theme,
    language: Language,
    tab: VoiceSetupTab,
    active: Field,
    voicevox: VoicevoxFields,
    policy: crate::ui::voice_policy::Policy,
    diff_documents: Option<crate::ui::voice_policy::BankDocuments>,
    leap_documents: Option<crate::ui::voice_policy::BankDocuments>,
    catalog: Option<VoicevoxCatalog>,
    styles_selected: bool,
    advanced: bool,
    checking: bool,
    saving: bool,
    request_generation: u64,
    diffsinger: DiffSingerFields,
    leapsinger: LeapSingerFields,
    status: String,
    status_failed: bool,
    /// Atelier's input for each field, indexed by `Field as usize`; the field structs above keep
    /// the text each one was last given or typed, which is what saving reads.
    inputs: Vec<MirroredInput>,
    /// Set when the field to type into changed under the person (a tab switch, a voicebank
    /// opened), so the next frame gives that field the keyboard.
    refocus: bool,
    focus: FocusHandle,
}

impl Focusable for VoiceSetupWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl VoiceSetupWindow {
    /// Refreshes appearance values changed from another application surface.
    pub(crate) fn sync_appearance(&mut self, theme: Theme, language: Language) {
        self.theme = theme;
        self.language = language;
    }

    pub(crate) fn new(
        app: WeakEntity<AurisApp>,
        theme: Theme,
        language: Language,
        tab: VoiceSetupTab,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            app,
            theme,
            language,
            tab,
            active: Field::first(tab),
            voicevox: VoicevoxFields::default(),
            policy: Default::default(),
            diff_documents: None,
            leap_documents: None,
            catalog: None,
            styles_selected: false,
            advanced: false,
            checking: false,
            saving: false,
            request_generation: 0,
            diffsinger: DiffSingerFields::new(DiffSingerSetup::default(), TextField::new),
            leapsinger: LeapSingerSetup::default().into(),
            status: String::new(),
            status_failed: false,
            inputs: Field::ALL
                .iter()
                .map(|&field| {
                    MirroredInput::new(cx, move |this: &mut Self, event, text, cx| {
                        if matches!(event, TextInputEvent::Changed) {
                            this.typed(field, text);
                            cx.notify();
                        }
                    })
                })
                .collect(),
            refocus: true,
            focus: cx.focus_handle(),
        }
    }

    /// The person typed into `field`: keep its text, unless a save holds the form still — the
    /// next frame then gives the input back the text it had.
    fn typed(&mut self, field: Field, text: String) {
        if self.saving {
            return;
        }
        self.active = field;
        *self.field_for_mut(field) = TextField::new(text);
        self.text_changed();
    }

    fn input_for(&self, field: Field) -> &MirroredInput {
        &self.inputs[field as usize]
    }

    fn visible_fields(&self) -> &'static [Field] {
        match (self.tab, self.advanced) {
            (VoiceSetupTab::Voicevox, false) => VOICEVOX_BASIC_FIELDS,
            (VoiceSetupTab::Voicevox, true) => VOICEVOX_ADVANCED_FIELDS,
            (VoiceSetupTab::DiffSinger, _) => DIFFSINGER_FIELDS,
            (VoiceSetupTab::LeapSinger, _) => LEAPSINGER_FIELDS,
        }
    }

    fn t(&self, key: Key) -> &'static str {
        key.get(self.language)
    }

    fn field_for(&self, field: Field) -> &TextField {
        use Field::*;
        match field {
            VoicevoxName => &self.voicevox.name,
            VoicevoxUrl => &self.voicevox.url,
            VoicevoxStyle => &self.voicevox.style,
            VoicevoxQuery => &self.voicevox.query,
            VoicevoxDecode => &self.voicevox.decode,
            VoicevoxSampleRate => &self.voicevox.sample_rate,
            VoicevoxFrameRate => &self.voicevox.frame_rate,
            DiffFolder => &self.diffsinger.folder,
            DiffPhonemes => &self.diffsinger.phonemes,
            DiffAcoustic => &self.diffsinger.acoustic,
            DiffVocoder => &self.diffsinger.vocoder,
            DiffSampleRate => &self.diffsinger.sample_rate,
            DiffHop => &self.diffsinger.hop,
            DiffMelBins => &self.diffsinger.mel_bins,
            DiffMelBase => &self.diffsinger.mel_base,
            LeapEntry => &self.leapsinger.entry,
            LeapName => &self.leapsinger.name,
            LeapAcoustic => &self.leapsinger.acoustic,
            LeapVocoder => &self.leapsinger.vocoder,
            LeapPhonemes => &self.leapsinger.phonemes,
        }
    }

    fn field_for_mut(&mut self, field: Field) -> &mut TextField {
        use Field::*;
        match field {
            VoicevoxName => &mut self.voicevox.name,
            VoicevoxUrl => &mut self.voicevox.url,
            VoicevoxStyle => &mut self.voicevox.style,
            VoicevoxQuery => &mut self.voicevox.query,
            VoicevoxDecode => &mut self.voicevox.decode,
            VoicevoxSampleRate => &mut self.voicevox.sample_rate,
            VoicevoxFrameRate => &mut self.voicevox.frame_rate,
            DiffFolder => &mut self.diffsinger.folder,
            DiffPhonemes => &mut self.diffsinger.phonemes,
            DiffAcoustic => &mut self.diffsinger.acoustic,
            DiffVocoder => &mut self.diffsinger.vocoder,
            DiffSampleRate => &mut self.diffsinger.sample_rate,
            DiffHop => &mut self.diffsinger.hop,
            DiffMelBins => &mut self.diffsinger.mel_bins,
            DiffMelBase => &mut self.diffsinger.mel_base,
            LeapEntry => &mut self.leapsinger.entry,
            LeapName => &mut self.leapsinger.name,
            LeapAcoustic => &mut self.leapsinger.acoustic,
            LeapVocoder => &mut self.leapsinger.vocoder,
            LeapPhonemes => &mut self.leapsinger.phonemes,
        }
    }

    fn render_field(&self, field: Field, label: Key, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let input = self.input_for(field);
        let editor = input.sync(self.field_for(field).content(), cx);
        // Atelier's form row: the label above its field, so a long translated label never
        // squeezes the value it names, and the field gets the whole width of the page.
        div()
            .flex()
            .flex_col()
            .gap(theme.atelier.spacing.xxs)
            .child(field_label(self.t(label), &theme))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    // On the way down, before the input under the pointer takes the press.
                    .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                        if !this.saving {
                            this.active = field;
                            cx.notify();
                        }
                    }))
                    .child(
                        atelier::TextField::new()
                            .id(("voice-setup-field", field as usize))
                            .debug_selector(move || format!("voice-setup-field-{}", field as usize))
                            .track_focus(&input.tab_stop())
                            .tab_index(0)
                            .child(editor),
                    ),
            )
            .into_any_element()
    }

    /// The three backends as a navigation column, each named with what it is for.
    fn render_nav(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let page = |id: &'static str, tab: VoiceSetupTab, label: Key, brief: Key| {
            let glyph = match tab {
                VoiceSetupTab::Voicevox => IconName::Mic,
                VoiceSetupTab::DiffSinger => IconName::Folder,
                VoiceSetupTab::LeapSinger => IconName::Waveform,
            };
            ListItem::new(id, self.t(label))
                .icon(glyph)
                .description(self.t(brief))
                .description_lines(2)
                .selected(self.tab == tab)
                .disabled(self.saving)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.invalidate_request();
                    this.tab = tab;
                    this.active = Field::first(tab);
                    this.refocus = true;
                    cx.notify();
                }))
        };
        let pages = [
            page(
                "voice-tab-voicevox",
                VoiceSetupTab::Voicevox,
                Key::VoiceSetupVoicevox,
                Key::VoiceSetupVoicevoxBrief,
            ),
            page(
                "voice-tab-diffsinger",
                VoiceSetupTab::DiffSinger,
                Key::VoiceSetupDiffSinger,
                Key::VoiceSetupDiffSingerBrief,
            ),
            page(
                "voice-tab-leapsinger",
                VoiceSetupTab::LeapSinger,
                Key::VoiceSetupLeapSinger,
                Key::VoiceSetupLeapSingerBrief,
            ),
        ];
        Sidebar::new(Edge::Left)
            .w(if window.viewport_size().width < px(640.0) {
                px(176.0)
            } else {
                px(224.0)
            })
            .h_full()
            .p(theme.atelier.spacing.sm)
            .gap(theme.atelier.spacing.xxs)
            .children(pages)
            .into_any_element()
    }

    /// The page's heading: which backend this is and what setting it up involves.
    fn render_page_header(&self) -> AnyElement {
        let (title, description) = match self.tab {
            VoiceSetupTab::Voicevox => (Key::VoiceSetupVoicevox, Key::VoiceSetupVoicevoxHelp),
            VoiceSetupTab::DiffSinger => (Key::VoiceSetupDiffSinger, Key::VoiceSetupDiffSingerHelp),
            VoiceSetupTab::LeapSinger => (Key::VoiceSetupLeapSinger, Key::VoiceSetupLeapSingerNote),
        };
        div()
            .pb(self.theme.atelier.spacing.lg)
            .child(SectionHeader::new(self.t(title)).description(self.t(description)))
            .into_any_element()
    }

    fn render_voicevox(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let show_query_in_basic = self.catalog.as_ref().is_some_and(|catalog| {
            voicevox_form::query_in_basic(&catalog.query, self.voicevox.query.content())
        });
        div()
            .flex()
            .flex_col()
            .gap(theme.atelier.spacing.md)
            .child(group_title(self.t(Key::VoiceSetupConnection), &theme))
            .children([
                self.render_field(Field::VoicevoxName, Key::VoiceSetupConnectionName, cx),
                self.render_field(Field::VoicevoxUrl, Key::VoiceSetupUrl, cx),
            ])
            .child(group_title(self.t(Key::VoiceSetupSingers), &theme))
            .child(note(self.t(Key::VoiceSetupDefaultSingerNote), &theme))
            .when(self.catalog.is_none(), |this| {
                this.child(note(self.t(Key::VoiceSetupChooseSingers), &theme))
            })
            .when_some(self.catalog.as_ref(), |this, catalog| {
                this.child(self.render_styles(&catalog.decode, false, cx))
                    .when(show_query_in_basic, |this| {
                        this.child(self.render_styles(&catalog.query, true, cx))
                    })
                    .children(
                        self.policy
                            .render(self.voicevox.url.content().trim(), self.language),
                    )
            })
            .child(disclosure(
                "voicevox-advanced",
                self.t(Key::VoiceSetupAdvanced),
                self.advanced,
                &theme,
                cx.listener(|this, _, _, cx| {
                    this.invalidate_request();
                    this.advanced = !this.advanced;
                    if !this.advanced
                        && !matches!(this.active, Field::VoicevoxName | Field::VoicevoxUrl)
                    {
                        this.active = Field::VoicevoxName;
                    }
                    cx.notify();
                }),
            ))
            .when(self.advanced, |this| {
                this.when_some(
                    self.catalog
                        .as_ref()
                        .filter(|catalog| !show_query_in_basic && !catalog.query.is_empty()),
                    |this, catalog| this.child(self.render_styles(&catalog.query, true, cx)),
                )
                .children(
                    VoiceField::ADVANCED
                        .map(|field| self.render_field(field.into(), field.label(), cx)),
                )
            })
            .into_any_element()
    }

    fn render_styles(
        &self,
        styles: &[VoicevoxStyle],
        query: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme.clone();
        let selected = if query {
            &self.voicevox.query
        } else {
            &self.voicevox.decode
        };
        let selected = selected.content();
        let id = if query {
            "voicevox-query-options"
        } else {
            "voicevox-decode-options"
        };
        div()
            .flex()
            .flex_col()
            .gap(theme.atelier.spacing.xxs)
            .child(field_label(
                self.t(if query {
                    Key::VoiceSetupQueryVoice
                } else {
                    Key::VoiceSetupDecodeVoice
                }),
                &theme,
            ))
            .when(query, |this| {
                this.child(note(self.t(Key::VoiceSetupQueryVoiceNote), &theme))
            })
            .child(voicevox_form::style_list(
                id,
                styles,
                selected,
                120.,
                |style, active| {
                    let chosen = style.clone();
                    let style_id = style.id;
                    button(
                        (id, style.id as usize),
                        style.label(),
                        ButtonStyle::Normal,
                        active,
                        theme.accent,
                        &theme,
                        cx.listener(move |this, _, _, cx| {
                            this.select_style(&chosen, query);
                            cx.notify();
                        }),
                    )
                    .debug_selector(move || format!("{id}-{style_id}"))
                    .w_full()
                    .justify_start()
                    .h_auto()
                    .min_h(Metrics::CONTROL_HEIGHT)
                    .py_1()
                    .flex_shrink_0()
                },
            ))
            .children(
                voicevox_form::selected_style(styles, selected).map(|style| {
                    let style = style.clone();
                    let url = self.voicevox.url.content().trim().to_owned();
                    button(
                        if query {
                            "query-policy"
                        } else {
                            "decode-policy"
                        },
                        self.t(Key::VoicePolicyOpen),
                        ButtonStyle::Normal,
                        false,
                        theme.accent,
                        &theme,
                        cx.listener(move |this, _, _, cx| {
                            if this.voicevox.url.content().trim() == url {
                                crate::ui::voice_policy::Policy::request(
                                    url.clone(),
                                    style.clone(),
                                    |v| Some(&mut v.policy),
                                    this,
                                    cx,
                                );
                            }
                        }),
                    )
                }),
            )
            .into_any_element()
    }

    fn render_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let actions = div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .justify_end()
            .gap(theme.atelier.spacing.sm)
            .px(theme.atelier.spacing.xl)
            .py(theme.atelier.spacing.md)
            .border_t_1()
            .border_color(theme.border_subtle);
        match self.tab {
            VoiceSetupTab::Voicevox => actions
                .child(button(
                    "voicevox-start",
                    self.t(Key::VoiceSetupStartEngine),
                    ButtonStyle::Normal,
                    false,
                    theme.accent,
                    &theme,
                    cx.listener(|this, _, _, cx| this.start_engine(cx)),
                ))
                .child(
                    button(
                        "voicevox-check",
                        self.t(if self.checking {
                            Key::VoiceSetupChecking
                        } else {
                            Key::VoiceSetupLoadSingers
                        }),
                        ButtonStyle::Normal,
                        false,
                        theme.accent,
                        &theme,
                        cx.listener(|this, _, _, cx| {
                            if !this.checking {
                                this.check_connection(cx);
                            }
                        }),
                    )
                    .when(self.checking, |this| this.opacity(0.6)),
                )
                .child(button(
                    "voicevox-save",
                    self.t(Key::VoiceSetupSave),
                    ButtonStyle::Primary,
                    false,
                    theme.accent,
                    &theme,
                    cx.listener(|this, _, _, cx| this.save_voicevox(cx)),
                ))
                .into_any_element(),
            VoiceSetupTab::DiffSinger => actions
                .child(button(
                    "diff-choose-folder",
                    self.t(Key::VoiceSetupChooseFolder),
                    ButtonStyle::Normal,
                    false,
                    theme.accent,
                    &theme,
                    cx.listener(|this, _, _, cx| this.choose_voicebank(cx)),
                ))
                .child(button(
                    "diff-save",
                    self.t(Key::VoiceSetupWriteConfig),
                    ButtonStyle::Primary,
                    false,
                    theme.accent,
                    &theme,
                    cx.listener(|this, _, _, cx| this.save_diffsinger(cx)),
                ))
                .into_any_element(),
            VoiceSetupTab::LeapSinger => actions
                .child(button_enabled(
                    "leap-choose-folder",
                    self.t(Key::VoiceSetupChooseFolder),
                    ButtonStyle::Normal,
                    ButtonState::available(false, !self.saving),
                    theme.accent,
                    &theme,
                    cx.listener(|this, _, _, cx| this.choose_leapsinger_folder(cx)),
                ))
                .child(button_enabled(
                    "leap-open-entry",
                    self.t(Key::VoiceSetupOpenEntry),
                    ButtonStyle::Normal,
                    ButtonState::available(false, !self.saving),
                    theme.accent,
                    &theme,
                    cx.listener(|this, _, _, cx| this.open_leapsinger_entry(cx)),
                ))
                .child(button_enabled(
                    "leap-check",
                    self.t(Key::VoiceSetupTestSynthesis),
                    ButtonStyle::Normal,
                    ButtonState::available(false, !self.checking && !self.saving),
                    theme.accent,
                    &theme,
                    cx.listener(|this, _, _, cx| this.check_leapsinger(cx)),
                ))
                .child(button_enabled(
                    "leap-save",
                    self.t(Key::VoiceSetupRegisterVoice),
                    ButtonStyle::Primary,
                    ButtonState::available(false, !self.checking && !self.saving),
                    theme.accent,
                    &theme,
                    cx.listener(|this, _, _, cx| this.save_leapsinger(cx)),
                ))
                .into_any_element(),
        }
    }

    fn render_diffsinger(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let toggles = self.diffsinger.toggles();
        div()
            .flex()
            .flex_col()
            .gap(theme.atelier.spacing.md)
            .child(group_title(self.t(Key::VoiceSetupFiles), &theme))
            .children([
                self.render_field(Field::DiffFolder, Key::VoiceSetupFolder, cx),
                self.render_field(Field::DiffPhonemes, Key::VoiceSetupPhonemes, cx),
                self.render_field(Field::DiffAcoustic, Key::VoiceSetupAcoustic, cx),
                self.render_field(Field::DiffVocoder, Key::VoiceSetupVocoder, cx),
            ])
            .child(group_title(self.t(Key::VoiceSetupModel), &theme))
            .children([
                self.render_field(Field::DiffSampleRate, Key::VoiceSetupSampleRate, cx),
                self.render_field(Field::DiffHop, Key::VoiceSetupHopSize, cx),
                self.render_field(Field::DiffMelBins, Key::VoiceSetupMelBins, cx),
                self.render_field(Field::DiffMelBase, Key::VoiceSetupMelBase, cx),
            ])
            .child(div().flex().flex_wrap().gap_1().children(toggles.map(
                |(label, active, index)| {
                    button(
                        ("diff-option", index),
                        self.t(label),
                        ButtonStyle::Normal,
                        active,
                        theme.accent,
                        &theme,
                        cx.listener(move |this, _, _, cx| {
                            this.invalidate_request();
                            this.diffsinger.toggle(index);
                            cx.notify();
                        }),
                    )
                },
            )))
            .into_any_element()
    }

    fn render_leapsinger(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let manifest = &self.leapsinger.setup.manifest;
        let mut view = div()
            .flex()
            .flex_col()
            .gap(theme.atelier.spacing.md)
            .child(group_title(self.t(Key::VoiceSetupFiles), &theme))
            .child(self.render_field(Field::LeapEntry, Key::VoiceSetupEntry, cx))
            .child(self.render_field(Field::LeapName, Key::VoiceSetupName, cx));
        for (field, label) in [
            (Field::LeapAcoustic, Key::VoiceSetupAcoustic),
            (Field::LeapVocoder, Key::VoiceSetupVocoderFile),
            (Field::LeapPhonemes, Key::VoiceSetupPhonemes),
        ] {
            view = view.child(
                div()
                    .flex()
                    .items_end()
                    .gap(theme.atelier.spacing.sm)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.render_field(field, label, cx)),
                    )
                    .child(button_enabled(
                        ("leap-browse", field as usize),
                        self.t(Key::VoiceSetupChooseFile),
                        ButtonStyle::Normal,
                        ButtonState::available(false, !self.saving),
                        theme.accent,
                        &theme,
                        cx.listener(move |this, _, _, cx| this.choose_leapsinger_asset(field, cx)),
                    )),
            );
        }
        let variants = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme.atelier.spacing.xs)
            .children(
                singer_labels::LEAP_VARIANTS
                    .into_iter()
                    .map(|(variant, label)| {
                        button_enabled(
                            ("leap-variant", variant as usize),
                            self.t(label),
                            ButtonStyle::Normal,
                            ButtonState::available(manifest.variant == variant, !self.saving),
                            theme.accent,
                            &theme,
                            cx.listener(move |this, _, _, cx| {
                                this.invalidate_request();
                                singer_labels::select_variant(
                                    &mut this.leapsinger.setup.manifest,
                                    variant,
                                );
                                cx.notify();
                            }),
                        )
                    }),
            );
        let hops = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme.atelier.spacing.xs)
            .children(singer_labels::LEAP_HOPS.into_iter().map(|hop| {
                button_enabled(
                    ("leap-hop", hop as usize),
                    hop.to_string(),
                    ButtonStyle::Normal,
                    ButtonState::available(
                        manifest.hop_size == hop,
                        !self.saving && singer_labels::supports_hop(manifest.variant, hop),
                    ),
                    theme.accent,
                    &theme,
                    cx.listener(move |this, _, _, cx| {
                        this.invalidate_request();
                        this.leapsinger.setup.manifest.hop_size = hop;
                        cx.notify();
                    }),
                )
            }));
        let speakers = singer_labels::leap_speakers(&manifest.speakers, self.language);
        let gap = theme.atelier.spacing.xxs;
        view.child(group_title(self.t(Key::VoiceSetupModel), &theme))
            .children(singer_labels::leap_fields(
                |key| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(gap)
                        .child(field_label(self.t(key), &theme))
                },
                variants,
                hops,
                speakers,
                note(self.t(Key::VoiceSetupLeapSpeakerNote), &theme),
            ))
            .into_any_element()
    }

    fn leapsinger_setup(&self) -> LeapSingerSetup {
        let mut setup = self.leapsinger.setup.clone();
        setup.path = PathBuf::from(self.leapsinger.entry.content().trim());
        setup.manifest.name = self.leapsinger.name.content().trim().into();
        setup.manifest.acoustic = self.leapsinger.acoustic.content().trim().into();
        setup.manifest.vocoder = self.leapsinger.vocoder.content().trim().into();
        setup.manifest.phonemes = self.leapsinger.phonemes.content().trim().into();
        setup
    }

    fn voicevox_setup(&self) -> Result<VoicevoxSetup, String> {
        voicevox_form::parse(self.language, |field| {
            self.field_for(field.into()).content()
        })
    }

    fn diffsinger_setup(&self) -> Result<DiffSingerSetup, String> {
        self.diffsinger.parse(self.language, TextField::content)
    }

    fn choose_voicebank(&mut self, cx: &mut Context<Self>) {
        self.invalidate_request();
        let generation = self.request_generation;
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new().pick_folder().await;
            if let Some(picked) = picked {
                let folder = picked.path().to_path_buf();
                let result = cx
                    .background_executor()
                    .spawn(
                        async move { auris_session::voice_setup::read_diffsinger_setup(&folder) },
                    )
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.saving || generation != this.request_generation {
                        return;
                    }
                    match result {
                        Ok(setup) => {
                            this.diff_documents = Some(
                                crate::ui::voice_policy::BankDocuments::new(setup.folder.clone()),
                            );
                            this.diffsinger = DiffSingerFields::new(setup, TextField::new);
                            this.status_failed = false;
                            this.status.clear();
                        }
                        Err(error) => {
                            this.status = error.to_string();
                            this.status_failed = true;
                        }
                    }
                    this.active = Field::DiffFolder;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn choose_leapsinger_folder(&mut self, cx: &mut Context<Self>) {
        self.invalidate_request();
        let generation = self.request_generation;
        cx.spawn(async move |this, cx| {
            let Some(picked) = rfd::AsyncFileDialog::new().pick_folder().await else {
                return;
            };
            let path = picked.path().join("singer.leapsinger.json");
            let result = cx
                .background_executor()
                .spawn(async move {
                    if path.is_file() {
                        read_leapsinger_setup(&path).map_err(|error| error.to_string())
                    } else {
                        let mut setup = LeapSingerSetup::default();
                        setup.path = path;
                        Ok(setup)
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.saving || generation != this.request_generation {
                    return;
                }
                this.finish_leapsinger_open(result);
                cx.notify();
            });
        })
        .detach();
    }

    fn open_leapsinger_entry(&mut self, cx: &mut Context<Self>) {
        self.invalidate_request();
        let generation = self.request_generation;
        cx.spawn(async move |this, cx| {
            let Some(picked) = rfd::AsyncFileDialog::new()
                .add_filter("LeapSinger", &["json"])
                .pick_file()
                .await
            else {
                return;
            };
            let path = picked.path().to_path_buf();
            let result = cx
                .background_executor()
                .spawn(
                    async move { read_leapsinger_setup(&path).map_err(|error| error.to_string()) },
                )
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.saving || generation != this.request_generation {
                    return;
                }
                this.finish_leapsinger_open(result);
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_leapsinger_open(&mut self, result: Result<LeapSingerSetup, String>) {
        self.invalidate_request();
        match result {
            Ok(setup) => {
                self.leap_documents = setup
                    .path
                    .parent()
                    .filter(|path| !path.as_os_str().is_empty())
                    .map(|path| crate::ui::voice_policy::BankDocuments::new(path.to_owned()));
                self.leapsinger = setup.into();
                self.active = Field::LeapName;
                self.refocus = true;
            }
            Err(error) => {
                self.status = error;
                self.status_failed = true;
            }
        }
    }

    fn choose_leapsinger_asset(&mut self, field: Field, cx: &mut Context<Self>) {
        self.invalidate_request();
        let generation = self.request_generation;
        let root = self.leapsinger_setup().path.parent().map(PathBuf::from);
        cx.spawn(async move |this, cx| {
            let mut picker = rfd::AsyncFileDialog::new();
            picker = if field == Field::LeapPhonemes {
                picker.add_filter("Phoneme dictionary", &["phonemes", "txt"])
            } else {
                picker.add_filter("ONNX", &["onnx"])
            };
            if let Some(root) = &root {
                picker = picker.set_directory(root);
            }
            let Some(picked) = picker.pick_file().await else {
                return;
            };
            let path = root
                .as_ref()
                .and_then(|root| picked.path().strip_prefix(root).ok())
                .unwrap_or(picked.path())
                .display()
                .to_string();
            let _ = this.update(cx, |this, cx| {
                if this.saving || generation != this.request_generation {
                    return;
                }
                this.invalidate_request();
                *this.field_for_mut(field) = TextField::new(path);
                this.active = field;
                cx.notify();
            });
        })
        .detach();
    }

    fn check_leapsinger(&mut self, cx: &mut Context<Self>) {
        if self.checking || self.saving {
            return;
        }
        self.invalidate_request();
        let generation = self.request_generation;
        let setup = self.leapsinger_setup();
        self.checking = true;
        self.status = self.t(Key::VoiceSetupTestingSynthesis).into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result =
                cx.background_executor()
                    .spawn(async move {
                        check_leapsinger_setup(&setup).map_err(|error| error.to_string())
                    })
                    .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_leapsinger_check(generation, result);
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_leapsinger_check(
        &mut self,
        generation: u64,
        result: Result<LeapSingerCheck, String>,
    ) {
        if generation != self.request_generation {
            return;
        }
        self.checking = false;
        self.status_failed = result.is_err();
        self.status = match result {
            Ok(checked) => messages::leapsinger_voice_checked(
                self.language,
                checked.speakers.len(),
                checked.sample_rate,
            ),
            Err(error) => error,
        };
    }

    fn save_leapsinger(&mut self, cx: &mut Context<Self>) {
        if self.checking || self.saving {
            return;
        }
        self.invalidate_request();
        let setup = self.leapsinger_setup();
        self.saving = true;
        self.status = self.t(Key::VoiceSetupRegisteringVoice).into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let path =
                        write_leapsinger_manifest(&setup).map_err(|error| error.to_string())?;
                    read_leapsinger_setup(&path).map_err(|error| error.to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                let (result, root) = match result {
                    Ok(setup) => {
                        let path = setup.path.clone();
                        let root = path.parent().map(PathBuf::from);
                        this.leapsinger = setup.into();
                        (Ok(path), root)
                    }
                    Err(error) => (Err(error), None),
                };
                this.finish_save(result, root, cx);
            });
        })
        .detach();
    }

    /// Starts the Engine through the application's supervisor, so Auris stops it on exit, then
    /// loads its singers once it answers.
    ///
    /// Uses the Engine executable chosen in Settings → Singing, or the one VOICEVOX installed.
    fn start_engine(&mut self, cx: &mut Context<Self>) {
        self.invalidate_request();
        let generation = self.request_generation;
        let url = self.voicevox.url.content().trim().to_string();
        self.checking = true;
        self.status = self.t(Key::VoicevoxEngineStarting).into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let supervisor = VoicevoxSupervisor::global();
                    match supervisor.start(&url) {
                        // Already answering: nothing to start, and nothing to wait for.
                        Ok(_) | Err(VoicevoxEngineError::External(_)) => {}
                        Err(error) => return Err(error),
                    }
                    supervisor
                        .wait_until_ready(&url, auris_session::voicevox_engine::START_TIMEOUT)
                        .map(drop)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.request_generation {
                    return;
                }
                match result {
                    Ok(()) => this.check_connection(cx),
                    Err(error) => {
                        this.checking = false;
                        this.status =
                            crate::i18n::voicevox_engine_error_text(&error, this.language);
                        this.status_failed = true;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn check_connection(&mut self, cx: &mut Context<Self>) {
        self.invalidate_request();
        let generation = self.request_generation;
        let url = self.voicevox.url.content().trim().to_string();
        self.checking = true;
        self.status = self.t(Key::VoiceSetupChecking).into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(
                    async move { fetch_voicevox_catalog(&url).map_err(|error| error.to_string()) },
                )
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_connection(generation, result);
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_connection(&mut self, generation: u64, result: Result<VoicevoxCatalog, String>) {
        if generation != self.request_generation {
            return;
        }
        self.checking = false;
        match result {
            Ok(catalog) => {
                // A failed refresh or changed Engine must never silently replace a chosen
                // performer. Keep explicit IDs even when they are absent from the new list.
                if !self.styles_selected
                    && !self.advanced
                    && let Some((query, decode)) = catalog.initial_style_pair()
                {
                    self.select_style(query, true);
                    self.select_style(decode, false);
                }
                self.styles_selected = true;
                let selection = self.voicevox_setup().and_then(|setup| {
                    catalog
                        .validate_styles(&setup)
                        .map_err(|error| error.to_string())
                });
                self.status_failed = selection.is_err();
                self.status = match selection {
                    Ok(()) => messages::voicevox_engine_connected(self.language, &catalog.version),
                    Err(error) => error,
                };
                self.policy = Default::default();
                self.catalog = Some(catalog);
            }
            Err(error) => {
                self.catalog = None;
                self.status = messages::voicevox_connection_failed(self.language, &error);
                self.status_failed = true;
            }
        }
    }

    fn select_style(&mut self, style: &VoicevoxStyle, query: bool) {
        self.policy = Default::default();
        self.invalidate_request();
        self.styles_selected = true;
        if query {
            self.voicevox.query = TextField::new(style.id.to_string());
        } else {
            self.voicevox.decode = TextField::new(style.id.to_string());
            self.voicevox.style = TextField::new(style.label());
        }
    }

    fn invalidate_request(&mut self) {
        self.request_generation = self.request_generation.wrapping_add(1);
        self.checking = false;
        self.status.clear();
        self.status_failed = false;
    }

    fn save_voicevox(&mut self, cx: &mut Context<Self>) {
        self.invalidate_request();
        if self.catalog.is_none() && !self.advanced {
            self.status = self.t(Key::VoiceSetupChooseSingers).into();
            self.status_failed = true;
            cx.notify();
            return;
        }
        let result = self
            .voicevox_setup()
            .map_err(|error| error.to_string())
            .and_then(|setup| {
                if let Some(catalog) = &self.catalog {
                    catalog
                        .validate_styles(&setup)
                        .map_err(|error| error.to_string())?;
                    write_voicevox_connection_with_catalog(&setup, catalog)
                        .map_err(|error| error.to_string())
                } else {
                    write_voicevox_connection(&setup).map_err(|error| error.to_string())
                }
            });
        self.finish_save(result, None, cx);
    }

    fn save_diffsinger(&mut self, cx: &mut Context<Self>) {
        self.invalidate_request();
        let (result, root) = match self.diffsinger_setup() {
            Ok(setup) => {
                let root = setup.folder.parent().map(PathBuf::from);
                (
                    write_diffsinger_config(&setup).map_err(|error| error.to_string()),
                    root,
                )
            }
            Err(error) => (Err(error), None),
        };
        self.finish_save(result, root, cx);
    }

    fn finish_save(
        &mut self,
        result: Result<PathBuf, String>,
        voice_root: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.status_failed = result.is_err();
        self.status = match result {
            Ok(path) => {
                let _ = self.app.update(cx, |app, cx| {
                    if let Some(root) = voice_root
                        && !app.settings.voice_paths.contains(&root)
                    {
                        app.settings.voice_paths.push(root);
                        if let Err(error) = app.save_settings() {
                            log::warn!("could not save the voice folder: {error}");
                        }
                    }
                    app.singer_configuration_changed(&path, cx);
                    cx.notify();
                });
                messages::voice_setup_saved(self.language, path.display().to_string())
            }
            Err(error) => error,
        };
        cx.notify();
    }

    fn on_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            window.remove_window();
            return true;
        }
        if self.saving {
            return true;
        }
        let modifiers = event.keystroke.modifiers;
        let tab_navigation = key == "tab"
            && (!modifiers.modified() || (modifiers.shift && modifiers.number_of_modifiers() == 1));
        if tab_navigation {
            self.step_focus(modifiers.shift, window, cx);
            return true;
        }
        false
    }

    /// Tab or Shift-Tab: the next control in the window's tab order, fields and buttons alike.
    /// Bound as the application's pane step and as Atelier's focus step, whichever the keymap
    /// matches first, so both land here.
    fn step_focus(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        if backwards {
            crate::ui::text_input::focus_prev(window, cx);
        } else {
            window.focus_next();
        }
        // Arriving in a field by keyboard selects what it holds, ready to be typed over.
        if let Some(&field) = self
            .visible_fields()
            .iter()
            .find(|field| self.input_for(**field).is_focused(window))
        {
            self.active = field;
            self.input_for(field).select_all(cx);
        }
        cx.notify();
    }

    /// Return in a LeapSinger field registers the voice, as its Save button does.
    fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.saving && self.tab == VoiceSetupTab::LeapSinger {
            self.save_leapsinger(cx);
        }
    }
}

impl VoiceSetupWindow {
    fn text_changed(&mut self) {
        self.invalidate_request();
        if matches!(
            self.active,
            Field::VoicevoxStyle | Field::VoicevoxQuery | Field::VoicevoxDecode
        ) {
            self.styles_selected = true;
        }
        if self.active == Field::VoicevoxUrl {
            self.catalog = None;
        }
    }
}

impl Render for VoiceSetupWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.visible_fields().contains(&self.active) {
            self.active = self.visible_fields()[0];
        }
        if std::mem::take(&mut self.refocus) || !self.focus.contains_focused(window, cx) {
            window.focus(self.input_for(self.active).focus_handle());
        }
        let theme = self.theme.clone();
        let titlebar = titlebar::bar(
            window,
            &theme,
            titlebar::Parts::new("voice-setup-title", self.t(Key::VoiceSetupTitle)),
            titlebar::controls(window, &theme, |_, window, _| {
                window.remove_window();
            }),
        );
        let body = match self.tab {
            VoiceSetupTab::Voicevox => self.render_voicevox(cx),
            VoiceSetupTab::DiffSinger => self.render_diffsinger(cx),
            VoiceSetupTab::LeapSinger => self.render_leapsinger(cx),
        };
        let header = self.render_page_header();
        div()
            .id("voice-setup-root")
            .relative()
            .key_context("AurisVoiceSetup")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.atelier.window_fill())
            .text_color(theme.text)
            .font(theme.font.clone())
            .text_sm()
            .on_action(cx.listener(|this, _: &atelier::SubmitText, _, cx| this.submit(cx)))
            .on_action(cx.listener(|this, _: &atelier::FocusNext, window, cx| {
                this.step_focus(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &atelier::FocusPrevious, window, cx| {
                this.step_focus(true, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &crate::actions::FocusNextPane, window, cx| {
                    this.step_focus(false, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::actions::FocusPreviousPane, window, cx| {
                    this.step_focus(true, window, cx)
                }),
            )
            .on_action(cx.listener(|_, _: &atelier::CancelText, window, _| {
                window.remove_window();
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.on_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(titlebar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_nav(window, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .bg(theme.surface)
                            .child(
                                div()
                                    .id("voice-setup-scroll")
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .px(theme.atelier.spacing.xl)
                                    .py(theme.atelier.spacing.lg)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .w_full()
                                            .max_w(theme.atelier.density.form_width)
                                            .min_w_0()
                                            .flex_shrink_0()
                                            .child(header)
                                            .children(match self.tab {
                                                VoiceSetupTab::DiffSinger => self
                                                    .diff_documents
                                                    .as_ref()
                                                    .filter(|bank| {
                                                        bank.matches(std::path::Path::new(
                                                            self.diffsinger.folder.content().trim(),
                                                        ))
                                                    })
                                                    .map(|bank| {
                                                        bank.panel(
                                                            self.language,
                                                            |view| view.diff_documents.as_mut(),
                                                            cx,
                                                        )
                                                    }),
                                                VoiceSetupTab::LeapSinger => self
                                                    .leap_documents
                                                    .as_ref()
                                                    .filter(|bank| {
                                                        std::path::Path::new(
                                                            self.leapsinger.entry.content().trim(),
                                                        )
                                                        .parent()
                                                        .is_some_and(|folder| bank.matches(folder))
                                                    })
                                                    .map(|bank| {
                                                        bank.panel(
                                                            self.language,
                                                            |view| view.leap_documents.as_mut(),
                                                            cx,
                                                        )
                                                    }),
                                                VoiceSetupTab::Voicevox => None,
                                            })
                                            .child(body),
                                    ),
                            )
                            .child(self.render_actions(cx))
                            .child(
                                div()
                                    .id("voice-setup-status")
                                    .debug_selector(|| "voice-setup-status".into())
                                    .h(theme.atelier.density.status_bar)
                                    .flex_shrink_0()
                                    .px(theme.atelier.spacing.xl)
                                    .border_t_1()
                                    .border_color(theme.border_subtle)
                                    .child(StatusBar::new().message(self.status.clone())),
                            ),
                    ),
            )
            .children(titlebar::resize_handles(window))
    }
}

/// A field's name, above the field.
fn field_label(text: &str, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .text_size(theme.atelier.typography.size_sm)
        .font_weight(theme.atelier.typography.label_weight)
        .text_color(theme.text_muted)
        .child(text.to_string())
}

/// The heading of a group of fields on a page.
fn group_title(text: &str, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .pt(theme.atelier.spacing.sm)
        .text_size(theme.atelier.typography.size_md)
        .font_weight(theme.atelier.typography.heading_weight)
        .text_color(theme.text)
        .child(text.to_string())
}

/// Explanatory text under a group.
fn note(text: &str, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .text_size(theme.atelier.typography.size_sm)
        .text_color(theme.text_muted)
        .child(text.to_string())
}

impl AurisApp {
    /// Opens the external singing-backend setup window on `tab`.
    pub(crate) fn open_voice_setup(&mut self, tab: VoiceSetupTab, cx: &mut Context<Self>) {
        if let Some(handle) = self.voice_setup_window
            && handle
                .update(cx, |view, window, cx| {
                    if view.saving {
                        window.activate_window();
                        return;
                    }
                    view.invalidate_request();
                    view.tab = tab;
                    view.active = Field::first(tab);
                    window.activate_window();
                    cx.notify();
                })
                .is_ok()
        {
            return;
        }
        let app = cx.entity().downgrade();
        let theme = self.theme.clone();
        let language = self.language();
        let bounds = Bounds::centered(None, size(px(820.0), px(660.0)), cx);
        let opened: Result<WindowHandle<VoiceSetupWindow>, _> = crate::native_window::open(
            cx,
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(480.0), px(360.0))),
                focus: true,
                ..titlebar::options(self.t(Key::VoiceSetupTitle))
            },
            |_, cx| cx.new(|cx| VoiceSetupWindow::new(app, theme, language, tab, cx)),
        );
        match opened {
            Ok(handle) => self.voice_setup_window = Some(handle),
            Err(error) => self.set_status(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    /// The field whose input holds the keyboard, if any does.
    fn focused_field(this: &VoiceSetupWindow, window: &Window) -> Option<Field> {
        Field::ALL
            .into_iter()
            .find(|field| this.input_for(*field).is_focused(window))
    }

    /// Where the query-style input's selection stands.
    fn query_selection(this: &VoiceSetupWindow, cx: &App) -> std::ops::Range<usize> {
        this.input_for(Field::VoicevoxQuery)
            .input()
            .read(cx)
            .buffer()
            .selection()
    }

    fn leap_bank() -> (tempfile::TempDir, LeapSingerSetup) {
        let folder = tempfile::tempdir().unwrap();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../auris-singer/tests/fixtures/leapsinger");
        for file in ["diffsinger_speaker.onnx", "vocoder.onnx", "ja.phonemes"] {
            std::fs::copy(fixtures.join(file), folder.path().join(file)).unwrap();
        }
        let mut setup = LeapSingerSetup::default();
        setup.path = folder.path().join("singer.leapsinger.json");
        setup.manifest.acoustic = "diffsinger_speaker.onnx".into();
        setup.manifest.vocoder = "vocoder.onnx".into();
        setup.manifest.variant = auris_session::LeapSingerVariant::Diffsinger;
        setup.manifest.speakers = vec![
            auris_session::LeapSingerSpeaker {
                name: "First".into(),
                embedding: vec![1.0, 2.0],
            },
            auris_session::LeapSingerSpeaker {
                name: "Second".into(),
                embedding: vec![4.0, 5.0],
            },
        ];
        (folder, setup)
    }

    #[gpui::test]
    fn a_leapsinger_voice_is_checked_registered_and_edited_with_its_speakers_intact(
        cx: &mut TestAppContext,
    ) {
        let (folder, setup) = leap_bank();
        let path = setup.path.clone();
        let speakers = setup.manifest.speakers.clone();
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::LeapSinger, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        handle
            .update(cx, |this, _, cx| {
                this.finish_leapsinger_open(Ok(setup));
                cx.notify();
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        cx.run_until_parked();
        crate::harness::click("leap-check", cx);
        cx.run_until_parked();
        handle
            .update(cx, |this, _, _| {
                assert!(!this.checking);
                assert!(!this.status_failed, "{}", this.status);
                assert!(!this.status.is_empty());
            })
            .unwrap();
        assert!(!path.exists());
        assert_eq!(Field::LeapName as usize, 16);
        crate::harness::click("voice-setup-field-16", cx);
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("My LeapSinger");
        crate::harness::click("leap-save", cx);
        cx.run_until_parked();
        handle
            .update(cx, |this, _, _| {
                assert!(!this.saving);
                assert!(!this.status_failed, "{}", this.status);
            })
            .unwrap();
        let saved = read_leapsinger_setup(&path).unwrap();
        assert_eq!(saved.manifest.name, "My LeapSinger");
        assert_eq!(saved.manifest.speakers, speakers);
        app.update(cx, |this, _| {
            assert!(
                this.settings
                    .voice_paths
                    .contains(&folder.path().to_path_buf())
            );
            assert!(
                this.voice_list()
                    .contains(&auris_session::ShelfVoice::voice(
                        "My LeapSinger",
                        path.clone()
                    ))
            );
        });
        // The saved source snapshot allows a second edit without reopening the dialog.
        crate::harness::click("voice-setup-field-16", cx);
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("Renamed LeapSinger");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let saved = read_leapsinger_setup(&path).unwrap();
        assert_eq!(saved.manifest.name, "Renamed LeapSinger");
        assert_eq!(saved.manifest.speakers, speakers);
    }

    #[gpui::test]
    fn leapsinger_formats_keys_and_pending_checks_follow_the_current_input(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::LeapSinger, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        // Tall enough that the model choices below the file fields are on screen to click.
        cx.simulate_resize(size(px(820.0), px(1000.0)));
        cx.run_until_parked();
        crate::harness::click("leap-variant-1", cx);
        crate::harness::click("leap-hop-512", cx);
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.leapsinger_setup().manifest.hop_size, 512)
            })
            .unwrap();
        crate::harness::click("leap-variant-0", cx);
        crate::harness::click("leap-hop-512", cx);
        handle
            .update(cx, |this, window, _| {
                assert_eq!(this.leapsinger_setup().manifest.hop_size, 256);
                this.active = Field::LeapEntry;
                window.focus(this.input_for(Field::LeapEntry).focus_handle());
            })
            .unwrap();
        cx.simulate_keystrokes("tab");
        handle
            .update(cx, |this, _, _| assert_eq!(this.active, Field::LeapName))
            .unwrap();
        let generation = handle
            .update(cx, |this, _, _| {
                this.checking = true;
                this.request_generation
            })
            .unwrap();
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("New name");
        handle
            .update(cx, |this, _, cx| {
                this.finish_leapsinger_check(generation, Err("obsolete check failed".into()));
                assert!(!this.checking);
                assert!(!this.status_failed);
                assert!(this.status.is_empty());
                this.saving = true;
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_input("Cannot edit during save");
        crate::harness::click("voice-tab-voicevox", cx);
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.tab, VoiceSetupTab::LeapSinger);
                assert_eq!(this.leapsinger.name.content(), "New name");
            })
            .unwrap();
    }

    fn catalog() -> VoicevoxCatalog {
        let style = |id, singer: &str, name: &str| VoicevoxStyle {
            id,
            singer: singer.into(),
            name: name.into(),
        };
        VoicevoxCatalog {
            version: "0.25.0".into(),
            query: vec![style(71, "Alpha", "Guide"), style(72, "Teacher", "Guide")],
            decode: vec![
                style(81, "Alpha", "Normal"),
                style(82, "Setup test singer", "Soft"),
            ],
        }
    }

    #[gpui::test]
    fn named_singing_styles_save_the_advertised_ids_without_typing_numbers(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::Voicevox, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        handle
            .update(cx, |this, _, cx| {
                this.finish_connection(this.request_generation, Ok(catalog()));
                assert_eq!(
                    this.voicevox_setup().unwrap().decode_style_id,
                    81,
                    "prefer the query singer's matching voice"
                );
                cx.notify();
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        cx.simulate_resize(size(px(820.0), px(760.0)));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("voice-setup-field-3").is_none(),
            "numeric IDs belong to Advanced"
        );
        assert!(
            cx.debug_bounds("voicevox-choose-engine").is_none(),
            "Engine executable selection lives in Settings -> Singing"
        );
        crate::harness::click("voicevox-query-options-72", cx);
        crate::harness::click("voicevox-decode-options-82", cx);
        handle
            .update(cx, |this, _, _| {
                let setup = this.voicevox_setup().unwrap();
                assert_eq!(setup.query_style_id, 72);
                assert_eq!(setup.decode_style_id, 82);
                assert_eq!(
                    setup.name, "VOICEVOX",
                    "choosing a default singing voice keeps the connection name"
                );
                assert_eq!(setup.style_name, "Setup test singer / Soft");
            })
            .unwrap();
        // Use a dedicated test connection name so saving never touches a real VOICEVOX.voicevox.json.
        crate::harness::click("voice-setup-field-0", cx);
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("Setup test connection");
        cx.simulate_resize(size(px(480.0), px(360.0)));
        cx.run_until_parked();
        let save = cx
            .debug_bounds("voicevox-save")
            .expect("the save action remains visible");
        assert!(save.left() >= px(0.0) && save.right() <= px(480.0));
        assert!(save.top() >= px(0.0) && save.bottom() <= px(360.0));
        crate::harness::click("voicevox-save", cx);
        handle
            .update(cx, |this, _, _| {
                assert!(!this.status_failed, "{}", this.status)
            })
            .unwrap();
        let path = auris_session::config_dir()
            .join("Voices")
            .join("Setup test connection.voicevox.json");
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["format_version"], 1);
        assert_eq!(saved["styles"][0]["query_style_id"], 72);
        assert_eq!(saved["styles"][0]["decode_style_id"], 82);
        std::fs::remove_file(path).unwrap();
    }

    #[gpui::test]
    fn single_teacher_engine_hides_query_picker_until_advanced_is_opened(cx: &mut TestAppContext) {
        let single_teacher = VoicevoxCatalog {
            version: "0.26.2".into(),
            query: vec![VoicevoxStyle {
                id: 6000,
                singer: "波音リツ".into(),
                name: "ノーマル".into(),
            }],
            decode: vec![
                VoicevoxStyle {
                    id: 3002,
                    singer: "四国めたん".into(),
                    name: "ノーマル".into(),
                },
                VoicevoxStyle {
                    id: 3003,
                    singer: "ずんだもん".into(),
                    name: "ノーマル".into(),
                },
            ],
        };
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::Voicevox, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        handle
            .update(cx, |this, _, cx| {
                this.finish_connection(this.request_generation, Ok(single_teacher));
                cx.notify();
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        cx.simulate_resize(size(px(820.0), px(900.0)));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("voicevox-decode-options-3002").is_some(),
            "the default singing voice list is shown"
        );
        assert!(
            cx.debug_bounds("voicevox-query-options-6000").is_none(),
            "a lone singing teacher needs no choice in the basic section"
        );
        crate::harness::click("voicevox-decode-options-3003", cx);
        handle
            .update(cx, |this, _, _| {
                let setup = this.voicevox_setup().unwrap();
                assert_eq!(setup.name, "VOICEVOX");
                assert_eq!(setup.query_style_id, 6000);
                assert_eq!(setup.decode_style_id, 3003);
                assert_eq!(setup.style_name, "ずんだもん / ノーマル");
            })
            .unwrap();
        crate::harness::click("voicevox-advanced", cx);
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("voicevox-query-options-6000").is_some(),
            "Advanced reveals the singing teacher style for inspection"
        );
    }

    #[gpui::test]
    fn editing_fields_discards_stale_connection_success_and_failure(cx: &mut TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::Voicevox, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        for (field, text, result) in [
            (
                "voice-setup-field-1",
                "http://new-engine.invalid:50021",
                Ok(catalog()),
            ),
            (
                "voice-setup-field-0",
                "My renamed voice",
                Err("old connection failed".into()),
            ),
        ] {
            let generation = handle
                .update(cx, |this, _, cx| {
                    this.checking = true;
                    this.status = this.t(Key::VoiceSetupChecking).into();
                    cx.notify();
                    this.request_generation
                })
                .unwrap();
            cx.run_until_parked();
            crate::harness::click(field, cx);
            cx.simulate_keystrokes("secondary-a");
            cx.simulate_input(text);
            handle
                .update(cx, |this, _, _| {
                    assert!(
                        !this.checking,
                        "an edit ends the obsolete checking indication"
                    );
                    assert!(this.status.is_empty());
                    this.finish_connection(generation, result);
                    assert!(
                        this.catalog.is_none(),
                        "a reply for the old input must not choose a voice"
                    );
                    assert!(
                        this.status.is_empty(),
                        "a reply for old input must not replace the current status"
                    );
                    assert!(!this.status_failed);
                    assert_eq!(this.field_for(this.active).content(), text);
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn refreshing_singers_preserves_the_chosen_performer_after_failure(cx: &mut TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::Voicevox, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        handle
            .update(cx, |this, _, cx| {
                this.finish_connection(this.request_generation, Ok(catalog()));
                cx.notify();
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        cx.simulate_resize(size(px(820.0), px(900.0)));
        cx.run_until_parked();
        crate::harness::click("voicevox-query-options-72", cx);
        crate::harness::click("voicevox-decode-options-82", cx);
        handle
            .update(cx, |this, _, cx| {
                let chosen = this.voicevox_setup().unwrap();
                this.finish_connection(
                    this.request_generation,
                    Err("Engine is temporarily unavailable".into()),
                );
                assert!(this.status_failed);
                assert!(this.catalog.is_none());
                this.finish_connection(this.request_generation, Ok(catalog()));
                assert!(!this.status_failed, "{}", this.status);
                assert_eq!(this.voicevox_setup().unwrap(), chosen);

                let mut changed = catalog();
                changed.decode.retain(|style| style.id != 82);
                this.finish_connection(this.request_generation, Ok(changed));
                assert!(this.status_failed, "a missing performer needs correction");
                assert_eq!(this.voicevox_setup().unwrap(), chosen);
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
        crate::harness::click("voicevox-save", cx);
        handle
            .update(cx, |this, _, _| {
                assert!(this.status_failed, "a missing performer cannot be saved");
                assert_eq!(this.voicevox_setup().unwrap().decode_style_id, 82);
            })
            .unwrap();
    }

    #[gpui::test]
    fn fetching_singers_and_saving_do_not_replace_an_unfinished_style_id(cx: &mut TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::Voicevox, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        cx.simulate_resize(size(px(820.0), px(900.0)));
        cx.run_until_parked();
        crate::harness::click("voicevox-advanced", cx);
        crate::harness::click("voice-setup-field-3", cx);
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("72x");
        cx.simulate_keystrokes("shift-left");
        let selection = handle
            .update(cx, |this, _, cx| query_selection(this, cx))
            .unwrap();
        crate::harness::click("voicevox-advanced", cx);
        handle
            .update(cx, |this, _, cx| {
                this.finish_connection(this.request_generation, Ok(catalog()));
                assert!(this.status_failed);
                assert_eq!(this.voicevox.query.content(), "72x");
                assert_eq!(query_selection(this, cx), selection);
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
        crate::harness::click("voicevox-save", cx);
        handle
            .update(cx, |this, _, cx| {
                assert!(this.status_failed);
                assert_eq!(this.voicevox.query.content(), "72x");
                assert_eq!(query_selection(this, cx), selection);
            })
            .unwrap();
    }

    #[gpui::test]
    fn advanced_fields_scroll_but_actions_stay_reachable_on_every_tab(cx: &mut TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::Voicevox, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        cx.simulate_resize(size(px(480.0), px(320.0)));
        cx.run_until_parked();
        let title = cx.debug_bounds("voice-setup-title").unwrap();
        for id in [
            "voice-tab-voicevox",
            "voice-tab-diffsinger",
            "voice-tab-leapsinger",
        ] {
            let tab = cx.debug_bounds(id).unwrap();
            assert!(tab.top() >= title.bottom());
            assert!(tab.left() >= px(0.0) && tab.right() <= px(480.0));
        }
        crate::harness::click("voicevox-advanced", cx);
        cx.run_until_parked();
        for action in ["voicevox-check", "voicevox-save"] {
            let bounds = cx.debug_bounds(action).unwrap();
            assert!(bounds.bottom() <= px(320.0) && bounds.right() <= px(480.0));
        }
        let status = cx
            .debug_bounds("voice-setup-status")
            .expect("the status bar remains attached to the window footer");
        assert!(status.bottom() <= px(320.0));
        assert!(status.left() >= px(0.0) && status.right() <= px(480.0));
        crate::harness::click("voice-tab-diffsinger", cx);
        cx.run_until_parked();
        for action in ["diff-choose-folder", "diff-save"] {
            let bounds = cx.debug_bounds(action).unwrap();
            assert!(bounds.bottom() <= px(320.0) && bounds.right() <= px(480.0));
        }
        crate::harness::click("voice-tab-leapsinger", cx);
        cx.run_until_parked();
        for action in [
            "leap-choose-folder",
            "leap-open-entry",
            "leap-check",
            "leap-save",
        ] {
            let bounds = cx.debug_bounds(action).unwrap();
            assert!(bounds.bottom() <= px(320.0) && bounds.right() <= px(480.0));
        }
        for language in [Language::English, Language::Japanese] {
            handle
                .update(cx, |this, _, cx| {
                    this.language = language;
                    cx.notify();
                })
                .unwrap();
            cx.run_until_parked();
            for action in ["voice-tab-leapsinger", "leap-check", "leap-save"] {
                let bounds = cx.debug_bounds(action).unwrap();
                assert!(bounds.bottom() <= px(320.0) && bounds.right() <= px(480.0));
            }
        }
        crate::harness::click("voice-tab-voicevox", cx);
        cx.run_until_parked();
        crate::harness::click("voicevox-advanced", cx);
        handle
            .update(cx, |this, window, _| {
                this.active = Field::VoicevoxName;
                window.focus(this.input_for(Field::VoicevoxName).focus_handle());
            })
            .unwrap();
        cx.simulate_keystrokes("tab");
        handle
            .update(cx, |this, _, _| {
                assert_eq!(
                    this.active,
                    Field::VoicevoxUrl,
                    "Tab skips the now-hidden numeric fields"
                )
            })
            .unwrap();
        cx.simulate_keystrokes("tab");
        handle
            .update(cx, |this, window, _| {
                assert_eq!(
                    focused_field(this, window),
                    None,
                    "the last visible field enters the child-control tab order"
                )
            })
            .unwrap();
    }

    #[gpui::test]
    fn repaint_does_not_take_focus_back_from_a_child_control(cx: &mut TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::Voicevox, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        cx.run_until_parked();
        let child = handle
            .update(cx, |this, window, cx| {
                window.focus(this.input_for(Field::VoicevoxUrl).focus_handle());
                window.focus_next();
                assert!(this.focus.contains_focused(window, cx));
                assert_eq!(focused_field(this, window), None);
                cx.notify();
                window.focused(cx)
            })
            .unwrap();
        cx.run_until_parked();
        handle
            .update(cx, |this, window, cx| {
                assert_eq!(
                    window.focused(cx),
                    child,
                    "rendering must preserve the focused child"
                );
                assert_eq!(focused_field(this, window), None);
            })
            .unwrap();
    }

    #[gpui::test]
    fn tab_runs_through_every_field_and_child_and_wraps_both_ways(cx: &mut TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::Voicevox, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        cx.run_until_parked();
        handle
            .update(cx, |this, window, _| {
                this.active = Field::VoicevoxUrl;
                window.focus(this.input_for(Field::VoicevoxUrl).focus_handle());
            })
            .unwrap();

        let name = handle
            .read_with(cx, |this, _| {
                this.input_for(Field::VoicevoxName).focus_handle().clone()
            })
            .unwrap();
        let mut children = Vec::new();
        for _ in 0..32 {
            cx.simulate_keystrokes("tab");
            let focused = handle
                .update(cx, |this, window, cx| {
                    assert!(this.focus.contains_focused(window, cx));
                    window.focused(cx).expect("the voice window keeps focus")
                })
                .unwrap();
            if focused == name {
                break;
            }
            assert!(
                !children.contains(&focused),
                "child focus must not loop before returning to the first field"
            );
            children.push(focused);
        }
        handle
            .update(cx, |this, window, cx| {
                assert_eq!(
                    focused_field(this, window),
                    Some(Field::VoicevoxName),
                    "the final child wraps forward to the first field"
                );
                assert_eq!(this.active, Field::VoicevoxName);
                let input = this.input_for(Field::VoicevoxName).input().read(cx);
                assert_eq!(
                    input.buffer().selection(),
                    0..input.text().len(),
                    "arriving by Tab selects the field's text"
                );
            })
            .unwrap();
        assert!(
            children.len() >= 7,
            "all visible command buttons are visited"
        );

        cx.simulate_keystrokes("shift-tab");
        handle
            .update(cx, |this, window, cx| {
                assert_eq!(focused_field(this, window), None);
                assert_eq!(window.focused(cx).as_ref(), children.last());
            })
            .unwrap();
        cx.simulate_keystrokes("tab tab");
        handle
            .update(cx, |this, window, _| {
                assert_eq!(focused_field(this, window), Some(Field::VoicevoxUrl));
            })
            .unwrap();
        cx.simulate_keystrokes("shift-tab");
        handle
            .update(cx, |this, window, _| {
                assert_eq!(
                    focused_field(this, window),
                    Some(Field::VoicevoxName),
                    "Shift-Tab steps from one field back to the one before it"
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn voice_connection_fields_accept_clipboard_shortcuts(cx: &mut TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::Voicevox, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.voice_setup_window.unwrap());
        let cx = &mut gpui::VisualTestContext::from_window(handle.into(), cx);
        crate::harness::click("voice-setup-field-1", cx);
        cx.update(|_, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                "http://voice.invalid:50021".into(),
            ));
        });
        cx.simulate_keystrokes("secondary-a secondary-v");
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.active, Field::VoicevoxUrl);
                assert_eq!(this.voicevox.url.content(), "http://voice.invalid:50021");
            })
            .unwrap();
        cx.simulate_keystrokes("secondary-a secondary-c secondary-x");
        handle
            .update(cx, |this, _, _| assert_eq!(this.voicevox.url.content(), ""))
            .unwrap();
        cx.update(|_, cx| {
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("http://voice.invalid:50021")
            );
        });
        cx.simulate_keystrokes("secondary-v");
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.voicevox.url.content(), "http://voice.invalid:50021");
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_setup_window_opens_on_the_requested_backend(cx: &mut TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::Voicevox, cx)
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| {
            this.voice_setup_window.expect("the setup window opened")
        });
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.tab, VoiceSetupTab::Voicevox);
                let setup = this.voicevox_setup().expect("the defaults are valid");
                assert_eq!(setup.url, "http://127.0.0.1:50021");
                assert_eq!(setup.query_style_id, 6000);
                assert_eq!(setup.decode_style_id, 3001);
            })
            .unwrap();

        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::DiffSinger, cx)
        });
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.tab, VoiceSetupTab::DiffSinger);
                assert_eq!(this.active, Field::DiffFolder);
            })
            .unwrap();
        app.update(cx, |this, cx| {
            this.open_voice_setup(VoiceSetupTab::LeapSinger, cx)
        });
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.tab, VoiceSetupTab::LeapSinger);
                assert_eq!(this.active, Field::LeapEntry);
            })
            .unwrap();
    }
}
