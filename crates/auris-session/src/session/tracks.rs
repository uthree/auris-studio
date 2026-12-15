//! What plays, and where its audio goes.
//!
//! Adding, removing, reordering and renaming a track; its colour, height, mute and solo; the
//! instrument or the preset it plays; the outputs that carry its signal on, each at a level and
//! a tap point of its own. A bus is a [`TrackKind`](auris_core::TrackKind) rather than a thing of its own, so every
//! command here that addresses a strip by [`TrackId`] addresses a bus too — which is why routing
//! lives with tracks instead of with the mixer.
//!
//! The three `require_*` helpers at the end are how everything above refuses an id nothing owns
//! *before* it records an undo step; [`Session::require_track`] is shared with the files that
//! address a track from the other end.

use auris_core::plugin::{PluginKind, PluginState};
#[cfg(test)]
use auris_core::project::DrumMap;
use auris_core::{Color, Destination, Output, PresetRef, Tap, Track, TrackId};
use auris_engine::EngineCommand;
use auris_sampler::{SAMPLER_ID, store_preset, stored_preset};

use crate::error::SessionError;
use crate::history::Edit;
use crate::param::ParamTarget;

use super::Session;

/// Shortest a lane may be made, in pixels.
///
/// A lane still has to hold a name and the buttons beside it; below this the header stops being
/// something anybody can hit.
pub const MIN_TRACK_HEIGHT: f32 = 24.0;

/// Tallest a lane may be made, in pixels.
///
/// Not a limit anyone reaches on purpose — it is the guard against a drag that ran away, and
/// against a document that arrived with a nonsense number in it.
pub const MAX_TRACK_HEIGHT: f32 = 400.0;

#[cfg(test)]
fn authored_drum_kit_map() -> DrumMap {
    auris_synth::authored_drum_map(auris_synth::DrumKit::ID).unwrap_or_default()
}

impl Session {
    /// Appends an instrument track.
    pub fn add_instrument_track(
        &mut self,
        name: impl Into<String>,
        instrument_id: &str,
    ) -> Result<TrackId, SessionError> {
        if !self.registry.has_instrument(instrument_id) {
            return Err(SessionError::UnknownPlugin(instrument_id.to_string()));
        }
        self.record(Edit::AddInstrumentTrack);
        let id = self.project.add_instrument_track(name, instrument_id);
        self.invalidate_graph();
        Ok(id)
    }

    /// Appends an instrument track playing whatever the registry nominates as its default.
    pub fn add_default_instrument_track(
        &mut self,
        name: impl Into<String>,
    ) -> Result<TrackId, SessionError> {
        let instrument = self
            .registry
            .default_instrument_id()
            .ok_or_else(|| SessionError::UnknownPlugin("<any instrument>".into()))?
            .to_string();
        self.add_instrument_track(name, &instrument)
    }

    /// Appends a drum track using a registered instrument.
    pub fn add_drum_track(
        &mut self,
        name: impl Into<String>,
        instrument_id: &str,
    ) -> Result<TrackId, SessionError> {
        if !self.registry.has_instrument(instrument_id) {
            return Err(SessionError::UnknownPlugin(instrument_id.to_string()));
        }
        self.record(Edit::AddDrumTrack);
        let id = self.project.add_drum_track(name, instrument_id);
        if let Some(map) = auris_synth::authored_drum_map(instrument_id) {
            map.store(
                &mut self
                    .project
                    .track_mut(id)
                    .unwrap()
                    .kind
                    .as_instrument_mut()
                    .unwrap()
                    .instrument_state,
            );
        }
        self.invalidate_graph();
        Ok(id)
    }

    /// Appends a drum track using the built-in kit.
    pub fn add_default_drum_track(
        &mut self,
        name: impl Into<String>,
    ) -> Result<TrackId, SessionError> {
        self.add_drum_track(name, auris_synth::DrumKit::ID)
    }

    /// Appends an audio track.
    pub fn add_audio_track(&mut self, name: impl Into<String>) -> TrackId {
        self.record(Edit::AddAudioTrack);
        let id = self.project.add_audio_track(name);
        self.invalidate_graph();
        id
    }

    /// Appends a bus: a mixing point that nothing is routed to yet.
    pub fn add_bus_track(&mut self, name: impl Into<String>) -> TrackId {
        self.record(Edit::AddBusTrack);
        let id = self.project.add_bus_track(name);
        self.invalidate_graph();
        id
    }

    /// Routes a track to one destination alone, at unity after the fader.
    ///
    /// Refused when the destination is not a bus, or when the route would make a signal loop back
    /// on itself. Both are checked before anything is recorded: a command that pushes an undo step
    /// and then fails has cost the user a rung that reverses nothing and a redo branch that is
    /// simply gone.
    pub fn set_track_output(&mut self, id: TrackId, to: Destination) -> Result<(), SessionError> {
        self.set_track_outputs(id, &[Output::new(to)])
    }

    /// Replaces all of a track's outputs atomically; an empty slice disconnects the track.
    ///
    /// Outputs sharing a destination and tap are collapsed to the first, every bus and loop and
    /// level is checked before anything is recorded, and the automation of any output that did
    /// not survive goes with it.
    pub fn set_track_outputs(
        &mut self,
        id: TrackId,
        outputs: &[Output],
    ) -> Result<(), SessionError> {
        self.require_track(id)?;
        for output in outputs {
            if !output.gain_db.is_finite() {
                return Err(SessionError::NotFinite(output.gain_db as f64));
            }
            if let Some(bus) = output.bus() {
                self.require_bus(bus)?;
                if self.project.routing_would_cycle(id, bus) {
                    return Err(SessionError::RoutingLoop {
                        from: id.0,
                        to: bus.0,
                    });
                }
            }
        }
        let mut unique: Vec<Output> = Vec::new();
        for output in outputs {
            if !unique.iter().any(|kept| kept.key() == output.key()) {
                unique.push(*output);
            }
        }
        if self.project.track(id).is_some_and(|t| t.outputs == unique) {
            return Ok(());
        }
        self.record(Edit::SetTrackOutput);
        if let Some(track) = self.project.track_mut(id) {
            track.outputs = unique;
        }
        self.project.prune_output_automation();
        self.invalidate_graph();
        Ok(())
    }

    /// Adds an output to `to` at unity after the fader, keeping every existing one.
    ///
    /// Unity because an output is added in order to be heard: starting it at silence would make
    /// the first thing every user does be to undo the default. Asking for one the track already
    /// has changes nothing.
    pub fn add_track_output(&mut self, id: TrackId, to: Destination) -> Result<(), SessionError> {
        let mut outputs = self
            .project
            .track(id)
            .ok_or(SessionError::UnknownTrack(id.0))?
            .outputs
            .clone();
        outputs.push(Output::new(to));
        self.set_track_outputs(id, &outputs)
    }

    /// Adds a new destination or removes every output going there, regardless of its tap.
    pub fn toggle_track_output(
        &mut self,
        id: TrackId,
        to: Destination,
    ) -> Result<(), SessionError> {
        let track = self
            .project
            .track(id)
            .ok_or(SessionError::UnknownTrack(id.0))?;
        if track.outputs.iter().any(|output| output.to == to) {
            let kept: Vec<_> = track
                .outputs
                .iter()
                .copied()
                .filter(|output| output.to != to)
                .collect();
            self.set_track_outputs(id, &kept)
        } else {
            self.add_track_output(id, to)
        }
    }

    /// Removes exactly one output, leaving the track disconnected when none remain.
    pub fn remove_track_output(
        &mut self,
        id: TrackId,
        to: Destination,
        tap: Tap,
    ) -> Result<(), SessionError> {
        self.require_output(id, to, tap)?;
        let outputs: Vec<_> = self.project.tracks[self.require_track(id)?]
            .outputs
            .iter()
            .copied()
            .filter(|existing| existing.key() != (to, tap))
            .collect();
        self.set_track_outputs(id, &outputs)
    }

    /// Turns the level of one of a track's outputs, in decibels.
    ///
    /// A knob rather than a structural edit, so the change travels as a command and the graph is
    /// left where it is. The undo step is [`Edit::AdjustParameter`] over
    /// [`ParamTarget::Output`], the same one [`Self::set_param`] records — so a drag on one output
    /// folds into a single step whichever of the two paths the frontend reached it by, and
    /// turning a *different* output starts a new one.
    pub fn set_output_gain(
        &mut self,
        id: TrackId,
        to: Destination,
        tap: Tap,
        gain_db: f32,
    ) -> Result<(), SessionError> {
        let (index, position) = self.require_output(id, to, tap)?;
        if !gain_db.is_finite() {
            return Err(SessionError::NotFinite(gain_db as f64));
        }
        self.record_repeating(Edit::AdjustParameter(ParamTarget::Output {
            track: id,
            to,
            tap,
        }));
        self.project.tracks[index].outputs[position].gain_db = gain_db;
        self.send(EngineCommand::SetOutputGain {
            track: index,
            output: position,
            gain_db,
        });
        Ok(())
    }

    /// Moves one of a track's outputs before or after the fader, its automation with it.
    ///
    /// Where the copy is taken from is part of the graph's shape rather than a value in it, so
    /// unlike the level this rebuilds. Refused when the track already has an output to the same
    /// place taken at `tap`, because the two would be one output.
    pub fn set_output_tap(
        &mut self,
        id: TrackId,
        to: Destination,
        from: Tap,
        tap: Tap,
    ) -> Result<(), SessionError> {
        let (index, position) = self.require_output(id, to, from)?;
        if from == tap {
            return Ok(());
        }
        if self.project.tracks[index]
            .outputs
            .iter()
            .any(|output| output.key() == (to, tap))
        {
            return Err(SessionError::DuplicateOutput {
                track: id.0,
                to,
                tap,
            });
        }
        self.record(Edit::SetOutputTap);
        self.project.tracks[index].outputs[position].tap = tap;
        self.project.automation.retarget(
            ParamTarget::Output {
                track: id,
                to,
                tap: from,
            },
            ParamTarget::Output { track: id, to, tap },
        );
        self.invalidate_graph();
        Ok(())
    }

    /// Switches one output between taking its signal before and after the fader.
    pub fn toggle_output_tap(
        &mut self,
        id: TrackId,
        to: Destination,
        from: Tap,
    ) -> Result<(), SessionError> {
        let tap = match from {
            Tap::PreFader => Tap::PostFader,
            Tap::PostFader => Tap::PreFader,
        };
        self.set_output_tap(id, to, from, tap)
    }

    /// Every bus in the project, for a routing picker.
    pub fn buses(&self) -> impl Iterator<Item = &Track> {
        self.project
            .tracks
            .iter()
            .filter(|track| track.kind.is_bus())
    }

    /// `true` when `id` could be routed into `bus` without the signal looping back on itself.
    ///
    /// The rule a picker should grey a row out by, worked out here rather than in each frontend:
    /// which destinations are legal is a fact about the document, and a UI that decided it for
    /// itself would eventually disagree with the command that has to enforce it.
    pub fn can_route(&self, id: TrackId, bus: TrackId) -> bool {
        self.project
            .track(bus)
            .is_some_and(|track| track.kind.is_bus())
            && bus != id
            && !self.project.routing_would_cycle(id, bus)
    }

    /// The buses `id` could be routed into without making a loop.
    pub fn available_buses(&self, id: TrackId) -> Vec<TrackId> {
        self.buses()
            .map(|bus| bus.id)
            .filter(|bus| self.can_route(id, *bus))
            .collect()
    }

    /// Removes a track.
    pub fn remove_track(&mut self, id: TrackId) -> Result<(), SessionError> {
        self.require_track(id)?;
        self.record(Edit::DeleteTrack);
        // A layer on the track keeps the part rather than falling silent: deleting the source is
        // a command aimed at it, not at the instruments stacked on its notes.
        self.detach_layers_of(id);
        self.project.remove_track(id);
        // An arm on a track that no longer exists would refuse the next take rather than being
        // ignored by it, and the button that could clear it has gone with the track.
        self.disarm_track(id);
        if self.monitored.contains(&id) {
            self.monitored.retain(|held| *held != id);
            self.publish_monitors();
            self.close_input_if_idle();
        }
        self.invalidate_graph();
        Ok(())
    }

    /// Moves a track to a new position in the list, clamping into range.
    ///
    /// Structural, so the graph is rebuilt: the engine addresses tracks by *position*, and every
    /// index in flight would otherwise point one track away from what it named. Nothing the
    /// document holds is addressed that way — automation lanes, a routing output and a send all
    /// name a track by id — so the mix survives the move unchanged.
    pub fn move_track(&mut self, id: TrackId, to_index: usize) -> Result<(), SessionError> {
        let from = self.require_track(id)?;
        let to = to_index.min(self.project.tracks.len().saturating_sub(1));
        if from == to {
            return Ok(());
        }
        self.record(Edit::MoveTrack);
        self.project.move_track(id, to);
        self.invalidate_graph();
        Ok(())
    }

    /// Renames a track.
    pub fn rename_track(
        &mut self,
        id: TrackId,
        name: impl Into<String>,
    ) -> Result<(), SessionError> {
        self.require_track(id)?;
        self.record(Edit::RenameTrack);
        if let Some(track) = self.project.track_mut(id) {
            track.name = name.into();
        }
        Ok(())
    }

    /// Tints a track, and the clips on it.
    ///
    /// New tracks use their kind's palette slot; this command overrides that choice.
    /// Nothing is heard, so the graph is left alone.
    pub fn set_track_color(&mut self, id: TrackId, color: Color) -> Result<(), SessionError> {
        self.require_track(id)?;
        if self
            .project
            .track(id)
            .is_some_and(|track| track.color == color)
        {
            return Ok(());
        }
        self.record(Edit::SetTrackColor);
        if let Some(track) = self.project.track_mut(id) {
            track.color = color;
        }
        Ok(())
    }

    /// Tints several tracks as one undoable step, and reports how many actually changed.
    ///
    /// Every track is checked before any is touched, so an unknown id changes nothing. Pairs
    /// that already have their colour are not counted, and when none changes no step is
    /// recorded. A track named twice takes the last colour given.
    pub fn set_track_colors(&mut self, colors: &[(TrackId, Color)]) -> Result<usize, SessionError> {
        for (id, _) in colors {
            self.require_track(*id)?;
        }
        let mut wanted: Vec<(TrackId, Color)> = Vec::new();
        for &(id, color) in colors {
            match wanted.iter_mut().find(|(seen, _)| *seen == id) {
                Some(entry) => entry.1 = color,
                None => wanted.push((id, color)),
            }
        }
        wanted.retain(|(id, color)| self.project.track(*id).is_some_and(|t| t.color != *color));
        if wanted.is_empty() {
            return Ok(0);
        }
        self.record(Edit::SetTrackColors);
        for (id, color) in &wanted {
            if let Some(track) = self.project.track_mut(*id) {
                track.color = *color;
            }
        }
        Ok(wanted.len())
    }

    /// Silences or unsilences a track.
    pub fn set_track_mute(&mut self, id: TrackId, mute: bool) -> Result<(), SessionError> {
        let index = self.require_track(id)?;
        if self.project.tracks[index].mixer.mute == mute {
            return Ok(());
        }
        self.record(Edit::MuteTrack);
        self.project.tracks[index].mixer.mute = mute;
        self.send(EngineCommand::SetTrackMute { index, mute });
        Ok(())
    }

    /// Solos or unsolos a track.
    pub fn set_track_solo(&mut self, id: TrackId, solo: bool) -> Result<(), SessionError> {
        let index = self.require_track(id)?;
        if self.project.tracks[index].mixer.solo == solo {
            return Ok(());
        }
        self.record(Edit::SoloTrack);
        if let Some(track) = self.project.track_mut(id) {
            track.mixer.solo = solo;
        }
        self.send(EngineCommand::SetSoloResolution(
            self.project.solo_resolution().into_boxed_slice(),
        ));
        Ok(())
    }

    /// Replaces a track's instrument, discarding the previous plugin's parameter values and the
    /// automation that drove them. Selecting the built-in drum kit on a drum track also
    /// installs that kit's authored role assignments in the same undo step.
    pub fn set_track_instrument(
        &mut self,
        id: TrackId,
        instrument_id: &str,
    ) -> Result<(), SessionError> {
        self.set_track_instrument_choice(id, instrument_id, None)
    }

    pub(super) fn set_track_instrument_choice(
        &mut self,
        id: TrackId,
        instrument_id: &str,
        choice: Option<PluginState>,
    ) -> Result<(), SessionError> {
        if self.registry.descriptor(instrument_id).map(|d| d.kind) != Some(PluginKind::Instrument) {
            return Err(SessionError::UnknownPlugin(instrument_id.to_string()));
        }
        self.require_track(id)?;
        // An audio track has no instrument to change. This used to fall through the `if let`
        // below, do nothing, and report success — after recording an undo step for the edit it
        // had not made, so the history grew a rung that reversed nothing. The guard belongs here
        // rather than in whichever frontend happens to remember: the invariant is the document's.
        if !self
            .project
            .track(id)
            .is_some_and(|track| track.kind.is_instrument())
        {
            return Err(SessionError::WrongTrackKind {
                id: id.0,
                // The track's own word for itself: a singer track refuses here too, because
                // its preview voice is chosen by its kind rather than by a picker.
                actual: self
                    .project
                    .track(id)
                    .map_or("a track", |track| track.kind.label()),
                expected: "an instrument track",
            });
        }
        if self.project.track(id).is_some_and(|track| {
            track
                .kind
                .as_instrument()
                .is_some_and(|inner| inner.instrument_id == instrument_id && choice.is_none())
        }) {
            return Ok(());
        }
        self.record(Edit::ChangeInstrument);
        let drum = self
            .project
            .track(id)
            .is_some_and(|track| track.kind.is_drum());
        if let Some(inner) = self
            .project
            .track_mut(id)
            .and_then(|track| track.kind.as_instrument_mut())
        {
            inner.instrument_id = instrument_id.to_string();
            // The drum sampler's pads are the track's lanes, so they come with it: a kit's Kick
            // and Snare rows are where its files go next.
            let lanes = auris_core::project::DrumMap::load(&inner.instrument_state)
                .filter(|_| drum && instrument_id == auris_sampler::DRUM_SAMPLER_ID);
            // The saved values belong to the old plugin; applying them to a different one would
            // write another plugin's numbers into unrelated controls.
            inner.instrument_state = choice.unwrap_or_default();
            if let Some(lanes) = lanes {
                lanes.store(&mut inner.instrument_state);
            }
            // The sampler chosen by itself is a sampler for recordings, waiting for its files: a
            // SoundFont sound is chosen as a sound, through `set_track_preset`, and a bare sampler
            // falling back to whichever font happened to be loaded first would be a piano nobody
            // asked for.
            if instrument_id == auris_sampler::SAMPLER_ID {
                auris_sampler::store_zones(&mut inner.instrument_state, &[]);
            }
            // And the file with them. This one is not cosmetic: a track still naming a `.clap`
            // while its id is a registry id is a track the session keeps a hosted instance
            // alive for, of a plugin that file does not contain and never will.
            inner.file = None;
        }
        // A named patch also replaces the previous patch's parameter automation.
        self.project.remove_instrument_automation(id);
        if self
            .project
            .track(id)
            .is_some_and(|track| track.kind.is_drum())
            && let Some(map) = auris_synth::authored_drum_map(instrument_id)
        {
            // This map is part of the built-in kits' authored source contract. Other sources
            // remain unassigned because their MIDI roles cannot be inferred safely.
            self.set_drum_source_map(id, map)?;
        }
        self.invalidate_graph();
        Ok(())
    }

    /// Points a track at one of an imported SoundFont's sounds.
    ///
    /// Choosing a sound implies choosing the instrument that makes it, so a track playing
    /// anything else is switched to the sampler as part of the same edit — which is what makes
    /// picking a preset out of a library one gesture rather than two.
    ///
    /// A track already on the sampler keeps its level, reverb and chorus — and the lanes that
    /// drive them: those are how the player is set up, not which sound it is playing, and losing
    /// them every time somebody auditioned a neighbouring preset would be its own small tragedy.
    /// A track arriving from another instrument loses both, because they described that plugin.
    pub fn set_track_preset(&mut self, id: TrackId, preset: PresetRef) -> Result<(), SessionError> {
        self.require_track(id)?;
        if !self
            .project
            .track(id)
            .is_some_and(|track| track.kind.is_instrument())
        {
            return Err(SessionError::WrongTrackKind {
                id: id.0,
                // The track's own word for itself: a singer track refuses here too, because
                // its preview voice is chosen by its kind rather than by a picker.
                actual: self
                    .project
                    .track(id)
                    .map_or("a track", |track| track.kind.label()),
                expected: "an instrument track",
            });
        }
        if !self.project.soundfonts.contains_key(&preset.font) {
            return Err(SessionError::UnknownSoundFont(preset.font.0));
        }
        self.record(Edit::ChoosePreset);
        let mut swapped = false;
        if let Some(inner) = self
            .project
            .track_mut(id)
            .and_then(|track| track.kind.as_instrument_mut())
        {
            if inner.instrument_id != SAMPLER_ID {
                inner.instrument_id = SAMPLER_ID.to_string();
                inner.instrument_state = PluginState::empty();
                inner.file = None;
                swapped = true;
            }
            store_preset(&mut inner.instrument_state, preset);
        }
        if swapped {
            // The track was playing something else a moment ago, so its lanes were addressed to
            // that plugin's parameters. After the `record`, so that undo brings them back.
            self.project.remove_instrument_automation(id);
        }
        self.invalidate_graph();
        Ok(())
    }

    /// Points a track at a General MIDI sound out of the shipped library, adopting the font
    /// into the project when it is not referenced yet.
    ///
    /// Supported families choose editable native instruments; other hints use an optional font.
    /// One undo step for both: a font adopted for a choice that was then taken back is a
    /// reference nothing plays. `bank` and `patch` are the sound's address in the font — a
    /// kit lives in bank 128, a melodic program in bank 0 — and which reading a program
    /// number gets is the caller's decision, made where the part's kind is known.
    pub fn set_track_general_midi(
        &mut self,
        id: TrackId,
        bank: i32,
        patch: i32,
    ) -> Result<(), SessionError> {
        self.require_track(id)?;
        // The kind check `set_track_preset` would make, made before anything is adopted or
        // recorded: a refusal after the adoption would leave the font behind it.
        if !self
            .project
            .track(id)
            .is_some_and(|track| track.kind.is_instrument())
        {
            return Err(SessionError::WrongTrackKind {
                id: id.0,
                actual: self
                    .project
                    .track(id)
                    .map_or("a track", |track| track.kind.label()),
                expected: "an instrument track",
            });
        }
        self.begin_transaction(Edit::ChoosePreset);
        match self.use_native_sound(id, bank, patch) {
            Ok(true) => {
                self.end_transaction();
                return Ok(());
            }
            Err(error) => {
                self.revert_transaction();
                return Err(error);
            }
            Ok(false) => {}
        }
        let Some(font) = self.adopt_general_midi_here() else {
            self.end_transaction();
            return Err(SessionError::LibraryMissing);
        };
        let outcome = self.set_track_preset(id, PresetRef { font, bank, patch });
        self.end_transaction();
        outcome
    }

    /// Which SoundFont sound a track plays, or `None` when it plays something else entirely.
    pub fn track_preset(&self, id: TrackId) -> Option<PresetRef> {
        let inner = self.project.track(id)?.kind.as_instrument()?;
        if inner.instrument_id != SAMPLER_ID {
            return None;
        }
        stored_preset(&inner.instrument_state)
    }

    /// Copies a track, its clips and its whole effect chain, below the original.
    pub fn duplicate_track(&mut self, id: TrackId) -> Result<TrackId, SessionError> {
        self.require_track(id)?;
        self.record(Edit::DuplicateTrack);
        let copy = self
            .project
            .duplicate_track(id)
            .ok_or(SessionError::UnknownTrack(id.0))?;
        self.invalidate_graph();
        Ok(copy)
    }

    /// Sets a track's lane height, for frontends that draw one.
    ///
    /// Recorded like every other track property, and for the same two reasons rather than one:
    /// `record` is what puts a step on the undo stack, and it is also what marks the document
    /// dirty. A stored field written without it is a change that cannot be taken back *and* one
    /// that autosave does not know happened — so a lane resized and nothing else touched
    /// afterwards is a lane that is its old height again on the next open.
    pub fn set_track_height(&mut self, id: TrackId, height: f32) -> Result<(), SessionError> {
        self.require_track(id)?;
        // `clamp` would pass a NaN straight into a stored field; the floor is as good an answer
        // as any to a height that is not a number.
        let height = if height.is_finite() {
            height.clamp(MIN_TRACK_HEIGHT, MAX_TRACK_HEIGHT)
        } else {
            MIN_TRACK_HEIGHT
        };
        if self
            .project
            .track(id)
            .is_some_and(|track| track.height == height)
        {
            return Ok(());
        }
        self.record(Edit::SetTrackHeight);
        if let Some(track) = self.project.track_mut(id) {
            track.height = height;
        }
        Ok(())
    }

    /// Sets every track lane to the same height.
    ///
    /// Recorded once for the whole list, so a frontend can expose one track-density control
    /// without making Undo walk through the tracks one at a time.
    pub fn set_all_track_heights(&mut self, height: f32) {
        let height = if height.is_finite() {
            height.clamp(MIN_TRACK_HEIGHT, MAX_TRACK_HEIGHT)
        } else {
            MIN_TRACK_HEIGHT
        };
        if self
            .project
            .tracks
            .iter()
            .all(|track| track.height == height)
        {
            return;
        }
        self.record(Edit::SetTrackHeight);
        for track in &mut self.project.tracks {
            track.height = height;
        }
    }

    pub(super) fn require_track(&self, id: TrackId) -> Result<usize, SessionError> {
        self.project
            .track_index(id)
            .ok_or(SessionError::UnknownTrack(id.0))
    }

    /// A track that exists *and* is a mixing point, which is the only thing audio can be sent to.
    fn require_bus(&self, id: TrackId) -> Result<usize, SessionError> {
        let index = self.require_track(id)?;
        match self.project.tracks[index].kind.is_bus() {
            true => Ok(index),
            false => Err(SessionError::NotABus(id.0)),
        }
    }

    /// The track's index and the output's position in its list, both of which the engine
    /// addresses things by.
    fn require_output(
        &self,
        id: TrackId,
        to: Destination,
        tap: Tap,
    ) -> Result<(usize, usize), SessionError> {
        let index = self.require_track(id)?;
        let position = self.project.tracks[index]
            .outputs
            .iter()
            .position(|existing| existing.key() == (to, tap))
            .ok_or(SessionError::UnknownOutput {
                track: id.0,
                to,
                tap,
            })?;
        Ok((index, position))
    }

    /// A unit-range value fit to store: clamped, with non-finite input becoming the floor.
    ///
    /// `clamp` passes NaN through, and this layer owns the promise that what goes into the
    /// document can come back out of it — `serde_json` writes a non-finite float as `null`,
    /// which no `f32` field will ever deserialise again.
    pub(super) fn finite_unit(value: f32) -> f32 {
        if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixtures::{named_font, session, session_with_clip, undo_depth};
    use auris_core::param::ParamId;
    use auris_core::time::Ticks;
    use auris_core::{Note, SoundFontId};

    /// A session holding one instrument track and one bus, with nothing routed yet.
    fn routed_session() -> (Session, TrackId, TrackId) {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").expect("track");
        let bus = session.add_bus_track("Reverb");
        (session, track, bus)
    }

    #[test]
    fn a_track_moves_up_and_down_the_list_in_one_step() {
        let mut session = session();
        let first = session.add_default_instrument_track("A").expect("track");
        let second = session.add_default_instrument_track("B").expect("track");
        let third = session.add_default_instrument_track("C").expect("track");
        let order = |session: &Session| -> Vec<TrackId> {
            session
                .project
                .tracks
                .iter()
                .map(|track| track.id)
                .collect()
        };

        session.move_track(first, 2).expect("to the end");
        assert_eq!(order(&session), vec![second, third, first]);
        session.undo().expect("a step");
        assert_eq!(order(&session), vec![first, second, third]);

        // Past the end is the end rather than an error: a hand that overshoots means the bottom.
        session.move_track(first, 99).expect("clamped");
        assert_eq!(order(&session), vec![second, third, first]);
        // And a move to where it already is changes nothing and records nothing.
        let before = undo_depth(&mut session);
        session.move_track(first, 2).expect("already there");
        assert_eq!(undo_depth(&mut session), before);
    }

    #[test]
    fn reordering_tracks_leaves_the_routing_alone() {
        // Everything in the document names a track by id, so a bus may end up *above* the tracks
        // feeding it — which is only a fact about the list, not about the mix. The renderer walks
        // the routing order rather than the list, so what is heard does not change.
        let (mut session, kick, bus) = routed_session();
        session
            .set_track_output(kick, Destination::Bus(bus))
            .unwrap();
        session.set_param(ParamTarget::TrackGain(bus), -6.0);

        session.move_track(bus, 0).expect("the bus goes first");
        assert_eq!(session.project.tracks[0].id, bus);
        assert_eq!(
            session.project.track(kick).unwrap().outputs,
            vec![Output::to_bus(bus)]
        );
        assert_eq!(session.project.track(bus).unwrap().mixer.gain_db, -6.0);
        // A bus above its feeders is still rendered after them.
        let order = session.project.routing_order();
        let at = |id: TrackId| {
            let index = session.project.track_index(id).unwrap();
            order.iter().position(|slot| *slot == index).unwrap()
        };
        assert!(at(kick) < at(bus));
    }

    #[test]
    fn a_track_routes_into_a_bus_and_back_out_to_the_master() {
        let (mut session, track, bus) = routed_session();
        session
            .set_track_output(track, Destination::Bus(bus))
            .expect("a bus is a legal destination");
        assert_eq!(
            session.project.track(track).unwrap().outputs,
            vec![Output::to_bus(bus)]
        );

        // And it is one undo step, which puts the track back on the master.
        session.undo().expect("a step");
        assert_eq!(
            session.project.track(track).unwrap().outputs,
            vec![Output::master()]
        );
    }

    #[test]
    fn only_a_bus_can_be_routed_into() {
        let (mut session, track, _) = routed_session();
        let other = session.add_audio_track("Sample");
        let error = session
            .set_track_output(track, Destination::Bus(other))
            .expect_err("an audio track is not a mixing point");
        assert!(matches!(error, SessionError::NotABus(id) if id == other.0));
        assert!(matches!(
            session.add_track_output(track, Destination::Bus(other)),
            Err(SessionError::NotABus(_))
        ));
    }

    #[test]
    fn a_refused_route_costs_neither_a_step_nor_the_redo_branch() {
        // Validation before `record`, stated as a test: a command that pushes a step and then
        // fails leaves a rung that reverses nothing and throws away whatever could be redone.
        let (mut session, track, bus) = routed_session();
        session
            .set_track_output(track, Destination::Bus(bus))
            .unwrap();
        session.undo().expect("back to the master");
        // Two steps behind and one ahead: exactly the state a refused command must not disturb.

        let _ = session.set_track_output(track, Destination::Bus(TrackId(9_999)));
        let _ = session.add_track_output(track, Destination::Bus(TrackId(9_999)));

        assert!(session.redo().is_some(), "the redo branch was thrown away");
        assert_eq!(
            session.project.track(track).unwrap().outputs,
            vec![Output::to_bus(bus)]
        );
        // And nothing was pushed: one undo is back at the master, with no phantom rung between.
        session.undo().expect("a step");
        assert_eq!(
            session.project.track(track).unwrap().outputs,
            vec![Output::master()]
        );
    }

    #[test]
    fn routing_that_would_loop_is_refused() {
        let (mut session, _, first) = routed_session();
        let second = session.add_bus_track("Delay");
        session
            .set_track_output(first, Destination::Bus(second))
            .expect("one bus into another is fine");

        let error = session
            .set_track_output(second, Destination::Bus(first))
            .expect_err("that closes the circle");
        assert!(matches!(
            error,
            SessionError::RoutingLoop { from, to } if from == second.0 && to == first.0
        ));
        // A second output round the same circle is refused for the same reason, and so is a bus
        // into itself — a loop has no order it can be rendered in either way.
        assert!(matches!(
            session.add_track_output(second, Destination::Bus(first)),
            Err(SessionError::RoutingLoop { .. })
        ));
        assert!(matches!(
            session.set_track_output(first, Destination::Bus(first)),
            Err(SessionError::RoutingLoop { .. })
        ));
    }

    #[test]
    fn what_may_be_routed_where_is_one_rule_the_picker_and_the_command_share() {
        // A frontend greys a row out by this and the command refuses by the same facts, so the
        // list can never offer something the session would then turn down.
        let (mut session, track, first) = routed_session();
        let second = session.add_bus_track("Delay");
        let audio = session.add_audio_track("Sample");
        session
            .set_track_output(first, Destination::Bus(second))
            .unwrap();

        assert!(session.can_route(track, first));
        assert!(session.can_route(first, second));
        // Round the circle, into itself, into something that is not a bus, and into a track that
        // was never made.
        assert!(!session.can_route(second, first));
        assert!(!session.can_route(first, first));
        assert!(!session.can_route(track, audio));
        assert!(!session.can_route(track, TrackId(9_999)));

        // And every one of those refusals is the error the command gives back.
        for (from, to) in [(second, first), (first, first)] {
            assert!(matches!(
                session.set_track_output(from, Destination::Bus(to)),
                Err(SessionError::RoutingLoop { .. })
            ));
        }
        assert!(matches!(
            session.set_track_output(track, Destination::Bus(audio)),
            Err(SessionError::NotABus(_))
        ));
    }

    #[test]
    fn the_buses_offered_are_the_ones_that_would_not_loop() {
        // The list a picker shows is a fact about the document, so it is worked out here rather
        // than in each frontend — one that offered an illegal destination would be offering an
        // error message.
        let (mut session, track, first) = routed_session();
        let second = session.add_bus_track("Delay");
        session
            .set_track_output(first, Destination::Bus(second))
            .unwrap();

        assert_eq!(session.available_buses(track), vec![first, second]);
        // `first` already feeds `second`, so `second` cannot feed it back — and no bus can feed
        // itself.
        assert_eq!(session.available_buses(second), Vec::new());
        assert_eq!(session.available_buses(first), vec![second]);
    }

    #[test]
    fn an_added_output_starts_at_unity_after_the_fader() {
        // An output is added in order to be heard. Starting it at silence would make the first
        // thing every user does be to undo the default.
        let (mut session, track, bus) = routed_session();
        session
            .add_track_output(track, Destination::Bus(bus))
            .expect("an output");
        let outputs = &session.project.track(track).unwrap().outputs;
        assert_eq!(outputs, &vec![Output::master(), Output::to_bus(bus)]);
    }

    #[test]
    fn turning_one_output_repeatedly_is_one_step_and_turning_another_is_a_new_one() {
        let (mut session, track, bus) = routed_session();
        let to = Destination::Bus(bus);
        session.add_track_output(track, to).unwrap();
        session
            .set_output_tap(track, to, Tap::PostFader, Tap::PreFader)
            .unwrap();
        session.add_track_output(track, to).unwrap();
        let before = undo_depth(&mut session);
        while session.redo().is_some() {}

        for level in [-1.0, -2.0, -3.0] {
            session
                .set_output_gain(track, to, Tap::PreFader, level)
                .unwrap();
        }
        session
            .set_output_gain(track, to, Tap::PostFader, -9.0)
            .unwrap();
        assert_eq!(
            undo_depth(&mut session),
            before + 2,
            "a drag on one output folds; moving to another must not"
        );
    }

    #[test]
    fn moving_an_output_onto_a_tap_it_already_has_is_refused_and_its_automation_follows() {
        let (mut session, track, bus) = routed_session();
        let to = Destination::Bus(bus);
        session.add_track_output(track, to).unwrap();
        let post = ParamTarget::Output {
            track,
            to,
            tap: Tap::PostFader,
        };
        let pre = ParamTarget::Output {
            track,
            to,
            tap: Tap::PreFader,
        };
        session.set_automation_point(post, crate::prelude::Ticks::ZERO, -6.0);
        session
            .set_output_tap(track, to, Tap::PostFader, Tap::PreFader)
            .unwrap();
        assert!(session.project.automation.lane(post).is_none());
        assert!(session.project.automation.lane(pre).is_some());

        session.add_track_output(track, to).unwrap();
        assert!(matches!(
            session.set_output_tap(track, to, Tap::PostFader, Tap::PreFader),
            Err(SessionError::DuplicateOutput { .. })
        ));
    }

    #[test]
    fn an_output_to_a_deleted_bus_leaves_with_it() {
        let (mut session, track, bus) = routed_session();
        session
            .set_track_output(track, Destination::Bus(bus))
            .unwrap();
        session
            .set_output_tap(track, Destination::Bus(bus), Tap::PostFader, Tap::PreFader)
            .unwrap();
        session
            .add_track_output(track, Destination::Bus(bus))
            .unwrap();

        session.remove_track(bus).expect("the bus goes");
        let track = session.project.track(track).unwrap();
        assert_eq!(track.outputs, vec![Output::master()]);
    }

    #[test]
    fn an_output_that_is_not_there_is_named_rather_than_ignored() {
        let (mut session, track, bus) = routed_session();
        let error = session
            .set_output_gain(track, Destination::Bus(bus), Tap::PreFader, -6.0)
            .expect_err("no such output");
        assert!(matches!(
            error,
            SessionError::UnknownOutput { track: t, tap: Tap::PreFader, .. } if t == track.0
        ));
    }

    #[test]
    fn an_output_level_that_is_not_a_number_is_refused() {
        // The same promise every stored float carries: `serde_json` writes a non-finite as
        // `null`, and no `f32` field will ever read that back.
        let (mut session, track, _) = routed_session();
        assert!(matches!(
            session.set_output_gain(track, Destination::Master, Tap::PostFader, f32::NAN),
            Err(SessionError::NotFinite(_))
        ));
        assert_eq!(
            session.project.track(track).unwrap().outputs[0].gain_db,
            0.0,
            "the refused value must not have landed"
        );
    }

    #[test]
    fn a_new_track_never_starts_on_the_sampler() {
        // The sampler sorts first by plugin id, so before there was a nominated default it won
        // the "first registered instrument" race — and a new track came up silent.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").expect("track");
        let instrument = session
            .project
            .track(track)
            .and_then(|t| t.kind.as_instrument())
            .map(|inner| inner.instrument_id.clone())
            .expect("an instrument track");
        assert_ne!(instrument, SAMPLER_ID);
        assert_eq!(instrument, crate::registry::DEFAULT_INSTRUMENT);
    }

    #[test]
    fn choosing_a_sound_also_chooses_the_instrument_that_makes_it() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").expect("track");
        let font = named_font(&mut session, "Orchestra");
        let preset = PresetRef {
            font,
            bank: 0,
            patch: 40,
        };

        session.set_track_preset(track, preset).expect("chosen");

        let inner = session
            .project
            .track(track)
            .and_then(|t| t.kind.as_instrument())
            .expect("an instrument track");
        assert_eq!(inner.instrument_id, SAMPLER_ID);
        assert_eq!(session.track_preset(track), Some(preset));
    }

    #[test]
    fn drum_kind_and_notes_survive_soundfont_and_builtin_source_changes_and_undo() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let clip = session
            .add_midi_clip(track, "Hits", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session
            .add_note(clip, auris_core::Note::new(38, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        let notes = session.midi_clip(clip).unwrap().notes.clone();
        let font = named_font(&mut session, "Kit library");
        assert!(session.project.set_hosted_instrument(
            track,
            "clap:kit",
            auris_core::AssetPath::external("/plugins/kit.clap")
        ));
        let preset = PresetRef {
            font,
            bank: 128,
            patch: 0,
        };
        session.set_track_preset(track, preset).unwrap();
        assert!(session.project.track(track).unwrap().kind.is_drum());
        assert!(
            !session
                .project
                .track(track)
                .unwrap()
                .kind
                .as_instrument()
                .unwrap()
                .is_hosted()
        );
        assert_eq!(session.track_preset(track), Some(preset));
        session
            .set_track_instrument(track, auris_synth::NoiseDrum::ID)
            .unwrap();
        assert!(session.project.track(track).unwrap().kind.is_drum());
        assert_eq!(session.midi_clip(clip).unwrap().notes, notes);
        session.undo();
        assert!(session.project.track(track).unwrap().kind.is_drum());
        assert_eq!(session.track_preset(track), Some(preset));
    }

    #[test]
    fn selecting_the_builtin_drum_kit_installs_its_authored_map() {
        let mut session = session();
        let track = session
            .add_drum_track("Kit", auris_synth::NoiseDrum::ID)
            .unwrap();
        assert!(session.drum_assignments(track).unwrap().lanes.is_empty());

        session
            .set_track_instrument(track, auris_synth::DrumKit::ID)
            .unwrap();

        assert_eq!(
            session.drum_assignments(track).unwrap(),
            authored_drum_kit_map()
        );
    }

    #[test]
    fn an_electronic_kit_names_every_pad_in_its_lanes() {
        let mut session = session();
        let track = session
            .add_drum_track("Beat", auris_synth::ElectroStyle::Trap.id())
            .unwrap();
        let map = session.drum_assignments(track).unwrap();
        assert_eq!(map, auris_synth::electro_drum_map());
        assert_eq!(map.voices.get(&auris_core::DrumRole::Kick), Some(&36));
        let clap = map.lanes.iter().find(|lane| lane.note == 39).unwrap();
        assert_eq!(clap.name, "Clap");
        assert!(map.lanes.iter().any(|lane| lane.note == 35));

        // Switching between kits brings the new kit's map along; to the noise drum, none.
        session
            .set_track_instrument(track, auris_synth::DrumKit::ID)
            .unwrap();
        assert_eq!(
            session.drum_assignments(track).unwrap(),
            authored_drum_kit_map()
        );
        session
            .set_track_instrument(track, auris_synth::ElectroStyle::Edm.id())
            .unwrap();
        assert_eq!(
            session.drum_assignments(track).unwrap(),
            auris_synth::electro_drum_map()
        );
    }

    #[test]
    fn switching_to_an_unknown_drum_source_does_not_inherit_the_old_map() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        session
            .set_track_instrument(track, auris_synth::NoiseDrum::ID)
            .unwrap();

        assert!(session.drum_assignments(track).unwrap().lanes.is_empty());
    }

    #[test]
    fn selecting_the_current_drum_kit_preserves_explicit_empty_and_partial_maps() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let mut partial = DrumMap::default();
        partial.add_lane(60, "custom kick");
        for map in [DrumMap::default(), partial] {
            session.set_drum_map(track, map.clone()).unwrap();
            session.forget_history();
            session
                .set_track_instrument(track, auris_synth::DrumKit::ID)
                .unwrap();
            assert_eq!(session.drum_assignments(track).unwrap(), map);
            assert!(!session.can_undo());
        }
    }

    #[test]
    fn builtin_drum_kit_map_is_restored_with_instrument_undo_and_redo() {
        let mut session = session();
        let track = session
            .add_drum_track("Kit", auris_synth::NoiseDrum::ID)
            .unwrap();
        session.forget_history();

        session
            .set_track_instrument(track, auris_synth::DrumKit::ID)
            .unwrap();
        assert_eq!(
            session.drum_assignments(track).unwrap(),
            authored_drum_kit_map()
        );

        assert_eq!(session.undo(), Some(Edit::ChangeInstrument));
        assert_eq!(
            session
                .project
                .track(track)
                .unwrap()
                .kind
                .as_instrument()
                .unwrap()
                .instrument_id,
            auris_synth::NoiseDrum::ID
        );
        assert!(session.drum_assignments(track).unwrap().lanes.is_empty());

        assert_eq!(session.redo(), Some(Edit::ChangeInstrument));
        assert_eq!(
            session.drum_assignments(track).unwrap(),
            authored_drum_kit_map()
        );
    }

    #[test]
    fn auditioning_a_second_preset_keeps_how_the_player_is_set_up() {
        // Level, reverb and chorus describe the player, not the sound it is playing. Clearing
        // them every time somebody tried the next preset along would be its own small tragedy.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").expect("track");
        let font = named_font(&mut session, "Orchestra");
        session
            .set_track_preset(
                track,
                PresetRef {
                    font,
                    bank: 0,
                    patch: 40,
                },
            )
            .expect("chosen");
        if let Some(inner) = session
            .project
            .track_mut(track)
            .and_then(|t| t.kind.as_instrument_mut())
        {
            inner.instrument_state.params.insert("level".into(), -6.0);
        }
        let knob = ParamTarget::Instrument {
            track,
            param: ParamId(0),
        };
        assert!(session.set_automation_point(knob, Ticks::ZERO, 0.0));

        let second = PresetRef {
            font,
            bank: 0,
            patch: 41,
        };
        session.set_track_preset(track, second).expect("chosen");

        let inner = session
            .project
            .track(track)
            .and_then(|t| t.kind.as_instrument())
            .expect("an instrument track");
        assert_eq!(session.track_preset(track), Some(second));
        assert_eq!(inner.instrument_state.params.get("level"), Some(&-6.0));
        // The plugin did not change, so its curves still address exactly what they were drawn
        // for. Dropping them here would lose a sweep to the act of trying the next patch along.
        assert!(
            session.automation().lane(knob).is_some(),
            "an audition is not a change of plugin"
        );
    }

    #[test]
    fn a_preset_from_a_font_the_project_does_not_have_is_refused() {
        // The id would end up in the document and resolve to nothing for the rest of its life.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").expect("track");
        session.forget_history();

        let refused = session.set_track_preset(
            track,
            PresetRef {
                font: SoundFontId(999),
                bank: 0,
                patch: 0,
            },
        );
        assert!(matches!(refused, Err(SessionError::UnknownSoundFont(999))));
        assert!(!session.can_undo(), "a refused edit left a step behind");
        assert_eq!(session.track_preset(track), None);
    }

    #[test]
    fn an_audio_track_has_no_sound_to_choose() {
        let mut session = session();
        let audio = session.add_audio_track("Sample");
        let font = named_font(&mut session, "Orchestra");
        session.forget_history();

        let refused = session.set_track_preset(
            audio,
            PresetRef {
                font,
                bank: 0,
                patch: 0,
            },
        );
        assert!(matches!(refused, Err(SessionError::WrongTrackKind { .. })));
        assert!(!session.can_undo(), "a refused edit left a step behind");
    }

    #[test]
    fn a_track_on_another_instrument_reports_no_preset() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").expect("track");
        assert_eq!(session.track_preset(track), None);
    }

    #[test]
    fn an_audio_track_has_no_instrument_to_change() {
        // This used to return `Ok` having changed nothing and recorded an undo step anyway, so
        // the history grew a rung that reversed nothing at all.
        let mut session = session();
        let audio = session.add_audio_track("Sample");
        let instrument = session
            .registry()
            .default_instrument_id()
            .expect("the default registry has instruments")
            .to_string();
        session.forget_history();

        let refused = session.set_track_instrument(audio, &instrument);
        assert!(matches!(refused, Err(SessionError::WrongTrackKind { .. })));
        assert!(!session.can_undo(), "a refused edit left a step behind");
    }

    #[test]
    fn unknown_plugin_ids_are_refused_rather_than_stored() {
        let mut session = session();
        let error = session
            .add_instrument_track("Ghost", "nobody.synth.missing")
            .unwrap_err();
        assert!(matches!(error, SessionError::UnknownPlugin(_)));
        assert!(session.project().tracks.is_empty());

        let track = session.add_default_instrument_track("Real").unwrap();
        assert!(matches!(
            session.add_effect(Some(track), "nobody.fx.missing"),
            Err(SessionError::UnknownPlugin(_))
        ));
        assert!(
            session
                .project()
                .track(track)
                .unwrap()
                .mixer
                .effects
                .is_empty()
        );
    }

    #[test]
    fn changing_the_instrument_discards_the_old_plugin_state() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let first = ParamTarget::Instrument {
            track,
            param: ParamId(0),
        };
        session.set_param(first, 1.0);
        assert!(session.set_automation_point(first, Ticks::ZERO, 1.0));

        session
            .set_track_instrument(track, "auris.synth.fm2")
            .unwrap();
        let state = &session
            .project()
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap()
            .instrument_state;
        assert!(
            state.params.is_empty(),
            "another plugin's values must not survive the swap"
        );
        // A lane names the track and the parameter's index, never the plugin, so one left behind
        // would go on sweeping whatever the new instrument keeps at that index.
        assert!(
            session.automation().lane(first).is_none(),
            "another plugin's curve must not survive the swap either"
        );

        // The removal sits after the `record`, so the whole edit comes back together.
        assert_eq!(session.undo(), Some(Edit::ChangeInstrument));
        assert!(
            session.automation().lane(first).is_some(),
            "undo put the instrument back without its automation"
        );
    }

    #[test]
    fn choosing_the_current_instrument_keeps_its_state_and_records_nothing() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let target = ParamTarget::Instrument {
            track,
            param: ParamId(0),
        };
        session.set_param(target, 0.25);
        let instrument = session
            .project()
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap()
            .instrument_id
            .clone();
        session.forget_history();
        session.set_track_instrument(track, &instrument).unwrap();

        let state = &session
            .project()
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap()
            .instrument_state;
        assert_eq!(state.params.values().next().copied(), Some(0.25));
        assert!(
            !session.can_undo(),
            "reselecting the instrument did not add an undo step"
        );
    }

    #[test]
    fn choosing_a_sound_drops_the_lanes_that_drove_the_old_instrument() {
        // Picking a preset switches a track off its synth, which is a change of plugin like any
        // other — and the lanes belonged to the synth.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").expect("track");
        let font = named_font(&mut session, "Orchestra");
        let first = ParamTarget::Instrument {
            track,
            param: ParamId(0),
        };
        assert!(session.set_automation_point(first, Ticks::ZERO, 1.0));

        session
            .set_track_preset(
                track,
                PresetRef {
                    font,
                    bank: 0,
                    patch: 40,
                },
            )
            .expect("chosen");
        assert!(
            session.automation().lane(first).is_none(),
            "the synth's curve stayed behind to drive the sampler"
        );

        assert_eq!(session.undo(), Some(Edit::ChoosePreset));
        assert!(
            session.automation().lane(first).is_some(),
            "undo put the instrument back without its automation"
        );
    }

    #[test]
    fn duplicating_a_track_is_one_undo_step() {
        let (mut session, track, _) = session_with_clip();
        let copy = session.duplicate_track(track).unwrap();
        assert_eq!(session.project().tracks.len(), 2);
        assert_ne!(copy, track);

        session.undo().unwrap();
        assert_eq!(session.project().tracks.len(), 1);
    }

    #[test]
    fn duplicating_a_safe_dense_track_is_not_a_project_size_limit() {
        let mut session = session();
        let track = session.add_default_instrument_track("Dense").unwrap();
        let clip = session
            .add_midi_clip(track, "Loop", Ticks::ZERO, Ticks(1))
            .unwrap();
        session.project.midi_clip_mut(clip).unwrap().notes = (0..1_000)
            .map(|_| Note::new(60, Ticks::ZERO, Ticks(1)))
            .collect();
        session.set_clip_loop(clip, Ticks(500)).unwrap();

        let mut latest = track;
        for _ in 0..4 {
            latest = session.duplicate_track(latest).unwrap();
        }

        assert_eq!(session.project.tracks.len(), 5);
        assert!(session.project.validate_loop_expansion().is_ok());
    }

    #[test]
    fn a_track_keeps_the_colour_it_is_given_and_it_is_one_undo_step() {
        let mut session = self::tests::session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let was = session.project().track(track).unwrap().color;
        let wanted = Color::PALETTE
            .iter()
            .copied()
            .find(|color| *color != was)
            .expect("the palette has more than one entry");
        session.forget_history();

        session.set_track_color(track, wanted).unwrap();
        assert_eq!(session.project().track(track).unwrap().color, wanted);
        // The same colour again is not an edit; a palette full of them would otherwise fill the
        // undo stack with steps that undo nothing visible.
        session.set_track_color(track, wanted).unwrap();
        assert_eq!(undo_depth(&mut session), 1);

        session.set_track_color(track, was).unwrap();
        assert_eq!(session.undo(), Some(Edit::SetTrackColor));
        assert_eq!(session.project().track(track).unwrap().color, wanted);
    }

    #[test]
    fn recolouring_several_tracks_is_one_step_that_skips_unchanged_ones() {
        let mut session = self::tests::session();
        let lead = session.add_default_instrument_track("Lead").unwrap();
        let pad = session.add_default_instrument_track("Pad").unwrap();
        let bass = session.add_default_instrument_track("Bass").unwrap();
        let before = session.project().track(bass).unwrap().color;
        session.forget_history();

        // An unknown track refuses the whole batch rather than half of it.
        assert!(
            session
                .set_track_colors(&[(lead, Color(0x123456)), (TrackId(9_999), Color(0))])
                .is_err()
        );
        assert_ne!(
            session.project().track(lead).unwrap().color,
            Color(0x123456)
        );

        let changed = session
            .set_track_colors(&[
                (lead, Color(0x123456)),
                (pad, Color(0x111111)),
                (pad, Color(0x654321)),
                (bass, before),
            ])
            .unwrap();
        assert_eq!(changed, 2, "the bass already had its colour");
        assert_eq!(session.project().track(pad).unwrap().color, Color(0x654321));
        assert_eq!(undo_depth(&mut session), 1);
        assert_eq!(
            session
                .set_track_colors(&[(lead, Color(0x123456))])
                .unwrap(),
            0
        );

        assert_eq!(session.undo(), Some(Edit::SetTrackColors));
        assert_eq!(
            session.project().track(lead).unwrap().color,
            Color::INSTRUMENT
        );
        assert_eq!(
            session.project().track(pad).unwrap().color,
            Color::INSTRUMENT
        );
    }

    #[test]
    fn resizing_a_lane_is_an_edit_like_every_other_track_property() {
        // It writes a stored field, so it has to go through `record` — which is what puts the
        // step on the undo stack and, just as importantly, what marks the document dirty. Written
        // straight, a resize was neither undoable nor autosaved: the lane came back its old height
        // on the next open unless something else happened to be edited after it.
        let mut session = session();
        let track = session.add_audio_track("Vocals");
        session.forget_history();
        assert!(!session.is_dirty());
        let was = session.project().track(track).unwrap().height;

        session.set_track_height(track, 180.0).unwrap();
        assert_eq!(session.project().track(track).unwrap().height, 180.0);
        assert!(session.is_dirty(), "a resize is a change to the document");

        session.undo().expect("a step to undo");
        assert_eq!(session.project().track(track).unwrap().height, was);

        // Out of range and not-a-number both land inside the bounds rather than in the document.
        session.set_track_height(track, 10_000.0).unwrap();
        assert_eq!(
            session.project().track(track).unwrap().height,
            MAX_TRACK_HEIGHT
        );
        session.set_track_height(track, f32::NAN).unwrap();
        assert_eq!(
            session.project().track(track).unwrap().height,
            MIN_TRACK_HEIGHT
        );

        // And setting the height it already has is not a step, like every sibling command.
        let depth = undo_depth(&mut session);
        session.set_track_height(track, MIN_TRACK_HEIGHT).unwrap();
        assert_eq!(undo_depth(&mut session), depth);
    }

    #[test]
    fn resizing_the_track_list_changes_every_lane_in_one_undo_step() {
        let mut session = session();
        let first = session.add_audio_track("Vocals");
        session.add_audio_track("Guitar");
        session.set_track_height(first, 120.0).unwrap();
        let before: Vec<f32> = session
            .project()
            .tracks
            .iter()
            .map(|track| track.height)
            .collect();
        session.forget_history();

        session.set_all_track_heights(32.0);
        assert!(
            session
                .project()
                .tracks
                .iter()
                .all(|track| track.height == 32.0)
        );

        assert_eq!(session.undo(), Some(Edit::SetTrackHeight));
        assert_eq!(
            session
                .project()
                .tracks
                .iter()
                .map(|track| track.height)
                .collect::<Vec<_>>(),
            before
        );
    }
}
