//! Search ranking shared by the desktop and touch sound finders.

use auris_session::{EnvelopeTargets, TimbreMap, TimbreTargets};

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
