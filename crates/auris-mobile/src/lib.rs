//! Native entry points for the Android editor.

#![warn(missing_docs)]

#[cfg(any(test, all(target_os = "android", target_arch = "aarch64")))]
mod android_cpu;

#[cfg(any(target_os = "android", test))]
mod editor;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[path = "../../auris-gpui/src/ui/effect_view/effect_picture.rs"]
mod effect_picture;

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[path = "../../auris-gpui/src/ui/agent_arguments.rs"]
mod agent_arguments;
#[cfg(all(test, not(target_os = "android")))]
#[path = "gpui_agent/connection.rs"]
mod agent_connection;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[path = "../../auris-gpui/src/ui/agent_limits.rs"]
mod agent_limits;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod agent_midi;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod agent_modes;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[path = "../../auris-gpui/src/ui/agent_provider_ui.rs"]
mod agent_provider_ui;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod agent_reply;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[path = "../../auris-gpui/src/ui/agent_selection.rs"]
mod agent_selection;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[path = "../../auris-gpui/src/ui/agent_stream.rs"]
mod agent_stream;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[path = "../../auris-gpui/src/ui/agent_tool_events.rs"]
mod agent_tool_events;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod agent_tool_history;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod auto_sing;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod leap_bank;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod preview_gate;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod queued_selection;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod range_worker;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod voice_catalog;

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod agent_markdown;

#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
#[path = "../../auris-gpui/src/ui/agent_messages.rs"]
mod agent_messages;

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod dictionary;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod document_result;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod projects;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod voice_import;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod workspace_files;

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod workshop_files;
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod workshop_tools;

#[cfg(target_os = "android")]
mod android;

#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
#[path = "../../auris-gpui/src/i18n/agent_errors.rs"]
mod agent_errors;
#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
#[path = "../../auris-gpui/src/ui/attachment_feedback.rs"]
mod attachment_feedback;
#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
mod gpui_agent;
#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
#[path = "../../auris-gpui/src/ui/map_tabs.rs"]
mod map_tabs;
#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
#[path = "../../auris-gpui/src/ui/sound_scan.rs"]
mod sound_scan;

#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
#[path = "../../auris-gpui/src/glass_palette.rs"]
mod glass_palette;
#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
mod gpui_android;
#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
#[path = "../../auris-gpui/src/log_ring.rs"]
mod logbook;

#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
mod gpui_audio_focus;

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod music_route;

#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
mod gpui_document_picker;
#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
mod gpui_file_exchange;
#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
mod gpui_microphone;

#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
mod gpui_project_picker;

#[cfg(all(test, not(target_os = "android")))]
#[path = "../../auris-gpui/src/ui/effect_view/echo.rs"]
mod echo;
#[cfg(all(test, not(target_os = "android")))]
#[path = "../../auris-gpui/src/ui/effect_view/filter_plot.rs"]
mod filter_plot;
#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
mod gpui_roll;
#[cfg(all(test, not(target_os = "android")))]
#[path = "../../auris-gpui/src/ui/effect_view/grains.rs"]
mod grains;
#[cfg(all(test, not(target_os = "android")))]
#[path = "../../auris-gpui/src/ui/effect_view/motion.rs"]
mod motion;
#[cfg(all(test, not(target_os = "android")))]
#[path = "../../auris-gpui/src/ui/effect_view/numbers.rs"]
mod numbers;
#[cfg(all(test, not(target_os = "android")))]
#[path = "../../auris-gpui/src/ui/resonance_plot.rs"]
mod resonance_plot;
#[cfg(all(test, not(target_os = "android")))]
#[path = "../../auris-gpui/src/ui/effect_view/ring.rs"]
mod ring;
#[cfg(all(test, not(target_os = "android")))]
#[path = "../../auris-gpui/src/ui/effect_view/stereo_field.rs"]
mod stereo_field;
#[cfg(all(test, not(target_os = "android")))]
#[path = "gpui_vibration_orbit.rs"]
mod vibration_orbit;

#[cfg(all(test, not(target_os = "android"), not(feature = "gpui-desktop-probe")))]
#[path = "gpui_preview_keys.rs"]
mod preview_keys;
#[cfg(all(test, not(target_os = "android"), not(feature = "gpui-desktop-probe")))]
#[path = "gpui_ruler_labels.rs"]
mod ruler_labels;
#[cfg(all(test, not(target_os = "android"), not(feature = "gpui-desktop-probe")))]
#[path = "gpui_track_viewport.rs"]
mod track_viewport;

#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
mod gpui_text_input;

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
mod dialog_title;

#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
use gpui_mobile::gpui;

// Host library tests compile the editor without an Android window or the example binary.
#[cfg(all(
    test,
    not(target_os = "android"),
    any(feature = "gpui-experiment", feature = "gpui-desktop-probe")
))]
#[path = "gpui_editor_tests.rs"]
mod gpui_roll;
