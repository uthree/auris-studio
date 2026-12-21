//! The agent's door to clip dynamic markings (`ppp`..`fff`, `sfz`, `fp`, `<`, `>`).
//!
//! Positions are 1-based song bar and beat, matching `edit_notes` and `edit_glissando`, converted
//! to clip-relative ticks here.
use super::*;
use auris_core::{DynamicKind, DynamicLevel, DynamicMark, DynamicMarkId};
use serde_json::{Value, json};

fn first_beat() -> f64 {
    1.0
}

/// Which kind of dynamic marking to write.
#[derive(Copy, Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarkKind {
    /// Point dynamic level (`ppp`..`fff`). Requires `level`.
    Level,
    /// Sudden accent on one attack (`sfz`).
    Sforzando,
    /// Forte attack immediately dropping to piano (`fp`).
    FortePiano,
    /// Crescendo hairpin (`<`) from `(bar, beat)` to `(end_bar, end_beat)`.
    Crescendo,
    /// Decrescendo hairpin (`>`) from `(bar, beat)` to `(end_bar, end_beat)`.
    Decrescendo,
}

/// What `edit_dynamics` does.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// List the clip's dynamic markings with their bar/beat positions and the revision writes need.
    Read,
    /// Add a new marking (omit `mark`) or update an existing one (supply `mark` ID).
    Write {
        /// Existing marking ID from `read` or `write`; omit to add a new marking.
        mark: Option<u64>,
        /// 1-based song bar where the marking starts (not counted from the clip).
        #[schemars(range(min = 1))]
        bar: u32,
        /// 1-based beat within `bar` (fractional allowed, default 1.0).
        #[serde(default = "first_beat")]
        beat: f64,
        /// Marking kind: `level`, `sforzando`, `forte_piano`, `crescendo`, or `decrescendo`.
        mark_kind: MarkKind,
        /// Dynamic level for `mark_kind: "level"` (`ppp`, `pp`, `p`, `mp`, `mf`, `f`, `ff`, `fff`).
        #[schemars(with = "Option<String>", extend("enum" = ["ppp","pp","p","mp","mf","f","ff","fff",null]))]
        level: Option<DynamicLevel>,
        /// 1-based song bar where a hairpin (`crescendo`/`decrescendo`) ends.
        #[schemars(range(min = 1))]
        end_bar: Option<u32>,
        /// 1-based beat within `end_bar` for a hairpin end (default 1.0).
        end_beat: Option<f64>,
        /// Optional explicit ending level for a hairpin (`ppp`..`fff`).
        #[schemars(with = "Option<String>", extend("enum" = ["ppp","pp","p","mp","mf","f","ff","fff",null]))]
        target: Option<DynamicLevel>,
    },
    /// Remove a dynamic marking from the clip.
    Remove {
        /// Marking ID from `read` or `write`.
        mark: u64,
    },
}

impl Operation {
    /// Whether this operation can change the document.
    pub fn is_mutating(&self) -> bool {
        !matches!(self, Self::Read)
    }
}

impl Session {
    fn bar_beat_to_clip_tick(&self, clip: ClipId, bar: u32, beat: f64) -> Result<Ticks, String> {
        if bar == 0 || !beat.is_finite() || beat < 1.0 {
            return Err("bar and beat are 1-based finite numbers".into());
        }
        let (_, midi) = self
            .project()
            .midi_clip(clip)
            .ok_or_else(|| format!("clip {} is not a note clip from inspect_project", clip.0))?;
        let song_tick = self.project().signatures.position(bar, beat);
        let rel = song_tick - midi.start;
        if rel < Ticks::ZERO || rel > midi.length {
            let (s_bar, s_beat) = comments::musical(self.project(), midi.start);
            let (e_bar, e_beat) = comments::musical(self.project(), midi.start + midi.length);
            return Err(format!(
                "bar {bar} beat {beat} lies outside clip {}, which spans bar {s_bar} beat {s_beat} to bar {e_bar} beat {e_beat}",
                clip.0,
            ));
        }
        Ok(rel)
    }

    fn describe_dynamic_mark(&self, clip_start: Ticks, mark: &DynamicMark) -> Value {
        let (bar, beat) = comments::musical(self.project(), clip_start + mark.at);
        let mut obj = json!({
            "mark": mark.id.0,
            "bar": bar,
            "beat": beat,
            "label": mark.kind.label(),
        });
        match mark.kind {
            DynamicKind::Level { level } => {
                obj["mark_kind"] = json!("level");
                obj["level"] = json!(level);
            }
            DynamicKind::Sforzando => {
                obj["mark_kind"] = json!("sforzando");
            }
            DynamicKind::FortePiano => {
                obj["mark_kind"] = json!("forte_piano");
            }
            DynamicKind::Crescendo { end, target } => {
                let (end_bar, end_beat) = comments::musical(self.project(), clip_start + end);
                obj["mark_kind"] = json!("crescendo");
                obj["end_bar"] = json!(end_bar);
                obj["end_beat"] = json!(end_beat);
                if let Some(target) = target {
                    obj["target"] = json!(target);
                }
            }
            DynamicKind::Decrescendo { end, target } => {
                let (end_bar, end_beat) = comments::musical(self.project(), clip_start + end);
                obj["mark_kind"] = json!("decrescendo");
                obj["end_bar"] = json!(end_bar);
                obj["end_beat"] = json!(end_beat);
                if let Some(target) = target {
                    obj["target"] = json!(target);
                }
            }
        }
        obj
    }

    pub(super) fn agent_edit_dynamics(
        &mut self,
        clip: u64,
        operation: Operation,
        expected_revision: Option<String>,
    ) -> Result<String, String> {
        let clip_id = ClipId(clip);
        let Some((_, midi)) = self.project().midi_clip(clip_id) else {
            return Err(format!(
                "clip {clip} is not a note clip from inspect_project"
            ));
        };
        let clip_start = midi.start;
        if operation.is_mutating() {
            let expected = expected_revision.as_deref().ok_or(
                "Read edit_dynamics or inspect_project first and supply expected_revision",
            )?;
            let current = self.agent_document_revision()?;
            if expected != current {
                return Err(format!(
                    "Stale revision: expected {expected}, current is {current}"
                ));
            }
        }

        match operation {
            Operation::Read => {
                let marks: Vec<Value> = self
                    .dynamic_marks(clip_id)
                    .iter()
                    .map(|m| self.describe_dynamic_mark(clip_start, m))
                    .collect();
                let revision = self.agent_document_revision()?;
                Ok(json!({
                    "clip": clip,
                    "revision": revision,
                    "marks": marks,
                })
                .to_string())
            }
            Operation::Write {
                mark,
                bar,
                beat,
                mark_kind,
                level,
                end_bar,
                end_beat,
                target,
            } => {
                let at = self.bar_beat_to_clip_tick(clip_id, bar, beat)?;
                let kind = match mark_kind {
                    MarkKind::Level => DynamicKind::Level {
                        level: level.ok_or("mark_kind 'level' requires 'level' (ppp..fff)")?,
                    },
                    MarkKind::Sforzando => DynamicKind::Sforzando,
                    MarkKind::FortePiano => DynamicKind::FortePiano,
                    MarkKind::Crescendo => {
                        let eb = end_bar.ok_or("crescendo requires end_bar")?;
                        let end =
                            self.bar_beat_to_clip_tick(clip_id, eb, end_beat.unwrap_or(1.0))?;
                        DynamicKind::Crescendo { end, target }
                    }
                    MarkKind::Decrescendo => {
                        let eb = end_bar.ok_or("decrescendo requires end_bar")?;
                        let end =
                            self.bar_beat_to_clip_tick(clip_id, eb, end_beat.unwrap_or(1.0))?;
                        DynamicKind::Decrescendo { end, target }
                    }
                };
                let id = if let Some(id) = mark {
                    let id = DynamicMarkId(id);
                    self.set_dynamic_mark(clip_id, DynamicMark::new(id, at, kind))
                        .map_err(|e| e.to_string())?;
                    id
                } else {
                    self.add_dynamic_mark(clip_id, at, kind)
                        .map_err(|e| e.to_string())?
                };
                let revision = self.agent_document_revision()?;
                let written = self
                    .dynamic_mark(clip_id, id)
                    .map(|m| self.describe_dynamic_mark(clip_start, m));
                Ok(json!({
                    "clip": clip,
                    "revision": revision,
                    "mark": written,
                })
                .to_string())
            }
            Operation::Remove { mark } => {
                self.remove_dynamic_mark(clip_id, DynamicMarkId(mark))
                    .map_err(|e| e.to_string())?;
                let revision = self.agent_document_revision()?;
                Ok(json!({
                    "clip": clip,
                    "revision": revision,
                    "removed": mark,
                })
                .to_string())
            }
        }
    }
}
