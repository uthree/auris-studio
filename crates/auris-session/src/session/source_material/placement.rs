//! Bars of another song laid into this one, sounds and all.
//!
//! [`auris_core::Excerpt`] does the cutting and the renumbering; what is left here is what only
//! a session can do — make the excerpt's assets exist in this document before it lands. A
//! SoundFont the source plays is a library, so it is adopted the way every library font is and
//! the placed track names this document's id for it. A recording a source clip or sampler plays
//! belongs to that song, so it is decoded and becomes one of this song's own sources, copied into
//! the project folder. Private recordings are also copied to an unsaved score's workspace
//! because the source song can be detached and moved before the first Save As.
//!
//! The placement is tried on a copy of the document first, with the recordings already added to
//! it, and only a placement that succeeded becomes the document — one undo step, with nothing
//! left half-placed by a refusal.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use auris_core::plugin::PluginState;
use auris_core::{
    AssetPath, AudioBuffer, Carry, Excerpt, ExcerptAssets, PlaceOptions, Project, SoundFontId,
    SourceId, Ticks, TrackId, TrackKind,
};
use auris_sampler::{
    DRUM_SAMPLER_ID, SAMPLER_ID, plays_recordings, store_preset, store_zones, stored_preset,
    stored_zones,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Operation, Session};
use crate::history::Edit;
use crate::session::files::decode_audio;

/// One source track whose notes land on an existing track of the current score.
#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceInto {
    /// Source track ID, from outline.
    pub track: u64,
    /// Current track ID to receive its clips; it must be free over the placed bars.
    pub into: u64,
}

/// A timeline map the current score keeps over placed bars instead of taking the source's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// Tempo and meter.
    Timing,
    /// Key and chords.
    Harmony,
    /// Section labels.
    Sections,
    /// Song-wide lyric lines.
    Lyrics,
}

/// This document's ids for the source's fonts and recordings, as the excerpt asks for them.
struct Adopted<'a> {
    fonts: &'a BTreeMap<SoundFontId, SoundFontId>,
    sources: &'a BTreeMap<SourceId, SourceId>,
}

fn is_sampler(instrument: &str) -> bool {
    instrument == SAMPLER_ID || instrument == DRUM_SAMPLER_ID
}

impl ExcerptAssets for Adopted<'_> {
    fn instrument_state(
        &mut self,
        instrument: &str,
        state: &mut PluginState,
    ) -> Result<(), String> {
        if !is_sampler(instrument) {
            return Ok(());
        }
        if plays_recordings(state) {
            let mut zones = stored_zones(state);
            for zone in &mut zones {
                zone.source = *self
                    .sources
                    .get(&zone.source)
                    .ok_or("a recording its sampler plays could not be found")?;
            }
            store_zones(state, &zones);
        } else if let Some(mut preset) = stored_preset(state) {
            preset.font = *self
                .fonts
                .get(&preset.font)
                .ok_or("its SoundFont could not be found or read")?;
            store_preset(state, preset);
        }
        Ok(())
    }

    fn audio_source(&mut self, source: SourceId) -> Option<SourceId> {
        self.sources.get(&source).copied()
    }
}

/// The source ticks a place request names: a section, or bars from a first bar. The end is
/// carried to the next bar line, so the last bar of a song is placed whole.
pub(super) fn source_range(
    project: &Project,
    section: Option<&str>,
    instance: Option<usize>,
    start_bar: Option<u32>,
    bars: Option<u32>,
) -> Result<(Ticks, Ticks), String> {
    let signatures = &project.signatures;
    let (from, to) = match (section, start_bar, bars) {
        (Some(label), None, None) => {
            let wanted = instance.unwrap_or(1).max(1);
            let end = project.end_tick().max(project.sections.end());
            let span = project
                .sections
                .spans_in(Ticks::ZERO, end.max(Ticks(1)))
                .into_iter()
                .find(|span| span.label == label && span.instance == wanted)
                .ok_or_else(|| {
                    format!("The source has no {label} number {wanted}; outline lists its sections")
                })?;
            (span.start, span.end)
        }
        (None, Some(first), Some(count)) if first >= 1 && (1..=512).contains(&count) => {
            let after = first.checked_add(count).ok_or("Bar range overflow")?;
            (signatures.bar_start(first), signatures.bar_start(after))
        }
        _ => {
            return Err(
                "Name the bars with section (and instance) or with start_bar >= 1 and bars 1..512, not both"
                    .into(),
            );
        }
    };
    if to <= from {
        return Err("That range of the source is empty".into());
    }
    let last = signatures.bar_of(to - Ticks(1));
    Ok((from, signatures.bar_start(last + 1).max(to)))
}

/// Where an excerpt goes when no bar is named: the bar after the last one with material.
pub(super) fn append_position(project: &Project) -> Ticks {
    let end = project.end_tick();
    if end <= Ticks::ZERO {
        return Ticks::ZERO;
    }
    let signatures = &project.signatures;
    signatures.bar_start(signatures.bar_of(end - Ticks(1)) + 1)
}

/// Source recordings the placement will need: those its audio clips play and those a sampler
/// track it makes plays.
fn recordings_needed(excerpt: &Excerpt, into: &BTreeMap<TrackId, TrackId>) -> BTreeSet<SourceId> {
    let mut needed: BTreeSet<SourceId> = excerpt.audio_sources().keys().copied().collect();
    for track in excerpt.tracks() {
        if into.contains_key(&track.id) {
            continue;
        }
        if let Some(inner) = track.kind.as_instrument()
            && is_sampler(&inner.instrument_id)
            && plays_recordings(&inner.instrument_state)
        {
            needed.extend(
                stored_zones(&inner.instrument_state)
                    .iter()
                    .map(|zone| zone.source),
            );
        }
    }
    needed
}

/// Whether anything in `project` plays `source`.
fn plays(project: &Project, source: SourceId) -> bool {
    project.tracks.iter().any(|track| match &track.kind {
        TrackKind::Audio(inner) => inner.clips.iter().any(|clip| clip.source == source),
        TrackKind::Instrument(inner) | TrackKind::Drum(inner) => {
            is_sampler(&inner.instrument_id)
                && plays_recordings(&inner.instrument_state)
                && stored_zones(&inner.instrument_state)
                    .iter()
                    .any(|zone| zone.source == source)
        }
        TrackKind::Singer(inner) => inner
            .take
            .as_ref()
            .is_some_and(|take| take.source == source),
        TrackKind::Bus => false,
    })
}

impl Session {
    /// [`Operation::Place`]: cuts the named bars of a source and lays them into the score.
    pub(super) fn place_from_source(&mut self, operation: Operation) -> Result<String, String> {
        let Operation::Place {
            source,
            section,
            instance,
            start_bar,
            bars,
            tracks,
            at_bar,
            transpose,
            into,
            keep,
            expected_revision,
        } = operation
        else {
            return Err("Not a place operation".into());
        };
        if self.agent_document_revision()? != expected_revision {
            return Err("Document changed; call read_notes or inspect_project again first".into());
        }
        let held = self.source(source)?;
        let (project, folder, title) = (
            held.project.clone(),
            held.folder.clone(),
            held.title.clone(),
        );
        let (from, to) = source_range(&project, section.as_deref(), instance, start_bar, bars)?;
        let tracks: Vec<TrackId> = tracks
            .unwrap_or_default()
            .into_iter()
            .map(TrackId)
            .collect();
        let excerpt = Excerpt::cut(&project, folder.as_deref(), &tracks, from, to)
            .map_err(|e| e.to_string())?;
        let mut into_map = BTreeMap::new();
        for pair in &into {
            if into_map
                .insert(TrackId(pair.track), TrackId(pair.into))
                .is_some()
            {
                return Err(format!(
                    "Source track {} is named twice in into",
                    pair.track
                ));
            }
        }
        // One mapping is naturally reused for every excerpt of a song, and a part that rests over
        // these bars is not in this one: it is passed over and reported rather than refused.
        let unused_into: Vec<u64> = into_map
            .keys()
            .filter(|track| !excerpt.tracks().iter().any(|held| held.id == **track))
            .map(|track| track.0)
            .collect();
        into_map.retain(|track, _| !unused_into.contains(&track.0));
        let at = match at_bar {
            Some(0) => return Err("at_bar is 1-based".into()),
            Some(bar) => self.project.signatures.bar_start(bar),
            None => append_position(&self.project),
        };
        let carry = Carry {
            timing: !keep.contains(&Keep::Timing),
            harmony: !keep.contains(&Keep::Harmony),
            sections: !keep.contains(&Keep::Sections),
            lyrics: !keep.contains(&Keep::Lyrics),
        };

        // Fonts are libraries: adopting one is availability, not an edit, so it happens first and
        // survives a refusal below just as a font imported and never used does.
        let fonts = self.adopt_excerpt_fonts(&project, folder.as_deref(), &excerpt, &into_map);
        let mut decoded: Vec<(SourceId, PathBuf, String, AudioBuffer)> = Vec::new();
        let mut unreadable = Vec::new();
        for id in recordings_needed(&excerpt, &into_map) {
            let Some(recording) = project.audio_sources.get(&id) else {
                continue;
            };
            let Some(path) = recording.path.resolve(folder.as_deref()) else {
                unreadable.push(recording.name.clone());
                continue;
            };
            match decode_audio(&path, self.project.sample_rate) {
                Ok(buffer) => decoded.push((id, path, recording.name.clone(), buffer)),
                Err(error) => unreadable.push(format!("{}: {error}", recording.name)),
            }
        }

        let mut trial = self.project.clone();
        let mut sources = BTreeMap::new();
        for (id, path, name, buffer) in &decoded {
            let placed = trial.add_audio_source(
                name.clone(),
                AssetPath::external(path),
                buffer.frame_count() as u64,
                buffer.sample_rate(),
                buffer.channel_count(),
            );
            sources.insert(*id, placed);
        }
        let options = PlaceOptions {
            at,
            transpose,
            into: into_map,
            carry,
        };
        let placement = trial
            .place_excerpt(
                &excerpt,
                &options,
                &mut Adopted {
                    fonts: &fonts,
                    sources: &sources,
                },
            )
            .map_err(|e| e.to_string())?;
        // A recording whose clip was left out — transposed, say — is not this song's to keep.
        for placed in sources.values() {
            if !plays(&trial, *placed) {
                trial.audio_sources.remove(placed);
            }
        }

        self.record(Edit::PlaceExcerpt);
        self.project = trial;
        let has_folder = self.path.is_some();
        for (id, path, _, buffer) in decoded {
            let Some(&placed) = sources.get(&id) else {
                continue;
            };
            if !self.project.audio_sources.contains_key(&placed) {
                continue;
            }
            self.record_source_size(placed, &path);
            let private = project.audio_sources[&id].path.is_inside();
            if (has_folder || private)
                && let Err(error) = self.collect_source(placed, &path)
            {
                log::warn!("could not collect {}: {error}", path.display());
            }
            self.install_source(placed, Arc::new(buffer));
        }
        self.invalidate_graph();

        let signatures = &self.project.signatures;
        let (start, end) = placement.range;
        let first_bar = signatures.bar_of(start);
        let after_bar = signatures.bar_of(end);
        let placed: Vec<_> = placement
            .tracks
            .iter()
            .map(|placed| {
                let name = project.track(placed.source).map(|t| t.name.clone());
                json!({"source_track": placed.source.0, "name": name, "track": placed.track.0,
                    "created": placed.created, "clips": placed.clips.len()})
            })
            .collect();
        let skipped: Vec<_> = placement
            .skipped
            .iter()
            .map(|part| json!({"source_track": part.track.0, "clip": part.clip.map(|c| c.0), "reason": part.reason}))
            .collect();
        Ok(json!({
            "placed": placed,
            "from_source": {"source": source, "title": title,
                "start_bar": project.signatures.bar_of(from), "bars": project.signatures.bar_of(to) - project.signatures.bar_of(from)},
            "start_bar": first_bar, "bars": after_bar - first_bar, "next_bar": after_bar,
            "transpose": transpose,
            "resing": placement.resing.iter().map(|t| t.0).collect::<Vec<_>>(),
            "skipped": skipped,
            "unused_into": unused_into,
            "unreadable_recordings": unreadable,
            "dropped_notes": placement.dropped_notes,
            "revision": self.agent_document_revision()?,
            "note": "Placed exactly. Sing every resing track, then listen across each join and write the transition there; the placed bars are the source's text, not a draft.",
        })
        .to_string())
    }

    /// Makes every SoundFont the excerpt's new sampler tracks play available here, and says
    /// which id each source font has in this document. A font that cannot be found or read is
    /// left out of the map, and the track playing it is left out of the placement for it.
    fn adopt_excerpt_fonts(
        &mut self,
        source: &Project,
        folder: Option<&Path>,
        excerpt: &Excerpt,
        into: &BTreeMap<TrackId, TrackId>,
    ) -> BTreeMap<SoundFontId, SoundFontId> {
        let mut fonts = BTreeMap::new();
        for track in excerpt.tracks() {
            if into.contains_key(&track.id) {
                continue;
            }
            let Some(inner) = track.kind.as_instrument() else {
                continue;
            };
            if !is_sampler(&inner.instrument_id) || plays_recordings(&inner.instrument_state) {
                continue;
            }
            let Some(preset) = stored_preset(&inner.instrument_state) else {
                continue;
            };
            if fonts.contains_key(&preset.font) {
                continue;
            }
            let Some(path) = source
                .soundfonts
                .get(&preset.font)
                .and_then(|font| font.path.resolve(folder))
            else {
                continue;
            };
            let here = self
                .project
                .soundfont_at(self.project_folder(), &path)
                .filter(|id| self.soundfont_is_loaded(*id))
                .or_else(|| self.adopt_font(&path));
            if let Some(id) = here {
                fonts.insert(preset.font, id);
            }
        }
        fonts
    }
}

#[cfg(test)]
mod tests {
    use super::super::Operation;
    use super::PlaceInto;
    use crate::prelude::*;
    use crate::{Session, SessionOptions};
    use serde_json::Value;

    fn bar(n: i64) -> Ticks {
        Ticks(3840 * n)
    }

    /// A saved song of eight bars: a verse in A minor at 90 BPM, a chorus in C major at 100 BPM,
    /// a melody of one note a bar on a singer track and a held bass note.
    fn saved_song(folder: &std::path::Path) -> std::path::PathBuf {
        let mut song = Session::new(SessionOptions::headless()).unwrap();
        use auris_core::theory::key::Key;
        song.set_bpm(90.0);
        song.set_tempo_point(bar(4), 100.0);
        song.set_key(Ticks::ZERO, Key::parse("A minor").unwrap());
        song.set_key(bar(4), Key::parse("C major").unwrap());
        song.set_section(Ticks::ZERO, Some("Verse".into()));
        song.set_section(bar(4), Some("Chorus".into()));
        let lead = song.add_singer_track("Lead");
        let clip = song
            .add_midi_clip(lead, "Line", Ticks::ZERO, bar(8))
            .unwrap();
        for n in 0..8 {
            song.add_note(clip, Note::new(60 + n as u8, bar(n), bar(1)))
                .unwrap();
        }
        song.save_as(&folder.join("Source.auris")).unwrap().document
    }

    fn call(session: &mut Session, operation: Operation) -> Result<Value, String> {
        session
            .agent_source_material(operation)
            .map(|text| serde_json::from_str(&text).unwrap())
    }

    fn place(revision: String) -> Operation {
        Operation::Place {
            source: 7,
            section: Some("Chorus".into()),
            instance: None,
            start_bar: None,
            bars: None,
            tracks: None,
            at_bar: None,
            transpose: 0,
            into: vec![],
            keep: vec![],
            expected_revision: revision,
        }
    }

    #[test]
    fn a_chorus_of_another_song_is_placed_after_the_score_and_undoes_in_one_step() {
        let folder = tempfile::tempdir().unwrap();
        let path = saved_song(folder.path());
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let keys = session
            .add_instrument_track("Keys", "auris.synth.chiptune")
            .unwrap();
        session
            .add_midi_clip(keys, "Intro", Ticks::ZERO, bar(2))
            .unwrap();
        session.add_input_project(7, "Source", &path).unwrap();

        let listed = call(&mut session, Operation::List).unwrap();
        assert_eq!(listed["sources"][0]["kind"], "input_project");
        let outline = call(&mut session, Operation::Outline { source: 7 }).unwrap();
        assert_eq!(outline["sections"][1]["section"], "Chorus");
        assert_eq!(outline["sections"][1]["start_bar"], 5);

        let tracks = session.project().tracks.len();
        let revision = session.agent_document_revision().unwrap();
        let report = call(&mut session, place(revision)).unwrap();
        // Appended after the two-bar intro, four bars long, its singer asking to be sung.
        assert_eq!(report["start_bar"], 3);
        assert_eq!(report["bars"], 4);
        assert_eq!(report["next_bar"], 7);
        assert_eq!(report["resing"].as_array().unwrap().len(), 1);
        assert_eq!(session.project().tracks.len(), tracks + 1);
        let placed = TrackId(report["placed"][0]["track"].as_u64().unwrap());
        let pitches: Vec<u8> = session
            .project()
            .track(placed)
            .unwrap()
            .kind
            .note_clips()
            .unwrap()[0]
            .notes
            .iter()
            .map(|note| note.pitch)
            .collect();
        assert_eq!(pitches, vec![64, 65, 66, 67]);
        assert_eq!(session.project().tempo_map.bpm_at(bar(3)), 100.0);
        assert_eq!(
            session.project().harmony.key_at(bar(3)).to_text(),
            "C major"
        );

        session.undo();
        assert_eq!(session.project().tracks.len(), tracks);
        assert_eq!(session.project().tempo_map.bpm_at(bar(3)), 120.0);
    }

    #[test]
    fn an_into_naming_a_track_absent_from_the_bars_is_passed_over_and_reported() {
        let folder = tempfile::tempdir().unwrap();
        let path = saved_song(folder.path());
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let voice = session.add_singer_track("Voice");
        session.add_input_project(7, "Source", &path).unwrap();
        let outline = call(&mut session, Operation::Outline { source: 7 }).unwrap();
        let lead = outline["tracks"][0]["track"].as_u64().unwrap();
        let mut operation = place(session.agent_document_revision().unwrap());
        if let Operation::Place { into, at_bar, .. } = &mut operation {
            *at_bar = Some(1);
            *into = vec![
                PlaceInto {
                    track: lead,
                    into: voice.0,
                },
                // The mapping of another excerpt, whose drums this song has none of.
                PlaceInto {
                    track: 999,
                    into: voice.0,
                },
            ];
        }
        let report = call(&mut session, operation).unwrap();
        assert_eq!(report["unused_into"], serde_json::json!([999]));
        assert_eq!(report["placed"][0]["track"], voice.0);
        assert_eq!(report["placed"][0]["created"], false);
    }

    #[test]
    fn an_input_project_cannot_be_restored_from_and_a_stale_revision_places_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = saved_song(folder.path());
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        session.add_input_project(7, "Source", &path).unwrap();
        let revision = session.agent_document_revision().unwrap();
        assert!(
            call(
                &mut session,
                Operation::Restore {
                    source: 7,
                    clips: vec![super::super::RestoreClip {
                        clip: 1,
                        into: None
                    }],
                    expected_revision: revision,
                }
            )
            .unwrap_err()
            .contains("use place")
        );
        let before = session.project().clone();
        assert!(call(&mut session, place("stale".into())).is_err());
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn a_recording_and_a_soundfont_part_arrive_playing_this_songs_own_copies() {
        for saved in [true, false] {
            check_asset_portability(saved);
        }
    }

    fn check_asset_portability(saved: bool) {
        use crate::session::fixtures::Scratch;
        let scratch = Scratch::new("place-assets");
        let font_file = scratch.soundfont("Piano.sf2");
        let mut song = Session::new(SessionOptions::headless()).unwrap();
        let font = song.import_soundfont(&font_file).unwrap();
        let piano = song.add_default_instrument_track("Piano").unwrap();
        song.set_track_preset(
            piano,
            PresetRef {
                font,
                bank: 0,
                patch: 0,
            },
        )
        .unwrap();
        let line = song
            .add_midi_clip(piano, "Line", Ticks::ZERO, bar(2))
            .unwrap();
        song.add_note(line, Note::new(60, Ticks::ZERO, bar(1)))
            .unwrap();
        song.import_audio(&scratch.tone("Hit.wav"), Ticks::ZERO)
            .unwrap();
        let source = song
            .save_as(&scratch.join("Source/Source.auris"))
            .unwrap()
            .document;
        // The imported tone now lives in the source's own folder, and only there.
        std::fs::remove_file(scratch.join("Hit.wav")).unwrap();

        let mut session = Session::new(SessionOptions::headless()).unwrap();
        if saved {
            session.save_as(&scratch.join("Medley.auris")).unwrap();
        }
        session.add_input_project(2, "Source", &source).unwrap();
        let revision = session.agent_document_revision().unwrap();
        let report = call(
            &mut session,
            Operation::Place {
                source: 2,
                section: None,
                instance: None,
                start_bar: Some(1),
                bars: Some(2),
                tracks: None,
                at_bar: Some(1),
                transpose: 0,
                into: vec![],
                keep: vec![],
                expected_revision: revision,
            },
        )
        .unwrap();
        assert_eq!(report["skipped"], serde_json::json!([]), "{report}");
        let placed = |name: &str| {
            let id = report["placed"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["name"] == name)
                .unwrap()["track"]
                .as_u64()
                .unwrap();
            TrackId(id)
        };
        let preset = session.track_preset(placed("Piano")).unwrap();
        assert!(session.soundfont_is_loaded(preset.font));
        let audio = session.project().track(placed("Hit")).unwrap();
        let clip = &audio.kind.as_audio().unwrap().clips[0];
        let recording = &session.project().audio_sources[&clip.source];
        // Copied into this project's folder, so it no longer depends on the source's.
        assert!(matches!(recording.path, auris_core::AssetPath::Inside(_)));
        assert!(
            recording
                .path
                .resolve(session.project_folder())
                .unwrap()
                .is_file()
        );
        assert!(!session.project().soundfonts[&preset.font].path.is_inside());
        session.detach_input_project(2);
        drop(song);
        std::fs::rename(source.parent().unwrap(), scratch.join("MovedSource")).unwrap();
        if !saved {
            session.save_as(&scratch.join("Medley.auris")).unwrap();
        }
        let job = session.begin_collect_assets().unwrap();
        let result = job
            .run(&std::sync::atomic::AtomicBool::new(false), |_| {})
            .unwrap();
        assert_eq!(session.continue_collect_assets(result).unwrap().unwrap(), 1);
        session.save_in_place().unwrap();
        std::fs::rename(&font_file, scratch.join("Moved.sf2")).unwrap();
        let mut reopened = Session::new(SessionOptions::headless()).unwrap();
        assert!(reopened.open(session.path().unwrap()).unwrap().is_empty());
        assert!(reopened.soundfont_is_loaded(preset.font));
        assert!(reopened.project().soundfonts[&preset.font].path.is_inside());
        let track = reopened.project().track(placed("Hit")).unwrap();
        let source = track.kind.as_audio().unwrap().clips[0].source;
        let recording = &reopened.project().audio_sources[&source];
        assert!(recording.path.is_inside());
        assert!(
            recording
                .path
                .resolve(reopened.project_folder())
                .unwrap()
                .is_file()
        );
    }

    #[test]
    fn a_range_names_whole_bars_by_section_or_by_number() {
        let mut project = Project::new("Song", 48_000.0);
        project.sections.set_point(Ticks::ZERO, Some("A".into()));
        project.sections.set_point(bar(2), Some("B".into()));
        project.sections.set_point(bar(4), Some("A".into()));
        let lead = project.add_instrument_track("Lead", "x");
        project
            .add_midi_clip(lead, "All", Ticks::ZERO, Ticks(3840 * 6 - 960))
            .unwrap();
        assert_eq!(
            super::source_range(&project, Some("A"), Some(2), None, None).unwrap(),
            (bar(4), bar(6)),
            "the last section runs to the end of its last bar"
        );
        assert_eq!(
            super::source_range(&project, None, None, Some(3), Some(2)).unwrap(),
            (bar(2), bar(4))
        );
        assert!(super::source_range(&project, Some("C"), None, None, None).is_err());
        assert!(super::source_range(&project, Some("A"), None, Some(1), Some(1)).is_err());
        assert_eq!(super::append_position(&project), bar(6));
    }
}
