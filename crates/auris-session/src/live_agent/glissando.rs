//! The agent's door to glissandi: runs written on an instrument clip as a line through time and
//! pitch, whose notes are struck at performance time rather than stored.
//!
//! Positions are song bar and beat, the units `edit_notes` takes, and are converted to the clip's
//! own ticks here; the line itself is the session's [`auris_core::Glissando`].
use super::*;
use auris_core::{Glissando, GlissandoId, PitchClasses};

/// The most points one line may carry.
const MOST_POINTS: usize = 64;

/// One corner of a glissando line.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Point {
    /// 1-based song bar (not counted from the clip).
    #[schemars(range(min = 1))]
    pub bar: u32,
    /// 1-based beat of bar, fractional allowed.
    #[serde(default = "first_beat")]
    pub beat: f64,
    /// MIDI pitch 0..127 the line passes through here; fractional values lie between keys.
    #[schemars(range(min = 0.0, max = 127.0))]
    pub pitch: f32,
}

fn first_beat() -> f64 {
    1.0
}

/// A common set of keys a run strikes.
#[derive(Copy, Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepSet {
    /// C D E F G A B, a pianist's glissando.
    White,
    /// C# D# F# G# A#.
    Black,
    /// All twelve pitch classes.
    Chromatic,
    /// The song's diatonic key scale at the line's start (natural minor in minor keys — 7 pitch
    /// classes), read once and stored as its pitch classes. Over minor-key dominants (e.g. V7) or
    /// with high `legato` (ringing harp runs), full 7-note scales can clash on semitones or omit
    /// the leading tone; prefer `chord` or an explicit 3..5-note pitch-class array there.
    Key,
    /// The chord sounding at the line's start from the harmony track (falling back to `key` when
    /// no chord is written there), read once and stored as its pitch classes. Prefer this over
    /// `key` on minor-key dominants and high-legato ringing runs so adjacent semitones do not mud.
    Chord,
}

/// Which pitch classes a run strikes: a named set, or the classes themselves.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Steps {
    /// white, black, chromatic, key or chord.
    Named(StepSet),
    /// Pitch classes, C=0 .. B=11, such as `[0, 2, 4, 7, 9]` for a C major pentatonic run or `[3, 6, 9, 11]` for B7.
    Classes(#[schemars(length(min = 1, max = 12))] Vec<u8>),
}

/// What edit_glissando does.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// List the clip's lines with their points, pitch classes, force, legato and how many notes each strikes, and the revision writes need.
    Read,
    /// Without glissando, draw a new line from path and steps; velocity and legato default to 0.7 and 1. With glissando, reshape that line: omitted fields keep their value and path replaces every point.
    Write {
        /// Line ID from read or an earlier write; omit to draw a new line.
        glissando: Option<u64>,
        /// 2..64 points in time order at distinct positions inside the clip.
        #[schemars(length(min = 2, max = 64))]
        path: Option<Vec<Point>>,
        /// Which keys the run strikes.
        steps: Option<Steps>,
        /// Force of the first note, 0..1.
        #[schemars(range(min = 0.0, max = 1.0))]
        velocity: Option<f32>,
        /// Force of the last note, 0..1; notes between move in a straight line. Follows velocity unless named.
        #[schemars(range(min = 0.0, max = 1.0))]
        velocity_end: Option<f32>,
        /// Each note's length as a multiple of the time to the next, 0.1..8: 1 legato, below detached, above ringing into one another.
        #[schemars(range(min = 0.1, max = 8.0))]
        legato: Option<f32>,
    },
    /// Take a line off the clip; its run stops sounding.
    Remove {
        /// Line ID from read or write.
        glissando: u64,
    },
    /// Write the line's run into the clip as ordinary notes and take the line off. The clip sounds the same; read_notes then lists the notes.
    Bake {
        /// Line ID from read or write.
        glissando: u64,
    },
}

impl Operation {
    /// Whether this can change the document.
    pub fn is_mutating(&self) -> bool {
        !matches!(self, Self::Read)
    }
}

/// The force and hold an operation supplies, each checked against its range.
struct Touch {
    velocity: Option<f32>,
    velocity_end: Option<f32>,
    legato: Option<f32>,
}

impl Touch {
    fn check(&self) -> Result<(), String> {
        for (name, value) in [
            ("velocity", self.velocity),
            ("velocity_end", self.velocity_end),
        ] {
            if value.is_some_and(|value| !(0.0..=1.0).contains(&value)) {
                return Err(format!("{name} is normalized 0..1, never MIDI 0..127"));
            }
        }
        if self
            .legato
            .is_some_and(|legato| !Glissando::LEGATO_RANGE.contains(&legato))
        {
            return Err("legato runs from 0.1 to 8".into());
        }
        Ok(())
    }

    fn apply(&self, line: &mut Glissando) {
        if let Some(velocity) = self.velocity {
            line.velocity = velocity;
            // A run given one force is struck evenly unless the end is named too.
            if self.velocity_end.is_none() {
                line.velocity_end = velocity;
            }
        }
        if let Some(velocity_end) = self.velocity_end {
            line.velocity_end = velocity_end;
        }
        if let Some(legato) = self.legato {
            line.legato = legato;
        }
    }
}

impl Session {
    /// The clip's span in song ticks, once it is known to be a note clip.
    fn glissando_span(&self, clip: ClipId) -> Result<(Ticks, Ticks), String> {
        let (_, midi) = self
            .project()
            .midi_clip(clip)
            .ok_or_else(|| format!("clip {} is not a note clip from inspect_project", clip.0))?;
        Ok((midi.start, midi.start + midi.length))
    }

    /// Song positions to the clip's own ticks, refused outside the clip or out of order.
    fn glissando_path(&self, clip: ClipId, points: &[Point]) -> Result<Vec<CurvePoint>, String> {
        if !(2..=MOST_POINTS).contains(&points.len()) {
            return Err(format!("A line needs 2..{MOST_POINTS} points"));
        }
        let (start, end) = self.glissando_span(clip)?;
        let mut path = Vec::with_capacity(points.len());
        for point in points {
            if point.bar == 0 || !point.beat.is_finite() || point.beat < 1.0 {
                return Err("bar and beat are 1-based".into());
            }
            if !point.pitch.is_finite() || !(0.0..=127.0).contains(&point.pitch) {
                return Err("pitch is a MIDI pitch 0..127".into());
            }
            let at = self.project().signatures.position(point.bar, point.beat);
            if at < start || at > end {
                let (bar, beat) = comments::musical(self.project(), start);
                let (end_bar, end_beat) = comments::musical(self.project(), end);
                return Err(format!(
                    "Point at bar {} beat {} is outside clip {}, which spans bar {bar} beat {beat} to bar {end_bar} beat {end_beat}",
                    point.bar, point.beat, clip.0
                ));
            }
            let at = at - start;
            if path.last().is_some_and(|last: &CurvePoint| last.at >= at) {
                return Err("Points must move forward in time, each at a later position".into());
            }
            path.push(CurvePoint {
                at,
                value: point.pitch,
            });
        }
        Ok(path)
    }

    /// The pitch classes a run strikes; `at` is the line's start in the clip, for the key.
    fn glissando_steps(
        &self,
        clip: ClipId,
        steps: &Steps,
        at: Ticks,
    ) -> Result<PitchClasses, String> {
        Ok(match steps {
            Steps::Named(StepSet::White) => PitchClasses::WHITE,
            Steps::Named(StepSet::Black) => PitchClasses::BLACK,
            Steps::Named(StepSet::Chromatic) => PitchClasses::CHROMATIC,
            Steps::Named(StepSet::Key) => {
                let (start, _) = self.glissando_span(clip)?;
                PitchClasses::of_key(self.project().harmony.key_at(start + at))
            }
            Steps::Named(StepSet::Chord) => {
                let (start, _) = self.glissando_span(clip)?;
                let position = start + at;
                match self.project().harmony.chord_at(position) {
                    Some(chord) => PitchClasses::of_chord(chord),
                    None => PitchClasses::of_key(self.project().harmony.key_at(position)),
                }
            }
            Steps::Classes(classes) => {
                if classes.is_empty() || classes.iter().any(|class| *class > 11) {
                    return Err("steps lists 1..12 pitch classes, C=0 .. B=11".into());
                }
                PitchClasses::from_classes(classes.iter().copied())
            }
        })
    }

    /// One line as an agent reads it.
    fn glissando_json(&self, clip: ClipId, line: &Glissando) -> serde_json::Value {
        let start = self
            .glissando_span(clip)
            .map_or(Ticks::ZERO, |(start, _)| start);
        let path: Vec<_> = line
            .path
            .iter()
            .map(|point| {
                let (bar, beat) = comments::musical(self.project(), start + point.at);
                serde_json::json!({"bar":bar,"beat":beat,"pitch":point.value})
            })
            .collect();
        let notes = line.notes();
        let struck_pitches = notes.iter().fold(None, |range: Option<[u8; 2]>, note| {
            Some(match range {
                Some([low, high]) => [low.min(note.pitch), high.max(note.pitch)],
                None => [note.pitch, note.pitch],
            })
        });
        let struck_endpoints = notes
            .first()
            .zip(notes.last())
            .map(|(first, last)| [first.pitch, last.pitch]);
        serde_json::json!({
            "glissando": line.id.0,
            "path": path,
            "steps": line.steps,
            "velocity": line.velocity,
            "velocity_end": line.velocity_end,
            "legato": line.legato,
            "notes": notes.len(),
            "struck_pitches": struck_pitches,
            "struck_endpoints": struck_endpoints,
        })
    }

    pub(super) fn agent_edit_glissando(
        &mut self,
        clip: u64,
        operation: Operation,
        expected_revision: Option<String>,
    ) -> Result<String, String> {
        let clip = ClipId(clip);
        self.glissando_span(clip)?;
        if let Operation::Read = operation {
            let lines: Vec<_> = self
                .glissandi(clip)
                .iter()
                .map(|line| self.glissando_json(clip, line))
                .collect();
            return Ok(serde_json::json!({
                "clip": clip.0,
                "revision": self.agent_document_revision()?,
                "glissandi": lines,
            })
            .to_string());
        }
        if expected_revision.as_deref() != Some(self.agent_document_revision()?.as_str()) {
            return Err(
                "Document changed or revision missing; read the clip's glissandi before editing"
                    .into(),
            );
        }
        let error = |e: SessionError| e.to_string();
        let (id, baked) = match operation {
            Operation::Read => unreachable!("answered above"),
            Operation::Write {
                glissando: None,
                path,
                steps,
                velocity,
                velocity_end,
                legato,
            } => {
                let touch = Touch {
                    velocity,
                    velocity_end,
                    legato,
                };
                touch.check()?;
                let (Some(path), Some(steps)) = (path, steps) else {
                    return Err("A new line needs path and steps; name glissando to reshape an existing one".into());
                };
                let path = self.glissando_path(clip, &path)?;
                let steps = self.glissando_steps(clip, &steps, path[0].at)?;
                let first = &path[0];
                let last = &path[path.len() - 1];
                self.begin_transaction(Edit::SetGlissando);
                let written = self
                    .add_glissando(clip, (first.at, first.value), (last.at, last.value), steps)
                    .and_then(|id| {
                        let mut line = self.glissando(clip, id).cloned().expect("just written");
                        line.path = path;
                        touch.apply(&mut line);
                        self.set_glissando(clip, line).map(|()| id)
                    });
                match written {
                    Ok(id) => {
                        self.end_transaction();
                        (id, None)
                    }
                    Err(e) => {
                        self.revert_transaction();
                        return Err(error(e));
                    }
                }
            }
            Operation::Write {
                glissando: Some(glissando),
                path,
                steps,
                velocity,
                velocity_end,
                legato,
            } => {
                let id = GlissandoId(glissando);
                let mut line = self
                    .glissando(clip, id)
                    .cloned()
                    .ok_or_else(|| format!("clip {} has no glissando {glissando}", clip.0))?;
                let touch = Touch {
                    velocity,
                    velocity_end,
                    legato,
                };
                touch.check()?;
                if let Some(path) = path {
                    line.path = self.glissando_path(clip, &path)?;
                }
                if let Some(steps) = steps {
                    line.steps = self.glissando_steps(clip, &steps, line.start())?;
                }
                touch.apply(&mut line);
                self.set_glissando(clip, line).map_err(error)?;
                (id, None)
            }
            Operation::Remove { glissando } => {
                self.remove_glissando(clip, GlissandoId(glissando))
                    .map_err(error)?;
                (GlissandoId(glissando), None)
            }
            Operation::Bake { glissando } => {
                let written = self
                    .bake_glissando(clip, GlissandoId(glissando))
                    .map_err(error)?;
                (GlissandoId(glissando), Some(written))
            }
        };
        let mut answer = serde_json::json!({
            "clip": clip.0,
            "glissando": id.0,
            "revision": self.agent_document_revision()?,
        });
        if let Some(line) = self.glissando(clip, id) {
            let line = self.glissando_json(clip, line);
            if line["notes"] == 0 {
                answer["warning"] = "This line strikes no notes: it crosses none of its pitch classes. Widen its pitch span or change steps.".into();
            }
            answer["line"] = line;
        }
        if let Some(written) = baked {
            answer["notes_written"] = written.into();
        }
        Ok(answer.to_string())
    }
}
