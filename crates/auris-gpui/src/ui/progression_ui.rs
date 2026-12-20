//! Shared progression menu labels and bar ranges.
use auris_session::prelude::{SignatureMap, Ticks, progression_catalog};

/// Keep stable chart names separate from translated menu labels.
pub(crate) fn progression_choices(
    lang: auris_i18n::Language,
) -> impl Iterator<Item = (&'static str, &'static str)> {
    progression_catalog()
        .iter()
        .map(move |entry| (entry.name, auris_i18n::audio::theory_name(entry.name, lang)))
}

/// Clear one bar when there is no cycle, counting through meter changes.
pub(crate) fn clear_end(from: Ticks, bars: usize, signatures: &SignatureMap) -> Ticks {
    signatures.bar_start(signatures.bar_of(from) + bars.max(1) as u32)
}

/// Where a progression goes, and across how many bars.
///
/// The cycle region when there is one, because "set the cycle over the chorus, then act on it" is
/// how the rest of the application already works, and it saves inventing a how-many-bars field
/// that nothing else would use. Otherwise it starts where the pointer was, and zero bars means
/// the chart's own length — which is what `Session::stamp_named_progression` reads it as.
pub(crate) fn progression_target(
    loop_region: Option<(Ticks, Ticks)>,
    tick: Ticks,
    signatures: &SignatureMap,
) -> (Ticks, usize) {
    match loop_region {
        Some((start, end)) if end > start => {
            // Counted off the ruler rather than divided out of a length, so a cycle spanning a
            // meter change reports the bars a person would count across it.
            let bars = signatures.bar_of(end) - signatures.bar_of(start.max_zero());
            // A cycle shorter than a bar still means one bar: the user asked for *there*, and
            // writing nothing would look like the command had failed.
            (start.max_zero(), bars.max(1) as usize)
        }
        _ => (tick, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clearing_uses_one_bar_without_a_cycle_and_the_full_cycle_otherwise() {
        let signatures = SignatureMap::default();
        let start = signatures.bar_start(2);
        assert_eq!(clear_end(start, 0, &signatures), signatures.bar_start(3));
        let end = signatures.bar_start(6);
        let (from, bars) = progression_target(Some((start, end)), Ticks::ZERO, &signatures);
        assert_eq!(clear_end(from, bars, &signatures), end);
    }

    #[test]
    fn every_menu_choice_has_a_translated_label_and_a_stable_chart_name() {
        use auris_i18n::Language;
        let choices: Vec<_> = progression_choices(Language::Japanese).collect();
        assert_eq!(choices.len(), progression_catalog().len());
        assert!(!choices.is_empty());
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        for ((name, label), entry) in choices.into_iter().zip(progression_catalog()) {
            assert_eq!(name, entry.name);
            assert!(!label.is_empty());
            assert!(
                session
                    .stamp_named_progression(name, Ticks::ZERO, 0)
                    .unwrap()
                    > 0,
                "{name}"
            );
        }
    }
}
