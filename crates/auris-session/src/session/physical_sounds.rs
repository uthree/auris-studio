//! General MIDI programs as the built-in instruments that are models of them.

use auris_core::{PluginState, TrackId};
use auris_synth::{AnalogPatch, GuitarCabinet, Model, TubeStage, WavetablePatch};

use super::Session;
use crate::SessionError;

/// A built-in instrument, its parameter overrides and any insert effects that realize a General
/// MIDI program without external sample files.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct NativeSound {
    pub id: &'static str,
    pub state: PluginState,
    pub effects: Vec<(&'static str, PluginState)>,
}

fn build_state(params: &[(&str, f32)]) -> PluginState {
    let mut state = PluginState::empty();
    for (key, value) in params {
        state.params.insert((*key).into(), *value);
    }
    state
}

fn plain_sound(id: &'static str, params: &[(&str, f32)]) -> NativeSound {
    NativeSound {
        id,
        state: build_state(params),
        effects: Vec::new(),
    }
}

fn chained_sound(
    id: &'static str,
    params: &[(&str, f32)],
    effects: &[(&'static str, &[(&str, f32)])],
) -> NativeSound {
    NativeSound {
        id,
        state: build_state(params),
        effects: effects
            .iter()
            .map(|(effect_id, fx_params)| (*effect_id, build_state(fx_params)))
            .collect(),
    }
}

/// The built-in instrument a General MIDI program names, and the patch (plus optional insert
/// effects) that makes it that instrument; `None` for unsupported banks, kits or invalid program numbers.
///
/// A physical model or synthesiser engine is an instrument family, and several programs are one
/// family played or built differently: a vibraphone and a glockenspiel are both bars, a cello and
/// a violin are both a bowed string on a body, an overdriven guitar is an electric guitar through
/// a valve stage and speaker cabinet. The patch is where that difference goes. It is a starting
/// point in ordinary parameters, not a claim to reproduce anybody's sample.
pub(super) fn native_sound(bank: i32, patch: i32) -> Option<NativeSound> {
    if !(0..=127).contains(&patch) {
        return None;
    }
    if bank == 128 {
        // GM/GS drum kits: standard, room, power, jazz, wire-brush and orchestral percussion
        // variations on Physical Drums, and the electronic / TR-808 kits on the drum synthesisers.
        let sound = match patch {
            0 => plain_sound(auris_synth::DrumKit::ID, &[]),
            8 => plain_sound(
                auris_synth::DrumKit::ID,
                &[
                    ("hardness", 0.5),
                    ("damping", 0.12),
                    ("decay", 1.8),
                    ("room", 0.65),
                    ("level", -6.3),
                ],
            ),
            16 => plain_sound(
                auris_synth::DrumKit::ID,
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
            24 => plain_sound(auris_synth::ElectroStyle::Edm.id(), &[]),
            25 => plain_sound(auris_synth::ElectroStyle::Electro.id(), &[]),
            32 => plain_sound(
                auris_synth::DrumKit::ID,
                &[
                    ("hardness", 0.38),
                    ("damping", 0.22),
                    ("decay", 1.25),
                    ("kick_tune", 4.5),
                    ("snare_tune", 3.0),
                    ("tom_tune", 3.5),
                    ("room", 0.28),
                ],
            ),
            40 => plain_sound(auris_synth::DrumKit::ID, &[("kit_mode", 1.0)]),
            48 => plain_sound(auris_synth::DrumKit::ID, &[("kit_mode", 2.0)]),
            _ => return None,
        };
        return Some(sound);
    }
    if bank != 0 {
        return None;
    }
    if let Some(&(id, _)) = auris_synth::gm_effect::PROGRAMS
        .iter()
        .find(|&&(_, program)| i32::from(program) == patch)
    {
        return Some(plain_sound(id, &[]));
    }
    // Effect-chained programs: overdriven and distorted electric guitars through modelled tube
    // stages and speaker cabinets, plus shimmering/echoing synth textures.
    match patch {
        29 => {
            return Some(chained_sound(
                Model::ElectricGuitar.id(),
                &[
                    ("tone", 5800.0),
                    ("pickup_position", 0.10),
                    ("hardness", 0.62),
                    ("level", -9.5),
                ],
                &[
                    (
                        TubeStage::ID,
                        &[
                            ("valve", 0.0),
                            ("drive_db", 24.0),
                            ("bias", 0.18),
                            ("iron", 0.45),
                            ("output_db", -7.4),
                        ],
                    ),
                    (
                        GuitarCabinet::ID,
                        &[
                            ("cabinet", 2.0),
                            ("mic_position", 0.28),
                            ("speaker_drive", 0.38),
                            ("air", 0.16),
                            ("output_db", 5.9),
                        ],
                    ),
                ],
            ));
        }
        30 => {
            return Some(chained_sound(
                Model::ElectricGuitar.id(),
                &[
                    ("tone", 6400.0),
                    ("pickup_position", 0.08),
                    ("hardness", 0.78),
                    ("damping", 0.18),
                    ("level", -9.5),
                ],
                &[
                    (
                        TubeStage::ID,
                        &[
                            ("valve", 0.0),
                            ("drive_db", 24.0),
                            ("bias", 0.15),
                            ("iron", 0.30),
                            ("output_db", -3.0),
                        ],
                    ),
                    (
                        TubeStage::ID,
                        &[
                            ("valve", 0.0),
                            ("drive_db", 22.0),
                            ("bias", 0.22),
                            ("iron", 0.55),
                            ("output_db", -8.8),
                        ],
                    ),
                    (
                        GuitarCabinet::ID,
                        &[
                            ("cabinet", 2.0),
                            ("mic_position", 0.22),
                            ("speaker_drive", 0.52),
                            ("air", 0.14),
                            ("output_db", 10.45),
                        ],
                    ),
                ],
            ));
        }
        94 => {
            return Some(chained_sound(
                AnalogPatch::Pad.id(),
                &[("cutoff", 1_400.0), ("attack", 0.55)],
                &[(
                    "auris.fx.granular",
                    &[
                        ("mode", 1.0),
                        ("grain_ms", 110.0),
                        ("density", 24.0),
                        ("pitch", 12.0),
                        ("shimmer", 0.65),
                        ("spray", 180.0),
                        ("feedback", 0.32),
                        ("mix", 0.38),
                    ],
                )],
            ));
        }
        96 => {
            return Some(chained_sound(
                AnalogPatch::Pluck.id(),
                &[("cutoff", 950.0), ("release", 0.45)],
                &[(
                    "auris.fx.granular",
                    &[
                        ("mode", 0.0),
                        ("grain_ms", 55.0),
                        ("density", 26.0),
                        ("pitch", 12.0),
                        ("shimmer", 0.55),
                        ("mix", 0.35),
                    ],
                )],
            ));
        }
        99 => {
            return Some(chained_sound(
                WavetablePatch::Wavetable.id(),
                &[
                    ("table", 2.0),
                    ("position", 0.45),
                    ("unison", 5.0),
                    ("detune", 0.14),
                    ("width", 0.95),
                    ("cutoff", 1_800.0),
                    ("filter_env", 28.0),
                    ("attack", 0.08),
                    ("decay", 2.2),
                    ("sustain", 0.5),
                    ("release", 1.8),
                ],
                &[(
                    "auris.fx.granular",
                    &[
                        ("mode", 0.0),
                        ("grain_ms", 90.0),
                        ("density", 20.0),
                        ("pitch", 12.0),
                        ("shimmer", 0.45),
                        ("mix", 0.32),
                    ],
                )],
            ));
        }
        102 => {
            return Some(chained_sound(
                AnalogPatch::Pluck.id(),
                &[("cutoff", 1_100.0), ("sustain", 0.15), ("release", 0.35)],
                &[(
                    "auris.fx.delay",
                    &[
                        ("time_ms", 320.0),
                        ("feedback", 0.48),
                        ("damping_hz", 4_800.0),
                        ("mix", 0.38),
                        ("ping_pong", 1.0),
                    ],
                )],
            ));
        }
        _ => {}
    }
    // Organs, choir and synthesiser families (Synth Bass, Synth Strings, Synth Brass, Synth Lead,
    // Synth Pad and Synth Effects) answered by `Organ`, `Choir`, `Vocal`, `Chiptune`, `Analog`
    // and `Wavetable`.
    if let Some((id, params)) = match patch {
        16 => Some((auris_synth::Organ::ID, &[][..])),
        17 => Some((
            auris_synth::Organ::ID,
            &[
                ("percussion", 2.0),
                ("upper_drawbars", 0.25),
                ("mixture", 0.1),
            ][..],
        )),
        18 => Some((
            auris_synth::Organ::ID,
            &[("drive", 0.65), ("mixture", 0.55)][..],
        )),
        19 => Some((auris_synth::Organ::ID, &[("instrument", 1.0)][..])),
        20 => Some((
            auris_synth::Organ::ID,
            &[("instrument", 2.0), ("chorus", 0.08)][..],
        )),
        21 | 23 => Some((auris_synth::Organ::ID, &[("instrument", 2.0)][..])),
        22 => Some((auris_synth::Organ::ID, &[("instrument", 3.0)][..])),
        38 => Some((AnalogPatch::Bass.id(), &[][..])),
        39 => Some((WavetablePatch::ModernBass.id(), &[][..])),
        50 => Some((AnalogPatch::PwmStrings.id(), &[][..])),
        51 => Some((
            AnalogPatch::PwmStrings.id(),
            &[
                ("waveform", 0.0),
                ("unison", 5.0),
                ("detune", 0.16),
                ("cutoff", 4_800.0),
                ("attack", 0.22),
            ][..],
        )),
        52..=53 => Some((auris_synth::Choir::ID, &[][..])),
        54 => Some((auris_synth::Vocal::ID, &[][..])),
        62 => Some((AnalogPatch::Brass.id(), &[][..])),
        63 => Some((
            AnalogPatch::Brass.id(),
            &[
                ("unison", 5.0),
                ("detune", 0.14),
                ("cutoff", 650.0),
                ("resonance", 0.28),
                ("filter_attack", 0.03),
                ("attack", 0.015),
            ][..],
        )),
        80 => Some((auris_synth::Chiptune::ID, &[][..])),
        81 => Some((AnalogPatch::Lead.id(), &[][..])),
        82 => Some((
            AnalogPatch::Lead.id(),
            &[
                ("waveform", 2.0),
                ("noise", 0.14),
                ("cutoff", 3_600.0),
                ("resonance", 0.22),
                ("attack", 0.025),
                ("glide", 0.0),
            ][..],
        )),
        83 => Some((
            WavetablePatch::Wavetable.id(),
            &[
                ("table", 2.0),
                ("position", 0.35),
                ("wave_env", 0.65),
                ("fm_amount", 0.28),
                ("filter_attack", 0.002),
                ("filter_decay", 0.18),
                ("attack", 0.003),
            ][..],
        )),
        84 => Some((
            AnalogPatch::Lead.id(),
            &[
                ("drive", 0.78),
                ("fm", 0.24),
                ("fm_ratio", 2.0),
                ("cutoff", 2_600.0),
                ("resonance", 0.48),
            ][..],
        )),
        85 => Some((WavetablePatch::FormantLead.id(), &[][..])),
        86 => Some((
            WavetablePatch::Wavetable.id(),
            &[
                ("mode", 1.0),
                ("fm_amount", 0.34),
                ("fm_ratio", 1.5),
                ("cutoff", 4_200.0),
                ("glide", 0.04),
            ][..],
        )),
        87 => Some((
            AnalogPatch::SuperSaw.id(),
            &[
                ("unison", 3.0),
                ("detune", 0.12),
                ("sub", 0.65),
                ("sine_sub", 0.30),
                ("cutoff", 2_800.0),
                ("filter_env", 28.0),
                ("filter_decay", 0.35),
            ][..],
        )),
        88 => Some((
            WavetablePatch::GlassBell.id(),
            &[
                ("sustain", 0.55),
                ("filter_sustain", 0.45),
                ("cutoff", 6_500.0),
                ("unison", 5.0),
                ("detune", 0.12),
                ("release", 1.8),
            ][..],
        )),
        89 => Some((AnalogPatch::Pad.id(), &[][..])),
        90 => Some((WavetablePatch::FutureChord.id(), &[][..])),
        91 => Some((
            WavetablePatch::FormantLead.id(),
            &[
                ("unison", 5.0),
                ("detune", 0.16),
                ("width", 0.9),
                ("attack", 0.45),
                ("release", 1.2),
                ("glide", 0.0),
                ("cutoff", 3_800.0),
            ][..],
        )),
        93 => Some((
            WavetablePatch::Wavetable.id(),
            &[
                ("table", 3.0),
                ("mode", 3.0),
                ("fm_amount", 0.32),
                ("fm_ratio", 2.0),
                ("unison", 5.0),
                ("detune", 0.15),
                ("width", 0.9),
                ("attack", 0.5),
                ("release", 1.4),
                ("cutoff", 4_500.0),
            ][..],
        )),
        95 => Some((
            AnalogPatch::Pad.id(),
            &[
                ("cutoff", 320.0),
                ("resonance", 0.55),
                ("filter_env", 46.0),
                ("filter_attack", 1.8),
                ("filter_decay", 2.8),
                ("attack", 0.35),
            ][..],
        )),
        97 => Some((
            AnalogPatch::SuperSaw.id(),
            &[
                ("cutoff", 1_800.0),
                ("filter_env", 32.0),
                ("filter_attack", 0.9),
                ("attack", 0.65),
                ("release", 1.5),
            ][..],
        )),
        98 => Some((WavetablePatch::GlassBell.id(), &[][..])),
        100 => Some((
            AnalogPatch::Pluck.id(),
            &[
                ("cutoff", 2_400.0),
                ("filter_env", 42.0),
                ("sustain", 0.35),
                ("release", 0.45),
            ][..],
        )),
        101 => Some((
            WavetablePatch::Wavetable.id(),
            &[
                ("table", 1.0),
                ("wave_lfo", 0.65),
                ("filter_lfo", 28.0),
                ("lfo_rate", 4.0),
                ("cutoff", 950.0),
                ("resonance", 0.48),
                ("attack", 0.45),
                ("release", 1.2),
            ][..],
        )),
        103 => Some((
            WavetablePatch::Wavetable.id(),
            &[
                ("table", 3.0),
                ("mode", 2.0),
                ("fm_amount", 0.65),
                ("wave_lfo", 0.5),
                ("filter_lfo", 24.0),
                ("lfo_rate", 2.0),
                ("resonance", 0.4),
                ("attack", 0.35),
                ("release", 1.4),
                ("glide", 0.25),
            ][..],
        )),
        _ => None,
    } {
        return Some(plain_sound(id, params));
    }
    let (model, params): (Model, &[(&str, f32)]) = match patch {
        0 | 2 => (Model::Piano, &[]),
        1 => (Model::Piano, &[("hardness", 0.68)]),
        // A honky-tonk is a piano nobody has tuned: its unisons are cents apart.
        3 => (Model::Piano, &[("detune", 7.0), ("hardness", 0.6)]),
        // Tine and reed electric pianos, and the clavinet's tangent-pinned strings.
        4 => (Model::ElectricPiano, &[("instrument", 0.0)]),
        5 => (Model::ElectricPiano, &[("instrument", 1.0)]),
        6 => (Model::Harpsichord, &[]),
        7 => (Model::ElectricPiano, &[("instrument", 2.0)]),
        // Celesta and glockenspiel are steel bars; a music box and a kalimba are tongues of
        // metal held at one end, which is the tine.
        8 => (
            Model::Mallet,
            &[("bar", 3.0), ("hardness", 0.3), ("body", 0.9)],
        ),
        9 => (Model::Mallet, &[("bar", 3.0), ("hardness", 0.8)]),
        10 => (
            Model::Mallet,
            &[("bar", 4.0), ("hardness", 0.85), ("body", 0.2)],
        ),
        108 => (
            Model::Mallet,
            &[("bar", 4.0), ("hardness", 0.5), ("body", 0.6)],
        ),
        11 => (
            Model::Mallet,
            &[
                ("bar", 1.0),
                ("hardness", 0.4),
                ("tremolo", 0.3),
                ("release", 0.8),
            ],
        ),
        12 => (Model::Mallet, &[]),
        13 => (Model::Mallet, &[("bar", 2.0), ("hardness", 0.7)]),
        14 => (Model::Bell, &[("bell", 1.0)]),
        112 => (Model::Bell, &[("bell", 2.0), ("hardness", 0.7)]),
        15 => (Model::HammeredDulcimer, &[]),
        24 => (
            Model::Guitar,
            &[("hardness", 0.06), ("position", 0.28), ("damping", 0.5)],
        ),
        25 => (
            Model::Guitar,
            &[
                ("hardness", 0.45),
                ("position", 0.22),
                ("decay", 14.5),
                ("damping", 0.08),
            ],
        ),
        26..=27 => (Model::ElectricGuitar, &[]),
        // Harmonics: the same guitar with a finger laid on the middle of the string.
        31 => (Model::ElectricGuitar, &[("technique", 1.0)]),
        28 => (
            Model::ElectricGuitar,
            &[("damping", 0.8), ("decay", 0.55), ("release", 0.06)],
        ),
        // An upright is its body; the electric basses are a magnet under the strings.
        32 => (
            Model::Bass,
            &[
                ("body", 1.0),
                ("hardness", 0.3),
                ("position", 0.25),
                ("damping", 0.48),
            ],
        ),
        33 | 35 => (Model::Bass, &[("hardness", 0.35), ("position", 0.3)]),
        34 => (Model::Bass, &[("hardness", 0.85), ("position", 0.13)]),
        // Slapped: the hand over the last fret, low notes thumbed and the rest popped.
        36..=37 => (
            Model::Bass,
            &[
                ("technique", 1.0),
                ("position", 0.32),
                ("hardness", 0.7),
                ("damping", 0.05),
                ("tone", 4500.0),
            ],
        ),
        // One player on the instrument named, slurring one line, or the section that seats
        // itself by register and plays chords.
        40 => (
            Model::Violin,
            &[("instrument", 1.0), ("players", 1.0), ("legato", 1.0)],
        ),
        41 => (
            Model::Violin,
            &[("instrument", 2.0), ("players", 1.0), ("legato", 1.0)],
        ),
        42 => (
            Model::Violin,
            &[
                ("instrument", 3.0),
                ("players", 1.0),
                ("legato", 1.0),
                ("release", 0.3),
            ],
        ),
        43 => (
            Model::Violin,
            &[
                ("instrument", 4.0),
                ("players", 1.0),
                ("legato", 1.0),
                ("release", 0.3),
            ],
        ),
        // The section with its bows going back and forth, and the section plucked.
        44 => (Model::Violin, &[("players", 4.0), ("technique", 2.0)]),
        45 => (Model::Violin, &[("players", 4.0), ("technique", 1.0)]),
        48..=49 => (
            Model::Violin,
            &[("players", 4.0), ("bow_pressure", 0.4), ("release", 0.5)],
        ),
        71 => (Model::Clarinet, &[]),
        64 => (Model::Saxophone, &[("instrument", 2.0)]),
        65 => (Model::Saxophone, &[]),
        66 => (Model::Saxophone, &[("instrument", 1.0)]),
        67 => (Model::Saxophone, &[("instrument", 3.0)]),
        68 => (Model::Clarinet, &[("instrument", 1.0)]),
        69 => (Model::Clarinet, &[("instrument", 2.0)]),
        70 => (Model::Clarinet, &[("instrument", 3.0)]),
        72 => (Model::TinWhistle, &[("instrument", 2.0)]),
        73 => (Model::TinWhistle, &[("instrument", 1.0)]),
        46 => (Model::Harp, &[]),
        47 => (Model::Timpani, &[]),
        // A recorder is a whistle in wood, voiced rounder.
        74 => (
            Model::TinWhistle,
            &[("jet_shape", 0.12), ("breath_noise", 0.06)],
        ),
        75 => (Model::Shakuhachi, &[("instrument", 2.0)]),
        76 => (Model::Ocarina, &[("instrument", 1.0)]),
        77 => (Model::Shakuhachi, &[]),
        78 => (Model::TinWhistle, &[]),
        79 => (Model::Ocarina, &[]),
        // The brass: one model with the instrument named. A muted trumpet puts a straight mute
        // in the bell, and a section is its trumpets.
        56 | 61 => (Model::Brass, &[("instrument", 0.0)]),
        59 => (Model::Brass, &[("instrument", 0.0), ("mute", 1.0)]),
        57 => (Model::Brass, &[("instrument", 2.0)]),
        58 => (Model::Brass, &[("instrument", 3.0)]),
        60 => (Model::Brass, &[("instrument", 1.0)]),
        92 => (
            Model::Handpan,
            &[("instrument", 2.0), ("technique", 1.0), ("release", 1.2)],
        ),
        104 => (Model::Sitar, &[]),
        105 => (Model::Sitar, &[("instrument", 1.0)]),
        106 => (Model::Koto, &[("instrument", 1.0)]),
        107 => (Model::Koto, &[]),
        109 => (Model::Bagpipe, &[]),
        110 => (
            Model::Violin,
            &[
                ("instrument", 1.0),
                ("players", 1.0),
                ("legato", 1.0),
                ("bow_pressure", 0.58),
                ("position", 0.09),
                ("vibrato", 0.12),
            ],
        ),
        111 => (Model::Bagpipe, &[("instrument", 1.0)]),
        113 => (Model::Taiko, &[("instrument", 3.0)]),
        114 => (Model::Handpan, &[]),
        115 => (Model::Taiko, &[("instrument", 4.0)]),
        116 => (Model::Taiko, &[]),
        117 => (Model::Taiko, &[("instrument", 1.0)]),
        118 => (Model::Taiko, &[("instrument", 2.0)]),
        _ => return None,
    };
    Some(plain_sound(model.id(), params))
}

/// The General MIDI program each built-in instrument is exported as.
///
/// The inverse of [`native_sound`] for the voices that function names, and kept beside it so the
/// two directions are edited together; `every_exported_program_reads_back_as_the_same_instrument`
/// holds them to it. A percussion voice has no entry on purpose: General MIDI announces a kit by
/// putting the track on channel 10, where a program number would select a *kit* rather than a
/// timbre, and the exported track is already on that channel.
///
/// A sampler preset or a hosted plug-in has no entry either. Its instrument is not one of ours,
/// and inventing a program for it would tell the next reader something the document never said.
pub(super) fn gm_programs() -> &'static [(&'static str, u8)] {
    static PROGRAMS: std::sync::OnceLock<Vec<(&str, u8)>> = std::sync::OnceLock::new();
    PROGRAMS.get_or_init(|| {
        let mut programs = vec![
            (Model::Piano.id(), 0),
            (Model::ElectricPiano.id(), 4),
            (Model::Harpsichord.id(), 6),
            (Model::Mallet.id(), 12),
            (Model::Bell.id(), 14),
            (Model::HammeredDulcimer.id(), 15),
            (auris_synth::Organ::ID, 16),
            (Model::Guitar.id(), 25),
            (Model::ElectricGuitar.id(), 27),
            (Model::Bass.id(), 33),
            (AnalogPatch::Bass.id(), 38),
            (WavetablePatch::ModernBass.id(), 39),
            (Model::Harp.id(), 46),
            (Model::Timpani.id(), 47),
            (Model::Violin.id(), 48),
            (AnalogPatch::PwmStrings.id(), 50),
            (auris_synth::Choir::ID, 52),
            (auris_synth::Vocal::ID, 54),
            (Model::Brass.id(), 61),
            (AnalogPatch::Brass.id(), 62),
            (Model::Saxophone.id(), 65),
            (Model::Clarinet.id(), 71),
            (Model::Shakuhachi.id(), 77),
            (Model::TinWhistle.id(), 78),
            (Model::Ocarina.id(), 79),
            (auris_synth::Chiptune::ID, 80),
            (AnalogPatch::Lead.id(), 81),
            (WavetablePatch::Wavetable.id(), 83),
            (WavetablePatch::FormantLead.id(), 85),
            (AnalogPatch::SuperSaw.id(), 87),
            (AnalogPatch::Pad.id(), 89),
            (WavetablePatch::FutureChord.id(), 90),
            (WavetablePatch::GlassBell.id(), 98),
            (AnalogPatch::Pluck.id(), 100),
            (Model::Sitar.id(), 104),
            (Model::Koto.id(), 107),
            (Model::Bagpipe.id(), 109),
            (Model::Handpan.id(), 114),
            (Model::Taiko.id(), 116),
        ];
        programs.extend(auris_synth::gm_effect::PROGRAMS);
        programs
    })
}

impl Session {
    pub(super) fn use_backing_sound(
        &mut self,
        track: TrackId,
        bank: i32,
        patch: i32,
    ) -> Result<(), SessionError> {
        if self.use_native_sound(track, bank, patch)? {
            return Ok(());
        }
        let font = self
            .adopt_general_midi_here()
            .ok_or(SessionError::LibraryMissing)?;
        self.set_track_preset(track, auris_core::PresetRef { font, bank, patch })
    }

    pub(super) fn use_native_sound(
        &mut self,
        track: TrackId,
        bank: i32,
        patch: i32,
    ) -> Result<bool, SessionError> {
        let Some(sound) = native_sound(bank, patch) else {
            return Ok(false);
        };
        if !self.registry.has_instrument(sound.id)
            || !sound
                .effects
                .iter()
                .all(|(effect_id, _)| self.registry.has_effect(effect_id))
        {
            return Ok(false);
        }
        self.use_timbre_sound(
            track,
            &super::timbre::TimbreSound::builtin(sound.id, sound.id),
        )?;
        // Re-selecting a musical hint restores its starting patch, just as choosing a preset.
        for (key, value) in sound.state.params {
            if let Some(param) = self
                .param_descriptors(sound.id)
                .iter()
                .find(|p| p.key == key)
                .map(|p| p.id)
            {
                self.set_param(auris_core::ParamTarget::Instrument { track, param }, value);
            }
        }
        let old_effects: Vec<_> = self
            .project
            .track(track)
            .into_iter()
            .flat_map(|entry| &entry.mixer.effects)
            .map(|slot| slot.id)
            .collect();
        for slot in old_effects {
            self.remove_effect(slot);
        }
        for (effect_id, effect_state) in sound.effects {
            let slot = self.add_effect(Some(track), effect_id)?;
            for (key, value) in effect_state.params {
                if let Some(param) = self
                    .param_descriptors(effect_id)
                    .iter()
                    .find(|p| p.key == key)
                    .map(|p| p.id)
                {
                    self.set_param(
                        auris_core::ParamTarget::Effect {
                            track: Some(track),
                            slot,
                            param,
                        },
                        value,
                    );
                }
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SessionOptions;
    use auris_core::time::Ticks;

    #[test]
    fn every_melodic_program_has_a_native_voice() {
        for patch in 0..=127 {
            assert!(
                native_sound(0, patch).is_some(),
                "{}",
                auris_compose::gm::Program(patch as u8).name()
            );
        }
        for (bank, patch) in [(0, -1), (0, 128), (1, 122), (128, 122)] {
            assert!(native_sound(bank, patch).is_none());
        }
    }

    #[test]
    fn every_native_gm_mapping_names_registered_plugins_and_valid_parameters() {
        let registry = crate::plugin_catalogue();
        for bank in [0, 128] {
            for patch in 0..=127 {
                let Some(sound) = native_sound(bank, patch) else {
                    continue;
                };
                let instrument = registry
                    .create_instrument(sound.id)
                    .unwrap_or_else(|_| panic!("bank {bank} patch {patch}: unknown {}", sound.id));
                for (key, value) in &sound.state.params {
                    let descriptor = instrument
                        .parameters()
                        .iter()
                        .find(|param| param.key == *key)
                        .unwrap_or_else(|| {
                            panic!(
                                "bank {bank} patch {patch} ({}): unknown parameter `{key}`",
                                sound.id
                            )
                        });
                    assert!(
                        value.is_finite() && (descriptor.min..=descriptor.max).contains(value),
                        "bank {bank} patch {patch} ({}::{key} = {value}) out of {}..={}",
                        sound.id,
                        descriptor.min,
                        descriptor.max
                    );
                }
                for (effect_id, effect_state) in &sound.effects {
                    let effect = registry.create_effect(effect_id).unwrap_or_else(|_| {
                        panic!("bank {bank} patch {patch}: unknown effect {effect_id}")
                    });
                    for (key, value) in &effect_state.params {
                        let descriptor = effect
                            .parameters()
                            .iter()
                            .find(|param| param.key == *key)
                            .unwrap_or_else(|| {
                                panic!(
                                    "bank {bank} patch {patch} ({effect_id}): unknown parameter `{key}`"
                                )
                            });
                        assert!(
                            value.is_finite() && (descriptor.min..=descriptor.max).contains(value),
                            "bank {bank} patch {patch} ({effect_id}::{key} = {value}) out of {}..={}",
                            descriptor.min,
                            descriptor.max
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn overdriven_and_distortion_gm_guitars_attach_and_undo_their_amp_and_cabinet_chains() {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead Guitar").unwrap();
        session.forget_history();

        session.set_track_general_midi(track, 0, 29).unwrap();
        let entry = session.project().track(track).unwrap();
        assert_eq!(
            entry.kind.as_instrument().unwrap().instrument_id,
            Model::ElectricGuitar.id()
        );
        let fx: Vec<&str> = entry
            .mixer
            .effects
            .iter()
            .map(|s| s.effect_id.as_str())
            .collect();
        assert_eq!(fx, [TubeStage::ID, GuitarCabinet::ID]);

        // Switching to a clean GM voice removes the guitar amp stack in one undoable step.
        session.set_track_general_midi(track, 0, 41).unwrap();
        let entry = session.project().track(track).unwrap();
        assert_eq!(
            entry.kind.as_instrument().unwrap().instrument_id,
            Model::Violin.id()
        );
        assert!(entry.mixer.effects.is_empty());

        assert!(session.undo().is_some());
        assert_eq!(
            session.project().track(track).unwrap().mixer.effects.len(),
            2
        );
        assert!(session.undo().is_some());
        assert!(
            session
                .project()
                .track(track)
                .unwrap()
                .mixer
                .effects
                .is_empty()
        );
    }

    #[test]
    fn programs_named_for_a_technique_are_the_instrument_played_that_way() {
        for (patch, model, technique) in [
            (31, Model::ElectricGuitar, 1.0),
            (44, Model::Violin, 2.0),
            (45, Model::Violin, 1.0),
            (92, Model::Handpan, 1.0),
        ] {
            let sound = native_sound(0, patch).unwrap();
            assert_eq!(sound.id, model.id(), "program {patch}");
            assert_eq!(sound.state.params.get("technique"), Some(&technique));
        }
        // The plain programs beside them stay as they were played.
        for patch in [27, 40, 48] {
            let sound = native_sound(0, patch).unwrap();
            assert!(!sound.state.params.contains_key("technique"));
        }
        let muted = native_sound(0, 59).unwrap();
        assert_eq!(muted.id, Model::Brass.id());
        assert_eq!(muted.state.params.get("mute"), Some(&1.0));
        let open = native_sound(0, 56).unwrap();
        assert!(!open.state.params.contains_key("mute"));
    }

    #[test]
    fn string_soloists_slur_and_sections_play_chords() {
        for (patch, slurs) in [
            (40, true),
            (43, true),
            (44, false),
            (48, false),
            (49, false),
        ] {
            let mut session = Session::new(SessionOptions::headless()).unwrap();
            let track = session.add_default_instrument_track("Part").unwrap();
            // Over a soloist, so a section has that patch's control to put back.
            session.set_track_general_midi(track, 0, 41).unwrap();
            session.set_track_general_midi(track, 0, patch).unwrap();
            let descriptors = session.param_descriptors(Model::Violin.id());
            let legato = descriptors
                .iter()
                .find(|param| param.key == "legato")
                .unwrap();
            let target = auris_core::ParamTarget::Instrument {
                track,
                param: legato.id,
            };
            let value = session.param_value(target, legato);
            assert_eq!(value, f32::from(slurs), "program {patch}");
        }
    }

    #[test]
    fn the_slap_basses_are_the_bass_slapped() {
        for patch in [36, 37] {
            let sound = native_sound(0, patch).unwrap();
            assert_eq!(sound.id, Model::Bass.id());
            assert_eq!(sound.state.params.get("technique"), Some(&1.0));
        }
        // The fingered and picked basses stay plucked.
        for patch in 32..=35 {
            let sound = native_sound(0, patch).unwrap();
            assert!(!sound.state.params.contains_key("technique"));
        }
    }

    #[test]
    fn the_gs_drum_machines_and_acoustic_kit_variants_are_mapped() {
        let id = |patch| native_sound(128, patch).map(|sound| sound.id);
        assert_eq!(id(0), Some(auris_synth::DrumKit::ID));
        assert_eq!(id(8), Some(auris_synth::DrumKit::ID));
        assert_eq!(id(16), Some(auris_synth::DrumKit::ID));
        assert_eq!(id(24), Some("auris.synth.edm_kit"));
        assert_eq!(id(25), Some("auris.synth.electro_kit"));
        assert_eq!(id(32), Some(auris_synth::DrumKit::ID));
        assert_eq!(id(40), Some(auris_synth::DrumKit::ID));
        assert_eq!(id(48), Some(auris_synth::DrumKit::ID));
        assert_eq!(
            native_sound(128, 40).unwrap().state.params.get("kit_mode"),
            Some(&1.0)
        );
        assert_eq!(
            native_sound(128, 48).unwrap().state.params.get("kit_mode"),
            Some(&2.0)
        );
    }

    #[test]
    fn mapped_families_are_available_without_assets_and_selection_is_undoable() {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        for (patch, model) in [
            (0, Model::Piano),
            (25, Model::Guitar),
            (27, Model::ElectricGuitar),
            (33, Model::Bass),
            (14, Model::Bell),
            (12, Model::Mallet),
            (40, Model::Violin),
        ] {
            let track = session.add_default_instrument_track("Part").unwrap();
            session.forget_history();
            session.set_track_general_midi(track, 0, patch).unwrap();
            assert_eq!(
                session
                    .project()
                    .track(track)
                    .unwrap()
                    .kind
                    .as_instrument()
                    .unwrap()
                    .instrument_id,
                model.id()
            );
            assert!(session.project().soundfonts.is_empty());
            if model != Model::Piano {
                assert!(session.undo().is_some());
            }
        }
        for (patch, id) in [
            (71, Model::Clarinet.id()),
            (15, Model::HammeredDulcimer.id()),
            (16, auris_synth::Organ::ID),
            (19, auris_synth::Organ::ID),
            (21, auris_synth::Organ::ID),
            (22, auris_synth::Organ::ID),
            (78, Model::TinWhistle.id()),
            (56, Model::Brass.id()),
            (60, Model::Brass.id()),
            (46, Model::Harp.id()),
            (47, Model::Timpani.id()),
            (68, Model::Clarinet.id()),
            (70, Model::Clarinet.id()),
            (65, Model::Saxophone.id()),
            (66, Model::Saxophone.id()),
            (73, Model::TinWhistle.id()),
            (6, Model::Harpsichord.id()),
            (75, Model::Shakuhachi.id()),
            (76, Model::Ocarina.id()),
            (77, Model::Shakuhachi.id()),
            (79, Model::Ocarina.id()),
            (104, Model::Sitar.id()),
            (105, Model::Sitar.id()),
            (109, Model::Bagpipe.id()),
            (110, Model::Violin.id()),
            (111, Model::Bagpipe.id()),
            (113, Model::Taiko.id()),
            (114, Model::Handpan.id()),
            (115, Model::Taiko.id()),
            (116, Model::Taiko.id()),
            (117, Model::Taiko.id()),
            (118, Model::Taiko.id()),
            (38, AnalogPatch::Bass.id()),
            (39, WavetablePatch::ModernBass.id()),
            (50, AnalogPatch::PwmStrings.id()),
            (62, AnalogPatch::Brass.id()),
            (81, AnalogPatch::Lead.id()),
            (85, WavetablePatch::FormantLead.id()),
            (89, AnalogPatch::Pad.id()),
            (90, WavetablePatch::FutureChord.id()),
            (92, Model::Handpan.id()),
            (98, WavetablePatch::GlassBell.id()),
        ] {
            let track = session.add_default_instrument_track("Part").unwrap();
            session.forget_history();
            session.set_track_general_midi(track, 0, patch).unwrap();
            assert_eq!(
                session
                    .project()
                    .track(track)
                    .unwrap()
                    .kind
                    .as_instrument()
                    .unwrap()
                    .instrument_id,
                id
            );
            assert!(session.project().soundfonts.is_empty());
            assert!(session.undo().is_some());
        }
    }

    #[test]
    fn every_exported_program_reads_back_as_the_same_instrument() {
        for (id, program) in gm_programs() {
            let read = native_sound(0, i32::from(*program)).unwrap_or_else(|| {
                panic!("{id} exports as program {program}, which the reader does not know")
            });
            assert_eq!(read.id, *id, "program {program} reads back as {}", read.id);
        }
    }

    #[test]
    fn a_midi_file_written_here_reads_back_on_the_same_voices() {
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join("Voices.mid");
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let mut expected = Vec::new();
        for (id, _) in gm_programs() {
            let track = session.add_instrument_track(*id, id).unwrap();
            let clip = session
                .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks::QUARTER)
                .unwrap();
            session
                .add_note(clip, auris_core::Note::new(60, Ticks::ZERO, Ticks::QUARTER))
                .unwrap();
            expected.push((*id).to_string());
        }
        let drums = session.add_default_drum_track("Kit").unwrap();
        let clip = session
            .add_midi_clip(drums, "Beat", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        session
            .add_note(clip, auris_core::Note::new(36, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        // The kit travels as the channel it is on, not as a program, so it is expected back too.
        expected.push(auris_synth::DrumKit::ID.to_string());

        session.export_midi(&destination).unwrap();
        let report = session.import_midi(&destination).unwrap();
        assert_eq!(report.tracks, expected.len());
        let actual: Vec<String> = session
            .project()
            .tracks
            .iter()
            .filter_map(|track| track.kind.as_instrument())
            .map(|inner| inner.instrument_id.clone())
            .collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn an_external_seashore_program_selects_the_surf_voice() {
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join("Seashore.mid");
        let mut source = auris_core::Project::new("Seashore", 48_000.0);
        let track = source.add_instrument_track("Seashore", "auris.sampler");
        let clip = source
            .add_midi_clip(track, "Line", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        source.midi_clip_mut(clip).unwrap().notes =
            vec![auris_core::Note::new(60, Ticks::ZERO, Ticks::QUARTER)];
        let bytes = auris_io::write_midi_bytes(&source, &[("auris.sampler", 122)]).unwrap();
        std::fs::write(&destination, bytes).unwrap();

        let mut session = Session::new(SessionOptions::headless()).unwrap();
        session.import_midi(&destination).unwrap();
        assert_eq!(
            session.project().tracks[0]
                .kind
                .as_instrument()
                .unwrap()
                .instrument_id,
            "auris.synth.gm_seashore"
        );
    }

    #[test]
    fn importing_midi_with_effect_chained_gm_programs_attaches_their_insert_effects() {
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join("RockLead.mid");
        let mut source = auris_core::Project::new("RockLead", 48_000.0);
        let track = source.add_instrument_track("Distortion", "auris.sampler");
        let clip = source
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        source.midi_clip_mut(clip).unwrap().notes =
            vec![auris_core::Note::new(64, Ticks::ZERO, Ticks::QUARTER)];
        let bytes = auris_io::write_midi_bytes(&source, &[("auris.sampler", 30)]).unwrap();
        std::fs::write(&destination, bytes).unwrap();

        let mut session = Session::new(SessionOptions::headless()).unwrap();
        session.import_midi(&destination).unwrap();
        let imported = &session.project().tracks[0];
        assert_eq!(
            imported.kind.as_instrument().unwrap().instrument_id,
            Model::ElectricGuitar.id()
        );
        let effects: Vec<&str> = imported
            .mixer
            .effects
            .iter()
            .map(|slot| slot.effect_id.as_str())
            .collect();
        assert_eq!(effects, [TubeStage::ID, TubeStage::ID, GuitarCabinet::ID]);
    }
}
