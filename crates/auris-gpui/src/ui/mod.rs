//! Views that make up the DAW window.
//!
//! The panel modules add `impl` blocks to [`crate::app::AurisApp`] rather than defining their own
//! gpui entities: one owner is simpler than synchronising the shared project and engine state.
//! [`tooltip`] owns GPUI tooltip lifetimes.
//!
//! Note: Several helper modules still live in this directory without being declared here because
//! `crates/auris-mobile` includes them directly via `#[path = "../../auris-gpui/src/ui/..."]`
//! (e.g. `agent_selection`,
//! `agent_stream`, `agent_tool_events`, `agent_usage`,
//! `agent_vocal_progress`, `attachment_feedback`, `workshop_ui`).

mod about;
// Shared with `crates/auris-mobile` via `#[path]`; desktop only uses the settings-window helpers.
#[allow(dead_code)]
pub(crate) mod agent_limits;
pub(crate) mod agent_provider_ui;
// Shared with `crates/auris-mobile` via `#[path]`; desktop uses Atelier message bubbles in AI Workshop.
#[allow(dead_code)]
pub(crate) mod agent_messages;
pub(crate) mod agent_terminal;
// Exercise Android approval and transcript helpers without linking them into the desktop app.
#[cfg(test)]
#[allow(dead_code)]
mod agent_approval;
#[cfg(test)]
#[allow(dead_code)]
mod agent_arguments;
#[cfg(test)]
#[allow(dead_code)]
mod agent_transcript;
// Shared with `crates/auris-mobile` via `#[path]`; desktop uses translated effort labels for CLI pickers.
#[allow(dead_code)]
pub(crate) mod reasoning_options;
// Shared with `crates/auris-mobile` via `#[path]`; desktop uses model discovery/formatting in AI Workshop.
pub mod analyser;
pub mod arrangement;
mod arrangement_paint;
mod audio_clip_ui;
pub(crate) mod audio_export_ui;
pub(crate) mod audio_process;
pub(crate) mod audio_process_ui;
pub mod automation;
mod automation_geometry;
mod balance_ui;
mod canvas_text;
mod caption_ui;
mod colour_swatch;
pub mod commands;
pub(crate) mod comments;
pub mod context_menu;
mod convert;
#[cfg(test)]
mod design_language_tests;
pub(crate) mod diffsinger_form;
pub mod drop;
pub mod drum_assignments;
pub mod drum_editor;
mod drum_map_label;
mod drum_pad_ui;
pub mod drum_pads;
pub(crate) mod drum_search;
pub mod drums;
pub(crate) mod dynamics;
pub(crate) mod effect_view;
pub mod envelope;
mod envelope_ui;
pub mod event_list;
mod export_report;
#[allow(dead_code)]
pub(crate) mod expression;
pub(crate) mod glissando;
mod graph_paint;
pub mod history_panel;
pub(crate) mod history_ui;
pub mod icons;
pub(crate) mod inline_edit;
pub mod inspector;
pub(crate) mod key_face;
pub mod layer;
mod layer_shape_ui;
pub mod library;
pub mod lint;
pub mod log_panel;
pub(crate) mod map_tabs;
pub mod menu_bar;
mod meter_widget;
pub(crate) mod midi_ui;
pub(crate) mod missing_assets;
pub mod mixer;
pub(crate) mod mixer_graph;
mod mixer_note_ui;
mod mixer_routing_ui;
#[allow(dead_code)]
#[path = "agent_chat/model_search.rs"]
pub(crate) mod model_search;
pub(crate) mod music_analysis;
mod music_analysis_ui;
pub(crate) mod note_snap;
pub mod paint;
pub mod palette;
pub(crate) mod param_widget;
pub mod part;
mod part_recipe;
#[allow(dead_code)]
pub mod performance;
#[allow(dead_code)]
mod performance_dials;
pub mod performance_presets;
pub(crate) mod performance_slots;
pub(crate) mod physical_bodies;
pub(crate) mod physical_model;
pub(crate) mod physical_stage;
pub mod piano_roll;
mod picker_label;
#[allow(dead_code)]
pub(crate) mod pitch_performance;
pub mod plugin_editor;
pub mod plugin_window;
pub(crate) mod preference_form;
mod preset_picker;
mod prism_graphs;
mod prism_lfo;
pub(crate) mod prism_ui;
mod prism_wave;
// Shared with `crates/auris-mobile` via `#[path]`; desktop uses it for AI Workshop candidate audition.
#[allow(dead_code)]
pub(crate) mod preview_player;
mod problems_ui;
mod progression_ui;
pub(crate) mod project_chooser;
pub mod prompt;
pub(crate) mod provider_logo;
pub(crate) mod resonance_view;
mod resonant_shapes;
pub(crate) mod rhythm_grid;
mod roll_drum;
mod roll_glissando;
mod roll_grid;
mod roll_note;
pub(crate) mod roll_singing;
mod sample_map_ui;
mod score_preview;
pub(crate) mod session_error;
mod sfx_designer;
mod sfx_designer_ui;
mod start_navigation;
mod technique_choices;
mod track_edits;
mod tuning_ui;
pub(crate) mod voice_policy;
pub(crate) mod voicevox_form;
pub(crate) use roll_note::AUDITION_VELOCITY;
pub(crate) mod drum_map;
pub(crate) mod recording_ui;
mod recovery_ui;
pub mod root;
pub(crate) mod sample_map;
pub(crate) mod score_layer;
pub mod scrollbars;
pub mod selection;
mod selection_geometry;
pub(crate) mod silent_export;
mod silent_export_ui;
pub mod singer;
pub(crate) mod singer_labels;
pub(crate) mod singer_portrait;
pub(crate) mod singer_schedule;
mod soundfont_picker;
pub(crate) mod spectrogram;
mod spectrogram_ui;
pub mod status_bar;
mod structure_ui;
#[allow(dead_code)]
pub(crate) mod strum;
pub(crate) mod synth_edit;
pub(crate) mod synth_view;
#[allow(dead_code)]
pub mod techniques;
pub mod text_area;
pub mod text_field;
pub(crate) mod text_input;
pub(crate) mod timbre_map;
mod time_axis;
pub mod timeline;
pub mod title_bar;
pub mod tooltip;
pub(crate) mod track_grid;
pub mod transport_bar;
mod transport_position;
mod tuning;
pub mod typing_panel;
pub(crate) mod untuned;
pub(crate) mod updates;
pub(crate) mod video_export;
pub(crate) mod visualizer;
mod voice_finder;
pub(crate) mod voice_map;
pub(crate) mod voice_shelf;
pub mod widgets;
