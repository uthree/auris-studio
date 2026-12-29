//! Delay and room response calculations for desktop and touch displays.
use auris_session::{RESONANCE_CURVE, RESONANCE_RESPONSE, ResonanceFrame, prelude::*};
/// The faintest echo that is drawn, against the sound it is an echo of.
const FAINTEST_ECHO: f32 = 0.004;
/// How many echoes a graph has room for, and how few it is not worth drawing for.
const ECHOES: (f32, f32) = (12.5, 2.5);
/// The longest comb of the reverb, rounded up, in milliseconds.
pub(crate) const LONGEST_COMB_MS: f32 = 40.0;
/// How tall a level is drawn where there is no axis to read it on: nought sixty decibels down,
/// one at full scale.
pub(crate) fn height(level: f32) -> f32 {
    if level > 0.0 {
        (1.0 + level.log10() / 3.0).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The smallest of one, two and five times a power of ten that is no smaller than `wanted`: the
/// end of an axis that has to move with a parameter, and does it in steps so that the parameter
/// is seen to move.
pub(crate) fn round_up(wanted: f32) -> f32 {
    if !(wanted.is_finite() && wanted > 0.0) {
        return 1.0;
    }
    let decade = 10f32.powf(wanted.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .map(|digit| digit * decade)
        .into_iter()
        .find(|round| *round >= wanted * 0.999)
        .unwrap_or(10.0 * decade)
}

pub(crate) fn delay(frame: &mut ResonanceFrame, bpm: f64, get: impl Fn(&str) -> f32) {
    let ms = delay_time_ms(get("time_ms"), get("sync"), bpm);
    let [feedback, damping, mix, ping_pong] =
        ["feedback", "damping_hz", "mix", "ping_pong"].map(get);
    let seconds = ms / 1_000.0;
    [
        (frame.curve, frame.curve_len),
        (frame.trace, frame.trace_len),
    ] = echo_taps(seconds, feedback, ping_pong >= 0.5);
    frame.values[..5].copy_from_slice(&[seconds, feedback, damping, mix, ping_pong]);
}

pub(crate) fn reverb(frame: &mut ResonanceFrame, rate: f64, get: impl Fn(&str) -> f32) {
    let [room, damping, width, mix, pre_delay] =
        ["room_size", "damping", "width", "mix", "pre_delay_ms"].map(get);
    let combs = reverb_combs_ms(rate);
    frame.string_count = combs.len();
    for (string, ms) in frame.strings.iter_mut().zip(combs) {
        string.pitch = ms;
    }
    frame.curve = reverb_decay(room, damping, rate);
    frame.curve_len = RESONANCE_CURVE;
    frame.values[..5].copy_from_slice(&[room, damping, width, mix, pre_delay]);
}

/// How loud one side of a delay will be from now on with nothing more going into it, as
/// `[seconds from now, level]`, as far as `end`.
///
/// `line` is a frame's response: what is on the left side's line and then on the right's, each
/// from the newest to the one about to be heard. Once heard, a sound goes round again as the
/// feedback has it, and with `ping_pong` it does so on the other side.
pub(crate) fn still_to_come(
    line: &[f32; RESONANCE_RESPONSE],
    [seconds, feedback]: [f32; 2],
    ping_pong: bool,
    side: usize,
    end: f32,
) -> Vec<(f32, f32)> {
    let half = line.len() / 2;
    let mut points = Vec::new();
    let mut share = 1.0;
    for trip in 0..ECHOES.0 as usize {
        if !(trip as f32 * seconds < end && share > FAINTEST_ECHO) {
            break;
        }
        let from = if ping_pong { (side + trip) % 2 } else { side };
        let heard_first = line[from * half..][..half].iter().rev();
        points.extend(heard_first.enumerate().map(|(index, level)| {
            let along = (index as f32 + 0.5) / half as f32;
            ((trip as f32 + along) * seconds, share * level)
        }));
        share *= feedback;
    }
    points
}

/// How high a curve is at `x`, straight between its points and level beyond the last of them.
pub(crate) fn height_at(points: &[[f32; 2]], x: f32) -> Option<f32> {
    let after = points.iter().position(|point| point[0] >= x)?;
    let [right, high] = points[after];
    let Some([left, low]) = after.checked_sub(1).map(|before| points[before]) else {
        return Some(high);
    };
    Some(low + (high - low) * (x - left) / (right - left).max(f32::MIN_POSITIVE))
}

pub(crate) struct Echoes<'a> {
    pub(crate) taps: [&'a [[f32; 2]]; 2],
    pub(crate) last: f32,
    pub(crate) echoes: usize,
    pub(crate) end: f32,
}
pub(crate) fn echoes(frame: &ResonanceFrame) -> Echoes<'_> {
    let seconds = frame.values[0];
    let ping_pong = frame.values[4] >= 0.5;
    let taps = [
        &frame.curve[..frame.curve_len.min(frame.curve.len())],
        &frame.trace[..frame.trace_len.min(frame.trace.len())],
    ];
    let last = taps
        .iter()
        .filter_map(|side| side.last())
        .map(|[when, _]| *when)
        .fold(0.0, f32::max);
    let echoes = if ping_pong {
        taps[0].len() + taps[1].len()
    } else {
        taps[0].len()
    };
    let (most, fewest) = ECHOES;
    let end = round_up(last.max(fewest * seconds).min(most * seconds));

    Echoes {
        taps,
        last,
        echoes,
        end,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synced_taps_follow_the_tempo_and_alternate() {
        let mut frame = ResonanceFrame::default();
        let get = |key: &str| match key {
            "sync" => 5.,
            "ping_pong" => 1.,
            "feedback" => 0.5,
            _ => 0.,
        };
        delay(&mut frame, 120., get);
        let fast = frame.values[0];
        delay(&mut frame, 60., get);
        assert!((frame.values[0] - 2. * fast).abs() < 0.0001 && fast > 0.);
        let e = echoes(&frame);
        assert_eq!(e.echoes, e.taps[0].len() + e.taps[1].len());
        assert!(e.last > 0. && e.end >= frame.values[0]);
        let mut line = [0.; RESONANCE_RESPONSE];
        line[RESONANCE_RESPONSE / 2 - 1] = 1.;
        let points = still_to_come(&line, [fast, 0.5], true, 1, e.end);
        assert_eq!(points[RESONANCE_RESPONSE / 2].1, 0.5);
    }
    #[test]
    fn room_has_finite_decay_and_comb_lengths() {
        let mut frame = ResonanceFrame::default();
        reverb(&mut frame, 48000., |_| 0.5);
        assert!(frame.string_count > 0);
        assert!(
            frame.strings[..frame.string_count]
                .iter()
                .all(|c| c.pitch > 0. && c.pitch <= LONGEST_COMB_MS)
        );
        for hz in [1000., 8000.] {
            assert!(height_at(&frame.curve, hz).unwrap() > 0.);
        }
        assert_eq!(height(0.), 0.);
        assert_eq!(height(1.), 1.);
    }
}
