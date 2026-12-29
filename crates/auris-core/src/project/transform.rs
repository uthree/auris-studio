//! Non-destructive changes to how a clip's notes are performed.
//!
//! A [`NoteTransform`] never touches the notes a clip stores. It is applied as the clip answers
//! [`sounding_notes`](super::MidiClip::sounding_notes), so the renderer and the MIDI writer hear
//! it and the piano roll keeps showing the text that was written — the score does not change, and
//! this is the performer's half of that contract. Everything random draws from a seed the
//! transform stores, so the same file is the same performance on every open; and the humanisation
//! is applied *after* looping is expanded, keyed by the pass, so a two-bar loop does not repeat
//! its own accidents every two bars the way a baked wobble would.

use serde::{Deserialize, Serialize};

use crate::rng::{Key, Rng};
use crate::time::{TICKS_PER_QUARTER, Ticks};

use super::clip::Note;
use super::recipe::Subdivision;

/// Nominal timing scale at full humanisation, in milliseconds. Each independent layer uses
/// this standard deviation; their weighted mixture is smoother and has lower variance.
const WANDER_MS: f32 = 6.0;

/// How far a note's velocity wanders at full humanisation, as a standard deviation on the
/// 0-to-1 scale. Calibrated alongside [`WANDER_MS`].
const VELOCITY_WANDER: f32 = 0.06;

/// One non-destructive change to how a clip's notes are performed.
///
/// Stored on the clip in a stack and applied in order to a private copy of the phrase. The
/// stack changes what is *heard* — playback and export both — while the notes the piano roll
/// shows stay exactly as written. Freezing the stack writes what is heard into the text and
/// clears it, the same trade [`freezing a recipe`](super::ClipRecipe) makes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NoteTransform {
    /// Delays the offbeats, turning a straight grid into a groove.
    ///
    /// Only notes sitting on the half-step grid move — anything already off the grid is left
    /// where the player put it.
    Swing {
        /// Where the offbeat lands within its pair of steps, as a percentage. 50 is straight,
        /// 67 is about a triplet feel, and values are read clamped to 50..=75.
        percent: u8,
        /// The grid whose offbeats are delayed. Triplet grids do not swing.
        subdivision: Subdivision,
    },
    /// Shortens every note, detaching legato playing into separate strokes.
    Gate {
        /// Fraction of each note's written length that is held, read clamped to 0.05..=1.0.
        /// A note never shrinks below one tick.
        amount: f32,
    },
    /// Pedals through each harmony and changes the pedal where the harmony changes.
    ///
    /// Also writes controller 64 alongside the lengthened notes so instruments with dampers
    /// hear sympathetic resonance.
    Pedal {
        /// How far towards the next change each release is carried, from 0 (off) to 1 (full).
        amount: f32,
    },
    /// Independent timing/velocity wander, phrase dynamics, ensemble motion and push/lay-back.
    Expression {
        /// The performance settings; the score stays unchanged.
        settings: super::Expression,
    },
    /// Deterministic score-reading performance: melodic contour, chord voicing, articulation
    /// and pitch-register velocity balance.
    Interpretation {
        /// Score-reading performance strengths.
        settings: super::Interpretation,
    },
    /// Applies the clip's score dynamic markings (`pp`..`ff`, `sfz`, `fp`, hairpins).
    Dynamics {
        /// How strongly dynamic markings shape note velocity and optional continuous CC11.
        settings: super::Dynamics,
    },
    /// Chord strokes and metrical strumming, including rolled chords, air strokes and accents.
    Strum {
        /// Right-hand / chord-roll performance settings.
        settings: super::Strum,
    },
    /// Seeded ghost notes and brushes on the musical grid.
    Ghost {
        /// The performance settings, including the stored random seed.
        settings: super::GhostNotes,
    },
    /// Adds a harmony voice following the song's scale, active chord, or a fixed interval.
    Harmonize {
        /// Interval, harmonic mode, level, and voicing settings.
        settings: super::Harmonize,
    },
    /// Turns held chords into rhythmic arpeggio patterns on a step grid.
    Arpeggiate {
        /// Rate, pitch order, octave span, gate, and reset settings.
        settings: super::Arpeggiate,
    },
    /// Subdivides sustained notes into rhythmic repetitions or rolls.
    NoteRepeat {
        /// Step rate, minimum note length, gate, and velocity curve settings.
        settings: super::NoteRepeat,
    },
    /// Derived channel pitch and timbre gestures, evaluated after the note stages.
    Pitch {
        /// Scoop, vibrato, fall, melodic connections, intonation and velocity-mapped brightness.
        settings: super::PitchPerformance,
    },
    /// Performs only notes belonging to one independent drum writer in a shared kit clip.
    ForDrumVoice {
        /// The part name recorded on [`Note::drum_voice`].
        voice: String,
        /// The voice's transforms, applied in order before the following clip transforms.
        transforms: Vec<NoteTransform>,
    },
}

/// The pitch order of a chord stroke.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeDirection {
    /// Strike the lowest pitch first.
    LowToHigh,
    /// Strike the highest pitch first.
    HighToLow,
    /// Alternate low-to-high and high-to-low on successive chord attacks.
    Alternate,
}

/// Performs one note through local transforms in a stack (`Swing`, `Gate`, and `ForDrumVoice`).
///
/// Phrase-level stages (`Expression`, `Interpretation`, `Strum`, `Ghost`, `Pedal`, `Pitch`)
/// require [`super::performed_notes`].
pub fn performed(mut note: Note, transforms: &[NoteTransform], _pass: u64, _bpm: f64) -> Note {
    for transform in transforms {
        note = match transform {
            NoteTransform::Pitch { .. }
            | NoteTransform::Expression { .. }
            | NoteTransform::Interpretation { .. }
            | NoteTransform::Dynamics { .. }
            | NoteTransform::Strum { .. }
            | NoteTransform::Ghost { .. }
            | NoteTransform::Harmonize { .. }
            | NoteTransform::Arpeggiate { .. }
            | NoteTransform::NoteRepeat { .. }
            | NoteTransform::Pedal { .. } => note,
            NoteTransform::ForDrumVoice { voice, transforms } => {
                if note.drum_voice == *voice {
                    performed(note, transforms, _pass, _bpm)
                } else {
                    note
                }
            }
            NoteTransform::Swing {
                percent,
                subdivision,
            } => swung(note, *percent, *subdivision),
            NoteTransform::Gate { amount } => gated(note, *amount),
        };
    }
    note
}

/// Migrates a pre-v42 JSON array of [`NoteTransform`] entries in place into the simplified
/// transform schema.
///
/// Returns the total semitone offset from any removed legacy `transpose` stages so callers can
/// bake it into the clip's stored notes.
pub fn migrate_transforms_json(transforms: &mut Vec<serde_json::Value>) -> i32 {
    use serde_json::{Value, json};

    let mut transposed_semitones: i32 = 0;
    let mut out: Vec<Value> = Vec::with_capacity(transforms.len());

    // Helper indices to merge legacy contour/voicing/articulate or lean into one stage.
    let mut interp_idx: Option<usize> = None;
    let mut expr_idx: Option<usize> = None;

    for mut stage in std::mem::take(transforms) {
        let kind = stage
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        match kind.as_str() {
            "swing" | "gate" | "pedal" | "strum" | "ghost" | "harmonize" | "arpeggiate"
            | "note_repeat" | "pitch" => {
                out.push(stage);
            }
            "expression" => {
                if let Some(idx) = expr_idx {
                    // Merge into already-created expression stage (preserving existing delay_ms if zero).
                    if let (Some(dst), Some(src)) = (
                        out[idx].get_mut("settings").and_then(Value::as_object_mut),
                        stage.get("settings").and_then(Value::as_object),
                    ) {
                        for (k, v) in src {
                            if k == "delay_ms" {
                                let cur =
                                    dst.get("delay_ms").and_then(Value::as_f64).unwrap_or(0.0);
                                let add = v.as_f64().unwrap_or(0.0);
                                dst.insert(
                                    "delay_ms".into(),
                                    json!((cur + add).clamp(-50.0, 50.0)),
                                );
                            } else {
                                dst.insert(k.clone(), v.clone());
                            }
                        }
                    }
                } else {
                    expr_idx = Some(out.len());
                    out.push(stage);
                }
            }
            "interpretation" => {
                if let Some(idx) = interp_idx {
                    if let (Some(dst), Some(src)) = (
                        out[idx].get_mut("settings").and_then(Value::as_object_mut),
                        stage.get("settings").and_then(Value::as_object),
                    ) {
                        for (k, v) in src {
                            dst.insert(k.clone(), v.clone());
                        }
                    }
                } else {
                    interp_idx = Some(out.len());
                    out.push(stage);
                }
            }
            "humanize" => {
                let amount = stage.get("amount").and_then(Value::as_f64).unwrap_or(0.0);
                let seed = stage.get("seed").and_then(Value::as_u64).unwrap_or(0);
                if let Some(idx) = expr_idx {
                    if let Some(dst) = out[idx].get_mut("settings").and_then(Value::as_object_mut) {
                        dst.insert("timing".into(), json!(amount));
                        dst.insert("velocity".into(), json!(amount));
                        dst.insert("seed".into(), json!(seed));
                    }
                } else {
                    expr_idx = Some(out.len());
                    out.push(json!({
                        "kind": "expression",
                        "settings": {
                            "timing": amount,
                            "velocity": amount,
                            "seed": seed
                        }
                    }));
                }
            }
            "lean" => {
                // Convert ticks at 120 BPM nominal (960 ticks = 500 ms), clamped to ±50 ms.
                let ticks = stage.get("ticks").and_then(Value::as_i64).unwrap_or(0);
                let delay_ms = (ticks as f64 * 500.0 / TICKS_PER_QUARTER as f64).clamp(-50.0, 50.0);
                if let Some(idx) = expr_idx {
                    if let Some(dst) = out[idx].get_mut("settings").and_then(Value::as_object_mut) {
                        let cur = dst.get("delay_ms").and_then(Value::as_f64).unwrap_or(0.0);
                        dst.insert(
                            "delay_ms".into(),
                            json!((cur + delay_ms).clamp(-50.0, 50.0)),
                        );
                    }
                } else {
                    expr_idx = Some(out.len());
                    out.push(json!({
                        "kind": "expression",
                        "settings": {
                            "delay_ms": delay_ms
                        }
                    }));
                }
            }
            "brush" => {
                let amount = stage.get("amount").and_then(Value::as_f64).unwrap_or(0.0);
                if amount > 0.0 {
                    out.push(json!({
                        "kind": "ghost",
                        "settings": {
                            "density": 1.0,
                            "velocity": (0.3 * amount).clamp(0.0, 1.0),
                            "pattern": "sixteenths",
                            "preserve_rests": false
                        }
                    }));
                }
            }
            "stroke" => {
                let spread_ms = stage
                    .get("spread_ms")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let direction = stage
                    .get("direction")
                    .cloned()
                    .unwrap_or_else(|| json!("alternate"));
                if spread_ms > 0.0 {
                    out.push(json!({
                        "kind": "strum",
                        "settings": {
                            "spread_ms": spread_ms,
                            "direction": direction,
                            "clock": "attacks",
                            "variation": 0.0
                        }
                    }));
                }
            }
            "sustain" => {
                let ticks = stage.get("ticks").and_then(Value::as_i64).unwrap_or(0);
                if ticks > 0 {
                    let amount = (ticks as f64 / (2 * TICKS_PER_QUARTER) as f64).clamp(0.15, 1.0);
                    out.push(json!({
                        "kind": "pedal",
                        "amount": amount
                    }));
                }
            }
            "contour" | "voicing" | "articulate" => {
                let amount = stage.get("amount").and_then(Value::as_f64).unwrap_or(0.0);
                if amount > 0.0 {
                    if let Some(idx) = interp_idx {
                        if let Some(dst) =
                            out[idx].get_mut("settings").and_then(Value::as_object_mut)
                        {
                            dst.insert(kind, json!(amount));
                        }
                    } else {
                        interp_idx = Some(out.len());
                        let mut obj = serde_json::Map::new();
                        obj.insert(kind, json!(amount));
                        out.push(json!({
                            "kind": "interpretation",
                            "settings": Value::Object(obj)
                        }));
                    }
                }
            }
            "transpose" => {
                transposed_semitones +=
                    stage.get("semitones").and_then(Value::as_i64).unwrap_or(0) as i32;
            }
            "for_drum_voice" => {
                if let Some(nested) = stage.get_mut("transforms").and_then(Value::as_array_mut) {
                    let _ = migrate_transforms_json(nested);
                }
                out.push(stage);
            }
            // Removed legacy variants with no direct replacement: drop safely.
            "octaves" | "slide" | "mute" | "groove" => {}
            _ => {
                out.push(stage);
            }
        }
    }

    *transforms = out;
    transposed_semitones
}

pub(super) fn humanized_axes(
    mut note: Note,
    timing_amount: f32,
    velocity_amount: f32,
    seed: u64,
    pass: u64,
    bpm: f64,
) -> Note {
    let timing_amount = timing_amount.clamp(0.0, 1.0);
    let velocity_amount = velocity_amount.clamp(0.0, 1.0);
    if timing_amount <= 0.0 && velocity_amount <= 0.0 {
        return note;
    }
    let mut rng = Rng::stream(
        seed,
        &[
            Key::Word("humanize"),
            Key::Index(pass),
            Key::Index(note.start.raw().max(0) as u64),
            Key::Index(u64::from(note.pitch)),
        ],
    );
    let ticks_per_ms = (TICKS_PER_QUARTER as f64 * bpm.max(0.0) / 60_000.0) as f32;
    let position = note.start.raw().max(0) as f64 / TICKS_PER_QUARTER as f64;
    let timing = layered_wander(seed, pass, position, "timing", rng.jitter(1.0));
    let velocity = layered_wander(seed, pass, position, "velocity", rng.jitter(1.0));
    let wander = timing * WANDER_MS * timing_amount * ticks_per_ms;
    note.start = (note.start + Ticks(wander.round() as i64)).max_zero();
    let scale = 1.0 + velocity * VELOCITY_WANDER * velocity_amount;
    note.velocity = (note.velocity * scale).clamp(0.0, 1.0);
    note
}

/// Smooth four-beat and one-beat gestures plus a smaller independent note residual.
fn layered_wander(seed: u64, pass: u64, position: f64, channel: &'static str, local: f32) -> f32 {
    let smooth = |width: u64| {
        let at = position / width as f64;
        let cell = at.floor() as u64;
        let fraction = at.fract() as f32;
        let weight = fraction * fraction * (3.0 - 2.0 * fraction);
        let draw = |index| {
            Rng::stream(
                seed,
                &[
                    Key::Word("performance_gesture"),
                    Key::Word(channel),
                    Key::Index(pass),
                    Key::Index(width),
                    Key::Index(index),
                ],
            )
            .jitter(1.0)
        };
        draw(cell) * (1.0 - weight) + draw(cell + 1) * weight
    };
    0.55 * smooth(4) + 0.30 * smooth(1) + 0.15 * local
}

/// The delay, applied to exact offbeat hits only.
fn swung(mut note: Note, percent: u8, subdivision: Subdivision) -> Note {
    note.start = swing_position(note.start, percent, subdivision);
    note
}

/// Where swing puts a position written on its grid.
pub fn swing_position(position: Ticks, percent: u8, subdivision: Subdivision) -> Ticks {
    if subdivision.is_triplet() {
        return position;
    }
    let percent = percent.clamp(50, 75);
    let step = TICKS_PER_QUARTER / i64::from(subdivision.steps_per_beat());
    let pair = step * 2;
    let within = position.raw().rem_euclid(pair);
    if within % (step / 2).max(1) != 0 {
        return position;
    }
    let landed = (pair as f64 * f64::from(percent) / 100.0).round();
    let moved = if within <= step {
        within as f64 * landed / step as f64
    } else {
        landed + (within - step) as f64 * (pair as f64 - landed) / step as f64
    };
    Ticks(position.raw() - within + moved.round() as i64)
}

/// The shortening, floored at one tick so a note cannot vanish.
fn gated(mut note: Note, amount: f32) -> Note {
    let amount = amount.clamp(0.05, 1.0);
    note.length = Ticks(((note.length.raw() as f32 * amount).round() as i64).max(1));
    note
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Expression, PerformanceContext, performed_notes};
    use crate::time::SignatureMap;

    fn note(pitch: u8, start: i64, length: i64) -> Note {
        Note {
            velocity: 0.8,
            ..Note::new(pitch, Ticks(start), Ticks(length))
        }
    }

    fn run_one(n: Note, stack: &[NoteTransform], pass: u64, bpm: f64) -> Note {
        let signatures = SignatureMap::default();
        performed_notes(
            vec![n],
            stack,
            PerformanceContext {
                bpm,
                pass,
                start: Ticks::ZERO,
                length: Ticks(200_000),
                signatures: &signatures,
                dynamics: &[],
                harmony: None,
            },
        )
        .into_iter()
        .next()
        .unwrap()
    }

    fn humanize_stage(amount: f32, seed: u64) -> NoteTransform {
        NoteTransform::Expression {
            settings: Expression {
                timing: amount,
                velocity: amount,
                seed,
                ..Expression::default()
            },
        }
    }

    #[test]
    fn nearby_notes_share_a_gesture_but_keep_independent_residuals() {
        let mut near = 0.0;
        let mut far = 0.0;
        let mut pitch_difference = 0.0;
        for seed in 0..512 {
            let stack = [humanize_stage(1.0, seed)];
            let a = run_one(note(60, 3840, 240), &stack, 0, 120.0);
            let b = run_one(note(62, 3900, 240), &stack, 0, 120.0);
            let c = run_one(note(62, 15360, 240), &stack, 0, 120.0);
            let chord = run_one(note(67, 3840, 240), &stack, 0, 120.0);
            near += (a.velocity - b.velocity).powi(2);
            far += (a.velocity - c.velocity).powi(2);
            pitch_difference += (a.velocity - chord.velocity).abs();
        }
        assert!(near < far * 0.2, "near {near}, far {far}");
        assert!(
            pitch_difference > 0.1,
            "chords lost all individual variation"
        );
    }

    #[test]
    fn the_shared_gesture_is_continuous_at_beat_and_phrase_boundaries() {
        for seed in 0..32 {
            for boundary in [1.0, 4.0, 8.0] {
                let before = layered_wander(seed, 0, boundary - 0.0001, "timing", 0.0);
                let after = layered_wander(seed, 0, boundary + 0.0001, "timing", 0.0);
                assert!((before - after).abs() < 0.001);
            }
        }
    }

    #[test]
    fn humanizing_a_quiet_ornament_does_not_raise_it_to_a_fixed_velocity_floor() {
        let mut quiet = note(60, 960, 20);
        quiet.velocity = 0.005;
        for seed in 0..32 {
            let heard = run_one(quiet.clone(), &[humanize_stage(1.0, seed)], 0, 120.0);
            assert!((0.004..0.006).contains(&heard.velocity));
        }
    }

    #[test]
    fn an_empty_stack_is_the_identity() {
        let original = note(60, 480, 240);
        assert_eq!(performed(original.clone(), &[], 0, 120.0), original);
    }

    #[test]
    fn kit_performance_follows_the_writer_even_when_two_voices_share_a_pitch() {
        let stack = vec![
            NoteTransform::ForDrumVoice {
                voice: "backbeat".into(),
                transforms: vec![NoteTransform::Expression {
                    settings: Expression {
                        delay_ms: 5.0,
                        ..Expression::default()
                    },
                }],
            },
            NoteTransform::ForDrumVoice {
                voice: "timekeeper".into(),
                transforms: vec![NoteTransform::Expression {
                    settings: Expression {
                        delay_ms: -4.0,
                        ..Expression::default()
                    },
                }],
            },
        ];
        // At 120 BPM, 5 ms = 10 ticks, -4 ms = -8 ticks.
        for (voice, expected) in [("backbeat", 490), ("timekeeper", 472), ("", 480)] {
            let mut original = note(60, 480, 120);
            original.drum_voice = voice.into();
            assert_eq!(run_one(original, &stack, 0, 120.0).start, Ticks(expected));
        }
        let stored = serde_json::to_string(&stack).unwrap();
        assert_eq!(
            serde_json::from_str::<Vec<NoteTransform>>(&stored).unwrap(),
            stack
        );
    }

    #[test]
    fn humanize_wanders_within_three_sigma_of_the_dial() {
        let stack = [humanize_stage(1.0, 3)];
        let mut moved = 0;
        for start in (0..96_000).step_by(240) {
            let played = run_one(note(60, start, 240), &stack, 0, 120.0);
            let offset = (played.start.raw() - start).abs();
            assert!(offset <= 35, "note at {start} wandered {offset} ticks");
            if offset > 0 {
                moved += 1;
            }
            assert!((0.05..=1.0).contains(&played.velocity));
        }
        assert!(moved > 300, "only {moved} of 400 notes moved at full dial");
    }

    #[test]
    fn each_loop_pass_is_loose_in_its_own_way() {
        let stack = [humanize_stage(1.0, 5)];
        let passes: Vec<Ticks> = (0..8)
            .map(|pass| run_one(note(60, 480, 240), &stack, pass, 120.0).start)
            .collect();
        let mut distinct = passes.clone();
        distinct.sort();
        distinct.dedup();
        assert!(
            distinct.len() > 1,
            "every pass wobbled identically: {passes:?}"
        );
    }

    #[test]
    fn swing_delays_the_offbeat_and_leaves_the_downbeat() {
        let stack = [NoteTransform::Swing {
            percent: 67,
            subdivision: Subdivision::Eighth,
        }];
        let offbeat = performed(note(60, 480, 240), &stack, 0, 120.0);
        assert_eq!(offbeat.start, Ticks(643));
        let downbeat = performed(note(60, 0, 240), &stack, 0, 120.0);
        assert_eq!(downbeat.start, Ticks::ZERO);
        let played = performed(note(60, 500, 240), &stack, 0, 120.0);
        assert_eq!(played.start, Ticks(500));
    }

    #[test]
    fn eighth_swing_carries_the_sixteenths_between_the_eighths() {
        let stack = [NoteTransform::Swing {
            percent: 57,
            subdivision: Subdivision::Eighth,
        }];
        let starts: Vec<_> = [0, 240, 480, 720, 960]
            .into_iter()
            .map(|start| {
                performed(note(60, start, 120), &stack, 0, 120.0)
                    .start
                    .raw()
            })
            .collect();
        assert_eq!(starts, [0, 274, 547, 754, 960]);
    }

    #[test]
    fn swing_at_fifty_is_straight_and_triplets_do_not_swing() {
        let straight = [NoteTransform::Swing {
            percent: 50,
            subdivision: Subdivision::Sixteenth,
        }];
        let original = note(60, 240, 120);
        assert_eq!(performed(original.clone(), &straight, 0, 120.0), original);
        let triplet = [NoteTransform::Swing {
            percent: 70,
            subdivision: Subdivision::EighthTriplet,
        }];
        let on_triplet = note(60, 320, 160);
        assert_eq!(
            performed(on_triplet.clone(), &triplet, 0, 120.0),
            on_triplet
        );
    }

    #[test]
    fn gate_shortens_but_never_erases() {
        let half = [NoteTransform::Gate { amount: 0.5 }];
        assert_eq!(
            performed(note(60, 0, 480), &half, 0, 120.0).length,
            Ticks(240)
        );
        let tight = [NoteTransform::Gate { amount: 0.05 }];
        assert_eq!(performed(note(60, 0, 4), &tight, 0, 120.0).length, Ticks(1));
    }

    #[test]
    fn legacy_transforms_migrate_cleanly_into_the_simplified_schema() {
        let mut raw: Vec<serde_json::Value> = serde_json::from_str(
            r#"[
                {"kind":"humanize","amount":0.4,"seed":7},
                {"kind":"lean","ticks":10},
                {"kind":"brush","amount":0.5},
                {"kind":"stroke","spread_ms":12.0,"direction":"low_to_high"},
                {"kind":"sustain","ticks":960},
                {"kind":"contour","amount":0.5},
                {"kind":"voicing","amount":0.6},
                {"kind":"articulate","amount":0.7},
                {"kind":"transpose","semitones":12},
                {"kind":"octaves","above":0.5,"below":0.0},
                {"kind":"mute","amount":0.3},
                {"kind":"slide","amount":0.2}
            ]"#,
        )
        .unwrap();
        let transpose = migrate_transforms_json(&mut raw);
        assert_eq!(transpose, 12);
        let parsed: Vec<NoteTransform> =
            serde_json::from_value(serde_json::Value::Array(raw)).unwrap();
        assert_eq!(parsed.len(), 5);
        assert!(matches!(
            &parsed[0],
            NoteTransform::Expression { settings }
                if (settings.timing - 0.4).abs() < 1e-5 && settings.delay_ms > 5.0 && settings.seed == 7
        ));
        assert!(matches!(&parsed[1], NoteTransform::Ghost { .. }));
        assert!(matches!(&parsed[2], NoteTransform::Strum { .. }));
        assert!(
            matches!(&parsed[3], NoteTransform::Pedal { amount } if (*amount - 0.5).abs() < 1e-5)
        );
        assert!(matches!(
            &parsed[4],
            NoteTransform::Interpretation { settings }
                if (settings.contour - 0.5).abs() < 1e-5
                    && (settings.voicing - 0.6).abs() < 1e-5
                    && (settings.articulate - 0.7).abs() < 1e-5
        ));
    }
}
