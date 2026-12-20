//! Manual musical assignments for drum tracks, independent of acoustic measurements.

use auris_core::TrackId;
use auris_core::project::{DrumLane, DrumMap, DrumRole};

use super::Session;
use crate::{DrumMapSoundFont, DrumMapSource, Edit, SessionError};

impl Session {
    /// The current musical assignments of a drum track, or `None` for another track kind.
    ///
    /// A drum track without an authored or accepted map returns an empty map. No role is inferred
    /// from a SoundFont bank, instrument name or note pitch. Newly created built-in kits already
    /// carry their authored assignments; an explicitly empty or partial map stays that way.
    pub fn drum_assignments(&self, track: TrackId) -> Option<DrumMap> {
        let track = self.project.track(track)?;
        if !track.kind.is_drum() {
            return None;
        }
        Some(DrumMap::load(&track.kind.as_instrument()?.instrument_state).unwrap_or_default())
    }

    /// The ordered manual-programming lanes of a drum track.
    pub fn drum_lanes(&self, track: TrackId) -> Option<Vec<DrumLane>> {
        self.drum_assignments(track).map(|map| map.lanes)
    }

    /// The MIDI key names exposed by the drum track's live CLAP instrument.
    ///
    /// An empty list means the source is built in, is not available, or does not implement the
    /// CLAP note-name extension. These names are presentation metadata: asking never edits the
    /// project or changes what the instrument plays.
    pub fn drum_plugin_note_names(&mut self, track: TrackId) -> Vec<(u8, String)> {
        self.hosted.instrument_note_names(track)
    }

    /// A source-authored starting map for a drum track that has no saved user map.
    ///
    /// CLAP note names are the most precise answer. The built-in kits carry their authored
    /// generation roles, and a SoundFont percussion bank gets the standard General MIDI map.
    /// Unknown sources deliberately return an empty map instead of inheriting another sound's
    /// labels.
    pub fn suggested_drum_map(&mut self, track: TrackId) -> Option<DrumMap> {
        let source = self.drum_map_source(track)?;
        let note_names = self.drum_plugin_note_names(track);
        if !note_names.is_empty() {
            let mut map = DrumMap::default();
            for (note, name) in note_names {
                map.add_lane(note, name);
            }
            return Some(map);
        }
        if let Some(map) = auris_synth::authored_drum_map(&source.instrument_id) {
            return Some(map);
        }
        if source
            .soundfont
            .as_ref()
            .is_some_and(|preset| preset.bank == 128)
        {
            return Some(DrumMap::general_midi());
        }
        Some(DrumMap::default())
    }

    /// Gives a drum track whose new sound brought no assignments the ones known for that sound:
    /// the user's saved map for it, else [`suggested_drum_map`](Self::suggested_drum_map).
    ///
    /// A map already stored with the instrument, an empty one included, is left alone, and
    /// nothing is stored where no assignment is known. Like
    /// [`set_drum_source_map`](Self::set_drum_source_map), it belongs to the undo step of the
    /// instrument change just made, which is why only such a command may call it.
    pub(crate) fn adopt_source_drum_map(&mut self, track: TrackId) -> Result<(), SessionError> {
        let unassigned = self.project.track(track).is_some_and(|track| {
            track.kind.is_drum()
                && track
                    .kind
                    .as_instrument()
                    .is_some_and(|inner| DrumMap::load(&inner.instrument_state).is_none())
        });
        if !unassigned {
            return Ok(());
        }
        let Some(source) = self.drum_map_source(track) else {
            return Ok(());
        };
        let map = crate::DrumMapBook::load()
            .map_for(&source)
            .map(|saved| saved.map.clone())
            .or_else(|| self.suggested_drum_map(track))
            .filter(|map| !map.voices.is_empty() || !map.lanes.is_empty());
        if let Some(map) = map {
            self.set_drum_source_map(track, map)?;
        }
        Ok(())
    }

    /// Refuses to write a drum part for a track that assigns a note to none of its roles, which
    /// would add an empty clip and call it written.
    pub(crate) fn require_drum_sounds(
        &self,
        track: TrackId,
        preset: auris_core::ClipPreset,
    ) -> Result<(), String> {
        // Not a drum track: generating refuses that itself, and says so better.
        let Some(map) = self.drum_assignments(track) else {
            return Ok(());
        };
        let mut roles = auris_compose::roles_of(preset)
            .iter()
            .filter_map(|role| role.drum_role());
        if roles.any(|role| map.voices.contains_key(&role)) {
            return Ok(());
        }
        Err(format!(
            "This drum track's sound has no note assigned for {}, so the part would be empty and \
             nothing was written. Assign its notes with set_drum_assignment (a General MIDI kit \
             is kick 36, snare 38, closed_hat 42, open_hat 46, crash 49, tom 47), or choose a \
             percussion-bank kit with set_instrument, then generate again.",
            preset.name()
        ))
    }

    /// Stable user-library key for the sound source selected on a drum track.
    ///
    /// `None` for the drum sampler as well as for other track kinds: its lanes are its pads, each
    /// playing a file of this project, so a map remembered for "the drum sampler" would name
    /// sounds another project does not have.
    pub fn drum_map_source(&self, track: TrackId) -> Option<DrumMapSource> {
        let entry = self.project.track(track)?;
        if !entry.kind.is_drum() {
            return None;
        }
        let instrument = entry.kind.as_instrument()?;
        if instrument.instrument_id == auris_sampler::DRUM_SAMPLER_ID {
            return None;
        }
        let plugin_file = instrument
            .file
            .as_ref()
            .and_then(|path| path.resolve(self.project_folder()));
        let soundfont = (instrument.instrument_id == auris_sampler::SAMPLER_ID)
            .then(|| auris_sampler::stored_preset(&instrument.instrument_state))
            .flatten()
            .and_then(|preset| {
                let font = self.project.soundfonts.get(&preset.font)?;
                Some(DrumMapSoundFont {
                    path: font.path.resolve(self.project_folder())?,
                    byte_size: font.byte_size,
                    bank: preset.bank,
                    patch: preset.patch,
                })
            });
        Some(DrumMapSource {
            instrument_id: instrument.instrument_id.clone(),
            plugin_file,
            soundfont,
        })
    }

    /// Replaces a drum track's complete editor map without moving any existing hit.
    ///
    /// This is the command used by saved maps and templates. The map is embedded in the project,
    /// so opening the project never depends on a user-level library file being present.
    pub fn set_drum_map(&mut self, track: TrackId, map: DrumMap) -> Result<bool, SessionError> {
        self.replace_drum_map(track, map, true)
    }

    /// Installs the map selected for a newly chosen sound source without a second undo step.
    ///
    /// The caller must use this only immediately after an instrument-changing command has
    /// already recorded the complete pre-change project. The replacement then becomes part of
    /// that command's redo snapshot instead of looking like a separate mapping edit.
    pub fn set_drum_source_map(
        &mut self,
        track: TrackId,
        map: DrumMap,
    ) -> Result<bool, SessionError> {
        self.replace_drum_map(track, map, false)
    }

    fn replace_drum_map(
        &mut self,
        track: TrackId,
        map: DrumMap,
        record: bool,
    ) -> Result<bool, SessionError> {
        let current = self.checked_drum_map(track)?;
        let mut next_state = self
            .project
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap()
            .instrument_state
            .clone();
        ensure_map_storage(&next_state)?;
        map.store(&mut next_state);
        let next = DrumMap::load(&next_state).unwrap_or_default();
        if current == next {
            return Ok(false);
        }
        if record {
            self.record(Edit::SetDrumAssignment);
        }
        self.project
            .track_mut(track)
            .unwrap()
            .kind
            .as_instrument_mut()
            .unwrap()
            .instrument_state = next_state;
        Ok(true)
    }

    /// Learn a played note without moving recorded hits. With no target, select
    /// the existing assignment or append a lane for an unassigned pitch.
    pub fn learn_drum_lane(
        &mut self,
        track: TrackId,
        lane: Option<u64>,
        pitch: u8,
    ) -> Result<u64, SessionError> {
        if let Some(id) = lane {
            self.set_drum_lane_note(track, id, pitch, false)?;
            return Ok(id);
        }
        if let Some(existing) = self
            .drum_lanes(track)
            .unwrap_or_default()
            .into_iter()
            .find(|l| l.note == pitch)
        {
            return Ok(existing.id);
        }
        self.add_drum_lane(track, pitch, "")
    }

    /// Appends a named manual lane and returns its stable identity.
    pub fn add_drum_lane(
        &mut self,
        track: TrackId,
        note: u8,
        name: impl Into<String>,
    ) -> Result<u64, SessionError> {
        validate_note(note)?;
        let mut map = self.checked_drum_map(track)?;
        if map.lanes.iter().any(|lane| lane.note == note) {
            return Err(SessionError::InvalidDrumAssignment(format!(
                "MIDI note {note} already has a drum lane"
            )));
        }
        let id = map.add_lane(note, name);
        self.set_drum_map(track, map)?;
        Ok(id)
    }

    /// Renames one manual drum lane. Empty restores its derived role or MIDI label.
    pub fn rename_drum_lane(
        &mut self,
        track: TrackId,
        lane: u64,
        name: impl Into<String>,
    ) -> Result<bool, SessionError> {
        let mut map = self.checked_drum_map(track)?;
        let lane = map
            .lanes
            .iter_mut()
            .find(|candidate| candidate.id == lane)
            .ok_or_else(|| invalid_lane(lane))?;
        let name = name.into().trim().to_string();
        if lane.name == name {
            return Ok(false);
        }
        lane.name = name;
        self.set_drum_map(track, map)
    }

    /// Changes the physical MIDI key of one lane.
    ///
    /// When `move_existing_hits` is true, every current clip hit on the old key moves with the
    /// lane. Otherwise only the mapping changes, leaving the score untouched.
    pub fn set_drum_lane_note(
        &mut self,
        track: TrackId,
        lane: u64,
        note: u8,
        move_existing_hits: bool,
    ) -> Result<bool, SessionError> {
        validate_note(note)?;
        let mut map = self.checked_drum_map(track)?;
        if map
            .lanes
            .iter()
            .any(|candidate| candidate.id != lane && candidate.note == note)
        {
            return Err(SessionError::InvalidDrumAssignment(format!(
                "MIDI note {note} already has a drum lane"
            )));
        }
        let target = map
            .lanes
            .iter_mut()
            .find(|candidate| candidate.id == lane)
            .ok_or_else(|| invalid_lane(lane))?;
        let old_note = target.note;
        if old_note == note {
            return Ok(false);
        }
        target.note = note;
        map.sync_voices_from_lanes();

        self.begin_transaction(Edit::SetDrumAssignment);
        let changed = match self.set_drum_map(track, map) {
            Ok(changed) => changed,
            Err(error) => {
                // An open transaction would disable Undo and autosave until the next gesture.
                self.revert_transaction();
                return Err(error);
            }
        };
        let mut moved = false;
        if move_existing_hits {
            let entry = self.project.track_mut(track).unwrap();
            for clip in entry.kind.note_clips_mut().unwrap() {
                for hit in &mut clip.notes {
                    if hit.pitch == old_note {
                        hit.pitch = note;
                        moved = true;
                    }
                }
            }
        }
        if moved {
            self.invalidate_graph();
        }
        self.end_transaction();
        Ok(changed)
    }

    /// Enables or disables one automatic-generation role on a manual lane.
    ///
    /// A role belongs to at most one lane. Enabling it here removes it from the previous lane.
    pub fn set_drum_lane_role(
        &mut self,
        track: TrackId,
        lane: u64,
        role: DrumRole,
        enabled: bool,
    ) -> Result<bool, SessionError> {
        let mut map = self.checked_drum_map(track)?;
        if !map.lanes.iter().any(|candidate| candidate.id == lane) {
            return Err(invalid_lane(lane));
        }
        let before = map.clone();
        if enabled {
            for candidate in &mut map.lanes {
                candidate.roles.remove(&role);
            }
            map.lanes
                .iter_mut()
                .find(|candidate| candidate.id == lane)
                .unwrap()
                .roles
                .insert(role);
        } else {
            map.lanes
                .iter_mut()
                .find(|candidate| candidate.id == lane)
                .unwrap()
                .roles
                .remove(&role);
        }
        map.sync_voices_from_lanes();
        if map == before {
            return Ok(false);
        }
        self.set_drum_map(track, map)
    }

    /// Removes a manual lane. Existing notes remain as unmapped MIDI hits.
    pub fn remove_drum_lane(&mut self, track: TrackId, lane: u64) -> Result<bool, SessionError> {
        let mut map = self.checked_drum_map(track)?;
        if !map.remove_lane(lane) {
            return Err(invalid_lane(lane));
        }
        self.set_drum_map(track, map)
    }

    /// Moves a manual lane in presentation order.
    pub fn move_drum_lane(
        &mut self,
        track: TrackId,
        lane: u64,
        offset: i32,
    ) -> Result<bool, SessionError> {
        let mut map = self.checked_drum_map(track)?;
        if !map.lanes.iter().any(|candidate| candidate.id == lane) {
            return Err(invalid_lane(lane));
        }
        if !map.move_lane(lane, offset) {
            return Ok(false);
        }
        self.set_drum_map(track, map)
    }

    pub(super) fn checked_drum_map(&self, track: TrackId) -> Result<DrumMap, SessionError> {
        let entry = self
            .project
            .track(track)
            .ok_or(SessionError::UnknownTrack(track.0))?;
        if !entry.kind.is_drum() {
            return Err(SessionError::WrongTrackKind {
                id: track.0,
                actual: entry.kind.label(),
                expected: "a drum track",
            });
        }
        ensure_map_storage(&entry.kind.as_instrument().unwrap().instrument_state)?;
        Ok(
            DrumMap::load(&entry.kind.as_instrument().unwrap().instrument_state)
                .unwrap_or_default(),
        )
    }

    /// Adds, changes or removes one musical role's MIDI address on a drum track.
    ///
    /// `Some(note)` assigns a key from 0 through 127; `None` removes the role. Other roles and
    /// the instrument's own saved state are preserved. An actual change is one undoable edit;
    /// an identical assignment or removal of a missing role changes nothing.
    ///
    /// The map supplies drum editor labels and future generation. This command never rewrites
    /// existing notes, recipes or performance transforms; existing recipes retain their own
    /// assignments for later regeneration. Removing the last role stores an explicit empty map.
    /// Musical assignments do not change the analysis source or rebuild the audio graph.
    pub fn set_drum_assignment(
        &mut self,
        track: TrackId,
        role: DrumRole,
        note: Option<u8>,
    ) -> Result<bool, SessionError> {
        let mut map = self.checked_drum_map(track)?;
        if let Some(note) = note {
            validate_note(note)?;
        }
        if map.voices.get(&role).copied() == note {
            return Ok(false);
        }
        match note {
            Some(note) => {
                for lane in &mut map.lanes {
                    lane.roles.remove(&role);
                }
                let id = map.add_lane(note, String::new());
                map.lanes
                    .iter_mut()
                    .find(|lane| lane.id == id)
                    .unwrap()
                    .roles
                    .insert(role);
            }
            None => {
                for lane in &mut map.lanes {
                    lane.roles.remove(&role);
                }
            }
        }
        map.sync_voices_from_lanes();
        self.set_drum_map(track, map)
    }

    /// [`Self::set_drum_assignment`], then moves the track's generated drum notes onto the map.
    ///
    /// For takes written before the assignment changed. Regenerating one keeps the notes its
    /// recipe saved, so without this a kick reassigned to 36 goes on playing 41. Every generated
    /// voice follows the map as it now stands — the remap [`Self::apply_drum_map`] offers after a
    /// scan — while untagged, hand-placed hits stay where they are. One undo step. Refused,
    /// changing nothing, when a generated voice plays a role the map leaves unassigned.
    pub fn set_drum_assignment_remapping(
        &mut self,
        track: TrackId,
        role: DrumRole,
        note: u8,
    ) -> Result<bool, SessionError> {
        self.checked_drum_map(track)?;
        validate_note(note)?;
        self.begin_transaction(Edit::SetDrumAssignment);
        let mut changed = match self.set_drum_assignment(track, role, Some(note)) {
            Ok(changed) => changed,
            Err(error) => {
                // An open transaction would disable Undo and autosave until the next gesture.
                self.revert_transaction();
                return Err(error);
            }
        };
        // Already checked above, and assigning a note cannot make the track stop being a kit.
        let map = self.checked_drum_map(track).unwrap_or_default();
        let inner = self
            .project
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap();
        let mut clips = inner.clips.clone();
        if let Err(missing) = super::drum_analysis::remap_generated_drums(&mut clips, &map) {
            self.revert_transaction();
            let missing = serde_json::to_value(missing)
                .ok()
                .and_then(|name| name.as_str().map(str::to_owned))
                .unwrap_or_default();
            return Err(SessionError::InvalidDrumAssignment(format!(
                "a generated voice plays {missing}, which has no assignment to move it to"
            )));
        }
        if clips != inner.clips {
            self.project
                .track_mut(track)
                .unwrap()
                .kind
                .as_instrument_mut()
                .unwrap()
                .clips = clips;
            self.invalidate_graph();
            changed = true;
        }
        self.end_transaction();
        Ok(changed)
    }
}

fn validate_note(note: u8) -> Result<(), SessionError> {
    if note > 127 {
        return Err(SessionError::InvalidDrumAssignment(
            "MIDI notes must be between 0 and 127".into(),
        ));
    }
    Ok(())
}

fn ensure_map_storage(state: &auris_core::PluginState) -> Result<(), SessionError> {
    if !state.extra.is_null() && !state.extra.is_object() {
        return Err(SessionError::InvalidDrumAssignment(
            "the instrument's extra state cannot hold an assignment without replacing its data"
                .into(),
        ));
    }
    Ok(())
}

fn invalid_lane(lane: u64) -> SessionError {
    SessionError::InvalidDrumAssignment(format!("unknown drum lane {lane}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixtures::{BAR, Scratch, named_font, session};
    use auris_core::{ClipPreset, ClipRecipe, PresetRef, Ticks};

    #[test]
    fn assignments_preserve_existing_takes_and_change_only_future_generation() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let authored = session.drum_assignments(track).unwrap();
        assert_eq!(authored.voices[&DrumRole::Snare], 38);
        let clip = session
            .generate_clip(
                track,
                Ticks::ZERO,
                BAR,
                ClipRecipe::new(ClipPreset::Snare, 7),
            )
            .unwrap();
        let original = session.midi_clip(clip).unwrap().clone();
        assert!(!original.notes.is_empty());
        let source = session.drum_analysis_source_key(track);
        session.forget_history();
        assert!(
            session
                .set_drum_assignment(track, DrumRole::Snare, Some(84))
                .unwrap()
        );
        let changed = session.drum_assignments(track).unwrap();
        assert_eq!(changed.voices[&DrumRole::Snare], 84);
        for (role, note) in &authored.voices {
            if *role != DrumRole::Snare {
                assert_eq!(changed.voices.get(role), Some(note));
            }
        }
        assert_eq!(session.midi_clip(clip).unwrap(), &original);
        assert_eq!(session.drum_analysis_source_key(track), source);
        assert_eq!(session.undo(), Some(Edit::SetDrumAssignment));
        assert_eq!(session.drum_assignments(track), Some(authored));
        assert_eq!(session.redo(), Some(Edit::SetDrumAssignment));
        assert_eq!(session.drum_assignments(track), Some(changed));
        session.regenerate_clip(clip).unwrap();
        assert_eq!(session.midi_clip(clip).unwrap(), &original);
        let next = session
            .generate_clip(track, BAR, BAR, ClipRecipe::new(ClipPreset::Snare, 7))
            .unwrap();
        assert!(!session.midi_clip(next).unwrap().notes.is_empty());
        assert!(
            session
                .midi_clip(next)
                .unwrap()
                .notes
                .iter()
                .all(|note| note.pitch == 84)
        );
    }

    #[test]
    fn a_remapping_assignment_moves_generated_hits_and_their_recipe_in_one_step() {
        // What a model working over MCP ran into: the snare reassigned, the clip regenerated
        // with the same take, and the snare still on its old key — the recipe kept its own map.
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let clip = session
            .generate_clip(
                track,
                Ticks::ZERO,
                BAR,
                ClipRecipe::new(ClipPreset::Snare, 7),
            )
            .unwrap();
        session
            .add_note(
                clip,
                auris_core::project::Note::new(100, Ticks::ZERO, Ticks::QUARTER),
            )
            .unwrap();
        let original = session.midi_clip(clip).unwrap().clone();
        let authored = session.drum_assignments(track).unwrap();
        session.forget_history();

        assert!(
            session
                .set_drum_assignment_remapping(track, DrumRole::Snare, 84)
                .unwrap()
        );
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert!(
            notes
                .iter()
                .filter(|note| !note.drum_voice.is_empty())
                .all(|note| note.pitch == 84),
            "every generated snare follows the new key: {notes:?}"
        );
        assert!(
            notes
                .iter()
                .any(|note| note.drum_voice.is_empty() && note.pitch == 100),
            "a hand-placed hit stays where it was put"
        );
        // The assignment and the move are one step.
        let moved = session.midi_clip(clip).unwrap().clone();
        assert_eq!(session.undo(), Some(Edit::SetDrumAssignment));
        assert_eq!(session.midi_clip(clip).unwrap(), &original);
        assert_eq!(session.drum_assignments(track), Some(authored));
        assert_eq!(session.undo(), None);
        assert_eq!(session.redo(), Some(Edit::SetDrumAssignment));
        assert_eq!(session.midi_clip(clip).unwrap(), &moved);

        // A regenerated take is written from the moved recipe, so it plays the new key too.
        session.regenerate_clip(clip).unwrap();
        let regenerated = &session.midi_clip(clip).unwrap().notes;
        assert!(!regenerated.is_empty());
        assert!(
            regenerated
                .iter()
                .filter(|note| !note.drum_voice.is_empty())
                .all(|note| note.pitch == 84),
            "{regenerated:?}"
        );
    }

    #[test]
    fn a_remapping_assignment_is_refused_whole_when_a_generated_voice_has_nowhere_to_go() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let clip = session
            .generate_clip(
                track,
                Ticks::ZERO,
                BAR,
                ClipRecipe::new(ClipPreset::Kick, 3),
            )
            .unwrap();
        session
            .set_drum_assignment(track, DrumRole::Kick, None)
            .unwrap();
        let original = session.midi_clip(clip).unwrap().clone();
        let map = session.drum_assignments(track);
        session.forget_history();

        let error = session
            .set_drum_assignment_remapping(track, DrumRole::Snare, 84)
            .unwrap_err();
        assert!(error.to_string().contains("kick"), "{error}");
        assert_eq!(session.midi_clip(clip).unwrap(), &original);
        assert_eq!(
            session.drum_assignments(track),
            map,
            "nor is the assignment kept"
        );
        assert_eq!(session.undo(), None);
    }

    #[test]
    fn a_new_percussion_bank_brings_its_map_and_never_replaces_a_stored_one() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let font = named_font(&mut session, "Custom kit");
        let preset = |bank| PresetRef {
            font,
            bank,
            patch: 0,
        };
        let before = session.drum_assignments(track);
        // A melodic bank declares nothing, and nothing is stored to stand in a later kit's way.
        session.set_track_preset(track, preset(0)).unwrap();
        session.adopt_source_drum_map(track).unwrap();
        assert_eq!(session.drum_assignments(track), Some(DrumMap::default()));
        session.undo();
        assert_eq!(session.drum_assignments(track), before);

        session.set_track_preset(track, preset(128)).unwrap();
        session.adopt_source_drum_map(track).unwrap();
        assert_eq!(
            session.drum_assignments(track),
            Some(DrumMap::general_midi())
        );
        // One undo step takes back the sound and the map that came with it.
        session.undo();
        assert_eq!(session.drum_assignments(track), before);

        session.set_track_preset(track, preset(128)).unwrap();
        session.adopt_source_drum_map(track).unwrap();
        let mut own = DrumMap::default();
        own.add_lane(60, "Mine");
        session.set_drum_map(track, own.clone()).unwrap();
        session.adopt_source_drum_map(track).unwrap();
        assert_eq!(session.drum_assignments(track), Some(own));
        session.set_drum_map(track, DrumMap::default()).unwrap();
        session.adopt_source_drum_map(track).unwrap();
        assert_eq!(
            session.drum_assignments(track),
            Some(DrumMap::default()),
            "an explicitly emptied map stays empty"
        );
    }

    #[test]
    fn empty_soundfont_assignments_can_be_added_removed_and_saved_without_defaults() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let font = named_font(&mut session, "Custom kit");
        let preset = PresetRef {
            font,
            bank: 128,
            patch: 0,
        };
        session.set_track_preset(track, preset).unwrap();
        assert_eq!(session.drum_assignments(track), Some(DrumMap::default()));
        let unassigned = session
            .generate_clip(
                track,
                Ticks::ZERO,
                BAR,
                ClipRecipe::new(ClipPreset::Drums, 1),
            )
            .unwrap();
        assert!(session.midi_clip(unassigned).unwrap().notes.is_empty());
        assert_eq!(
            session.clip_recipe(unassigned).unwrap().drum_map,
            Some(DrumMap::default())
        );
        assert!(
            session
                .set_drum_assignment(track, DrumRole::Kick, Some(0))
                .unwrap()
        );
        let assigned = session
            .generate_clip(track, BAR, BAR, ClipRecipe::new(ClipPreset::Drums, 1))
            .unwrap();
        let hits = &session.midi_clip(assigned).unwrap().notes;
        assert!(!hits.is_empty());
        assert!(
            hits.iter()
                .all(|note| note.pitch == 0 && note.drum_voice == "kick")
        );
        session.regenerate_clip(unassigned).unwrap();
        assert!(session.midi_clip(unassigned).unwrap().notes.is_empty());
        assert!(
            session
                .set_drum_assignment(track, DrumRole::Snare, Some(127))
                .unwrap()
        );
        assert_eq!(session.track_preset(track), Some(preset));
        assert!(
            session
                .set_drum_assignment(track, DrumRole::Kick, None)
                .unwrap()
        );
        assert!(
            session
                .set_drum_assignment(track, DrumRole::Snare, None)
                .unwrap()
        );
        let state = &session
            .project
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap()
            .instrument_state;
        let manual = DrumMap::load(state).unwrap();
        assert!(manual.voices.is_empty());
        assert_eq!(
            manual
                .lanes
                .iter()
                .map(|lane| lane.note)
                .collect::<Vec<_>>(),
            [0, 127]
        );
        let clip = session
            .generate_clip(
                track,
                Ticks::ZERO,
                BAR,
                ClipRecipe::new(ClipPreset::Drums, 1),
            )
            .unwrap();
        assert!(session.midi_clip(clip).unwrap().notes.is_empty());
        let scratch = Scratch::new("manual-drum-map");
        let document = session
            .save_as(&scratch.join("Kit.auris"))
            .unwrap()
            .document;
        let mut loaded = crate::session::fixtures::session();
        loaded.open(&document).unwrap();
        assert_eq!(loaded.drum_assignments(track), Some(manual));
        assert_eq!(loaded.track_preset(track), Some(preset));
        assert!(loaded.midi_clip(clip).unwrap().notes.is_empty());
    }

    #[test]
    fn learning_reuses_lanes_and_leaves_recorded_hits_on_the_original_pitch() {
        let mut s = session();
        let track = s.add_default_drum_track("Kit").unwrap();
        let clip = s.add_midi_clip(track, "Beat", Ticks::ZERO, BAR).unwrap();
        s.add_note(clip, auris_core::Note::new(90, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        let lane = s.learn_drum_lane(track, None, 90).unwrap();
        let rev = s.revision();
        assert_eq!(s.learn_drum_lane(track, None, 90).unwrap(), lane);
        assert_eq!(s.revision(), rev);
        s.learn_drum_lane(track, None, 91).unwrap();
        assert!(s.learn_drum_lane(track, Some(lane), 91).is_err());
        assert_eq!(s.learn_drum_lane(track, Some(lane), 92).unwrap(), lane);
        assert_eq!(s.midi_clip(clip).unwrap().notes[0].pitch, 90);
        assert!(
            s.drum_lanes(track)
                .unwrap()
                .iter()
                .any(|l| l.id == lane && l.note == 92)
        );
    }

    #[test]
    fn manual_lanes_are_named_ordered_role_optional_and_can_move_existing_hits() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let clip = session
            .add_midi_clip(track, "Beat", Ticks::ZERO, BAR)
            .unwrap();
        session
            .add_note(clip, auris_core::Note::new(39, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        session.forget_history();

        let lane = session.add_drum_lane(track, 39, "Clap").unwrap();
        assert!(session.rename_drum_lane(track, lane, "Hand Clap").unwrap());
        assert!(
            session
                .set_drum_lane_role(track, lane, DrumRole::Snare, true)
                .unwrap()
        );
        let map = session.drum_assignments(track).unwrap();
        assert_eq!(map.voices[&DrumRole::Snare], 39);
        assert_eq!(
            map.lanes.iter().find(|item| item.id == lane).unwrap().name,
            "Hand Clap"
        );
        assert!(session.move_drum_lane(track, lane, -20).unwrap());
        assert_eq!(session.drum_lanes(track).unwrap()[0].id, lane);

        assert!(session.set_drum_lane_note(track, lane, 40, false).unwrap());
        assert_eq!(session.midi_clip(clip).unwrap().notes[0].pitch, 39);
        assert!(session.set_drum_lane_note(track, lane, 41, true).unwrap());
        assert_eq!(session.midi_clip(clip).unwrap().notes[0].pitch, 39);
        session
            .add_note(
                clip,
                auris_core::Note::new(41, Ticks::QUARTER, Ticks::QUARTER),
            )
            .unwrap();
        assert!(session.set_drum_lane_note(track, lane, 42, true).is_err());
        assert!(session.set_drum_lane_note(track, lane, 43, true).unwrap());
        assert_eq!(session.midi_clip(clip).unwrap().notes[1].pitch, 43);

        let before_remove = session.drum_assignments(track).unwrap();
        assert!(session.remove_drum_lane(track, lane).unwrap());
        assert!(
            !session
                .drum_assignments(track)
                .unwrap()
                .lanes
                .iter()
                .any(|item| item.id == lane)
        );
        assert_eq!(session.undo(), Some(Edit::SetDrumAssignment));
        assert_eq!(session.drum_assignments(track), Some(before_remove));
    }

    #[test]
    fn invalid_or_unchanged_assignments_leave_history_and_source_state_alone() {
        let mut session = session();
        let drum = session.add_default_drum_track("Kit").unwrap();
        let melodic = session.add_default_instrument_track("Keys").unwrap();
        session.forget_history();
        assert_eq!(session.drum_assignments(melodic), None);
        assert!(
            session
                .set_drum_assignment(melodic, DrumRole::Kick, Some(36))
                .is_err()
        );
        assert!(
            session
                .set_drum_assignment(TrackId(u64::MAX), DrumRole::Kick, Some(36))
                .is_err()
        );
        for note in [128, 255] {
            assert!(
                session
                    .set_drum_assignment(drum, DrumRole::Kick, Some(note))
                    .is_err()
            );
        }
        assert!(
            !session
                .set_drum_assignment(drum, DrumRole::Kick, Some(36))
                .unwrap()
        );
        assert!(!session.can_undo());
        let state = &mut session
            .project
            .track_mut(drum)
            .unwrap()
            .kind
            .as_instrument_mut()
            .unwrap()
            .instrument_state;
        state.set_hosted_bytes(&[9, 8, 7]);
        assert!(
            session
                .set_drum_assignment(drum, DrumRole::Kick, Some(73))
                .unwrap()
        );
        assert_eq!(
            session
                .project
                .track(drum)
                .unwrap()
                .kind
                .as_instrument()
                .unwrap()
                .instrument_state
                .hosted_bytes(),
            Some(vec![9, 8, 7])
        );
        session.forget_history();
        let state = &mut session
            .project
            .track_mut(drum)
            .unwrap()
            .kind
            .as_instrument_mut()
            .unwrap()
            .instrument_state;
        state.extra = serde_json::json!(["opaque"]);
        assert!(
            session
                .set_drum_assignment(drum, DrumRole::Kick, Some(73))
                .is_err()
        );
        assert_eq!(
            session
                .project
                .track(drum)
                .unwrap()
                .kind
                .as_instrument()
                .unwrap()
                .instrument_state
                .extra,
            serde_json::json!(["opaque"])
        );
        assert!(!session.can_undo());
    }
}
