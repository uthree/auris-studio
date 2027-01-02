use crate::gpui_roll::{palette, ui_language};
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/drum_map_label.rs"]
mod drum_map_label;
#[path = "../../auris-gpui/src/ui/prism_fx.rs"]
mod prism_fx;
#[path = "../../auris-gpui/src/ui/prism_matrix.rs"]
mod prism_matrix;
#[path = "gpui_wavetable.rs"]
mod wavetable;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PrismPage {
    Main,
    Parameters,
    Matrix,
    Effects,
    Wavetable,
    Lfo,
}
#[path = "../../auris-gpui/src/track_sound.rs"]
mod track_sound;
use auris_i18n::{Key, messages};
use auris_session::prelude::{ParamDescriptor, ParamTarget, Ticks};

use crate::{
    editor::{BatchClipEdit, ClipAction, ClipRow, Editor, TrackSwitch},
    gpui::{
        AnyElement, Context, Div, ElementId, FocusHandle, PathBuilder, Pixels, Rgba,
        ScrollStrategy, Stateful, UniformListScrollHandle, Window, canvas, div, point, prelude::*,
        px, relative, rgb, uniform_list,
    },
};

use super::{
    PianoRoll, button,
    mixer::{effect_catalog, effect_chain, effect_editor, mixer_controls},
    param_widget::{
        self, ParamAction, ParamControl, SliderLook, control_for, slider_face_with_scale,
        slider_fill_for,
    },
    picker_label::bounded_picker_label,
    pointer_input::{Pointer, pointer_input},
    sfx_designer_ui::{SFX_ID, designer_row},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    Roll,
    Arrangement,
    #[cfg(target_os = "android")]
    AudioClip,
    Automation,
    Timing,
    Harmony,
    Part,
    Tracks,
    History,
    Problems,
    #[cfg(target_os = "android")]
    TrackColor,
    Layer,
    Sound,
    #[cfg(target_os = "android")]
    TimbreMap,
    SoundFonts,
    Parameters,
    Performance,
    AddTechnique,
    StrumClock,
    UpstrokeCount,
    EnsembleGroup,
    GhostTarget,
    GhostPattern,
    PerformancePresets,
    #[cfg(target_os = "android")]
    SavePerformance,
    #[cfg(target_os = "android")]
    DeletePerformance,
    Mixer,
    #[cfg(target_os = "android")]
    SignalFlow,
    #[cfg(target_os = "android")]
    Routing,
    Effects,
    EffectCatalog,
    EffectParameters,
    #[cfg(target_os = "android")]
    EffectSidechain,
    #[cfg(target_os = "android")]
    DrumLanes,
    #[cfg(target_os = "android")]
    Recording,
    #[cfg(target_os = "android")]
    Midi,
    #[cfg(target_os = "android")]
    Agent,
    #[cfg(target_os = "android")]
    Analysis,
}

impl Panel {
    fn performance_detail(self) -> bool {
        matches!(
            self,
            Self::AddTechnique
                | Self::StrumClock
                | Self::UpstrokeCount
                | Self::EnsembleGroup
                | Self::GhostPattern
                | Self::GhostTarget
        )
    }

    fn keeps_inspector_position(self, next: Self) -> bool {
        (self == Self::Performance && next.performance_detail())
            || (next == Self::Performance && self.performance_detail())
    }

    pub(super) const ALL: [Self; 5] = [
        Self::Roll,
        Self::Tracks,
        Self::Sound,
        Self::Parameters,
        Self::Mixer,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Roll => auris_i18n::Key::MobileRoll.get(ui_language()),
            Self::Arrangement => auris_i18n::Key::MenuArrangement.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::AudioClip => auris_i18n::Key::InspectorClip.get(ui_language()),
            Self::Automation => auris_i18n::Key::HistoryAutomation.get(ui_language()),
            Self::Timing => auris_i18n::Key::MobileTiming.get(ui_language()),
            Self::Harmony => auris_i18n::Key::MenuHarmony.get(ui_language()),
            Self::Part => auris_i18n::Key::PartHeading.get(ui_language()),
            Self::Tracks => auris_i18n::Key::HistoryTracks.get(ui_language()),
            Self::Problems => auris_i18n::Key::ProblemsTab.get(ui_language()),
            Self::History => auris_i18n::Key::HistoryPanel.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::TrackColor => auris_i18n::Key::MenuTrackColor.get(ui_language()),
            Self::Layer => auris_i18n::Key::InspectorLayer.get(ui_language()),
            Self::Sound => auris_i18n::Key::InspectorSound.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::TimbreMap => auris_i18n::Key::TimbreMap.get(ui_language()),
            Self::SoundFonts => "SoundFonts",
            #[cfg(target_os = "android")]
            Self::SavePerformance => auris_i18n::Key::PerformPresetSave.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::DeletePerformance => auris_i18n::Key::PerformPresetDelete.get(ui_language()),
            Self::AddTechnique => auris_i18n::Key::PerformAddTechniqueMenu.get(ui_language()),
            Self::StrumClock => auris_i18n::Key::PerformStrumClock.get(ui_language()),
            Self::UpstrokeCount => auris_i18n::Key::PerformStrumUpNotes.get(ui_language()),
            Self::EnsembleGroup => auris_i18n::Key::PerformEnsembleGroup.get(ui_language()),
            Self::GhostTarget => auris_i18n::Key::PerformGhostTarget.get(ui_language()),
            Self::GhostPattern => auris_i18n::Key::PerformGhostPattern.get(ui_language()),
            Self::Performance => auris_i18n::Key::PerformHeading.get(ui_language()),
            Self::PerformancePresets => auris_i18n::Key::PerformPresetMenu.get(ui_language()),
            Self::Parameters => auris_i18n::Key::MobileParameters.get(ui_language()),
            Self::Mixer => auris_i18n::Key::Mixer.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::SignalFlow => auris_i18n::Key::MixerGraph.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::Routing => auris_i18n::Key::MenuRouteTo.get(ui_language()),
            Self::Effects => auris_i18n::Key::Effects.get(ui_language()),
            Self::EffectCatalog => auris_i18n::Key::MenuAddEffect.get(ui_language()),
            Self::EffectParameters => auris_i18n::Key::MobileEffectParameters.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::EffectSidechain => auris_i18n::Key::MenuSidechain.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::DrumLanes => auris_i18n::Key::MobileDrumLanes.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::Recording => auris_i18n::Key::CmdRecord.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::Midi => "MIDI",
            #[cfg(target_os = "android")]
            Self::Agent => auris_i18n::Key::AgentPanel.get(ui_language()),
            #[cfg(target_os = "android")]
            Self::Analysis => auris_i18n::Key::GroupAnalysis.get(ui_language()),
        }
    }
}

fn preset_button(
    id: impl Into<ElementId>,
    label: impl Into<crate::gpui::SharedString>,
) -> Stateful<Div> {
    let label: crate::gpui::SharedString = label.into();
    super::button_frame(id)
        .w_full()
        .h_auto()
        .min_h(px(44.))
        .flex_shrink_0()
        .rounded_lg()
        .py(px(6.))
        .child(div().flex_1().min_w_0().whitespace_normal().child(label))
}

#[cfg(target_os = "android")]
fn manage_performance(editor: &Editor, panel: Panel, cx: &Context<PianoRoll>) -> Div {
    use auris_i18n::Key;
    use auris_session::prelude::PresetFamily;
    let lang = ui_language();
    let mut menu = div().flex().flex_col().gap_2().child(
        preset_button("manage-presets-back", Panel::PerformancePresets.label())
            .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::PerformancePresets, cx))),
    );
    if panel == Panel::DeletePerformance {
        menu = menu.child(Key::PerformPresetDeleteMenu.get(lang));
        for (index, item) in editor
            .session()
            .performance_presets()
            .into_iter()
            .filter(|p| !p.builtin)
            .enumerate()
        {
            let name = item.preset.name;
            menu = menu.child(
                preset_button(
                    ("forget-performance", index),
                    format!("{} · {name}", Key::MenuDelete.get(lang)),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(|editor| editor.forget_performance(&name), cx);
                    if view.message.is_none() {
                        view.show_panel(Panel::PerformancePresets, cx);
                    }
                })),
            );
        }
        return menu;
    }
    let Some(clip) = editor.roll_clip() else {
        return menu;
    };
    menu = menu.child(Key::PerformPresetSaveFamily.get(lang));
    let suggested = super::preset_picker::suggested_family(editor.session(), clip);
    for (index, family) in PresetFamily::ALL.into_iter().enumerate() {
        menu = menu.child(
            preset_button(
                ("keep-performance", index),
                super::preset_picker::family_key(family).get(lang),
            )
            .when(family == suggested, |row| row.bg(rgb(palette().selected)))
            .on_click(cx.listener(move |view, _, _, cx| {
                let Ok(editor) = &view.editor else { return };
                let document = editor.document().to_owned();
                let revision = editor.session().revision();
                view.request_text(
                    Key::PerformPresetName,
                    "",
                    move |view, name, cx| {
                        let Ok(editor) = &view.editor else { return };
                        if view.panel != Panel::SavePerformance
                            || editor.document() != document
                            || editor.roll_clip() != Some(clip)
                            || editor.session().revision() != revision
                        {
                            return;
                        }
                        view.edit(|editor| editor.keep_performance(clip, name, family), cx);
                        if view.message.is_none() {
                            view.show_panel(Panel::PerformancePresets, cx);
                        }
                    },
                    cx,
                );
            })),
        );
    }
    menu
}

fn performance_presets(editor: &Editor, cx: &Context<PianoRoll>) -> Div {
    use super::preset_picker::{family_key, label, matching};
    use auris_session::prelude::PresetFamily;
    let mut menu = div().flex().flex_col().gap_2().child(
        preset_button("presets-back", Panel::Parameters.label())
            .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Parameters, cx))),
    );
    let Some(clip) = editor.roll_clip() else {
        return menu;
    };
    let session = editor.session();
    let suggested = super::preset_picker::suggested_family(session, clip);
    let stack = session.clip_transforms(clip).unwrap_or_default();
    let current = matching(session, clip, &stack);
    let presets = session.performance_presets();
    #[cfg(target_os = "android")]
    {
        if !stack.is_empty() {
            menu = menu.child(
                preset_button("save-performance", Panel::SavePerformance.label()).on_click(
                    cx.listener(|view, _, _, cx| view.show_panel(Panel::SavePerformance, cx)),
                ),
            );
        }
        if presets.iter().any(|item| !item.builtin) {
            menu = menu.child(
                preset_button("delete-performance", Panel::DeletePerformance.label()).on_click(
                    cx.listener(|view, _, _, cx| view.show_panel(Panel::DeletePerformance, cx)),
                ),
            );
        }
    }
    let mut families = PresetFamily::ALL;
    families.sort_by_key(|family| *family != suggested);
    for family in families {
        let mut rows = presets
            .iter()
            .enumerate()
            .filter(|(_, item)| item.preset.family == family)
            .peekable();
        if rows.peek().is_none() {
            continue;
        }
        menu = menu.child(family_key(family).get(ui_language()));
        for (index, item) in rows {
            let name = item.preset.name.clone();
            let active = current
                .as_ref()
                .is_some_and(|held| held.preset.name == name);
            menu = menu.child(
                preset_button(("performance-preset", index), label(item, ui_language()))
                    .when(active, |row| row.bg(rgb(palette().selected)))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit(|editor| editor.apply_preset(clip, &name), cx);
                        if view.message.is_none() {
                            view.show_panel(Panel::Parameters, cx);
                        }
                    })),
            );
        }
    }
    menu
}

impl PianoRoll {
    #[cfg(target_os = "android")]
    pub(super) fn close_active_finder(&mut self) {
        match self.panel {
            Panel::Sound => self.close_voice_finder(),
            Panel::TimbreMap => self.close_timbre_finder(),
            _ => {}
        }
    }

    pub(super) fn show_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.arrangement.progression_at = None;
        self.arrangement.tuning_open = false;
        self.grid.cancel_paste();
        if self.panel != panel {
            self.split_clips_active = false;
            #[cfg(target_os = "android")]
            if self.panel == Panel::Recording {
                self.release_take_keys();
            }
            self.soundfonts.removing = None;
            if matches!(
                self.panel,
                Panel::Roll | Panel::Arrangement | Panel::Harmony
            ) {
                self.arrangement.chord_sweep = false;
                self.release_audition();
            }
            #[cfg(target_os = "android")]
            {
                self.arrangement.input_picker = None;
                self.pins = Default::default();
                self.midi.learning = None;
                self.drum_analysis.picker = None;
            }
            self.ignore_menu = None;
            if self.panel == Panel::History
                && let Ok(editor) = &mut self.editor
            {
                editor.end_version_audition();
            }
            #[cfg(target_os = "android")]
            {
                if self.panel == Panel::Agent {
                    self.close_workshop();
                    self.close_agent_file_preview();
                }
                self.watch_signal_flow(panel == Panel::SignalFlow);
                self.leave_graph_mixer_subpanel(panel);
                if matches!(self.panel, Panel::Arrangement | Panel::Tracks)
                    || (matches!(self.panel, Panel::Roll | Panel::Mixer) && self.split_arrangement)
                {
                    self.spectrograms.cancel_render();
                }
                if self.panel == Panel::TrackColor {
                    self.timbre_colours.cancel();
                }
                self.close_active_finder();
                self.curve_lane.cancel_drag();
                self.arrangement.cancel_structure_interaction();
            }
            self.arrangement.automation.cancel_drag();
            self.lane_page = None;
            #[cfg(target_os = "android")]
            {
                self.expanded_lane = None;
            }
            self.envelope_drag = None;
            // Detail lists have their own scroll state. Return to the edited row.
            if !self.panel.keeps_inspector_position(panel) {
                self.parameter_scroll = crate::gpui::ScrollHandle::new();
            }
            self.pad_list = None;
            self.pad_choke = None;
            self.sample_layers = None;
            self.layer_drag = None;
            self.parameter_preview = None;
            self.performance_preview = None;
            self.chain = Default::default();
            self.parameter_choice = None;
            self.part = super::part::PartState::default();
        }
        if panel != Panel::Parameters {
            self.prism_binding = None;
        }
        self.panel = panel;
        self.message = None;
        #[cfg(target_os = "android")]
        self.watch_music_route(cx);
        #[cfg(target_os = "android")]
        if panel == Panel::Agent {
            self.open_agent_history(cx);
        }
        cx.notify();
    }

    pub(super) fn controls(&mut self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(target_os = "android")]
        self.watch_music_route(cx);
        #[cfg(target_os = "android")]
        if self.panel == Panel::Sound
            && let Some(finder) = self.render_voice_finder(_window, cx)
        {
            return finder;
        }
        if self.panel == Panel::Problems {
            return self.render_problems(cx).into_any_element();
        }
        if self.panel == Panel::History {
            return self.render_versions(cx).into_any_element();
        }
        let content = div().flex_1().min_h_0().flex().flex_col().gap(px(6.));
        #[cfg(target_os = "android")]
        if self.panel == Panel::TimbreMap {
            let content = content.child(self.library_tabs(cx));
            if let Some(finder) = self.render_voice_finder(_window, cx) {
                return content.child(finder).into_any_element();
            }
            return content
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .id(("timbre-finder-scroll", self.timbre_finder.pane_index()))
                        .overflow_y_scroll()
                        .child(self.render_timbre_finder(_window, cx)),
                )
                .into_any_element();
        }
        #[cfg(target_os = "android")]
        let content = content.when(
            matches!(self.panel, Panel::Parameters | Panel::Performance),
            |list| list.child(slider_scroll_capture(cx)),
        );
        let content = content
            .id(("controls", self.panel as usize))
            // The transfer screen temporarily replaces the editor during a file pick.
            .when(
                matches!(self.panel, Panel::Parameters | Panel::Performance),
                |list| list.track_scroll(&self.parameter_scroll),
            )
            .overflow_y_scroll();
        #[cfg(target_os = "android")]
        if self.panel == Panel::SoundFonts
            && let Ok(editor) = &self.editor
        {
            return self
                .soundfonts
                .controls(content, editor, self, cx)
                .into_any_element();
        }
        #[cfg(target_os = "android")]
        let content = content.when(self.panel == Panel::Sound, |content| {
            content.child(
                button("show-timbre-finder", Panel::TimbreMap.label())
                    .on_click(cx.listener(|view, _, _, cx| view.open_timbre_finder(cx))),
            )
        });
        let default_mixer_back = match self.panel {
            Panel::EffectCatalog | Panel::EffectParameters => Panel::Effects,
            _ => Panel::Mixer,
        };
        #[cfg(target_os = "android")]
        let mixer_back = self.graph_mixer_back(default_mixer_back);
        #[cfg(not(target_os = "android"))]
        let mixer_back = default_mixer_back;
        #[cfg(target_os = "android")]
        let track_color_back = self.graph_mixer_back(Panel::Tracks);
        #[cfg(target_os = "android")]
        let timbre_controls = if self.panel == Panel::TrackColor {
            self.editor
                .as_ref()
                .ok()
                .and_then(|editor| editor.track_rows().find(|track| track.selected))
                .and_then(|track| self.timbre_colour_controls(track.id, cx))
        } else {
            None
        };
        #[cfg(target_os = "android")]
        let content = content.when(matches!(self.panel, Panel::Recording | Panel::Midi), |d| {
            d.children(self.route_warning())
        });
        #[cfg(target_os = "android")]
        let record_punch = (self.panel == Panel::Recording && !self.is_recording())
            .then(|| self.punch_controls(cx));
        #[cfg(target_os = "android")]
        let mut instrument_icons = self
            .editor
            .as_ref()
            .ok()
            .filter(|editor| {
                self.panel == Panel::Sound && editor.accepts_generated_part(editor.track())
            })
            .map(|editor| {
                editor
                    .instruments()
                    .into_iter()
                    .map(|(id, name)| {
                        let icon = self.timbre_library_icon(editor.session(), &id, None, &name);
                        (id, icon)
                    })
                    .collect::<std::collections::HashMap<_, _>>()
            })
            .unwrap_or_default();
        let Ok(editor) = &mut self.editor else {
            return content.into_any_element();
        };
        #[cfg(target_os = "android")]
        let content = content.when(self.panel == Panel::Sound, |content| {
            content.children(self.singer.active_job(editor, cx))
        });
        if self.panel == Panel::Tracks {
            editor.refresh_tuning_warnings();
        }
        let content = match self.panel {
            #[cfg(target_os = "android")]
            Panel::TimbreMap => unreachable!("the finder renders before borrowing the editor"),
            Panel::Layer => content.child(Self::layer_controls(self.layer_drag, editor, cx)),
            Panel::Tracks => content
                .child(track_toolbar(editor, true, cx))
                .children(editor.track_rows().enumerate().map(|(index, track)| {
                    let row =
                        div()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .gap(px(4.))
                            .child(track_header(
                                editor,
                                &track,
                                TrackHeaderLayout::List,
                                index,
                                cx,
                                #[cfg(target_os = "android")]
                                self.singer.header_badge(editor, track.id),
                                None,
                            ));
                    if track.selected {
                        row.child(track_actions(
                            editor,
                            track,
                            index,
                            editor.track_rows().len(),
                            cx,
                        ))
                        .children(paste_clip_button(editor, self.playhead, cx))
                        .children(track_clips(editor, self.playhead, cx))
                    } else {
                        row
                    }
                }))
                .child(history_controls(cx))
                .child(super::history::open_button(cx))
                .child(super::problems::open_button(cx)),
            Panel::Problems => unreachable!("problems has its own scrolling list"),
            Panel::History => unreachable!("history has its own scrolling version list"),
            #[cfg(target_os = "android")]
            Panel::TrackColor => content
                .child(
                    button("colour-back", track_color_back.label()).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.show_panel(track_color_back, cx);
                        },
                    )),
                )
                .children(timbre_controls)
                .children(
                    editor
                        .track_rows()
                        .find(|track| track.selected)
                        .map(|track| track_palette(track, cx)),
                ),
            #[cfg(target_os = "android")]
            Panel::Sound if editor.is_singer() => self.singer.controls(content, editor, cx),
            Panel::Sound if !editor.accepts_generated_part(editor.track()) => {
                content.child(auris_i18n::Key::MobileSelectInstrument.get(ui_language()))
            }
            Panel::Sound => {
                let current = editor.current_instrument();
                #[cfg(target_os = "android")]
                let content = content
                    .child(super::media::clap_import_button(cx))
                    .when(!editor.is_drum(), |content| {
                        content.child(super::sampler::load_button(false, cx))
                    });
                let content = content
                    .child(
                        button(
                            "show-soundfonts",
                            auris_i18n::Key::BrowserSoundFonts.get(ui_language()),
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.show_soundfonts(cx))),
                    )
                    .children(editor.selected_preset().map(|_| {
                        editor
                            .selected_preset_name()
                            .unwrap_or_else(|| "SoundFont preset unavailable".into())
                    }));
                content.children(editor.instruments().into_iter().enumerate().map(
                    |(index, (id, name))| {
                        let selected = current == Some(id.as_str());
                        let row = button(
                            ("instrument", index),
                            auris_i18n::audio::plugin_name(&name, ui_language()).to_owned(),
                        )
                        .w_full()
                        .flex_shrink_0()
                        .bg(rgb(if selected {
                            palette().selected
                        } else {
                            palette().raised
                        }));
                        #[cfg(target_os = "android")]
                        let row = row.justify_between().children(instrument_icons.remove(&id));
                        row.on_click(cx.listener(move |view, _, _, cx| {
                            #[cfg(target_os = "android")]
                            view.edit_drum_source(|editor| editor.set_instrument(&id), cx);
                            #[cfg(not(target_os = "android"))]
                            view.edit(|editor| editor.set_instrument(&id), cx);
                        }))
                    },
                ))
            }
            #[cfg(target_os = "android")]
            Panel::SoundFonts => {
                unreachable!("the Android sound library renders with its category state")
            }
            #[cfg(not(target_os = "android"))]
            Panel::SoundFonts => self.soundfonts.controls(content, editor, cx),
            #[cfg(target_os = "android")]
            Panel::SavePerformance | Panel::DeletePerformance => {
                content.child(manage_performance(editor, self.panel, cx))
            }
            Panel::AddTechnique
            | Panel::StrumClock
            | Panel::UpstrokeCount
            | Panel::EnsembleGroup
            | Panel::GhostTarget
            | Panel::GhostPattern => content.child(super::performance::choices(
                editor,
                self.panel,
                &self.performance_added,
                cx,
            )),
            Panel::Performance => content.child(super::performance::panel(
                editor,
                &self.performance_added,
                self.performance_preview,
                &self.chain,
                cx,
            )),
            Panel::PerformancePresets => content.child(performance_presets(editor, cx)),
            Panel::Parameters => {
                let content = content.children(editor.roll_clip().map(|clip| {
                    use auris_i18n::Key;
                    let session = editor.session();
                    let stack = session.clip_transforms(clip).unwrap_or_default();
                    let label =
                        super::preset_picker::current_label(session, clip, &stack, ui_language());
                    preset_button(
                        "perform-preset",
                        format!("{} · {label}", Key::PerformPreset.get(ui_language())),
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Ok(editor) = &mut view.editor {
                            editor.reload_performance_presets();
                        }
                        view.show_panel(Panel::PerformancePresets, cx)
                    }))
                }));
                let content = content.when(editor.roll_clip().is_some(), |list| {
                    list.child(
                        button("perform-open", Panel::Performance.label())
                            .flex_shrink_0()
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.show_panel(Panel::Performance, cx)
                            })),
                    )
                });
                let track = editor.track();
                let content = if editor.current_instrument() == Some(SFX_ID) {
                    content
                        .child(designer_row(ui_language(), |(index, action)| {
                            button(("sfx-action", index), action.label().get(ui_language()))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    let (seed, design) = action.design();
                                    view.edit(|editor| editor.design_sfx(track, &design), cx);
                                    if view.message.is_none() {
                                        view.message = Some(
                                            messages::sfx_designed(ui_language(), seed).into(),
                                        );
                                    }
                                }))
                        }))
                        .child(history_controls(cx))
                } else {
                    content
                };
                let content = content.children(super::sampler::map(
                    editor,
                    self.sample_layers,
                    self.pad_list,
                    self.pad_choke,
                    cx,
                ));
                let parameters = editor.instrument_parameters();
                let prism = editor.current_instrument() == Some(auris_session::prism::PRISM_ID);
                let binding = self.prism_binding.filter(|b| {
                    prism && b.track == track && b.revision == editor.session().revision()
                });
                let page = self
                    .prism_page
                    .filter(|(id, _)| prism && *id == track)
                    .map(|(_, page)| page)
                    .unwrap_or(if prism {
                        PrismPage::Main
                    } else {
                        PrismPage::Parameters
                    });
                let content = content.when(prism, |list| {
                    list.child(
                        div().flex().flex_wrap().gap(px(6.)).children(
                            [
                                (
                                    PrismPage::Main,
                                    Key::PrismTabMain.get(ui_language()).to_string(),
                                ),
                                (PrismPage::Parameters, Panel::Parameters.label().to_string()),
                                (
                                    PrismPage::Matrix,
                                    Key::PrismTabMatrix.get(ui_language()).to_string(),
                                ),
                                (
                                    PrismPage::Effects,
                                    format!("Prism · {}", Key::PrismTabEffects.get(ui_language())),
                                ),
                                (
                                    PrismPage::Wavetable,
                                    Key::PrismTabWavetable.get(ui_language()).to_string(),
                                ),
                                (
                                    PrismPage::Lfo,
                                    Key::PrismLfos.get(ui_language()).to_string(),
                                ),
                            ]
                            .into_iter()
                            .map(|(tab, label)| {
                                button(("prism-page", tab as usize), label)
                                    .min_h(px(44.))
                                    .when(tab == page, |b| b.bg(rgb(palette().selected)))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.prism_page = Some((track, tab));
                                        cx.notify();
                                    }))
                            }),
                        ),
                    )
                });
                let content = content.when(prism, |d| {
                    let frame = editor.session().synth_telemetry(track);
                    d.child(
                        div()
                            .w_full()
                            .h(px(48.))
                            .flex_none()
                            .bg(rgb(palette().surface))
                            .rounded_md()
                            .child(super::prism_lfo::scope(
                                frame.as_ref(),
                                rgb(palette().accent).into(),
                            )),
                    )
                });
                let content = content.when_some(binding, |d, b| {
                    d.child(
                        button(
                            "prism-disarm",
                            format!(
                                "{} → {}   × {}",
                                b.source.short_label(),
                                Key::PrismModTarget.get(ui_language()),
                                Key::Cancel.get(ui_language())
                            ),
                        )
                        .min_h(px(44.))
                        .bg(rgb(palette().selected))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.prism_binding = None;
                            cx.notify();
                        })),
                    )
                });
                if page == PrismPage::Main {
                    content.child(super::osc::panel(
                        editor,
                        &parameters,
                        self.parameter_preview,
                        binding,
                        self.prism_section,
                        cx,
                    ))
                } else if page == PrismPage::Lfo {
                    content.child(super::lfo::panel(
                        editor,
                        &parameters,
                        self.parameter_preview,
                        binding,
                        &self.prism_lfo,
                        cx,
                    ))
                } else if page == PrismPage::Effects {
                    content.child(prism_rack(
                        editor,
                        &parameters,
                        self.parameter_preview,
                        binding,
                        cx,
                    ))
                } else if page == PrismPage::Wavetable {
                    content.child(wavetable::panel(
                        editor,
                        &parameters,
                        self.prism_osc,
                        self.prism_frame,
                        cx,
                    ))
                } else if page == PrismPage::Matrix {
                    content.child(matrix_panel(editor, &parameters, cx))
                } else {
                    let content = content.children(super::envelope::graph(
                        &parameters,
                        |param| ParamTarget::Instrument { track, param },
                        editor.session().revision(),
                        self.envelope_drag,
                        cx,
                    ));
                    if parameters.is_empty() {
                        content.child(auris_i18n::Key::MobileNoParameters.get(ui_language()))
                    } else {
                        content.children(parameters.into_iter().map(|(descriptor, value)| {
                            let target = ParamTarget::Instrument {
                                track,
                                param: descriptor.id,
                            };
                            binding_row(
                                target,
                                descriptor,
                                value,
                                self.parameter_preview,
                                binding,
                                cx,
                            )
                        }))
                    }
                }
            }
            Panel::Mixer => content.child(mixer_controls(
                editor,
                self.master_mixer,
                self.audio.active(),
                self.parameter_preview,
                cx,
            )),
            #[cfg(target_os = "android")]
            Panel::Routing => content.child(super::routing::routing_controls(
                editor,
                mixer_back,
                self.parameter_preview,
                cx,
            )),
            Panel::Effects => {
                content.child(effect_chain(editor, self.master_mixer, mixer_back, cx))
            }
            Panel::EffectCatalog => {
                content.child(effect_catalog(editor, self.master_mixer, mixer_back, cx))
            }
            Panel::EffectParameters => content.child(effect_editor(
                editor,
                self.effect_in_editor,
                mixer_back,
                self.parameter_preview,
                self.envelope_drag,
                cx,
            )),
            #[cfg(target_os = "android")]
            Panel::EffectSidechain => content.child(super::routing::sidechain_controls(
                editor,
                self.effect_in_editor,
                cx,
            )),
            #[cfg(target_os = "android")]
            Panel::DrumLanes => content.child(drum_controls(
                editor,
                self.lane_page,
                self.expanded_lane,
                self.midi.learning.is_some(),
                self.drum_analysis.picker.as_ref(),
                cx,
            )),
            #[cfg(target_os = "android")]
            Panel::Recording => {
                content
                    .children(record_punch)
                    .child(super::recording::recording_controls(
                        editor,
                        &self.recording,
                        cx,
                    ))
            }
            #[cfg(target_os = "android")]
            Panel::Midi => content.child(super::midi::midi_controls(
                editor,
                &self.midi,
                self.audio.needs_resume,
                cx,
            )),
            #[cfg(target_os = "android")]
            Panel::Agent | Panel::Analysis => content,
            Panel::Timing => content.child(super::timing::timing_controls(editor, cx)),
            Panel::Harmony if self.arrangement.tuning_open => {
                content.child(super::tuning::controls(editor, cx))
            }
            Panel::Harmony => content.child(super::harmony::harmony_controls(
                editor,
                self.arrangement.progression_at,
                cx,
            )),
            Panel::Part => content.child(super::part::part_controls(editor, &self.part, cx)),
            Panel::Roll | Panel::Arrangement | Panel::Automation => content,
            #[cfg(target_os = "android")]
            Panel::AudioClip | Panel::SignalFlow => content,
        };
        content.into_any_element()
    }
}

#[cfg(target_os = "android")]
fn singer_track_button(cx: &Context<PianoRoll>) -> Option<AnyElement> {
    Some(
        button(
            "add-singer",
            auris_i18n::Key::MenuNewSingerTrack.get(ui_language()),
        )
        .on_click(cx.listener(|view, _, _, cx| view.add_singer(cx)))
        .into_any_element(),
    )
}

#[cfg(not(target_os = "android"))]
fn singer_track_button(_: &Context<PianoRoll>) -> Option<AnyElement> {
    None
}

#[cfg(target_os = "android")]
fn midi_panel_button(cx: &Context<PianoRoll>) -> Option<AnyElement> {
    Some(
        button("open-midi", "MIDI")
            .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Midi, cx)))
            .into_any_element(),
    )
}

#[cfg(not(target_os = "android"))]
fn midi_panel_button(_: &Context<PianoRoll>) -> Option<AnyElement> {
    None
}

impl PianoRoll {
    pub(super) fn apply_track_edit(
        &mut self,
        id: auris_session::prelude::TrackId,
        edit: super::track_edits::TrackEdit,
        cx: &mut Context<Self>,
    ) {
        // Duplication preserves the source drum map. Selecting a neighbour after
        // deletion must also leave its instrument and mapping untouched.
        self.edit(|editor| editor.edit_track(id, edit), cx);
    }
}

pub(super) fn track_toolbar(editor: &Editor, list: bool, cx: &Context<PianoRoll>) -> Div {
    #[cfg(target_os = "android")]
    let add_bus = Some(super::routing::add_bus_button(cx));
    #[cfg(not(target_os = "android"))]
    let add_bus: Option<Stateful<Div>> = None;
    div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .child(
            button(
                "track-layout",
                if list {
                    Key::HistoryTimeline
                } else {
                    Key::MobileTrackList
                }
                .get(ui_language()),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                #[cfg(target_os = "android")]
                {
                    view.arrangement.input_picker = None;
                }
                view.arrangement.track_list = !list;
                cx.notify();
            })),
        )
        .children(
            [
                (
                    "add-track",
                    auris_i18n::Key::MobileTrack.get(ui_language()),
                    false,
                ),
                (
                    "add-drums",
                    auris_i18n::Key::MobileDrums.get(ui_language()),
                    true,
                ),
            ]
            .map(|(id, label, drum)| {
                button(id, label).on_click(cx.listener(move |view, _, _, cx| {
                    let add = |editor: &mut Editor| {
                        let count = editor.project().tracks.len() + 1;
                        let name = if drum {
                            auris_i18n::messages::new_drum_track_name(ui_language(), count)
                        } else {
                            auris_i18n::messages::new_track_name(ui_language(), count)
                        };
                        editor.add_named_track(drum, &name)
                    };
                    #[cfg(target_os = "android")]
                    view.edit_drum_source(add, cx);
                    #[cfg(not(target_os = "android"))]
                    view.edit(add, cx);
                }))
            }),
        )
        .children(add_bus)
        .child(
            button("open-mixer", auris_i18n::Key::Mixer.get(ui_language())).on_click(cx.listener(
                |view, _, _, cx| {
                    view.master_mixer = false;
                    view.show_panel(Panel::Mixer, cx);
                },
            )),
        )
        .children(drum_panel_button(editor, cx))
        .children(singer_track_button(cx))
        .children(midi_panel_button(cx))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TrackHeaderLayout {
    List,
    Wide,
    Stacked,
    Short,
}

impl TrackHeaderLayout {
    pub(super) fn timeline(stacked: bool, height: f32, row: f32) -> Self {
        if !stacked {
            Self::Wide
        } else if height < row + 240. {
            // Leave room for system bars, navigation, track tools and the ruler.
            Self::Short
        } else {
            Self::Stacked
        }
    }
}

#[test]
fn short_track_headers_prioritize_switches_only_when_stacked() {
    use TrackHeaderLayout::*;
    assert!(TrackHeaderLayout::timeline(true, 360., 168.) == Short);
    assert!(TrackHeaderLayout::timeline(true, 720., 168.) == Stacked);
    assert!(TrackHeaderLayout::timeline(false, 360., 168.) == Wide);
}

pub(super) fn tuning_badge(track: &crate::editor::TrackRow<'_>) -> Option<Div> {
    track.untuned.then(|| {
        div()
            .flex_shrink_0()
            .text_xs()
            .text_color(rgb(palette().warning))
            .child(Key::TrackUntunedBadge.get(ui_language()))
    })
}

pub(super) fn track_header(
    editor: &Editor,
    track: &crate::editor::TrackRow<'_>,
    layout: TrackHeaderLayout,
    index: usize,
    cx: &Context<PianoRoll>,
    #[cfg(target_os = "android")] badge: Option<Div>,
    grip: Option<crate::gpui::AnyElement>,
) -> Div {
    let session = editor.session();
    let id = track.id;
    let lang = ui_language();
    #[cfg(not(target_os = "android"))]
    let badge: Option<Div> = None;
    let short = layout == TrackHeaderLayout::Short;
    let compact = short || layout == TrackHeaderLayout::Stacked;
    let sound = track_sound::label(
        session,
        id,
        || {
            let info = session.singer_voice_info(id).ok()??;
            Some(format!(
                "{} · {}",
                info.name,
                info.speaker
                    .as_deref()
                    .unwrap_or(Key::SingerDefaultSpeaker.get(lang))
            ))
        },
        |plugin| {
            if let Some(name) = session.hosted_instrument_name(id) {
                return name.to_owned();
            }
            session
                .registry()
                .descriptor(plugin)
                .map(|d| auris_i18n::audio::plugin_name(&d.name, lang).to_string())
                .unwrap_or_else(|| plugin.to_owned())
        },
    );
    let mixer = &session
        .project()
        .track(id)
        .expect("track row belongs to the project")
        .mixer;
    let mut details = Some(
        div()
            .min_w_0()
            .w_full()
            .child(
                div()
                    .text_sm()
                    .truncate()
                    .text_color(rgb(if sound.is_unset() {
                        palette().warning
                    } else {
                        palette().muted
                    }))
                    .child(if layout != TrackHeaderLayout::List {
                        sound.text(lang)
                    } else {
                        sound.tooltip(lang)
                    }),
            )
            .children(badge),
    );
    let selected = track.selected;
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .rounded(px(8.))
        .px(px(4.))
        .py(px(if short { 0. } else { 4. }))
        .bg(rgb(if selected {
            palette().soft
        } else {
            palette().surface
        }))
        .child(
            div()
                .w(px(4.))
                .h(px(44.))
                .rounded_full()
                .bg(rgb(track.color & 0xffffff)),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(4.))
                .when(compact, |row| row.flex_col().items_start())
                .when(short, |row| row.h_full().gap(px(0.)))
                .child(
                    div()
                        .id(("track", index))
                        .relative()
                        .children(grip)
                        .when(compact, |title| title.w_full())
                        .when(!short, |title| title.flex_1())
                        .when(short, |title| title.flex_none())
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .min_h(px(48.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(div().flex_1().min_w_0().truncate().child(format!(
                                    "{}   {}",
                                    index + 1,
                                    track.name
                                )))
                                .children(tuning_badge(track)),
                        )
                        .children(if short { None } else { details.take() })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(|editor| editor.select_header(id), cx)
                        })),
                )
                .child(
                    div().flex().flex_shrink_0().gap(px(4.)).children(
                        [
                            (
                                Key::MuteInitial,
                                mixer.mute,
                                "track-mute",
                                TrackSwitch::Mute,
                            ),
                            (
                                Key::SoloInitial,
                                mixer.solo,
                                "track-solo",
                                TrackSwitch::Solo,
                            ),
                        ]
                        .into_iter()
                        .map(|(key, active, control, switch)| {
                            button((control, index), key.get(lang))
                                .w(px(super::TOUCH_TARGET))
                                .h(px(super::TOUCH_TARGET))
                                .px(px(2.))
                                .justify_center()
                                .when(active, |b| {
                                    b.bg(rgb(if key == Key::MuteInitial {
                                        palette().danger_soft()
                                    } else {
                                        palette().warning_soft()
                                    }))
                                })
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.toggle_track_switch(id, switch), cx)
                                }))
                        }),
                    ),
                )
                .children(details.map(|details| {
                    div()
                        .id(("track-sound", index))
                        .min_h(px(super::TOUCH_TARGET))
                        .w_full()
                        .min_w_0()
                        .child(details)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(|editor| editor.select_header(id), cx)
                        }))
                })),
        )
}

pub(super) fn track_clip_row(
    id: impl Into<ElementId>,
    name: &str,
    color: u32,
    selected: bool,
) -> Stateful<Div> {
    button(id, name.to_owned())
        .w_full()
        .truncate()
        .border_l_1()
        .border_color(rgb(color & 0xffffff))
        .bg(rgb(if selected {
            palette().selected
        } else {
            palette().raised
        }))
}

pub(super) fn paste_clip_button(
    editor: &Editor,
    playhead: Option<Ticks>,
    cx: &Context<PianoRoll>,
) -> Option<Stateful<Div>> {
    if !editor.session().can_paste_clips(editor.track()) {
        return None;
    }
    let at = playhead.unwrap_or_else(|| editor.initial_cue());
    let label = format!(
        "{} · {}",
        Key::CmdPasteClips.get(ui_language()),
        editor.signatures().bar_of(at)
    );
    Some(
        button("clip-paste", label).on_click(cx.listener(move |view, _, _, cx| {
            view.edit(|editor| editor.paste_clip(at), cx);
        })),
    )
}

fn track_clips(editor: &Editor, playhead: Option<Ticks>, cx: &Context<PianoRoll>) -> Option<Div> {
    let track = editor.track_rows().find(|track| track.selected)?;
    let mut clips: Vec<_> = editor.clip_rows(track.id).collect();
    if clips.is_empty() {
        return None;
    }
    clips.sort_by_key(|clip| (clip.start, clip.id.0));
    Some(
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .child(format!(
                "{} · {}",
                Key::MenuClipDisplay.get(ui_language()),
                track.name
            ))
            .children(clips.into_iter().map(|clip| {
                let id = clip.id;
                let name = format!("{} · {}", clip.name, editor.signatures().bar_of(clip.start));
                let row = track_clip_row(
                    ("clip-list", id.0 as usize),
                    &name,
                    track.color,
                    clip.selected,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(|editor| editor.select_clip(id), cx);
                }));
                div().flex().flex_col().gap(px(4.)).child(row).children(
                    clip.selected
                        .then(|| clip_actions(editor, clip, playhead, cx)),
                )
            })),
    )
}

impl PianoRoll {
    pub(super) fn apply_clip_join(
        &mut self,
        id: auris_session::prelude::ClipId,
        cx: &mut Context<Self>,
    ) {
        let mut joined = None;
        self.edit(
            |editor| {
                joined = editor.join_selected(id)?;
                Ok(())
            },
            cx,
        );
        if let Some(count) = joined {
            #[cfg(target_os = "android")]
            self.grid.reset_score();
            self.message = Some(messages::joined_clips(ui_language(), count).into());
        }
    }
}

pub(super) fn clip_actions(
    editor: &Editor,
    clip: ClipRow<'_>,
    playhead: Option<Ticks>,
    cx: &Context<PianoRoll>,
) -> Div {
    let id = clip.id;
    if let Some(selected) = editor.clip_selection(id) {
        let joining = editor.joining_clips();
        let mut rows = Vec::new();
        for track in editor
            .track_rows()
            .filter(|track| !joining || track.id == editor.track())
        {
            let mut clips: Vec<_> = editor.clip_rows(track.id).collect();
            clips.sort_by_key(|row| (row.start, row.id.0));
            rows.extend(clips.into_iter().map(|row| (track.name, row)));
        }
        let apply = button(
            "clip-join-apply",
            format!(
                "{} ({})",
                Key::MenuJoinClips.get(ui_language()),
                selected.len()
            ),
        );
        let apply = if selected.len() > 1 {
            apply.on_click(cx.listener(move |view, _, _, cx| {
                view.apply_clip_join(id, cx);
            }))
        } else {
            apply.opacity(0.5)
        };
        return div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .when(
                        joining
                            || super::track_edits::show_join(editor.project(), id, selected.len()),
                        |bar| bar.child(apply),
                    )
                    .when(!joining, |bar| {
                        bar.child(format!(
                            "{} ({})",
                            Key::MobileSelectClips.get(ui_language()),
                            selected.len()
                        ))
                        .children(
                            [
                                (
                                    "multi-mute",
                                    Key::MenuMuteClip,
                                    BatchClipEdit::Mute(!clip.muted),
                                    clip.muted,
                                ),
                                (
                                    "multi-loop",
                                    Key::MenuLoopClip,
                                    BatchClipEdit::Loop,
                                    clip.length > clip.content_length,
                                ),
                                (
                                    "multi-split",
                                    Key::MenuSplitAtPlayhead,
                                    BatchClipEdit::Split(
                                        playhead.unwrap_or_else(|| editor.initial_cue()),
                                    ),
                                    false,
                                ),
                            ]
                            .into_iter()
                            .map(|(key, label, action, active)| {
                                let control = button(key, label.get(ui_language()))
                                    .when(active, |b| b.bg(rgb(palette().selected)));
                                if let BatchClipEdit::Split(at) = action
                                    && !super::track_edits::can_split(
                                        editor.project(),
                                        selected,
                                        at,
                                    )
                                {
                                    return control.opacity(0.5);
                                }
                                control.on_click(cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.edit_selected_clips(id, action), cx);
                                }))
                            }),
                        )
                        .child(
                            button("multi-all", Key::CmdSelectAllClips.get(ui_language()))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.select_all_clips(id), cx)
                                })),
                        )
                        .children(
                            [
                                ("multi-left", Key::CmdNudgeClipsLeft, false),
                                ("multi-right", Key::CmdNudgeClipsRight, true),
                            ]
                            .into_iter()
                            .map(|(key, label, right)| {
                                button(key, label.get(ui_language())).on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.edit(
                                            |editor| editor.nudge_selected_clips(id, right),
                                            cx,
                                        )
                                    },
                                ))
                            }),
                        )
                        .children(playhead.map(|at| {
                            button("multi-align", Key::MobileAlignClips.get(ui_language()))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.align_selected_clips(id, at), cx)
                                }))
                        }))
                        .child(
                            button("multi-duplicate", Key::MenuDuplicate.get(ui_language()))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.duplicate_selected_clips(id), cx)
                                })),
                        )
                        .children(
                            [
                                ("multi-copy", Key::MenuCopy, ClipAction::Copy),
                                ("multi-cut", Key::MenuCut, ClipAction::Cut),
                                ("multi-delete", Key::MenuDelete, ClipAction::Delete),
                            ]
                            .into_iter()
                            .map(|(key, label, action)| {
                                button(key, label.get(ui_language())).on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.edit(
                                            |editor| editor.apply_clip_selection(id, action),
                                            cx,
                                        )
                                    },
                                ))
                            }),
                        )
                    })
                    .child(
                        button("clip-join-cancel", Key::Cancel.get(ui_language())).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.edit(Editor::cancel_clip_selection, cx)
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .id(("clip-join-list", id.0 as usize))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .children(rows.into_iter().map(|(track, row)| {
                        let target = row.id;
                        let marked = selected.contains(&target);
                        let label = format!(
                            "{} {} · {}",
                            if marked { "✓" } else { "○" },
                            format_args!("{} / {}", track, row.name),
                            editor.signatures().bar_of(row.start)
                        );
                        let choice = button(("clip-join-target", target.0 as usize), label)
                            .flex_shrink_0()
                            .truncate()
                            .when(marked, |b| b.bg(rgb(palette().selected)));
                        if id == target {
                            choice
                        } else {
                            choice.on_click(cx.listener(move |view, _, _, cx| {
                                view.edit(|editor| editor.toggle_clip_target(id, target), cx)
                            }))
                        }
                    })),
            );
    }
    let cursor = playhead.unwrap_or_else(|| editor.initial_cue());
    let can_split = super::track_edits::can_split(editor.project(), &[id], cursor);
    let split = button("clip-split", Key::MenuSplitAtPlayhead.get(ui_language()));
    let split = if can_split {
        split.on_click(cx.listener(move |view, _, _, cx| {
            view.edit(|editor| editor.split_clip(id, cursor), cx);
        }))
    } else {
        split.opacity(0.5)
    };
    let muted = clip.muted;
    let looped = clip.length > clip.content_length;
    let actions = div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .child(
            button("clip-multi", Key::MobileSelectClips.get(ui_language())).on_click(cx.listener(
                move |view, _, _, cx| view.edit(|editor| editor.begin_clip_selection(id), cx),
            )),
        )
        .child(
            button("clip-copy", Key::MenuCopy.get(ui_language())).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.edit(|editor| editor.copy_clip(id), cx);
                },
            )),
        )
        .child(
            button("clip-cut", Key::MenuCut.get(ui_language())).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.edit(|editor| editor.cut_clip(id), cx);
                },
            )),
        )
        .child(
            button("clip-duplicate", Key::CmdDuplicateClip.get(ui_language())).on_click(
                cx.listener(move |view, _, _, cx| {
                    view.edit(|editor| editor.duplicate_clip(id), cx);
                }),
            ),
        )
        .child(split)
        .when(editor.session().join_partner(id).is_some(), |actions| {
            actions.child(
                button("clip-join", Key::MenuJoinClips.get(ui_language())).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.edit(|editor| editor.begin_join(id), cx);
                    },
                )),
            )
        })
        .child(
            button("clip-mute", Key::MenuMuteClip.get(ui_language()))
                .when(muted, |button| button.bg(rgb(palette().selected)))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(|editor| editor.set_clip_muted(id, !muted), cx);
                })),
        )
        .when(
            clip.audio.is_none() && !editor.session().takes_over(id).is_empty(),
            |actions| {
                actions.child(
                    button("clip-next-take", Key::MenuNextTake.get(ui_language())).on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.edit(|editor| editor.next_recorded_take(id), cx);
                        }),
                    ),
                )
            },
        )
        .child(
            button("clip-cycle", Key::MenuCycleOverClip.get(ui_language())).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.edit(|editor| editor.cycle_over_clip(id), cx);
                },
            )),
        )
        .child(
            button("clip-loop", Key::MenuLoopClip.get(ui_language()))
                .when(looped, |button| button.bg(rgb(palette().selected)))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(|editor| editor.toggle_clip_loop(id), cx);
                })),
        );
    #[cfg(target_os = "android")]
    let actions = {
        let name = clip.name.to_owned();
        actions.child(
            button("clip-rename", Key::Rename.get(ui_language())).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.request_editor_text(
                        Key::MenuRenameClip,
                        &name,
                        move |editor, value| editor.rename_clip(id, value),
                        cx,
                    );
                },
            )),
        )
    };
    let actions = if let Some(label) = super::track_edits::clip_editor(editor.project(), id) {
        actions.child(
            button("clip-piano-roll", label.get(ui_language()))
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Roll, cx))),
        )
    } else {
        actions
    };
    #[cfg(target_os = "android")]
    let actions = actions.children(
        clip.audio
            .map(|audio| {
                let gain = audio.gain_db;
                [
                    button("audio-clip-gain", Key::MenuClipGain.get(ui_language())).on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.request_editor_text(
                                Key::SetClipGainTitle,
                                &format!("{gain:.2}"),
                                move |editor, text| {
                                    editor.set_audio_clip_gain(id, text.trim().parse()?)
                                },
                                cx,
                            );
                        }),
                    ),
                    button("audio-clip-settings", Panel::AudioClip.label()).on_click(cx.listener(
                        |view, _, _, cx| {
                            view.arrangement.audio_clip_back = Some(view.panel);
                            view.show_panel(Panel::AudioClip, cx);
                        },
                    )),
                ]
            })
            .into_iter()
            .flatten(),
    );
    actions.child(
        button("clip-delete", Key::MenuDelete.get(ui_language())).on_click(cx.listener(
            move |view, _, _, cx| {
                view.edit(|editor| editor.remove_clip(id), cx);
            },
        )),
    )
}

fn track_actions(
    editor: &Editor,
    track: crate::editor::TrackRow<'_>,
    index: usize,
    count: usize,
    cx: &Context<PianoRoll>,
) -> Div {
    let id = track.id;
    let actions = div().flex().gap(px(6.)).flex_wrap().child(
        button("track-arrangement", Panel::Arrangement.label())
            .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Arrangement, cx))),
    );
    #[cfg(target_os = "android")]
    let actions = {
        let name = track.name.to_owned();
        actions
            .child(
                button("rename-track", auris_i18n::Key::Rename.get(ui_language())).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.request_editor_text(
                            auris_i18n::Key::MenuRenameTrack,
                            &name,
                            move |editor, value| editor.rename_track(id, value),
                            cx,
                        );
                    }),
                ),
            )
            .child(
                button("track-colour", Panel::TrackColor.label())
                    .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::TrackColor, cx))),
            )
    };
    let actions = actions.children(
        [
            (
                index.checked_sub(1),
                auris_i18n::Key::MenuMoveUp.get(ui_language()),
            ),
            (
                (index + 1 < count).then_some(index + 1),
                auris_i18n::Key::MenuMoveDown.get(ui_language()),
            ),
        ]
        .into_iter()
        .filter_map(|(destination, label)| {
            destination.map(|destination| {
                button(label, label).on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(|editor| editor.move_track(id, destination), cx);
                }))
            })
        }),
    );
    let Some(entry) = editor.project().track(id) else {
        return actions;
    };
    let actions = actions.when(entry.kind.layer().is_some(), |row| {
        row.child(
            button("open-layer", Panel::Layer.label())
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Layer, cx))),
        )
    });
    actions.children(
        super::track_edits::TrackEdit::choices(entry)
            .enumerate()
            .map(|(index, edit)| {
                button(("track-edit", index), edit.label().get(ui_language())).on_click(
                    cx.listener(move |view, _, _, cx| view.apply_track_edit(id, edit, cx)),
                )
            }),
    )
}

#[cfg(target_os = "android")]
fn track_palette(track: crate::editor::TrackRow<'_>, cx: &Context<PianoRoll>) -> Div {
    use auris_i18n::track_palette_label;
    use auris_session::prelude::Color;

    let id = track.id;
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(
            Color::PALETTE
                .into_iter()
                .enumerate()
                .map(|(index, colour)| {
                    let selected = track.color == colour.0;
                    button(
                        ("track-colour", index),
                        track_palette_label(ui_language(), index),
                    )
                    .flex_shrink_0()
                    .justify_between()
                    .when(selected, |row| row.bg(rgb(palette().selected)))
                    .child(super::colour_swatch::colour_swatch(rgb(colour.0).into()))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.show_panel(view.graph_mixer_back(Panel::Tracks), cx);
                        view.edit(|editor| editor.set_track_color(id, colour), cx);
                    }))
                }),
        )
}

pub(super) fn history_controls(cx: &Context<PianoRoll>) -> Div {
    history_controls_with(cx, |label| button(label, label))
}

#[cfg(target_os = "android")]
impl PianoRoll {
    pub(crate) fn agent_history_controls(&self, cx: &Context<Self>) -> Div {
        let available = self.editor.as_ref().map_or([false; 2], |editor| {
            [editor.session().can_undo(), editor.session().can_redo()]
        });
        history_buttons(cx, available, |label| button(label, label))
    }
}

pub(super) fn history_controls_with(
    cx: &Context<PianoRoll>,
    make_button: impl Fn(&'static str) -> Stateful<Div>,
) -> Div {
    history_buttons(cx, [true; 2], make_button)
}

fn history_buttons(
    cx: &Context<PianoRoll>,
    available: [bool; 2],
    make_button: impl Fn(&'static str) -> Stateful<Div>,
) -> Div {
    div().flex().flex_wrap().gap(px(6.)).children(
        [
            (
                auris_i18n::Key::CmdUndo.get(ui_language()),
                Editor::undo as fn(&mut Editor),
            ),
            (auris_i18n::Key::CmdRedo.get(ui_language()), Editor::redo),
        ]
        .into_iter()
        .zip(available)
        .map(|((label, action), enabled)| {
            let control = make_button(label);
            if !enabled {
                return control.opacity(0.45);
            }
            control.on_click(cx.listener(move |view, _, _, cx| {
                view.edit(
                    |editor| {
                        action(editor);
                        Ok(())
                    },
                    cx,
                )
            }))
        }),
    )
}

#[cfg(target_os = "android")]
fn drum_panel_button(editor: &Editor, cx: &Context<PianoRoll>) -> Option<AnyElement> {
    editor.is_drum().then(|| {
        button(
            "open-drum-lanes",
            auris_i18n::Key::MobileDrumLanes.get(ui_language()),
        )
        .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::DrumLanes, cx)))
        .into_any_element()
    })
}

#[cfg(not(target_os = "android"))]
fn drum_panel_button(_: &Editor, _: &Context<PianoRoll>) -> Option<AnyElement> {
    None
}

#[cfg(target_os = "android")]
fn drum_controls(
    editor: &Editor,
    page: Option<(auris_session::prelude::TrackId, usize)>,
    expanded: Option<(auris_session::prelude::TrackId, u64)>,
    learning: bool,
    picker: Option<&auris_session::DrumMapBook>,
    cx: &Context<PianoRoll>,
) -> Div {
    if !editor.is_drum() {
        return div()
            .child(auris_i18n::Key::MobileSelectDrums.get(ui_language()))
            .child(history_controls(cx));
    }
    let track = editor.track();
    let rows = editor.rows();
    let lang = ui_language();
    if let Some(book) = picker {
        return div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                button("map-back", Key::Cancel.get(lang)).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.drum_analysis.picker = None;
                        cx.notify();
                    },
                )),
            )
            .child(
                button("map-gm", Key::DrumEditorGmTemplate.get(lang)).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.apply_lane_map(
                            track,
                            auris_session::prelude::DrumMap::general_midi(),
                            cx,
                        );
                    },
                )),
            )
            .children(book.entries().iter().enumerate().map(|(index, entry)| {
                let label = drum_map_label::label(entry, editor.session(), lang);
                button(("saved-map", index), label).on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(entry) = view
                        .drum_analysis
                        .picker
                        .as_ref()
                        .and_then(|book| book.entries().get(index))
                    {
                        view.apply_lane_map(track, entry.map.clone(), cx);
                    }
                }))
            }));
    }
    if learning {
        return div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(Key::MobileLearnWaiting.get(lang))
            .child(
                button("cancel-learn", Key::Cancel.get(lang)).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.midi.learning = None;
                        view.message = None;
                        cx.notify();
                    },
                )),
            );
    }
    let count = rows.len();
    let lanes = editor.session().drum_lanes(track).unwrap_or_default();
    let next_note = (0..=127).find(|note| !rows.iter().any(|row| row.pitch == *note));
    // Undo and redo can move the expanded lane back across a page boundary.
    let page = expanded
        .filter(|(owner, _)| *owner == track)
        .and_then(|(_, id)| Editor::lane_index(&rows, id))
        .map(|index| (track, index / 6))
        .or(page);
    let (page, pages) = super::drum_page(track, page, count, 6);
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    button("learn-lane", Key::DrumEditorMidiLearn.get(lang)).on_click(
                        cx.listener(move |view, _, _, cx| view.begin_lane_learn(track, None, cx)),
                    ),
                )
                .child(
                    button("choose-map", Key::DrumEditorChooseSaved.get(lang))
                        .on_click(cx.listener(|view, _, _, cx| view.choose_lane_map(cx))),
                )
                .children(next_note.map(|note| {
                    button("add-lane", Key::DrumEditorAddLane.get(lang)).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.await_text(
                                crate::gpui_text_input::request_midi_note(Key::DrumMidiNote, note),
                                move |view, value, cx| {
                                    let mut added = None;
                                    view.edit(
                                        |editor| {
                                            let lane =
                                                editor.add_drum_lane(track, lane_pitch(value)?)?;
                                            added = Some((track, lane));
                                            Ok(())
                                        },
                                        cx,
                                    );
                                    if added.is_some() {
                                        view.expanded_lane = added;
                                    }
                                },
                                cx,
                            );
                        },
                    ))
                }))
                .child(history_controls(cx)),
        )
        .children((pages > 1).then(|| super::drum_page_controls(track, page, pages, cx)))
        .children(
            rows.into_iter()
                .enumerate()
                .skip(page * 6)
                .take(6)
                .filter_map(|(index, row)| {
                    let (id, name) = row.lane?;
                    let pitch = row.pitch;
                    let open = expanded == Some((track, id));
                    let key = usize::from(pitch);
                    let toggle = super::disclosure_button(
                        ("lane", key),
                        format!("{} ({pitch})", row.label),
                        open,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.lane_page = Some((track, page));
                        view.expanded_lane = (!open).then_some((track, id));
                        cx.notify();
                    }));
                    let header = div().flex().flex_wrap().gap(px(6.)).child(toggle).child(
                        button(("rename-lane", key), Key::Rename.get(lang)).on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.request_editor_text(
                                    Key::DrumLaneName,
                                    &name,
                                    move |editor, value| editor.rename_drum_lane(track, id, value),
                                    cx,
                                );
                            },
                        )),
                    );
                    let mut row = div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(6.))
                        .child(header);
                    if open {
                        let lane = lanes.iter().find(|lane| lane.id == id)?;
                        let mut actions = div().flex().flex_wrap().gap(px(6.)).child(
                            button(("lane-roll", key), Key::MenuEditInPianoRoll.get(lang))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.show_panel(Panel::Roll, cx);
                                    view.event_list.suspended = true;
                                    if let Ok(editor) = &mut view.editor {
                                        editor.drum_mode = crate::editor::DrumRowsMode::Map;
                                    }
                                    view.lane_page = Some((track, view.grid.drum_zoom.page(index)));
                                    cx.notify();
                                })),
                        );
                        actions = actions.child(
                            button(("learn-note", key), Key::DrumEditorMidiLearn.get(lang))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.begin_lane_learn(track, Some(id), cx)
                                })),
                        );
                        for (action, title, move_hits) in [
                            ("lane-note", Key::DrumLaneMidi, false),
                            ("lane-hits", Key::DrumLaneMidiMove, true),
                        ] {
                            actions =
                                actions.child(button((action, key), title.get(lang)).on_click(
                                    cx.listener(move |view, _, _, cx| {
                                        view.await_text(
                                            crate::gpui_text_input::request_midi_note(title, pitch),
                                            move |view, value, cx| {
                                                view.edit(
                                                    |editor| {
                                                        editor.remap_lane(
                                                            track,
                                                            id,
                                                            lane_pitch(value)?,
                                                            move_hits,
                                                        )
                                                    },
                                                    cx,
                                                )
                                            },
                                            cx,
                                        );
                                    }),
                                ));
                        }
                        for (action, title, offset) in [
                            ("lane-up", Key::MenuMoveUp, -1),
                            ("lane-down", Key::MenuMoveDown, 1),
                        ] {
                            let Some(to) =
                                index.checked_add_signed(offset).filter(|to| *to < count)
                            else {
                                continue;
                            };
                            actions =
                                actions.child(button((action, key), title.get(lang)).on_click(
                                    cx.listener(move |view, _, _, cx| {
                                        view.edit(
                                            |editor| editor.move_lane(track, id, offset as i32),
                                            cx,
                                        );
                                        if view.message.is_none() {
                                            view.lane_page = Some((track, to / 6));
                                        }
                                    }),
                                ));
                        }
                        let roles = div().flex().flex_wrap().gap(px(6.)).children(
                            auris_session::prelude::DrumRole::ALL
                                .into_iter()
                                .enumerate()
                                .map(|(i, role)| {
                                    let enabled = lane.roles.contains(&role);
                                    let label = super::part_recipe::role_key(role).get(lang);
                                    button(
                                        ("lane-role", i),
                                        if enabled {
                                            format!("✓ {label}")
                                        } else {
                                            label.to_owned()
                                        },
                                    )
                                    .on_click(cx.listener(
                                        move |view, _, _, cx| {
                                            view.edit(
                                                |editor| {
                                                    editor
                                                        .assign_lane_role(track, id, role, !enabled)
                                                },
                                                cx,
                                            )
                                        },
                                    ))
                                }),
                        );
                        row = row
                            .child(actions)
                            .child(Key::DrumLaneRoles.get(lang))
                            .child(roles)
                            .child(
                                button(("remove-lane", key), Key::DrumLaneRemove.get(lang))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.edit(|editor| editor.remove_drum_lane(track, id), cx);
                                        view.expanded_lane = None;
                                    })),
                            );
                    }
                    Some(row)
                }),
        )
}

#[cfg(target_os = "android")]
fn lane_pitch(text: &str) -> crate::editor::Result<u8> {
    text.trim()
        .parse::<u8>()
        .ok()
        .filter(|n| *n <= 127)
        .ok_or_else(|| Key::HintMidiNote.get(ui_language()).into())
}

pub(super) fn parameter_help(text: String) -> Div {
    div()
        .w_full()
        .min_w_0()
        .text_sm()
        .whitespace_normal()
        .text_color(rgb(palette().muted))
        .child(text)
}

fn matrix_panel(
    editor: &Editor,
    parameters: &[(ParamDescriptor, f32)],
    cx: &Context<PianoRoll>,
) -> Div {
    use auris_session::prism::{MAX_MOD_ROUTES, MatrixEdit};
    use prism_matrix::Cell;
    let track = editor.track();
    let revision = editor.session().revision();
    let patch = editor.session().prism_patch(track);
    let frame = editor.session().synth_telemetry(track);
    let lang = ui_language();
    let control = |id: String, label: String, edit, active: bool| {
        button(crate::gpui::SharedString::from(id), label)
            .min_h(px(44.))
            .min_w(px(44.))
            .when(active, |b| b.bg(rgb(palette().selected)))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.edit(|editor| editor.edit_prism_matrix(track, revision, edit), cx)
            }))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .flex_none()
        .child(format!(
            "{} ({}/{MAX_MOD_ROUTES})",
            Key::PrismTabMatrix.get(lang),
            patch.modulations.len()
        ))
        .child(history_controls(cx))
        .when(patch.modulations.len() < MAX_MOD_ROUTES, |d| {
            d.child(control(
                "prism-mod-add".into(),
                Key::PrismModAddRoute.get(lang).into(),
                MatrixEdit::Add,
                false,
            ))
        })
        .children(
            prism_matrix::rows(
                &patch.modulations,
                frame.as_ref().map_or(&[][..], |f| &f.mod_outputs[..]),
                |key| {
                    parameters
                        .iter()
                        .find(|(d, _)| d.key == key)
                        .map(|(d, _)| auris_i18n::audio::parameter(&d.name, lang).to_string())
                },
            )
            .map(|(idx, route, target, level)| {
                div()
                    .flex()
                    .flex_wrap()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .p(px(6.))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(palette().selected))
                    .child(format!("#{}", idx + 1))
                    .children(
                        prism_matrix::cells(idx, route, target, lang)
                            .into_iter()
                            .map(|cell| match cell {
                                Cell::Arrow => div().child("→").into_any_element(),
                                Cell::Depth(text) => div().child(text).into_any_element(),
                                Cell::Meter => div()
                                    .w(px(46.))
                                    .h(px(6.))
                                    .rounded_sm()
                                    .bg(rgb(palette().selected))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(level.abs().clamp(0., 1.)))
                                            .bg(rgb(palette().text)),
                                    )
                                    .into_any_element(),
                                Cell::Control {
                                    id,
                                    label,
                                    edit,
                                    active,
                                    quiet,
                                } => control(id, label, edit, active)
                                    .when(quiet && !active, |b| {
                                        b.border_1().border_color(rgb(palette().selected))
                                    })
                                    .into_any_element(),
                            }),
                    )
            }),
        )
}

fn prism_rack(
    editor: &Editor,
    parameters: &[(ParamDescriptor, f32)],
    preview: Option<(ParamTarget, f32)>,
    binding: Option<Binding>,
    cx: &Context<PianoRoll>,
) -> Div {
    let track = editor.track();
    let revision = editor.session().revision();
    let order = editor.session().prism_patch(track).fx_order;
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .flex_none()
        .child(Key::PrismFxOrderHint.get(ui_language()))
        .child(history_controls(cx))
        .children(prism_fx::slots(&order).map(|slot| {
            let pos = slot.position;
            let arrow = |to: usize| {
                let (id, label) = if to < pos {
                    ("prism-fx-left", "←")
                } else {
                    ("prism-fx-right", "→")
                };
                button((id, pos), label)
                    .min_w(px(44.))
                    .min_h(px(44.))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit(|editor| editor.move_prism_fx(track, revision, pos, to), cx)
                    }))
            };
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .children(slot.previous.map(arrow))
                        .child(slot.label)
                        .children(slot.next.map(arrow)),
                )
                .children(
                    std::iter::once(slot.enable)
                        .chain(slot.parameters.iter().copied())
                        .filter_map(|key| {
                            let (descriptor, value) =
                                parameters.iter().find(|(p, _)| p.key == key)?;
                            Some(binding_row(
                                ParamTarget::Instrument {
                                    track,
                                    param: descriptor.id,
                                },
                                descriptor.clone(),
                                *value,
                                preview,
                                binding,
                                cx,
                            ))
                        }),
                )
        }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Binding {
    pub(super) track: auris_session::prelude::TrackId,
    pub(super) revision: u64,
    pub(super) source: auris_session::prism::ModSource,
}

/// Armed rows replace the slider so a binding tap cannot also change its value.
pub(super) fn binding_row(
    target: ParamTarget,
    descriptor: ParamDescriptor,
    stored: f32,
    preview: Option<(ParamTarget, f32)>,
    binding: Option<Binding>,
    cx: &Context<PianoRoll>,
) -> Div {
    if let Some(b) = binding
        && !descriptor.read_only
        && !matches!(
            control_for(&descriptor),
            ParamControl::Toggle | ParamControl::Choice
        )
    {
        let label = auris_i18n::audio::parameter(&descriptor.name, ui_language()).to_owned();
        return div().flex_none().child(
            button(
                ("prism-bind", descriptor.id.index()),
                format!("{} → {}", b.source.short_label(), label),
            )
            .w_full()
            .min_h(px(44.))
            .on_click(cx.listener(move |view, _, _, cx| {
                if view.prism_binding != Some(b) {
                    return;
                }
                view.prism_binding = None;
                view.edit(
                    |editor| {
                        editor
                            .prism_session(b.track, b.revision)?
                            .bind_prism_modulation(
                                b.track,
                                b.revision,
                                b.source,
                                &descriptor.key,
                            )?;
                        Ok(())
                    },
                    cx,
                )
            })),
        );
    }
    parameter_row(target, descriptor, stored, preview, cx)
}

pub(super) fn parameter_row(
    target: ParamTarget,
    descriptor: ParamDescriptor,
    stored: f32,
    preview: Option<(ParamTarget, f32)>,
    cx: &Context<PianoRoll>,
) -> Div {
    let param = descriptor.id;
    let value = preview
        .filter(|(active, _)| *active == target)
        .map_or(stored, |(_, value)| value);
    let label = auris_i18n::audio::parameter(&descriptor.name, ui_language()).to_owned();
    let readout = param_widget::format_param(&descriptor, value, ui_language());
    let row = div().flex().flex_col().gap(px(4.)).flex_shrink_0();
    if descriptor.read_only {
        return row.child(label).child(readout);
    }
    let menu_descriptor = descriptor.clone();
    let label = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().flex_1().min_w_0().child(label))
        .child(
            button(("param-actions", param.index()), "⋯").on_click(cx.listener(
                move |view, _, window, cx| {
                    view.open_parameter_choice(
                        target,
                        menu_descriptor.clone(),
                        stored,
                        true,
                        window,
                        cx,
                    );
                },
            )),
        );
    match control_for(&descriptor) {
        ParamControl::Toggle => {
            let next = descriptor.next_discrete_value(value);
            row.child(label)
                .child(
                    button(("toggle", param.index()), readout).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.edit(|editor| editor.set_parameter(target, next), cx)
                        },
                    )),
                )
        }
        ParamControl::Choice if !descriptor.choices.is_empty() => row.child(label).child(
            div()
                .id(("choice", param.index()))
                .flex()
                .items_center()
                .gap(px(8.))
                .w_full()
                .h(px(36.))
                .px(px(12.))
                .rounded_full()
                .border_1()
                .border_color(rgb(palette().border))
                .bg(rgb(palette().sunken))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(bounded_picker_label(readout)),
                )
                .child(
                    canvas(
                        |_, _, _| {},
                        |bounds, (), window, _| {
                            let origin = bounds.origin;
                            let mut chevron = PathBuilder::stroke(px(1.25));
                            chevron.move_to(origin + point(px(2.), px(4.)));
                            chevron.line_to(origin + point(px(6.), px(8.)));
                            chevron.line_to(origin + point(px(10.), px(4.)));
                            if let Ok(path) = chevron.build() {
                                window.paint_path(path, rgb(palette().muted));
                            }
                        },
                    )
                    .size(px(12.))
                    .flex_none(),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_parameter_choice(
                        target,
                        descriptor.clone(),
                        value,
                        false,
                        window,
                        cx,
                    );
                })),
        ),
        _ => row
            .child(label)
            .child(value_bar(target, descriptor, value, readout, cx)),
    }
}

pub(super) struct ParameterChoice {
    actions: Option<f32>,
    target: ParamTarget,
    descriptor: ParamDescriptor,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
}

impl PianoRoll {
    fn open_parameter_choice(
        &mut self,
        target: ParamTarget,
        descriptor: ParamDescriptor,
        value: f32,
        actions: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = descriptor.choice_index(value);
        let scroll = UniformListScrollHandle::new();
        if let Some(index) = selected {
            scroll.scroll_to_item_strict(index, ScrollStrategy::Center);
        }
        let previous_focus = window.focused(cx);
        let focus = cx.focus_handle();
        focus_choice(window, Some(&focus), cx);
        self.parameter_choice = Some(ParameterChoice {
            actions: actions.then_some(value),
            target,
            descriptor,
            selected,
            scroll,
            focus,
            previous_focus,
        });
        cx.notify();
    }

    pub(super) fn close_parameter_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self.parameter_choice.take() else {
            return;
        };
        focus_choice(window, choice.previous_focus.as_ref(), cx);
        cx.notify();
    }

    fn parameter_actions(&self, choice: &ParameterChoice, value: f32, cx: &Context<Self>) -> Div {
        let target = choice.target;
        let descriptor = &choice.descriptor;
        let mut rows = div()
            .id("parameter-actions")
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(5.));
        let Ok(editor) = &self.editor else {
            return div();
        };
        let session = editor.session();
        let offer = self
            .arrangement
            .automation
            .offer(target, session.is_automated(target));
        let curve = session.automation().lane(target).map(|lane| lane.curve);
        for (index, (action, key, checked)) in
            param_widget::parameter_actions(offer, curve).enumerate()
        {
            // Automation owns the value until the lane is cleared.
            let writable =
                !offer.written || !matches!(action, ParamAction::Set | ParamAction::Reset);
            let label = key.get(ui_language());
            let enabled = writable && (cfg!(target_os = "android") || action != ParamAction::Set);
            let descriptor = descriptor.clone();
            rows = rows.child(
                button(("parameter-action", index), label)
                    .flex_shrink_0()
                    .when(checked == Some(true), |b| b.bg(rgb(palette().selected)))
                    .when(!enabled, |b| b.opacity(0.45))
                    .when(enabled, |b| {
                        b.on_click(cx.listener(move |view, _, window, cx| {
                            view.close_parameter_choice(window, cx);
                            match action {
                                ParamAction::Set => {
                                    #[cfg(target_os = "android")]
                                    {
                                        let title =
                                            crate::gpui_text_input::DialogTitle::new(|lang| {
                                                format!(
                                                    "{} ({} – {})",
                                                    auris_i18n::audio::parameter(
                                                        &descriptor.name,
                                                        lang
                                                    ),
                                                    param_widget::format_param(
                                                        &descriptor,
                                                        descriptor.min,
                                                        lang
                                                    ),
                                                    param_widget::format_param(
                                                        &descriptor,
                                                        descriptor.max,
                                                        lang
                                                    )
                                                )
                                            });
                                        view.request_editor_text(
                                            title,
                                            &value.to_string(),
                                            move |editor, text| {
                                                let value = param_widget::parse_param_value(text)
                                                    .ok_or_else(|| {
                                                    messages::not_a_number(ui_language(), text)
                                                })?;
                                                editor.set_parameter(target, value)
                                            },
                                            cx,
                                        );
                                    }
                                }
                                ParamAction::Reset => view.edit(
                                    |editor| editor.set_parameter(target, descriptor.default),
                                    cx,
                                ),
                                ParamAction::Lane(track) if offer.showing => {
                                    view.arrangement.automation.hide_lane(track);
                                    cx.notify();
                                }
                                ParamAction::Lane(_) => view.show_automation_lane(target, cx),
                                ParamAction::Curve(shape) => view.edit(
                                    |editor| editor.change_automation_curve(target, shape),
                                    cx,
                                ),
                                ParamAction::Clear => {
                                    view.edit(|editor| editor.clear_automation(target), cx)
                                }
                            }
                        }))
                    }),
            );
        }
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(px(6.))
            .child(param_widget::format_param(descriptor, value, ui_language()))
            .child(rows)
    }

    pub(super) fn render_parameter_choice(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let choice = self.parameter_choice.as_ref()?;
        // The virtual list and its rows must agree after a font scale change.
        let row_height = px(38.).max(window.rem_size() * 1.8);
        let help_height = (window.viewport_size().height * 0.16).min(px(72.));
        let target = choice.target;
        let selected_index = choice.selected;
        let descriptor = choice.descriptor.clone();
        let count = descriptor.choices.len();
        let list = uniform_list(
            "param-choices-scroll",
            count,
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| {
                        let label =
                            auris_i18n::audio::choice(&descriptor.choices[index], ui_language())
                                .to_owned();
                        let value = descriptor.discrete_value(index);
                        let selected = selected_index == Some(index);
                        div()
                            .id(("param-choice", index))
                            .w_full()
                            .h(row_height)
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(10.))
                            .rounded(px(5.))
                            .when(selected, |row| row.bg(rgb(palette().selected)))
                            .child(div().w(px(16.)).child(if selected { "✓" } else { "" }))
                            .child(
                                div()
                                    .h_full()
                                    .flex_1()
                                    .min_w_0()
                                    .child(bounded_picker_label(label)),
                            )
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.close_parameter_choice(window, cx);
                                if !selected {
                                    view.edit(|editor| editor.set_parameter(target, value), cx);
                                }
                            }))
                    })
                    .collect()
            }),
        )
        .w_full()
        .h(row_height * count as f32)
        .min_h_0();
        #[cfg(target_os = "android")]
        let list = list.track_scroll(&choice.scroll);
        #[cfg(not(target_os = "android"))]
        let list = list.track_scroll(choice.scroll.clone());

        let menu = div()
            .w_full()
            .max_w(px(420.))
            .max_h(relative(0.8))
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded_lg()
            .bg(rgb(palette().background))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(row_height)
                            .child(bounded_picker_label(
                                auris_i18n::audio::parameter(
                                    &choice.descriptor.name,
                                    ui_language(),
                                )
                                .to_owned(),
                            )),
                    )
                    .child(
                        button(
                            "close-param-choices",
                            auris_i18n::Key::Cancel.get(ui_language()),
                        )
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.close_parameter_choice(window, cx)
                        })),
                    ),
            )
            .when(!choice.descriptor.description.is_empty(), |menu| {
                let text = auris_i18n::audio::parameter_description(
                    &choice.descriptor.description,
                    ui_language(),
                );
                menu.child(
                    div()
                        .id("parameter-help")
                        .max_h(help_height)
                        .overflow_y_scroll()
                        .child(parameter_help(text.to_owned())),
                )
            })
            .child(match choice.actions {
                Some(value) => self.parameter_actions(choice, value, cx).into_any_element(),
                None => list.into_any_element(),
            });
        Some(
            div()
                .id("param-choice-menu")
                .absolute()
                .inset_0()
                .occlude()
                .track_focus(&choice.focus)
                .flex()
                .items_center()
                .justify_center()
                .px(px(14.))
                .bg(Rgba {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.55,
                })
                .on_key_down(
                    cx.listener(|view, event: &crate::gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            cx.stop_propagation();
                            view.close_parameter_choice(window, cx);
                        }
                    }),
                )
                .child(menu),
        )
    }
}

fn focus_choice(window: &mut Window, handle: Option<&FocusHandle>, _cx: &mut Context<PianoRoll>) {
    #[cfg(target_os = "android")]
    match handle {
        Some(handle) => window.focus(handle, _cx),
        None => window.blur(_cx),
    }
    #[cfg(not(target_os = "android"))]
    match handle {
        Some(handle) => window.focus(handle),
        None => window.blur(),
    }
}

fn value_bar(
    target: ParamTarget,
    descriptor: ParamDescriptor,
    value: f32,
    readout: String,
    cx: &Context<PianoRoll>,
) -> impl IntoElement {
    let key = match target {
        ParamTarget::TrackGain(_) | ParamTarget::MasterGain => ("gain", 0),
        ParamTarget::TrackPan(_) | ParamTarget::MasterPan => ("pan", 0),
        _ => ("slider", descriptor.id.index()),
    };
    slider_bar(
        key,
        target,
        descriptor,
        value,
        readout,
        SliderSize::Fixed(px(32.)),
        cx,
    )
}

pub(super) fn slider_look() -> SliderLook {
    SliderLook {
        radius: px(5.),
        background: rgb(palette().sunken).into(),
        border: rgb(palette().border).into(),
        edge: rgb(palette().border).into(),
        accent: rgb(palette().accent).into(),
        ink: rgb(palette().text).into(),
    }
}

pub(super) enum SliderSize {
    Fixed(Pixels),
    Graph(f32),
}

pub(super) fn slider_bar(
    id: impl Into<ElementId>,
    target: ParamTarget,
    descriptor: ParamDescriptor,
    value: f32,
    readout: String,
    size: SliderSize,
    cx: &Context<PianoRoll>,
) -> Stateful<Div> {
    let (height, scale) = match size {
        SliderSize::Fixed(height) => (height, None),
        SliderSize::Graph(zoom) => (px(24. * zoom), Some(zoom)),
    };
    let widget = div()
        .id(id)
        .relative()
        .flex()
        .w_full()
        .h(height)
        .child(slider_face_with_scale(
            descriptor.normalize(value),
            slider_fill_for(&descriptor),
            readout.into(),
            slider_look(),
            scale,
        ));
    pointer_input(widget, cx, move |view, area, phase, position, cx| {
        if area.size.width <= px(0.) {
            return;
        }
        let fraction = ((position.x - area.origin.x) / area.size.width).clamp(0., 1.);
        let value = descriptor.denormalize(fraction);
        let active = view
            .parameter_preview
            .is_some_and(|(current, _)| current == target);
        match phase {
            Pointer::Start => view.parameter_preview = Some((target, value)),
            Pointer::Move if active => view.parameter_preview = Some((target, value)),
            Pointer::End if active => {
                view.parameter_preview = None;
                view.edit(|editor| editor.set_parameter(target, value), cx);
            }
            Pointer::Cancel if active => view.parameter_preview = None,
            _ => return,
        }
        cx.notify();
    })
}

#[cfg(any(test, target_os = "android"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SliderAxis {
    Adjust,
    Scroll(Pixels),
}

#[cfg(any(test, target_os = "android"))]
fn slider_axis(dx: Pixels, dy: Pixels, offset: Pixels) -> Option<SliderAxis> {
    if dx.abs().max(dy.abs()) < px(5.) {
        None
    } else if dy.abs() > dx.abs() {
        Some(SliderAxis::Scroll(offset))
    } else {
        Some(SliderAxis::Adjust)
    }
}

// GPUI offers touch drags on contact, before the direction is known. Keep
// vertical motion on the list even when the starting slider scrolls away.
#[cfg(target_os = "android")]
fn slider_scroll_capture(cx: &Context<PianoRoll>) -> impl IntoElement {
    use crate::gpui::{DispatchPhase, TouchDragEvent, TouchPhase};
    let capture = cx.listener(|view, event: &TouchDragEvent, _, cx| {
        if event.phase == TouchPhase::Started {
            view.slider_axis = None;
            return;
        }
        if view.slider_axis.is_none()
            && view.performance_preview.is_none()
            && !view.chain.dragging()
            && view.parameter_preview.is_none()
        {
            return;
        }
        let delta = event.position - event.start_position;
        let mut offset = view.parameter_scroll.offset();
        let axis = view
            .slider_axis
            .or_else(|| slider_axis(delta.x, delta.y, offset.y));
        view.slider_axis = match event.phase {
            TouchPhase::Ended | TouchPhase::Cancelled => None,
            _ => axis,
        };
        if let Some(SliderAxis::Scroll(start)) = axis {
            view.performance_preview = None;
            view.chain.cancel_drag();
            view.parameter_preview = None;
            offset.y = (start + delta.y).clamp(-view.parameter_scroll.max_offset().y, px(0.));
            view.parameter_scroll.set_offset(offset);
            cx.stop_propagation();
            cx.notify();
        }
    });
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    capture(event, window, cx);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
#[test]
fn slider_scroll_distinguishes_jitter_from_a_vertical_swipe() {
    assert_eq!(slider_axis(px(1.), px(3.), px(-20.)), None);
    assert_eq!(
        slider_axis(px(4.), px(-15.), px(-20.)),
        Some(SliderAxis::Scroll(px(-20.)))
    );
    assert_eq!(
        slider_axis(px(-15.), px(4.), px(-20.)),
        Some(SliderAxis::Adjust)
    );
}

#[cfg(test)]
#[test]
fn performance_pickers_keep_the_parent_offset_only_within_the_inspector() {
    for detail in [
        Panel::AddTechnique,
        Panel::StrumClock,
        Panel::UpstrokeCount,
        Panel::EnsembleGroup,
        Panel::GhostTarget,
        Panel::GhostPattern,
    ] {
        assert!(Panel::Performance.keeps_inspector_position(detail));
        assert!(detail.keeps_inspector_position(Panel::Performance));
        assert!(!detail.keeps_inspector_position(Panel::Parameters));
    }
    assert!(!Panel::Parameters.keeps_inspector_position(Panel::Performance));
}
