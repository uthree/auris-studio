//! Tuning menu entries and reference prompt shared by desktop and mobile.
use auris_i18n::{Key, Language, messages};
use auris_session::prelude::{PitchClass, Tuning, TuningPreset, midi_name};

/// Announce a new tuning and warn about tracks restricted to semitones.
pub(crate) fn status(tuning: &Tuning, count: usize, lang: Language) -> String {
    let line = messages::tuning_set(lang, tuning_name(tuning, lang));
    if count == 0 {
        line
    } else {
        format!("{line} · {}", messages::tuning_untuned_tracks(lang, count))
    }
}

/// The checked state follows the scale, independent of the reference pitch.
pub(crate) fn choices(
    root: PitchClass,
    tuning: &Tuning,
    language: Language,
) -> impl Iterator<Item = (TuningPreset, String, bool)> + '_ {
    tuning_presets(root).into_iter().map(move |preset| {
        let checked = preset
            .tuning()
            .is_ok_and(|named| same_scale(&named, tuning));
        (preset, preset_name(preset, language), checked)
    })
}

/// Use the pinned key in conventional notation even for a custom keyboard map.
pub(crate) fn reference_prompt(tuning: &Tuning, language: Language) -> (String, String) {
    (
        messages::tuning_reference_title(language, midi_name(i32::from(tuning.reference_key()))),
        format!("{:.2}", tuning.reference_hz()),
    )
}

/// Reject invalid frequencies before making an undo entry.
pub(crate) fn frequency(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|hz| hz.is_finite() && *hz > 0.0)
}

/// The tunings the menu offers, the twelve-note ones with a root built on `root`.
pub(crate) fn tuning_presets(root: PitchClass) -> Vec<TuningPreset> {
    let mut presets = vec![TuningPreset::Standard];
    presets.extend([19, 22, 24, 31, 53].map(TuningPreset::Edo));
    presets.extend([
        TuningPreset::Just(root),
        TuningPreset::Meantone(root),
        TuningPreset::Pythagorean(root),
        TuningPreset::Werckmeister,
        TuningPreset::BohlenPierce,
    ]);
    presets
}

/// `true` when `a` and `b` are the same scale on the same root, whatever pitch each is pinned
/// to — so choosing A = 442 leaves the standard tuning ticked in the menu.
pub(crate) fn same_scale(a: &Tuning, b: &Tuning) -> bool {
    a.degrees() == b.degrees() && a.root_key() == b.root_key()
}

/// What a preset is called, in `language`.
pub(crate) fn preset_name(preset: TuningPreset, language: Language) -> String {
    match preset {
        TuningPreset::Standard => Key::TuningStandardName.get(language).to_string(),
        TuningPreset::Edo(steps) => messages::tuning_edo(language, steps),
        TuningPreset::Just(root) => messages::tuning_just(language, root.sharp_name()),
        TuningPreset::Meantone(root) => messages::tuning_meantone(language, root.sharp_name()),
        TuningPreset::Pythagorean(root) => {
            messages::tuning_pythagorean(language, root.sharp_name())
        }
        TuningPreset::Werckmeister => Key::TuningWerckmeister.get(language).to_string(),
        TuningPreset::BohlenPierce => Key::TuningBohlenPierce.get(language).to_string(),
    }
}

/// What the document's tuning is called, in `language`: a preset's own name when it is one —
/// whatever pitch it is pinned to — and otherwise the name it came with, from a Scala file.
pub(crate) fn tuning_name(tuning: &Tuning, language: Language) -> String {
    let roots = (0..12).map(PitchClass::new);
    let candidates = roots.flat_map(tuning_presets);
    for preset in candidates {
        if preset
            .tuning()
            .is_ok_and(|named| same_scale(&named, tuning))
        {
            return preset_name(preset, language);
        }
    }
    tuning.name().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_requires_a_finite_positive_frequency() {
        for invalid in ["0", "-1", "NaN", "inf", "", "440 Hz"] {
            assert_eq!(frequency(invalid), None);
        }
        assert_eq!(frequency(" 442.5 "), Some(442.5));
    }
}
