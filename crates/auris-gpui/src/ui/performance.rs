//! The dials on any clip's performance: a non-destructive transform stack.
//!
//! The section sits under the part dials in the inspector and is offered for *every* MIDI clip,
//! because the stack is not the composer's: a phrase played by hand takes a humanise or a swing
//! exactly as a written one does. Everything here that decides something is a free function over
//! a `&[NoteTransform]`, for the reason given in [`crate::ui::context_menu`]; the `impl AurisApp`
//! block draws the rows and hangs the gestures off them.
//!
//! The panel is deliberately narrower than the model. A stack can hold any transforms in any
//! order — the session and a file both honour that — but the panel offers one of each, kept in
//! the order that reads musically: swing before humanise, so the swing still finds its offbeats
//! on the grid before the wander moves them off it. A transpose set some other way survives
//! everything this panel does, and so does the lean the composer installs on a generated part;
//! neither has a dial here yet.

use auris_i18n::Key;
use auris_session::live_agent::performance::{ResetStage, ShapeParts};
use auris_session::performance_presets::stage_suits;
use auris_session::prelude::*;

use gpui::{AnyElement, IntoElement, MouseDownEvent, Pixels, Point, div, prelude::*};

use crate::app::{AurisApp, Drag};
use crate::ui::context_menu::{ContextMenu, MenuCommand, subdivision_key};
use crate::ui::expression::{expression_settings, with_expression_settings};
use crate::ui::strum::{strum_settings, with_strum_settings};
use crate::ui::widgets::{
    ButtonStyle, SLIDER_PERCENT_STEP, SliderFill, SliderKeyboardEvent, button, disclosure,
    value_slider,
};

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
    Pitch(crate::ui::pitch_performance::PitchDial),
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
    /// How far each release is carried towards the next change of the clip's own harmony.
    Pedal,
}

fn perform_keyboard_step(dial: PerformDial) -> f32 {
    match dial {
        PerformDial::Swing => 1.0 / f32::from(SWING_MAX - SWING_MIN),
        _ => SLIDER_PERCENT_STEP,
    }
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
        PerformDial::Pedal => ResetStage::Pedal,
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
            PerformDial::Pedal => Key::PerformPedal,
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
        NoteTransform::Swing { .. } => 0,
        NoteTransform::Gate { .. } => 1,
        NoteTransform::Interpretation { .. } => 2,
        NoteTransform::Ghost { .. } => 3,
        NoteTransform::Strum { .. } => 4,
        NoteTransform::ForDrumVoice { .. } => 5,
        NoteTransform::Expression { .. } => 6,
        NoteTransform::Pedal { .. } => 7,
        NoteTransform::Pitch { .. } => 8,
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
        PerformDial::Stroke | PerformDial::GhostLevel | PerformDial::Pedal => stack
            .iter()
            .find(|transform| answers_to(transform, dial))
            .map(|transform| match transform {
                NoteTransform::Strum { settings } => settings.spread_ms.clamp(0.0, 100.0) / 100.0,
                NoteTransform::Ghost { settings } => (settings.velocity / 0.3).clamp(0.0, 1.0),
                NoteTransform::Pedal { amount } => amount.clamp(0.0, 1.0),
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
            out.retain(|t| !matches!(t, NoteTransform::Expression { .. }));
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
        PerformDial::Pedal => (fraction > 0.0).then_some(NoteTransform::Pedal { amount: fraction }),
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
        }
    }
    out
}

/// Direction held by the stroke, defaulting to the lowest string first.
pub fn stroke_direction(stack: &[NoteTransform]) -> StrokeDirection {
    strum_settings(stack).direction
}

fn direction_label(direction: StrokeDirection) -> Key {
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
        | PerformDial::Pedal => format!("{:.0}%", dial_fraction(stack, dial) * 100.0),
        PerformDial::Humanize => format!("{:.0}%", dial_fraction(stack, dial) * 100.0),
        PerformDial::Swing => match swing_percent(stack) {
            SWING_MIN => straight.to_string(),
            percent => format!("{percent}%"),
        },
        PerformDial::Gate => format!("{:.0}%", dial_fraction(stack, dial) * 100.0),
    }
}

/// A stable element key per dial, so gpui tells the sliders apart.
fn dial_element_key(dial: PerformDial) -> usize {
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
        PerformDial::Pedal => 46,
    }
}

impl AurisApp {
    pub(crate) fn performance_slider(
        &self,
        clip: ClipId,
        dial: PerformDial,
        stack: &[NoteTransform],
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let fraction = dial_fraction(stack, dial);
        value_slider(
            ("perform-dial", dial_element_key(dial)),
            self.t(dial.label()),
            dial_text(stack, dial, self.t(Key::PartStraight)),
            fraction,
            self.theme.accent,
            if matches!(
                dial,
                PerformDial::BeatAccent | PerformDial::PerformanceDelay
            ) {
                SliderFill::FromCentre
            } else {
                SliderFill::FromStart
            },
            perform_keyboard_step(dial),
            &self.theme,
            cx.listener(move |this, event: &MouseDownEvent, _, _| {
                this.begin_drag(Drag::PerformDial {
                    clip,
                    dial,
                    start_fraction: fraction,
                    start_x: event.position.x,
                })
            }),
            cx.listener(move |this, event: &SliderKeyboardEvent, _, cx| {
                this.set_perform_dial(clip, dial, event.fraction);
                cx.notify();
            }),
        )
        .debug_selector(move || format!("perform-dial-{}", dial_element_key(dial)))
        .into_any_element()
    }
    /// The order a chord stroke sounds its pitches in.
    pub(crate) fn stroke_direction_row(
        &self,
        clip: ClipId,
        stack: &[NoteTransform],
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        self.picker_row(
            "perform-stroke-direction",
            Key::PerformDirection,
            self.t(direction_label(stroke_direction(stack))).to_string(),
            Self::opens_menu(cx, move |this, at| this.perform_stroke_menu(at, clip)),
        )
        .into_any_element()
    }

    pub(crate) fn ghost_detail_rows(
        &self,
        clip: ClipId,
        stack: &[NoteTransform],
        cx: &mut gpui::Context<Self>,
    ) -> Vec<AnyElement> {
        if !crate::ui::performance::offers_stage(
            self.clip_preset_family(clip),
            stack,
            auris_session::live_agent::performance::ResetStage::Ghost,
        ) {
            return Vec::new();
        }
        let theme = &self.theme;
        let mut rows = vec![
            disclosure(
                "perform-ghost-details",
                self.t(Key::PerformGhostSettings),
                self.performance_details[0],
                theme,
                cx.listener(|this, _, _, cx| {
                    this.performance_details[0] = !this.performance_details[0];
                    cx.notify();
                }),
            )
            .min_w_0()
            .overflow_hidden()
            .into_any_element(),
        ];
        if !self.performance_details[0] {
            return rows;
        }
        let settings = ghost_settings(stack, clip.0);
        for dial in [
            PerformDial::GhostDensity,
            PerformDial::GhostLength,
            PerformDial::GhostVariation,
        ] {
            let fraction = dial_fraction(stack, dial);
            rows.push(
                value_slider(
                    ("perform-dial", dial_element_key(dial)),
                    self.t(dial.label()),
                    dial_text(stack, dial, self.t(Key::PartStraight)),
                    fraction,
                    theme.accent,
                    SliderFill::FromStart,
                    perform_keyboard_step(dial),
                    theme,
                    cx.listener(move |this, event: &MouseDownEvent, _, _| {
                        this.begin_drag(Drag::PerformDial {
                            clip,
                            dial,
                            start_fraction: fraction,
                            start_x: event.position.x,
                        })
                    }),
                    cx.listener(move |this, event: &SliderKeyboardEvent, _, cx| {
                        this.set_perform_dial(clip, dial, event.fraction);
                        cx.notify();
                    }),
                )
                .debug_selector(move || format!("perform-dial-{}", dial_element_key(dial)))
                .into_any_element(),
            );
        }
        rows.push(
            self.picker_row(
                "perform-ghost-pattern",
                Key::PerformGhostPattern,
                self.t(ghost_pattern_key(settings.pattern)).to_string(),
                Self::opens_menu(cx, move |this, at| {
                    let settings = ghost_settings(
                        &this.session.clip_transforms(clip).unwrap_or_default(),
                        clip.0,
                    );
                    let mut menu = ContextMenu::new(at, this.t(Key::PerformGhostPattern));
                    for pattern in [
                        GhostPattern::Sixteenths,
                        GhostPattern::Offbeats,
                        GhostPattern::Pickup,
                        GhostPattern::Repeating,
                    ] {
                        menu = menu.toggle(
                            this.t(ghost_pattern_key(pattern)),
                            MenuCommand::SetGhostSettings {
                                clip,
                                settings: GhostNotes {
                                    pattern,
                                    ..settings.clone()
                                },
                            },
                            pattern == settings.pattern,
                        );
                    }
                    menu
                }),
            )
            .into_any_element(),
        );
        rows.push(
            self.picker_row(
                "perform-ghost-target",
                Key::PerformGhostTarget,
                settings.target_pitch.map_or_else(
                    || self.t(Key::PerformGhostChord).to_string(),
                    |pitch| format!("MIDI {pitch}"),
                ),
                Self::opens_menu(cx, move |this, at| {
                    let settings = ghost_settings(
                        &this.session.clip_transforms(clip).unwrap_or_default(),
                        clip.0,
                    );
                    let mut menu = ContextMenu::new(at, this.t(Key::PerformGhostTarget)).toggle(
                        this.t(Key::PerformGhostChord),
                        MenuCommand::SetGhostSettings {
                            clip,
                            settings: GhostNotes {
                                target_pitch: None,
                                ..settings.clone()
                            },
                        },
                        settings.target_pitch.is_none(),
                    );
                    let pitches: std::collections::BTreeSet<_> = this
                        .session
                        .midi_clip(clip)
                        .into_iter()
                        .flat_map(|c| c.notes.iter().map(|n| n.pitch))
                        .collect();
                    for pitch in pitches {
                        menu = menu.toggle(
                            format!("MIDI {pitch}"),
                            MenuCommand::SetGhostSettings {
                                clip,
                                settings: GhostNotes {
                                    target_pitch: Some(pitch),
                                    ..settings.clone()
                                },
                            },
                            settings.target_pitch == Some(pitch),
                        );
                    }
                    menu
                }),
            )
            .into_any_element(),
        );
        rows.push(
            button(
                "perform-ghost-rests",
                self.t(Key::PerformGhostRests),
                ButtonStyle::Ghost,
                settings.preserve_rests,
                theme.accent_soft,
                theme,
                cx.listener(move |this, _, _, cx| {
                    let mut settings = ghost_settings(
                        &this.session.clip_transforms(clip).unwrap_or_default(),
                        clip.0,
                    );
                    settings.preserve_rests = !settings.preserve_rests;
                    this.run_menu_command(MenuCommand::SetGhostSettings { clip, settings }, cx);
                }),
            )
            .min_w_0()
            .overflow_hidden()
            .into_any_element(),
        );
        rows
    }

    /// The selected clip's performance section, or nothing when no MIDI clip is selected.
    ///
    /// Built on the same ordered chain-slot and inline-disclosure pattern as track effects so
    /// score processors can be added, bypassed, reordered, and edited in place.
    pub(crate) fn perform_rows(&mut self, cx: &mut gpui::Context<Self>) -> Vec<AnyElement> {
        let Some(clip) = self.selected_clip else {
            return Vec::new();
        };
        let Ok(slots) = self.session.clip_performance_slots(clip) else {
            return Vec::new();
        };
        let slots = slots.to_vec();
        let active_stack: Vec<NoteTransform> = slots
            .iter()
            .filter(|slot| slot.enabled)
            .map(|slot| slot.transform.clone())
            .collect();
        let theme = self.theme.clone();

        let mut rows: Vec<AnyElement> = vec![self.perform_preset_row(clip, &active_stack, cx)];

        for slot in &slots {
            let slot_id = slot.id;
            let enabled = slot.enabled;
            let name = self.performance_slot_label(slot);
            let menu_name = name.clone();
            let menu_name_btn = name.clone();
            let slot_key = ((clip.0 as usize) << 16) ^ (slot_id.0 as usize);
            let expanded = self.expanded_performance_slots.contains(&(clip, slot_id));
            let kind = slot.kind();
            let inline_body = if expanded {
                kind.map(|kind| {
                    let descriptors = slot.param_descriptors();
                    self.performance_param_controls(clip, slot_id, kind, &descriptors, cx)
                })
            } else {
                None
            };

            let header = div()
                .debug_selector(move || format!("perf-slot-row-{}", slot_id.0))
                .flex()
                .flex_shrink_0()
                .min_w_0()
                .items_center()
                .gap_1()
                .h(crate::theme::Metrics::CONTROL_HEIGHT)
                .px_1()
                .rounded(crate::theme::Metrics::RADIUS_SM)
                .cursor_pointer()
                .when(expanded, |this| {
                    this.bg(theme.surface_sunken)
                        .border_1()
                        .border_color(theme.accent)
                })
                .when(self.dragging_performance(clip, slot_id), |this| {
                    this.bg(theme.surface_raised).opacity(0.8)
                })
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        if this.drag.is_none() {
                            this.begin_drag(Drag::PerformanceReorder {
                                clip,
                                slot: slot_id,
                                moved: false,
                            });
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_move(cx.listener(move |this, _: &gpui::MouseMoveEvent, _, cx| {
                    this.drag_performance_onto(clip, Some(slot_id), cx);
                }))
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        let menu = this.performance_slot_menu(
                            event.position,
                            clip,
                            slot_id,
                            menu_name.clone(),
                        );
                        this.open_menu(menu);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id(("perf-expand", slot_key))
                        .debug_selector(move || format!("perf-expand-{}", slot_id.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(gpui::px(18.0))
                        .h(gpui::px(18.0))
                        .rounded(crate::theme::Metrics::RADIUS_SM)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.surface_raised))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_performance_slot_expanded(clip, slot_id);
                            cx.notify();
                        }))
                        .child(crate::ui::icons::icon(
                            if expanded {
                                crate::ui::icons::Icon::ChevronDown
                            } else {
                                crate::ui::icons::Icon::ChevronRight
                            },
                            gpui::px(12.0),
                            theme.text_muted,
                        )),
                )
                .child(
                    button(
                        ("perf-enabled", slot_key),
                        self.t(if enabled { Key::ValueOn } else { Key::ValueOff }),
                        ButtonStyle::Ghost,
                        enabled,
                        theme.accent_soft,
                        &theme,
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_performance_slot(clip, slot_id);
                            cx.notify();
                        }),
                    )
                    .flex_shrink_0()
                    .tooltip(self.tip(
                        if enabled {
                            Key::MenuEnabled
                        } else {
                            Key::PluginBypassed
                        },
                        "",
                    )),
                )
                .child(
                    div()
                        .id(("perf-name", slot_key))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .child(name.clone())
                        .tooltip(crate::ui::tooltip::text_tip(name)),
                )
                .child(
                    div()
                        .id(("perf-menu", slot_key))
                        .debug_selector(move || format!("perf-menu-{}", slot_id.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(gpui::px(20.0))
                        .h(gpui::px(20.0))
                        .rounded(crate::theme::Metrics::RADIUS_SM)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.surface_raised))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(Self::opens_menu(cx, move |this, at| {
                            this.performance_slot_menu(at, clip, slot_id, menu_name_btn.clone())
                        }))
                        .child(crate::ui::icons::icon(
                            crate::ui::icons::Icon::More,
                            gpui::px(12.0),
                            theme.text_muted,
                        )),
                );

            let mut slot_box = div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .min_w_0()
                .gap_1()
                .child(header);
            if let Some(body) = inline_body {
                slot_box = slot_box.child(
                    div()
                        .pl_2()
                        .pb_1()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .min_w_0()
                        .gap_1()
                        .children(body),
                );
            }
            rows.push(slot_box.into_any_element());
        }

        // Empty trailing slot mirroring the effect chain's "+ Effect" row, also serving as the
        // drop target for moving a slot to the end of the chain.
        rows.push(
            div()
                .debug_selector(|| "inspector-performance-add".into())
                .on_mouse_move(cx.listener(move |this, _: &gpui::MouseMoveEvent, _, cx| {
                    this.drag_performance_onto(clip, None, cx);
                }))
                .child(crate::ui::widgets::icon_label(
                    ("perf-empty", clip.0 as usize),
                    crate::ui::icons::Icon::Plus,
                    self.t(Key::PerformHeading),
                    &theme,
                    Self::opens_menu(cx, move |this, at| this.performance_picker_menu(at, clip)),
                ))
                .into_any_element(),
        );

        if !slots.is_empty() {
            rows.push(
                div()
                    .flex()
                    .child(div().flex_1().child(button(
                        "perform-freeze",
                        self.t(Key::PerformFreeze),
                        ButtonStyle::Normal,
                        false,
                        theme.accent,
                        &theme,
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.session.freeze_clip_transforms(clip);
                            cx.notify();
                        }),
                    )))
                    .into_any_element(),
            );
        }

        rows
    }

    /// The two grids a swing can delay.
    ///
    /// Straight ones only: the transform leaves a triplet grid untouched, and a menu must not
    /// offer a position that does nothing.
    pub(crate) fn perform_swing_grid_menu(
        &self,
        anchor: Point<Pixels>,
        clip: ClipId,
    ) -> ContextMenu {
        let current = self
            .session
            .clip_transforms(clip)
            .map(|stack| swing_grid(&stack))
            .unwrap_or(DEFAULT_SWING_GRID);
        let mut menu = ContextMenu::new(anchor, self.t(Key::PartSubdivision));
        for subdivision in [Subdivision::Eighth, Subdivision::Sixteenth] {
            menu = menu.toggle(
                self.t(subdivision_key(subdivision)),
                MenuCommand::SetPerformSwingGrid { clip, subdivision },
                current == subdivision,
            );
        }
        menu
    }

    /// Moves one performance dial.
    ///
    /// A move too small to change the stored stack writes nothing at all, for the reason
    /// [`Self::set_dial`] gives — and the session's own no-change check backs it up.
    pub(crate) fn set_perform_dial(&mut self, clip: ClipId, dial: PerformDial, fraction: f32) {
        let Ok(stack) = self.session.clip_transforms(clip) else {
            return;
        };
        let next = if dial == PerformDial::Shape {
            // A kit has no line for the contour to read, so its shape starts from the swell.
            let line = stage_suits(self.clip_preset_family(clip), ResetStage::Interpretation);
            with_shape(&stack, fraction, clip.0, line)
        } else {
            with_dial(&stack, dial, fraction, clip.0)
        };
        let _ = self.session.set_clip_transforms(clip, next);
    }

    /// Applies a performance dial drag, measured in pixels from where it began.
    pub(crate) fn drag_perform_dial(
        &mut self,
        clip: ClipId,
        dial: PerformDial,
        start_fraction: f32,
        delta: f32,
    ) {
        self.set_perform_dial(
            clip,
            dial,
            crate::ui::widgets::dragged(start_fraction, delta),
        );
    }

    /// Points the selected clip's swing at a different grid.
    pub(crate) fn set_perform_swing_grid(&mut self, clip: ClipId, subdivision: Subdivision) {
        let Ok(stack) = self.session.clip_transforms(clip) else {
            return;
        };
        let next = with_swing_grid(&stack, subdivision);
        let _ = self.session.set_clip_transforms(clip, next);
    }

    fn perform_stroke_menu(&self, anchor: Point<Pixels>, clip: ClipId) -> ContextMenu {
        let current = self
            .session
            .clip_transforms(clip)
            .map(|stack| stroke_direction(&stack))
            .unwrap_or(StrokeDirection::LowToHigh);
        let mut menu = ContextMenu::new(anchor, self.t(Key::PerformDirection));
        for direction in [
            StrokeDirection::LowToHigh,
            StrokeDirection::HighToLow,
            StrokeDirection::Alternate,
        ] {
            menu = menu.toggle(
                self.t(direction_label(direction)),
                MenuCommand::SetPerformStrokeDirection { clip, direction },
                current == direction,
            );
        }
        menu
    }

    /// Updates a stroke's direction without changing its spread or any other stage.
    pub(crate) fn set_perform_stroke_direction(
        &mut self,
        clip: ClipId,
        direction: StrokeDirection,
    ) {
        let Ok(stack) = self.session.clip_transforms(clip) else {
            return;
        };
        let mut settings = strum_settings(&stack);
        settings.direction = direction;
        let next = with_strum_settings(&stack, settings);
        let _ = self.session.set_clip_transforms(clip, next);
    }
}

fn ghost_pattern_key(pattern: GhostPattern) -> Key {
    match pattern {
        GhostPattern::Sixteenths => Key::PerformGhostSixteenths,
        GhostPattern::Offbeats => Key::PerformGhostOffbeats,
        GhostPattern::Pickup => Key::PerformGhostPickup,
        GhostPattern::Repeating => Key::PerformGhostRepeating,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instrument_is_offered_its_own_techniques_and_keeps_any_already_on_it() {
        let empty: &[NoteTransform] = &[];
        assert!(!offers_dial(
            PresetFamily::Keys,
            empty,
            PerformDial::Pitch(crate::ui::pitch_performance::PitchDial::Vibrato)
        ));
        assert!(offers_dial(PresetFamily::Keys, empty, PerformDial::Pedal));
        assert!(!offers_dial(
            PresetFamily::Guitar,
            empty,
            PerformDial::Pedal
        ));
        assert!(offers_dial(
            PresetFamily::Guitar,
            empty,
            PerformDial::GhostLevel
        ));
        assert!(!offers_dial(PresetFamily::Drums, empty, PerformDial::Gate));
        // Swing and the wander are every part's.
        for family in PresetFamily::ALL {
            assert!(offers_dial(family, empty, PerformDial::Swing));
            assert!(offers_dial(family, empty, PerformDial::Humanize));
        }
        // A stage that got there some other way stays in reach, so it can be turned off.
        let pitched = [NoteTransform::Pitch {
            settings: PitchPerformance {
                vibrato: 0.4,
                ..Default::default()
            },
        }];
        assert!(offers_dial(
            PresetFamily::Keys,
            &pitched,
            PerformDial::Pitch(crate::ui::pitch_performance::PitchDial::Vibrato)
        ));
    }

    #[test]
    fn the_shape_dial_scales_what_is_there_and_starts_from_the_line() {
        // Nothing yet: the contour, which reads the written line.
        let started = with_shape(&[], 0.6, 3, true);
        assert_eq!(
            started,
            vec![NoteTransform::Interpretation {
                settings: Interpretation {
                    contour: 0.6,
                    ..Interpretation::default()
                },
            }]
        );
        // A kit has no line, so its shape starts from the swell.
        let kit = with_shape(&[], 0.6, 3, false);
        assert_eq!(ShapeParts::of(&kit).swell, 0.6);
        assert_eq!(ShapeParts::of(&kit).contour, 0.0);
        // Proportions survive, the accent keeps its sign, and the strongest lands on the dial.
        let mut set = with_dial(&[], PerformDial::Contour, 0.4, 3);
        set = with_dial(&set, PerformDial::PhraseSwell, 0.2, 3);
        set = with_dial(&set, PerformDial::BeatAccent, 0.4, 3);
        let doubled = with_shape(&set, 0.8, 3, true);
        let parts = ShapeParts::of(&doubled);
        assert_eq!((parts.contour, parts.swell, parts.accent), (0.8, 0.4, -0.4));
        assert_eq!(dial_fraction(&doubled, PerformDial::Shape), 0.8);
    }

    #[test]
    fn the_balance_splits_the_wander_without_moving_the_humanise_dial() {
        assert_eq!(split_wander(0.4, 0.5), (0.4, 0.4));
        assert_eq!(split_wander(0.4, 0.0), (0.4, 0.0));
        assert_eq!(split_wander(0.4, 1.0), (0.0, 0.4));
        assert_eq!(split_wander(0.4, 0.75), (0.2, 0.4));
        for balance in [0.0, 0.1, 0.25, 0.5, 0.6, 0.9, 1.0] {
            let (timing, velocity) = split_wander(0.8, balance);
            assert!(
                (wander_balance(timing, velocity) - balance).abs() < 1e-6,
                "{balance}"
            );
            assert_eq!(timing.max(velocity), 0.8);
        }
        assert_eq!(wander_balance(0.0, 0.0), 0.5);
    }

    #[test]
    fn live_agent_parameters_match_the_existing_performance_controls() {
        use crate::ui::pitch_performance::PitchDial;
        use auris_session::{Session, SessionOptions, live_agent::Command};
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        let stack = vec![
            NoteTransform::Gate { amount: 0.8 },
            NoteTransform::Ghost {
                settings: GhostNotes {
                    density: 1.0,
                    velocity: 0.09,
                    pattern: GhostPattern::Sixteenths,
                    preserve_rests: false,
                    seed: 7,
                    ..GhostNotes::default()
                },
            },
            NoteTransform::Strum {
                settings: Strum {
                    spread_ms: 23.0,
                    direction: StrokeDirection::HighToLow,
                    clock: StrumClock::Attacks,
                    ..Strum::default()
                },
            },
            NoteTransform::Expression {
                settings: Expression {
                    timing: 0.2,
                    velocity: 0.2,
                    seed: 9,
                    ..Expression::default()
                },
            },
        ];
        for (dial, fraction, settings) in [
            (
                PerformDial::Swing,
                0.4,
                serde_json::json!({"swing_percent":60}),
            ),
            (PerformDial::Gate, 0.5, serde_json::json!({"gate":0.5})),
            (
                PerformDial::Humanize,
                0.4,
                serde_json::json!({"expression":{"timing":0.4,"velocity":0.4}}),
            ),
            (
                PerformDial::ExpressionBalance,
                0.75,
                serde_json::json!({"expression":{"timing":0.1}}),
            ),
            (
                PerformDial::StrumUpVelocity,
                0.6,
                serde_json::json!({"strum":{"up_velocity":0.6}}),
            ),
            (PerformDial::Shape, 0.5, serde_json::json!({"shape":0.5})),
            (
                PerformDial::Contour,
                0.6,
                serde_json::json!({"contour":0.6}),
            ),
            (
                PerformDial::Voicing,
                0.5,
                serde_json::json!({"voicing":0.5}),
            ),
            (
                PerformDial::Articulate,
                0.7,
                serde_json::json!({"articulation":0.7}),
            ),
            (PerformDial::Pedal, 0.8, serde_json::json!({"pedal":0.8})),
            (
                PerformDial::Pitch(PitchDial::Brightness),
                0.4,
                serde_json::json!({"pitch":{"brightness":0.4}}),
            ),
            (
                PerformDial::Pitch(PitchDial::Intonation),
                0.5,
                serde_json::json!({"pitch":{"intonation":0.5}}),
            ),
            (
                PerformDial::GhostDensity,
                0.6,
                serde_json::json!({"ghost":{"density":0.6}}),
            ),
            (
                PerformDial::Pitch(PitchDial::Vibrato),
                0.2,
                serde_json::json!({"pitch":{"vibrato":0.2}}),
            ),
        ] {
            session.set_clip_transforms(clip, stack.clone()).unwrap();
            let expected = with_dial(&stack, dial, fraction, clip.0);
            let command: Command = serde_json::from_value(
                serde_json::json!({"action":"set_performance","clip":clip.0,"settings":settings}),
            )
            .unwrap();
            session.agent_command(command).unwrap();
            assert_eq!(session.clip_transforms(clip).unwrap(), expected, "{dial:?}");
        }
    }
    use crate::harness::{choose, click, drag, paint, with_a_clip};
    use gpui::{TestAppContext, point, px};

    #[gpui::test]
    fn performance_detail_sections_show_their_disclosure_state(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = crate::harness::with_a_synth_clip(cx);
        let (s1, s2, fx1, fx2) = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.select_track(track);
            this.select_clip(Some(clip));
            let s1 = this
                .session
                .add_performance_slot(clip, PerformanceKind::Ghost)
                .unwrap();
            let s2 = this
                .session
                .add_performance_slot(clip, PerformanceKind::Strum)
                .unwrap();
            let fx1 = this
                .session
                .add_effect(Some(track), "auris.fx.delay")
                .unwrap();
            let fx2 = this
                .session
                .add_effect(Some(track), "auris.fx.reverb")
                .unwrap();
            (s1, s2, fx1, fx2)
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(3000.0)));
        paint(&app, cx);

        // Slots start collapsed until expanded; multiple slots can be expanded at once.
        assert_eq!((s1, s2), (PerformanceSlotId(1), PerformanceSlotId(2)));
        assert!(cx.debug_bounds("perf-slot-1-param-0").is_none());
        assert!(cx.debug_bounds("perf-slot-2-param-0").is_none());
        click("perf-expand-1", cx);
        click("perf-expand-2", cx);
        paint(&app, cx);
        assert!(cx.debug_bounds("perf-slot-1-param-0").is_some());
        assert!(cx.debug_bounds("perf-slot-2-param-0").is_some());

        // Effect slots also support expanding multiple slots inline at once.
        let fx1_key = crate::ui::inspector::insert_element_key(Some(fx1));
        let fx2_key = crate::ui::inspector::insert_element_key(Some(fx2));
        let fx1_sel: &'static str = Box::leak(format!("fx-expand-{fx1_key}").into_boxed_str());
        let fx2_sel: &'static str = Box::leak(format!("fx-expand-{fx2_key}").into_boxed_str());
        assert!(cx.debug_bounds("fx-inline-param-0").is_none());
        click(fx1_sel, cx);
        click(fx2_sel, cx);
        paint(&app, cx);
        assert!(cx.debug_bounds("fx-inline-param-0").is_some());
        app.read_with(cx, |this, _| {
            assert!(this.expanded_effect_slots.contains(&fx1));
            assert!(this.expanded_effect_slots.contains(&fx2));
            assert!(this.expanded_performance_slots.contains(&(clip, s1)));
            assert!(this.expanded_performance_slots.contains(&(clip, s2)));
        });
    }

    #[gpui::test]
    fn ghost_detail_controls_update_preview_without_changing_the_source(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = with_a_clip(cx);
        let slot = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            for start in [0, 960, 1920, 2880] {
                this.session
                    .add_note(clip, Note::new(60, Ticks(start), Ticks(120)))
                    .unwrap();
            }
            this.open_clip_in_editor(clip);
            this.add_performance_slot(clip, PerformanceKind::Ghost);
            this.session.clip_performance_slots(clip).unwrap()[0].id
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(1800.0)));
        click("score-performed", cx);
        paint(&app, cx);
        let before = app.read_with(cx, |this, _| {
            this.session.midi_clip(clip).unwrap().notes.clone()
        });
        assert_eq!(slot, PerformanceSlotId(1));
        let at = cx.debug_bounds("perf-slot-1-param-0").unwrap().center();
        crate::harness::press(cx, at);
        crate::harness::drag_to(cx, point(at.x + px(120.0), at.y));
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                ghost_settings(&this.session.clip_transforms(clip).unwrap(), 0).density,
                1.0
            );
            assert_eq!(this.score_preview_notes().unwrap().len(), 7);
            assert_eq!(this.session.midi_clip(clip).unwrap().notes, before);
        });
        crate::harness::release(cx, point(at.x + px(120.0), at.y));
        app.update(cx, |this, _| this.undo());
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                ghost_settings(&this.session.clip_transforms(clip).unwrap(), 0).density,
                0.5
            )
        });
    }

    #[test]
    fn ghost_controls_preserve_the_take_when_silenced_and_keep_custom_order() {
        let settings = GhostNotes {
            seed: 99,
            density: 0.23,
            target_pitch: Some(38),
            ..GhostNotes::default()
        };
        let stack = vec![
            NoteTransform::Gate { amount: 0.7 },
            NoteTransform::Ghost {
                settings: settings.clone(),
            },
        ];
        let silent = with_dial(&stack, PerformDial::GhostLevel, 0.0, 456);
        let restored = with_dial(&silent, PerformDial::GhostLevel, 1.0, 456);
        assert_eq!(ghost_settings(&restored, 0), settings);
        assert!(matches!(restored[0], NoteTransform::Gate { .. }));
    }

    #[gpui::test]
    fn articulation_controls_edit_the_stack_and_freeze_is_undoable(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = crate::harness::with_a_synth_clip(cx);
        let (original, strum_slot, ghost_slot) = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            for start in [0, 480, 960, 1440, 1920, 2400, 2880, 3360] {
                for pitch in [60, 64, 67] {
                    this.session
                        .add_note(clip, Note::new(pitch, Ticks(start), Ticks(120)))
                        .unwrap();
                }
            }
            this.select_track(track);
            this.select_clip(Some(clip));
            this.add_performance_slot(clip, PerformanceKind::Strum);
            this.add_performance_slot(clip, PerformanceKind::Ghost);
            let slots = this.session.clip_performance_slots(clip).unwrap();
            (
                this.session.midi_clip(clip).unwrap().notes.clone(),
                slots[0].id,
                slots[1].id,
            )
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(2200.0)));
        paint(&app, cx);
        assert_eq!(
            (strum_slot, ghost_slot),
            (PerformanceSlotId(1), PerformanceSlotId(2))
        );
        for (slot, param, selector) in [
            (strum_slot, ParamId(0), "perf-slot-1-param-0"),
            (ghost_slot, ParamId(1), "perf-slot-2-param-1"),
        ] {
            let before = app.read_with(cx, |this, _| {
                this.session
                    .performance_param_value(clip, slot, param)
                    .unwrap()
            });
            let center = cx
                .debug_bounds(selector)
                .expect("inline performance slider is drawn")
                .center();
            drag(cx, center, point(center.x + px(40.0), center.y));
            app.update(cx, |this, _| {
                let after = this
                    .session
                    .performance_param_value(clip, slot, param)
                    .unwrap();
                assert!(after > before);
                assert_eq!(this.session.midi_clip(clip).unwrap().notes, original);
                this.session.undo();
                let undone = this
                    .session
                    .performance_param_value(clip, slot, param)
                    .unwrap();
                assert!((undone - before).abs() < 1e-4);
                this.session.redo();
            });
            paint(&app, cx);
        }
        let dir_bounds = cx.debug_bounds("perf-slot-1-param-1").unwrap();
        let dir_at = point(dir_bounds.right() - px(12.0), dir_bounds.center().y);
        crate::harness::press(cx, dir_at);
        crate::harness::release(cx, dir_at);
        paint(&app, cx);
        choose(
            &app,
            cx,
            &MenuCommand::SetPerformanceParam {
                clip,
                slot: strum_slot,
                param: ParamId(1), // direction = HighToLow
                value: 1.0,
            },
        );
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                stroke_direction(&this.session.clip_transforms(clip).unwrap()),
                StrokeDirection::HighToLow
            );
        });
        // Reordering swaps ghost before strum via the slot's action menu.
        click("perf-menu-2", cx);
        paint(&app, cx);
        choose(
            &app,
            cx,
            &MenuCommand::MovePerformanceSlot {
                clip,
                slot: ghost_slot,
                delta: -1,
            },
        );
        app.read_with(cx, |this, _| {
            let ids: Vec<_> = this
                .session
                .clip_performance_slots(clip)
                .unwrap()
                .iter()
                .map(|s| s.id)
                .collect();
            assert_eq!(ids, vec![ghost_slot, strum_slot]);
        });
        click("perform-freeze", cx);
        app.update(cx, |this, _| {
            assert!(this.session.clip_transforms(clip).unwrap().is_empty());
            assert!(this.session.midi_clip(clip).unwrap().notes.len() > original.len());
            this.session.undo();
            assert_eq!(this.session.midi_clip(clip).unwrap().notes, original);
            assert!(!this.session.clip_transforms(clip).unwrap().is_empty());
        });
    }

    #[gpui::test]
    fn builtin_effects_expand_inline_on_add_click_and_drag_edit(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = crate::harness::with_a_synth_clip(cx);
        let slot = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.select_track(track);
            this.select_clip(Some(clip));
            this.add_effect_to(Some(track), "auris.fx.delay");
            this.project().track(track).unwrap().mixer.effects[0].id
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(2400.0)));
        paint(&app, cx);

        // Adding a built-in effect expands it inline immediately without opening a popup window.
        assert!(cx.debug_bounds("fx-inline-param-0").is_some());
        app.read_with(cx, |this, _| {
            assert!(this.plugin_window.is_none());
            assert!(this.expanded_effect_slots.contains(&slot));
        });

        // Dragging an inline parameter slider edits the effect and undoes in one step.
        let target = ParamTarget::Effect {
            track: Some(track),
            slot,
            param: ParamId(0),
        };
        let descriptor = app.update(cx, |this, _| {
            this.session.effect_descriptors(slot)[0].clone()
        });
        let before = app.read_with(cx, |this, _| this.session.param_value(target, &descriptor));
        let center = cx.debug_bounds("fx-inline-param-0").unwrap().center();
        drag(cx, center, point(center.x + px(40.0), center.y));
        paint(&app, cx);
        app.update(cx, |this, _| {
            let after = this.session.param_value(target, &descriptor);
            assert!(
                (after - before).abs() > 1e-4,
                "expected inline drag to move parameter"
            );
            this.session.undo();
            let undone = this.session.param_value(target, &descriptor);
            assert!((undone - before).abs() < 1e-4);
        });

        // Clicking the effect name collapses and re-expands the slot inline.
        let slot_key = crate::ui::inspector::insert_element_key(Some(slot));
        let name_sel: &'static str = Box::leak(format!("insert-name-{slot_key}").into_boxed_str());
        click(name_sel, cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(!this.expanded_effect_slots.contains(&slot));
        });
        click(name_sel, cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(this.expanded_effect_slots.contains(&slot));
        });
        assert!(cx.debug_bounds("fx-inline-param-0").is_some());
    }

    #[gpui::test]
    fn builtin_instrument_expands_inline_and_edits_parameters(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = crate::harness::with_a_synth_clip(cx);
        app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.select_track(track);
            this.select_clip(Some(clip));
        });
        crate::harness::resize(&app, cx, gpui::size(px(1920.0), px(2400.0)));
        paint(&app, cx);

        // Built-in instrument starts collapsed; clicking expand shows its parameters inline.
        assert!(cx.debug_bounds("inst-inline-param-0").is_none());
        click("inst-expand", cx);
        paint(&app, cx);
        assert!(cx.debug_bounds("inst-inline-param-0").is_some());
        app.read_with(cx, |this, _| {
            assert!(this.plugin_window.is_none());
            assert!(this.expanded_instruments.contains(&track));
        });

        // Dragging an inline continuous parameter edits the instrument and undoes in one step.
        let descriptor = app.update(cx, |this, _| {
            this.session
                .instrument_controls(track)
                .iter()
                .find(|d| {
                    crate::ui::plugin_editor::control_for(d)
                        == crate::ui::plugin_editor::ParamControl::Slider
                })
                .expect("synth has at least one continuous parameter")
                .clone()
        });
        let target = ParamTarget::Instrument {
            track,
            param: descriptor.id,
        };
        let before = app.read_with(cx, |this, _| this.session.param_value(target, &descriptor));
        let param_sel: &'static str =
            Box::leak(format!("inst-inline-param-{}", descriptor.id.0).into_boxed_str());
        let center = cx.debug_bounds(param_sel).unwrap().center();
        drag(cx, center, point(center.x + px(40.0), center.y));
        paint(&app, cx);
        app.update(cx, |this, _| {
            let after = this.session.param_value(target, &descriptor);
            assert!(
                (after - before).abs() > 1e-4,
                "expected inline drag to move instrument parameter"
            );
            this.session.undo();
            let undone = this.session.param_value(target, &descriptor);
            assert!((undone - before).abs() < 1e-4);
        });

        // Clicking the instrument name collapses and re-expands the inline controls.
        click("inst-name", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(!this.expanded_instruments.contains(&track));
        });
        click("inst-name", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(this.expanded_instruments.contains(&track));
        });
    }

    #[test]
    fn a_dial_reads_back_what_it_was_set_to() {
        let stack = with_dial(&[], PerformDial::Humanize, 0.35, 7);
        assert_eq!(dial_fraction(&stack, PerformDial::Humanize), 0.35);
        let stack = with_dial(&stack, PerformDial::Swing, 0.68, 7);
        assert_eq!(swing_percent(&stack), 67);
        let stack = with_dial(&stack, PerformDial::Gate, 0.5, 7);
        assert_eq!(dial_fraction(&stack, PerformDial::Gate), 0.5);
    }

    #[test]
    fn a_neutral_dial_stores_no_transform_at_all() {
        let stack = with_dial(&[], PerformDial::Humanize, 0.4, 7);
        assert_eq!(stack.len(), 1);
        assert!(with_dial(&stack, PerformDial::Humanize, 0.0, 7).is_empty());
        assert!(with_dial(&[], PerformDial::Swing, 0.0, 7).is_empty());
        assert!(with_dial(&[], PerformDial::Gate, 1.0, 7).is_empty());
        assert!(with_dial(&[], PerformDial::Pedal, 0.0, 7).is_empty());
    }

    #[test]
    fn the_panel_keeps_the_swing_in_front_of_the_wander() {
        // Turned up in the opposite order, the stack still plays swing first: the swing has to
        // find its offbeats on the grid before the humanise moves them off it.
        let stack = with_dial(&[], PerformDial::Humanize, 0.3, 7);
        let stack = with_dial(&stack, PerformDial::Swing, 1.0, 7);
        assert!(matches!(stack[0], NoteTransform::Swing { .. }), "{stack:?}");
        assert!(matches!(stack[1], NoteTransform::Expression { .. }));
    }

    #[test]
    fn moving_a_dial_keeps_the_seed_and_the_grid_it_had() {
        let stack = vec![
            NoteTransform::Swing {
                percent: 60,
                subdivision: Subdivision::Eighth,
            },
            NoteTransform::Expression {
                settings: Expression {
                    timing: 0.2,
                    velocity: 0.2,
                    seed: 99,
                    ..Expression::default()
                },
            },
        ];
        let moved = with_dial(&stack, PerformDial::Humanize, 0.7, 1);
        assert!(matches!(
            &moved[1],
            NoteTransform::Expression { settings } if settings.seed == 99
        ));
        let moved = with_dial(&moved, PerformDial::Swing, 1.0, 1);
        assert!(matches!(
            moved[0],
            NoteTransform::Swing {
                percent: 75,
                subdivision: Subdivision::Eighth,
            }
        ));
    }

    #[test]
    fn an_unrelated_stage_survives_every_dial() {
        let stack = vec![NoteTransform::ForDrumVoice {
            voice: "hat".into(),
            transforms: vec![NoteTransform::Gate { amount: 0.5 }],
        }];
        let stack = with_dial(&stack, PerformDial::Swing, 0.6, 7);
        let stack = with_dial(&stack, PerformDial::Gate, 0.4, 7);
        let stack = with_dial(&stack, PerformDial::Swing, 0.0, 7);
        assert!(
            stack
                .iter()
                .any(|transform| matches!(transform, NoteTransform::ForDrumVoice { voice, .. } if voice == "hat")),
            "{stack:?}"
        );
    }

    #[test]
    fn the_swing_grid_is_changed_in_place_and_nowhere_else() {
        let stack = with_dial(&[], PerformDial::Swing, 0.6, 7);
        let pointed = with_swing_grid(&stack, Subdivision::Eighth);
        assert_eq!(swing_grid(&pointed), Subdivision::Eighth);
        assert_eq!(swing_percent(&pointed), swing_percent(&stack));
        assert!(with_swing_grid(&[], Subdivision::Eighth).is_empty());
    }

    #[test]
    fn the_readout_speaks_percentages_and_straight_in_words() {
        let stack = with_dial(&[], PerformDial::Humanize, 0.35, 7);
        assert_eq!(dial_text(&stack, PerformDial::Humanize, "straight"), "35%");
        assert_eq!(
            dial_text(&stack, PerformDial::Swing, "straight"),
            "straight"
        );
        let stack = with_dial(&stack, PerformDial::Swing, 0.68, 7);
        assert_eq!(dial_text(&stack, PerformDial::Swing, "straight"), "67%");
    }

    #[test]
    fn every_dial_gets_its_own_element_key() {
        let mut keys: Vec<usize> = PERFORM_DIALS
            .iter()
            .map(|dial| dial_element_key(*dial))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), PERFORM_DIALS.len());
    }
}
