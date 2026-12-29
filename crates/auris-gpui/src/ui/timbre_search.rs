//! Search ranking shared by the desktop and touch sound finders.

use auris_session::{EnvelopeTargets, TimbreMap, TimbreTargets};

use super::envelope::{EnvelopeFilter, Stage};
use auris_i18n::{Key, Language};

/// Combine the reference recording with the same name and envelope filters on both platforms.
pub(super) fn ranked_audio(
    map: &TimbreMap,
    ranking: &[(usize, f64)],
    query: &str,
    envelope: &EnvelopeTargets,
) -> Vec<(usize, f64)> {
    let lowered = query.to_lowercase();
    let names: Vec<&str> = lowered.split_whitespace().collect();
    let mut results: Vec<(usize, f64)> = ranking
        .iter()
        .copied()
        .filter(|(i, _)| *i < map.sounds.len())
        .filter(|(i, _)| {
            let name = map.sounds[*i].name.to_lowercase();
            names.iter().all(|word| name.contains(word))
        })
        .map(|(i, audio_dist)| {
            if envelope.is_empty() {
                (i, audio_dist)
            } else {
                let env_dist = map.envelopes()[i]
                    .as_ref()
                    .map_or(1.0, |e| envelope.distance(&e.summary));
                let d = audio_dist.powi(2);
                (i, 0.7 * env_dist + 0.3 * d / (1.0 + d))
            }
        })
        .collect();
    if !envelope.is_empty() {
        results.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    }
    results
}

/// Give actionable guidance while retaining unexpected decoder diagnostics.
pub(super) fn audio_error(error: &str, language: Language) -> String {
    let key = match error {
        "Audio query file exceeds 64 MiB" => Key::TimbreAudioSizeError,
        "Audio query is silent"
        | "Audio query is empty"
        | "No measurable instrument note was found in the audio file" => Key::TimbreAudioNoNotes,
        message if message.starts_with("Could not decode query audio:") => {
            Key::TimbreAudioDecodeError
        }
        _ => return format!("{} {error}", Key::TimbreAudioFailure.get(language)),
    };
    key.get(language).to_owned()
}

pub(super) fn audio_summary(query: &auris_session::AudioTimbreQuery, language: Language) -> String {
    let notes_text = Key::TimbreAudioNotes
        .get(language)
        .replace("{count}", &query.note_count.to_string());
    match query.pitch_range {
        Some((low, high)) if low == high => {
            format!("{notes_text} · {}", super::envelope::pitch_name(low))
        }
        Some((low, high)) => format!(
            "{notes_text} · {}–{}",
            super::envelope::pitch_name(low),
            super::envelope::pitch_name(high)
        ),
        None => notes_text,
    }
}

/// A removable filter, independent of the text query and the selected sound.
#[derive(Clone, Copy)]
pub(super) enum Condition {
    Similar,
    Envelope(Stage),
}

impl Condition {
    pub(super) fn id(self) -> String {
        match self {
            Self::Similar => "timbre-similar-chip".into(),
            Self::Envelope(stage) => format!("timbre-envelope-chip-{stage:?}"),
        }
    }

    pub(super) fn remove(self, similar: &mut Option<usize>, envelope: &mut EnvelopeFilter) {
        match self {
            Self::Similar => *similar = None,
            Self::Envelope(stage) => envelope.set(stage, 0),
        }
    }
}

/// Show the anchor first, then active stages in envelope order.
pub(super) fn conditions<'a>(
    map: &TimbreMap,
    similar: Option<usize>,
    envelope: &'a EnvelopeFilter,
    lang: Language,
) -> impl Iterator<Item = (Condition, String)> + 'a {
    let anchor = similar.and_then(|i| map.sounds.get(i)).map(|sound| {
        (
            Condition::Similar,
            format!("{}: {}", Key::TimbreMapNearest.get(lang), sound.name),
        )
    });
    anchor
        .into_iter()
        .chain(envelope.active().map(move |(stage, key)| {
            (
                Condition::Envelope(stage),
                format!("{}: {}", stage.label().get(lang), key.get(lang)),
            )
        }))
}

/// The candidate sounds in acoustic-neighbour order, or in library order without an anchor.
pub(super) fn candidates(map: &TimbreMap, near: Option<usize>) -> Vec<usize> {
    match near {
        Some(anchor) if anchor < map.sounds.len() => map
            .nearest(anchor, 12)
            .into_iter()
            .map(|(i, _)| i)
            .collect(),
        _ => (0..map.sounds.len()).collect(),
    }
}

/// Ranks the candidates by envelope and retains names containing every search term.
pub(super) fn ranked_sounds(
    map: &TimbreMap,
    query: &str,
    envelope: &EnvelopeTargets,
    near: Option<usize>,
) -> Option<Vec<(usize, f64)>> {
    let query = query.trim();
    if query.is_empty() && envelope.is_empty() {
        return None;
    }
    let nearby = near
        .filter(|anchor| *anchor < map.sounds.len())
        .map(|anchor| candidates(map, Some(anchor)));
    let lowered = query.to_lowercase();
    let names: Vec<_> = lowered.split_whitespace().collect();
    Some(
        map.search_character(&TimbreTargets::default(), envelope)
            .into_iter()
            .filter(|(i, _)| nearby.as_ref().is_none_or(|nearby| nearby.contains(i)))
            .filter(|(i, _)| {
                let name = map.sounds[*i].name.to_lowercase();
                names.iter().all(|word| name.contains(word))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_errors_explain_bad_files_and_retain_unknown_failures() {
        let lang = Language::Japanese;
        let invalid = audio_error("Could not decode query audio: unsupported format", lang);
        assert_eq!(invalid, Key::TimbreAudioDecodeError.get(lang));
        assert_eq!(
            audio_error("Audio query is silent", lang),
            Key::TimbreAudioNoNotes.get(lang)
        );
        assert!(audio_error("Audio query file exceeds 64 MiB", lang).contains("64 MiB"));
        assert!(audio_error("disk full", lang).contains("disk full"));
    }

    #[test]
    fn clearing_one_condition_preserves_the_other_active_filters() {
        let mut anchor = Some(0);
        let mut envelope = EnvelopeFilter::default();
        envelope.set(Stage::Attack, 3);
        envelope.set(Stage::Release, 1);
        Condition::Envelope(Stage::Attack).remove(&mut anchor, &mut envelope);
        assert_eq!(anchor, Some(0));
        assert_eq!(envelope.get(Stage::Attack), 0);
        assert_eq!(envelope.get(Stage::Release), 1);
        Condition::Similar.remove(&mut anchor, &mut envelope);
        assert_eq!(anchor, None);
        assert_eq!(envelope.get(Stage::Release), 1);
    }
}
