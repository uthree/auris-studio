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

/// How far from its [`target`] each of the organ's four instruments may sit, and how much
/// headroom it keeps. They are one plugin: choosing another must not ask for the fader.
const ORGAN_TOLERANCE_DB: f32 = 0.4;
const ORGAN_PEAK_DBFS: f32 = -1.5;

#[test]
fn every_organ_and_free_reed_plays_its_phrase_at_the_same_loudness() {
    use auris_core::Parameterized;

    let id = crate::Organ::ID;
    let target = target(id);
    let mut table = String::new();
    let mut outliers = Vec::new();
    for (choice, name) in [
        "Tonewheel",
        "Pipe",
        "Accordion",
        "Harmonica",
        "Melodica",
        "Cathedral",
        "Combo",
        "House",
    ]
    .into_iter()
    .enumerate()
    {
        let mut organ = crate::Organ::new();
        assert!(organ.set_param_by_key("instrument", choice as f32));
        let rendered = render(&mut organ, &phrase(id));
        let lufs = integrated_lufs(&rendered).unwrap_or(f32::NEG_INFINITY);
        let peak = (0..2)
            .flat_map(|channel| rendered.channel(channel).iter())
            .fold(0.0f32, |acc, sample| acc.max(sample.abs()));
        let peak = 20.0 * peak.log10();
        table.push_str(&format!(
            "{name:10} {lufs:7.2} LUFS ({:+.2} from {target:.2})  peak {peak:6.2} dBFS\n",
            lufs - target
        ));
        if (lufs - target).abs() > ORGAN_TOLERANCE_DB || peak > ORGAN_PEAK_DBFS {
            outliers.push(name);
        }
    }
    println!("{table}");
    assert!(
        outliers.is_empty(),
        "more than {ORGAN_TOLERANCE_DB} LU from the target or above {ORGAN_PEAK_DBFS} dBFS: \
         {outliers:?}\n{table}"
    );
}

/// How far from its [`target`] each of the harpsichord's registrations may sit: drawing another
/// stop changes the colour of a part and not its place in the mix.
const HARPSICHORD_TOLERANCE_DB: f32 = 0.35;
const HARPSICHORD_PEAK_DBFS: f32 = -1.5;

#[test]
fn every_registration_of_the_harpsichord_plays_its_phrase_at_the_same_loudness() {
    use auris_core::Parameterized;

    let id = crate::Model::Harpsichord.id();
    let target = target(id);
    let choices = crate::Physical::new(crate::Model::Harpsichord)
        .descriptor_for_key("registration")
        .unwrap()
        .choices
        .clone();
    assert_eq!(choices.len(), 4);
    let mut table = String::new();
    let mut outliers = Vec::new();
    for (choice, name) in choices.iter().enumerate() {
        let mut harpsichord = crate::Physical::new(crate::Model::Harpsichord);
        assert!(harpsichord.set_param_by_key("registration", choice as f32));
        let rendered = render(&mut harpsichord, &phrase(id));
        let lufs = integrated_lufs(&rendered).unwrap_or(f32::NEG_INFINITY);
        let peak = (0..2)
            .flat_map(|channel| rendered.channel(channel).iter())
            .fold(0.0f32, |acc, sample| acc.max(sample.abs()));
        let peak = 20.0 * peak.log10();
        table.push_str(&format!(
            "{name:18} {lufs:7.2} LUFS ({:+.2} from {target:.2})  peak {peak:6.2} dBFS\n",
            lufs - target
        ));
        if (lufs - target).abs() > HARPSICHORD_TOLERANCE_DB || peak > HARPSICHORD_PEAK_DBFS {
            outliers.push(name);
        }
    }
    println!("{table}");
    assert!(
        outliers.is_empty(),
        "more than {HARPSICHORD_TOLERANCE_DB} LU from the target or above \
         {HARPSICHORD_PEAK_DBFS} dBFS: {outliers:?}\n{table}"
    );
}

/// How far from its [`target`] each of the three folk fiddles may sit, and how much headroom
/// it keeps. They are one plugin: choosing another must not ask for the fader.
const FOLK_BOWED_TOLERANCE_DB: f32 = 0.35;
const FOLK_BOWED_PEAK_DBFS: f32 = -1.5;

#[test]
fn every_folk_bowed_instrument_plays_its_phrase_at_the_same_loudness() {
    let id = "auris.physical.erhu";
    let target = target(id);
    let mut registry = PluginRegistry::new();
    registry.install::<SynthPack>();
    let mut table = String::new();
    let mut outliers = Vec::new();
    for (choice, name) in ["Erhu", "Morin Khuur", "Hurdy-Gurdy"]
        .into_iter()
        .enumerate()
    {
        let mut instrument = registry.create_instrument(id).unwrap();
        assert!(instrument.set_param_by_key("instrument", choice as f32));
        let rendered = render(instrument.as_mut(), &phrase(id));
        let lufs = integrated_lufs(&rendered).unwrap_or(f32::NEG_INFINITY);
        let peak = (0..2)
            .flat_map(|channel| rendered.channel(channel).iter())
            .fold(0.0f32, |acc, sample| acc.max(sample.abs()));
        let peak = 20.0 * peak.log10();
        table.push_str(&format!(
            "{name:12} {lufs:7.2} LUFS ({:+.2} from {target:.2})  peak {peak:6.2} dBFS\n",
            lufs - target
        ));
        if (lufs - target).abs() > FOLK_BOWED_TOLERANCE_DB || peak > FOLK_BOWED_PEAK_DBFS {
            outliers.push(name);
        }
    }
    println!("{table}");
    assert!(
        outliers.is_empty(),
        "more than {FOLK_BOWED_TOLERANCE_DB} LU from the target or above \
         {FOLK_BOWED_PEAK_DBFS} dBFS: {outliers:?}\n{table}"
    );
}
