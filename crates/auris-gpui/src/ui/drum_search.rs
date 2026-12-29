//! Shared kit ordering and acoustic cluster filtering.
use auris_i18n::{Key, Language};
use auris_session::{DrumKitMap, DrumTargets};

use auris_session::prelude::{Project, TrackId};

/// Prefer the selected drum track. Never guess between multiple unselected kits.
pub(crate) fn target(project: &Project, selected: Option<TrackId>) -> Option<TrackId> {
    if let Some(id) = selected
        && project.track(id).is_some_and(|track| track.kind.is_drum())
    {
        return Some(id);
    }
    let mut drums = project.tracks.iter().filter(|track| track.kind.is_drum());
    let only = drums.next()?.id;
    drums.next().is_none().then_some(only)
}

pub(crate) fn target_hint(
    project: &Project,
    target: Option<TrackId>,
    language: Language,
) -> String {
    match target.and_then(|id| project.track(id)) {
        Some(track) => format!("→ {}", track.name),
        None => Key::ErrorNoDrumTrack.get(language).to_owned(),
    }
}

pub(crate) const AXES: [(usize, &str, Key, [Key; 4]); 4] = [
    (
        0usize,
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
        1usize,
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
        2usize,
        "drum-axis-decay",
        Key::DrumAxisDecay,
        [
            Key::EnvelopeAny,
            Key::DrumTargetTight,
            Key::VoiceTargetMiddle,
            Key::DrumTargetLong,
        ],
    ),
    (
        3usize,
        "drum-axis-noise",
        Key::DrumAxisNoise,
        [
            Key::EnvelopeAny,
            Key::DrumTargetTonal,
            Key::VoiceTargetMiddle,
            Key::DrumTargetNoisy,
        ],
    ),
];

pub(crate) type Choices = [usize; AXES.len()];

pub(crate) fn group_name(map: &DrumKitMap, group: usize, language: Language) -> String {
    let representative = map
        .cluster_summaries()
        .iter()
        .find(|summary| summary.id == group)
        .and_then(|summary| map.points().get(summary.representative))
        .map(|point| point.sound.name.as_str())
        .unwrap_or("—");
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

pub(crate) fn drum_targets(choices: Choices) -> DrumTargets {
    DrumTargets {
        brightness: target_value(choices[0]),
        weight: target_value(choices[1]),
        decay: target_value(choices[2]),
        noise: target_value(choices[3]),
    }
}

pub(crate) fn rows(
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
    fn kit_destination_is_unambiguous_or_requires_selection() {
        use auris_session::{Session, SessionOptions};
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let piano = session.add_default_instrument_track("Keys").unwrap();
        assert_eq!(target(session.project(), Some(piano)), None);
        let first = session.add_default_drum_track("Kit A").unwrap();
        assert_eq!(target(session.project(), Some(piano)), Some(first));
        assert_eq!(target(session.project(), None), Some(first));
        assert_eq!(
            target_hint(session.project(), Some(first), Language::Japanese),
            "→ Kit A"
        );
        let second = session.add_default_drum_track("Kit B").unwrap();
        assert_eq!(target(session.project(), Some(piano)), None);
        assert_eq!(target(session.project(), None), None);
        assert_eq!(target(session.project(), Some(second)), Some(second));
        assert_eq!(target(session.project(), Some(first)), Some(first));
    }

    #[test]
    fn drum_target_choices_map_to_ordered_axis_values() {
        assert_eq!(target_value(0), None);
        assert!(target_value(1).unwrap() < target_value(2).unwrap());
        assert!(target_value(2).unwrap() < target_value(3).unwrap());
        let targets = drum_targets([3, 1, 2, 1]);
        assert_eq!(targets.brightness, target_value(3));
        assert_eq!(targets.weight, target_value(1));
        assert_eq!(targets.decay, target_value(2));
        assert_eq!(targets.noise, target_value(1));
        assert!(drum_targets(Choices::default()).is_empty());
    }

    #[test]
    fn grouping_preserves_nearest_order_and_localizes_the_anchor() {
        use auris_session::{Session, SessionOptions};
        let session = Session::new(SessionOptions::headless()).unwrap();
        let map = session
            .portable_drum_map_job()
            .run(&Default::default())
            .unwrap();
        let noisy = rows(&map, &drum_targets([0, 0, 0, 3]), None, None);
        assert_eq!(noisy.len(), map.points().len());
        for &(i, distance) in &noisy {
            let expected = (map.points()[i].character.noise - 0.85).abs();
            assert!((distance.unwrap() - expected).abs() < 1e-9);
        }
        assert!(noisy.windows(2).all(|pair| pair[0].1 <= pair[1].1));
        let group = &map.cluster_summaries()[0];
        let anchor = group.representative;
        for language in [Language::English, Language::Japanese] {
            let name = group_name(&map, group.id, language);
            assert!(name.contains(&map.points()[anchor].sound.name));
            assert!(!name.contains('{'));
        }
        let all = rows(&map, &Default::default(), None, Some(group.id));
        assert_eq!(all.len(), group.kit_count);
        let ranked = rows(&map, &Default::default(), Some(anchor), Some(group.id));
        assert_eq!(ranked.len(), group.kit_count - 1);
        assert!(
            ranked
                .iter()
                .all(|(i, _)| *i != anchor && map.clusters()[*i] == group.id)
        );
        assert!(ranked.windows(2).all(|pair| pair[0].1 <= pair[1].1));
    }
}
