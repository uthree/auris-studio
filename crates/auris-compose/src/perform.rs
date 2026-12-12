//! The performance a written part starts with.
//!
//! The composer installs [`NoteTransform::Expression`] on finished clips rather than baking feel
//! into the written notes, so the piano roll stays on the grid, a person can adjust feel without
//! rewriting, and looped clips vary across passes.
//!
//! Two rules hold:
//!
//! * **A drum does not wander.** Everything else is loose *against* somebody keeping the time,
//!   so a drum part gets a deliberate push/lay-back (`delay_ms`) and zero wander.
//! * **A lean is not a wobble.** Hat slightly early, snare slightly late, expressed via
//!   `Expression::delay_ms`.

use auris_core::{ClipPreset, Expression, NoteTransform};

use crate::phrase::roles_of;
use crate::spec::Role;

/// Default looseness for standalone generated clips.
const DEFAULT_LOOSENESS: f32 = 0.25;

/// Deliberate push (negative) or lay-back (positive) at full looseness, in milliseconds.
///
/// Equivalent to the historical 120 BPM ticks (-8, -4, +6, +10 ticks).
fn lean_ms(role: Role) -> f32 {
    match role {
        Role::Hat => -4.2,
        Role::Melody | Role::Arp => -2.1,
        Role::Bass => 3.1,
        Role::Snare => 5.2,
        _ => 0.0,
    }
}

/// The transforms one part starts with.
pub fn part_performance(role: Role, looseness: f32, seed: u64) -> Vec<NoteTransform> {
    let looseness = looseness.clamp(0.0, 1.0);
    if looseness <= 0.0 {
        return Vec::new();
    }
    let delay_ms = (lean_ms(role) * looseness * 10.0).round() / 10.0;
    let wander = if role.is_drum() { 0.0 } else { looseness };
    if delay_ms == 0.0 && wander == 0.0 {
        return Vec::new();
    }
    vec![NoteTransform::Expression {
        settings: Expression {
            timing: wander,
            velocity: wander,
            delay_ms,
            seed,
            ..Expression::default()
        },
    }]
}

/// The transforms a clip generated from a recipe starts with.
pub fn clip_performance(preset: ClipPreset, seed: u64) -> Vec<NoteTransform> {
    let looseness = DEFAULT_LOOSENESS;
    match roles_of(preset) {
        [role] => part_performance(*role, looseness, seed),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pitched_part_leans_and_wanders_in_one_expression_stage() {
        let stack = part_performance(Role::Bass, 1.0, 42);
        assert_eq!(
            stack,
            vec![NoteTransform::Expression {
                settings: Expression {
                    timing: 1.0,
                    velocity: 1.0,
                    delay_ms: 3.1,
                    seed: 42,
                    ..Expression::default()
                },
            }]
        );
    }

    #[test]
    fn a_drum_leans_but_never_wanders() {
        let hat = part_performance(Role::Hat, 1.0, 7);
        assert_eq!(
            hat,
            vec![NoteTransform::Expression {
                settings: Expression {
                    timing: 0.0,
                    velocity: 0.0,
                    delay_ms: -4.2,
                    seed: 7,
                    ..Expression::default()
                },
            }]
        );
        assert!(
            part_performance(Role::Kick, 1.0, 7).is_empty(),
            "the kick neither leans nor wanders"
        );
    }

    #[test]
    fn the_lean_scales_with_the_looseness_and_zero_is_the_machine() {
        let half = part_performance(Role::Snare, 0.5, 7);
        assert_eq!(
            half,
            vec![NoteTransform::Expression {
                settings: Expression {
                    timing: 0.0,
                    velocity: 0.0,
                    delay_ms: 2.6,
                    seed: 7,
                    ..Expression::default()
                },
            }]
        );
        assert!(part_performance(Role::Melody, 0.0, 7).is_empty());
    }

    #[test]
    fn a_generated_clip_starts_at_the_default_looseness() {
        let lead = clip_performance(ClipPreset::Lead, 3);
        assert!(matches!(
            lead.as_slice(),
            [NoteTransform::Expression { settings }]
                if (settings.timing - DEFAULT_LOOSENESS).abs() < 1e-6
                    && (settings.velocity - DEFAULT_LOOSENESS).abs() < 1e-6
                    && settings.delay_ms < 0.0
                    && settings.seed == 3
        ));
        assert!(clip_performance(ClipPreset::Drums, 3).is_empty());
        assert!(matches!(
            clip_performance(ClipPreset::Hat, 3).as_slice(),
            [NoteTransform::Expression { settings }] if settings.delay_ms < 0.0 && settings.timing == 0.0
        ));
    }
}
