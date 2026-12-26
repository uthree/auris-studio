//! Drum map search and adoption rules shared by the desktop and Android editors.

use auris_session::prelude::{Project, TrackId};
use auris_session::{DrumKitMap, DrumTargets};

use auris_i18n::Key;

/// Axis names and choices, in the order consumed by drum_targets.
pub(crate) const AXES: [(&str, Key, [Key; 4]); 3] = [
    (
        "drum-axis-brightness",
        Key::DrumAxisBrightness,
        [
            Key::EnvelopeAny,
            Key::VoiceTargetDark,
            Key::VoiceTargetMiddle,
            Key::VoiceTargetBright,
        ],
    ),
    (
        "drum-axis-weight",
        Key::DrumAxisWeight,
        [
            Key::EnvelopeAny,
            Key::VoiceTargetLight,
            Key::VoiceTargetMiddle,
            Key::DrumTargetHeavy,
        ],
    ),
    (
        "drum-axis-decay",
        Key::DrumAxisDecay,
        [
            Key::EnvelopeAny,
            Key::DrumTargetTight,
            Key::VoiceTargetMiddle,
            Key::DrumTargetLong,
        ],
    ),
];

/// The translation compiler turns doubled braces into one placeholder.
pub(crate) fn group_label(language: auris_i18n::Language, representative: &str) -> String {
    Key::DrumMapGroupLike
        .get(language)
        .replace("{name}", representative)
}

fn target_value(choice: usize) -> Option<f64> {
    match choice {
        1 => Some(0.15),
        2 => Some(0.5),
        3 => Some(0.85),
        _ => None,
    }
}

/// Translate the three acoustic preference selectors into search targets.
pub(crate) fn drum_targets(choices: [usize; 3]) -> DrumTargets {
    DrumTargets {
        brightness: target_value(choices[0]),
        weight: target_value(choices[1]),
        decay: target_value(choices[2]),
        noise: None,
    }
}

/// The drum track Find Drums would apply a kit to: the selected track if it is a drum track,
/// otherwise the sole drum track in the project.
pub(crate) fn drum_target(project: &Project, selected: Option<TrackId>) -> Option<TrackId> {
    selected
        .filter(|track| {
            project
                .track(*track)
                .is_some_and(|track| track.kind.is_drum())
        })
        .or_else(|| {
            let mut drums = project
                .tracks
                .iter()
                .filter(|track| track.kind.is_drum())
                .map(|track| track.id);
            let only = drums.next()?;
            drums.next().is_none().then_some(only)
        })
}

/// Rank available kits by similarity or character, then apply the acoustic cluster filter.
pub(crate) fn drum_scoped_rows(
    map: &DrumKitMap,
    targets: &DrumTargets,
    similar_to: Option<usize>,
    group: Option<usize>,
) -> Vec<(usize, Option<f64>)> {
    let ranked: Vec<(usize, Option<f64>)> = match similar_to {
        Some(anchor) => map
            .nearest(anchor, map.points().len())
            .into_iter()
            .map(|(i, d)| (i, Some(d)))
            .collect(),
        None if !targets.is_empty() => map
            .search_character(targets)
            .into_iter()
            .map(|(i, d)| (i, Some(d)))
            .collect(),
        None => (0..map.points().len()).map(|i| (i, None)).collect(),
    };
    match group {
        Some(group) => ranked
            .into_iter()
            .filter(|(i, _)| map.clusters().get(*i) == Some(&group))
            .collect(),
        None => ranked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_label_inserts_the_kit_name() {
        use auris_i18n::Language;
        for language in [Language::English, Language::Japanese] {
            let label = group_label(language, "EDM Kit");
            assert!(label.contains("EDM Kit"));
            assert!(!label.contains("{name}"));
        }
    }

    #[test]
    fn drum_target_choices_map_to_ordered_axis_values() {
        assert_eq!(target_value(0), None);
        assert!(target_value(1).unwrap() < target_value(2).unwrap());
        assert!(target_value(2).unwrap() < target_value(3).unwrap());
        let targets = drum_targets([3, 1, 2]);
        assert_eq!(targets.brightness, target_value(3));
        assert_eq!(targets.weight, target_value(1));
        assert_eq!(targets.decay, target_value(2));
        assert_eq!(targets.noise, None);
    }
}
