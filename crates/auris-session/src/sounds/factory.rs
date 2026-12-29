//! Editable factory patches grouped by their underlying physical instrument.

use std::sync::OnceLock;

use auris_core::{Effect, Instrument, Parameterized, PluginState};
use auris_dsp::{GranularCloud, TransientShaper};
use auris_synth::prism::fx_rack::FxKind;
use auris_synth::prism::lfo::{MsegPreset, MsegShape};
use auris_synth::prism::matrix::{
    ModRoute, ModSource, PrismPatch, default_fx_order, default_lfo_shapes,
};
use auris_synth::{
    AuxPercussion, BotanicalKit, Choir, DrumKit, GuitarCabinet, Model, Organ, Physical,
    PlateReverb, Prism, RotarySpeaker, SpringReverb, TubeStage,
};

use super::{SoundPreset, SoundPresetEffect};

/// One basic physical instrument and the starting patches derived from it.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundFamily {
    /// Stable plugin identity shared by all patches in this family.
    pub instrument_id: String,
    /// Complete, independently editable patches in browser order.
    pub presets: Vec<SoundPreset>,
}

type Patch<'a> = (&'a str, &'a [(&'a str, f32)]);
type ChainedPatch<'a> = (&'a str, &'a [(&'a str, f32)], Vec<SoundPresetEffect>);

fn insert_effect(effect: impl Effect, overrides: &[(&str, f32)]) -> SoundPresetEffect {
    let mut state = PluginState::empty();
    for param in effect.parameters() {
        state.params.insert(param.key.to_string(), param.default);
    }
    for (key, value) in overrides {
        state.params.insert((*key).into(), *value);
    }
    SoundPresetEffect {
        effect_id: effect.descriptor().id.to_string(),
        enabled: true,
        state,
        file: None,
    }
}

fn with_effects(mut family: SoundFamily, chained: &[ChainedPatch<'_>]) -> SoundFamily {
    let defaults = family.presets[0].state.clone();
    let instrument_id = family.instrument_id.clone();
    for (name, overrides, effects) in chained {
        let mut state = defaults.clone();
        for (key, value) in *overrides {
            state.params.insert((*key).into(), *value);
        }
        family.presets.push(SoundPreset {
            name: (*name).into(),
            instrument_id: instrument_id.clone(),
            state,
            file: None,
            soundfont: None,
            effects: effects.clone(),
        });
    }
    family
}

fn family(instrument: impl Instrument, patches: &[Patch<'_>]) -> SoundFamily {
    let instrument_id = instrument.descriptor().id.to_string();
    let mut defaults = PluginState::empty();
    for param in instrument.parameters() {
        defaults.params.insert(param.key.to_string(), param.default);
    }
    if let Some(map) = auris_synth::authored_drum_map(&instrument_id) {
        map.store(&mut defaults);
    }
    let presets = patches
        .iter()
        .map(|(name, overrides)| {
            let mut state = defaults.clone();
            for (key, value) in *overrides {
                state.params.insert((*key).into(), *value);
            }
            SoundPreset {
                name: (*name).into(),
                instrument_id: instrument_id.clone(),
                state,
                file: None,
                soundfont: None,
                effects: Vec::new(),
            }
        })
        .collect();
    SoundFamily {
        instrument_id,
        presets,
    }
}

/// Factory patches for every physical instrument, cached outside rendering and audio callbacks.
///
/// Each family's first patch uses the instrument's existing defaults. Other patches override
/// ordinary exposed controls, and use the same application and saving path as user sounds.
/// A patch that changes how loud the instrument comes out carries its own `level` as well, set
/// so that it plays at its [`auris_synth::level_reference::target`] like its family's first.
pub fn factory_sound_families() -> &'static [SoundFamily] {
    static FAMILIES: OnceLock<Vec<SoundFamily>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        vec![
            family(
                Physical::new(Model::Violin),
                &[
                    // A section plays chords; a soloist plays one line, and slurs it.
                    ("String section", &[]),
                    (
                        "Violin",
                        &[
                            ("instrument", 1.0),
                            ("players", 1.0),
                            ("legato", 1.0),
                            ("vibrato", 0.45),
                        ],
                    ),
                    (
                        "Viola",
                        &[
                            ("instrument", 2.0),
                            ("players", 1.0),
                            ("legato", 1.0),
                            ("vibrato", 0.4),
                            ("bow_pressure", 0.45),
                            ("level", -14.4),
                        ],
                    ),
                    (
                        "Cello",
                        &[
                            ("instrument", 3.0),
                            ("players", 1.0),
                            ("legato", 1.0),
                            ("vibrato", 0.4),
                            ("bow_pressure", 0.45),
                            ("release", 0.3),
                            ("level", -15.8),
                        ],
                    ),
                    (
                        "Contrabass",
                        &[
                            ("instrument", 4.0),
                            ("players", 1.0),
                            ("legato", 1.0),
                            ("vibrato", 0.2),
                            ("bow_pressure", 0.5),
                            ("bow_response", 0.06),
                            ("release", 0.35),
                            ("level", -17.3),
                        ],
                    ),
                    (
                        "Pizzicato strings",
                        &[("technique", 1.0), ("players", 4.0), ("level", -6.0)],
                    ),
                    (
                        "Tremolo strings",
                        &[("technique", 2.0), ("players", 4.0), ("level", -8.0)],
                    ),
                    (
                        "Sul ponticello",
                        &[
                            ("position", 0.045),
                            ("bow_pressure", 0.6),
                            ("players", 2.0),
                            ("level", -12.3),
                        ],
                    ),
                    (
                        "Sul tasto",
                        &[
                            ("position", 0.2),
                            ("bow_pressure", 0.25),
                            ("bow_speed", 0.6),
                            ("damping", 0.5),
                            ("level", -8.5),
                        ],
                    ),
                ],
            ),
            with_effects(
                family(
                    Physical::new(Model::Piano),
                    &[
                        ("Grand piano", &[]),
                        (
                            "Felt piano",
                            &[
                                ("hardness", 0.15),
                                ("damping", 0.2),
                                ("sympathetic", 0.4),
                                ("level", -11.2),
                            ],
                        ),
                        (
                            "Bright piano",
                            &[("hardness", 0.9), ("position", 0.1), ("level", -12.2)],
                        ),
                        (
                            "Honky-tonk piano",
                            &[("detune", 7.0), ("hardness", 0.6), ("level", -10.6)],
                        ),
                    ],
                ),
                &[(
                    "Botanica petal piano",
                    &[
                        ("hardness", 0.16),
                        ("damping", 0.22),
                        ("sympathetic", 0.45),
                        ("level", -7.61),
                    ],
                    vec![insert_effect(
                        GranularCloud::new(),
                        &[
                            ("mode", 0.0),
                            ("grain_ms", 72.0),
                            ("density", 22.0),
                            ("pitch", 12.0),
                            ("shimmer", 0.55),
                            ("spray", 140.0),
                            ("reverse", 0.30),
                            ("feedback", 0.28),
                            ("mix", 0.38),
                        ],
                    )],
                )],
            ),
            family(
                Physical::new(Model::Harpsichord),
                &[
                    ("Concert harpsichord", &[]),
                    ("Full baroque harpsichord", &[("registration", 1.0)]),
                    ("Virginal single 8'", &[("registration", 2.0)]),
                    ("Lute stop harpsichord", &[("registration", 3.0)]),
                ],
            ),
            family(
                Physical::new(Model::ElectricPiano),
                &[
                    ("Tine electric piano", &[]),
                    (
                        "Suitcase electric piano",
                        &[("tremolo", 0.55), ("tremolo_rate", 4.2)],
                    ),
                    ("Reed electric piano", &[("instrument", 1.0)]),
                    ("Funk clavinet", &[("instrument", 2.0)]),
                ],
            ),
            with_effects(
                family(
                    Organ::new(),
                    &[
                        ("Tonewheel organ", &[]),
                        ("Church pipe organ", &[("instrument", 1.0)]),
                        ("Musette accordion", &[("instrument", 2.0)]),
                        ("Blues harmonica", &[("instrument", 3.0)]),
                        ("Melodica", &[("instrument", 4.0)]),
                        (
                            "Direct melodica",
                            &[
                                ("instrument", 4.0),
                                ("upper_drawbars", 0.92),
                                ("click", 0.45),
                                ("level", -9.01),
                            ],
                        ),
                        (
                            "Cathedral reed trumpet",
                            &[
                                ("instrument", 5.0),
                                ("sub_drawbars", 0.65),
                                ("foundation", 0.95),
                                ("upper_drawbars", 0.78),
                                ("mixture", 0.42),
                                ("drive", 0.85),
                                ("click", 0.50),
                                ("chorus", 0.42),
                                ("release", 0.14),
                                ("level", -14.52),
                            ],
                        ),
                        (
                            "60s combo organ",
                            &[
                                ("instrument", 6.0),
                                ("sub_drawbars", 0.48),
                                ("foundation", 0.88),
                                ("upper_drawbars", 0.76),
                                ("mixture", 0.58),
                                ("percussion", 1.0),
                                ("drive", 0.72),
                                ("click", 0.48),
                                ("chorus", 0.28),
                                ("vibrato", 0.14),
                                ("release", 0.025),
                                ("level", -16.75),
                            ],
                        ),
                        (
                            "90s house organ",
                            &[
                                ("instrument", 7.0),
                                ("sub_drawbars", 0.88),
                                ("foundation", 0.92),
                                ("upper_drawbars", 0.86),
                                ("mixture", 0.18),
                                ("percussion", 2.0),
                                ("click", 0.58),
                                ("drive", 0.28),
                                ("chorus", 0.42),
                                ("vibrato", 0.0),
                                ("attack", 0.002),
                                ("release", 0.055),
                                ("level", -13.79),
                            ],
                        ),
                    ],
                ),
                &[
                    (
                        "Rotary rock organ",
                        &[("drive", 0.55), ("mixture", 0.45), ("level", -11.9)],
                        vec![insert_effect(
                            RotarySpeaker::new(),
                            &[("speed", 2.0), ("drive", 0.35), ("mix", 1.0)],
                        )],
                    ),
                    (
                        "Cathedral grand tutti",
                        &[
                            ("instrument", 5.0),
                            ("sub_drawbars", 0.88),
                            ("foundation", 0.95),
                            ("upper_drawbars", 0.82),
                            ("mixture", 0.78),
                            ("drive", 0.78),
                            ("click", 0.45),
                            ("chorus", 0.55),
                            ("release", 0.22),
                            ("level", -12.69),
                        ],
                        vec![insert_effect(
                            PlateReverb::new(),
                            &[
                                ("decay", 3.6),
                                ("damping", 0.32),
                                ("size", 1.5),
                                ("predelay", 28.0),
                                ("mix", 0.34),
                                ("width", 1.0),
                            ],
                        )],
                    ),
                    (
                        "Psychedelic combo organ",
                        &[
                            ("instrument", 6.0),
                            ("sub_drawbars", 0.42),
                            ("foundation", 0.85),
                            ("upper_drawbars", 0.82),
                            ("mixture", 0.72),
                            ("percussion", 2.0),
                            ("drive", 0.88),
                            ("click", 0.55),
                            ("chorus", 0.45),
                            ("vibrato", 0.18),
                            ("release", 0.030),
                            ("level", -17.26),
                        ],
                        vec![insert_effect(
                            SpringReverb::new(),
                            &[
                                ("decay", 2.2),
                                ("length", 1.15),
                                ("dispersion", 0.72),
                                ("drive_db", 4.5),
                                ("tone", 4_800.0),
                                ("mix", 0.28),
                                ("width", 0.85),
                            ],
                        )],
                    ),
                ],
            ),
            with_effects(
                family(
                    Physical::new(Model::Guitar),
                    &[
                        ("Acoustic guitar", &[]),
                        (
                            "Nylon guitar",
                            &[("hardness", 0.06), ("position", 0.28), ("level", -12.0)],
                        ),
                        (
                            "Steel guitar",
                            &[
                                ("hardness", 0.45),
                                ("position", 0.22),
                                ("decay", 14.5),
                                ("damping", 0.08),
                                ("level", -13.1),
                            ],
                        ),
                        (
                            "Muted guitar",
                            &[
                                ("hardness", 0.5),
                                ("damping", 0.8),
                                ("decay", 0.55),
                                ("release", 0.06),
                                ("level", -2.7),
                            ],
                        ),
                        ("Piezo guitar", &[("pickup", 1.0), ("level", -15.5)]),
                    ],
                ),
                &[(
                    "Botanica crystal guitar",
                    &[("hardness", 0.14), ("position", 0.26), ("level", -9.06)],
                    vec![insert_effect(
                        GranularCloud::new(),
                        &[
                            ("mode", 1.0),
                            ("grain_ms", 85.0),
                            ("density", 24.0),
                            ("pitch", 12.0),
                            ("shimmer", 0.65),
                            ("spray", 160.0),
                            ("reverse", 0.25),
                            ("feedback", 0.32),
                            ("mix", 0.36),
                        ],
                    )],
                )],
            ),
            with_effects(
                family(
                    Physical::new(Model::ElectricGuitar),
                    &[
                        ("Clean electric guitar", &[]),
                        (
                            "Warm electric guitar",
                            &[
                                ("tone", 1600.0),
                                ("pickup_position", 0.26),
                                ("hardness", 0.12),
                                ("level", -12.0),
                            ],
                        ),
                        (
                            "Bright electric guitar",
                            &[
                                ("tone", 6500.0),
                                ("pickup_position", 0.08),
                                ("hardness", 0.4),
                                ("level", -10.0),
                            ],
                        ),
                        ("Guitar harmonics", &[("technique", 1.0), ("level", -5.5)]),
                        (
                            "Rock rhythm DI",
                            &[
                                ("pickup_position", 0.07),
                                ("coil_spacing", 18.0),
                                ("finger_noise", 0.0),
                                ("position", 0.105),
                                ("hardness", 0.68),
                                ("tone", 3800.0),
                                ("pickup_q", 1.15),
                                ("fret_buzz", 0.24),
                                ("release", 0.045),
                                ("width", 0.0),
                                ("level", -8.85),
                            ],
                        ),
                        (
                            "Palm muted DI",
                            &[
                                ("pickup_position", 0.07),
                                ("coil_spacing", 18.0),
                                ("finger_noise", 0.0),
                                ("position", 0.105),
                                ("hardness", 0.72),
                                ("tone", 3800.0),
                                ("pickup_q", 1.15),
                                ("palm_mute", 0.6),
                                ("release", 0.035),
                                ("width", 0.0),
                                ("level", -8.85),
                            ],
                        ),
                        (
                            "Rock lead DI",
                            &[
                                ("pickup_position", 0.24),
                                ("coil_spacing", 18.0),
                                ("finger_noise", 0.0),
                                ("position", 0.16),
                                ("hardness", 0.5),
                                ("tone", 2900.0),
                                ("pickup_q", 1.2),
                                ("decay", 13.0),
                                ("release", 0.14),
                                ("width", 0.0),
                                ("level", -12.54),
                            ],
                        ),
                    ],
                ),
                &[
                    (
                        "Crunch electric guitar",
                        &[
                            ("tone", 5200.0),
                            ("pickup_position", 0.14),
                            ("hardness", 0.48),
                            ("level", -9.5),
                        ],
                        vec![
                            insert_effect(
                                TubeStage::new(),
                                &[
                                    ("valve", 0.0),
                                    ("drive_db", 15.0),
                                    ("bias", 0.12),
                                    ("iron", 0.35),
                                    ("output_db", -4.2),
                                ],
                            ),
                            insert_effect(
                                GuitarCabinet::new(),
                                &[
                                    ("cabinet", 1.0),
                                    ("mic_position", 0.26),
                                    ("speaker_drive", 0.25),
                                    ("air", 0.18),
                                    ("output_db", 0.55),
                                ],
                            ),
                        ],
                    ),
                    (
                        "Overdrive electric guitar",
                        &[
                            ("tone", 5800.0),
                            ("pickup_position", 0.10),
                            ("hardness", 0.62),
                            ("level", -9.5),
                        ],
                        vec![
                            insert_effect(
                                TubeStage::new(),
                                &[
                                    ("valve", 0.0),
                                    ("drive_db", 24.0),
                                    ("bias", 0.18),
                                    ("iron", 0.45),
                                    ("output_db", -7.4),
                                ],
                            ),
                            insert_effect(
                                GuitarCabinet::new(),
                                &[
                                    ("cabinet", 2.0),
                                    ("mic_position", 0.28),
                                    ("speaker_drive", 0.38),
                                    ("air", 0.16),
                                    ("output_db", 5.9),
                                ],
                            ),
                        ],
                    ),
                    (
                        "Rock distortion guitar",
                        &[
                            ("tone", 6400.0),
                            ("pickup_position", 0.08),
                            ("hardness", 0.78),
                            ("damping", 0.18),
                            ("level", -9.5),
                        ],
                        vec![
                            insert_effect(
                                TubeStage::new(),
                                &[
                                    ("valve", 0.0),
                                    ("drive_db", 24.0),
                                    ("bias", 0.15),
                                    ("iron", 0.30),
                                    ("output_db", -3.0),
                                ],
                            ),
                            insert_effect(
                                TubeStage::new(),
                                &[
                                    ("valve", 0.0),
                                    ("drive_db", 22.0),
                                    ("bias", 0.22),
                                    ("iron", 0.55),
                                    ("output_db", -8.8),
                                ],
                            ),
                            insert_effect(
                                GuitarCabinet::new(),
                                &[
                                    ("cabinet", 2.0),
                                    ("mic_position", 0.22),
                                    ("speaker_drive", 0.52),
                                    ("air", 0.14),
                                    ("output_db", 10.45),
                                ],
                            ),
                        ],
                    ),
                ],
            ),
            family(
                Physical::new(Model::Bass),
                &[
                    ("Finger bass", &[]),
                    (
                        "Pick bass",
                        &[("hardness", 0.85), ("position", 0.13), ("damping", 0.1)],
                    ),
                    (
                        "Muted bass",
                        &[
                            ("hardness", 0.25),
                            ("damping", 0.8),
                            ("decay", 0.65),
                            ("release", 0.06),
                            ("level", 3.0),
                        ],
                    ),
                    (
                        "Upright bass",
                        &[
                            ("body", 1.0),
                            ("hardness", 0.3),
                            ("position", 0.25),
                            ("damping", 0.48),
                            ("decay", 7.0),
                            ("level", -14.9),
                        ],
                    ),
                    // The hand over the last fret, the bone of the thumb, fresh strings and
                    // a pickup with its top left open.
                    (
                        "Slap bass",
                        &[
                            ("technique", 1.0),
                            ("position", 0.32),
                            ("hardness", 0.7),
                            ("damping", 0.05),
                            ("tone", 4500.0),
                            ("level", -10.0),
                        ],
                    ),
                ],
            ),
            family(
                Physical::new(Model::Bell),
                &[
                    ("Classic bell", &[]),
                    (
                        "Soft bell",
                        &[
                            ("hardness", 0.15),
                            ("damping", 0.35),
                            ("decay", 3.0),
                            ("level", -6.5),
                        ],
                    ),
                    (
                        "Bright bell",
                        &[("hardness", 0.95), ("damping", 0.05), ("level", -13.0)],
                    ),
                    ("Tubular bells", &[("bell", 1.0), ("level", -10.5)]),
                    (
                        "Handbell",
                        &[("bell", 2.0), ("decay", 4.0), ("level", -7.0)],
                    ),
                    (
                        "Singing bowl",
                        &[
                            ("bell", 3.0),
                            ("hardness", 0.3),
                            ("decay", 14.0),
                            ("level", -4.0),
                        ],
                    ),
                    (
                        "Rubbed singing bowl",
                        &[
                            ("bell", 3.0),
                            ("technique", 1.0),
                            ("hardness", 0.35),
                            ("decay", 14.0),
                            ("level", -4.1),
                        ],
                    ),
                ],
            ),
            family(
                Physical::new(Model::Mallet),
                &[
                    ("Marimba", &[]),
                    // Damped as the Iowa vibraphone's notes are, 82 dB a second: the bar's own
                    // eight or so at C4, and the damper's 75.
                    (
                        "Vibraphone",
                        &[
                            ("bar", 1.0),
                            ("tremolo", 0.3),
                            ("release", 0.8),
                            ("level", -18.0),
                        ],
                    ),
                    (
                        "Xylophone",
                        &[("bar", 2.0), ("hardness", 0.7), ("level", -15.0)],
                    ),
                    (
                        "Glockenspiel",
                        &[("bar", 3.0), ("hardness", 0.8), ("level", -12.8)],
                    ),
                    (
                        "Celesta",
                        &[
                            ("bar", 3.0),
                            ("hardness", 0.3),
                            ("body", 0.95),
                            ("release", 0.45),
                            ("level", -16.5),
                        ],
                    ),
                    (
                        "Kalimba",
                        &[
                            ("bar", 4.0),
                            ("hardness", 0.5),
                            ("body", 0.6),
                            ("level", -11.0),
                        ],
                    ),
                    (
                        "Music box",
                        &[
                            ("bar", 4.0),
                            ("hardness", 0.85),
                            ("body", 0.2),
                            ("level", -11.0),
                        ],
                    ),
                    (
                        "Toy piano",
                        &[
                            ("bar", 5.0),
                            ("hardness", 0.72),
                            ("body", 0.65),
                            ("release", 0.25),
                            ("level", -11.59),
                        ],
                    ),
                    (
                        "Hard mallet",
                        &[
                            ("hardness", 0.9),
                            ("decay", 0.8),
                            ("damping", 0.2),
                            ("level", -6.0),
                        ],
                    ),
                    (
                        "Muted mallet",
                        &[
                            ("hardness", 0.3),
                            ("decay", 0.35),
                            ("damping", 0.8),
                            ("level", 6.0),
                        ],
                    ),
                ],
            ),
            family(
                Physical::new(Model::Handpan),
                &[
                    ("Handpan", &[]),
                    ("Steel tongue drum", &[("instrument", 1.0)]),
                    ("Struck glass harp", &[("instrument", 2.0)]),
                    (
                        "Bowed glass harp",
                        &[("instrument", 2.0), ("technique", 1.0)],
                    ),
                    ("Rubbed handpan", &[("technique", 1.0)]),
                ],
            ),
            family(
                Physical::new(Model::Clarinet),
                &[
                    ("Clarinet", &[]),
                    ("Oboe", &[("instrument", 1.0)]),
                    ("Cor anglais", &[("instrument", 2.0)]),
                    ("Bassoon", &[("instrument", 3.0)]),
                    (
                        "Soft clarinet",
                        &[
                            ("pressure", 0.38),
                            ("reed_stiffness", 0.32),
                            ("breath_noise", 0.07),
                            ("attack", 0.12),
                            ("level", 3.7),
                        ],
                    ),
                    (
                        "Breathy clarinet",
                        &[
                            ("pressure", 0.48),
                            ("reed_stiffness", 0.58),
                            ("breath_noise", 0.5),
                            ("attack", 0.06),
                            ("level", -10.0),
                        ],
                    ),
                ],
            ),
            family(
                Physical::new(Model::Saxophone),
                &[
                    ("Alto saxophone", &[]),
                    ("Tenor saxophone", &[("instrument", 1.0)]),
                    ("Soprano saxophone", &[("instrument", 2.0)]),
                    ("Baritone saxophone", &[("instrument", 3.0)]),
                    (
                        "Growl tenor sax",
                        &[("instrument", 1.0), ("technique", 1.0), ("level", -12.72)],
                    ),
                    ("Subtone alto sax", &[("technique", 2.0), ("level", -8.03)]),
                ],
            ),
            family(
                Physical::new(Model::HammeredDulcimer),
                &[
                    ("Hammered dulcimer", &[]),
                    (
                        "Bright dulcimer",
                        &[
                            ("hardness", 0.75),
                            ("position", 0.1),
                            ("damping", 0.08),
                            ("detune", 2.0),
                            ("level", -8.5),
                        ],
                    ),
                    (
                        "Muted dulcimer",
                        &[
                            ("hardness", 0.2),
                            ("decay", 1.0),
                            ("damping", 0.7),
                            ("release", 0.06),
                            ("level", -16.5),
                        ],
                    ),
                ],
            ),
            family(
                Physical::new(Model::Harp),
                &[
                    ("Concert harp", &[]),
                    ("Harp harmonics", &[("technique", 1.0), ("level", -4.2)]),
                    // Plucked nearer the soundboard with the nail's edge: près de la table.
                    (
                        "Bright harp",
                        &[("hardness", 0.45), ("position", 0.12), ("level", -7.5)],
                    ),
                ],
            ),
            family(
                Physical::new(Model::Koto),
                &[
                    ("Concert koto", &[]),
                    ("Tsugaru shamisen", &[("instrument", 1.0)]),
                    ("Ukulele", &[("instrument", 2.0)]),
                    ("Koto harmonics", &[("technique", 1.0), ("level", -9.36)]),
                    ("Koto tremolo", &[("technique", 2.0), ("level", -13.14)]),
                ],
            ),
            family(
                Physical::new(Model::Sitar),
                &[
                    ("Concert sitar", &[]),
                    ("5-string banjo", &[("instrument", 1.0)]),
                    ("Fretless oud", &[("instrument", 2.0)]),
                    ("Sitar tremolo", &[("technique", 2.0)]),
                ],
            ),
            family(
                Physical::new(Model::Timpani),
                &[
                    ("Timpani", &[]),
                    ("Timpani roll", &[("technique", 1.0), ("level", -13.7)]),
                    // Wooden sticks: a harder, shorter stroke.
                    (
                        "Hard-stick timpani",
                        &[("hardness", 0.85), ("level", -17.3)],
                    ),
                ],
            ),
            family(
                Physical::new(Model::Taiko),
                &[
                    ("Nagado taiko", &[]),
                    ("Taiko roll", &[("technique", 1.0), ("level", -13.59)]),
                    ("Melodic tom", &[("instrument", 1.0)]),
                    ("80s synth drum", &[("instrument", 2.0)]),
                    ("Agogo bells", &[("instrument", 3.0)]),
                    ("Woodblock", &[("instrument", 4.0)]),
                ],
            ),
            family(
                Physical::new(Model::Brass),
                &[
                    ("Trumpet", &[]),
                    ("Muted trumpet", &[("mute", 1.0), ("level", -13.7)]),
                    ("Harmon trumpet", &[("mute", 3.0), ("level", -15.6)]),
                    ("French horn", &[("instrument", 1.0)]),
                    ("Trombone", &[("instrument", 2.0)]),
                    ("Tuba", &[("instrument", 3.0)]),
                ],
            ),
            family(
                Physical::new(Model::TinWhistle),
                &[
                    ("Tin whistle", &[]),
                    ("Flute", &[("instrument", 1.0)]),
                    ("Piccolo", &[("instrument", 2.0)]),
                    (
                        "Soft whistle",
                        &[
                            ("pressure", 0.3),
                            ("jet_shape", 0.18),
                            ("breath_noise", 0.05),
                            ("attack", 0.03),
                            ("level", -6.5),
                        ],
                    ),
                    (
                        "Airy whistle",
                        &[
                            ("pressure", 0.4),
                            ("jet_shape", 0.28),
                            ("breath_noise", 0.32),
                            ("level", -9.5),
                        ],
                    ),
                    (
                        "Recorder",
                        &[
                            ("jet_shape", 0.12),
                            ("breath_noise", 0.06),
                            ("level", -12.5),
                        ],
                    ),
                ],
            ),
            family(
                Physical::new(Model::Erhu),
                &[
                    ("Erhu", &[]),
                    ("Morin khuur", &[("instrument", 1.0), ("level", -11.35)]),
                    ("Hurdy-gurdy", &[("instrument", 2.0)]),
                    (
                        "Drone hurdy-gurdy",
                        &[
                            ("instrument", 2.0),
                            ("drone", 0.72),
                            ("buzz", 0.55),
                            ("level", -14.84),
                        ],
                    ),
                ],
            ),
            family(
                Physical::new(Model::Shakuhachi),
                &[
                    ("Shakuhachi", &[]),
                    ("Mura-iki shakuhachi", &[("technique", 1.0)]),
                    ("Bamboo dizi", &[("instrument", 1.0)]),
                    ("Pan flute", &[("instrument", 2.0)]),
                ],
            ),
            family(
                Physical::new(Model::Ocarina),
                &[
                    ("Ocarina", &[]),
                    ("Blown bottle", &[("instrument", 1.0)]),
                    ("Clay xun", &[("instrument", 2.0)]),
                    ("Chiff ocarina", &[("technique", 1.0)]),
                ],
            ),
            family(
                Physical::new(Model::Bagpipe),
                &[
                    ("Highland bagpipe", &[]),
                    ("Shanai", &[("instrument", 1.0)]),
                    ("Apricot duduk", &[("instrument", 2.0)]),
                ],
            ),
            family(
                Choir::new(),
                &[
                    ("Mixed choir", &[]),
                    (
                        "Soprano choir",
                        &[
                            ("voice_size", 0.24),
                            ("tone", 0.3),
                            ("vowel", 1.0),
                            ("level", -7.7),
                        ],
                    ),
                    (
                        "Tenor choir",
                        &[("voice_size", 0.65), ("tone", 0.2), ("vowel", 1.0)],
                    ),
                    (
                        "Bass choir",
                        &[
                            ("voice_size", 0.85),
                            ("tone", 0.18),
                            ("vowel", 1.0),
                            ("level", -7.0),
                        ],
                    ),
                ],
            ),
            with_effects(
                family(
                    DrumKit::new(),
                    &[
                        ("Natural drum kit", &[]),
                        (
                            "Rock drum kit",
                            &[
                                ("hardness", 0.78),
                                ("damping", 0.45),
                                ("decay", 0.95),
                                ("cymbal_decay", 0.34),
                                ("cymbal_level", 3.0),
                                ("kick_tune", 5.0),
                                ("kick_decay", 0.85),
                                ("kick_click", 0.55),
                                ("snare_tune", 1.5),
                                ("snare_wires", 1.45),
                                ("room", 0.3),
                                ("drive", 0.38),
                                ("level", -6.3),
                            ],
                        ),
                        (
                            "Tight pop kit",
                            &[
                                ("hardness", 0.82),
                                ("damping", 0.55),
                                ("decay", 0.85),
                                ("cymbal_decay", 0.26),
                                ("cymbal_level", 1.5),
                                ("kick_tune", 6.5),
                                ("kick_decay", 0.65),
                                ("kick_click", 0.65),
                                ("snare_tune", 3.5),
                                ("snare_wires", 1.6),
                                ("room", 0.15),
                                ("drive", 0.28),
                                ("level", -4.2),
                            ],
                        ),
                        (
                            "Dry drum kit",
                            &[
                                ("hardness", 0.72),
                                ("damping", 0.6),
                                ("decay", 0.8),
                                ("cymbal_decay", 0.45),
                                ("kick_decay", 0.75),
                                ("room", 0.1),
                                ("level", 2.7),
                            ],
                        ),
                        (
                            "Resonant drum kit",
                            &[
                                ("hardness", 0.5),
                                ("damping", 0.12),
                                ("decay", 1.8),
                                ("level", -6.3),
                            ],
                        ),
                        (
                            "Artcore drum kit",
                            &[
                                ("hardness", 0.86),
                                ("damping", 0.58),
                                ("decay", 0.48),
                                ("cymbal_decay", 0.24),
                                ("cymbal_level", 1.5),
                                ("kick_tune", 6.0),
                                ("kick_decay", 0.55),
                                ("kick_click", 0.72),
                                ("snare_tune", 6.5),
                                ("snare_wires", 1.6),
                                ("room", 0.14),
                                ("drive", 0.35),
                                ("level", -2.01),
                            ],
                        ),
                        ("Jazz brush kit", &[("kit_mode", 1.0)]),
                        ("Orchestral percussion kit", &[("kit_mode", 2.0)]),
                    ],
                ),
                &[(
                    "Breakbeat jungle kit",
                    &[
                        ("hardness", 0.88),
                        ("damping", 0.65),
                        ("decay", 0.35),
                        ("cymbal_decay", 0.20),
                        ("cymbal_level", 1.0),
                        ("kick_tune", 7.5),
                        ("kick_decay", 0.48),
                        ("kick_click", 0.76),
                        ("snare_tune", 9.8),
                        ("snare_wires", 1.65),
                        ("room", 0.08),
                        ("drive", 0.45),
                        ("level", -3.69),
                    ],
                    vec![
                        insert_effect(
                            TransientShaper::new(),
                            &[("attack_db", 4.5), ("sustain_db", -5.0), ("output_db", 0.0)],
                        ),
                        insert_effect(
                            TubeStage::new(),
                            &[
                                ("valve", 2.0),
                                ("drive_db", 9.0),
                                ("bias", 0.08),
                                ("iron", 0.35),
                                ("output_db", -1.2),
                            ],
                        ),
                    ],
                )],
            ),
            family(
                AuxPercussion::new(),
                &[
                    ("Acoustic percussion", &[]),
                    (
                        "Tight percussion",
                        &[
                            ("hardness", 0.72),
                            ("shaker_decay", 0.65),
                            ("drum_decay", 0.72),
                            ("room", 0.08),
                            ("level", -3.8),
                        ],
                    ),
                    (
                        "Live room percussion",
                        &[
                            ("hardness", 0.45),
                            ("shaker_decay", 1.3),
                            ("drum_decay", 1.35),
                            ("room", 0.48),
                            ("level", -7.3),
                        ],
                    ),
                ],
            ),
            family(
                BotanicalKit::new(),
                &[
                    ("Botanical foley kit", &[]),
                    (
                        "Water & glass kit",
                        &[
                            ("water_chirp", 0.85),
                            ("glass_tone", 0.88),
                            ("foliage_decay", 0.72),
                            ("intimate_air", 0.32),
                            ("level", -4.99),
                        ],
                    ),
                    (
                        "Micro-glitch foley kit",
                        &[
                            ("hardness", 0.82),
                            ("foliage_decay", 0.38),
                            ("decay", 0.42),
                            ("tune", 2.5),
                            ("intimate_air", 0.05),
                            ("level", -3.77),
                        ],
                    ),
                    (
                        "Forest floor kit",
                        &[
                            ("hardness", 0.38),
                            ("foliage_decay", 1.45),
                            ("decay", 1.30),
                            ("tune", -2.0),
                            ("intimate_air", 0.45),
                            ("level", -5.26),
                        ],
                    ),
                ],
            ),
            prism_family(),
        ]
    })
}

fn prism_preset(
    defaults: &PluginState,
    name: &str,
    overrides: &[(&str, f32)],
    patch: Option<PrismPatch>,
) -> SoundPreset {
    let mut state = defaults.clone();
    for &(key, value) in overrides {
        state.params.insert(key.into(), value);
    }
    if let Some(prism_patch) = patch {
        state.extra = prism_patch.to_extra();
    }
    SoundPreset {
        name: name.into(),
        instrument_id: Prism::ID.into(),
        state,
        file: None,
        soundfont: None,
        effects: Vec::new(),
    }
}

fn prism_family() -> SoundFamily {
    let instrument = Prism::new();
    let mut defaults = PluginState::empty();
    for param in instrument.parameters() {
        defaults.params.insert(param.key.to_string(), param.default);
    }

    let wobble_patch = PrismPatch {
        lfo_shapes: [
            MsegShape::preset(MsegPreset::Wobble),
            MsegShape::preset(MsegPreset::Sine),
            MsegShape::preset(MsegPreset::Pluck),
            MsegShape::preset(MsegPreset::RampDown),
        ],
        modulations: vec![
            ModRoute::new(ModSource::Lfo1, "filter1_cutoff", 0.55),
            ModRoute::new(ModSource::Lfo1, "osc1_position", 0.45),
            ModRoute::new(ModSource::Macro1, "lfo1_rate", 0.4),
        ],
        fx_order: [
            FxKind::Distortion,
            FxKind::Multiband,
            FxKind::Dimension,
            FxKind::Chorus,
            FxKind::Phaser,
            FxKind::Flanger,
            FxKind::Delay,
            FxKind::Reverb,
        ],
        custom_tables: Default::default(),
    };

    let future_patch = PrismPatch {
        lfo_shapes: [
            MsegShape::preset(MsegPreset::Pump),
            MsegShape::preset(MsegPreset::Sine),
            MsegShape::preset(MsegPreset::Pluck),
            MsegShape::preset(MsegPreset::RampDown),
        ],
        modulations: vec![
            ModRoute::new(ModSource::Env2, "filter1_cutoff", 0.48),
            ModRoute::new(ModSource::Velocity, "filter1_cutoff", 0.2),
            ModRoute::new(ModSource::Lfo1, "filter1_cutoff", 0.15),
        ],
        fx_order: default_fx_order(),
        custom_tables: Default::default(),
    };

    let pluck_patch = PrismPatch {
        lfo_shapes: default_lfo_shapes(),
        modulations: vec![
            ModRoute::new(ModSource::Env2, "filter1_cutoff", 0.62),
            ModRoute::new(ModSource::Env2, "osc1_warp", 0.35),
            ModRoute::new(ModSource::Velocity, "filter1_cutoff", 0.25),
        ],
        fx_order: default_fx_order(),
        custom_tables: Default::default(),
    };

    let acid_patch = PrismPatch {
        lfo_shapes: default_lfo_shapes(),
        modulations: vec![
            ModRoute::new(ModSource::Env2, "filter1_cutoff", 0.58),
            ModRoute::new(ModSource::Velocity, "filter1_cutoff", 0.22),
            ModRoute::new(ModSource::Velocity, "filter1_drive", 0.25),
        ],
        fx_order: default_fx_order(),
        custom_tables: Default::default(),
    };

    let growl_patch = PrismPatch {
        lfo_shapes: [
            MsegShape::preset(MsegPreset::Wobble),
            MsegShape::preset(MsegPreset::Pluck),
            MsegShape::preset(MsegPreset::Sine),
            MsegShape::preset(MsegPreset::RampDown),
        ],
        modulations: vec![
            ModRoute::new(ModSource::Lfo1, "osc1_position", 0.65),
            ModRoute::new(ModSource::Lfo1, "osc1_spec_warp", 0.55),
            ModRoute::new(ModSource::Lfo1, "filter1_morph", 0.7),
            ModRoute::new(ModSource::Env2, "filter1_cutoff", 0.35),
        ],
        fx_order: [
            FxKind::Distortion,
            FxKind::Phaser,
            FxKind::Multiband,
            FxKind::Dimension,
            FxKind::Chorus,
            FxKind::Flanger,
            FxKind::Delay,
            FxKind::Reverb,
        ],
        custom_tables: Default::default(),
    };

    let shimmer_patch = PrismPatch {
        lfo_shapes: default_lfo_shapes(),
        modulations: vec![
            ModRoute::new(ModSource::Random1, "osc2_position", 0.35),
            ModRoute::new(ModSource::Lfo2, "osc2_spec_warp", 0.4),
            ModRoute::new(ModSource::Env2, "filter2_cutoff", 0.3),
        ],
        fx_order: default_fx_order(),
        custom_tables: Default::default(),
    };

    let sub808_patch = PrismPatch {
        lfo_shapes: default_lfo_shapes(),
        modulations: vec![
            ModRoute::new(ModSource::Env3, "osc1_semitone", 0.45),
            ModRoute::new(ModSource::Env2, "filter1_cutoff", 0.35),
        ],
        fx_order: default_fx_order(),
        custom_tables: Default::default(),
    };

    let pad_patch = PrismPatch {
        lfo_shapes: default_lfo_shapes(),
        modulations: vec![
            ModRoute::new(ModSource::Random1, "osc1_position", 0.4),
            ModRoute::new(ModSource::Random2, "osc2_position", 0.4),
            ModRoute::new(ModSource::Lfo2, "filter1_cutoff", 0.25),
        ],
        fx_order: default_fx_order(),
        custom_tables: Default::default(),
    };

    SoundFamily {
        instrument_id: Prism::ID.into(),
        presets: vec![
            prism_preset(&defaults, "Prism Init", &[], None),
            prism_preset(
                &defaults,
                "Prism Hyper Supersaw",
                &[
                    ("osc1_table", 1.0),
                    ("osc1_position", 0.25),
                    ("osc1_unison", 7.0),
                    ("osc1_detune", 0.32),
                    ("osc1_width", 0.9),
                    ("osc2_enable", 1.0),
                    ("osc2_table", 1.0),
                    ("osc2_octave", 1.0),
                    ("osc2_unison", 5.0),
                    ("osc2_detune", 0.22),
                    ("osc2_level", 0.55),
                    ("sub_enable", 1.0),
                    ("sub_octave", -1.0),
                    ("sub_level", 0.45),
                    ("filter1_cutoff", 8_500.0),
                    ("fx_dim_enable", 1.0),
                    ("fx_dim_hyper_mix", 0.35),
                    ("fx_dim_mix", 0.3),
                    ("fx_reverb_enable", 1.0),
                    ("fx_reverb_mix", 0.24),
                    ("level", -10.35),
                ],
                None,
            ),
            prism_preset(
                &defaults,
                "Prism Wobble Reese",
                &[
                    ("osc1_table", 5.0),
                    ("osc1_position", 0.3),
                    ("osc1_unison", 5.0),
                    ("osc1_detune", 0.38),
                    ("osc1_warp_mode", 12.0),
                    ("osc1_warp", 0.35),
                    ("osc2_enable", 1.0),
                    ("osc2_table", 4.0),
                    ("osc2_octave", -1.0),
                    ("osc2_level", 0.55),
                    ("sub_enable", 1.0),
                    ("sub_octave", -1.0),
                    ("sub_direct", 1.0),
                    ("sub_level", 0.55),
                    ("filter1_model", 2.0),
                    ("filter1_cutoff", 520.0),
                    ("filter1_resonance", 0.42),
                    ("filter1_drive", 0.45),
                    ("lfo1_sync", 5.0),
                    ("fx_dist_enable", 1.0),
                    ("fx_dist_drive", 10.0),
                    ("fx_dist_mix", 0.45),
                    ("fx_ott_enable", 1.0),
                    ("fx_ott_depth", 0.65),
                    ("level", -20.5),
                ],
                Some(wobble_patch),
            ),
            prism_preset(
                &defaults,
                "Prism Future Chord",
                &[
                    ("osc1_table", 0.0),
                    ("osc1_position", 0.42),
                    ("osc1_unison", 6.0),
                    ("osc1_detune", 0.26),
                    ("osc1_stack", 5.0),
                    ("osc2_enable", 1.0),
                    ("osc2_table", 12.0),
                    ("osc2_unison", 4.0),
                    ("osc2_detune", 0.18),
                    ("osc2_level", 0.6),
                    ("env1_attack", 0.015),
                    ("env1_release", 0.45),
                    ("env2_decay", 0.35),
                    ("env2_sustain", 0.25),
                    ("filter1_cutoff", 1_400.0),
                    ("filter1_resonance", 0.18),
                    ("fx_dim_enable", 1.0),
                    ("fx_dim_mix", 0.35),
                    ("fx_reverb_enable", 1.0),
                    ("fx_reverb_size", 0.65),
                    ("fx_reverb_mix", 0.28),
                    ("level", -8.94),
                ],
                Some(future_patch),
            ),
            prism_preset(
                &defaults,
                "Prism Cyber Pluck",
                &[
                    ("osc1_table", 13.0),
                    ("osc1_position", 0.35),
                    ("osc1_unison", 3.0),
                    ("osc1_detune", 0.14),
                    ("osc1_warp_mode", 1.0),
                    ("osc1_warp", 0.25),
                    ("env1_attack", 0.002),
                    ("env1_decay", 0.26),
                    ("env1_sustain", 0.05),
                    ("env1_release", 0.18),
                    ("env2_attack", 0.001),
                    ("env2_decay", 0.18),
                    ("env2_sustain", 0.0),
                    ("filter1_cutoff", 650.0),
                    ("filter1_resonance", 0.32),
                    ("filter2_enable", 1.0),
                    ("filter2_model", 6.0),
                    ("filter2_cutoff", 950.0),
                    ("filter2_resonance", 0.45),
                    ("filter2_mix", 0.25),
                    ("fx_delay_enable", 1.0),
                    ("fx_delay_time", 280.0),
                    ("fx_delay_feedback", 0.32),
                    ("fx_delay_mix", 0.22),
                    ("fx_reverb_enable", 1.0),
                    ("fx_reverb_mix", 0.2),
                    ("level", -1.08),
                ],
                Some(pluck_patch),
            ),
            prism_preset(
                &defaults,
                "Prism Liquid Acid",
                &[
                    ("osc1_table", 6.0),
                    ("osc1_position", 0.45),
                    ("osc1_unison", 1.0),
                    ("voice_mode", 2.0),
                    ("glide", 0.06),
                    ("env1_decay", 0.28),
                    ("env1_sustain", 0.3),
                    ("env2_attack", 0.002),
                    ("env2_decay", 0.22),
                    ("env2_sustain", 0.05),
                    ("filter1_model", 3.0),
                    ("filter1_cutoff", 360.0),
                    ("filter1_resonance", 0.72),
                    ("filter1_drive", 0.5),
                    ("fx_dist_enable", 1.0),
                    ("fx_dist_drive", 11.0),
                    ("fx_dist_mix", 0.45),
                    ("fx_delay_enable", 1.0),
                    ("fx_delay_mix", 0.2),
                    ("level", -7.62),
                ],
                Some(acid_patch),
            ),
            prism_preset(
                &defaults,
                "Prism Formant Growl",
                &[
                    ("osc1_table", 4.0),
                    ("osc1_position", 0.2),
                    ("osc1_unison", 3.0),
                    ("osc1_detune", 0.16),
                    ("osc1_spec_mode", 2.0),
                    ("osc1_spec_warp", 0.35),
                    ("sub_enable", 1.0),
                    ("sub_octave", -1.0),
                    ("sub_direct", 1.0),
                    ("sub_level", 0.55),
                    ("filter1_model", 5.0),
                    ("filter1_cutoff", 1_100.0),
                    ("filter1_resonance", 0.55),
                    ("filter1_morph", 0.15),
                    ("filter1_drive", 0.4),
                    ("lfo1_sync", 4.0),
                    ("fx_dist_enable", 1.0),
                    ("fx_dist_drive", 12.0),
                    ("fx_dist_mix", 0.5),
                    ("fx_ott_enable", 1.0),
                    ("fx_ott_depth", 0.7),
                    ("level", -24.6),
                ],
                Some(growl_patch),
            ),
            prism_preset(
                &defaults,
                "Prism Glass Shimmer",
                &[
                    ("osc1_table", 7.0),
                    ("osc1_position", 0.4),
                    ("osc1_unison", 4.0),
                    ("osc1_detune", 0.12),
                    ("osc2_enable", 1.0),
                    ("osc2_table", 15.0),
                    ("osc2_octave", 1.0),
                    ("osc2_spec_mode", 7.0),
                    ("osc2_spec_warp", 0.45),
                    ("osc2_level", 0.55),
                    ("env1_attack", 0.03),
                    ("env1_decay", 0.9),
                    ("env1_sustain", 0.45),
                    ("env1_release", 0.85),
                    ("filter1_cutoff", 6_500.0),
                    ("filter2_enable", 1.0),
                    ("filter2_model", 0.0),
                    ("filter2_morph", 0.55),
                    ("filter2_cutoff", 3_200.0),
                    ("filter_routing", 1.0),
                    ("fx_chorus_enable", 1.0),
                    ("fx_chorus_mix", 0.35),
                    ("fx_reverb_enable", 1.0),
                    ("fx_reverb_size", 0.78),
                    ("fx_reverb_mix", 0.36),
                    ("level", -1.67),
                ],
                Some(shimmer_patch),
            ),
            prism_preset(
                &defaults,
                "Prism Deep Sub 808",
                &[
                    ("osc1_table", 11.0),
                    ("osc1_position", 0.12),
                    ("osc1_unison", 1.0),
                    ("sub_enable", 1.0),
                    ("sub_shape", 0.0),
                    ("sub_octave", 0.0),
                    ("sub_direct", 1.0),
                    ("sub_level", 0.7),
                    ("voice_mode", 1.0),
                    ("glide", 0.05),
                    ("env1_attack", 0.002),
                    ("env1_decay", 0.65),
                    ("env1_sustain", 0.45),
                    ("env1_release", 0.25),
                    ("env3_attack", 0.001),
                    ("env3_decay", 0.045),
                    ("env3_sustain", 0.0),
                    ("filter1_cutoff", 420.0),
                    ("filter1_drive", 0.3),
                    ("fx_dist_enable", 1.0),
                    ("fx_dist_drive", 6.0),
                    ("fx_dist_mix", 0.3),
                    ("level", -22.38),
                ],
                Some(sub808_patch),
            ),
            prism_preset(
                &defaults,
                "Prism Dreamscape Pad",
                &[
                    ("osc1_table", 12.0),
                    ("osc1_position", 0.35),
                    ("osc1_unison", 5.0),
                    ("osc1_detune", 0.24),
                    ("osc1_stack", 2.0),
                    ("osc2_enable", 1.0),
                    ("osc2_table", 3.0),
                    ("osc2_unison", 4.0),
                    ("osc2_detune", 0.2),
                    ("osc2_level", 0.55),
                    ("env1_attack", 0.38),
                    ("env1_release", 0.9),
                    ("filter1_cutoff", 2_200.0),
                    ("filter1_resonance", 0.2),
                    ("fx_phaser_enable", 1.0),
                    ("fx_phaser_rate", 0.28),
                    ("fx_phaser_mix", 0.32),
                    ("fx_reverb_enable", 1.0),
                    ("fx_reverb_size", 0.82),
                    ("fx_reverb_mix", 0.38),
                    ("level", -13.23),
                ],
                Some(pad_patch),
            ),
        ],
    }
}

/// Every physical factory patch, flattened in family order for search and other frontends.
pub fn factory_sounds() -> Vec<SoundPreset> {
    factory_sound_families()
        .iter()
        .flat_map(|family| family.presets.iter().cloned())
        .collect()
}

/// Extra discovery keywords attached to factory patches in the sound search catalog.
pub(crate) fn factory_sound_tags(name: &str) -> &'static str {
    match name {
        "Natural drum kit" => "drum drums acoustic jazz studio overhead organic",
        "Rock drum kit" => "drum drums rock band punchy tight acoustic kit",
        "Rock rhythm DI" => "electric guitar dry bridge humbucker rock metal power chords",
        "Palm muted DI" => "electric guitar dry bridge humbucker rock metal chug rhythm",
        "Rock lead DI" => "electric guitar dry neck humbucker rock solo sustain",
        "Tight pop kit" => "drum drums pop jpop anime fast tight modern punchy kit",
        "Dry drum kit" => "drum drums dry funk indie tight studio",
        "Resonant drum kit" => "drum drums ballad ambient arena live resonant big",
        "Acoustic percussion" => {
            "percussion cajon shaker tambourine conga claves triangle unplugged latin"
        }
        "Tight percussion" => "percussion cajon shaker tambourine tight dry pop acoustic",
        "Live room percussion" => "percussion cajon shaker tambourine conga orchestral room live",
        "Artcore drum kit" => "drum drums artcore dnb drum and bass fast symphonic tight punchy",
        "Breakbeat jungle kit" => "drum drums breakbeat amen jungle dnb piccolo chop breakcore",
        "Botanical foley kit" => "botanica petalcore foley water drop twig leaves glass organic",
        "Water & glass kit" => {
            "botanica petalcore water droplet bubble glass chime crystal ambient"
        }
        "Micro-glitch foley kit" => "botanica glitch idm foley click clockwork shutter micro",
        "Forest floor kit" => "botanica organic forest leaves twigs wood bamboo ambient foley",
        "Botanica petal piano" => "botanica petalcore felt piano granular shimmer cloud ambient",
        "Botanica crystal guitar" => "botanica petalcore guitar granular crystal shimmer acoustic",
        "Cathedral grand tutti" => {
            "organ pipe cathedral tutti bombarde trumpet baroque gothic artcore full"
        }
        "Cathedral reed trumpet" => {
            "organ pipe cathedral reed trumpet chamade bombarde baroque brassy"
        }
        "60s combo organ" => "organ combo transistor vox continental farfisa 60s garage surf retro",
        "Psychedelic combo organ" => {
            "organ combo transistor farfisa vox psychedelic 60s spring garage rock"
        }
        "90s house organ" => {
            "organ house m1 organ 2 uk garage deep house chord bass fifth percussive 90s"
        }
        "Jazz brush kit" => "drum drums brush brushes wire jazz swing ballad swish sweep acoustic",
        "Orchestral percussion kit" => {
            "drum drums orchestra orchestral gran cassa concert bass snare piatti castanets timpani"
        }
        "Ocarina" => "ocarina vessel flute clay terracotta folk game melody",
        "Blown bottle" => "bottle blown glass hollow breath whistle folk",
        "Clay xun" => "xun chinese clay vessel flute ancient breath folk",
        "Concert sitar" => "sitar indian jawari taraf sympathetic buzz plucked world",
        "5-string banjo" => "banjo american bluegrass country folk membrane drum plucked",
        "Fretless oud" => "oud arabic middle eastern lute fretless risha gut plucked world",
        "Highland bagpipe" => "bagpipe scottish highland celtic chanter drones double reed folk",
        "Shanai" => "shanai shehnai indian brass bell double reed world",
        "Apricot duduk" => "duduk armenian apricot wood double reed warm mournful world",
        "Nagado taiko" => "taiko japanese festival drum wadaiko nagado bachi percussion",
        "Melodic tom" => "melodic tom concert pitched drum percussion",
        "80s synth drum" => "synth drum simmons hexagonal 80s electronic tom retro",
        "Agogo bells" => "agogo bell brazilian samba latin metal percussion",
        "Woodblock" => "woodblock temple block wood percussion rhythmic",
        "Prism Init" => "prism wavetable synth serum vital init saw lead pad bass modern",
        "Prism Hyper Supersaw" => {
            "prism supersaw edm trance future bass hyper dimension wide synth lead chord"
        }
        "Prism Wobble Reese" => {
            "prism reese wobble bass dubstep dnb ott multiband distortion wavetable"
        }
        "Prism Future Chord" => "prism future bass chord supersaw fifths lush synth electronic",
        "Prism Cyber Pluck" => "prism pluck fm cyber comb synth arpeggio electro pop",
        "Prism Liquid Acid" => "prism acid 303 ladder squelch resonant techno bassline synth",
        "Prism Formant Growl" => "prism growl formant dubstep riddim spectral bass ott wavetable",
        "Prism Glass Shimmer" => {
            "prism glass shimmer bell spectral shepard ambient crystalline synth"
        }
        "Prism Deep Sub 808" => "prism sub 808 trap hiphop bass punch glide low end",
        "Prism Dreamscape Pad" => "prism pad ambient choir lush phaser reverb atmospheric synth",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_physical_instrument_has_unique_valid_derivatives_and_unchanged_default_parameters() {
        let registry = crate::plugin_catalogue();
        let expected: HashSet<_> = registry
            .instruments()
            .filter(|descriptor| {
                descriptor.id.starts_with("auris.physical.")
                    || descriptor.id == DrumKit::ID
                    || descriptor.id == AuxPercussion::ID
                    || descriptor.id == BotanicalKit::ID
                    || descriptor.id == Prism::ID
            })
            .map(|descriptor| descriptor.id.to_string())
            .collect();
        let actual: HashSet<_> = factory_sound_families()
            .iter()
            .map(|family| family.instrument_id.clone())
            .collect();
        assert_eq!(actual, expected);
        let mut names = HashSet::new();
        for family in factory_sound_families() {
            let instrument = registry.create_instrument(&family.instrument_id).unwrap();
            assert!(family.presets.len() >= 3, "{}", family.instrument_id);
            for (index, sound) in family.presets.iter().enumerate() {
                assert!(names.insert(&sound.name), "duplicate name {}", sound.name);
                assert_eq!(sound.instrument_id, family.instrument_id);
                assert_eq!(sound.state.params.len(), instrument.parameters().len());
                for param in instrument.parameters() {
                    let value = sound.state.params[param.key.as_ref()];
                    assert!(
                        value.is_finite() && (param.min..=param.max).contains(&value),
                        "{} / {} = {value}",
                        sound.name,
                        param.key
                    );
                    if index == 0 {
                        assert_eq!(value, param.default, "{} / {}", sound.name, param.key);
                    }
                }
                if index > 0 {
                    assert!(
                        sound.state != family.presets[0].state || !sound.effects.is_empty(),
                        "{}",
                        sound.name
                    );
                }
                for insert in &sound.effects {
                    let effect = registry.create_effect(&insert.effect_id).unwrap();
                    assert_eq!(insert.state.params.len(), effect.parameters().len());
                    for param in effect.parameters() {
                        let value = insert.state.params[param.key.as_ref()];
                        assert!(
                            value.is_finite() && (param.min..=param.max).contains(&value),
                            "{} / {} / {} = {value}",
                            sound.name,
                            insert.effect_id,
                            param.key
                        );
                    }
                }
                assert_ne!(
                    auris_i18n::audio::plugin_name(&sound.name, auris_i18n::Language::Japanese),
                    sound.name
                );
            }
        }
        assert_eq!(names.len(), factory_sounds().len());
    }

    /// Where a patch's melody sits when its family's register would put it out of its own:
    /// the low strings and the bass choir lower, the small steel bars higher.
    fn patch_register(name: &str, id: &str) -> u8 {
        match name {
            "Contrabass" => 36,
            "Cello" | "Bass choir" | "Trombone" | "Bassoon" | "Morin khuur" => 48,
            "Tenor saxophone" | "Growl tenor sax" => 53,
            "Soprano saxophone" => 67,
            "Baritone saxophone" => 41,
            "Piccolo" => 86,
            "Tuba" => 36,
            "Glockenspiel" | "Celesta" | "Music box" | "Toy piano" => 72,
            _ => auris_synth::level_reference::register(id),
        }
    }

    #[test]
    fn a_driven_amp_keeps_the_muted_power_chord_shorter() {
        use auris_core::{NoteEvent, PrepareContext};
        let registry = crate::plugin_catalogue();
        let patches = factory_sounds();
        let decay = |name: &str, root: u8, drive: bool| {
            let mut sound = patches.iter().find(|s| s.name == name).unwrap().clone();
            assert!(sound.effects.is_empty());
            if drive {
                sound.effects.push(insert_effect(
                    auris_dsp::GuitarAmp::new(),
                    &[("drive_db", 24.0)],
                ));
            }
            let mut chain = crate::session::sound_search::native::build_builtin_patch(
                &sound,
                &registry,
                &PrepareContext::new(48_000.0, 256, 2),
            )
            .unwrap();
            let chord = [root, root + 7, root + 12].map(|key| NoteEvent::note_on(0, key, 0.85));
            let audio = auris_synth::level_reference::render(&mut chain, &chord);
            let samples = audio.channel(0);
            assert!(samples.iter().all(|x| x.is_finite()));
            let energy = |start| {
                samples[start..start + 4800]
                    .iter()
                    .map(|x| x * x)
                    .sum::<f32>()
            };
            assert!(energy(0) > 1.0);
            (
                samples.iter().copied().map(f32::abs).fold(0.0, f32::max),
                energy(9600) / energy(0),
            )
        };
        for root in [40, 45] {
            let peak = |name| decay(name, root, false).0;
            let delta = 20.0 * (peak("Palm muted DI") / peak("Rock rhythm DI")).log10();
            let tail = decay("Palm muted DI", root, true).1;
            println!("root {root}: {delta} dB peak, {tail} tail");
            assert!(delta.abs() < 2.0 && tail < 0.1, "{delta}, {tail}");
        }
    }

    #[test]
    fn every_factory_patch_plays_at_the_built_in_reference_loudness() {
        use auris_synth::level_reference::{beat, melody, phrase_loudness, target, velocity};
        // The same band as the instruments' own: a patch that changes the sound sets its own
        // `level` to make up what the change costs or adds, so that picking one never needs the
        // fader. The soft clarinet is the one whose breath was raised instead, from just under
        // where the reed barely speaks to just over it.
        const TOLERANCE_DB: f32 = 1.0;
        let registry = crate::plugin_catalogue();
        let mut table = String::new();
        let mut outliers = Vec::new();
        for sound in factory_sounds() {
            // Match the muted attack to the open DI above. Matching integrated
            // loudness would overdrive the amp and undo the short decay.
            if sound.name == "Palm muted DI" {
                continue;
            }
            let mut chain = crate::session::sound_search::native::build_builtin_patch(
                &sound,
                &registry,
                &auris_core::PrepareContext::new(48_000.0, 256, 2),
            )
            .unwrap();
            let events = if auris_synth::is_drum_kit(&sound.instrument_id) {
                beat(&sound.instrument_id)
            } else {
                melody(
                    patch_register(&sound.name, &sound.instrument_id),
                    velocity(&sound.instrument_id),
                )
            };
            let target = target(&sound.instrument_id);
            let lufs = phrase_loudness(&mut chain, &events).unwrap_or(f32::NEG_INFINITY);
            table.push_str(&format!(
                "{:24} {lufs:7.2} LUFS ({:+.2})\n",
                sound.name,
                lufs - target
            ));
            if (lufs - target).abs() > TOLERANCE_DB {
                outliers.push(sound.name);
            }
        }
        println!("{table}");
        assert!(outliers.is_empty(), "{outliers:?}\n{table}");
    }
}
