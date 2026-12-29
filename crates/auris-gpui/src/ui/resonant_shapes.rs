//! Shared display models for vibrating strings, springs and resonant surfaces.
use auris_session::{
    HarmonySpan, MOTION_BODY, RESONANCE_CURVE, RESONANCE_RESPONSE, RESONANCE_STRINGS,
    ResonanceFrame, prelude::*, response_hz,
};
use std::f32::consts::PI;
/// Columns and rows of the grid a body is drawn on.
pub(crate) const PLATE: (usize, usize) = (28, 18);
/// The half-waves along and across a plate in each of its modes, lowest mode first, for a
/// plate `aspect` times as long as it is deep and held at its edges.
///
/// A soundboard is not that plate: it is ribbed, bridged and cut to a harp's shape. But its
/// modes come in the same order for the same reason — the lowest moves the whole board as one
/// piece, the next split it along its length, and each one up adds a line that stays still —
/// and that order is what the picture needs.
pub(crate) fn plate_modes(aspect: f32) -> [(u8, u8); MOTION_BODY] {
    let aspect = aspect.max(0.1);
    let mut all: Vec<(f32, u8, u8)> = (1..=8_u8)
        .flat_map(|along| {
            (1..=8_u8).map(move |across| {
                let pitch = (f32::from(along) / aspect).powi(2) + f32::from(across).powi(2);
                (pitch, along, across)
            })
        })
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    std::array::from_fn(|index| (all[index].1, all[index].2))
}

/// A value as it is drawn, from -1 to 1, at the display's `gain`.
fn displayed(value: f32, gain: f32) -> f32 {
    if value.is_finite() {
        (value * gain).clamp(-1., 1.)
    } else {
        0.
    }
}

/// The height of a body's surface over [`PLATE`], row by row from the near edge, from where
/// each of its modes is in its swing.
pub(crate) fn body_surface(body: &[f32; MOTION_BODY], aspect: f32, gain: f32) -> Vec<f32> {
    let (columns, rows) = PLATE;
    let modes = plate_modes(aspect);
    // A half-wave count's shape along one edge, worked out once for every row or column.
    let shape = |count: usize| -> Vec<[f32; 8]> {
        (0..count)
            .map(|index| {
                let at = index as f32 / (count - 1).max(1) as f32;
                std::array::from_fn(|waves| (PI * (waves + 1) as f32 * at).sin())
            })
            .collect()
    };
    let (along, across) = (shape(columns), shape(rows));
    let mut values = Vec::with_capacity(columns * rows);
    for row in &across {
        for column in &along {
            let height: f32 = body
                .iter()
                .zip(modes)
                .map(|(swing, (m, n))| swing * column[usize::from(m) - 1] * row[usize::from(n) - 1])
                .sum();
            values.push(displayed(height, gain));
        }
    }
    values
}

/// The quietest a string's level is drawn, in decibels re unity.
pub(super) const FLOOR_DB: f32 = -72.0;
/// How far above and below the body's average its response curve is drawn, in decibels.
pub(super) const RESPONSE_RANGE: (f32, f32) = (-30.0, 18.0);

/// One string's shape along its length, as a lane draws it.
pub(crate) fn string_points(points: &[f32], gain: f32) -> Vec<f32> {
    points.iter().map(|point| displayed(*point, gain)).collect()
}

/// A string's level as a height from zero at [`FLOOR_DB`] to one at unity.
pub(crate) fn level_height(level: f32) -> f32 {
    if level.partial_cmp(&0.) != Some(std::cmp::Ordering::Greater) || !level.is_finite() {
        return 0.;
    }
    (1. - 20. * level.log10() / FLOOR_DB).clamp(0., 1.)
}

/// How much wider than deep the plate a body is drawn as, by its choice on the effect.
pub(crate) fn body_aspect(choice: f32) -> f32 {
    match choice.round() as i32 {
        // A guitar's waist, a violin's and a cello's longer corpus, a grand's harp shape, a
        // dulcimer's trapezoid and a cabinet's square front.
        0 => 1.25,
        1 | 2 => 1.7,
        3 => 1.6,
        4 => 2.2,
        _ => 1.0,
    }
}

/// The response curve on a logarithmic frequency axis, as `(log10 Hz, dB)`.
pub(crate) fn response_points(response: &[f32; RESONANCE_RESPONSE]) -> Vec<(f32, f32)> {
    response
        .iter()
        .enumerate()
        .map(|(index, db)| {
            let db = if db.is_finite() {
                *db
            } else {
                RESPONSE_RANGE.0
            };
            (
                response_hz(index).log10(),
                db.clamp(RESPONSE_RANGE.0, RESPONSE_RANGE.1),
            )
        })
        .collect()
}

/// The pitch classes a bank is tuned to, root first and then upwards: "D · D F# A".
pub(crate) fn tuning_text(root: i32, classes: u16) -> Option<String> {
    if !(0..12).contains(&root) || classes & 0x0FFF == 0 {
        return None;
    }
    let names: Vec<&str> = (0..12)
        .map(|step| (root + step) % 12)
        .filter(|class| classes & (1 << class) != 0)
        .map(|class| PitchClass::new(class).sharp_name())
        .collect();
    Some(format!(
        "{} · {}",
        PitchClass::new(root).sharp_name(),
        names.join(" ")
    ))
}

/// A bank of strings nothing is ringing: as many as there are, each on the note it is tuned to.
pub(super) fn resting_strings(
    frame: &mut ResonanceFrame,
    harmony: Option<&HarmonySpan>,
    knob: impl Fn(&str) -> f32,
) {
    let setting = ["tuning", "root", "scale"].map(&knob);
    (frame.root, frame.classes) = sympathetic_tuning(setting, harmony);
    let notes = sympathetic_notes(frame.classes, knob("octave"));
    frame.string_count = (knob("strings").round() as usize).min(notes.len());
    for (string, note) in frame.strings[..frame.string_count].iter_mut().zip(notes) {
        string.pitch = note;
    }
}

/// A tank of springs nothing is shaking.
pub(super) fn resting_springs(
    frame: &mut ResonanceFrame,
    sample_rate: f64,
    knob: impl Fn(&str) -> f32,
) {
    let [length, dispersion, drive] = ["length", "dispersion", "drive_db"].map(&knob);
    let transits = spring_transits(length);
    frame.string_count = transits.len();
    for (spring, seconds) in frame.strings.iter_mut().zip(transits) {
        spring.pitch = seconds;
    }
    frame.curve = spring_delay(length, dispersion, sample_rate);
    frame.curve_len = RESONANCE_CURVE;
    // The curve goes as far as the springs carry anything.
    frame.values[..2].copy_from_slice(&[frame.curve[RESONANCE_CURVE - 1][0], drive]);
}

/// The plate's sheet as a surface over `RESONANCE_POINTS` by [`RESONANCE_STRINGS`], row by
/// row from the near edge.
pub(crate) fn plate_surface(frame: &ResonanceFrame, gain: f32) -> Vec<f32> {
    let rows = frame.string_count.min(RESONANCE_STRINGS);
    frame.strings[..rows]
        .iter()
        .flat_map(|row| row.points.iter().map(|point| displayed(*point, gain)))
        .collect()
}

/// How much wider than deep a plate reverb's sheet is: two metres by one.
pub(super) const PLATE_ASPECT: f32 = 2.0;

pub(super) fn next_gain(gain: f32) -> f32 {
    match gain as u32 {
        6 => 24.,
        24 => 96.,
        _ => 6.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gain_cycles_without_changing_the_measurements() {
        let mut gain = 24.;
        for expected in [96., 6., 24.] {
            gain = next_gain(gain);
            assert_eq!(gain, expected);
            assert_eq!(string_points(&[0.01], gain), vec![0.01 * expected]);
        }
    }
}
