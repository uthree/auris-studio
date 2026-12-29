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
    /// Loudness of quiet ghost notes inserted on silent grid positions.
    GhostLevel,
    /// Probability of adding a ghost at an eligible grid position.
    GhostDensity,
    /// Length of each inserted ghost note.
    GhostLength,
    /// Variation between repetitions of a ghost pattern.
    GhostVariation,
    /// How far timing and velocity wander. Zero is the text as written, and is stored as no
    /// transform at all.
    Humanize,
    /// Where the offbeat lands. Fifty is straight, and is stored as no transform at all.
    Swing,
    /// How much of each note's length is held. Whole is as written, and is stored as no
    /// transform at all.
    Gate,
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
    /// How much of the gap to the next onset is filled.
    Legato,
}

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
/// turned off.
pub fn offers_dial(family: PresetFamily, stack: &[NoteTransform], dial: PerformDial) -> bool {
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
        PerformDial::Legato => ResetStage::Legato,
        PerformDial::Articulate | PerformDial::Contour | PerformDial::Voicing => {
            ResetStage::Interpretation
        }
        PerformDial::Shape => ResetStage::Expression,
        PerformDial::GhostLevel
        | PerformDial::GhostDensity
        | PerformDial::GhostLength
        | PerformDial::GhostVariation => ResetStage::Ghost,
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
            PerformDial::StrumUpVelocity => Key::PerformStrumUpVelocity,
            PerformDial::StrumLowAccent => Key::PerformStrumLowAccent,
            PerformDial::StrumStringTime => Key::PerformStrumStringTime,
            PerformDial::StrumVariation => Key::PerformStrumVariation,
            PerformDial::GhostDensity => Key::PerformGhostDensity,
            PerformDial::GhostLength => Key::PerformGhostLength,
            PerformDial::GhostVariation => Key::PerformGhostVariation,
            PerformDial::Stroke => Key::PerformStroke,
            PerformDial::GhostLevel => Key::PerformBrush,
            PerformDial::Humanize => Key::PartHumanize,
            PerformDial::Swing => Key::PartSwing,
            PerformDial::Gate => Key::PartGate,
            PerformDial::Contour => Key::PerformContour,
            PerformDial::Shape => Key::PerformShape,
            PerformDial::Voicing => Key::PerformVoicing,
            PerformDial::Articulate => Key::PerformArticulate,
            PerformDial::Legato => Key::PerformLegato,
        }
    }
}

/// Where each transform stands in the panel's canonical order.
///
/// Swing before expression is the audible one — the swing must find its offbeats before the
/// wander moves them — and the rest simply keeps insertion deterministic. A stack somebody
/// arranged another way is honoured as it stands; the rank only places a transform that is
/// *joining* the stack.
pub(super) fn rank(transform: &NoteTransform) -> usize {
    match transform {
        NoteTransform::Harmonize { .. } => 0,
        NoteTransform::Arpeggiate { .. } => 1,
        NoteTransform::NoteRepeat { .. } => 2,
        NoteTransform::Swing { .. } => 3,
        NoteTransform::Gate { .. } => 4,
        NoteTransform::Interpretation { .. } => 5,
        NoteTransform::Dynamics { .. } => 6,
        NoteTransform::Ghost { .. } => 7,
        NoteTransform::Strum { .. } => 8,
        NoteTransform::ForDrumVoice { .. } => 9,
        NoteTransform::Expression { .. } => 10,
        NoteTransform::Legato { .. } => 11,
        NoteTransform::Pitch { .. } => 12,
    }
}

fn interpretation_settings(stack: &[NoteTransform]) -> Interpretation {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::Interpretation { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn with_interpretation_settings(
    stack: &[NoteTransform],
    settings: Interpretation,
) -> Vec<NoteTransform> {
    let mut out = stack.to_vec();
    let held = out
        .iter()
        .position(|t| matches!(t, NoteTransform::Interpretation { .. }));
    let replacement = settings
        .is_active()
        .then_some(NoteTransform::Interpretation { settings });
    match (held, replacement) {
        (Some(at), Some(stage)) => out[at] = stage,
        (Some(at), None) => {
            out.remove(at);
        }
        (None, Some(stage)) => {
            let at = out
                .iter()
                .position(|other| rank(other) > rank(&stage))
                .unwrap_or(out.len());
            out.insert(at, stage);
        }
        (None, None) => {}
    }
    out
}

/// `true` when `transform` is the one `dial` reads and writes.
fn answers_to(transform: &NoteTransform, dial: PerformDial) -> bool {
    matches!(
        (transform, dial),
        (NoteTransform::Expression { .. }, PerformDial::Humanize)
            | (NoteTransform::Strum { .. }, PerformDial::Stroke)
            | (NoteTransform::Ghost { .. }, PerformDial::GhostLevel)
            | (NoteTransform::Swing { .. }, PerformDial::Swing)
            | (NoteTransform::Gate { .. }, PerformDial::Gate)
            | (NoteTransform::Interpretation { .. }, PerformDial::Contour)
            | (NoteTransform::Interpretation { .. }, PerformDial::Voicing)
            | (
                NoteTransform::Interpretation { .. },
                PerformDial::Articulate
            )
            | (NoteTransform::Legato { .. }, PerformDial::Legato)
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
        PerformDial::Contour => interpretation_settings(stack).contour.clamp(0.0, 1.0),
        PerformDial::Voicing => interpretation_settings(stack).voicing.clamp(0.0, 1.0),
        PerformDial::Articulate => interpretation_settings(stack).articulate.clamp(0.0, 1.0),
        PerformDial::Stroke | PerformDial::GhostLevel | PerformDial::Legato => stack
            .iter()
            .find(|transform| answers_to(transform, dial))
            .map(|transform| match transform {
                NoteTransform::Strum { settings } => settings.spread_ms.clamp(0.0, 100.0) / 100.0,
                NoteTransform::Ghost { settings } => (settings.velocity / 0.3).clamp(0.0, 1.0),
                NoteTransform::Legato { amount } => amount.clamp(0.0, 1.0),
                _ => 0.0,
            })
            .unwrap_or(0.0),
        PerformDial::Humanize => stack
            .iter()
            .find_map(|transform| match transform {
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
    }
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
        PerformDial::Contour | PerformDial::Voicing | PerformDial::Articulate
    ) {
        let mut settings = interpretation_settings(stack);
        match dial {
            PerformDial::Contour => settings.contour = fraction,
            PerformDial::Voicing => settings.voicing = fraction,
            PerformDial::Articulate => settings.articulate = fraction,
            _ => unreachable!(),
        }
        return with_interpretation_settings(stack, settings);
    }
    if matches!(
        dial,
        PerformDial::Humanize
            | PerformDial::ExpressionBalance
            | PerformDial::PhraseSwell
            | PerformDial::BeatAccent
            | PerformDial::EnsembleShared
            | PerformDial::PerformanceDelay
    ) {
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
        if settings
            == (Expression {
                seed: settings.seed,
                ..Expression::default()
            })
        {
            let mut out = stack.to_vec();
            if let Some(index) = out
                .iter()
                .position(|t| matches!(t, NoteTransform::Expression { .. }))
            {
                out.remove(index);
            }
            return out;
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
        PerformDial::GhostLevel
            | PerformDial::GhostDensity
            | PerformDial::GhostLength
            | PerformDial::GhostVariation
    ) {
        let mut settings = ghost_settings(stack, seed);
        match dial {
            PerformDial::GhostLevel => settings.velocity = 0.3 * fraction,
            PerformDial::GhostDensity => settings.density = fraction,
            PerformDial::GhostLength => settings.length_ms = (1.0 + 99.0 * fraction).round(),
            PerformDial::GhostVariation => settings.variation = fraction,
            _ => unreachable!(),
        }
        return with_ghost_settings(stack, settings);
    }
    let replacement = match dial {
        PerformDial::Pitch(_)
        | PerformDial::Shape
        | PerformDial::Contour
        | PerformDial::Voicing
        | PerformDial::Articulate
        | PerformDial::Humanize
        | PerformDial::ExpressionBalance
        | PerformDial::PhraseSwell
        | PerformDial::BeatAccent
        | PerformDial::EnsembleShared
        | PerformDial::PerformanceDelay
        | PerformDial::Stroke
        | PerformDial::StrumUpVelocity
        | PerformDial::StrumLowAccent
        | PerformDial::StrumStringTime
        | PerformDial::StrumVariation
        | PerformDial::GhostLevel
        | PerformDial::GhostDensity
        | PerformDial::GhostLength
        | PerformDial::GhostVariation => unreachable!(),
        PerformDial::Legato => {
            (fraction > 0.0).then_some(NoteTransform::Legato { amount: fraction })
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
            break;
        }
    }
    out
}

/// Direction held by the stroke, defaulting to the lowest string first.
pub fn stroke_direction(stack: &[NoteTransform]) -> StrokeDirection {
    strum_settings(stack).direction
}

pub(super) fn direction_label(direction: StrokeDirection) -> Key {
    match direction {
        StrokeDirection::LowToHigh => Key::PerformLowToHigh,
        StrokeDirection::HighToLow => Key::PerformHighToLow,
        StrokeDirection::Alternate => Key::PerformAlternate,
    }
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
        PerformDial::PhraseSwell | PerformDial::EnsembleShared => {
            format!("{:.0}%", dial_fraction(stack, dial) * 100.0)
        }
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
        PerformDial::GhostLevel
        | PerformDial::Contour
        | PerformDial::Shape
        | PerformDial::Voicing
        | PerformDial::Articulate
        | PerformDial::Legato => format!("{:.0}%", dial_fraction(stack, dial) * 100.0),
        PerformDial::Humanize => format!("{:.0}%", dial_fraction(stack, dial) * 100.0),
        PerformDial::Swing => match swing_percent(stack) {
            SWING_MIN => straight.to_string(),
            percent => format!("{percent}%"),
        },
        PerformDial::Gate => format!("{:.0}%", dial_fraction(stack, dial) * 100.0),
    }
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
        PerformDial::StrumUpVelocity => 10,
        PerformDial::StrumLowAccent => 11,
        PerformDial::StrumStringTime => 41,
        PerformDial::StrumVariation => 42,
        PerformDial::GhostDensity => 7,
        PerformDial::GhostLength => 8,
        PerformDial::GhostVariation => 9,
        PerformDial::Stroke => 3,
        PerformDial::GhostLevel => 5,
        PerformDial::Swing => 0,
        PerformDial::Humanize => 1,
        PerformDial::Gate => 2,
        PerformDial::Contour => 43,
        PerformDial::Shape => 47,
        PerformDial::Voicing => 44,
        PerformDial::Articulate => 45,
        PerformDial::Legato => 46,
    }
}

/// Reads configurable ghost notes.
pub fn ghost_settings(stack: &[NoteTransform], seed: u64) -> GhostNotes {
    stack
        .iter()
        .find_map(|transform| match transform {
            NoteTransform::Ghost { settings } => Some(settings.clone()),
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
        .position(|t| matches!(t, NoteTransform::Ghost { .. }))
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
    if let Some(at) = out
        .iter()
        .position(|t| matches!(t, NoteTransform::Expression { .. }))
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

/// Reads a configurable strum stage.
pub(crate) fn strum_settings(stack: &[NoteTransform]) -> Strum {
    stack
        .iter()
        .find_map(|t| match t {
            NoteTransform::Strum { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// Replaces a strumming stage in its original stack position.
pub(crate) fn with_strum_settings(stack: &[NoteTransform], settings: Strum) -> Vec<NoteTransform> {
    let mut out = stack.to_vec();
    let stage = NoteTransform::Strum { settings };
    let at = out
        .iter()
        .position(|t| matches!(t, NoteTransform::Strum { .. }));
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
            Self::Brightness | Self::VibratoVariation | Self::Intonation => (0.0, 1.0),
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
            Self::Brightness => settings.brightness,
            Self::VibratoVariation => settings.vibrato_variation,
            Self::Intonation => settings.intonation,
        }
    }
    pub(crate) fn fraction(self, stack: &[NoteTransform]) -> f32 {
        let (min, max) = self.range();
        (self.value(&pitch_settings(stack)).clamp(min, max) - min) / (max - min)
    }
    pub(crate) fn text(self, stack: &[NoteTransform]) -> String {
        if matches!(
            self,
            Self::Brightness | Self::VibratoVariation | Self::Intonation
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
            Self::Brightness => settings.brightness = value,
            Self::VibratoVariation => settings.vibrato_variation = value,
            Self::Intonation => settings.intonation = value,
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

pub(super) const PITCH_DIALS: [PitchDial; 11] = [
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
    PitchDial::Brightness,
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
            stage_suits(family, ResetStage::Interpretation),
        )
    } else {
        with_dial(stack, dial, fraction, clip.0)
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
