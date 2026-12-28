//! Compile the editor against the same controls used by both GPUI frontends.
//! Only the desktop probe brings the GPUI widget dependency into host tests.
#![allow(dead_code)]

#[cfg(feature = "gpui-desktop-probe")]
#[path = "../../auris-gpui/src/ui/layer_shape_ui.rs"]
pub(crate) mod layer_shape_ui;
#[cfg(feature = "gpui-desktop-probe")]
#[path = "../../auris-gpui/src/ui/missing_assets.rs"]
pub(crate) mod missing_assets;
#[cfg(feature = "gpui-desktop-probe")]
#[path = "../../auris-gpui/src/ui/param_widget.rs"]
mod param_widget;
#[path = "../../auris-gpui/src/ui/part_recipe.rs"]
pub(crate) mod part_recipe;
#[path = "../../auris-gpui/src/ui/track_edits.rs"]
pub(crate) mod track_edits;

pub(crate) fn ui_language() -> auris_i18n::Language {
    auris_i18n::Language::from_system()
}
