//! Shared fields and actions for correcting Workshop preferences.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::workshop::{Preferences, Selection};
use gpui::{Div, IntoElement, Pixels, div, prelude::*};

/// Keep the persisted index as the row identity, even for a missing alternative.
pub(crate) fn history(preferences: &Preferences) -> impl Iterator<Item = (usize, &Selection)> {
    preferences.selections.iter().enumerate().rev()
}

fn selected_text(selection: &Selection, lang: auris_i18n::Language) -> (&str, Option<&str>) {
    match selection.alternatives.get(selection.chosen) {
        Some(choice) => {
            let description = choice.description.trim();
            (
                &choice.title,
                (!description.is_empty()).then_some(description),
            )
        }
        None => (auris_i18n::Key::PreferenceUnavailable.get(lang), None),
    }
}

/// Keep the original request visible so an unavailable choice can be repaired or removed.
pub(crate) fn history_row(
    selection: &Selection,
    lang: auris_i18n::Language,
    gap: Pixels,
    heading: Div,
    request: Div,
    detail: Div,
) -> Div {
    let (title, description) = selected_text(selection, lang);
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .flex_shrink_0()
        .gap(gap)
        .child(heading.child(title.to_owned()))
        .child(request.child(selection.context.trim().to_owned()))
        .children(description.map(|text| detail.child(text.to_owned())))
}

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
    fn newest_first_keeps_unavailable_choices_at_their_original_indices() {
        let mut choice = Selection {
            conversation: "thread".into(),
            candidate: 1,
            round: 1,
            context: "First".into(),
            chosen: 0,
            alternatives: vec![auris_session::workshop::Direction {
                title: "Original".into(),
                description: "   ".into(),
                instructions: "test".into(),
                protected_tracks: vec![],
                sources: vec![],
                inputs: vec![],
            }],
        };
        let mut data = Preferences::default();
        data.selections.push(choice.clone());
        choice.chosen = 2;
        choice.candidate = 2;
        data.selections.push(choice);
        let rows = history(&data).collect::<Vec<_>>();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, 1);
        assert_eq!(rows[0].1.candidate, 2);
        assert_eq!(
            selected_text(rows[0].1, Language::Japanese),
            (Key::PreferenceUnavailable.get(Language::Japanese), None)
        );
        assert_eq!(rows[1].0, 0);
        assert_eq!(
            selected_text(rows[1].1, Language::Japanese),
            ("Original", None)
        );
    }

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
