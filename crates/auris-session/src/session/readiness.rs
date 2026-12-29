//! Playback prerequisites, queried without changing the document.

use std::path::PathBuf;

use super::{Session, SingerTakeState};
use auris_core::TrackId;
use auris_core::project::Track;
use auris_sampler::{plays_soundfont, takes_recordings};

/// What will play for a track, independently of its mute/solo state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackState {
    /// The instrument or rendered singer take is available.
    Ready,
    /// The sampler has no loaded font and valid preset.
    MissingSoundfont,
    /// The sampler plays recordings and names none, or a file could not be loaded.
    MissingSample,
    /// The requested instrument could not be loaded.
    MissingInstrument,
    /// Singer notes play through the temporary guide synthesizer.
    GuideVoice,
    /// The rendered singer take predates the current score or voice selection.
    StaleVocal,
}

/// The current playback readiness of a note track.
#[derive(Clone, Debug, serde::Serialize)]
pub struct PlaybackReadiness {
    /// Stable track identifier.
    pub track: TrackId,
    /// Track display name.
    pub name: String,
    /// Current instrument/take state.
    pub state: PlaybackState,
}

/// Why a track that has notes to play makes no sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SilenceCause {
    /// The SoundFont its sound comes from is not loaded, or no sound was ever chosen.
    MissingSoundfont,
    /// Its sampler has no sample, or a sample's file could not be loaded.
    MissingSample,
    /// Its instrument is one this installation cannot load.
    MissingInstrument,
}

impl SilenceCause {
    /// The cause behind a readiness state, or `None` for a state that still makes sound.
    ///
    /// A guide voice and a stale take are both *audible*: wrong, perhaps, and the singer panel
    /// says so, but not the silence this is about.
    pub fn of(state: PlaybackState) -> Option<Self> {
        match state {
            PlaybackState::MissingSoundfont => Some(Self::MissingSoundfont),
            PlaybackState::MissingSample => Some(Self::MissingSample),
            PlaybackState::MissingInstrument => Some(Self::MissingInstrument),
            PlaybackState::Ready | PlaybackState::GuideVoice | PlaybackState::StaleVocal => None,
        }
    }
}

/// A track whose notes will play as silence, and why.
///
/// What an export asks about before it writes a file: a render does not fail because a sound is
/// absent — the track is simply quiet — so a mix missing its piano is otherwise indistinguishable
/// from a mix, and one missing every part is a file of nothing that reports success.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct SilentTrack {
    /// Stable track identifier.
    pub track: TrackId,
    /// Track display name.
    pub name: String,
    /// What is missing.
    pub cause: SilenceCause,
    /// The SoundFont file the track's sound comes from, as the document stores it, when the
    /// cause is a font the document names and this session could not load.
    pub soundfont: Option<PathBuf>,
}

impl SilentTrack {
    /// An English account for a command line, a log and a model.
    ///
    /// The window says these things through `auris-i18n`, from the same fields.
    pub fn describe(&self) -> String {
        let name = &self.name;
        match (self.cause, &self.soundfont) {
            (SilenceCause::MissingSoundfont, Some(path)) => {
                format!("{name}: its SoundFont was not found ({})", path.display())
            }
            (SilenceCause::MissingSoundfont, None) => {
                format!("{name}: no SoundFont sound is chosen")
            }
            (SilenceCause::MissingSample, _) => {
                format!("{name}: its sampler has no sample, or the sample was not found")
            }
            (SilenceCause::MissingInstrument, _) => {
                format!("{name}: its instrument could not be loaded")
            }
        }
    }
}

/// Whether a track has anything to play: it is not muted, and an unmuted clip holds a note.
fn has_notes_to_play(track: &Track) -> bool {
    !track.mixer.mute
        && track.kind.note_clips().is_some_and(|clips| {
            clips
                .iter()
                .any(|clip| !clip.muted && clip.playable_notes().next().is_some())
        })
}

impl Session {
    /// The tracks that have notes to play and nothing to play them with.
    ///
    /// Muted tracks and tracks without notes are left out: neither was going to be heard. So is
    /// a singer with no take, which plays through the guide voice. What is left is exactly the
    /// set of parts a render would write as silence, in track order.
    pub fn silent_tracks(&self) -> Vec<SilentTrack> {
        self.playback_readiness()
            .into_iter()
            .filter_map(|readiness| {
                let cause = SilenceCause::of(readiness.state)?;
                let track = self.project.track(readiness.track)?;
                if !has_notes_to_play(track) {
                    return None;
                }
                let soundfont = (cause == SilenceCause::MissingSoundfont)
                    .then(|| self.track_preset(track.id))
                    .flatten()
                    .filter(|preset| !self.soundfont_is_loaded(preset.font))
                    .and_then(|preset| self.project.soundfonts.get(&preset.font))
                    .map(|font| font.path.as_stored().to_path_buf());
                Some(SilentTrack {
                    track: track.id,
                    name: readiness.name,
                    cause,
                    soundfont,
                })
            })
            .collect()
    }

    /// Missing sounds that affect at least one exported half-open tick range.
    ///
    /// Compare at the output rate, including notes chased at the start of a cut.
    /// As with [`Self::silent_tracks`], solo routing is left to the caller.
    pub fn silent_tracks_in_ranges(
        &self,
        ranges: impl IntoIterator<Item = (auris_core::time::Ticks, auris_core::time::Ticks)>,
        sample_rate: Option<u32>,
    ) -> Vec<SilentTrack> {
        let mut silent = self.silent_tracks();
        if silent.is_empty() {
            return silent;
        }
        let project = &self.project;
        let rate = sample_rate.map(f64::from).unwrap_or(project.sample_rate);
        let frame = |tick| project.tempo_map.ticks_to_samples(tick, rate).raw();
        let mut cuts = ranges
            .into_iter()
            .map(|(start, end)| (frame(start.max_zero()), frame(end.max_zero())))
            .filter(|(start, end)| start < end)
            .collect::<Vec<_>>();
        cuts.sort_unstable();
        // Merge adjacent sections so each performed note needs just one lookup.
        let mut spans: Vec<(u64, u64)> = Vec::new();
        for (start, end) in cuts {
            if let Some(last) = spans.last_mut()
                && start <= last.1
            {
                last.1 = last.1.max(end);
            } else {
                spans.push((start, end));
            }
        }
        let overlaps = |start, end| {
            let index = spans.partition_point(|&(_, stop)| stop <= start);
            spans.get(index).is_some_and(|&(from, _)| from < end)
        };
        silent.retain(|warning| {
            let Some(clips) = project
                .track(warning.track)
                .and_then(|track| track.kind.note_clips())
            else {
                return false;
            };
            clips.iter().filter(|clip| !clip.muted).any(|clip| {
                if !overlaps(
                    frame(clip.start),
                    frame(clip.sounding_end()).saturating_add(1),
                ) {
                    return false;
                }
                // Never expand a clip beyond the renderer's event budget.
                if clip.looped_note_instances().is_err() {
                    return true;
                }
                clip.sounding_notes_with_meter(
                    project.tempo_map.bpm_at(clip.start),
                    project.signatures.clone(),
                )
                .any(|note| {
                    let start = frame(clip.start + note.start);
                    let end = frame(clip.start + note.end()).max(start.saturating_add(1));
                    overlaps(start, end)
                })
            })
        });
        silent
    }

    /// Presets selectable through the shipped General MIDI library, or an empty list when
    /// that library is unavailable. Other loaded SoundFonts are deliberately not included.
    pub fn general_midi_presets(&self) -> Vec<crate::prelude::SoundFontPreset> {
        crate::library::shipped(crate::library::GENERAL_MIDI)
            .and_then(crate::library::installed)
            .and_then(|path| self.project.soundfont_at(self.project_folder(), &path))
            .filter(|id| self.soundfont_is_loaded(*id))
            .map(|id| self.soundfont_presets(id))
            .unwrap_or_default()
    }

    /// Whether the standard General MIDI library is loaded and can be selected by program.
    pub fn general_midi_available(&self) -> bool {
        crate::library::shipped(crate::library::GENERAL_MIDI)
            .and_then(crate::library::installed)
            .and_then(|path| self.project.soundfont_at(self.project_folder(), &path))
            .is_some_and(|id| self.soundfont_is_loaded(id))
    }

    /// Reports unavailable instruments and guide/stale vocals before inspection or export.
    pub fn playback_readiness(&self) -> Vec<PlaybackReadiness> {
        self.project
            .tracks
            .iter()
            .filter_map(|track| {
                let state = if track.kind.is_singer() {
                    match self.singer_take_state(track.id).ok()? {
                        SingerTakeState::Absent => PlaybackState::GuideVoice,
                        SingerTakeState::Behind => PlaybackState::StaleVocal,
                        SingerTakeState::Current => PlaybackState::Ready,
                    }
                } else {
                    let instrument = track.kind.as_instrument()?;
                    if plays_soundfont(&instrument.instrument_id, &instrument.instrument_state) {
                        let ready = self.track_preset(track.id).is_some_and(|preset| {
                            self.soundfont_presets(preset.font)
                                .iter()
                                .any(|p| p.bank == preset.bank && p.patch == preset.patch)
                        });
                        if ready {
                            PlaybackState::Ready
                        } else {
                            PlaybackState::MissingSoundfont
                        }
                    } else if takes_recordings(&instrument.instrument_id) {
                        if self.track_sample_is_loaded(track.id) {
                            PlaybackState::Ready
                        } else {
                            PlaybackState::MissingSample
                        }
                    } else if self.registry.has_instrument(&instrument.instrument_id)
                        || self.hosted_instrument_name(track.id).is_some()
                    {
                        PlaybackState::Ready
                    } else {
                        PlaybackState::MissingInstrument
                    }
                };
                Some(PlaybackReadiness {
                    track: track.id,
                    name: track.name.clone(),
                    state,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_sampler::SAMPLER_ID;
    #[test]
    fn sampler_registration_does_not_promise_loaded_samples() {
        let mut session = Session::new(super::super::SessionOptions::headless()).unwrap();
        session
            .add_instrument_track("Empty sampler", SAMPLER_ID)
            .unwrap();
        session.add_singer_track("Unsung");
        // Chosen as an instrument, the sampler waits for recordings rather than playing a font.
        let waiting = session
            .add_default_instrument_track("Empty sampler for recordings")
            .unwrap();
        session.set_track_instrument(waiting, SAMPLER_ID).unwrap();
        let report = session.playback_readiness();
        assert_eq!(report[0].state, PlaybackState::MissingSoundfont);
        assert_eq!(report[1].state, PlaybackState::GuideVoice);
        assert_eq!(report[2].state, PlaybackState::MissingSample);
        assert!(!session.general_midi_available());
        assert!(session.general_midi_presets().is_empty());
    }

    #[test]
    fn only_a_track_with_notes_to_play_is_a_silent_track() {
        use auris_core::time::Ticks;

        let mut session = Session::new(super::super::SessionOptions::headless()).unwrap();
        let empty = session
            .add_instrument_track("No notes", SAMPLER_ID)
            .unwrap();
        let muted = session.add_instrument_track("Muted", SAMPLER_ID).unwrap();
        let playing = session.add_instrument_track("Playing", SAMPLER_ID).unwrap();
        let sounding = session.add_default_instrument_track("Synth").unwrap();
        for track in [muted, playing, sounding] {
            let clip = session
                .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
                .unwrap();
            session
                .add_note(
                    clip,
                    auris_core::project::Note::new(60, Ticks::ZERO, Ticks::QUARTER),
                )
                .unwrap();
        }
        session.set_track_mute(muted, true).unwrap();

        let silent = session.silent_tracks();
        assert_eq!(silent.len(), 1, "{silent:?}");
        assert_eq!(silent[0].track, playing);
        assert_eq!(silent[0].cause, SilenceCause::MissingSoundfont);
        assert_eq!(silent[0].soundfont, None, "no sound was ever chosen");
        assert!(silent[0].describe().contains("Playing"));
        let _ = empty;
    }
}
