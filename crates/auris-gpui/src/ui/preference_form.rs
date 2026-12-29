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

/// Explain exactly which local evidence will be removed before either UI commits it.
pub(crate) fn deletion_prompt(
    selection: Option<&Selection>,
    language: auris_i18n::Language,
) -> (&'static str, String) {
    use auris_i18n::Key;
    match selection {
        Some(selection) => (
            Key::PreferenceDeleteTitle.get(language),
            format!(
                "{}\n\n{}",
                selection.context,
                Key::PreferenceDeleteNote.get(language)
            ),
        ),
        None => (
            Key::PreferenceResetTitle.get(language),
            Key::PreferenceResetQuestion.get(language).to_owned(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_i18n::{Key, Language};

    #[test]
    fn confirmation_distinguishes_a_single_choice_from_the_entire_history() {
        let choice = Selection {
            conversation: "thread".into(),
            candidate: 4,
            round: 2,
            context: "静かな導入".into(),
            chosen: 0,
            alternatives: vec![],
        };
        for lang in [Language::English, Language::Japanese] {
            let (title, text) = deletion_prompt(Some(&choice), lang);
            assert_eq!(title, Key::PreferenceDeleteTitle.get(lang));
            assert!(text.contains(&choice.context));
            assert!(text.contains(Key::PreferenceDeleteNote.get(lang)));
            let (title, text) = deletion_prompt(None, lang);
            assert_eq!(title, Key::PreferenceResetTitle.get(lang));
            assert_eq!(text, Key::PreferenceResetQuestion.get(lang));
        }
    }
}
