//! Named performance stacks: a starting feel for a kind of instrument.
//!
//! **Applying a preset copies its stack into the clip.** The clip never refers to the preset by
//! name afterwards: a document sent to somebody who has never seen your presets still plays the
//! performance you chose, and editing a preset later never rewrites a clip behind your back.
//!
//! None of the built-ins swings. Swing is the song's feel, decided once for the whole band.

use serde::{Deserialize, Serialize};

use super::transform::NoteTransform;
use super::{
    Expression, GhostNotes, GhostPattern, Interpretation, PitchPerformance, StrokeDirection, Strum,
    StrumClock,
};

/// The kind of instrument a preset was written for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetFamily {
    /// Piano, electric piano, organ and other keyboards.
    Keys,
    /// Acoustic and electric guitars, comping or lead.
    Guitar,
    /// Electric, acoustic and synth bass.
    Bass,
    /// Drum kits and percussion.
    Drums,
    /// Bowed and plucked orchestral strings.
    Strings,
    /// Trumpets, trombones, horns and brass sections.
    Brass,
    /// Flutes, clarinets, saxophones and other winds.
    Woodwinds,
    /// Synthesiser leads, pads, arpeggios and chiptune voices.
    Synth,
    /// Anything else.
    Other,
}

impl PresetFamily {
    /// Every family, in the order a picker lists them.
    pub const ALL: [PresetFamily; 9] = [
        Self::Keys,
        Self::Guitar,
        Self::Bass,
        Self::Drums,
        Self::Strings,
        Self::Brass,
        Self::Woodwinds,
        Self::Synth,
        Self::Other,
    ];

    /// The name a file and an agent use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Keys => "keys",
            Self::Guitar => "guitar",
            Self::Bass => "bass",
            Self::Drums => "drums",
            Self::Strings => "strings",
            Self::Brass => "brass",
            Self::Woodwinds => "woodwinds",
            Self::Synth => "synth",
            Self::Other => "other",
        }
    }

    /// The family a name means, if any.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|family| family.name() == name)
    }
}

/// A named performance stack for one kind of instrument.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerformancePreset {
    /// Stable `snake_case` identifier for built-ins, or a user-chosen name for kept presets.
    pub name: String,
    /// The kind of instrument it was written for.
    pub family: PresetFamily,
    /// One line on what it sounds like and when to reach for it.
    #[serde(default)]
    pub description: String,
    /// The stages, in the order they are applied. Seeds stored here are placeholders:
    /// [`Self::stack_for`] gives every clip its own take.
    pub transforms: Vec<NoteTransform>,
}

impl PerformancePreset {
    /// The stack one clip receives: the preset's stages with every random take reseeded from
    /// `seed`, so two clips given one preset do not repeat each other's accidents.
    ///
    /// `pitched` false leaves out pitch gestures, which mean nothing on a drum kit.
    pub fn stack_for(&self, seed: u64, pitched: bool) -> (Vec<NoteTransform>, Vec<&'static str>) {
        let mut skipped = Vec::new();
        let stack = self
            .transforms
            .iter()
            .filter_map(|stage| reseeded(stage, seed, pitched, &mut skipped))
            .collect();
        (stack, skipped)
    }
}

fn reseeded(
    stage: &NoteTransform,
    seed: u64,
    pitched: bool,
    skipped: &mut Vec<&'static str>,
) -> Option<NoteTransform> {
    let mut stage = stage.clone();
    match &mut stage {
        NoteTransform::Expression { settings } => settings.seed = seed,
        NoteTransform::Ghost { settings } => settings.seed = seed,
        NoteTransform::Arpeggiate { settings } if pitched => settings.seed = seed,
        NoteTransform::Arpeggiate { .. } if !pitched => {
            skipped.push("arpeggiate");
            return None;
        }
        NoteTransform::Harmonize { .. } if !pitched => {
            skipped.push("harmonize");
            return None;
        }
        NoteTransform::Pitch { .. } if !pitched => {
            skipped.push("pitch");
            return None;
        }
        NoteTransform::ForDrumVoice { transforms, .. } => {
            *transforms = transforms
                .iter()
                .filter_map(|inner| reseeded(inner, seed, pitched, skipped))
                .collect();
        }
        _ => {}
    }
    Some(stage)
}

/// The presets the application ships with, in picker order.
pub fn builtin_performance_presets() -> Vec<PerformancePreset> {
    use NoteTransform as T;
    use PresetFamily::*;
    let expression =
        |timing: f32, velocity: f32, swell: f32, accent: f32, shared: f32| T::Expression {
            settings: Expression {
                timing,
                velocity,
                swell,
                accent,
                shared,
                ..Expression::default()
            },
        };
    let interp = |contour: f32, voicing: f32, articulate: f32| T::Interpretation {
        settings: Interpretation {
            contour,
            voicing,
            articulate,
            register: 0.0,
        },
    };
    let roll = |spread_ms: f32, direction: StrokeDirection| T::Strum {
        settings: Strum {
            spread_ms,
            direction,
            clock: StrumClock::Attacks,
            variation: 0.0,
            ..Strum::default()
        },
    };
    let ghost = |density, velocity, pattern, length_ms, target_pitch| T::Ghost {
        settings: GhostNotes {
            density,
            velocity,
            pattern,
            length_ms,
            max_gap_beats: 1.0,
            target_pitch,
            ..GhostNotes::default()
        },
    };
    let pitch = |scoop: f32, vibrato: f32, fall: f32, glide_ms: f32| T::Pitch {
        settings: PitchPerformance {
            scoop,
            vibrato,
            fall,
            glide_ms,
            scoop_ms: 75.0,
            fall_ms: 100.0,
            vibrato_delay_ms: 250.0,
            ..PitchPerformance::default()
        },
    };
    let played = |stage: T, vibrato_variation: f32, intonation: f32, brightness: f32| match stage {
        T::Pitch { settings } => T::Pitch {
            settings: PitchPerformance {
                vibrato_variation,
                intonation,
                brightness,
                ..settings
            },
        },
        other => other,
    };
    let strum = |spread_ms, clock, up_notes, up_velocity, low_accent| T::Strum {
        settings: Strum {
            spread_ms,
            clock,
            up_notes,
            up_velocity,
            low_accent,
            ..Strum::default()
        },
    };
    let preset = |name: &str, family, description: &str, transforms| PerformancePreset {
        name: name.into(),
        family,
        description: description.into(),
        transforms,
    };
    let snare = Some(38);
    vec![
        preset(
            "piano_ballad",
            Keys,
            "Pedalled piano: singing top voice, harmonic pedal changes, slight chord roll and breathing phrase.",
            vec![
                interp(0.5, 0.6, 0.0),
                roll(6.0, StrokeDirection::Alternate),
                expression(0.25, 0.30, 0.14, 0.04, 0.5),
                T::Pedal { amount: 0.9 },
            ],
        ),
        preset(
            "piano_pop_comp",
            Keys,
            "Tight pop piano comping: quick rolled chords with top voice brought out, slightly detached, firm on the beat.",
            vec![
                T::Gate { amount: 0.9 },
                interp(0.0, 0.4, 0.0),
                roll(5.0, StrokeDirection::Alternate),
                expression(0.20, 0.25, 0.06, 0.06, 0.45),
            ],
        ),
        preset(
            "electric_piano_soul",
            Keys,
            "Soul or city-pop electric piano: soft roll, gentle harmonic pedal and laid-back offbeat lilt.",
            vec![
                roll(7.0, StrokeDirection::LowToHigh),
                expression(0.25, 0.30, 0.08, -0.08, 0.55),
                T::Pedal { amount: 0.5 },
            ],
        ),
        preset(
            "acoustic_strum",
            Guitar,
            "Strummed acoustic guitar: continuous eighth-note hand, lighter upstrokes on top strings and sparse brushes.",
            vec![
                ghost(0.10, 0.10, GhostPattern::Sixteenths, 12.0, None),
                strum(22.0, StrumClock::Eighths, 3, 0.85, 0.06),
                expression(0.30, 0.30, 0.06, 0.06, 0.45),
            ],
        ),
        preset(
            "rock_rhythm_guitar",
            Guitar,
            "Driving rock rhythm guitar: fast downstroke-led strums and slightly clipped chords.",
            vec![
                T::Gate { amount: 0.9 },
                strum(14.0, StrumClock::Eighths, 2, 0.8, 0.12),
                expression(0.25, 0.25, 0.04, 0.08, 0.35),
            ],
        ),
        preset(
            "funk_cutting_guitar",
            Guitar,
            "Funk cutting: very short sixteenth-note chops with quiet scratches in the gaps.",
            vec![
                T::Gate { amount: 0.45 },
                ghost(0.35, 0.12, GhostPattern::Sixteenths, 10.0, None),
                strum(10.0, StrumClock::Sixteenths, 3, 0.75, 0.05),
                expression(0.20, 0.30, 0.0, -0.06, 0.5),
            ],
        ),
        preset(
            "lead_guitar",
            Guitar,
            "Singing lead guitar: scoops into notes, wide vibrato, falls at phrase ends and melodic glides.",
            vec![
                expression(0.30, 0.30, 0.08, 0.06, 0.35),
                pitch(0.45, 0.23, 0.40, 45.0),
            ],
        ),
        preset(
            "finger_bass",
            Bass,
            "Fingered electric bass: quiet pickups before the next note and natural pocket wander.",
            vec![
                ghost(0.10, 0.14, GhostPattern::Pickup, 16.0, None),
                expression(0.30, 0.30, 0.04, 0.06, 0.45),
            ],
        ),
        preset(
            "funk_bass",
            Bass,
            "Funk or city-pop bass: offbeat ghost notes, short punchy notes and offbeat lilt.",
            vec![
                T::Gate { amount: 0.7 },
                ghost(0.18, 0.18, GhostPattern::Offbeats, 18.0, None),
                expression(0.30, 0.35, 0.04, -0.08, 0.55),
            ],
        ),
        preset(
            "synth_bass_tight",
            Bass,
            "Sequenced synth bass: on the grid, even in level and slightly detached.",
            vec![
                T::Gate { amount: 0.8 },
                expression(0.0, 0.08, 0.0, 0.04, 0.2),
            ],
        ),
        preset(
            "pop_drums",
            Drums,
            "Pop band drums: kit on the grid with gentle level variation and soft snare pickups.",
            vec![
                ghost(0.10, 0.16, GhostPattern::Pickup, 16.0, snare),
                expression(0.0, 0.09, 0.0, 0.06, 0.45),
            ],
        ),
        preset(
            "funk_drums",
            Drums,
            "Funk drums: busy snare ghost notes between backbeats and offbeat accents.",
            vec![
                ghost(0.30, 0.16, GhostPattern::Sixteenths, 14.0, snare),
                expression(0.0, 0.12, 0.0, -0.06, 0.5),
            ],
        ),
        preset(
            "machine_drums",
            Drums,
            "Drum machine: exactly on the grid and exactly as loud as written.",
            vec![],
        ),
        preset(
            "string_legato",
            Strings,
            "Legato strings: overlapping steps, breathing leaps, melodic contour and uneven vibrato.",
            vec![
                interp(0.6, 0.0, 0.7),
                expression(0.20, 0.20, 0.18, 0.0, 0.8),
                T::Pedal { amount: 0.25 },
                played(pitch(0.03, 0.08, 0.0, 0.0), 0.6, 0.5, 0.5),
            ],
        ),
        preset(
            "brass_section",
            Brass,
            "Brass section: punchy, slightly detached hits with small scoops, falls and softer-note darkening.",
            vec![
                T::Gate { amount: 0.9 },
                interp(0.4, 0.0, 0.0),
                expression(0.20, 0.25, 0.10, 0.08, 0.6),
                played(pitch(0.20, 0.06, 0.30, 0.0), 0.4, 0.3, 0.6),
            ],
        ),
        preset(
            "woodwind_solo",
            Woodwinds,
            "Solo flute, clarinet or saxophone: connected phrases, uneven vibrato, leaning intonation and swell.",
            vec![
                interp(0.6, 0.0, 0.6),
                expression(0.25, 0.25, 0.16, 0.04, 0.4),
                played(pitch(0.10, 0.12, 0.08, 30.0), 0.6, 0.5, 0.5),
            ],
        ),
        preset(
            "synth_lead",
            Synth,
            "Synth lead: gliding between notes with light vibrato, scoop and fall.",
            vec![
                expression(0.15, 0.10, 0.08, 0.04, 0.2),
                pitch(0.18, 0.10, 0.20, 55.0),
            ],
        ),
        preset(
            "synth_pad",
            Synth,
            "Synth pad: chords blend across harmony changes and swell gently across phrases.",
            vec![
                expression(0.0, 0.05, 0.18, 0.0, 0.65),
                T::Pedal { amount: 0.75 },
            ],
        ),
        preset(
            "chiptune",
            Synth,
            "Chiptune voice: machine-tight timing, slightly detached notes and tiny vibrato and glide.",
            vec![
                T::Gate { amount: 0.9 },
                expression(0.05, 0.05, 0.0, 0.0, 0.1),
                pitch(0.08, 0.06, 0.0, 18.0),
            ],
        ),
    ]
}

/// The built-in preset called `name`, if there is one.
pub fn builtin_performance_preset(name: &str) -> Option<PerformancePreset> {
    builtin_performance_presets()
        .into_iter()
        .find(|preset| preset.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_has_a_unique_identifier_and_a_description() {
        let presets = builtin_performance_presets();
        let names: std::collections::BTreeSet<_> = presets.iter().map(|p| &p.name).collect();
        assert_eq!(names.len(), presets.len());
        for preset in &presets {
            assert!(
                preset
                    .name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_'),
                "{}",
                preset.name
            );
            assert!(!preset.description.is_empty(), "{}", preset.name);
        }
        for family in PresetFamily::ALL {
            if family != PresetFamily::Other {
                assert!(
                    presets.iter().any(|p| p.family == family),
                    "{family:?} has no built-in"
                );
            }
        }
    }

    #[test]
    fn no_builtin_swings_because_swing_belongs_to_the_whole_song() {
        for preset in builtin_performance_presets() {
            assert!(
                !preset
                    .transforms
                    .iter()
                    .any(|stage| matches!(stage, NoteTransform::Swing { .. })),
                "{}",
                preset.name
            );
        }
    }

    #[test]
    fn a_clip_gets_its_own_take_and_a_drum_kit_no_pitch_gestures() {
        let lead = builtin_performance_preset("lead_guitar").unwrap();
        let (stack, skipped) = lead.stack_for(7, true);
        assert!(skipped.is_empty());
        assert!(stack.iter().any(
            |stage| matches!(stage, NoteTransform::Expression { settings } if settings.seed == 7)
        ));
        let (other, _) = lead.stack_for(8, true);
        assert_ne!(stack, other, "a different clip is a different take");

        let (drums, skipped) = lead.stack_for(7, false);
        assert_eq!(skipped, vec!["pitch"]);
        assert!(
            !drums
                .iter()
                .any(|stage| matches!(stage, NoteTransform::Pitch { .. }))
        );
    }

    #[test]
    fn a_preset_round_trips_through_its_file_form() {
        let preset = builtin_performance_preset("acoustic_strum").unwrap();
        let text = serde_json::to_string(&preset).unwrap();
        assert!(text.contains("\"family\":\"guitar\""));
        let back: PerformancePreset = serde_json::from_str(&text).unwrap();
        assert_eq!(back, preset);
        assert_eq!(
            PresetFamily::from_name("guitar"),
            Some(PresetFamily::Guitar)
        );
    }
}
