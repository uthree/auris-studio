use auris_i18n::Language;

#[cfg(target_os = "android")]
static DEVICE_LANGUAGE: std::sync::RwLock<Option<Language>> = std::sync::RwLock::new(None);

#[cfg(target_os = "android")]
pub(super) fn update_language(tag: &str) -> bool {
    let language = Language::from_locale(tag).unwrap_or_default();
    let mut current = DEVICE_LANGUAGE.write().unwrap_or_else(|e| e.into_inner());
    current.replace(language) != Some(language)
}

pub(crate) fn open_project_first() -> &'static str {
    auris_i18n::Key::MobileOpenProjectFirst.get(ui_language())
}

fn failure_text(error: &(dyn std::error::Error + 'static)) -> String {
    error
        .downcast_ref::<auris_session::SessionError>()
        .map_or_else(
            || error.to_string(),
            |e| session_error::error_text(e, ui_language()),
        )
}

pub(crate) fn ui_language() -> Language {
    #[cfg(target_os = "android")]
    {
        DEVICE_LANGUAGE
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .unwrap_or_default()
    }
    #[cfg(not(target_os = "android"))]
    {
        static PREVIEW: std::sync::LazyLock<Language> =
            std::sync::LazyLock::new(Language::from_system);
        *PREVIEW
    }
}

#[cfg(target_os = "android")]
use std::time::Duration;

use auris_session::prelude::{EffectSlotId, ParamTarget, Ticks, TrackId};

#[cfg(target_os = "android")]
use crate::gpui::Task;
use crate::{
    editor::{Editor, Result},
    gpui::{Context, Div, ElementId, SharedString, Stateful, Window, div, prelude::*, px, rgb},
};

#[cfg(target_os = "android")]
#[path = "gpui_projects.rs"]
mod projects;

#[cfg(target_os = "android")]
#[path = "gpui_settings.rs"]
mod settings;
#[cfg(target_os = "android")]
#[path = "gpui_startup.rs"]
mod startup;

#[cfg(target_os = "android")]
#[path = "gpui_project_share.rs"]
mod project_share;
#[cfg(target_os = "android")]
#[path = "gpui_workspace.rs"]
mod workspace;

#[cfg(target_os = "android")]
#[path = "gpui_audio_export.rs"]
mod audio_export;

#[cfg(target_os = "android")]
#[path = "gpui_audio_clip.rs"]
mod audio_clip;

#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/audio_clip_ui.rs"]
mod audio_clip_ui;

#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/audio_process_ui.rs"]
mod audio_process_ui;

#[cfg(target_os = "android")]
#[path = "gpui_export_progress.rs"]
mod export_progress;

#[cfg(any(target_os = "android", test))]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[path = "../../auris-gpui/src/ui/audio_export_ui.rs"]
mod audio_export_ui;

#[cfg(target_os = "android")]
#[path = "gpui_video_export.rs"]
mod video_export;

#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/video_export_ui.rs"]
mod video_export_ui;

#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/silent_export_ui.rs"]
mod silent_export_ui;

#[cfg(target_os = "android")]
#[path = "gpui_back.rs"]
mod back;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/crash_offer.rs"]
mod crash_offer;
#[cfg(target_os = "android")]
#[path = "gpui_issue.rs"]
mod issue;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/issue_ui.rs"]
mod issue_ui;
#[cfg(target_os = "android")]
#[path = "gpui_recovery.rs"]
mod recovery;

#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/recovery_ui.rs"]
mod recovery_ui;

#[cfg(target_os = "android")]
#[path = "gpui_media.rs"]
mod media;

#[path = "gpui_controls.rs"]
mod controls;
#[cfg(target_os = "android")]
#[path = "gpui_curve_lane.rs"]
mod curve_lane;
#[cfg(target_os = "android")]
#[path = "gpui_event_list.rs"]
mod event_list;
#[path = "../../auris-gpui/src/ui/meter_widget.rs"]
mod meter_widget;
#[path = "gpui_mixer.rs"]
mod mixer;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/mixer_routing_ui.rs"]
mod mixer_routing_ui;
#[path = "gpui_performance.rs"]
mod performance;
#[path = "gpui_performance_chain.rs"]
mod performance_chain;
#[path = "../../auris-gpui/src/ui/performance_slots.rs"]
mod performance_slots;
#[cfg(target_os = "android")]
#[path = "gpui_pins.rs"]
mod pins;
#[cfg(target_os = "android")]
#[path = "gpui_routing.rs"]
mod routing;
#[cfg(target_os = "android")]
#[path = "gpui_signal_flow.rs"]
mod signal_flow;
use controls::Panel;

#[path = "gpui_arrangement.rs"]
mod arrangement;
#[path = "../../auris-gpui/src/ui/arrangement_paint.rs"]
mod arrangement_paint;
#[path = "gpui_audio.rs"]
mod audio;
#[path = "gpui_automation.rs"]
mod automation;
#[path = "../../auris-gpui/src/ui/automation_geometry.rs"]
mod automation_geometry;
#[path = "../../auris-gpui/src/ui/effect_view/cabinet_shape.rs"]
mod cabinet_shape;
use cabinet_ui::Drawing as CabinetGraph;
#[path = "gpui_cabinet.rs"]
mod cabinet_ui;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/colour_swatch.rs"]
mod colour_swatch;
#[cfg(target_os = "android")]
#[path = "gpui_drum_analysis.rs"]
mod drum_analysis;
#[path = "../../auris-gpui/src/ui/effect_view/echo.rs"]
mod echo;
#[path = "gpui_echo.rs"]
mod echo_ui;
#[path = "gpui_envelope.rs"]
mod envelope;
#[path = "../../auris-gpui/src/ui/envelope_ui.rs"]
mod envelope_ui;
#[path = "../../auris-gpui/src/ui/effect_view/filter_plot.rs"]
mod filter_plot;
#[path = "gpui_filter.rs"]
mod filter_ui;
#[path = "../../auris-gpui/src/ui/effect_view/frequency.rs"]
mod frequency;
#[path = "../../auris-gpui/src/ui/effect_view/grains.rs"]
mod grains;
#[path = "gpui_grains.rs"]
mod grains_ui;
#[path = "../../auris-gpui/src/ui/graph_paint.rs"]
mod graph_paint;
#[path = "gpui_harmony.rs"]
mod harmony;
#[path = "gpui_history.rs"]
mod history;
#[path = "../../auris-gpui/src/ui/history_ui.rs"]
pub(crate) mod history_ui;
#[path = "gpui_lfo.rs"]
mod lfo;
#[path = "../../auris-gpui/src/ui/effect_view/motion.rs"]
mod motion;
#[path = "gpui_motion.rs"]
mod motion_ui;
#[path = "../../auris-gpui/src/ui/effect_view/numbers.rs"]
mod numbers;
#[path = "gpui_osc.rs"]
mod osc;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/preview_player.rs"]
mod preview_player;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/preview_timeline.rs"]
mod preview_timeline;
#[path = "../../auris-gpui/src/ui/prism_graphs.rs"]
mod prism_graphs;
#[path = "../../auris-gpui/src/ui/prism_lfo.rs"]
mod prism_lfo;
#[path = "../../auris-gpui/src/ui/prism_wave.rs"]
mod prism_wave;
#[path = "gpui_problems.rs"]
mod problems;
#[path = "../../auris-gpui/src/ui/problems_ui.rs"]
pub(crate) mod problems_ui;
#[path = "../../auris-gpui/src/ui/progression_ui.rs"]
mod progression_ui;
#[path = "../../auris-gpui/src/ui/resonance_plot.rs"]
mod resonance_plot;
#[path = "gpui_resonance.rs"]
mod resonance_ui;
#[path = "../../auris-gpui/src/ui/resonant_shapes.rs"]
mod resonant_shapes;
#[path = "../../auris-gpui/src/ui/effect_view/ring.rs"]
mod ring;
#[path = "gpui_ring.rs"]
mod ring_ui;
#[path = "gpui_shaper.rs"]
mod shaper_ui;
#[path = "../../auris-gpui/src/ui/effect_view/stereo_field.rs"]
mod stereo_field;
use crate::effect_picture;
#[path = "gpui_spatial.rs"]
mod spatial_ui;
#[path = "gpui_stereo.rs"]
mod stereo_ui;
#[path = "gpui_transfer.rs"]
mod transfer_ui;
#[path = "gpui_tuning.rs"]
mod tuning;
#[path = "../../auris-gpui/src/ui/tuning_ui.rs"]
mod tuning_ui;
#[path = "gpui_vibration.rs"]
pub(crate) mod vibration;
#[path = "gpui_vibration_orbit.rs"]
mod vibration_orbit;
#[cfg(target_os = "android")]
#[path = "gpui_workshop.rs"]
mod workshop;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/workshop_ui.rs"]
mod workshop_ui;
#[cfg(target_os = "android")]
pub(super) use workshop::workshop_button;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/about.rs"]
mod about;
#[path = "../../auris-gpui/src/ui/balance_ui.rs"]
mod balance_ui;
#[path = "../../auris-gpui/src/ui/drum_pad_ui.rs"]
mod drum_pad_ui;
#[path = "gpui_layer.rs"]
mod layer;
#[cfg(target_os = "android")]
pub(crate) use layer::shape_summary;
#[path = "../../auris-gpui/src/ui/export_report.rs"]
mod export_report;
#[path = "../../auris-gpui/src/ui/layer_shape_ui.rs"]
pub(crate) mod layer_shape_ui;
#[cfg(target_os = "android")]
#[path = "gpui_midi.rs"]
mod midi;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/midi_ui.rs"]
mod midi_ui;
#[path = "../../auris-gpui/src/ui/missing_assets.rs"]
pub(crate) mod missing_assets;
#[cfg(target_os = "android")]
#[path = "gpui_music_analysis.rs"]
mod music_analysis;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/music_analysis_ui.rs"]
mod music_analysis_ui;
#[path = "gpui_note_grid.rs"]
mod note_grid;
#[cfg(target_os = "android")]
pub(crate) use note_grid::NoteDrag;
#[path = "../../auris-gpui/src/ui/canvas_text.rs"]
mod canvas_text;
#[path = "../../auris-gpui/src/ui/param_widget.rs"]
mod param_widget;
#[path = "gpui_part.rs"]
mod part;
#[path = "../../auris-gpui/src/ui/part_recipe.rs"]
pub(crate) mod part_recipe;
#[path = "../../auris-gpui/src/ui/performance_dials.rs"]
mod performance_dials;
#[path = "../../auris-gpui/src/ui/picker_label.rs"]
mod picker_label;
#[path = "gpui_pointer_input.rs"]
pub(crate) mod pointer_input;
#[path = "../../auris-gpui/src/ui/preference_form.rs"]
mod preference_form;
#[path = "../../auris-gpui/src/ui/preset_picker.rs"]
pub(super) mod preset_picker;
#[cfg(target_os = "android")]
#[path = "gpui_recording.rs"]
mod recording;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/recording_ui.rs"]
mod recording_ui;
#[cfg(target_os = "android")]
#[path = "gpui_reference_take.rs"]
mod reference_take;
#[path = "../../auris-gpui/src/ui/roll_drum.rs"]
mod roll_drum;
#[path = "../../auris-gpui/src/ui/roll_glissando.rs"]
mod roll_glissando;
#[path = "../../auris-gpui/src/ui/roll_grid.rs"]
mod roll_grid;
#[path = "../../auris-gpui/src/ui/roll_note.rs"]
mod roll_note;
#[path = "../../auris-gpui/src/ui/roll_singing.rs"]
mod roll_singing;
#[path = "gpui_ruler_labels.rs"]
mod ruler_labels;
#[path = "../../auris-gpui/src/ui/sample_map_ui.rs"]
mod sample_map_ui;
#[path = "gpui_sampler.rs"]
mod sampler;
#[path = "../../auris-gpui/src/ui/score_preview.rs"]
mod score_preview;
#[path = "../../auris-gpui/src/ui/selection_geometry.rs"]
mod selection_geometry;
#[path = "../../auris-gpui/src/ui/session_error.rs"]
mod session_error;
#[path = "../../auris-gpui/src/ui/sfx_designer_ui.rs"]
pub(super) mod sfx_designer_ui;
#[cfg(target_os = "android")]
#[path = "gpui_singer.rs"]
mod singer;
#[cfg(any(target_os = "android", test))]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[path = "../../auris-gpui/src/ui/singer_labels.rs"]
pub(crate) mod singer_labels;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/singer_schedule.rs"]
mod singer_schedule;
#[path = "../../auris-gpui/src/ui/soundfont_picker.rs"]
mod soundfont_picker;
#[path = "gpui_soundfonts.rs"]
mod soundfonts;
#[cfg(target_os = "android")]
#[path = "gpui_spectrogram.rs"]
mod spectrogram;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/spectrogram_ui.rs"]
mod spectrogram_ui;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/structure_ui.rs"]
mod structure_ui;
#[path = "../../auris-gpui/src/ui/technique_choices.rs"]
mod technique_choices;
#[cfg(target_os = "android")]
#[path = "gpui_timbre_colours.rs"]
mod timbre_colours;
#[cfg(target_os = "android")]
#[path = "gpui_timbre_finder.rs"]
mod timbre_finder;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/timbre_track_colour.rs"]
mod timbre_track_colour;
#[allow(dead_code)]
#[path = "gpui_time_axis.rs"]
mod time_axis;
#[path = "gpui_timing.rs"]
mod timing;
#[path = "../../auris-gpui/src/ui/track_edits.rs"]
pub(crate) mod track_edits;
#[cfg(target_os = "android")]
#[path = "gpui_track_latch.rs"]
mod track_latch;
#[path = "gpui_track_viewport.rs"]
mod track_viewport;
#[path = "gpui_transport.rs"]
mod transport;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/voice_finder.rs"]
mod voice_finder;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/voice_policy.rs"]
mod voice_policy;
#[cfg(target_os = "android")]
#[path = "../../auris-gpui/src/ui/voicevox_form.rs"]
mod voicevox_form;
// The desktop probe uses the readout without opening Android text dialogs.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[path = "../../auris-gpui/src/ui/transport_position.rs"]
mod transport_position;

pub(super) struct PianoRoll {
    pub(super) editor: Result<Editor>,
    #[cfg(target_os = "android")]
    pub(super) agent: crate::gpui_agent::AgentPanel,
    #[cfg(target_os = "android")]
    pub(super) agent_poll: Option<Task<()>>,
    #[cfg(target_os = "android")]
    pub(super) retired_agent_images: Vec<std::sync::Arc<crate::gpui::RenderImage>>,
    #[cfg(target_os = "android")]
    projects: Option<crate::projects::ProjectLibrary>,
    #[cfg(target_os = "android")]
    project_browser: projects::ProjectBrowser,
    #[cfg(target_os = "android")]
    settings_page: Option<settings::Page>,
    #[cfg(target_os = "android")]
    settings_query: String,
    #[cfg(target_os = "android")]
    settings_search_height: Option<i32>,
    #[cfg(target_os = "android")]
    pub(super) startup_open: bool,
    #[cfg(target_os = "android")]
    startup_from_editor: bool,
    #[cfg(target_os = "android")]
    startup_keys: startup::Selection,
    #[cfg(target_os = "android")]
    android_app: android_activity::AndroidApp,
    #[cfg(target_os = "android")]
    back: back::Navigation,
    #[cfg(target_os = "android")]
    _viewed_project_listener: Task<()>,
    #[cfg(target_os = "android")]
    _generation_listener: Task<()>,
    #[cfg(target_os = "android")]
    _text_listener: Task<()>,
    #[cfg(target_os = "android")]
    document_transfer: Option<auris_i18n::Key>,
    #[cfg(target_os = "android")]
    audio_export: audio_export::AudioExportState,
    #[cfg(target_os = "android")]
    clip_processor: Option<audio_process_ui::ClipProcessor>,
    #[cfg(target_os = "android")]
    export_progress: Option<std::sync::Arc<export_progress::ExportProgress>>,
    #[cfg(target_os = "android")]
    video_export: video_export::VideoExportState,
    #[cfg(target_os = "android")]
    issue: Option<issue::Report>,
    #[cfg(target_os = "android")]
    reviewing_crash: bool,
    #[cfg(target_os = "android")]
    crash: Option<auris_session::diagnostics::CrashReport>,
    #[cfg(target_os = "android")]
    recovery: recovery::Recovery,
    #[cfg(target_os = "android")]
    autosave: recovery::Autosave,
    #[cfg(target_os = "android")]
    _autosave_watcher: Task<()>,
    #[cfg(target_os = "android")]
    chord_analysis: music_analysis_ui::MusicAnalysisState,
    #[cfg(target_os = "android")]
    drum_analysis: drum_analysis::DrumAnalysis,
    #[cfg(target_os = "android")]
    analysis_foreground: bool,
    #[cfg(target_os = "android")]
    background_lint: bool,
    #[cfg(target_os = "android")]
    _analysis_watcher: Task<()>,
    #[cfg(target_os = "android")]
    hum_analysis: music_analysis::HumAnalysis,
    #[cfg(target_os = "android")]
    singer: singer::SingerPanel,
    message: Option<SharedString>,
    audio: audio::AudioState,
    #[cfg(target_os = "android")]
    reference_take: Option<reference_take::Take>,
    #[cfg(target_os = "android")]
    midi: midi::MidiState,
    #[cfg(target_os = "android")]
    recording: recording::RecordingState,
    playhead: Option<Ticks>,
    count_in_beats: u32,
    transport_open: bool,
    #[cfg(target_os = "android")]
    last_clipped: bool,
    panel: Panel,
    soundfonts: soundfonts::SoundFontBrowser,
    lane_page: Option<(TrackId, usize)>,
    #[cfg(target_os = "android")]
    expanded_lane: Option<(TrackId, u64)>,
    roll_focus: crate::gpui::FocusHandle,
    grid: note_grid::GridState,
    #[cfg(target_os = "android")]
    event_list: event_list::EventList,
    #[cfg(target_os = "android")]
    curve_lane: curve_lane::CurveLane,
    #[cfg(target_os = "android")]
    pins: pins::Pins,
    arrangement: arrangement::ArrangementState,
    split_arrangement: bool,
    split_clips_active: bool,
    #[cfg(target_os = "android")]
    spectrograms: spectrogram::Spectrograms,
    #[cfg(target_os = "android")]
    timbre_colours: timbre_colours::TimbreColours,
    #[cfg(target_os = "android")]
    timbre_finder: timbre_finder::TimbreFinder,
    #[cfg(target_os = "android")]
    timbre_categories: timbre_finder::TimbreCategories,
    #[cfg(target_os = "android")]
    signal_flow: Option<signal_flow::SignalFlow>,
    prism_lfo: lfo::View,
    prism_osc: usize,
    prism_section: osc::Section,
    prism_frame: usize,
    prism_binding: Option<controls::Binding>,
    prism_page: Option<(auris_session::prelude::TrackId, controls::PrismPage)>,
    master_mixer: bool,
    effect_in_editor: Option<(Option<TrackId>, EffectSlotId)>,
    #[cfg(target_os = "android")]
    workshop: workshop::State,
    versions: history_ui::HistoryPanel,
    ignore_menu: Option<(u64, String)>,
    envelope_drag: Option<envelope::Drag>,
    parameter_scroll: crate::gpui::ScrollHandle,
    pad_list: Option<(auris_session::prelude::TrackId, bool)>,
    pad_choke: Option<(auris_session::prelude::TrackId, u8)>,
    sample_layers: Option<(auris_session::prelude::TrackId, usize)>,
    layer_drag: Option<layer::LayerDrag>,
    #[cfg(target_os = "android")]
    slider_axis: Option<controls::SliderAxis>,
    performance_added: Vec<(auris_session::prelude::ClipId, technique_choices::Technique)>,
    chain: performance_chain::State,
    performance_preview: Option<performance::Preview>,
    parameter_preview: Option<(ParamTarget, f32)>,
    parameter_choice: Option<controls::ParameterChoice>,
    part: part::PartState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectionAction {
    Nudge(bool),
    Transpose(i32),
    Quantize,
    Split,
    Join,
    Loop,
    SelectAll,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Delete,
    Cancel,
}

#[derive(Debug, PartialEq, Eq)]
enum RollShortcut {
    Selection(SelectionAction),
    Play,
    Save,
    Undo,
    Redo,
}

fn edit_shortcut(
    key: &str,
    clips: bool,
    alt: bool,
    secondary: bool,
    shift: bool,
    count: u8,
) -> Option<SelectionAction> {
    use SelectionAction::*;
    match (key, clips, alt, secondary, shift, count) {
        ("left" | "right", _, true, false, false, 1) => Some(Nudge(key == "right")),
        ("up" | "down", false, true, false, _, n) if n == 1 + u8::from(shift) => {
            let step = if shift { 12 } else { 1 };
            Some(Transpose(if key == "up" { step } else { -step }))
        }
        ("q", false, false, false, false, 0) => Some(Quantize),
        ("x", true, true, false, false, 1) => Some(Split),
        ("j", true, false, true, false, 1) => Some(Join),
        ("l", true, false, false, false, 0) => Some(Loop),
        _ => None,
    }
}

#[test]
fn editing_chords_follow_the_target_pane() {
    use SelectionAction::*;
    for clips in [true, false] {
        assert_eq!(
            edit_shortcut("left", clips, true, false, false, 1),
            Some(Nudge(false))
        );
        assert_eq!(
            edit_shortcut("right", clips, true, false, false, 1),
            Some(Nudge(true))
        );
        assert_eq!(edit_shortcut("left", clips, true, false, false, 2), None);
        assert_eq!(
            edit_shortcut("x", clips, true, false, false, 1),
            clips.then_some(Split)
        );
        assert_eq!(
            edit_shortcut("j", clips, false, true, false, 1),
            clips.then_some(Join)
        );
        assert_eq!(
            edit_shortcut("l", clips, false, false, false, 0),
            clips.then_some(Loop)
        );
        assert_eq!(
            edit_shortcut("q", clips, false, false, false, 0),
            (!clips).then_some(Quantize)
        );
        for (key, sign) in [("up", 1), ("down", -1)] {
            assert_eq!(
                edit_shortcut(key, clips, true, false, false, 1),
                (!clips).then_some(Transpose(sign))
            );
            assert_eq!(
                edit_shortcut(key, clips, true, false, true, 2),
                (!clips).then_some(Transpose(sign * 12))
            );
        }
    }
}

fn roll_shortcut(key: &str, secondary: bool, shift: bool, modifiers: u8) -> Option<RollShortcut> {
    match (key, secondary, shift, modifiers) {
        ("a", true, false, 1) => Some(RollShortcut::Selection(SelectionAction::SelectAll)),
        ("c", true, false, 1) => Some(RollShortcut::Selection(SelectionAction::Copy)),
        ("x", true, false, 1) => Some(RollShortcut::Selection(SelectionAction::Cut)),
        ("v", true, false, 1) => Some(RollShortcut::Selection(SelectionAction::Paste)),
        ("d", true, false, 1) => Some(RollShortcut::Selection(SelectionAction::Duplicate)),
        ("delete" | "backspace", false, false, 0) => {
            Some(RollShortcut::Selection(SelectionAction::Delete))
        }
        ("escape", false, false, 0) => Some(RollShortcut::Selection(SelectionAction::Cancel)),
        (" " | "space", false, false, 0) => Some(RollShortcut::Play),
        ("s", true, false, 1) => Some(RollShortcut::Save),
        ("z", true, false, 1) => Some(RollShortcut::Undo),
        ("z", true, true, 2) => Some(RollShortcut::Redo),
        _ => None,
    }
}

#[test]
fn roll_keys_require_exact_desktop_chords() {
    use RollShortcut::*;
    use SelectionAction::*;
    for (key, action) in [
        ("a", SelectAll),
        ("c", Copy),
        ("x", Cut),
        ("v", Paste),
        ("d", Duplicate),
    ] {
        assert_eq!(roll_shortcut(key, true, false, 1), Some(Selection(action)));
        assert_eq!(roll_shortcut(key, false, false, 0), None);
        assert_eq!(roll_shortcut(key, true, true, 2), None);
    }
    for key in ["delete", "backspace"] {
        assert_eq!(roll_shortcut(key, false, false, 0), Some(Selection(Delete)));
        assert_eq!(roll_shortcut(key, true, false, 1), None);
    }
    assert_eq!(
        roll_shortcut("escape", false, false, 0),
        Some(Selection(Cancel))
    );
    assert_eq!(roll_shortcut(" ", false, false, 0), Some(Play));
    assert_eq!(roll_shortcut("space", false, false, 0), Some(Play));
    assert_eq!(roll_shortcut("s", true, false, 1), Some(Save));
    assert_eq!(roll_shortcut("z", true, false, 1), Some(Undo));
    assert_eq!(roll_shortcut("z", true, true, 2), Some(Redo));
    assert_eq!(roll_shortcut("s", true, true, 2), None);
    assert_eq!(roll_shortcut("z", true, false, 2), None);
    assert_eq!(roll_shortcut("z", false, false, 0), None);
    assert_eq!(roll_shortcut(" ", false, true, 1), None);
}

impl PianoRoll {
    fn save_from_toolbar(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        self.save_current_project(cx);
        #[cfg(not(target_os = "android"))]
        self.edit(Editor::save, cx);
    }

    #[cfg(target_os = "android")]
    fn watch_generation_taps(cx: &mut Context<Self>) -> Task<()> {
        let incoming = crate::gpui_android::generation_taps();
        cx.spawn(async move |view, cx| {
            while let Ok(tap) = incoming.recv().await {
                if view
                    .update(cx, |view, cx| view.reveal_generation(tap, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    #[cfg(target_os = "android")]
    fn reveal_generation(
        &mut self,
        tap: crate::gpui_android::GenerationTap,
        cx: &mut Context<Self>,
    ) {
        // Never switch projects, discard an editor or approve a pending operation.
        if self.document_transfer.is_some()
            || self.project_browser.open
            || self.project_browser.about.is_some()
            || self.clip_processor.is_some()
            || !matches!(self.recovery.dialog, recovery::RecoveryDialog::Hidden)
            || self.reference_take.is_some()
            || self.workshop.open
            || matches!(
                self.settings_page,
                Some(settings::Page::Personalization { .. })
            )
        {
            return;
        }
        use crate::gpui_android::GenerationTap;
        // Follow the order in the combined notification. Never switch threads
        // for parked jobs: Workshop marks the working threads in its sidebar.
        let workshop = match tap {
            GenerationTap::Progress => !self.agent.busy && self.workshop.has_live_generation(),
            GenerationTap::Failure(token) => self.workshop.take_failure_tap(token),
        };
        if workshop {
            self.settings_page = None;
            if self.startup_open {
                self.open_workshop(cx);
            } else if self.editor.is_ok() && self.agent.can_open_workshop() {
                self.show_panel(Panel::Agent, cx);
                self.open_workshop(cx);
            }
        } else if !self.startup_open && self.editor.is_ok() && self.focus_notified_turn(tap) {
            self.settings_page = None;
            self.show_panel(Panel::Agent, cx);
        }
    }

    #[cfg(target_os = "android")]
    pub(crate) fn reveal_pending_approval(&mut self, cx: &mut Context<Self>) {
        if self.startup_open
            || self.document_transfer.is_some()
            || self.project_browser.open
            || self.project_browser.about.is_some()
            || self.workshop.open
            || matches!(
                self.settings_page,
                Some(settings::Page::Personalization { .. })
            )
            || self.clip_processor.is_some()
        {
            return;
        }
        if self.focus_agent_approval() {
            self.settings_page = None;
            self.show_panel(Panel::Agent, cx);
        }
    }

    pub(super) fn new(
        editor: Result<Editor>,
        #[cfg(target_os = "android")] projects: Option<crate::projects::ProjectLibrary>,
        #[cfg(target_os = "android")] android_app: android_activity::AndroidApp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(target_os = "android")]
        {
            cx.on_app_quit(|view, _| {
                view.preserve_interrupted_project();
                std::future::ready(())
            })
            .detach();
            cx.on_release(|view, _| view.preserve_interrupted_project())
                .detach();
        }
        cx.observe_window_activation(window, |view, window, cx| {
            #[cfg(target_os = "android")]
            {
                view.analysis_foreground = window.is_window_active();
                view.watch_music_route(cx);
                if !view.analysis_foreground {
                    view.poll_background_check(false, cx);
                }
            }
            #[cfg(target_os = "android")]
            {
                if !window.is_window_active() {
                    view.release_take_keys();
                    view.stop_reference_take(false, cx);
                }
                if view.reference_take.is_none() {
                    view.midi_foreground(window.is_window_active(), cx);
                }
            }
            if !window.is_window_active() && view.audio.active() {
                view.stop_audio(cx);
            }
        })
        .detach();
        #[cfg(target_os = "android")]
        cx.defer_in(window, |view, window, cx| {
            view.analysis_foreground = window.is_window_active();
            view.midi_foreground(window.is_window_active(), cx);
        });
        #[cfg(target_os = "android")]
        let startup_crash = android_app
            .internal_data_path()
            .and_then(|_| crash_offer::take_crash_offer());
        #[cfg(target_os = "android")]
        let (recovery, recovery_error) = recovery::Recovery::startup(projects.as_ref(), cx);
        #[cfg(target_os = "android")]
        let message = match &editor {
            Ok(editor) => editor.opening_notice().map(Into::into),
            Err(error) => Some(failure_text(error.as_ref()).into()),
        }
        .or_else(|| recovery_error.map(Into::into));
        #[cfg(target_os = "android")]
        let grid = projects
            .as_ref()
            .map(|p| note_grid::GridState::load(&p.roll_settings_path()))
            .unwrap_or_default();
        #[cfg(not(target_os = "android"))]
        let grid = note_grid::GridState::default();
        let roll_focus = cx.focus_handle();
        #[cfg(target_os = "android")]
        window.focus(&roll_focus, cx);
        #[cfg(not(target_os = "android"))]
        window.focus(&roll_focus);
        let panel = if editor.as_ref().is_ok_and(Editor::opens_in_arrangement) {
            Panel::Arrangement
        } else {
            Panel::Roll
        };
        Self {
            #[cfg(target_os = "android")]
            reference_take: None,
            #[cfg(target_os = "android")]
            midi: midi::MidiState::new(
                projects
                    .as_ref()
                    .map(crate::projects::ProjectLibrary::midi_settings_path),
            ),
            #[cfg(target_os = "android")]
            agent: crate::gpui_agent::AgentPanel::new(
                projects
                    .as_ref()
                    .map(crate::projects::ProjectLibrary::agent_settings_path),
                projects
                    .as_ref()
                    .map(crate::projects::ProjectLibrary::voices_directory),
            ),
            #[cfg(target_os = "android")]
            agent_poll: None,
            #[cfg(target_os = "android")]
            retired_agent_images: Vec::new(),
            #[cfg(target_os = "android")]
            project_browser: projects::ProjectBrowser::default(),
            #[cfg(target_os = "android")]
            settings_page: None,
            #[cfg(target_os = "android")]
            settings_query: String::new(),
            #[cfg(target_os = "android")]
            settings_search_height: None,
            #[cfg(target_os = "android")]
            startup_open: projects.is_some(),
            #[cfg(target_os = "android")]
            startup_from_editor: false,
            #[cfg(target_os = "android")]
            startup_keys: startup::Selection::default(),
            #[cfg(target_os = "android")]
            android_app,
            #[cfg(target_os = "android")]
            back: back::Navigation::new(window, cx),
            #[cfg(target_os = "android")]
            _viewed_project_listener: Self::watch_viewed_projects(cx),
            #[cfg(target_os = "android")]
            _generation_listener: Self::watch_generation_taps(cx),
            #[cfg(target_os = "android")]
            _text_listener: {
                let changes = crate::gpui_android::text_changes();
                cx.spawn(async move |view, cx| {
                    while changes.recv().await.is_ok() {
                        if view.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                })
            },
            #[cfg(target_os = "android")]
            document_transfer: None,
            #[cfg(target_os = "android")]
            audio_export: audio_export::AudioExportState::new(projects.as_ref()),
            #[cfg(target_os = "android")]
            export_progress: None,
            #[cfg(target_os = "android")]
            clip_processor: None,
            #[cfg(target_os = "android")]
            video_export: video_export::VideoExportState::new(projects.as_ref()),
            #[cfg(target_os = "android")]
            issue: None,
            #[cfg(target_os = "android")]
            reviewing_crash: false,
            #[cfg(target_os = "android")]
            crash: startup_crash,
            #[cfg(target_os = "android")]
            recovery,
            #[cfg(target_os = "android")]
            autosave: Default::default(),
            #[cfg(target_os = "android")]
            _autosave_watcher: Self::watch_autosave(cx),
            #[cfg(target_os = "android")]
            chord_analysis: Default::default(),
            #[cfg(target_os = "android")]
            drum_analysis: drum_analysis::DrumAnalysis::new(
                projects
                    .as_ref()
                    .map(crate::projects::ProjectLibrary::drum_maps_path),
            ),
            #[cfg(target_os = "android")]
            analysis_foreground: window.is_window_active(),
            #[cfg(target_os = "android")]
            background_lint: projects
                .as_ref()
                .and_then(|p| {
                    auris_session::settings::read_config_text(&p.background_lint_path()).ok()
                })
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or(true),
            #[cfg(target_os = "android")]
            _analysis_watcher: Self::watch_background_analysis(cx),
            #[cfg(target_os = "android")]
            hum_analysis: Default::default(),
            #[cfg(target_os = "android")]
            singer: Default::default(),
            #[cfg(target_os = "android")]
            spectrograms: Default::default(),
            #[cfg(target_os = "android")]
            timbre_colours: Default::default(),
            #[cfg(target_os = "android")]
            timbre_finder: Default::default(),
            #[cfg(target_os = "android")]
            timbre_categories: timbre_finder::TimbreCategories::load(
                projects
                    .as_ref()
                    .map(crate::projects::ProjectLibrary::timbre_icons_path),
            ),
            #[cfg(target_os = "android")]
            projects,
            editor,
            #[cfg(target_os = "android")]
            message,
            #[cfg(not(target_os = "android"))]
            message: None,
            audio: audio::AudioState::default(),
            #[cfg(target_os = "android")]
            recording: Default::default(),
            playhead: None,
            count_in_beats: 0,
            transport_open: false,
            #[cfg(target_os = "android")]
            last_clipped: false,
            panel,
            soundfonts: soundfonts::SoundFontBrowser::default(),
            lane_page: None,
            #[cfg(target_os = "android")]
            expanded_lane: None,
            grid,
            roll_focus,
            #[cfg(target_os = "android")]
            event_list: Default::default(),
            #[cfg(target_os = "android")]
            curve_lane: Default::default(),
            #[cfg(target_os = "android")]
            pins: pins::Pins::default(),
            arrangement: arrangement::ArrangementState::default(),
            split_arrangement: false,
            split_clips_active: false,
            #[cfg(target_os = "android")]
            signal_flow: None,
            prism_lfo: Default::default(),
            prism_osc: 0,
            prism_section: osc::Section::Osc(0),
            prism_frame: 0,
            prism_binding: None,
            prism_page: None,
            master_mixer: false,
            effect_in_editor: None,
            #[cfg(target_os = "android")]
            workshop: Default::default(),
            versions: Default::default(),
            ignore_menu: None,
            envelope_drag: None,
            parameter_scroll: crate::gpui::ScrollHandle::new(),
            pad_list: None,
            pad_choke: None,
            sample_layers: None,
            layer_drag: None,
            #[cfg(target_os = "android")]
            slider_axis: None,
            performance_added: Vec::new(),
            chain: Default::default(),
            performance_preview: None,
            parameter_preview: None,
            parameter_choice: None,
            part: part::PartState::default(),
        }
    }

    pub(super) fn edit(
        &mut self,
        operation: impl FnOnce(&mut Editor) -> Result<()>,
        cx: &mut Context<Self>,
    ) {
        self.edit_with_status(|editor| operation(editor).map(|()| None), cx);
    }

    pub(super) fn edit_with_status(
        &mut self,
        operation: impl FnOnce(&mut Editor) -> Result<Option<String>>,
        cx: &mut Context<Self>,
    ) {
        if let Ok(editor) = &mut self.editor {
            #[cfg(target_os = "android")]
            let before = (self.panel == Panel::DrumLanes).then(|| {
                let track = editor.track();
                (
                    track,
                    editor.session().drum_map_source(track),
                    editor.session().drum_assignments(track),
                )
            });
            self.message = match operation(editor) {
                Ok(status) => status.map(Into::into),
                Err(error) => Some(failure_text(error.as_ref()).into()),
            };
            #[cfg(target_os = "android")]
            if let Some((track, Some(source), map)) = before
                && editor.track() == track
                && editor.session().drum_map_source(track).as_ref() == Some(&source)
                && editor.session().drum_assignments(track) != map
                && let Err(error) = self.drum_analysis.remember(editor, track)
            {
                self.message = Some(failure_text(&error).into());
            }
            cx.notify();
        }
    }

    #[cfg(target_os = "android")]
    fn request_editor_text(
        &mut self,
        title: impl Into<crate::gpui_text_input::DialogTitle>,
        initial: &str,
        commit: impl FnOnce(&mut Editor, &str) -> Result<()> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.request_text(
            title,
            initial,
            move |view, value, cx| {
                view.edit(|editor| commit(editor, value), cx);
            },
            cx,
        );
    }

    #[cfg(target_os = "android")]
    fn request_text(
        &mut self,
        title: impl Into<crate::gpui_text_input::DialogTitle>,
        initial: &str,
        commit: impl FnOnce(&mut Self, &str, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.request_text_with_mode(title, initial, false, commit, cx);
    }

    #[cfg(target_os = "android")]
    fn request_text_with_mode(
        &mut self,
        title: impl Into<crate::gpui_text_input::DialogTitle>,
        initial: &str,
        multiline: bool,
        commit: impl FnOnce(&mut Self, &str, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.await_text(
            crate::gpui_text_input::request_text(title, initial, multiline),
            commit,
            cx,
        );
    }

    #[cfg(target_os = "android")]
    fn await_text(
        &mut self,
        request: std::result::Result<std::sync::mpsc::Receiver<Option<String>>, String>,
        commit: impl FnOnce(&mut Self, &str, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let receiver = match request {
            Ok(receiver) => receiver,
            Err(error) => {
                self.message = Some(error.into());
                cx.notify();
                return;
            }
        };
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(Duration::from_millis(55)).await;
                match receiver.try_recv() {
                    Ok(Some(value)) => {
                        let _ = view.update(cx, |view, cx| {
                            commit(view, &value, cx);
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    _ => break,
                }
            }
        })
        .detach();
    }
}

/// Space available to a conversation after system bars and window padding.
#[cfg(any(target_os = "android", test))]
#[derive(Clone, Copy)]
pub(crate) struct ConversationLayout {
    pub(crate) scroll_controls: bool,
    pub(crate) side_controls: bool,
    pub(crate) queue_height: crate::gpui::Pixels,
    pub(crate) composer_limit: crate::gpui::Pixels,
}

#[cfg(any(target_os = "android", test))]
impl ConversationLayout {
    #[cfg(target_os = "android")]
    pub(crate) fn split(
        self,
        id: &'static str,
        tools: impl IntoElement,
        conversation: impl IntoElement,
    ) -> Div {
        let sidebar = div()
            .id(id)
            .w(crate::gpui::relative(0.36))
            .flex_shrink_0()
            .min_h_0()
            .overflow_y_scroll()
            .child(tools);
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .child(sidebar)
            .child(conversation)
    }

    fn new(
        width: crate::gpui::Pixels,
        height: crate::gpui::Pixels,
        body: crate::gpui::Pixels,
    ) -> Self {
        let scroll_controls = height < px(640.) || body > px(18.);
        Self {
            scroll_controls,
            // Width already excludes insets and padding. A 36% sidebar at 580 dp
            // still leaves a phone-width conversation after the 8 dp gap.
            side_controls: scroll_controls && width >= px(580.) && width > height,
            // Cap the unfocused preview so long drafts and examples leave
            // space for the conversation even in a short landscape window.
            composer_limit: (height * 0.30).clamp(px(58.), px(104.)),
            queue_height: (height - px(616.)).clamp(px(112.), px(202.)),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ShortcutTarget {
    Notes,
    Clips,
}

// A mixer control is never a note editor. Only its visible arrangement
// neighbour can own editing keys, and only after an explicit press.
fn shortcut_target(
    panel: Panel,
    split: bool,
    clips_active: bool,
    track_list: bool,
) -> Option<ShortcutTarget> {
    match panel {
        Panel::Arrangement => Some(ShortcutTarget::Clips),
        Panel::Tracks if !track_list => Some(ShortcutTarget::Clips),
        Panel::Roll | Panel::Mixer if split && clips_active => Some(ShortcutTarget::Clips),
        Panel::Roll => Some(ShortcutTarget::Notes),
        _ => None,
    }
}

#[test]
fn split_shortcuts_never_edit_hidden_clips_or_mixer_notes() {
    use ShortcutTarget::*;
    for active in [false, true] {
        assert_eq!(
            shortcut_target(Panel::Roll, false, active, false),
            Some(Notes)
        );
        assert_eq!(shortcut_target(Panel::Mixer, false, active, false), None);
        assert_eq!(shortcut_target(Panel::Tracks, false, active, true), None);
        assert_eq!(
            shortcut_target(Panel::Tracks, false, active, false),
            Some(Clips)
        );
    }
    assert_eq!(shortcut_target(Panel::Mixer, true, false, false), None);
    assert_eq!(
        shortcut_target(Panel::Roll, true, false, false),
        Some(Notes)
    );
    for panel in [Panel::Roll, Panel::Mixer] {
        assert_eq!(shortcut_target(panel, true, true, false), Some(Clips));
    }
}

// Child controls may occlude the pane hitbox or consume the press. Observe
// the visible bounds during capture without taking the gesture from them.
fn split_focus_surface(clips: bool, cx: &Context<PianoRoll>) -> impl IntoElement + use<> {
    use crate::gpui::{DispatchPhase, MouseDownEvent, canvas};
    let activate = std::rc::Rc::new(cx.listener(move |view, _: &(), window, cx| {
        if view.parameter_choice.is_some() {
            return;
        }
        if (clips || view.panel == Panel::Roll) && !view.roll_focus.is_focused(window) {
            #[cfg(target_os = "android")]
            window.focus(&view.roll_focus, cx);
            #[cfg(not(target_os = "android"))]
            window.focus(&view.roll_focus);
        }
        if view.split_clips_active != clips {
            view.split_clips_active = clips;
            cx.notify();
        }
    }));
    canvas(
        |_, _, _| (),
        move |area, (), window, _| {
            let visible = area.intersect(&window.content_mask().bounds);
            let mouse = activate.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && visible.contains(&event.position) {
                    mouse(&(), window, cx);
                }
            });
            #[cfg(target_os = "android")]
            window.on_mouse_event(
                move |event: &crate::gpui::TouchDragEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture
                        && matches!(event.phase, crate::gpui::TouchPhase::Started)
                        && visible.contains(&event.start_position)
                    {
                        activate(&(), window, cx);
                    }
                },
            );
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

fn button_height(rem: crate::gpui::Pixels) -> crate::gpui::Pixels {
    px(TOUCH_TARGET).max(rem * BUTTON_MIN_REMS)
}

// Allow for three toolbar rows on wide screens and up to eight when wrapped.
// At large text sizes the home and transport groups also wrap earlier.
fn compact_navigation(
    width: crate::gpui::Pixels,
    height: crate::gpui::Pixels,
    rem: crate::gpui::Pixels,
) -> bool {
    let button = button_height(rem);
    let narrow = width < (rem * (500. / 16.)).max(px(500.));
    let wrap = (rem - px(16.)).max(px(0.)) * 4.;
    height < px(312.) + button * 3. || (narrow && height < px(352.) + button * 8. + wrap)
}

#[test]
fn navigation_reserves_editor_space_for_touch_targets_and_large_text() {
    let compact = |w, h, rem| compact_navigation(px(w), px(h), px(rem));
    assert!(compact(740., 340., 16.));
    assert!(!compact(500., 456., 16.));
    assert!(compact(340., 735., 16.));
    assert!(!compact(340., 736., 16.));
    assert!(compact(340., 736., 24.));
    assert!(compact(640., 610., 24.));
    assert!(!compact(1100., 600., 28.));
    assert!(compact(1100., 460., 32.));
}

// Measure in logical pixels. The same width drives note painting and hit testing.
fn tablet_panes(
    width: crate::gpui::Pixels,
    height: crate::gpui::Pixels,
) -> Option<(crate::gpui::Pixels, crate::gpui::Pixels)> {
    if width < px(1040.) || height < px(600.) || width <= height {
        return None;
    }
    let arrangement = (width * 0.45).min(px(720.));
    Some((arrangement, width - arrangement - px(8.)))
}

#[test]
fn tablet_panes_fit_without_squeezing_the_roll_in_small_windows() {
    assert!(tablet_panes(px(820.), px(1180.)).is_none());
    assert!(tablet_panes(px(1039.), px(800.)).is_none());
    assert!(tablet_panes(px(1200.), px(599.)).is_none());
    for w in [1040., 1180., 1600., 2048.] {
        let (arrangement, roll) = tablet_panes(px(w), px(740.)).unwrap();
        assert!(arrangement >= px(460.) && arrangement <= px(720.));
        assert!(roll >= px(560.));
        assert_eq!(arrangement + px(8.) + roll, px(w));
    }
}

#[test]
fn conversation_layout_reserves_room_for_the_composer() {
    let layout = |w, h, font| ConversationLayout::new(px(w), px(h), px(font));
    let phone = layout(412., 850., 16.);
    assert!(!phone.scroll_controls && !phone.side_controls);
    assert_eq!(phone.queue_height, px(202.));
    let landscape = layout(850., 330., 16.);
    assert!(landscape.scroll_controls && landscape.side_controls);
    assert_eq!(landscape.queue_height, px(112.));
    // 640 x 280 with the safe area and panel margins removed.
    assert!(layout(620., 196., 24.).side_controls);
    assert_eq!(phone.composer_limit, px(104.));
    assert!(layout(620., 196., 24.).composer_limit < px(60.));
    assert_eq!(layout(385., 160., 24.).composer_limit, px(58.));
    assert!(layout(580., 280., 24.).side_controls);
    assert!(!layout(579., 280., 24.).side_controls);
    let split = layout(385., 360., 16.);
    assert!(split.scroll_controls && !split.side_controls);
    assert!(layout(412., 850., 24.).scroll_controls);
}

#[cfg(target_os = "android")]
pub(crate) use crate::gpui_android::palette;

#[cfg(not(target_os = "android"))]
pub(crate) fn palette() -> crate::glass_palette::GlassPalette {
    crate::glass_palette::GlassPalette::new(true)
}

#[path = "../../auris-gpui/src/luminance.rs"]
mod luminance;

// Pick whichever ink gives the higher WCAG contrast on an opaque note or clip.
fn canvas_ink(fill: crate::gpui::Hsla) -> u32 {
    let c = fill.to_rgb();
    let light = luminance::luminance(c.r, c.g, c.b) + 0.05;
    if light / 0.05 >= 1.05 / light {
        0
    } else {
        0xffffff
    }
}

impl Render for PianoRoll {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "android")]
        window.set_rem_size(px(crate::gpui_android::body_size()));
        if let Ok(editor) = &mut self.editor {
            editor.cancel_stale_check();
            let visible = self.audio.active();
            #[cfg(target_os = "android")]
            let visible = visible
                && !self.startup_open
                && !self.project_browser.open
                && self.project_browser.about.is_none()
                && !self.workshop.open
                && self.settings_page.is_none()
                && self.document_transfer.is_none();
            editor.monitor_effect(
                self.effect_in_editor
                    .filter(|_| visible && self.panel == Panel::EffectParameters),
            );
            editor.monitor_prism(visible && self.panel == Panel::Parameters);
        }
        #[cfg(target_os = "android")]
        self.schedule_auto_sing(cx);
        #[cfg(target_os = "android")]
        self.poll_singer_portrait(window, cx);
        #[cfg(target_os = "android")]
        let (top, bottom, left, right) = {
            let safe = window.insets().safe_area;
            // Android can deliver the status bar inset after the first frame.
            (safe.top.max(px(24.)), safe.bottom, safe.left, safe.right)
        };
        #[cfg(not(target_os = "android"))]
        let (top, bottom, left, right) = (px(0.), px(0.), px(0.), px(0.));
        #[cfg(target_os = "android")]
        let layout = ConversationLayout::new(
            window.viewport_size().width - left - right - px(20.),
            window.viewport_size().height - top - bottom - px(24.),
            window.rem_size(),
        );
        let panel = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(palette().background))
            .text_color(rgb(palette().text))
            .pt(top + px(12.))
            .pb(bottom + px(12.))
            .pl(left + px(10.))
            .pr(right + px(10.))
            // Android draws light system icons over our edge-to-edge surface.
            // Keep the same dark safe areas as the editor, including on API 29.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(top)
                    .bg(rgb(0x17_1b_24)),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .h(bottom)
                    .bg(rgb(0x17_1b_24)),
            );
        #[cfg(target_os = "android")]
        {
            self.sync_back();
            self.video_export.release_previews(window);
            self.spectrograms.release_images(window);
            for image in self.retired_agent_images.drain(..) {
                if let Err(error) = window.drop_image(image) {
                    log::debug!("could not release an attachment preview: {error}");
                }
            }
        }
        #[cfg(target_os = "android")]
        if let Some(take) = &self.reference_take {
            return panel.child(self.render_reference_take(take, cx));
        }
        #[cfg(target_os = "android")]
        if let Some(label) = self.document_transfer {
            return if let Some(progress) = self
                .render_recovery_progress(cx)
                .or_else(|| self.render_export_progress(cx))
                .or_else(|| self.core_progress(cx))
            {
                panel.items_center().justify_center().child(progress)
            } else {
                panel.child(label.get(ui_language()))
            };
        }
        #[cfg(target_os = "android")]
        if let Some(report) = &self.issue {
            return panel.child(report.render(self.agent.workshop_preferences().is_ok(), cx));
        }
        #[cfg(target_os = "android")]
        if let Some(report) = &self.crash {
            use auris_i18n::Key;
            let lang = ui_language();
            if self.reviewing_crash {
                return panel
                    .gap(px(8.))
                    .child(Key::IssueCrashReport.get(lang))
                    .child(
                        div()
                            .id("crash-review")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .children(
                                auris_session::issue_report::bounded(&report.text, 60000)
                                    .lines()
                                    .map(|line| {
                                        div().flex_shrink_0().text_sm().child(line.to_owned())
                                    })
                                    .collect::<Vec<_>>(),
                            ),
                    )
                    .child(
                        button("report-crash", Key::CrashOfferReport.get(lang))
                            .on_click(cx.listener(|view, _, _, cx| view.start_issue(cx))),
                    )
                    .child(
                        button("close-crash-review", Key::CrashOfferDismiss.get(lang)).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.crash = None;
                                view.reviewing_crash = false;
                                cx.notify();
                            }),
                        ),
                    );
            }
            return panel
                .gap(px(12.))
                .child(
                    div()
                        .id("startup-crash-offer")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(crash_offer::message(
                            report,
                            lang,
                            div().text_color(rgb(palette().muted)),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(
                            button("startup-crash-report", Key::IssueReviewContext.get(lang))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.reviewing_crash = true;
                                    cx.notify();
                                })),
                        )
                        .child(
                            button("startup-crash-dismiss", Key::CrashOfferDismiss.get(lang))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.crash = None;
                                    cx.notify();
                                })),
                        ),
                );
        }
        #[cfg(target_os = "android")]
        if let Some(dialog) = self.render_recovery(cx) {
            return panel.items_center().justify_center().child(dialog);
        }
        #[cfg(target_os = "android")]
        if let Some(dialog) = self.render_audio_export(cx) {
            return panel.items_center().justify_center().child(dialog);
        }
        #[cfg(target_os = "android")]
        if let Some(dialog) = self.render_video_dialog(
            window.viewport_size().height - top - bottom - px(24.),
            window.rem_size(),
            cx,
        ) {
            return panel.items_center().justify_center().child(dialog);
        }
        #[cfg(target_os = "android")]
        if let Some(dialog) = self.render_clip_processor(cx) {
            return panel.items_center().justify_center().child(dialog);
        }
        #[cfg(target_os = "android")]
        let panel = panel.children(self.autosave.error.clone().map(|message| {
            div()
                .text_sm()
                .text_color(rgb(palette().warning))
                .truncate()
                .child(message)
        }));
        #[cfg(target_os = "android")]
        if let Some(page) = self.settings_page {
            return panel.child(self.render_settings(page, cx));
        }
        #[cfg(target_os = "android")]
        if (self.panel == Panel::Agent || self.workshop.open)
            && let Some(results) = self.live_search_results(cx)
        {
            return panel.child(results);
        }
        #[cfg(target_os = "android")]
        if self.startup_open && self.workshop.open {
            return panel.child(self.render_workshop(layout, cx));
        }
        #[cfg(target_os = "android")]
        if self.startup_open && !self.project_browser.open && self.project_browser.about.is_none() {
            return panel.child(self.render_startup(palette(), cx));
        }
        #[cfg(target_os = "android")]
        if self.projects.is_some()
            && (self.project_browser.open
                || self.project_browser.about.is_some()
                || self.editor.is_err())
        {
            return panel
                .children(self.message.clone().map(panel_message))
                .child(
                    self.render_projects(
                        window.viewport_size().width - left - right >= px(700.),
                        cx,
                    ),
                );
        }
        let Ok(_editor) = &self.editor else {
            return panel.children(self.editor.as_ref().err().map(ToString::to_string));
        };

        #[cfg(target_os = "android")]
        if self.panel == Panel::SignalFlow {
            return panel
                .child(self.render_signal_flow(window, cx))
                .children(self.message.clone().map(panel_message));
        }

        let width = window.viewport_size().width - left - right - px(20.);
        let available_height = window.viewport_size().height - top - bottom - px(24.);
        // A narrow portrait window needs extra rows for the toolbar and tabs.
        let compact = compact_navigation(width, available_height, window.rem_size());

        #[cfg(target_os = "android")]
        if self.panel == Panel::Roll && self.curve_lane.menu {
            return panel
                .child(self.render_curve_menu(window.rem_size(), cx))
                .children(self.message.clone().map(panel_message));
        }
        #[cfg(target_os = "android")]
        if self.panel == Panel::Roll && self.event_list_visible() && width < px(900.) {
            return panel
                .child(self.render_event_list(width, window, true, cx))
                .children(self.message.clone().map(panel_message));
        }
        #[cfg(target_os = "android")]
        // With curve strips open, the full transport and four tool rows can
        // crowd out the keyboard even above the usual compact breakpoint.
        let compact = compact
            || (self.panel == Panel::Roll
                && self.grid.source_curves_visible()
                && !self.event_list_visible()
                && window.viewport_size().height - top - bottom < px(600.));
        #[cfg(target_os = "android")]
        if self.panel == Panel::Roll && self.grid.source_curves_visible() && compact {
            let (font, height) = ruler_labels::event_metrics(window.rem_size().into());
            let tools = div()
                .id("curve-navigation")
                .min_w_0()
                .flex_shrink_0()
                .overflow_x_scroll()
                .text_size(px(font))
                .flex()
                .items_center()
                .gap(px(6.))
                .pb(px(4.))
                .child(
                    button(
                        "curve-projects",
                        auris_i18n::Key::MobileProjects.get(ui_language()),
                    )
                    .flex_shrink_0()
                    .min_h(px(height))
                    .on_click(cx.listener(|view, _, _, cx| view.show_projects(cx))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(auris_i18n::Key::PianoRoll.get(ui_language())),
                )
                .child(
                    button(
                        "curve-transport",
                        if self.audio.playing {
                            auris_i18n::Key::WorkshopStop.get(ui_language())
                        } else {
                            auris_i18n::Key::MobilePlay.get(ui_language())
                        },
                    )
                    .flex_shrink_0()
                    .min_h(px(height))
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_playback(cx))),
                )
                .child(
                    button("curve-save", auris_i18n::Key::CmdSave.get(ui_language()))
                        .flex_shrink_0()
                        .min_h(px(height))
                        .on_click(cx.listener(|view, _, _, cx| view.save_from_toolbar(cx))),
                );
            return panel
                .child(tools)
                .child(self.render_grid(window.rem_size(), width, compact, None, cx))
                .children(self.message.clone().map(panel_message));
        }
        let toggle_playback = cx.listener(|view, _, _, cx| view.toggle_playback(cx));
        #[cfg(target_os = "android")]
        let title = button(
            "agent-panel",
            auris_i18n::Key::AgentPanel.get(ui_language()),
        )
        .rounded(px(5.))
        .bg(rgb(if self.panel == Panel::Agent {
            palette().selected
        } else {
            palette().raised
        }))
        .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Agent, cx)));
        #[cfg(not(target_os = "android"))]
        let title = auris_i18n::Key::PianoRoll.get(ui_language());
        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .when(compact, |row| row.h(px(TOUCH_TARGET)))
            .when(!compact, |row| {
                row.flex_wrap().flex_none().gap(px(4.)).py(px(4.))
            })
            .min_h(crate::gpui::rems(1.9))
            .child(title)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .when(!compact, |controls| controls.flex_wrap())
                    .child(self.transport_readout(cx))
                    .child(
                        button(
                            "transport",
                            if self.audio.playing {
                                auris_i18n::Key::WorkshopStop.get(ui_language())
                            } else {
                                auris_i18n::Key::MobilePlay.get(ui_language())
                            },
                        )
                        .on_click(toggle_playback),
                    )
                    .child(
                        button("save", auris_i18n::Key::CmdSave.get(ui_language())).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.save_from_toolbar(cx);
                            }),
                        ),
                    ),
            );
        let panes = tablet_panes(width, window.viewport_size().height - top - bottom);
        let split_available = matches!(self.panel, Panel::Roll | Panel::Mixer) && panes.is_some();
        // Keep the split preference, but forget focus when its pane disappears.
        if !split_available {
            self.split_clips_active = false;
        }
        let tabs = div()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .pb(px(6.))
            .children(split_available.then(|| {
                let active = self.split_arrangement;
                #[cfg(target_os = "android")]
                let active = active && (self.panel != Panel::Roll || !self.event_list_visible());
                button(
                    "roll-arrangement-split",
                    auris_i18n::Key::MobileSplitArrangement.get(ui_language()),
                )
                .bg(rgb(if active {
                    palette().selected
                } else {
                    palette().raised
                }))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.split_arrangement = !active;
                    view.split_clips_active = false;
                    #[cfg(target_os = "android")]
                    {
                        if view.panel == Panel::Roll {
                            view.set_event_list(false);
                        }
                        if active {
                            view.spectrograms.cancel_render();
                        }
                    }
                    cx.notify();
                }))
            }))
            .children(Panel::ALL.into_iter().map(|tab| {
                let sound_subpanel = self.panel == Panel::SoundFonts;
                #[cfg(target_os = "android")]
                let sound_subpanel = sound_subpanel || self.panel == Panel::TimbreMap;
                button(("panel", tab as usize), tab.label())
                    .rounded(px(5.))
                    .bg(rgb(
                        if self.panel == tab || (tab == Panel::Sound && sound_subpanel) {
                            palette().selected
                        } else {
                            palette().raised
                        },
                    ))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.show_panel(tab, cx);
                    }))
            }));
        #[cfg(target_os = "android")]
        let projects = div()
            .flex()
            .when(!compact, |row| {
                row.flex_wrap()
                    .child(self.settings_button(cx))
                    .children(self.editor_start_button(auris_i18n::Key::BackToStart, cx))
            })
            .items_center()
            .gap(px(8.))
            .pb(px(4.))
            .child(
                button(
                    "projects",
                    auris_i18n::Key::MobileProjects.get(ui_language()),
                )
                .rounded(px(5.))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.show_projects(cx);
                })),
            )
            .child(div().flex_1().min_w_0().truncate().child(
                _editor.document().file_stem().map_or_else(
                    || auris_i18n::Key::DocumentUntitled.get(ui_language()).into(),
                    |name| name.to_string_lossy().into_owned(),
                ),
            ))
            .child(self.record_button(cx));
        let panel = if compact {
            let strip = div().flex().items_center().gap(px(10.));
            #[cfg(target_os = "android")]
            let strip = strip.gap(px(4.)).children(
                self.editor_start_button(auris_i18n::Key::MobileHome, cx)
                    .map(|b| b.px(px(6.))),
            );
            let strip = strip
                .child(toolbar.flex_none())
                .child(tabs.flex_nowrap().flex_none().pb(px(0.)));
            #[cfg(target_os = "android")]
            let strip = strip.child(
                projects
                    .flex_none()
                    .w((window.rem_size() * (300. / 16.)).max(px(300.)))
                    .pb(px(0.)),
            );
            let navigation = div().flex().items_center().flex_none().gap(px(4.));
            #[cfg(target_os = "android")]
            let navigation = navigation.child(self.settings_button(cx));
            panel
                .child(
                    navigation.child(
                        div()
                            .id("compact-navigation")
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .h(px(TOUCH_TARGET + 2.))
                            .min_h(crate::gpui::rems(1.9))
                            .overflow_x_scroll()
                            .child(strip.flex_none()),
                    ),
                )
                .children(self.transport_open.then(|| {
                    div()
                        .id("compact-transport")
                        .max_h(px(96.))
                        .overflow_y_scroll()
                        .child(self.transport_controls(cx))
                }))
        } else {
            #[cfg(target_os = "android")]
            let panel = panel.child(projects);
            panel
                .child(toolbar)
                .children(self.transport_open.then(|| {
                    div()
                        .id("transport-options")
                        .max_h((available_height * 0.2).min(px(180.)))
                        .overflow_y_scroll()
                        .child(self.transport_controls(cx))
                }))
                .child(tabs)
        };
        #[cfg(target_os = "android")]
        if self.panel == Panel::Agent {
            if self.workshop.open {
                return panel.child(self.render_workshop(layout, cx));
            }
            return panel.child(self.render_agent(layout, cx));
        }
        #[cfg(target_os = "android")]
        if self.panel == Panel::Analysis {
            return panel.child(self.render_music_analysis(cx));
        }
        #[cfg(target_os = "android")]
        if self.panel == Panel::AudioClip {
            return panel
                .child(self.render_audio_clip_options(cx))
                .children(self.message.clone().map(panel_message));
        }
        if self.panel == Panel::Automation {
            return panel.child(self.render_automation_choices(cx));
        }
        #[cfg(target_os = "android")]
        if self.panel == Panel::Roll && self.event_list_visible() {
            let table_width = px(ruler_labels::event_pane_width(
                width.into(),
                window.rem_size().into(),
            ));
            let table = self
                .render_event_list(table_width, window, false, cx)
                .flex_none()
                .w(table_width);
            return panel
                .child(
                    div().relative().flex_1().min_h_0().child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .gap(px(8.))
                            .child(self.render_grid(
                                window.rem_size(),
                                width - table_width - px(8.),
                                compact,
                                None,
                                cx,
                            ))
                            .child(table),
                    ),
                )
                .children(self.message.clone().map(panel_message));
        }
        #[cfg(target_os = "android")]
        let panel = panel.when(self.panel == Panel::Recording, |panel| {
            panel
                .track_focus(&self.roll_focus)
                .on_key_down(
                    cx.listener(|view, event: &crate::gpui::KeyDownEvent, window, cx| {
                        if view.roll_focus.is_focused(window)
                            && !event.is_held
                            && event.keystroke.modifiers.number_of_modifiers() == 0
                        {
                            view.play_take_key(&event.keystroke.key, true, cx);
                        }
                    }),
                )
                .on_key_up(cx.listener(|view, event: &crate::gpui::KeyUpEvent, _, cx| {
                    view.play_take_key(&event.keystroke.key, false, cx);
                }))
        });
        // Only the editing surface owns shortcuts. Dialogs, text entry and
        // the event list return above, and focused controls keep their keys.
        let track_timeline = self.panel == Panel::Tracks && !self.arrangement.track_list;
        let panel = panel.when(
            (track_timeline
                || matches!(self.panel, Panel::Roll | Panel::Arrangement)
                || (split_available && self.split_arrangement))
                && self.parameter_choice.is_none(),
            |panel| {
                panel.track_focus(&self.roll_focus).on_key_down(cx.listener(
                    move |view, event: &crate::gpui::KeyDownEvent, window, cx| {
                        if !view.roll_focus.is_focused(window) {
                            return;
                        }
                        let mods = event.keystroke.modifiers;
                        #[cfg(target_os = "android")]
                        let secondary = mods.secondary(cx);
                        #[cfg(not(target_os = "android"))]
                        let secondary = mods.secondary();
                        let Some(target) = shortcut_target(
                            view.panel,
                            split_available && view.split_arrangement,
                            view.split_clips_active,
                            view.arrangement.track_list,
                        ) else {
                            return;
                        };
                        let clips = target == ShortcutTarget::Clips;
                        let Some(action) = roll_shortcut(
                            &event.keystroke.key,
                            secondary,
                            mods.shift,
                            mods.number_of_modifiers(),
                        )
                        .or_else(|| {
                            edit_shortcut(
                                &event.keystroke.key,
                                clips,
                                mods.alt,
                                secondary,
                                mods.shift,
                                mods.number_of_modifiers(),
                            )
                            .map(RollShortcut::Selection)
                        }) else {
                            return;
                        };
                        cx.stop_propagation();
                        if event.is_held {
                            return;
                        }
                        match action {
                            RollShortcut::Selection(action) if clips => {
                                view.arrangement_selection_action(action, cx)
                            }
                            RollShortcut::Selection(action) => view.roll_note_action(action, cx),
                            RollShortcut::Play => view.toggle_playback(cx),
                            RollShortcut::Save => view.save_from_toolbar(cx),
                            RollShortcut::Undo => view.roll_history(Editor::undo, cx),
                            RollShortcut::Redo => view.roll_history(Editor::redo, cx),
                        }
                    },
                ))
            },
        );
        if track_timeline || self.panel == Panel::Arrangement {
            return panel
                .child(self.render_arrangement(width, available_height, window, cx))
                .children(self.message.clone().map(panel_message));
        }
        if split_available
            && self.split_arrangement
            && let Some((left, right)) = panes
        {
            let arrangement = self.render_arrangement(left, available_height, window, cx);
            let detail = if self.panel == Panel::Mixer {
                self.controls(window, cx)
            } else {
                self.render_grid(
                    window.rem_size(),
                    right,
                    false,
                    Some(&self.arrangement.split_roll_tools),
                    cx,
                )
                .into_any_element()
            };
            let pane = |id: &'static str, width, content: crate::gpui::AnyElement, clips: bool| {
                div()
                    .id(id)
                    .border_1()
                    .border_color(rgb(if self.split_clips_active == clips {
                        palette().accent
                    } else {
                        palette().border
                    }))
                    .relative()
                    .child(split_focus_surface(clips, cx))
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(width)
                    .min_h_0()
                    .overflow_hidden()
                    .child(content)
            };
            return panel
                .child(
                    div().relative().flex_1().min_h_0().child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .gap(px(8.))
                            .child(pane(
                                "split-arrangement",
                                left,
                                arrangement.into_any_element(),
                                true,
                            ))
                            .child(pane("split-detail", right, detail, false)),
                    ),
                )
                .children(self.message.clone().map(panel_message))
                .children(self.render_parameter_choice(window, cx));
        }
        if self.panel != Panel::Roll {
            let message = self.message.clone();
            #[cfg(target_os = "android")]
            let message = message.filter(|message| {
                self.panel != Panel::Sound
                    || !_editor.is_singer()
                    || message.as_ref() != auris_i18n::Key::SingerCancelling.get(ui_language())
            });
            let panel = panel.children(message.map(panel_message));
            return panel
                .child(self.controls(window, cx))
                .children(self.render_parameter_choice(window, cx));
        }
        panel
            .child(self.render_grid(window.rem_size(), width, compact, None, cx))
            .children(self.message.clone().map(panel_message))
    }
}

fn drum_page(
    track: TrackId,
    page: Option<(TrackId, usize)>,
    count: usize,
    size: usize,
) -> (usize, usize) {
    let pages = count.div_ceil(size).max(1);
    let current = page
        .filter(|(current, _)| *current == track)
        .map_or(0, |(_, page)| page);
    (current.min(pages - 1), pages)
}

fn drum_page_controls(track: TrackId, page: usize, pages: usize, cx: &Context<PianoRoll>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .flex_shrink_0()
        .max_w_full()
        .flex_wrap()
        .children(page.checked_sub(1).map(|previous| {
            button(
                "previous-lanes",
                auris_i18n::Key::MobilePrevious.get(ui_language()),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                #[cfg(target_os = "android")]
                {
                    view.expanded_lane = None;
                }
                view.grid.row_window = None;
                view.lane_page = Some((track, previous));
                cx.notify();
            }))
        }))
        .child(format!(
            "{} {} / {pages}",
            auris_i18n::Key::MobileLanes.get(ui_language()),
            page + 1
        ))
        .children((page + 1 < pages).then(|| {
            button("next-lanes", auris_i18n::Key::MobileNext.get(ui_language())).on_click(
                cx.listener(move |view, _, _, cx| {
                    #[cfg(target_os = "android")]
                    {
                        view.expanded_lane = None;
                    }
                    view.grid.row_window = None;
                    view.lane_page = Some((track, page + 1));
                    cx.notify();
                }),
            )
        }))
}

// Use vector chevrons even on phones whose text font lacks the disclosure glyphs.
pub(super) fn disclosure_button(
    id: impl Into<ElementId>,
    label: String,
    expanded: bool,
) -> Stateful<Div> {
    #[cfg(target_os = "android")]
    let icon: &'static [u8] = if expanded {
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M3 6l5 5 5-5" fill="none" stroke="black" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    } else {
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M6 3l5 5-5 5" fill="none" stroke="black" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    };
    #[cfg(target_os = "android")]
    let chevron = crate::gpui::svg().data(icon);
    // The desktop probe's GPUI only loads SVGs through an asset source.
    #[cfg(not(target_os = "android"))]
    let chevron = div().child(if expanded { "⌄" } else { "›" });
    button(id, "")
        .min_h(px(TOUCH_TARGET))
        .h_auto()
        .flex_shrink_0()
        .child(
            chevron
                .size(px(18.))
                .text_color(rgb(palette().text))
                .flex_shrink_0(),
        )
        .child(div().ml(px(5.)).min_w_0().child(label))
}

/// Keep the dismissal mark visible even when the sound or voice name is long.
#[cfg(target_os = "android")]
fn filter_chip(id: SharedString, label: String) -> Stateful<Div> {
    button_frame(id)
        .min_h(px(TOUCH_TARGET))
        .max_w_full()
        .gap(px(6.))
        .child(div().min_w_0().truncate().child(label))
        .child(div().flex_shrink_0().child("\u{d7}"))
}

pub(super) fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    button_frame(id).child(label.into())
}

// Long project names and diagnostics must leave room for the editor. A new
// message starts at the top even if the previous one was scrolled to the end.
fn panel_message(message: SharedString) -> Stateful<Div> {
    use std::hash::{DefaultHasher, Hash, Hasher};

    let mut hash = DefaultHasher::new();
    message.hash(&mut hash);
    div()
        .id(("panel-message", hash.finish() as usize))
        .w_full()
        .min_h_0()
        .max_h(crate::gpui::relative(0.18))
        .overflow_y_scroll()
        .child(message)
}

const TOUCH_TARGET: f32 = 48.;
const BUTTON_MIN_REMS: f32 = 1.65;

fn button_frame(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(12.))
        .min_w(px(TOUCH_TARGET))
        .h(px(TOUCH_TARGET))
        .min_h(crate::gpui::rems(BUTTON_MIN_REMS))
        .flex()
        .items_center()
        .rounded_full()
        .bg(rgb(palette().raised))
}
