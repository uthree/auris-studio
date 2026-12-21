//! Ordered performance slots on a MIDI clip, mirroring [`EffectSlot`](super::EffectSlot).
//!
//! A clip's performance chain holds one [`PerformanceSlot`] per stage so each stage carries a
//! stable clip-local identity, a bypass switch, and a uniform [`ParamDescriptor`] surface shared
//! with audio effects.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::param::{ParamDescriptor, ParamId, ParamUnit};

use super::strum::MAX_STRING_MS;
use super::{
    Dynamics, Expression, GhostNotes, GhostPattern, Interpretation, NoteTransform,
    PitchPerformance, StrokeDirection, Strum, StrumClock, Subdivision,
};

/// Identifies one slot in a MIDI clip's performance chain.
///
/// Unique within its clip only, the way [`GlissandoId`](super::GlissandoId) is: clips are copied
/// and split whole without renumbering internal slot ids.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct PerformanceSlotId(pub u64);

fn default_enabled() -> bool {
    true
}

/// One stage in a MIDI clip's performance chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerformanceSlot {
    /// Unique within its clip.
    pub id: PerformanceSlotId,
    /// Bypass switch. A bypassed slot keeps its settings without affecting playback.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// The note transformation applied at this point in the chain.
    pub transform: NoteTransform,
}

impl PerformanceSlot {
    /// An enabled performance slot wrapping `transform`.
    pub fn new(id: PerformanceSlotId, transform: NoteTransform) -> Self {
        Self {
            id,
            enabled: true,
            transform,
        }
    }

    /// Which built-in performance processor this slot holds, or `None` for a drum-voice scope.
    pub fn kind(&self) -> Option<PerformanceKind> {
        PerformanceKind::of(&self.transform)
    }

    /// Parameter descriptors for this slot's transform.
    pub fn param_descriptors(&self) -> Vec<ParamDescriptor> {
        self.kind()
            .map(PerformanceKind::descriptors)
            .unwrap_or_default()
    }

    /// Reads one parameter value from this slot's transform.
    pub fn param_value(&self, param: ParamId) -> f32 {
        transform_param_value(&self.transform, param)
    }

    /// Writes one parameter value into this slot's transform.
    ///
    /// Returns `true` when the parameter index was valid for this transform.
    pub fn set_param(&mut self, param: ParamId, value: f32) -> bool {
        set_transform_param(&mut self.transform, param, value)
    }
}

/// Built-in score-processing stages that can be added to a clip's performance chain.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceKind {
    /// Offbeat swing delay.
    Swing,
    /// Note length shortening.
    Gate,
    /// Harmonic sustain pedal and CC64 generation.
    Pedal,
    /// Timing/velocity wander, phrase swell, accent, push/lay-back and ensemble motion.
    Expression,
    /// Deterministic melodic contour, chord voicing, register balance and contextual articulation.
    Interpretation,
    /// Dynamic performance following score markings (`pp`..`ff`, `sfz`, `fp`, hairpins).
    Dynamics,
    /// Chord strokes and metrical strumming.
    Strum,
    /// Seeded ghost notes and brushes.
    Ghost,
    /// Derived pitch-bend and brightness gestures.
    Pitch,
}

impl PerformanceKind {
    /// Every user-addable performance processor, in menu order.
    pub const ALL: &'static [Self] = &[
        Self::Swing,
        Self::Gate,
        Self::Interpretation,
        Self::Dynamics,
        Self::Ghost,
        Self::Strum,
        Self::Expression,
        Self::Pedal,
        Self::Pitch,
    ];

    /// Stable machine key for this processor kind.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Swing => "swing",
            Self::Gate => "gate",
            Self::Pedal => "pedal",
            Self::Expression => "expression",
            Self::Interpretation => "interpretation",
            Self::Dynamics => "dynamics",
            Self::Strum => "strum",
            Self::Ghost => "ghost",
            Self::Pitch => "pitch",
        }
    }

    /// Classifies a [`NoteTransform`], returning `None` for [`NoteTransform::ForDrumVoice`].
    pub fn of(transform: &NoteTransform) -> Option<Self> {
        match transform {
            NoteTransform::Swing { .. } => Some(Self::Swing),
            NoteTransform::Gate { .. } => Some(Self::Gate),
            NoteTransform::Pedal { .. } => Some(Self::Pedal),
            NoteTransform::Expression { .. } => Some(Self::Expression),
            NoteTransform::Interpretation { .. } => Some(Self::Interpretation),
            NoteTransform::Dynamics { .. } => Some(Self::Dynamics),
            NoteTransform::Strum { .. } => Some(Self::Strum),
            NoteTransform::Ghost { .. } => Some(Self::Ghost),
            NoteTransform::Pitch { .. } => Some(Self::Pitch),
            NoteTransform::ForDrumVoice { .. } => None,
        }
    }

    /// A freshly inserted transform with audible, moderate defaults and `seed` for random stages.
    pub fn default_transform(self, seed: u64) -> NoteTransform {
        match self {
            Self::Swing => NoteTransform::Swing {
                percent: 58,
                subdivision: Subdivision::Eighth,
            },
            Self::Gate => NoteTransform::Gate { amount: 0.75 },
            Self::Pedal => NoteTransform::Pedal { amount: 0.7 },
            Self::Expression => NoteTransform::Expression {
                settings: Expression {
                    timing: 0.25,
                    velocity: 0.25,
                    seed,
                    ..Expression::default()
                },
            },
            Self::Interpretation => NoteTransform::Interpretation {
                settings: Interpretation {
                    contour: 0.5,
                    voicing: 0.4,
                    articulate: 0.5,
                    register: 0.0,
                },
            },
            Self::Dynamics => NoteTransform::Dynamics {
                settings: Dynamics::default(),
            },
            Self::Strum => NoteTransform::Strum {
                settings: Strum::default(),
            },
            Self::Ghost => NoteTransform::Ghost {
                settings: GhostNotes {
                    seed,
                    ..GhostNotes::default()
                },
            },
            Self::Pitch => NoteTransform::Pitch {
                settings: PitchPerformance {
                    vibrato: 0.2,
                    ..PitchPerformance::default()
                },
            },
        }
    }

    /// Concise English description of this processor kind, shared by UI tooltips and agent help.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Swing => "Delays offbeat notes to give a straight rhythm a swung groove.",
            Self::Gate => {
                "Shortens every note proportionally to make playing tighter or more staccato."
            }
            Self::Pedal => {
                "Sustains notes across each harmony and lifts the damper pedal (CC64) when the harmony changes."
            }
            Self::Expression => {
                "Adds human timing and velocity wander, phrase swell, beat accents, push/lay-back, and ensemble sync."
            }
            Self::Interpretation => {
                "Reads the written score deterministically to add melodic contour, chord voicing balance, pitch-register tilt, and contextual articulation."
            }
            Self::Dynamics => {
                "Applies score dynamic markings (pp to ff, sfz, fp, and crescendo/decrescendo hairpins) placed on the piano roll."
            }
            Self::Strum => {
                "Spreads chord notes across strings like a strumming hand, with up/down direction and rhythmic hand motion."
            }
            Self::Ghost => {
                "Inserts quiet auxiliary ghost notes on empty grid positions to add rhythmic texture."
            }
            Self::Pitch => {
                "Generates pitch-bend and brightness gestures such as scoops, vibrato, falls, glides, and intonation drift."
            }
        }
    }

    /// Parameter descriptors for this processor kind.
    pub fn descriptors(self) -> Vec<ParamDescriptor> {
        match self {
            Self::Swing => vec![
                ParamDescriptor::new(0, "percent", "Swing", 0.50, 0.75, 0.58)
                    .with_unit(ParamUnit::Percent)
                    .with_steps(26)
                    .with_description("How far offbeat notes are delayed. 50% is straight; around 67% gives a triplet swing feel."),
                ParamDescriptor::new(1, "subdivision", "Grid", 0.0, 1.0, 0.0)
                    .with_choices(SWING_SUBDIVISION_CHOICES)
                    .with_description("The rhythmic grid whose offbeats are delayed (eighth notes or sixteenth notes)."),
            ],
            Self::Gate => vec![
                ParamDescriptor::new(0, "amount", "Gate", 0.05, 1.0, 0.75)
                    .with_unit(ParamUnit::Percent)
                    .with_description("Fraction of each note's written length that is held. Lower values produce shorter, more detached notes."),
            ],
            Self::Pedal => vec![
                ParamDescriptor::percent(0, "amount", "Pedal", 0.7)
                    .with_description("How far releases are carried toward the next harmony change, alongside sustain pedal (CC64) messages."),
            ],
            Self::Expression => vec![
                ParamDescriptor::percent(0, "timing", "Timing", 0.25)
                    .with_description("Random micro-timing wander around the written beat, giving the part a looser human feel."),
                ParamDescriptor::percent(1, "velocity", "Velocity", 0.25)
                    .with_description("Random variation in note velocity so repeated strikes do not sound identical."),
                ParamDescriptor::percent(2, "swell", "Swell", 0.0)
                    .with_description("Adds a gentle crescendo and decrescendo arch across each phrase."),
                ParamDescriptor::new(3, "accent", "Accent", -1.0, 1.0, 0.0)
                    .with_unit(ParamUnit::Percent)
                    .with_description("Shifts emphasis between on-beats (+) and off-beats (−). Zero leaves written dynamics unchanged."),
                ParamDescriptor::new(4, "delay_ms", "Delay", -50.0, 50.0, 0.0)
                    .with_unit(ParamUnit::Milliseconds)
                    .with_description("Pushes notes slightly ahead of the beat (−) for urgency or lays them back (+) for a relaxed groove."),
                ParamDescriptor::percent(5, "shared", "Shared", 0.0)
                    .with_description("Blends this clip's timing and velocity wander with other clips in the same ensemble group so parts breathe together."),
            ],
            Self::Interpretation => vec![
                ParamDescriptor::percent(0, "contour", "Contour", 0.5)
                    .with_description("Shapes dynamics from the melody: higher and longer notes play stronger, while phrase endings arrive slightly later and softer."),
                ParamDescriptor::percent(1, "voicing", "Voicing", 0.4)
                    .with_description("Balances chords so the top melody note stands out slightly ahead while inner and bass voices step back."),
                ParamDescriptor::percent(2, "articulate", "Articulation", 0.5)
                    .with_description("Adjusts note connections by context: stepwise legato overlaps slightly, leaps breathe, and repeated notes lift cleanly."),
                ParamDescriptor::new(3, "register", "Register", -1.0, 1.0, 0.0)
                    .with_unit(ParamUnit::Percent)
                    .with_description("Tilts velocity by pitch relative to the clip's median note: positive (+) plays higher pitches stronger and lower pitches softer; negative (−) emphasizes lower pitches."),
            ],
            Self::Dynamics => vec![
                ParamDescriptor::percent(0, "amount", "Amount", 1.0)
                    .with_description("How strongly the clip's dynamic markings (pp..ff, sfz, fp, hairpins) shape note velocity and expression."),
                ParamDescriptor::percent(1, "contrast", "Contrast", 0.6)
                    .with_description("Dynamic range between softest (ppp) and loudest (fff) markings. 60% matches standard notation steps."),
                ParamDescriptor::toggle(2, "continuous", "Continuous CC11", false)
                    .with_description("Also derives a smooth MIDI Expression (CC11) curve so sustained instruments swell and fade across hairpins during held notes."),
            ],
            Self::Strum => vec![
                ParamDescriptor::new(0, "spread_ms", "Spread", 0.0, 100.0, 20.0)
                    .with_unit(ParamUnit::Milliseconds)
                    .with_description("Total time from the first to the last note in a chord stroke. Higher values create a slower roll."),
                ParamDescriptor::new(1, "direction", "Direction", 0.0, 2.0, 2.0)
                    .with_choices(STROKE_DIRECTION_CHOICES)
                    .with_description("Order in which chord pitches are struck: low to high (downstroke), high to low (upstroke), or alternating."),
                ParamDescriptor::percent(2, "up_velocity", "Upstroke Velocity", 1.0)
                    .with_description("Relative loudness of upstrokes compared to the written chord velocity."),
                ParamDescriptor::percent(3, "low_accent", "Low Accent", 0.0)
                    .with_description("Adds extra emphasis to the lowest pitches on downstrokes, tapering toward the top."),
                ParamDescriptor::new(4, "string_ms", "Per String", 0.0, MAX_STRING_MS, 0.0)
                    .with_unit(ParamUnit::Milliseconds)
                    .with_description("Fixed time between adjacent strings. When above 0 ms, replaces total spread so larger chords take longer to sweep."),
                ParamDescriptor::percent(5, "variation", "Variation", 0.3)
                    .with_description("Adds natural variation to stroke speed and string spacing so each strum sounds slightly different."),
                ParamDescriptor::new(6, "clock", "Hand Clock", 0.0, 2.0, 2.0)
                    .with_choices(STRUM_CLOCK_CHOICES)
                    .with_description("What advances alternating down/up direction: every played chord, or a continuous 8th/16th hand motion including rests."),
                ParamDescriptor::new(7, "up_notes", "Upstroke Strings", 0.0, 6.0, 0.0)
                    .with_choices(STRUM_UP_NOTES_CHOICES)
                    .with_description("Limits upstrokes to only the highest N pitches of a chord, or strikes all pitches."),
            ],
            Self::Ghost => vec![
                ParamDescriptor::percent(0, "density", "Density", 0.5)
                    .with_description("Probability of inserting a ghost note at each eligible empty grid position."),
                ParamDescriptor::percent(1, "velocity", "Velocity", 0.3)
                    .with_description("Loudness of inserted ghost notes relative to the preceding written note or chord."),
                ParamDescriptor::new(2, "length_ms", "Length", 1.0, 100.0, 20.0)
                    .with_unit(ParamUnit::Milliseconds)
                    .with_description("Duration of each inserted ghost note in milliseconds."),
                ParamDescriptor::new(3, "pattern", "Pattern", 0.0, 3.0, 2.0)
                    .with_choices(GHOST_PATTERN_CHOICES)
                    .with_description("Which empty grid positions are eligible for ghost notes: 16ths, offbeats, pickups before the next hit, or a repeating bar pattern."),
                ParamDescriptor::percent(4, "variation", "Variation", 0.15)
                    .with_description("How often a repeating ghost pattern varies from bar to bar."),
                ParamDescriptor::toggle(5, "preserve_rests", "Preserve Rests", true)
                    .with_description("Avoids placing ghost notes after the final note or across long rests."),
                ParamDescriptor::new(6, "max_gap_beats", "Max Gap", 0.5, 8.0, 2.0)
                    .with_unit(ParamUnit::Plain)
                    .with_description("Maximum gap in beats still considered active when preserving rests; longer gaps stay silent."),
            ],
            Self::Pitch => vec![
                ParamDescriptor::new(0, "scoop", "Scoop", 0.0, 4.0, 0.0)
                    .with_unit(ParamUnit::Semitones)
                    .with_description("How many semitones below the target pitch a note bends up from at its attack."),
                ParamDescriptor::new(1, "scoop_ms", "Scoop Time", 10.0, 300.0, 100.0)
                    .with_unit(ParamUnit::Milliseconds)
                    .with_description("Duration of the attack scoop in milliseconds (capped at half the note length)."),
                ParamDescriptor::new(2, "vibrato", "Vibrato", 0.0, 1.0, 0.2)
                    .with_unit(ParamUnit::Semitones)
                    .with_description("Depth of pitch vibrato on sustained notes, in semitones."),
                ParamDescriptor::new(3, "vibrato_hz", "Vibrato Rate", 2.0, 9.0, 5.8)
                    .with_unit(ParamUnit::Hertz)
                    .with_description("Speed of the vibrato oscillation in cycles per second (Hz)."),
                ParamDescriptor::new(4, "vibrato_delay_ms", "Vibrato Delay", 0.0, 1000.0, 300.0)
                    .with_unit(ParamUnit::Milliseconds)
                    .with_description("Delay in milliseconds after a note starts before vibrato fades in."),
                ParamDescriptor::percent(5, "vibrato_variation", "Vibrato Variation", 0.0)
                    .with_description("Adds natural irregularity to vibrato depth and rate so it sounds less mechanical."),
                ParamDescriptor::new(6, "fall", "Fall", 0.0, 12.0, 0.0)
                    .with_unit(ParamUnit::Semitones)
                    .with_description("How many semitones the pitch drops off at the end of a note."),
                ParamDescriptor::new(7, "fall_ms", "Fall Time", 10.0, 500.0, 150.0)
                    .with_unit(ParamUnit::Milliseconds)
                    .with_description("Duration of the release fall in milliseconds (capped at half the note length)."),
                ParamDescriptor::new(8, "glide_ms", "Glide", 0.0, 250.0, 0.0)
                    .with_unit(ParamUnit::Milliseconds)
                    .with_description("Smoothly slides pitch across connected melodic notes. Zero disables pitch glides."),
                ParamDescriptor::percent(9, "brightness", "Brightness", 0.0)
                    .with_description("Darkens softer notes via the brightness controller (CC74), mirroring how acoustic instruments lose upper harmonics when played softly."),
                ParamDescriptor::percent(10, "intonation", "Intonation", 0.0)
                    .with_description("Adds subtle, player-like pitch drift off strict equal temperament on each note."),
            ],
        }
    }
}

const SWING_SUBDIVISION_CHOICES: &[Cow<'static, str>] =
    &[Cow::Borrowed("Eighth"), Cow::Borrowed("Sixteenth")];

const STROKE_DIRECTION_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Low to High"),
    Cow::Borrowed("High to Low"),
    Cow::Borrowed("Alternate"),
];

const STRUM_CLOCK_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Attacks"),
    Cow::Borrowed("Eighths"),
    Cow::Borrowed("Sixteenths"),
];

const STRUM_UP_NOTES_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("All"),
    Cow::Borrowed("1"),
    Cow::Borrowed("2"),
    Cow::Borrowed("3"),
    Cow::Borrowed("4"),
    Cow::Borrowed("5"),
    Cow::Borrowed("6"),
];

const GHOST_PATTERN_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Sixteenths"),
    Cow::Borrowed("Offbeats"),
    Cow::Borrowed("Pickup"),
    Cow::Borrowed("Repeating"),
];

fn transform_param_value(transform: &NoteTransform, param: ParamId) -> f32 {
    match (transform, param.raw()) {
        (NoteTransform::Swing { percent, .. }, 0) => f32::from(*percent) / 100.0,
        (
            NoteTransform::Swing {
                subdivision: Subdivision::Sixteenth,
                ..
            },
            1,
        ) => 1.0,
        (NoteTransform::Swing { .. }, 1) => 0.0,
        (NoteTransform::Gate { amount }, 0) => *amount,
        (NoteTransform::Pedal { amount }, 0) => *amount,
        (NoteTransform::Expression { settings }, 0) => settings.timing,
        (NoteTransform::Expression { settings }, 1) => settings.velocity,
        (NoteTransform::Expression { settings }, 2) => settings.swell,
        (NoteTransform::Expression { settings }, 3) => settings.accent,
        (NoteTransform::Expression { settings }, 4) => settings.delay_ms,
        (NoteTransform::Expression { settings }, 5) => settings.shared,
        (NoteTransform::Interpretation { settings }, 0) => settings.contour,
        (NoteTransform::Interpretation { settings }, 1) => settings.voicing,
        (NoteTransform::Interpretation { settings }, 2) => settings.articulate,
        (NoteTransform::Interpretation { settings }, 3) => settings.register,
        (NoteTransform::Dynamics { settings }, 0) => settings.amount,
        (NoteTransform::Dynamics { settings }, 1) => settings.contrast,
        (NoteTransform::Dynamics { settings }, 2) => {
            if settings.continuous {
                1.0
            } else {
                0.0
            }
        }
        (NoteTransform::Strum { settings }, 0) => settings.spread_ms,
        (NoteTransform::Strum { settings }, 1) => match settings.direction {
            StrokeDirection::LowToHigh => 0.0,
            StrokeDirection::HighToLow => 1.0,
            StrokeDirection::Alternate => 2.0,
        },
        (NoteTransform::Strum { settings }, 2) => settings.up_velocity,
        (NoteTransform::Strum { settings }, 3) => settings.low_accent,
        (NoteTransform::Strum { settings }, 4) => settings.string_ms,
        (NoteTransform::Strum { settings }, 5) => settings.variation,
        (NoteTransform::Strum { settings }, 6) => match settings.clock {
            StrumClock::Attacks => 0.0,
            StrumClock::Eighths => 1.0,
            StrumClock::Sixteenths => 2.0,
        },
        (NoteTransform::Strum { settings }, 7) => f32::from(settings.up_notes.min(6)),
        (NoteTransform::Ghost { settings }, 0) => settings.density,
        (NoteTransform::Ghost { settings }, 1) => settings.velocity,
        (NoteTransform::Ghost { settings }, 2) => settings.length_ms,
        (NoteTransform::Ghost { settings }, 3) => match settings.pattern {
            GhostPattern::Sixteenths => 0.0,
            GhostPattern::Offbeats => 1.0,
            GhostPattern::Pickup => 2.0,
            GhostPattern::Repeating => 3.0,
        },
        (NoteTransform::Ghost { settings }, 4) => settings.variation,
        (NoteTransform::Ghost { settings }, 5) => {
            if settings.preserve_rests {
                1.0
            } else {
                0.0
            }
        }
        (NoteTransform::Ghost { settings }, 6) => settings.max_gap_beats,
        (NoteTransform::Pitch { settings }, 0) => settings.scoop,
        (NoteTransform::Pitch { settings }, 1) => settings.scoop_ms,
        (NoteTransform::Pitch { settings }, 2) => settings.vibrato,
        (NoteTransform::Pitch { settings }, 3) => settings.vibrato_hz,
        (NoteTransform::Pitch { settings }, 4) => settings.vibrato_delay_ms,
        (NoteTransform::Pitch { settings }, 5) => settings.vibrato_variation,
        (NoteTransform::Pitch { settings }, 6) => settings.fall,
        (NoteTransform::Pitch { settings }, 7) => settings.fall_ms,
        (NoteTransform::Pitch { settings }, 8) => settings.glide_ms,
        (NoteTransform::Pitch { settings }, 9) => settings.brightness,
        (NoteTransform::Pitch { settings }, 10) => settings.intonation,
        _ => 0.0,
    }
}

fn set_transform_param(transform: &mut NoteTransform, param: ParamId, value: f32) -> bool {
    let Some(kind) = PerformanceKind::of(transform) else {
        return false;
    };
    let descriptors = kind.descriptors();
    let Some(descriptor) = descriptors.get(param.index()) else {
        return false;
    };
    let value = descriptor.clamp(value);
    match (transform, param.raw()) {
        (NoteTransform::Swing { percent, .. }, 0) => {
            *percent = (value * 100.0).round().clamp(50.0, 75.0) as u8;
        }
        (NoteTransform::Swing { subdivision, .. }, 1) => {
            *subdivision = if value >= 0.5 {
                Subdivision::Sixteenth
            } else {
                Subdivision::Eighth
            };
        }
        (NoteTransform::Gate { amount }, 0) => *amount = value,
        (NoteTransform::Pedal { amount }, 0) => *amount = value,
        (NoteTransform::Expression { settings }, 0) => settings.timing = value,
        (NoteTransform::Expression { settings }, 1) => settings.velocity = value,
        (NoteTransform::Expression { settings }, 2) => settings.swell = value,
        (NoteTransform::Expression { settings }, 3) => settings.accent = value,
        (NoteTransform::Expression { settings }, 4) => settings.delay_ms = value,
        (NoteTransform::Expression { settings }, 5) => settings.shared = value,
        (NoteTransform::Interpretation { settings }, 0) => settings.contour = value,
        (NoteTransform::Interpretation { settings }, 1) => settings.voicing = value,
        (NoteTransform::Interpretation { settings }, 2) => settings.articulate = value,
        (NoteTransform::Interpretation { settings }, 3) => settings.register = value,
        (NoteTransform::Dynamics { settings }, 0) => settings.amount = value,
        (NoteTransform::Dynamics { settings }, 1) => settings.contrast = value,
        (NoteTransform::Dynamics { settings }, 2) => settings.continuous = value >= 0.5,
        (NoteTransform::Strum { settings }, 0) => settings.spread_ms = value,
        (NoteTransform::Strum { settings }, 1) => {
            settings.direction = match value.round() as u32 {
                0 => StrokeDirection::LowToHigh,
                1 => StrokeDirection::HighToLow,
                _ => StrokeDirection::Alternate,
            };
        }
        (NoteTransform::Strum { settings }, 2) => settings.up_velocity = value,
        (NoteTransform::Strum { settings }, 3) => settings.low_accent = value,
        (NoteTransform::Strum { settings }, 4) => settings.string_ms = value,
        (NoteTransform::Strum { settings }, 5) => settings.variation = value,
        (NoteTransform::Strum { settings }, 6) => {
            settings.clock = match value.round() as u32 {
                0 => StrumClock::Attacks,
                1 => StrumClock::Eighths,
                _ => StrumClock::Sixteenths,
            };
        }
        (NoteTransform::Strum { settings }, 7) => {
            settings.up_notes = (value.round() as u8).min(6);
        }
        (NoteTransform::Ghost { settings }, 0) => settings.density = value,
        (NoteTransform::Ghost { settings }, 1) => settings.velocity = value,
        (NoteTransform::Ghost { settings }, 2) => settings.length_ms = value,
        (NoteTransform::Ghost { settings }, 3) => {
            settings.pattern = match value.round() as u32 {
                0 => GhostPattern::Sixteenths,
                1 => GhostPattern::Offbeats,
                2 => GhostPattern::Pickup,
                _ => GhostPattern::Repeating,
            };
        }
        (NoteTransform::Ghost { settings }, 4) => settings.variation = value,
        (NoteTransform::Ghost { settings }, 5) => settings.preserve_rests = value >= 0.5,
        (NoteTransform::Ghost { settings }, 6) => settings.max_gap_beats = value,
        (NoteTransform::Pitch { settings }, 0) => settings.scoop = value,
        (NoteTransform::Pitch { settings }, 1) => settings.scoop_ms = value,
        (NoteTransform::Pitch { settings }, 2) => settings.vibrato = value,
        (NoteTransform::Pitch { settings }, 3) => settings.vibrato_hz = value,
        (NoteTransform::Pitch { settings }, 4) => settings.vibrato_delay_ms = value,
        (NoteTransform::Pitch { settings }, 5) => settings.vibrato_variation = value,
        (NoteTransform::Pitch { settings }, 6) => settings.fall = value,
        (NoteTransform::Pitch { settings }, 7) => settings.fall_ms = value,
        (NoteTransform::Pitch { settings }, 8) => settings.glide_ms = value,
        (NoteTransform::Pitch { settings }, 9) => settings.brightness = value,
        (NoteTransform::Pitch { settings }, 10) => settings.intonation = value,
        _ => return false,
    }
    true
}

/// Wraps a sequence of [`NoteTransform`]s into enabled [`PerformanceSlot`]s with sequential ids
/// starting at 1.
pub fn slots_from_transforms(
    transforms: impl IntoIterator<Item = NoteTransform>,
) -> Vec<PerformanceSlot> {
    transforms
        .into_iter()
        .enumerate()
        .map(|(i, transform)| PerformanceSlot::new(PerformanceSlotId((i + 1) as u64), transform))
        .collect()
}

/// Extracts the active (enabled) transforms from a slice of [`PerformanceSlot`]s in chain order.
pub fn active_transforms(slots: &[PerformanceSlot]) -> Vec<NoteTransform> {
    slots
        .iter()
        .filter(|slot| slot.enabled)
        .map(|slot| slot.transform.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_performance_kind_round_trips_its_parameters() {
        for &kind in PerformanceKind::ALL {
            let mut slot = PerformanceSlot::new(PerformanceSlotId(1), kind.default_transform(42));
            let descriptors = slot.param_descriptors();
            assert!(
                !descriptors.is_empty(),
                "{kind:?} should expose descriptors"
            );
            for (index, descriptor) in descriptors.iter().enumerate() {
                assert_eq!(descriptor.id.index(), index);
                let target = descriptor.denormalize(0.6);
                let clamped = descriptor.clamp(target);
                assert!(slot.set_param(descriptor.id, clamped));
                let read_back = slot.param_value(descriptor.id);
                assert!(
                    (read_back - clamped).abs() < 0.02,
                    "{kind:?}.{} wrote {clamped}, read {read_back}",
                    descriptor.key
                );
            }
        }
    }
}
