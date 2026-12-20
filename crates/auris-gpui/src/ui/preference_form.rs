//! Shared fields and actions for correcting Workshop preferences.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::workshop::Selection;
use gpui::{Div, IntoElement, Pixels, div, prelude::*};

pub(crate) fn alternatives(original: &Selection) -> Vec<(usize, String, String)> {
    original
        .alternatives
        .iter()
        .enumerate()
        .map(|(i, d)| (i, d.title.clone(), d.description.clone()))
        .collect()
}

pub(crate) fn valid_choice(original: &Selection, context: &str, chosen: usize) -> bool {
    !context.trim().is_empty() && chosen < original.alternatives.len()
}

pub(crate) fn actions(gap: Pixels, cancel: impl IntoElement, save: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap(gap)
        .child(cancel)
        .child(save)
}
