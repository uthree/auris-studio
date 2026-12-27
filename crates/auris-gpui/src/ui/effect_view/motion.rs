//! Chorus modulation and pitch shift playback geometry for both effect editors.
use auris_session::{RESONANCE_CURVE, ResonanceFrame, prelude::*};
pub(crate) fn chorus(frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let [rate, depth, mix] = ["rate_hz", "depth_ms", "mix"].map(get);
    [frame.curve, frame.trace] = chorus_cycle(depth);
    (frame.curve_len, frame.trace_len) = (RESONANCE_CURVE, RESONANCE_CURVE);
    let detune = chorus_detune_cents(rate, depth);
    frame.values[..7].copy_from_slice(&[
        0.0,
        frame.curve[0][1],
        frame.trace[0][1],
        rate,
        depth,
        mix,
        detune,
    ]);
}

pub(crate) fn pitch_shift(frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let semitones = get("semitones") + get("cents") / 100.0;
    let window = get("window_ms");
    frame.curve = pitch_shift_fade();
    frame.curve_len = RESONANCE_CURVE;
    // Two heads at a standstill, half a window apart as they always are, and as loud as each
    // other.
    let heads = [0.25, 0.75];
    for (point, place) in frame.trace.iter_mut().zip(heads) {
        *point = [place, 0.5];
    }
    frame.trace_len = heads.len();
    let [first, second] = heads.map(|place| place * window);
    frame.values[..6].copy_from_slice(&[
        semitones,
        (semitones / 12.0).exp2(),
        window,
        get("mix"),
        first,
        second,
    ]);
}

/// How far a copy swept by an oscillator is out of tune at every place in its turn, in cents.
/// `most` is how far it gets, and `lead` how far ahead of the first copy it is, in turns.
pub(crate) fn detune(most: f32, lead: f32) -> impl Iterator<Item = (f32, f32)> {
    // The delay grows by this part of a second every second where it grows fastest.
    let slope = (most / 1_200.0).exp2() - 1.0;
    (0..=96).map(move |step| {
        let turns = step as f32 / 96.0;
        let growing = slope * (std::f32::consts::TAU * (turns + lead)).cos();
        // What grows is played slower, and so is flat.
        (
            turns,
            1_200.0 * (1.0 - growing).max(f32::MIN_POSITIVE).log2(),
        )
    })
}

pub(crate) fn markers(most: f32, turns: f32) -> [(f32, f32); 2] {
    // The right side is a quarter of a turn ahead.
    let now = |lead: f32| {
        let place = turns.clamp(0.0, 1.0);
        detune(most, lead)
            .min_by(|one, other| (one.0 - place).abs().total_cmp(&(other.0 - place).abs()))
            .unwrap_or_default()
    };
    [now(0.), now(0.25)]
}
pub(crate) fn jumps(ratio: f32, window: f32) -> f32 {
    // Each head jumps back once in the time the reading gains or loses a whole window.
    2.0 * (ratio - 1.0).abs() * 1_000.0 / window
}
pub(crate) fn shares(share: f32) -> [f32; 2] {
    let share = if share.is_finite() {
        share.clamp(0.0, 1.0)
    } else {
        0.5
    };
    [share, 1.0 - share]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_detune_markers_are_a_quarter_cycle_apart() {
        let mut frame = ResonanceFrame::default();
        chorus(&mut frame, |key| if key == "rate_hz" { 2. } else { 1. });
        let [left, right] = markers(frame.values[6], 0.);
        assert!(left.1 < 0. && right.1.abs() < 0.001);
        assert_eq!(frame.curve_len, frame.trace_len);
        assert_eq!(frame.values[1], frame.curve[0][1]);
        assert_eq!(frame.values[2], frame.trace[0][1]);
    }
    #[test]
    fn octave_shift_doubles_speed_and_shares_the_window() {
        let mut frame = ResonanceFrame::default();
        pitch_shift(&mut frame, |key| match key {
            "semitones" => 11.,
            "cents" => 100.,
            "window_ms" => 50.,
            _ => 0.,
        });
        assert_eq!(frame.values[1], 2.);
        assert_eq!(jumps(frame.values[1], frame.values[2]), 40.);
        assert_eq!(frame.trace[..2], [[0.25, 0.5], [0.75, 0.5]]);
        assert_eq!(shares(f32::NAN), [0.5, 0.5]);
        assert_eq!(shares(1.2), [1., 0.]);
    }
}
