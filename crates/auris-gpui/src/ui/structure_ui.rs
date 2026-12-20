//! Section labels and boundaries shared by the two arrangement views.

use auris_session::prelude::{SectionMap, SectionPoint, SectionSpan, Ticks};

/// Displays an occurrence number only for labels used more than once.
pub(super) fn section_label(sections: &SectionMap, label: &str, instance: usize) -> String {
    if sections.repeats(label) > 1 {
        format!("{label} {instance}")
    } else {
        label.to_owned()
    }
}

/// Named blocks clipped to the visible range, paired with their display labels.
pub(super) fn structure_spans(
    sections: &SectionMap,
    from: Ticks,
    to: Ticks,
) -> Vec<(SectionSpan, String)> {
    sections
        .spans_in(from, to)
        .into_iter()
        .map(|span| {
            let shown = section_label(sections, &span.label, span.instance);
            (span, shown)
        })
        .collect()
}

/// Section starts whose handles are visible in the arrangement view.
pub(super) fn named_boundaries(
    points: &[SectionPoint],
    (from, to): (Ticks, Ticks),
) -> impl Iterator<Item = Ticks> + '_ {
    points
        .iter()
        .filter(move |point| point.label.is_some() && (from..=to).contains(&point.tick))
        .map(|point| point.tick)
}
