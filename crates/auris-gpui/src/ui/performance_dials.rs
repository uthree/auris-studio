//! Clip performance controls shared by desktop and touch inspectors.
use auris_i18n::Key;
use auris_session::live_agent::performance::{ResetStage, ShapeParts};
use auris_session::performance_presets::stage_suits;
use auris_session::prelude::*;
/// Straight eighths. Anything less would rush the offbeat, which is not a feel anybody asks for.
pub const SWING_MIN: u8 = 50;

/// As far as the swing dial goes: the offbeat on the last sixteenth of its beat.
///
/// Past the dotted feel the second eighth is so late that it is heard as an early downbeat of the
/// next beat rather than as swing, and at 100 it lands on it exactly.
pub const SWING_MAX: u8 = 75;

/// The shortest the gate dial reaches, as a share of the written length.
///
/// Not zero: a note of no length is a note nobody hears, and a dial whose bottom end silences the
/// part is a dial with a broken position on it. A twentieth of the gap is already a click.
pub const GATE_MIN: f32 = 0.05;

/// One slider of the performance section.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PerformDial {
    /// One parameter of automatic instrument pitch bend.
    Pitch(PitchDial),
    /// How the wander the humanise dial sets is split between timing and velocity: 0 is all
    /// timing, 1 all velocity, and the middle both alike. The amount itself is the humanise
    /// dial's, so there is one dial for how much and one for what kind.
    ExpressionBalance,
    /// Crescendo and decrescendo within a phrase.
    PhraseSwell,
    /// Signed beat versus offbeat emphasis.
    BeatAccent,
    /// Blend with other clips in the ensemble group.
    EnsembleShared,
    /// Deliberate timing push or delay.
    PerformanceDelay,
    /// Reference groove timing strength.
    GrooveTiming,
    /// Reference groove dynamic strength.
    GrooveVelocity,
    /// Time between the first and last notes in a chord stroke.
    Stroke,
    /// Velocity scale of upstrokes.
    StrumUpVelocity,
    /// Extra emphasis on the lower pitches of downstrokes.
    StrumLowAccent,
    /// Time between adjacent struck strings, replacing the whole-chord spread when set.
    StrumStringTime,
    /// How far each stroke's speed and string spacing wander.
    StrumVariation,
    /// Strength of short retriggers replacing the tail of notes held for at least an eighth note.
    Mute,
    /// Strength of quiet chords inserted on silent sixteenth-note grid positions.
    Brush,
    /// Probability of adding a ghost at an eligible grid position.
    GhostDensity,
    /// Length of each inserted ghost note.
    GhostLength,
    /// Variation between repetitions of a ghost pattern.
    GhostVariation,
    /// Strength of intermediate notes connecting a single-note line.
    Slide,
    /// How far timing and velocity wander. Zero is the text as written, and is stored as no
    /// transform at all.
    Humanize,
    /// Where the offbeat lands. Fifty is straight, and is stored as no transform at all.
    Swing,
    /// How much of each note's length is held. Whole is as written, and is stored as no
    /// transform at all.
    Gate,
    /// How long every release is held on, like a sustain pedal, in sixteenth-note steps up to
    /// a whole note. None is as written, and is stored as no transform at all.
    Sustain,
    /// How strongly the melodic line shapes dynamics and each phrase's ending.
    Contour,
    /// How much the playing is shaped at all: the melodic contour, the phrase swell and the beat
    /// accent moved together, keeping the proportions between them. The three stay separately
    /// reachable under the expression details.
    Shape,
    /// How strongly each chord's top voice is brought out over the others.
    Voicing,
    /// How strongly written-legato connections are played by what they connect to.
    Articulate,
    /// How far each release is carried towards the next change of the clip's own harmony.
    Pedal,
}

/// The sustain dial's steps: sixteenth notes, up to [`SUSTAIN_MAX_TICKS`].
pub(super) const SUSTAIN_STEP_TICKS: i64 = TICKS_PER_QUARTER / 4;

/// The four dials every clip is played with, drawn first: how swung, how long, how loose and how
/// shaped. Everything else is a technique (`crate::ui::techniques`), drawn only once the clip uses
/// it.
pub const PERFORM_DIALS: &[PerformDial] = &[
    PerformDial::Swing,
    PerformDial::Gate,
    PerformDial::Humanize,
    PerformDial::Shape,
];

/// Whether a top-level dial is drawn for a clip of `family` whose stack is `stack`.
///
/// What the instrument is offered is [`stage_suits`]'s answer, shared with the agent's
/// `inspect_performance`. A stage already on the clip is drawn whatever the instrument, so a
/// technique that arrived some other way — a preset, an agent, a file — can still be seen and
/// turned off. The brush is a strumming hand's quiet chord, so it needs both a ghost and a strum.
pub fn offers_dial(family: PresetFamily, stack: &[NoteTransform], dial: PerformDial) -> bool {
    if dial == PerformDial::Brush {
        return stack
            .iter()
            .any(|stage| matches!(stage, NoteTransform::Brush { .. }))
            || (stage_suits(family, ResetStage::Ghost) && stage_suits(family, ResetStage::Strum));
    }
    dial_stage(dial).is_none_or(|stage| offers_stage(family, stack, stage))
}

/// Whether a family of stages is offered: suited to the instrument, or already on the clip.
pub fn offers_stage(family: PresetFamily, stack: &[NoteTransform], stage: ResetStage) -> bool {
    stage_suits(family, stage) || stack.iter().any(|held| ResetStage::of(held) == Some(stage))
}

/// The stage family a dial edits.
fn dial_stage(dial: PerformDial) -> Option<ResetStage> {
    Some(match dial {
        PerformDial::Swing => ResetStage::Swing,
        PerformDial::Gate => ResetStage::Gate,
        PerformDial::Sustain => ResetStage::Sustain,
        PerformDial::Pedal => ResetStage::Pedal,
        PerformDial::Articulate => ResetStage::Articulation,
        PerformDial::Contour => ResetStage::Contour,
        PerformDial::Shape => ResetStage::Expression,
        PerformDial::Voicing => ResetStage::Voicing,
        PerformDial::Brush
        | PerformDial::GhostDensity
        | PerformDial::GhostLength
        | PerformDial::GhostVariation => ResetStage::Ghost,
        PerformDial::Slide => ResetStage::Slide,
        PerformDial::Mute => ResetStage::Mute,
        PerformDial::Stroke
        | PerformDial::StrumUpVelocity
        | PerformDial::StrumLowAccent
        | PerformDial::StrumStringTime
        | PerformDial::StrumVariation => ResetStage::Strum,
        PerformDial::Humanize
        | PerformDial::ExpressionBalance
        | PerformDial::PhraseSwell
        | PerformDial::BeatAccent
        | PerformDial::EnsembleShared
        | PerformDial::PerformanceDelay => ResetStage::Expression,
        PerformDial::GrooveTiming | PerformDial::GrooveVelocity => ResetStage::Groove,
        PerformDial::Pitch(PitchDial::OctaveAbove) | PerformDial::Pitch(PitchDial::OctaveBelow) => {
            ResetStage::Octaves
        }
        PerformDial::Pitch(_) => ResetStage::Pitch,
    })
}

/// Turns the shape dial to `fraction`: [`ShapeParts::scaled`] decides the three, and this writes
/// them where the panel's own dials would.
pub fn with_shape(
    stack: &[NoteTransform],
    fraction: f32,
    seed: u64,
    line: bool,
) -> Vec<NoteTransform> {
    let parts = ShapeParts::of(stack);
    let next = parts.scaled(fraction, line);
    let mut out = with_dial(stack, PerformDial::Contour, next.contour, seed);
    if next.swell != parts.swell || next.accent != parts.accent {
        let mut settings = expression_settings(&out, seed);
        settings.swell = next.swell;
        settings.accent = next.accent;
        out = with_expression_settings(&out, settings);
    }
    out
}

/// Where the balance dial sits for a wander of `timing` and `velocity`: 0 all timing, 1 all
/// velocity, ½ both alike — and ½ when there is no wander to split.
pub fn wander_balance(timing: f32, velocity: f32) -> f32 {
    let (timing, velocity) = (timing.max(0.0), velocity.max(0.0));
    if timing == 0.0 && velocity == 0.0 {
        0.5
    } else if timing >= velocity {
        velocity / timing / 2.0
    } else {
        1.0 - timing / velocity / 2.0
    }
}

/// The timing and velocity wander a balance asks of a wander of `peak`: the larger axis keeps
/// the peak, which is what the humanise dial reads, so turning this never changes that dial.
pub fn split_wander(peak: f32, balance: f32) -> (f32, f32) {
    let balance = balance.clamp(0.0, 1.0);
    (
        peak * (2.0 * (1.0 - balance)).min(1.0),
        peak * (2.0 * balance).min(1.0),
    )
}

/// The grid a swing added by the panel delays, until its picker says otherwise.
///
/// Sixteenths for the reason the recipe's subdivision defaults there: it is what a groove is
/// written in and what most music is felt in.
pub const DEFAULT_SWING_GRID: Subdivision = Subdivision::Sixteenth;

impl PerformDial {
    /// The row's label. The part dials' own words, on purpose: one word, one meaning, whether
    /// the phrase was written or played.
    pub fn label(self) -> Key {
        match self {
            PerformDial::Pitch(dial) => dial.label(),
            PerformDial::ExpressionBalance => Key::PerformBalance,
            PerformDial::PhraseSwell => Key::PerformSwell,
            PerformDial::BeatAccent => Key::PerformAccent,
            PerformDial::EnsembleShared => Key::PerformShared,
            PerformDial::PerformanceDelay => Key::PerformDelay,
            PerformDial::GrooveTiming => Key::PerformGrooveTiming,
            PerformDial::GrooveVelocity => Key::PerformGrooveVelocity,
            PerformDial::StrumUpVelocity => Key::PerformStrumUpVelocity,
            PerformDial::StrumLowAccent => Key::PerformStrumLowAccent,
            PerformDial::StrumStringTime => Key::PerformStrumStringTime,
            PerformDial::StrumVariation => Key::PerformStrumVariation,
            PerformDial::GhostDensity => Key::PerformGhostDensity,
            PerformDial::GhostLength => Key::PerformGhostLength,
            PerformDial::GhostVariation => Key::PerformGhostVariation,
            PerformDial::Stroke => Key::PerformStroke,
            PerformDial::Mute => Key::PerformMute,
            PerformDial::Brush => Key::PerformBrush,
            PerformDial::Slide => Key::PerformSlide,
            PerformDial::Humanize => Key::PartHumanize,
            PerformDial::Swing => Key::PartSwing,
            PerformDial::Gate => Key::PartGate,
            PerformDial::Sustain => Key::PerformSustain,
            PerformDial::Contour => Key::PerformContour,
            PerformDial::Shape => Key::PerformShape,
            PerformDial::Voicing => Key::PerformVoicing,
            PerformDial::Articulate => Key::PerformArticulate,
            PerformDial::Pedal => Key::PerformPedal,
        }
    }
}

/// Where each transform stands in the panel's canonical order.
///
/// Swing before humanise is the audible one — the swing must find its offbeats before the
/// wander moves them — and the rest simply keeps insertion deterministic. A stack somebody
/// arranged another way is honoured as it stands; the rank only places a transform that is
/// *joining* the stack.
pub(super) fn rank(transform: &NoteTransform) -> usize {
    match transform {
        NoteTransform::Pitch { .. } => 12,
        NoteTransform::Octaves { .. } => 13,
        NoteTransform::ForDrumVoice { .. } => 9,
        NoteTransform::Swing { .. } => 0,
        // The lean sits between: deterministic feel before random feel, and after the swing for
        // the same reason the humanise is — a leaned note is off the grid the swing reads.
        NoteTransform::Lean { .. } => 9,
        // The pedal is the last note stage: it holds what the timing stages left, and stops
        // where the moved strike of the same key lands.
        NoteTransform::Humanize { .. } | NoteTransform::Expression { .. } => 10,
        NoteTransform::Sustain { .. } | NoteTransform::Pedal { .. } => 11,
        NoteTransform::Groove { .. } => 0,
        NoteTransform::Transpose { .. } => 1,
        NoteTransform::Gate { .. } => 2,
        // The score-reading stages read the written line, before anything adds or moves notes;
        // voicing last of them, since its melody lead splits the chord the others read.
        NoteTransform::Articulate { .. } | NoteTransform::Contour { .. } => 3,
        NoteTransform::Voicing { .. } => 4,
        NoteTransform::Brush { .. } | NoteTransform::Ghost { .. } => 5,
        NoteTransform::Slide { .. } => 6,
        NoteTransform::Mute { .. } => 7,
        NoteTransform::Stroke { .. } | NoteTransform::Strum { .. } => 8,
    }
}

/// `true` when `transform` is the one `dial` reads and writes.
fn answers_to(transform: &NoteTransform, dial: PerformDial) -> bool {
    matches!(
        (transform, dial),
        (NoteTransform::Humanize { .. }, PerformDial::Humanize)
            | (NoteTransform::Expression { .. }, PerformDial::Humanize)
            | (NoteTransform::Stroke { .. }, PerformDial::Stroke)
            | (NoteTransform::Strum { .. }, PerformDial::Stroke)
            | (NoteTransform::Mute { .. }, PerformDial::Mute)
            | (NoteTransform::Brush { .. }, PerformDial::Brush)
            | (NoteTransform::Ghost { .. }, PerformDial::Brush)
            | (NoteTransform::Slide { .. }, PerformDial::Slide)
            | (NoteTransform::Swing { .. }, PerformDial::Swing)
            | (NoteTransform::Gate { .. }, PerformDial::Gate)
            | (NoteTransform::Sustain { .. }, PerformDial::Sustain)
            | (NoteTransform::Contour { .. }, PerformDial::Contour)
            | (NoteTransform::Voicing { .. }, PerformDial::Voicing)
            | (NoteTransform::Articulate { .. }, PerformDial::Articulate)
            | (NoteTransform::Pedal { .. }, PerformDial::Pedal)
    )
}

/// Where a dial's bar stands, from 0 to 1, read off the stack.
///
/// A transform the stack does not hold reads as the dial's neutral end, which is what writing
/// that position back stores — the two directions have to agree or a slider would move on the
/// first paint.
pub fn dial_fraction(stack: &[NoteTransform], dial: PerformDial) -> f32 {
    match dial {
        PerformDial::Shape => ShapeParts::of(stack).peak(),
        PerformDial::Pitch(dial) => dial.fraction(stack),
        PerformDial::ExpressionBalance => {
            let settings = expression_settings(stack, 0);
            wander_balance(settings.timing, settings.velocity)
        }
        PerformDial::PhraseSwell => expression_settings(stack, 0).swell.clamp(0.0, 1.0),
        PerformDial::BeatAccent => {
            (expression_settings(stack, 0).accent.clamp(-1.0, 1.0) + 1.0) / 2.0
        }
        PerformDial::EnsembleShared => expression_settings(stack, 0).shared.clamp(0.0, 1.0),
        PerformDial::PerformanceDelay => {
            (expression_settings(stack, 0).delay_ms.clamp(-50.0, 50.0) + 50.0) / 100.0
        }
        PerformDial::GrooveTiming | PerformDial::GrooveVelocity => stack
            .iter()
            .find_map(|t| match t {
                NoteTransform::Groove {
                    timing, velocity, ..
                } => Some(
                    if dial == PerformDial::GrooveTiming {
                        *timing
                    } else {
                        *velocity
                    }
                    .clamp(0.0, 1.0),
                ),
                _ => None,
            })
            .unwrap_or(0.0),
        PerformDial::StrumUpVelocity => strum_settings(stack).up_velocity.clamp(0.0, 1.0),
        PerformDial::StrumLowAccent => strum_settings(stack).low_accent.clamp(0.0, 1.0),
        PerformDial::StrumStringTime => {
            strum_settings(stack).string_ms.clamp(0.0, MAX_STRING_MS) / MAX_STRING_MS
        }
        PerformDial::StrumVariation => strum_settings(stack).variation.clamp(0.0, 1.0),
        PerformDial::GhostDensity => ghost_settings(stack, 0).density.clamp(0.0, 1.0),
        PerformDial::GhostLength => {
            (ghost_settings(stack, 0).length_ms.clamp(1.0, 100.0) - 1.0) / 99.0
        }
        PerformDial::GhostVariation => ghost_settings(stack, 0).variation.clamp(0.0, 1.0),
        PerformDial::Stroke
        | PerformDial::Mute
        | PerformDial::Brush
        | PerformDial::Slide
        | PerformDial::Contour
        | PerformDial::Voicing
        | PerformDial::Articulate
        | PerformDial::Pedal => stack
            .iter()
            .find(|transform| answers_to(transform, dial))
            .map(|transform| match transform {
                NoteTransform::Stroke { spread_ms, .. } => spread_ms.clamp(0.0, 100.0) / 100.0,
                NoteTransform::Strum { settings } => settings.spread_ms.clamp(0.0, 100.0) / 100.0,
                NoteTransform::Ghost { settings } => (settings.velocity / 0.3).clamp(0.0, 1.0),
                NoteTransform::Mute { amount }
                | NoteTransform::Brush { amount }
                | NoteTransform::Slide { amount }
                | NoteTransform::Contour { amount }
                | NoteTransform::Voicing { amount }
                | NoteTransform::Articulate { amount }
                | NoteTransform::Pedal { amount } => amount.clamp(0.0, 1.0),
                _ => 0.0,
            })
            .unwrap_or(0.0),
        PerformDial::Humanize => stack
            .iter()
            .find_map(|transform| match transform {
                NoteTransform::Humanize { amount, .. } => Some(amount.clamp(0.0, 1.0)),
                NoteTransform::Expression { settings } => {
                    Some(settings.timing.max(settings.velocity).clamp(0.0, 1.0))
                }
                _ => None,
            })
            .unwrap_or(0.0),
        PerformDial::Swing => {
            let percent = swing_percent(stack);
            f32::from(percent - SWING_MIN) / f32::from(SWING_MAX - SWING_MIN)
        }
        PerformDial::Gate => stack
            .iter()
            .find_map(|transform| match transform {
                NoteTransform::Gate { amount } => Some(amount.clamp(GATE_MIN, 1.0)),
                _ => None,
            })
            .unwrap_or(1.0),
        PerformDial::Sustain => sustain_ticks(stack) as f32 / SUSTAIN_MAX_TICKS as f32,
    }
}

/// The ticks the stack's sustain holds every release on for; none when it holds no sustain.
pub fn sustain_ticks(stack: &[NoteTransform]) -> i64 {
    stack
        .iter()
        .find_map(|transform| match transform {
            NoteTransform::Sustain { ticks } => Some((*ticks).clamp(0, SUSTAIN_MAX_TICKS)),
            _ => None,
        })
        .unwrap_or(0)
}

/// The swing the stack plays, as a whole percent; straight when it holds none.
pub fn swing_percent(stack: &[NoteTransform]) -> u8 {
    stack
        .iter()
        .find_map(|transform| match transform {
            NoteTransform::Swing { percent, .. } => Some((*percent).clamp(SWING_MIN, SWING_MAX)),
            _ => None,
        })
        .unwrap_or(SWING_MIN)
}

/// The grid the stack's swing delays; the default when it holds none.
pub fn swing_grid(stack: &[NoteTransform]) -> Subdivision {
    stack
        .iter()
        .find_map(|transform| match transform {
            NoteTransform::Swing { subdivision, .. } => Some(*subdivision),
            _ => None,
        })
        .unwrap_or(DEFAULT_SWING_GRID)
}

/// The stack with `dial` moved to `fraction`, everything else exactly as it was.
///
/// A dial at its neutral end stores no transform at all rather than one that does nothing: the
/// file stays clean, and "this clip is performed" remains one empty-check rather than a walk.
/// Values are kept to whole percents so a drag settles instead of trembling, an existing
/// transform keeps its place in the stack — and its seed, and its grid — and a new one joins at
/// its [`rank`]. `seed` names the wander a *new* humanise draws from; the caller passes the
/// clip's id, so two clips carrying the same phrase still wobble apart.
pub fn with_dial(
    stack: &[NoteTransform],
    dial: PerformDial,
    fraction: f32,
    seed: u64,
) -> Vec<NoteTransform> {
    let fraction = (fraction.clamp(0.0, 1.0) * 100.0).round() / 100.0;
    if dial == PerformDial::Shape {
        return with_shape(stack, fraction, seed, true);
    }
    if let PerformDial::Pitch(dial) = dial {
        return dial.change(stack, fraction);
    }
    if matches!(
        dial,
        PerformDial::GrooveTiming | PerformDial::GrooveVelocity
    ) {
        let mut out = stack.to_vec();
        if let Some(NoteTransform::Groove {
            timing, velocity, ..
        }) = out
            .iter_mut()
            .find(|t| matches!(t, NoteTransform::Groove { .. }))
        {
            if dial == PerformDial::GrooveTiming {
                *timing = fraction;
            } else {
                *velocity = fraction;
            }
        }
        return out;
    }
    if matches!(
        dial,
        PerformDial::ExpressionBalance
            | PerformDial::PhraseSwell
            | PerformDial::BeatAccent
            | PerformDial::EnsembleShared
            | PerformDial::PerformanceDelay
    ) || (dial == PerformDial::Humanize
        && stack
            .iter()
            .any(|t| matches!(t, NoteTransform::Expression { .. })))
    {
        let mut settings = expression_settings(stack, seed);
        match dial {
            PerformDial::ExpressionBalance => {
                (settings.timing, settings.velocity) =
                    split_wander(settings.timing.max(settings.velocity), fraction);
            }
            PerformDial::PhraseSwell => settings.swell = fraction,
            PerformDial::BeatAccent => settings.accent = fraction * 2.0 - 1.0,
            PerformDial::EnsembleShared => settings.shared = fraction,
            PerformDial::PerformanceDelay => settings.delay_ms = fraction * 100.0 - 50.0,
            PerformDial::Humanize => {
                let peak = settings.timing.max(settings.velocity);
                if peak > 0.0 {
                    settings.timing *= fraction / peak;
                    settings.velocity *= fraction / peak;
                } else {
                    settings.timing = fraction;
                    settings.velocity = fraction;
                }
            }
            _ => unreachable!(),
        }
        return with_expression_settings(stack, settings);
    }
    if matches!(
        dial,
        PerformDial::Stroke
            | PerformDial::StrumUpVelocity
            | PerformDial::StrumLowAccent
            | PerformDial::StrumStringTime
            | PerformDial::StrumVariation
    ) {
        let mut settings = strum_settings(stack);
        match dial {
            PerformDial::Stroke => settings.spread_ms = (fraction * 100.0).round(),
            PerformDial::StrumUpVelocity => settings.up_velocity = fraction,
            PerformDial::StrumLowAccent => settings.low_accent = fraction,
            PerformDial::StrumStringTime => {
                settings.string_ms = (fraction * MAX_STRING_MS).round();
            }
            PerformDial::StrumVariation => settings.variation = fraction,
            _ => unreachable!(),
        }
        return with_strum_settings(stack, settings);
    }
    if matches!(
        dial,
        PerformDial::Brush
            | PerformDial::GhostDensity
            | PerformDial::GhostLength
            | PerformDial::GhostVariation
    ) {
        let mut settings = ghost_settings(stack, seed);
        match dial {
            PerformDial::Brush => settings.velocity = 0.3 * fraction,
            PerformDial::GhostDensity => settings.density = fraction,
            PerformDial::GhostLength => settings.length_ms = (1.0 + 99.0 * fraction).round(),
            PerformDial::GhostVariation => settings.variation = fraction,
            _ => unreachable!(),
        }
        return with_ghost_settings(stack, settings);
    }
    let replacement = match dial {
        PerformDial::Pitch(_) | PerformDial::Shape => unreachable!(),
        PerformDial::ExpressionBalance
        | PerformDial::PhraseSwell
        | PerformDial::BeatAccent
        | PerformDial::EnsembleShared
        | PerformDial::PerformanceDelay
        | PerformDial::GrooveTiming
        | PerformDial::GrooveVelocity => unreachable!(),
        PerformDial::Stroke
        | PerformDial::StrumUpVelocity
        | PerformDial::StrumLowAccent
        | PerformDial::StrumStringTime
        | PerformDial::StrumVariation => {
            unreachable!()
        }
        PerformDial::Brush
        | PerformDial::GhostDensity
        | PerformDial::GhostLength
        | PerformDial::GhostVariation => {
            unreachable!()
        }
        PerformDial::Mute => (fraction > 0.0).then_some(NoteTransform::Mute {
            amount: (fraction * 100.0).round() / 100.0,
        }),
        PerformDial::Slide => (fraction > 0.0).then_some(NoteTransform::Slide {
            amount: (fraction * 100.0).round() / 100.0,
        }),
        PerformDial::Contour => (fraction > 0.0).then_some(NoteTransform::Contour {
            amount: (fraction * 100.0).round() / 100.0,
        }),
        PerformDial::Voicing => (fraction > 0.0).then_some(NoteTransform::Voicing {
            amount: (fraction * 100.0).round() / 100.0,
        }),
        PerformDial::Articulate => (fraction > 0.0).then_some(NoteTransform::Articulate {
            amount: (fraction * 100.0).round() / 100.0,
        }),
        PerformDial::Pedal => (fraction > 0.0).then_some(NoteTransform::Pedal {
            amount: (fraction * 100.0).round() / 100.0,
        }),
        PerformDial::Humanize => {
            let amount = (fraction * 100.0).round() / 100.0;
            (amount > 0.0).then(|| NoteTransform::Humanize {
                amount,
                seed: stack
                    .iter()
                    .find_map(|transform| match transform {
                        NoteTransform::Humanize { seed, .. } => Some(*seed),
                        _ => None,
                    })
                    .unwrap_or(seed),
            })
        }
        PerformDial::Swing => {
            let range = f32::from(SWING_MAX - SWING_MIN);
            let percent = SWING_MIN + (fraction * range).round() as u8;
            (percent > SWING_MIN).then(|| NoteTransform::Swing {
                percent,
                subdivision: swing_grid(stack),
            })
        }
        PerformDial::Gate => {
            let amount = ((fraction.max(GATE_MIN)) * 100.0).round() / 100.0;
            (amount < 1.0).then_some(NoteTransform::Gate { amount })
        }
        PerformDial::Sustain => {
            let steps = SUSTAIN_MAX_TICKS / SUSTAIN_STEP_TICKS;
            let ticks = (fraction * steps as f32).round() as i64 * SUSTAIN_STEP_TICKS;
            (ticks > 0).then_some(NoteTransform::Sustain { ticks })
        }
    };

    let mut out = stack.to_vec();
    let held = out.iter().position(|transform| answers_to(transform, dial));
    match (held, replacement) {
        (Some(at), Some(transform)) => out[at] = transform,
        (Some(at), None) => {
            out.remove(at);
        }
        (None, Some(transform)) => {
            let at = out
                .iter()
                .position(|other| rank(other) > rank(&transform))
                .unwrap_or(out.len());
            out.insert(at, transform);
        }
        (None, None) => {}
    }
    out
}

/// The stack with its swing delaying `subdivision` instead.
///
/// Only an existing swing has a grid to change, so a stack without one comes back untouched —
/// the picker is only drawn beside a swing that is on.
pub fn with_swing_grid(stack: &[NoteTransform], subdivision: Subdivision) -> Vec<NoteTransform> {
    let mut out = stack.to_vec();
    for transform in &mut out {
        if let NoteTransform::Swing {
            subdivision: grid, ..
        } = transform
        {
            *grid = subdivision;
        }
    }
    out
}

/// Direction held by the stroke, defaulting to the lowest string first.
pub fn stroke_direction(stack: &[NoteTransform]) -> StrokeDirection {
    strum_settings(stack).direction
}

/// What a dial's value button reads, with the swing's straight end in words.
pub fn dial_text(stack: &[NoteTransform], dial: PerformDial, straight: &str) -> String {
    match dial {
        PerformDial::Pitch(dial) => dial.text(stack),
        PerformDial::BeatAccent => format!("{:+.0}%", expression_settings(stack, 0).accent * 100.0),
        PerformDial::PerformanceDelay => {
            format!("{:+.0} ms", expression_settings(stack, 0).delay_ms)
        }
        PerformDial::ExpressionBalance => {
            let settings = expression_settings(stack, 0);
            format!(
                "{:.0}% / {:.0}%",
                settings.timing * 100.0,
                settings.velocity * 100.0
            )
        }
        PerformDial::PhraseSwell
        | PerformDial::EnsembleShared
        | PerformDial::GrooveTiming
        | PerformDial::GrooveVelocity => format!("{:.0}%", dial_fraction(stack, dial) * 100.0),
        PerformDial::StrumUpVelocity
        | PerformDial::StrumLowAccent
        | PerformDial::StrumVariation => {
            format!("{:.0}%", dial_fraction(stack, dial) * 100.0)
        }
        PerformDial::StrumStringTime => format!("{:.0} ms", strum_settings(stack).string_ms),
        PerformDial::GhostLength => format!("{:.0} ms", ghost_settings(stack, 0).length_ms),
        PerformDial::GhostDensity | PerformDial::GhostVariation => {
            format!("{:.0}%", dial_fraction(stack, dial) * 100.0)
        }
        PerformDial::Stroke => format!("{:.0} ms", dial_fraction(stack, dial) * 100.0),
        PerformDial::Mute
        | PerformDial::Brush
        | PerformDial::Slide
        | PerformDial::Contour
        | PerformDial::Shape
        | PerformDial::Voicing
        | PerformDial::Articulate
        | PerformDial::Pedal => format!("{:.0}%", dial_fraction(stack, dial) * 100.0),
        PerformDial::Humanize => format!("{:.0}%", dial_fraction(stack, dial) * 100.0),
        PerformDial::Swing => match swing_percent(stack) {
            SWING_MIN => straight.to_string(),
            percent => format!("{percent}%"),
        },
        PerformDial::Gate => format!("{:.0}%", dial_fraction(stack, dial) * 100.0),
        PerformDial::Sustain => sustain_text(sustain_ticks(stack)),
    }
}

/// A hold in quarter-note beats, the unit a pedal is felt in: `+1.5 ♩`, and `0` for none.
fn sustain_text(ticks: i64) -> String {
    if ticks <= 0 {
        return "0".to_string();
    }
    let beats = ticks as f64 / Ticks::QUARTER.raw() as f64;
    let text = format!("{beats:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("+{text} ♩")
}

/// A stable element key per dial, so gpui tells the sliders apart.
pub(super) fn dial_element_key(dial: PerformDial) -> usize {
    match dial {
        PerformDial::Pitch(dial) => 20 + dial as usize,
        PerformDial::ExpressionBalance => 12,
        PerformDial::PhraseSwell => 14,
        PerformDial::BeatAccent => 15,
        PerformDial::EnsembleShared => 16,
        PerformDial::PerformanceDelay => 17,
        PerformDial::GrooveTiming => 18,
        PerformDial::GrooveVelocity => 19,
        PerformDial::StrumUpVelocity => 10,
        PerformDial::StrumLowAccent => 11,
        PerformDial::StrumStringTime => 41,
        PerformDial::StrumVariation => 42,
        PerformDial::GhostDensity => 7,
        PerformDial::GhostLength => 8,
        PerformDial::GhostVariation => 9,
        PerformDial::Stroke => 3,
        PerformDial::Mute => 4,
        PerformDial::Brush => 5,
        PerformDial::Slide => 6,
        PerformDial::Swing => 0,
        PerformDial::Humanize => 1,
        PerformDial::Gate => 2,
        PerformDial::Sustain => 40,
        PerformDial::Contour => 43,
        PerformDial::Shape => 47,
        PerformDial::Voicing => 44,
        PerformDial::Articulate => 45,
        PerformDial::Pedal => 46,
    }
}

/// Reads configurable ghosts or the equivalent settings of an older brush.
pub fn ghost_settings(stack: &[NoteTransform], seed: u64) -> GhostNotes {
    stack
        .iter()
        .find_map(|transform| match transform {
            NoteTransform::Ghost { settings } => Some(settings.clone()),
            NoteTransform::Brush { amount } => Some(GhostNotes {
                density: 1.0,
                velocity: 0.3 * amount,
                pattern: GhostPattern::Sixteenths,
                preserve_rests: false,
                seed,
                ..GhostNotes::default()
            }),
            _ => None,
        })
        .unwrap_or(GhostNotes {
            seed,
            ..GhostNotes::default()
        })
}

/// Replaces the ghost stage in place, preserving every unrelated transform.
pub fn with_ghost_settings(stack: &[NoteTransform], settings: GhostNotes) -> Vec<NoteTransform> {
    let mut out = stack.to_vec();
    let stage = NoteTransform::Ghost { settings };
    if let Some(at) = out
        .iter()
        .position(|t| matches!(t, NoteTransform::Ghost { .. } | NoteTransform::Brush { .. }))
    {
        out[at] = stage;
    } else {
        let at = out
            .iter()
            .position(|t| rank(t) > rank(&stage))
            .unwrap_or(out.len());
        out.insert(at, stage);
    }
    out
}
pub(crate) fn expression_settings(stack: &[NoteTransform], seed: u64) -> Expression {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::Expression { settings } => Some(settings.clone()),
            NoteTransform::Humanize { amount, seed } => Some(Expression {
                timing: *amount,
                velocity: *amount,
                seed: *seed,
                ..Expression::default()
            }),
            _ => None,
        })
        .unwrap_or(Expression {
            seed,
            ..Expression::default()
        })
}

pub(crate) fn with_expression_settings(
    stack: &[NoteTransform],
    settings: Expression,
) -> Vec<NoteTransform> {
    let mut out = stack.to_vec();
    let stage = NoteTransform::Expression { settings };
    if let Some(at) = out.iter().position(|t| {
        matches!(
            t,
            NoteTransform::Expression { .. } | NoteTransform::Humanize { .. }
        )
    }) {
        out[at] = stage;
    } else {
        let at = out
            .iter()
            .position(|t| rank(t) > rank(&stage))
            .unwrap_or(out.len());
        out.insert(at, stage);
    }
    out
}

/// Reads a configurable strum or an older attack-clock stroke.
pub(crate) fn strum_settings(stack: &[NoteTransform]) -> Strum {
    stack
        .iter()
        .find_map(|t| match t {
            NoteTransform::Strum { settings } => Some(settings.clone()),
            NoteTransform::Stroke {
                spread_ms,
                direction,
            } => Some(Strum {
                spread_ms: *spread_ms,
                direction: *direction,
                clock: StrumClock::Attacks,
                ..Strum::default()
            }),
            _ => None,
        })
        .unwrap_or_default()
}

/// Replaces a strumming stage in its original stack position.
pub(crate) fn with_strum_settings(stack: &[NoteTransform], settings: Strum) -> Vec<NoteTransform> {
    let mut out = stack.to_vec();
    let stage = NoteTransform::Strum { settings };
    let at = out.iter().position(|t| {
        matches!(
            t,
            NoteTransform::Strum { .. } | NoteTransform::Stroke { .. }
        )
    });
    if let Some(at) = at {
        out[at] = stage;
    } else {
        let at = out
            .iter()
            .position(|t| rank(t) > rank(&stage))
            .unwrap_or(out.len());
        out.insert(at, stage);
    }
    out
}

/// One parameter of a derived pitch contour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PitchDial {
    /// Scoop depth.
    Scoop,
    /// Scoop duration.
    ScoopTime,
    /// Vibrato depth.
    Vibrato,
    /// Vibrato rate.
    VibratoRate,
    /// Vibrato onset delay.
    VibratoDelay,
    /// Fall depth.
    Fall,
    /// Fall duration.
    FallTime,
    /// Connection duration on each side of the note boundary.
    Glide,
    /// Delayed modulation wheel depth.
    Modulation,
    /// Long-note volume contour depth.
    VolumeSwell,
    /// Upper octave relative velocity.
    OctaveAbove,
    /// Lower octave relative velocity.
    OctaveBelow,
    /// How far soft playing darkens the sound.
    Brightness,
    /// How unevenly the vibrato is played.
    VibratoVariation,
    /// How far each note's intonation leans off equal temperament.
    Intonation,
}

impl PitchDial {
    pub(crate) fn label(self) -> Key {
        match self {
            Self::Scoop => Key::PerformPitchScoop,
            Self::ScoopTime => Key::PerformPitchScoopTime,
            Self::Vibrato => Key::PerformPitchVibrato,
            Self::VibratoRate => Key::PerformPitchRate,
            Self::VibratoDelay => Key::PerformPitchDelay,
            Self::Fall => Key::PerformPitchFall,
            Self::FallTime => Key::PerformPitchFallTime,
            Self::Glide => Key::PerformPitchGlide,
            Self::Modulation => Key::PerformModulation,
            Self::VolumeSwell => Key::PerformVolumeSwell,
            Self::OctaveAbove => Key::PerformOctaveAbove,
            Self::OctaveBelow => Key::PerformOctaveBelow,
            Self::Brightness => Key::PerformBrightness,
            Self::VibratoVariation => Key::PerformVibratoVariation,
            Self::Intonation => Key::PerformIntonation,
        }
    }
    fn range(self) -> (f32, f32) {
        match self {
            Self::Scoop => (0.0, 4.0),
            Self::ScoopTime => (10.0, 300.0),
            Self::Vibrato => (0.0, 1.0),
            Self::VibratoRate => (2.0, 9.0),
            Self::VibratoDelay => (0.0, 1000.0),
            Self::Fall => (0.0, 12.0),
            Self::FallTime => (10.0, 500.0),
            Self::Glide => (0.0, 250.0),
            Self::Modulation
            | Self::VolumeSwell
            | Self::OctaveAbove
            | Self::OctaveBelow
            | Self::Brightness
            | Self::VibratoVariation
            | Self::Intonation => (0.0, 1.0),
        }
    }
    fn value(self, settings: &PitchPerformance) -> f32 {
        match self {
            Self::Scoop => settings.scoop,
            Self::ScoopTime => settings.scoop_ms,
            Self::Vibrato => settings.vibrato,
            Self::VibratoRate => settings.vibrato_hz,
            Self::VibratoDelay => settings.vibrato_delay_ms,
            Self::Fall => settings.fall,
            Self::FallTime => settings.fall_ms,
            Self::Glide => settings.glide_ms,
            Self::Modulation => settings.modulation,
            Self::VolumeSwell => settings.volume_swell,
            Self::Brightness => settings.brightness,
            Self::VibratoVariation => settings.vibrato_variation,
            Self::Intonation => settings.intonation,
            Self::OctaveAbove | Self::OctaveBelow => 0.0,
        }
    }
    pub(crate) fn fraction(self, stack: &[NoteTransform]) -> f32 {
        if matches!(self, Self::OctaveAbove | Self::OctaveBelow) {
            return stack
                .iter()
                .find_map(|stage| match stage {
                    NoteTransform::Octaves { above, below } => Some(if self == Self::OctaveAbove {
                        *above
                    } else {
                        *below
                    }),
                    _ => None,
                })
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
        }
        let (min, max) = self.range();
        (self.value(&pitch_settings(stack)).clamp(min, max) - min) / (max - min)
    }
    pub(crate) fn text(self, stack: &[NoteTransform]) -> String {
        if matches!(
            self,
            Self::Modulation
                | Self::VolumeSwell
                | Self::OctaveAbove
                | Self::OctaveBelow
                | Self::Brightness
                | Self::VibratoVariation
                | Self::Intonation
        ) {
            return format!("{:.0}%", self.fraction(stack) * 100.0);
        }
        let value = self.value(&pitch_settings(stack));
        match self {
            Self::Scoop | Self::Vibrato | Self::Fall => format!("{value:.2} st"),
            Self::VibratoRate => format!("{value:.1} Hz"),
            _ => format!("{value:.0} ms"),
        }
    }
    pub(crate) fn change(self, stack: &[NoteTransform], fraction: f32) -> Vec<NoteTransform> {
        if matches!(self, Self::OctaveAbove | Self::OctaveBelow) {
            let mut out = stack.to_vec();
            let index = out
                .iter()
                .position(|t| matches!(t, NoteTransform::Octaves { .. }));
            let index = index.unwrap_or_else(|| {
                out.push(NoteTransform::Octaves {
                    above: 0.0,
                    below: 0.0,
                });
                out.len() - 1
            });
            if let NoteTransform::Octaves { above, below } = &mut out[index] {
                *if self == Self::OctaveAbove {
                    above
                } else {
                    below
                } = fraction.clamp(0.0, 1.0);
            }
            return out;
        }
        let mut settings = pitch_settings(stack);
        let (min, max) = self.range();
        let value = min + (max - min) * fraction.clamp(0.0, 1.0);
        match self {
            Self::Scoop => settings.scoop = value,
            Self::ScoopTime => settings.scoop_ms = value,
            Self::Vibrato => settings.vibrato = value,
            Self::VibratoRate => settings.vibrato_hz = value,
            Self::VibratoDelay => settings.vibrato_delay_ms = value,
            Self::Fall => settings.fall = value,
            Self::FallTime => settings.fall_ms = value,
            Self::Glide => settings.glide_ms = value,
            Self::Modulation => settings.modulation = value,
            Self::VolumeSwell => settings.volume_swell = value,
            Self::Brightness => settings.brightness = value,
            Self::VibratoVariation => settings.vibrato_variation = value,
            Self::Intonation => settings.intonation = value,
            Self::OctaveAbove | Self::OctaveBelow => unreachable!(),
        }
        with_pitch_settings(stack, settings)
    }
}

pub(crate) fn with_pitch_settings(
    stack: &[NoteTransform],
    settings: PitchPerformance,
) -> Vec<NoteTransform> {
    let mut out = stack.to_vec();
    if let Some(stage) = out
        .iter_mut()
        .find(|t| matches!(t, NoteTransform::Pitch { .. }))
    {
        *stage = NoteTransform::Pitch { settings };
    } else {
        out.push(NoteTransform::Pitch { settings });
    }
    out
}

pub(crate) fn pitch_settings(stack: &[NoteTransform]) -> PitchPerformance {
    stack
        .iter()
        .find_map(|t| {
            if let NoteTransform::Pitch { settings } = t {
                Some(settings.clone())
            } else {
                None
            }
        })
        .unwrap_or_default()
}

pub(super) const PITCH_DIALS: [PitchDial; 15] = [
    PitchDial::Scoop,
    PitchDial::ScoopTime,
    PitchDial::Vibrato,
    PitchDial::VibratoRate,
    PitchDial::VibratoDelay,
    PitchDial::VibratoVariation,
    PitchDial::Intonation,
    PitchDial::Fall,
    PitchDial::FallTime,
    PitchDial::Glide,
    PitchDial::Modulation,
    PitchDial::VolumeSwell,
    PitchDial::Brightness,
    PitchDial::OctaveAbove,
    PitchDial::OctaveBelow,
];

/// Use a phrase swell for unpitched instruments when starting a new shape.
pub(crate) fn adjusted_stack(
    stack: &[NoteTransform],
    dial: PerformDial,
    fraction: f32,
    clip: ClipId,
    family: PresetFamily,
) -> Vec<NoteTransform> {
    if dial == PerformDial::Shape {
        with_shape(
            stack,
            fraction,
            clip.0,
            stage_suits(family, ResetStage::Contour),
        )
    } else {
        with_dial(stack, dial, fraction, clip.0)
    }
}

pub(super) fn direction_label(direction: StrokeDirection) -> Key {
    match direction {
        StrokeDirection::LowToHigh => Key::PerformLowToHigh,
        StrokeDirection::HighToLow => Key::PerformHighToLow,
        StrokeDirection::Alternate => Key::PerformAlternate,
    }
}

pub(super) fn with_direction(
    stack: &[NoteTransform],
    direction: StrokeDirection,
) -> Vec<NoteTransform> {
    let mut settings = strum_settings(stack);
    settings.direction = direction;
    with_strum_settings(stack, settings)
}

pub(super) const GHOST_PATTERNS: [GhostPattern; 4] = [
    GhostPattern::Sixteenths,
    GhostPattern::Offbeats,
    GhostPattern::Pickup,
    GhostPattern::Repeating,
];

pub(super) fn ghost_pattern_key(pattern: GhostPattern) -> Key {
    match pattern {
        GhostPattern::Sixteenths => Key::PerformGhostSixteenths,
        GhostPattern::Offbeats => Key::PerformGhostOffbeats,
        GhostPattern::Pickup => Key::PerformGhostPickup,
        GhostPattern::Repeating => Key::PerformGhostRepeating,
    }
}

pub(super) fn ghost_pitches(clip: Option<&MidiClip>) -> std::collections::BTreeSet<u8> {
    clip.into_iter()
        .flat_map(|clip| clip.notes.iter().map(|note| note.pitch))
        .collect()
}

pub(super) fn groove_reference(stack: &[NoteTransform]) -> Option<&str> {
    stack.iter().find_map(|stage| match stage {
        NoteTransform::Groove { template, .. } => Some(template.name.as_str()),
        _ => None,
    })
}

pub(super) fn groove_sources(
    project: &Project,
    target: ClipId,
) -> impl Iterator<Item = (ClipId, String)> + '_ {
    project.tracks.iter().flat_map(move |track| {
        track
            .kind
            .note_clips()
            .into_iter()
            .flatten()
            .filter(move |source| source.id != target)
            .map(move |source| (source.id, format!("{} / {}", track.name, source.name)))
    })
}

pub(super) const STRUM_CLOCKS: [StrumClock; 3] = [
    StrumClock::Attacks,
    StrumClock::Eighths,
    StrumClock::Sixteenths,
];
pub(super) const UPSTROKE_COUNTS: [u8; 5] = [0, 1, 2, 3, 4];
pub(super) const ENSEMBLE_GROUPS: std::ops::RangeInclusive<u64> = 1..=4;
pub(super) fn clock_key(clock: StrumClock) -> Key {
    match clock {
        StrumClock::Attacks => Key::PerformStrumAttacks,
        StrumClock::Eighths => Key::PerformStrumEighths,
        StrumClock::Sixteenths => Key::PerformStrumSixteenths,
    }
}

pub(super) fn upstroke_label(count: u8, lang: auris_i18n::Language) -> String {
    if count == 0 {
        Key::PerformStrumAllNotes.get(lang).to_owned()
    } else {
        count.to_string()
    }
}
