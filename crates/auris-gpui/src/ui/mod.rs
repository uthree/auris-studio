//! Views that make up the DAW window.
//!
//! The panel modules add `impl` blocks to [`crate::app::AurisApp`] rather than defining their own
//! gpui entities: one owner is simpler than synchronising the shared project and engine state.
//! [`tooltip`] owns GPUI tooltip lifetimes. [`reference_piano_roll`] hosts the same note editor
//! on an independent session, keeping conversational references outside the song.
//! Self-contained controls such as [`reasoning_picker`] own transient focus and presentation
//! state, while conversation preferences and the document stay with the application.

pub mod agent_chat;
pub(crate) mod agent_components;
pub mod analyser;
pub mod arrangement;
mod arrangement_paint;
pub(crate) mod attachment_preview;
pub(crate) mod audio_player;
pub mod automation;
pub(crate) mod chat_commands;
pub mod commands;
pub(crate) mod comments;
pub mod context_menu;
mod convert;
#[cfg(test)]
mod design_language_tests;
pub mod drop;
pub mod drum_assignments;
pub mod drum_editor;
pub mod drum_pads;
pub mod drums;
pub mod envelope;
pub mod event_list;
pub(crate) mod expression;
pub mod icons;
pub(crate) mod inline_edit;
pub mod inspector;
pub(crate) mod key_face;
pub mod layer;
pub mod library;
pub mod lint;
pub mod log_panel;
pub mod menu_bar;
mod meter_widget;
pub(crate) mod missing_assets;
pub mod mixer;
pub(crate) mod mixer_graph;
pub(crate) mod music_analysis;
pub(crate) mod note_snap;
pub mod paint;
pub mod palette;
mod param_widget;
pub mod part;
mod part_recipe;
pub mod performance;
pub mod performance_presets;
pub(crate) mod physical_bodies;
pub(crate) mod physical_model;
pub(crate) mod physical_stage;
pub mod piano_roll;
pub(crate) mod pitch_performance;
pub mod plugin_editor;
pub mod plugin_window;
mod portrait_image;
pub(crate) mod project_chooser;
pub mod prompt;
pub(crate) mod provider_logo;
pub(crate) mod reasoning_picker;
pub(crate) mod reference_piano_roll;
pub(crate) mod resonance_view;
pub(crate) mod rhythm_grid;
mod roll_grid;
mod roll_note;
pub(crate) use roll_note::AUDITION_VELOCITY;
mod recording_ui;
pub mod root;
pub(crate) mod sample_map;
pub(crate) mod score_layer;
pub mod scrollbars;
pub mod selection;
mod selection_geometry;
pub(crate) mod silent_export;
pub mod singer;
pub(crate) mod singer_portrait;
pub(crate) mod song_workshop;
mod soundfont_picker;
pub(crate) mod spectrogram;
pub mod status_bar;
pub(crate) mod strum;
pub(crate) mod synth_edit;
pub(crate) mod synth_view;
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
pub(crate) mod updates;
pub(crate) mod video_export;
pub(crate) mod visualizer;
pub(crate) mod voice_shelf;
pub(crate) mod volume_contour;
pub mod widgets;
