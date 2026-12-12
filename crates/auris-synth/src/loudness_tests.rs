//! Every instrument in the pack at its default settings, held to the level reference.

use auris_core::PluginRegistry;
use auris_dsp::loudness::integrated_lufs;

use crate::SynthPack;
use crate::level_reference::{phrase, render, target};

/// How far from its [`target`] an instrument may sit.
const TOLERANCE_DB: f32 = 1.0;

#[test]
fn every_instrument_plays_its_phrase_at_the_same_loudness() {
    let mut registry = PluginRegistry::new();
    registry.install::<SynthPack>();
    let ids: Vec<String> = registry.instruments().map(|d| d.id.to_string()).collect();
    let measured: Vec<(String, f32, f32, f32)> = ids
        .into_iter()
        .map(|id| {
            let mut instrument = registry.create_instrument(&id).unwrap();
            let rendered = render(instrument.as_mut(), &phrase(&id));
            let lufs = integrated_lufs(&rendered).unwrap_or(f32::NEG_INFINITY);
            let peak = (0..2)
                .flat_map(|channel| rendered.channel(channel).iter())
                .fold(0.0f32, |acc, sample| acc.max(sample.abs()));
            let target = target(&id);
            (id, lufs - target, 20.0 * peak.log10(), target)
        })
        .collect();
    let table: String = measured
        .iter()
        .map(|(id, off, peak, target)| {
            format!(
                "{id:32} {:7.2} LUFS ({off:+.2} from {target:.2})  peak {peak:6.2} dBFS\n",
                target + off
            )
        })
        .collect();
    println!("{table}");
    let outliers: Vec<&(String, f32, f32, f32)> = measured
        .iter()
        .filter(|(_, off, peak, _)| off.abs() > TOLERANCE_DB || *peak > -1.0)
        .collect();
    assert!(
        outliers.is_empty(),
        "more than {TOLERANCE_DB} LU from the target or above -1 dBFS: {outliers:?}\n{table}"
    );
}
