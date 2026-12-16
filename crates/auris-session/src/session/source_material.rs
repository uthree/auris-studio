//! Earlier versions of a song that an edit may restore from.
//!
//! A workshop candidate continues its parent, but "put the chorus back the way it was two
//! versions ago" needs an older candidate as well, and a composer that can only see its parent
//! has nothing to restore from but a guess. The host loads those versions here, read-only and
//! outside the document: they are not saved, not undone and never played. The agent lists their
//! note clips, sees which differ from the current score, and restores the named clips exactly.
//! Clip ids survive from a parent to its children, so one id names one clip in every version.
//!
//! The same shelf holds **input projects**: other songs a medley or a mashup is made from. Their
//! ids mean nothing here — clip 12 of another song is not clip 12 of this one — so they are never
//! restored from. They are outlined instead, and bars of them are *placed*: cut out with their
//! tracks, sounds and timeline and laid into this score under fresh ids, by
//! [`auris_core::Excerpt`]. See `placement` for how their assets come across.

use std::path::{Path, PathBuf};

use auris_core::{ClipId, Project};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Session;
use crate::error::SessionError;

mod fit;
mod outline;
mod placement;
pub use outline::outline;
pub use placement::{Keep, PlaceInto};

/// The most earlier versions one session holds.
pub const MAX_SOURCES: usize = 4;
/// The most input projects one session holds: a medley of six songs is already a long one.
pub const MAX_INPUTS: usize = 6;
const MAX_LISTED_CLIPS: usize = 256;

/// One earlier version, or one input project, as it was saved.
pub(crate) struct SourceProject {
    id: u64,
    title: String,
    project: Project,
    /// The folder the document was read from, which its project-relative assets live in.
    folder: Option<PathBuf>,
    /// Whether it is another song rather than an earlier version of this one.
    input: bool,
}

/// A read-only input loaded off the session thread, awaiting explicit installation.
pub struct PreparedInput {
    project: Project,
    folder: PathBuf,
    title: String,
}

impl PreparedInput {
    /// Read a user-selected project without opening it in the current session.
    pub fn load(title: &str, path: &Path) -> Result<Self, SessionError> {
        let folder = path
            .parent()
            .ok_or_else(|| SessionError::InvalidNotes("Missing input folder".into()))?;
        Ok(Self {
            project: auris_io::load_project(path)?,
            folder: folder.to_owned(),
            title: title.to_owned(),
        })
    }
}

/// One clip to restore.
#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreClip {
    /// Clip ID in the source version, from list.
    pub clip: u64,
    /// Current clip to receive the notes; defaults to the same ID. Name another, for example
    /// one just made with add_clip, when the current score no longer has that clip.
    pub into: Option<u64>,
}

/// What to do with the earlier versions.
#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Each source's note clips, with whether the current score has each and matches it.
    List,
    /// Keep one temporary copy of the current score for a listening comparison.
    /// Replaces the previous pin. It does not save a file or change the document.
    Pin {
        /// Revision from read_notes or inspect_project before trying the alternative.
        expected_revision: String,
    },
    /// Copy the named clips' notes — pitch, timing, velocity, lyrics and phonemes — from a
    /// source into the current score as one Undo edit.
    Restore {
        /// Source ID from list.
        source: u64,
        /// 1..64 clips.
        #[schemars(length(min = 1, max = 64))]
        clips: Vec<RestoreClip>,
        /// Revision from the latest read_notes or inspect_project.
        expected_revision: String,
    },
    /// One source's form: sections with their bars, tempo, meter, key, chords and lyrics, and
    /// its tracks. Read it before placing bars of an input project.
    Outline {
        /// Source ID from list.
        source: u64,
    },
    /// Copy bars of a source into the current score under new IDs: the chosen tracks with their
    /// sounds, effects, routing and automation, plus the source's tempo, meter, key, chords,
    /// section labels and lyric lines over those bars unless kept. One Undo edit. Name the bars
    /// by section (with instance for a repeat) or by start_bar and bars.
    Place {
        /// Source ID from list.
        source: u64,
        /// Section label in the source, as outline names it.
        section: Option<String>,
        /// Which occurrence of section, from 1; defaults to the first.
        instance: Option<usize>,
        /// First source bar, 1-based, when no section is named.
        start_bar: Option<u32>,
        /// How many source bars from start_bar.
        bars: Option<u32>,
        /// Source track IDs from outline; omitted takes every track with notes or audio there.
        /// Buses they are routed through and tracks a layer follows come along.
        tracks: Option<Vec<u64>>,
        /// Bar of the current score the excerpt starts on, 1-based; omitted appends after the
        /// last bar with material.
        at_bar: Option<u32>,
        /// Semitones to move pitched notes and the key, -24..24; drums stay. Recorded audio
        /// cannot be transposed and is left out.
        #[serde(default)]
        #[schemars(range(min = -24, max = 24))]
        transpose: i32,
        /// Lay a source track's notes onto an existing current track instead of a new one,
        /// for example a vocal over another song's backing. That track keeps its sound, effects
        /// and singer voice, so map parts of one role played alike. A source track with nothing
        /// in these bars is passed over and listed in unused_into.
        #[serde(default)]
        into: Vec<PlaceInto>,
        /// Timeline maps to leave as the current score has them over the placed bars.
        #[serde(default)]
        keep: Vec<Keep>,
        /// Revision from the latest read_notes or inspect_project.
        expected_revision: String,
    },
    /// Measure how bars of a source would sit over other bars, bar against bar, before a
    /// mashup: the transposition by key, the three transpositions whose written chords agree
    /// best, per-bar chords, and the tempo and meter of both. Reads written chords only.
    Fit {
        /// Source ID of the part laid over, from list.
        source: u64,
        /// Its section, as outline names it.
        section: Option<String>,
        /// Which occurrence of section, from 1.
        instance: Option<usize>,
        /// Its first bar, 1-based, when no section is named.
        start_bar: Option<u32>,
        /// How many bars from start_bar.
        bars: Option<u32>,
        /// Source ID of the part underneath; omitted measures against the current score.
        under: Option<u64>,
        /// The underneath section.
        under_section: Option<String>,
        /// Which occurrence of under_section, from 1.
        under_instance: Option<usize>,
        /// The underneath first bar, 1-based, when no under_section is named.
        under_start_bar: Option<u32>,
        /// How many underneath bars from under_start_bar.
        under_bars: Option<u32>,
    },
}

impl Operation {
    /// Whether it changes the document.
    pub fn is_mutating(&self) -> bool {
        matches!(self, Self::Restore { .. } | Self::Place { .. })
    }
}

impl Session {
    /// Attach a prepared song. Never reuse a detached ID in a later agent request.
    pub fn attach_input_project(&mut self, input: PreparedInput) -> Result<u64, SessionError> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(100);
        if self
            .sources
            .iter()
            .any(|s| s.input && s.folder.as_ref() == Some(&input.folder))
        {
            return Err(SessionError::InvalidNotes(
                "Input project already attached".into(),
            ));
        }
        let id = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            if !self
                .sources
                .iter()
                .chain(&self.pinned_score)
                .any(|s| s.id == id)
            {
                break id;
            }
        };
        self.check_source_capacity(id, true)?;
        self.sources.push(SourceProject {
            id,
            title: input.title,
            folder: Some(input.folder),
            project: input.project,
            input: true,
        });
        Ok(id)
    }

    /// Input songs visible to this session's agents, without pinned or earlier scores.
    pub fn input_projects(&self) -> impl Iterator<Item = (u64, &str, &Path)> {
        self.sources
            .iter()
            .filter(|s| s.input)
            .filter_map(|s| Some((s.id, s.title.as_str(), s.folder.as_deref()?)))
    }

    /// Revoke access to this input for future commands. Placed material remains in the score.
    pub fn detach_input_project(&mut self, id: u64) {
        self.sources.retain(|s| !s.input || s.id != id);
    }

    /// Holds an earlier saved version of this song for the agent to restore from.
    pub fn add_source_project(
        &mut self,
        id: u64,
        title: &str,
        path: &Path,
    ) -> Result<(), SessionError> {
        self.hold_source(id, title, path, false)
    }

    /// Holds another song, read-only, for the agent to place bars of: one input of a medley or
    /// a mashup.
    pub fn add_input_project(
        &mut self,
        id: u64,
        title: &str,
        path: &Path,
    ) -> Result<(), SessionError> {
        self.hold_source(id, title, path, true)
    }

    fn check_source_capacity(&self, id: u64, input: bool) -> Result<(), SessionError> {
        let held = self
            .sources
            .iter()
            .filter(|source| source.input == input && source.id != id)
            .count();
        let (limit, what) = match input {
            true => (MAX_INPUTS, "input projects"),
            false => (MAX_SOURCES, "earlier versions"),
        };
        if held >= limit {
            return Err(SessionError::InvalidNotes(format!(
                "At most {limit} {what} can be supplied"
            )));
        }
        Ok(())
    }

    fn hold_source(
        &mut self,
        id: u64,
        title: &str,
        path: &Path,
        input: bool,
    ) -> Result<(), SessionError> {
        self.check_source_capacity(id, input)?;
        let project = auris_io::load_project(path)?;
        if self.pinned_score.as_ref().is_some_and(|pin| pin.id == id) {
            return Err(SessionError::InvalidNotes(
                "Source ID used by pinned score".into(),
            ));
        }
        self.sources.retain(|source| source.id != id);
        self.sources.push(SourceProject {
            id,
            title: title.to_owned(),
            project,
            folder: path.parent().map(Path::to_path_buf),
            input,
        });
        Ok(())
    }

    /// Runs one source-material operation for the live agent.
    pub fn agent_source_material(&mut self, operation: Operation) -> Result<String, String> {
        match operation {
            Operation::List => Ok(self.source_listing().to_string()),
            Operation::Pin { expected_revision } => {
                if self.agent_document_revision()? != expected_revision {
                    return Err("Document changed; read the score again before pinning".into());
                }
                let id = (0..=(MAX_SOURCES + MAX_INPUTS) as u64 + 1)
                    .find(|id| {
                        !self
                            .sources
                            .iter()
                            .chain(&self.pinned_score)
                            .any(|s| s.id == *id)
                    })
                    .expect("one more ID than sources");
                self.pinned_score = Some(SourceProject {
                    id,
                    title: "Pinned comparison score".into(),
                    project: self.project().clone(),
                    folder: self.project_folder().map(Path::to_path_buf),
                    input: false,
                });
                Ok(json!({"source":id, "revision":expected_revision,
                    "note":"Use restore with this source and the latest revision to recover the original notes, then re-sing. Pinning again replaces this copy."}).to_string())
            }
            Operation::Restore {
                source,
                clips,
                expected_revision,
            } => self.restore_source_clips(source, &clips, &expected_revision),
            Operation::Outline { source } => {
                let found = self.source(source)?;
                let mut value = outline(&found.project);
                value["source"] = json!(found.id);
                value["title"] = json!(found.title);
                value["input"] = json!(found.input);
                Ok(value.to_string())
            }
            Operation::Place { .. } => self.place_from_source(operation),
            Operation::Fit {
                source,
                section,
                instance,
                start_bar,
                bars,
                under,
                under_section,
                under_instance,
                under_start_bar,
                under_bars,
            } => {
                let over = &self.source(source)?.project;
                let (from, to) =
                    placement::source_range(over, section.as_deref(), instance, start_bar, bars)?;
                let under_project = match under {
                    Some(id) => &self.source(id)?.project,
                    None => self.project(),
                };
                let (under_from, under_to) = placement::source_range(
                    under_project,
                    under_section.as_deref(),
                    under_instance,
                    under_start_bar,
                    under_bars,
                )?;
                Ok(fit::fit(
                    &fit::Stretch {
                        project: over,
                        from,
                        to,
                    },
                    &fit::Stretch {
                        project: under_project,
                        from: under_from,
                        to: under_to,
                    },
                )
                .to_string())
            }
        }
    }

    fn source(&self, id: u64) -> Result<&SourceProject, String> {
        self.sources
            .iter()
            .chain(&self.pinned_score)
            .find(|candidate| candidate.id == id)
            .ok_or_else(|| format!("No source {id}; source_material list names the supplied ones"))
    }

    fn source_listing(&self) -> Value {
        let current = self.project();
        let sources: Vec<Value> = self
            .sources
            .iter()
            .chain(&self.pinned_score)
            .map(|source| {
                if source.input {
                    // Another song's clip ids name nothing here, so matching them against the
                    // current score would only invite a restore that means something else.
                    return json!({
                        "source": source.id, "title": source.title, "kind": "input_project",
                        "bars": outline::bar_count(&source.project,source.project.end_tick()),
                        "note": "Another song. Call outline for its sections and tracks, then place bars of it.",
                    });
                }
                let mut clips = Vec::new();
                let mut more = false;
                for track in &source.project.tracks {
                    let Some(notes) = track.kind.note_clips() else {
                        continue;
                    };
                    for clip in notes {
                        if clips.len() == MAX_LISTED_CLIPS {
                            more = true;
                            break;
                        }
                        let now = current.midi_clip(clip.id).map(|(_, now)| now);
                        clips.push(json!({
                            "clip": clip.id.0, "track": track.id.0, "track_name": track.name,
                            "name": clip.name, "start_tick": clip.start.raw(),
                            "length_ticks": clip.length.raw(), "notes": clip.notes.len(),
                            "in_current": now.is_some(),
                            "matches_current": now.is_some_and(|now| now.notes == clip.notes),
                        }));
                    }
                }
                json!({"source": source.id, "title": source.title, "kind": "earlier_version",
                    "clips": clips, "more_clips": more})
            })
            .collect();
        json!({
            "sources": sources,
            "note": if self.sources.is_empty() && self.pinned_score.is_none() {
                "No earlier versions or input projects were supplied for this session."
            } else {
                "Restore copies notes exactly; clip position and length stay as they are now. Re-sing restored singer clips."
            },
        })
    }

    fn restore_source_clips(
        &mut self,
        source: u64,
        clips: &[RestoreClip],
        expected_revision: &str,
    ) -> Result<String, String> {
        if clips.is_empty() || clips.len() > 64 {
            return Err("clips must name 1..64 clips".into());
        }
        if self.agent_document_revision()? != expected_revision {
            return Err("Document changed; call read_notes or inspect_project again first".into());
        }
        let from = self.source(source)?;
        if from.input {
            return Err(format!(
                "Source {source} is another song, whose clip IDs mean nothing here; use place"
            ));
        }
        let mut replacements = Vec::with_capacity(clips.len());
        let mut report = Vec::with_capacity(clips.len());
        for request in clips {
            let into = ClipId(request.into.unwrap_or(request.clip));
            let (source_track, original) = from
                .project
                .midi_clip(ClipId(request.clip))
                .ok_or_else(|| format!("Source {source} has no note clip {}", request.clip))?;
            let (track, target) = self.project().midi_clip(into).ok_or_else(|| {
                format!(
                    "The current score has no note clip {}; make one with add_clip and pass it as into",
                    into.0
                )
            })?;
            let singer = |project: &Project, id: auris_core::TrackId| {
                project
                    .tracks
                    .iter()
                    .any(|t| t.id == id && t.kind.as_singer().is_some())
            };
            let singer_target = singer(self.project(), track);
            if singer(&from.project, source_track) != singer_target {
                return Err(format!(
                    "Clip {} and clip {} are on different kinds of track; restore singer notes onto a singer track",
                    request.clip, into.0
                ));
            }
            if replacements.iter().any(|(id, _)| *id == into) {
                return Err(format!("Clip {} is named twice", into.0));
            }
            report.push(json!({
                "clip": request.clip, "into": into.0, "notes": original.notes.len(),
                "same_position": target.start == original.start && target.length == original.length,
                "singer": singer_target,
            }));
            replacements.push((into, original.notes.clone()));
        }
        let changed = self.replace_notes_batch(replacements)?;
        Ok(json!({
            "restored": report, "changed_clips": changed,
            "revision": self.agent_document_revision()?,
        })
        .to_string())
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use crate::{Session, SessionOptions};

    #[test]
    fn pinned_singer_notes_survive_an_edit_but_not_a_new_song() {
        use super::Operation;
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_singer_track("Lead");
        let clip = session
            .add_midi_clip(track, "Hook", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        let expected_revision = session.agent_document_revision().unwrap();
        let pin = Operation::Pin { expected_revision };
        let result = session.agent_source_material(pin.clone()).unwrap();
        let source = serde_json::from_str::<serde_json::Value>(&result).unwrap()["source"]
            .as_u64()
            .unwrap();
        session
            .replace_notes_batch(vec![(clip, vec![Note::new(64, Ticks::ZERO, Ticks(180))])])
            .unwrap();
        assert!(session.agent_source_material(pin).is_err());
        session
            .agent_source_material(Operation::Restore {
                source,
                clips: vec![super::RestoreClip {
                    clip: clip.0,
                    into: None,
                }],
                expected_revision: session.agent_document_revision().unwrap(),
            })
            .unwrap();
        assert_eq!(session.midi_clip(clip).unwrap().notes[0].pitch, 60);
        session.new_project();
        assert!(session.pinned_score.is_none());
    }

    #[test]
    fn a_restored_clip_takes_the_source_notes_exactly_and_undoes_in_one_step() {
        let folder = tempfile::tempdir().unwrap();
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_singer_track("Lead");
        let clip = session
            .add_midi_clip(track, "Chorus", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session
            .add_note(clip, Note::new(72, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        let earlier = session
            .save_as(&folder.path().join("Earlier.auris"))
            .unwrap()
            .document;
        // The later version moved the chorus down.
        let moved = session.midi_clip(clip).unwrap().notes[0].clone();
        session
            .replace_notes_batch(vec![(clip, vec![Note { pitch: 60, ..moved }])])
            .unwrap();

        session
            .add_source_project(3, "High chorus", &earlier)
            .unwrap();
        let listed: serde_json::Value = serde_json::from_str(
            &session
                .agent_source_material(super::Operation::List)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(listed["sources"][0]["clips"][0]["matches_current"], false);

        let revision = session.agent_document_revision().unwrap();
        session
            .agent_source_material(super::Operation::Restore {
                source: 3,
                clips: vec![super::RestoreClip {
                    clip: clip.0,
                    into: None,
                }],
                expected_revision: revision,
            })
            .unwrap();
        assert_eq!(session.midi_clip(clip).unwrap().notes[0].pitch, 72);
        session.undo();
        assert_eq!(session.midi_clip(clip).unwrap().notes[0].pitch, 60);

        // A stale revision and an unknown source are refused.
        assert!(
            session
                .agent_source_material(super::Operation::Restore {
                    source: 9,
                    clips: vec![super::RestoreClip {
                        clip: clip.0,
                        into: None
                    }],
                    expected_revision: session.agent_document_revision().unwrap(),
                })
                .is_err()
        );
        assert!(
            session
                .agent_source_material(super::Operation::Restore {
                    source: 3,
                    clips: vec![super::RestoreClip {
                        clip: clip.0,
                        into: None
                    }],
                    expected_revision: "stale".into(),
                })
                .is_err()
        );
    }
}
