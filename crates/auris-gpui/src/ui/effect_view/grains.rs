//! A shared view of the grain cloud, including the recorded sound underneath it.
use super::echo::height;
use auris_session::{
    ResonanceFrame,
    prelude::{grain_pitches, grain_rate},
};
/// How far a grain is moved in pitch at most, in semitones.
pub(crate) const GRAIN_PITCHES: (f32, f32) = (-12.0, 36.0);
/// How much of the sound a cloud of grains keeps to play from, in seconds.
const RECORDING: f32 = 2.5;

pub(crate) fn preview(frame: &mut ResonanceFrame, bpm: f64, get: impl Fn(&str) -> f32) {
    let [mode, grain, density, sync, spray, pitch, shimmer] = [
        "mode", "grain_ms", "density", "sync", "spray", "pitch", "shimmer",
    ]
    .map(get);
    frame.values = [
        grain / 1_000.0,
        grain_rate(mode, grain, density, sync, bpm),
        RECORDING,
        mode,
        0.0,
        spray / 1_000.0,
        pitch,
        shimmer,
    ];
}

/// The pitches a grain of a cloud may be at, each once and with the part of all grains that are:
/// the highest there is stands for everything that would be over it.
pub(crate) fn cloud_pitches(mode: f32, pitch: f32, shimmer: f32) -> Vec<[f32; 2]> {
    let mut found: Vec<[f32; 2]> = Vec::new();
    for [semitones, share] in grain_pitches(mode, pitch, shimmer) {
        match found.iter_mut().find(|[there, _]| *there == semitones) {
            Some([_, all]) => *all += share,
            None => found.push([semitones, share]),
        }
    }
    found.retain(|[_, share]| *share > 0.005);
    found
}

pub(crate) fn duration(recording: f32) -> f32 {
    if recording.is_finite() && recording > 0. {
        recording
    } else {
        RECORDING
    }
}

pub(crate) struct Grain {
    pub(crate) time: f32,
    pub(crate) pitch: f32,
    pub(crate) pan: f32,
    pub(crate) level: f32,
    pub(crate) radius: f32,
}

pub(crate) fn points(frame: &ResonanceFrame) -> impl Iterator<Item = Grain> + '_ {
    frame
        .curve
        .iter()
        .take(frame.curve_len)
        .zip(frame.trace.iter().take(frame.trace_len))
        .filter(|(position, signal)| position.iter().chain(signal.iter()).all(|v| v.is_finite()))
        .map(|(&[behind, pitch], &[level, pan])| Grain {
            time: -behind,
            pitch,
            pan,
            level,
            radius: 2. + 6. * level.abs().min(1.).sqrt(),
        })
}

pub(crate) fn recorded(frame: &ResonanceFrame) -> impl Iterator<Item = (f32, f32)> + '_ {
    let long = duration(frame.values[2]);
    let steps = frame.response.len() as f32;
    frame
        .response
        .iter()
        .enumerate()
        .map(move |(step, level)| (-(step as f32 + 0.5) / steps * long, height(*level)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_pitch_of_a_cloud_is_listed_once() {
        for mode in [0.0, 1.0, 2.0, 3.0] {
            for pitch in [-12.0, 0.0, 20.0, 24.0] {
                let pitches = cloud_pitches(mode, pitch, 0.6);
                let all: f32 = pitches.iter().map(|[_, share]| share).sum();
                assert!((all - 1.0).abs() < 1.0e-5, "{all} of the grains are listed");
                for (index, [semitones, _]) in pitches.iter().enumerate() {
                    assert!(pitches[..index].iter().all(|[there, _]| there != semitones));
                }
            }
        }
        // Two octaves up, three of the four are as high as a grain can go.
        assert_eq!(cloud_pitches(1.0, 24.0, 0.6).len(), 2);
        // Without shimmer there is the one pitch.
        assert_eq!(cloud_pitches(1.0, 7.0, 0.0), [[7.0, 1.0]]);
    }

    #[test]
    fn paired_grains_keep_direction_and_position_on_the_recording() {
        let mut f = ResonanceFrame::default();
        preview(&mut f, 120., |key| match key {
            "grain_ms" => 100.,
            "density" => 20.,
            _ => 0.,
        });
        assert_eq!(f.values[0], 0.1);
        assert_eq!(f.values[2], 2.5);
        f.curve[..3].copy_from_slice(&[[0.2, 12.], [0.3, 0.], [0.4, -12.]]);
        f.trace[..2].copy_from_slice(&[[-0.25, 0.7], [f32::NAN, 0.]]);
        f.curve_len = 3;
        f.trace_len = 2;
        let grains: Vec<_> = points(&f).collect();
        assert_eq!(grains.len(), 1);
        let g = &grains[0];
        assert_eq!(
            (g.time, g.pitch, g.pan, g.level, g.radius),
            (-0.2, 12., 0.7, -0.25, 5.)
        );
        assert!((GRAIN_PITCHES.0..=GRAIN_PITCHES.1).contains(&g.pitch));
        f.response[0] = 1.;
        let outline: Vec<_> = recorded(&f).collect();
        assert_eq!(outline[0].1, 1.);
        assert!(outline.windows(2).all(|w| w[0].0 > w[1].0));
        assert_eq!(duration(f32::NAN), 2.5);
    }
}
