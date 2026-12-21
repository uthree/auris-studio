//! Recovery dialog content shared by the desktop and Android frontends.

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Div, IntoElement, div, prelude::*, px};
use std::path::Path;

use auris_i18n::{Key, Language, messages};
use auris_session::RecoverySnapshot;

pub(super) fn name(snapshot: &RecoverySnapshot, language: Language) -> String {
    snapshot
        .project_name()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| Key::RecoveryUntitled.get(language))
        .to_owned()
}

pub(super) fn body(source: Option<&Path>, language: Language) -> String {
    source.map_or_else(
        || Key::RecoveryUnsavedBody.get(language).to_owned(),
        |source| messages::recovery_from(language, source.display().to_string()),
    )
}

/// Keep the entire project name and explanation together inside the scroll area.
/// The decision buttons stay outside it even when the name spans many lines.
pub(super) fn content(title: Div, explanation: impl IntoElement) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(8.))
        .child(title.w_full().whitespace_normal().flex_shrink_0())
        .child(explanation)
}
