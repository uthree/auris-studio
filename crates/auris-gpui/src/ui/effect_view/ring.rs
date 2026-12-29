//! Shared ring modulator cycle and spectrum readings.
use auris_session::{
    RESONANCE_CURVE, ResonanceFrame,
    prelude::{ring_mod_cycle, ring_mod_sidebands},
};
pub(crate) const HZ: (f32, f32) = (20., 20_000.);

pub(crate) fn preview(frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let [carrier, mix] = ["frequency", "mix"].map(get);
    frame.curve = ring_mod_cycle(mix);
    frame.curve_len = RESONANCE_CURVE;
    frame.values[..5].copy_from_slice(&[carrier, 0.0, frame.curve[0][1], mix, 0.0]);
}

#[derive(Clone, Copy)]
pub(crate) struct Bands {
    pub(crate) heard: f32,
    pub(crate) dry: f32,
    pub(crate) sidebands: [f32; 2],
    pub(crate) wet: f32,
}

pub(crate) fn bands(frame: &ResonanceFrame) -> Option<Bands> {
    let [carrier, _, _, mix, heard, ..] = frame.values;
    if !heard.is_finite() || heard <= 0. || !carrier.is_finite() || !mix.is_finite() {
        return None;
    }
    Some(Bands {
        heard,
        dry: 1. - mix,
        sidebands: ring_mod_sidebands(carrier, heard),
        wet: 0.5 * mix,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dry_and_wet_peaks_follow_the_mix_and_a_missing_pitch_has_no_sidebands() {
        let mut frame = ResonanceFrame::default();
        preview(
            &mut frame,
            |key| if key == "frequency" { 300. } else { 0.5 },
        );
        assert!(bands(&frame).is_none());
        assert_eq!(frame.curve_len, RESONANCE_CURVE);
        assert_eq!(frame.values[2], 0.5);
        frame.values[4] = 500.;
        let b = bands(&frame).unwrap();
        assert_eq!(b.heard, 500.);
        assert_eq!(b.sidebands, [200., 800.]);
        assert_eq!((b.dry, b.wet), (0.5, 0.25));
        assert!(b.sidebands.iter().all(|v| (HZ.0..=HZ.1).contains(v)));
        frame.values[4] = f32::NAN;
        assert!(bands(&frame).is_none());
    }
}
