//! Score dynamic markings (point dynamics and hairpins) and their non-destructive performance.
//!
//! Dynamic markings — `pp` through `ff`, `sfz`, `fp`, and crescendo/decrescendo hairpins — are
//! **text** stored on a [`MidiClip`](super::MidiClip) beside its notes and glissandi, so moving,
//! copying, looping, splitting, or joining a clip carries its markings with it.
//!
//! When a clip carries an enabled [`Dynamics`] performance stage, `apply_dynamics` shapes note
//! velocities deterministically according to the resolved dynamic curve while preserving each
//! note's relative nuance. When [`Dynamics::continuous`] is enabled, `dynamics_expression_points`
//! also derives a smooth CC11 (Expression) curve so sustained instruments (strings, winds, pads)
//! swell and fade across hairpins during held notes.

use serde::{Deserialize, Serialize};

use super::clip::Note;
use super::curve::CurvePoint;
use crate::time::Ticks;

/// Neutral dynamic level (`mf`) where velocity scaling is the identity.
const NEUTRAL_LEVEL: f32 = 0.64;

/// Default level change across a hairpin whose end has no explicit target marking (~2 dynamic steps).
const DEFAULT_HAIRPIN_DELTA: f32 = 0.24;

/// Tolerance window around a hairpin's end for snapping to a following explicit dynamic marking.
const HAIRPIN_END_SNAP_BEFORE: Ticks = Ticks(crate::time::TICKS_PER_QUARTER / 4);
const HAIRPIN_END_SNAP_AFTER: Ticks = Ticks(crate::time::TICKS_PER_QUARTER / 2);

/// Onset tolerance around `sfz` / `fp` so slightly humanized or strummed attacks still catch it.
const ACCENT_WINDOW: Ticks = Ticks(crate::time::TICKS_PER_QUARTER / 16);

/// Sampling interval for continuous CC11 curves across hairpins (one 16th note).
const CONTINUOUS_SAMPLE_STEP: Ticks = Ticks(crate::time::TICKS_PER_QUARTER / 4);

/// Identifies a dynamic marking within its clip.
///
/// Unique within one clip only, like [`GlissandoId`](super::GlissandoId) and
/// [`CommentId`](super::CommentId), so clips can be copied and split whole without renumbering.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct DynamicMarkId(pub u64);

/// Standard musical dynamic levels from `ppp` to `fff`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DynamicLevel {
    /// Pianississimo (`ppp`).
    Ppp,
    /// Pianissimo (`pp`).
    Pp,
    /// Piano (`p`).
    P,
    /// Mezzo-piano (`mp`).
    Mp,
    /// Mezzo-forte (`mf`), the neutral reference level.
    Mf,
    /// Forte (`f`).
    F,
    /// Fortissimo (`ff`).
    Ff,
    /// Fortississimo (`fff`).
    Fff,
}

impl DynamicLevel {
    /// Every standard level from softest to loudest.
    pub const ALL: [Self; 8] = [
        Self::Ppp,
        Self::Pp,
        Self::P,
        Self::Mp,
        Self::Mf,
        Self::F,
        Self::Ff,
        Self::Fff,
    ];

    /// Traditional italic marking text.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ppp => "ppp",
            Self::Pp => "pp",
            Self::P => "p",
            Self::Mp => "mp",
            Self::Mf => "mf",
            Self::F => "f",
            Self::Ff => "ff",
            Self::Fff => "fff",
        }
    }

    /// Parses a traditional marking label (case-insensitive).
    pub fn from_label(label: &str) -> Option<Self> {
        match label.trim().to_ascii_lowercase().as_str() {
            "ppp" => Some(Self::Ppp),
            "pp" => Some(Self::Pp),
            "p" => Some(Self::P),
            "mp" => Some(Self::Mp),
            "mf" => Some(Self::Mf),
            "f" => Some(Self::F),
            "ff" => Some(Self::Ff),
            "fff" => Some(Self::Fff),
            _ => None,
        }
    }

    /// Canonical normalized level in `0..=1`, with `mf` at `NEUTRAL_LEVEL`.
    pub const fn level(self) -> f32 {
        match self {
            Self::Ppp => 0.18,
            Self::Pp => 0.28,
            Self::P => 0.40,
            Self::Mp => 0.52,
            Self::Mf => NEUTRAL_LEVEL,
            Self::F => 0.76,
            Self::Ff => 0.88,
            Self::Fff => 0.98,
        }
    }

    /// Nearest standard level to a normalized value in `0..=1`.
    pub fn nearest(value: f32) -> Self {
        Self::ALL
            .into_iter()
            .min_by(|a, b| {
                (a.level() - value)
                    .abs()
                    .total_cmp(&(b.level() - value).abs())
            })
            .unwrap_or(Self::Mf)
    }
}

/// What a [`DynamicMark`] says at or across its position.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DynamicKind {
    /// Sets the prevailing dynamic level from this point forward (`ppp`..`fff`).
    Level {
        /// Target dynamic level.
        level: DynamicLevel,
    },
    /// Sudden accent on this attack only, returning to the prevailing level afterwards (`sfz`).
    Sforzando,
    /// Forte attack immediately dropping to piano for subsequent notes and sustain (`fp`).
    FortePiano,
    /// Gradual increase in loudness (`<`) from the mark's start to `end`.
    Crescendo {
        /// Clip-relative end tick of the hairpin (must be after `at`).
        end: Ticks,
        /// Optional explicit destination level; otherwise inferred from a nearby mark or default step.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<DynamicLevel>,
    },
    /// Gradual decrease in loudness (`>`) from the mark's start to `end`.
    Decrescendo {
        /// Clip-relative end tick of the hairpin (must be after `at`).
        end: Ticks,
        /// Optional explicit destination level; otherwise inferred from a nearby mark or default step.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<DynamicLevel>,
    },
}

impl DynamicKind {
    /// Short score label for UI display.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Level { level } => level.label(),
            Self::Sforzando => "sfz",
            Self::FortePiano => "fp",
            Self::Crescendo { .. } => "<",
            Self::Decrescendo { .. } => ">",
        }
    }

    /// Whether this marking spans a time range (`<` or `>`).
    pub const fn is_hairpin(self) -> bool {
        matches!(self, Self::Crescendo { .. } | Self::Decrescendo { .. })
    }

    /// The hairpin end tick, or `None` for point markings.
    pub const fn end_tick(self) -> Option<Ticks> {
        match self {
            Self::Crescendo { end, .. } | Self::Decrescendo { end, .. } => Some(end),
            Self::Level { .. } | Self::Sforzando | Self::FortePiano => None,
        }
    }
}

/// One score dynamic marking pinned to a [`MidiClip`](super::MidiClip) in clip-relative time.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DynamicMark {
    /// Clip-local identity.
    pub id: DynamicMarkId,
    /// Start position measured from the clip's start.
    pub at: Ticks,
    /// Level, accent, or hairpin kind.
    #[serde(flatten)]
    pub kind: DynamicKind,
}

impl DynamicMark {
    /// Creates a new dynamic marking.
    pub const fn new(id: DynamicMarkId, at: Ticks, kind: DynamicKind) -> Self {
        Self { id, at, kind }
    }

    /// End tick of a hairpin, or `self.at` for a point mark.
    pub fn end(&self) -> Ticks {
        self.kind.end_tick().unwrap_or(self.at).max(self.at)
    }

    /// Returns a copy shifted by `offset` ticks.
    pub fn shifted(self, offset: Ticks) -> Self {
        let at = (self.at + offset).max_zero();
        let kind = match self.kind {
            DynamicKind::Crescendo { end, target } => DynamicKind::Crescendo {
                end: (end + offset).max(at + Ticks(1)),
                target,
            },
            DynamicKind::Decrescendo { end, target } => DynamicKind::Decrescendo {
                end: (end + offset).max(at + Ticks(1)),
                target,
            },
            other => other,
        };
        Self {
            id: self.id,
            at,
            kind,
        }
    }

    /// Portion of this marking strictly before `cut` (clip-relative), trimming crossing hairpins.
    pub fn before(&self, cut: Ticks) -> Option<Self> {
        if self.at >= cut {
            return None;
        }
        let kind = match self.kind {
            DynamicKind::Crescendo { end, target } => DynamicKind::Crescendo {
                end: end.min(cut).max(self.at + Ticks(1)),
                target: (end <= cut).then_some(target).flatten(),
            },
            DynamicKind::Decrescendo { end, target } => DynamicKind::Decrescendo {
                end: end.min(cut).max(self.at + Ticks(1)),
                target: (end <= cut).then_some(target).flatten(),
            },
            other => other,
        };
        Some(Self {
            id: self.id,
            at: self.at,
            kind,
        })
    }

    /// Portion of this marking at or after `cut`, rebased so `cut` becomes `Ticks::ZERO`.
    pub fn after(&self, cut: Ticks) -> Option<Self> {
        match self.kind {
            DynamicKind::Crescendo { end, target } => {
                if end <= cut {
                    return None;
                }
                let start = (self.at - cut).max_zero();
                let new_end = (end - cut).max(start + Ticks(1));
                Some(Self {
                    id: self.id,
                    at: start,
                    kind: DynamicKind::Crescendo {
                        end: new_end,
                        target,
                    },
                })
            }
            DynamicKind::Decrescendo { end, target } => {
                if end <= cut {
                    return None;
                }
                let start = (self.at - cut).max_zero();
                let new_end = (end - cut).max(start + Ticks(1));
                Some(Self {
                    id: self.id,
                    at: start,
                    kind: DynamicKind::Decrescendo {
                        end: new_end,
                        target,
                    },
                })
            }
            other => {
                if self.at < cut {
                    return None;
                }
                Some(Self {
                    id: self.id,
                    at: self.at - cut,
                    kind: other,
                })
            }
        }
    }
}

/// Non-destructive performance settings for applying a clip's [`DynamicMark`]s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dynamics {
    /// How strongly dynamic markings shape note velocity (and CC11 when `continuous` is on), 0..=1.
    pub amount: f32,
    /// Dynamic range spread across `ppp`..`fff`, 0..=1 (0.6 matches canonical notation steps).
    pub contrast: f32,
    /// Whether to also derive a continuous CC11 (Expression) curve for sustained instruments.
    pub continuous: bool,
}

impl Default for Dynamics {
    fn default() -> Self {
        Self {
            amount: 1.0,
            contrast: 0.6,
            continuous: false,
        }
    }
}

impl Dynamics {
    /// Whether this stage has any audible effect.
    pub fn is_active(&self) -> bool {
        self.amount > 0.0
    }
}

/// Resolved timeline segment for deterministic dynamic evaluation.
#[derive(Copy, Clone, Debug)]
struct ResolvedSegment {
    start: Ticks,
    end: Ticks,
    start_level: f32,
    end_level: f32,
}

/// Pre-resolved dynamic plan built from a clip's [`DynamicMark`] list.
#[derive(Clone, Debug)]
struct DynamicPlan {
    initial_level: f32,
    segments: Vec<ResolvedSegment>,
    accents: Vec<(Ticks, f32)>,
    fp_drops: Vec<(Ticks, f32, f32)>,
}

impl DynamicPlan {
    fn build(marks: &[DynamicMark]) -> Option<Self> {
        if marks.is_empty() {
            return None;
        }
        let mut sorted: Vec<DynamicMark> = marks.to_vec();
        sorted.sort_by_key(|m| {
            let order = match m.kind {
                DynamicKind::Level { .. } => 0u8,
                DynamicKind::FortePiano => 1,
                DynamicKind::Sforzando => 2,
                DynamicKind::Crescendo { .. } | DynamicKind::Decrescendo { .. } => 3,
            };
            (m.at, order, m.id.0)
        });

        let mut segments = Vec::new();
        let mut accents = Vec::new();
        let mut fp_drops = Vec::new();
        let mut prevailing = NEUTRAL_LEVEL;

        // Helper: find an explicit point level mark near a hairpin's end tick.
        let nearby_level = |end: Ticks, skip_idx: usize| -> Option<f32> {
            let lo = (end - HAIRPIN_END_SNAP_BEFORE).max_zero();
            let hi = end + HAIRPIN_END_SNAP_AFTER;
            sorted
                .iter()
                .enumerate()
                .filter(|(j, m)| *j != skip_idx && m.at >= lo && m.at <= hi)
                .filter_map(|(_, m)| match m.kind {
                    DynamicKind::Level { level } => {
                        Some((m.at.raw().abs_diff(end.raw()), level.level()))
                    }
                    DynamicKind::FortePiano => {
                        Some((m.at.raw().abs_diff(end.raw()), DynamicLevel::F.level()))
                    }
                    _ => None,
                })
                .min_by_key(|(dist, _)| *dist)
                .map(|(_, lvl)| lvl)
        };

        for (idx, mark) in sorted.iter().enumerate() {
            match mark.kind {
                DynamicKind::Level { level } => {
                    prevailing = level.level();
                    segments.push(ResolvedSegment {
                        start: mark.at,
                        end: mark.at,
                        start_level: prevailing,
                        end_level: prevailing,
                    });
                }
                DynamicKind::Sforzando => {
                    let peak = (prevailing + DEFAULT_HAIRPIN_DELTA)
                        .max(DynamicLevel::Ff.level())
                        .min(DynamicLevel::Fff.level());
                    accents.push((mark.at, peak));
                }
                DynamicKind::FortePiano => {
                    let attack = DynamicLevel::F.level().max(prevailing);
                    let drop = DynamicLevel::P.level();
                    fp_drops.push((mark.at, attack, drop));
                    prevailing = drop;
                    segments.push(ResolvedSegment {
                        start: mark.at,
                        end: mark.at,
                        start_level: drop,
                        end_level: drop,
                    });
                }
                DynamicKind::Crescendo { end, target } => {
                    let end = end.max(mark.at + Ticks(1));
                    let start_level = prevailing;
                    let end_level = target
                        .map(DynamicLevel::level)
                        .or_else(|| nearby_level(end, idx))
                        .unwrap_or(
                            (start_level + DEFAULT_HAIRPIN_DELTA).min(DynamicLevel::Fff.level()),
                        )
                        .max(start_level);
                    segments.push(ResolvedSegment {
                        start: mark.at,
                        end,
                        start_level,
                        end_level,
                    });
                    prevailing = end_level;
                }
                DynamicKind::Decrescendo { end, target } => {
                    let end = end.max(mark.at + Ticks(1));
                    let start_level = prevailing;
                    let end_level = target
                        .map(DynamicLevel::level)
                        .or_else(|| nearby_level(end, idx))
                        .unwrap_or(
                            (start_level - DEFAULT_HAIRPIN_DELTA).max(DynamicLevel::Ppp.level()),
                        )
                        .min(start_level);
                    segments.push(ResolvedSegment {
                        start: mark.at,
                        end,
                        start_level,
                        end_level,
                    });
                    prevailing = end_level;
                }
            }
        }

        Some(Self {
            initial_level: NEUTRAL_LEVEL,
            segments,
            accents,
            fp_drops,
        })
    }

    /// Evaluates the base dynamic level at `at` (excluding instantaneous `sfz`/`fp` attack spikes).
    fn sustained_level_at(&self, at: Ticks) -> f32 {
        let mut level = self.initial_level;
        for seg in &self.segments {
            if at < seg.start {
                break;
            }
            if seg.end > seg.start && at < seg.end {
                let frac = (at - seg.start).raw() as f32 / (seg.end - seg.start).raw() as f32;
                level = seg.start_level + (seg.end_level - seg.start_level) * frac.clamp(0.0, 1.0);
            } else {
                level = seg.end_level;
            }
        }
        level
    }

    /// Evaluates the attack dynamic level for a note struck at `at`.
    fn attack_level_at(&self, at: Ticks) -> f32 {
        let mut level = self.sustained_level_at(at);
        let window = ACCENT_WINDOW.raw() as u64;
        for &(fp_at, attack, _) in &self.fp_drops {
            if at.raw().abs_diff(fp_at.raw()) <= window {
                level = level.max(attack);
            }
        }
        for &(sfz_at, peak) in &self.accents {
            if at.raw().abs_diff(sfz_at.raw()) <= window {
                level = level.max(peak);
            }
        }
        level
    }
}

/// Applies contrast around [`NEUTRAL_LEVEL`] to get the effective target level in `0.05..=1.0`.
fn contrasted_level(raw_level: f32, contrast: f32) -> f32 {
    let spread = 0.4 + contrast.clamp(0.0, 1.0);
    (NEUTRAL_LEVEL + (raw_level - NEUTRAL_LEVEL) * spread).clamp(0.05, 1.0)
}

/// Shapes a written note velocity toward `target`, keeping `mf` as the identity, preserving
/// relative differences between soft/ghost and accented notes, and keeping `f`/`ff`/`fff` distinct.
fn shape_velocity(written: f32, target: f32, amount: f32) -> f32 {
    let v = written.clamp(0.0, 1.0);
    let shaped = if target <= NEUTRAL_LEVEL {
        v * (target / NEUTRAL_LEVEL)
    } else {
        let linear = v * (target / NEUTRAL_LEVEL);
        let boost = (target - NEUTRAL_LEVEL) / (1.0 - NEUTRAL_LEVEL);
        let soft = v + (1.0 - v) * boost;
        linear.min(soft)
    };
    (v + amount.clamp(0.0, 1.0) * (shaped - v)).clamp(0.0, 1.0)
}

/// Applies a clip's [`DynamicMark`]s non-destructively to performed notes.
///
/// When `settings.continuous` is enabled, attack velocities take half strength while the derived
/// CC11 curve ([`dynamics_expression_points`]) carries the sustained contour so sustained
/// instruments do not double-collapse on `pp` passages.
pub(super) fn apply_dynamics(notes: &mut [Note], marks: &[DynamicMark], settings: &Dynamics) {
    let amount = settings.amount.clamp(0.0, 1.0);
    if amount <= 0.0 || marks.is_empty() {
        return;
    }
    let Some(plan) = DynamicPlan::build(marks) else {
        return;
    };
    let velocity_amount = if settings.continuous {
        amount * 0.5
    } else {
        amount
    };
    for note in notes {
        let raw = plan.attack_level_at(note.start);
        let target = contrasted_level(raw, settings.contrast);
        note.velocity = shape_velocity(note.velocity, target, velocity_amount);
    }
}

/// Evaluates the normalized dynamic level at `at` (for splitting hairpins cleanly across clip cuts).
pub fn dynamic_level_at(marks: &[DynamicMark], at: Ticks) -> DynamicLevel {
    let raw = DynamicPlan::build(marks).map_or(NEUTRAL_LEVEL, |plan| plan.sustained_level_at(at));
    DynamicLevel::nearest(raw)
}

/// Generates clip-relative CC11 (Expression) points from a clip's [`DynamicMark`]s.
///
/// Returns an empty vector when `settings.continuous` is false, `settings.amount <= 0`, or the
/// clip has no dynamic markings.
pub(super) fn dynamics_expression_points(
    marks: &[DynamicMark],
    settings: &Dynamics,
    span: Ticks,
) -> Vec<CurvePoint> {
    let amount = settings.amount.clamp(0.0, 1.0);
    if !settings.continuous || amount <= 0.0 || marks.is_empty() || span <= Ticks::ZERO {
        return Vec::new();
    }
    let Some(plan) = DynamicPlan::build(marks) else {
        return Vec::new();
    };
    let cc_value = |raw: f32| -> f32 {
        let target = contrasted_level(raw, settings.contrast);
        // Scale so mf sits near 0.72 and fff approaches 1.0, blended from 1.0 by `amount`.
        let mapped = (target / 0.90).clamp(0.08, 1.0);
        (1.0 + amount * (mapped - 1.0)).clamp(0.05, 1.0)
    };

    let mut ticks = std::collections::BTreeSet::from([Ticks::ZERO, span]);
    for seg in &plan.segments {
        if seg.start <= span {
            if seg.start > Ticks::ZERO {
                ticks.insert(seg.start - Ticks(1));
            }
            ticks.insert(seg.start);
        }
        if seg.end > seg.start {
            let end = seg.end.min(span);
            let mut t = seg.start;
            while t < end {
                ticks.insert(t);
                t += CONTINUOUS_SAMPLE_STEP;
            }
            ticks.insert(end);
        }
    }
    for &(fp_at, _, _) in &plan.fp_drops {
        if fp_at <= span {
            if fp_at > Ticks::ZERO {
                ticks.insert(fp_at - Ticks(1));
            }
            ticks.insert(fp_at);
            let drop_at = (fp_at + Ticks(crate::time::TICKS_PER_QUARTER / 8)).min(span);
            ticks.insert(drop_at);
        }
    }

    let mut out: Vec<CurvePoint> = Vec::with_capacity(ticks.len());
    for at in ticks {
        let mut raw = plan.sustained_level_at(at);
        for &(fp_at, attack, _) in &plan.fp_drops {
            if at == fp_at {
                raw = raw.max(attack);
            }
        }
        let value = cc_value(raw);
        if out
            .last()
            .is_some_and(|prev| (prev.value - value).abs() < 1e-4 && at < span)
        {
            continue;
        }
        out.push(CurvePoint { at, value });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(pitch: u8, start: i64, velocity: f32) -> Note {
        Note {
            velocity,
            ..Note::new(pitch, Ticks(start), Ticks(480))
        }
    }

    #[test]
    fn levels_order_strictly_from_ppp_to_fff_without_clipping_flat() {
        let settings = Dynamics::default();
        let mut velocities = Vec::new();
        for level in DynamicLevel::ALL {
            let mut notes = vec![note(60, 0, 0.70)];
            let marks = vec![DynamicMark::new(
                DynamicMarkId(1),
                Ticks::ZERO,
                DynamicKind::Level { level },
            )];
            apply_dynamics(&mut notes, &marks, &settings);
            velocities.push(notes[0].velocity);
        }
        for pair in velocities.windows(2) {
            assert!(
                pair[1] > pair[0] + 0.03,
                "expected strictly increasing dynamics: {velocities:?}"
            );
        }
        // mf is exact identity.
        assert!((velocities[4] - 0.70).abs() < 1e-5);
    }

    #[test]
    fn crescendo_interpolates_from_preceding_mark_to_following_mark() {
        let marks = vec![
            DynamicMark::new(
                DynamicMarkId(1),
                Ticks(0),
                DynamicKind::Level {
                    level: DynamicLevel::P,
                },
            ),
            DynamicMark::new(
                DynamicMarkId(2),
                Ticks(960),
                DynamicKind::Crescendo {
                    end: Ticks(2880),
                    target: None,
                },
            ),
            DynamicMark::new(
                DynamicMarkId(3),
                Ticks(2880),
                DynamicKind::Level {
                    level: DynamicLevel::Ff,
                },
            ),
        ];
        let mut notes = vec![
            note(60, 0, 0.70),
            note(60, 960, 0.70),
            note(60, 1920, 0.70),
            note(60, 2880, 0.70),
        ];
        apply_dynamics(&mut notes, &marks, &Dynamics::default());
        assert!((notes[0].velocity - notes[1].velocity).abs() < 1e-5);
        assert!(notes[2].velocity > notes[1].velocity + 0.12);
        assert!(notes[3].velocity > notes[2].velocity + 0.12);
    }

    #[test]
    fn sforzando_accents_one_attack_and_forte_piano_drops_afterwards() {
        let marks = vec![
            DynamicMark::new(
                DynamicMarkId(1),
                Ticks(0),
                DynamicKind::Level {
                    level: DynamicLevel::P,
                },
            ),
            DynamicMark::new(DynamicMarkId(2), Ticks(960), DynamicKind::Sforzando),
            DynamicMark::new(DynamicMarkId(3), Ticks(2880), DynamicKind::FortePiano),
        ];
        let mut notes = vec![
            note(60, 0, 0.70),
            note(60, 960, 0.70),
            note(60, 1920, 0.70),
            note(60, 2880, 0.70),
            note(60, 3840, 0.70),
        ];
        apply_dynamics(&mut notes, &marks, &Dynamics::default());
        assert!(notes[1].velocity > notes[0].velocity + 0.25);
        assert!((notes[2].velocity - notes[0].velocity).abs() < 1e-5);
        assert!(notes[3].velocity > notes[4].velocity + 0.20);
    }

    #[test]
    fn continuous_mode_derives_rising_cc11_curve_across_crescendo() {
        let marks = vec![
            DynamicMark::new(
                DynamicMarkId(1),
                Ticks(0),
                DynamicKind::Level {
                    level: DynamicLevel::Pp,
                },
            ),
            DynamicMark::new(
                DynamicMarkId(2),
                Ticks(0),
                DynamicKind::Crescendo {
                    end: Ticks(3840),
                    target: Some(DynamicLevel::Ff),
                },
            ),
        ];
        let settings = Dynamics {
            amount: 1.0,
            contrast: 0.6,
            continuous: true,
        };
        let points = dynamics_expression_points(&marks, &settings, Ticks(3840));
        assert!(points.len() >= 8);
        assert!(points.first().unwrap().value < 0.40);
        assert!(points.last().unwrap().value > 0.90);
    }

    #[test]
    fn hairpin_splits_cleanly_across_cut() {
        let mark = DynamicMark::new(
            DynamicMarkId(1),
            Ticks(960),
            DynamicKind::Crescendo {
                end: Ticks(3840),
                target: Some(DynamicLevel::F),
            },
        );
        let left = mark.before(Ticks(1920)).unwrap();
        let right = mark.after(Ticks(1920)).unwrap();
        assert_eq!(left.at, Ticks(960));
        assert_eq!(left.end(), Ticks(1920));
        assert_eq!(right.at, Ticks(0));
        assert_eq!(right.end(), Ticks(1920));
    }
}
