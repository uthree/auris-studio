//! Shared input/output curves and operating points for dynamics processors.
use auris_i18n::Key;
use auris_session::{RESONANCE_CURVE, ResonanceFrame, prelude::*};
pub(crate) const SILENT_DB: f32 = -84.;
/// The quietest and the loudest level on a compressor's and a limiter's graphs, in dBFS.
pub(crate) const LOUD: (f32, f32) = (-60.0, 6.0);
/// The same for a gate, whose threshold goes where a compressor's stops.
pub(crate) const QUIET: (f32, f32) = (-84.0, 6.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Transfer {
    Compressor,
    Limiter,
    Gate,
}

impl Transfer {
    pub(crate) fn at_rest(self, frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
        match self {
            Self::Compressor => compressor_at_rest(frame, get),
            Self::Limiter => limiter_at_rest(frame, get),
            Self::Gate => gate_at_rest(frame, get),
        }
    }

    pub(crate) fn point(self, frame: &ResonanceFrame) -> (f32, f32) {
        let [heard, gain, _, input, _, makeup, ..] = frame.values;
        match self {
            Self::Compressor => (heard, heard + gain + makeup),
            // The limiter measures after input gain but the graph starts before it.
            Self::Limiter => (heard - input, heard + gain),
            Self::Gate => (heard, heard + gain),
        }
    }
}
fn compressor_at_rest(frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let [threshold, ratio, knee, makeup] =
        ["threshold_db", "ratio", "knee_db", "makeup_db"].map(&get);
    frame.curve = compressor_curve_db(threshold, ratio, knee, makeup);
    frame.curve_len = RESONANCE_CURVE;
    frame.values = [
        SILENT_DB,
        0.0,
        threshold,
        ratio,
        knee,
        makeup,
        get("mix"),
        0.0,
    ];
}

fn limiter_at_rest(frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let [input, ceiling] = ["input_db", "ceiling_db"].map(&get);
    frame.curve = limiter_curve_db(input, ceiling);
    frame.curve_len = RESONANCE_CURVE;
    frame.values[..4].copy_from_slice(&[SILENT_DB, 0.0, ceiling, input]);
}

fn gate_at_rest(frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let [threshold, range] = ["threshold_db", "range_db"].map(&get);
    frame.curve = gate_curve_db(threshold, range);
    frame.curve_len = RESONANCE_CURVE;
    // The bottom of the range is a gate that shuts altogether.
    let closed = if range <= -80.0 { SILENT_DB } else { range };
    frame.values[..4].copy_from_slice(&[SILENT_DB, closed, threshold, range]);
}

/// What a gate is doing at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Door {
    Open,
    /// The level has gone, and the gate waits before it lets go.
    Held,
    /// On its way between open and closed.
    Moving,
    Closed,
}

impl Door {
    /// The reading a gate publishes for what it is doing now.
    pub(crate) fn now(reading: f32) -> Self {
        match reading.round() as i32 {
            3 => Self::Open,
            2 => Self::Held,
            1 => Self::Moving,
            _ => Self::Closed,
        }
    }

    pub(crate) fn name(self) -> Key {
        match self {
            Self::Open => Key::EffectGateOpen,
            Self::Held => Key::EffectGateHeld,
            Self::Moving => Key::EffectGateMoving,
            Self::Closed => Key::EffectGateClosed,
        }
    }
}

/// How far a transient shaper turns a hit up or down, in decibels.
pub(crate) const SHAPED: (f32, f32) = (-24.0, 24.0);

pub(crate) fn trance_gate_at_rest(frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let [pattern, rate, gate, swing, depth] =
        ["pattern", "rate", "gate", "swing", "depth"].map(get);
    frame.curve = trance_gate_cycle(pattern, gate, swing, depth);
    frame.curve_len = RESONANCE_CURVE;
    frame.values = [SILENT_DB, 0.0, 0.0, pattern, rate, gate, swing, depth];
}

pub(crate) fn transient_at_rest(frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let [attack, sustain, output] = ["attack_db", "sustain_db", "output_db"].map(get);
    frame.values[..7].copy_from_slice(&[
        SILENT_DB, SILENT_DB, SILENT_DB, 0.0, attack, sustain, output,
    ]);
}

pub(crate) fn position(step: f32) -> (f32, usize) {
    let step_now = if step.is_finite() {
        step.rem_euclid(16.0)
    } else {
        0.0
    };
    let step_number = (step_now.floor() as usize % 16) + 1;
    (step_now, step_number)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pattern_wraps_and_uses_one_based_labels() {
        assert_eq!(position(15.75), (15.75, 16));
        assert_eq!(position(16.), (0., 1));
        assert_eq!(position(-0.25), (15.75, 16));
        assert_eq!(position(f32::NAN), (0., 1));
        let mut frame = ResonanceFrame::default();
        trance_gate_at_rest(&mut frame, |key| match key {
            "gate" => 0.5,
            "depth" => 1.,
            _ => 0.,
        });
        assert_eq!(frame.curve_len, RESONANCE_CURVE);
        assert_eq!(frame.curve[0][0], 0.);
        assert_eq!(frame.curve[frame.curve_len - 1][0], 16.);
        assert!(frame.curve.iter().any(|p| p[1] == 0.));
        assert!(frame.curve.iter().any(|p| p[1] == 1.));
    }

    #[test]
    fn transient_preview_keeps_attack_and_sustain_separate() {
        let mut frame = ResonanceFrame::default();
        transient_at_rest(&mut frame, |key| match key {
            "attack_db" => 12.,
            "sustain_db" => -6.,
            _ => 2.,
        });
        assert_eq!(&frame.values[3..7], &[0., 12., -6., 2.]);
        assert!(frame.values[4] <= SHAPED.1 && frame.values[5] >= SHAPED.0);
    }

    #[test]
    fn gate_readings_select_the_same_labels_on_both_platforms() {
        for (reading, key) in [
            Key::EffectGateClosed,
            Key::EffectGateMoving,
            Key::EffectGateHeld,
            Key::EffectGateOpen,
        ]
        .into_iter()
        .enumerate()
        {
            assert!(Door::now(reading as f32).name() == key);
        }
    }
    #[test]
    fn transfer_points_include_only_the_relevant_input_or_makeup_gain() {
        let frame = ResonanceFrame {
            values: [-12., -4., -10., 3., 0., 2., 0., 0.],
            ..Default::default()
        };
        assert_eq!(Transfer::Compressor.point(&frame), (-12., -14.));
        assert_eq!(Transfer::Limiter.point(&frame), (-15., -16.));
        assert_eq!(Transfer::Gate.point(&frame), (-12., -16.));
    }
    #[test]
    fn previews_have_ordered_input_levels_and_no_live_marker() {
        for kind in [Transfer::Compressor, Transfer::Limiter, Transfer::Gate] {
            let mut frame = ResonanceFrame::default();
            kind.at_rest(&mut frame, |key| match key {
                "threshold_db" => -24.,
                "range_db" => -84.,
                "ratio" => 4.,
                "ceiling_db" => -1.,
                "mix" => 1.,
                _ => 0.,
            });
            assert_eq!(frame.curve_len, RESONANCE_CURVE);
            assert!(frame.curve.iter().flatten().all(|v| v.is_finite()));
            assert!(frame.curve.windows(2).all(|p| p[0][0] <= p[1][0]));
            assert!(kind.point(&frame).0 <= SILENT_DB);
            let range = if kind == Transfer::Gate { QUIET } else { LOUD };
            assert!(frame.values[2] >= range.0 && frame.values[2] <= range.1);
        }
    }
}
