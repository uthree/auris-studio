//! Short musical cues — jingles, fanfares, stingers — that end on a held cadence.
//!
//! A cue is a song's ending with almost nothing before it: a few bars that resolve on the tonic
//! and *stop*, held, so a game can play it over a result screen and the next thing can start. The
//! phrase writers already write every part over a harmony; what a cue needs on top is the
//! harmony itself (a cadence chosen for the kind of moment) and an ending the writers do not
//! know to make — every part cut at the final downbeat and the chord struck there held to the
//! end. [`Session::compose_cue`] does both and keeps the document's key and tempo, so a cue
//! composed into a game's music project matches the music around it.
//!
//! The cue's clips are frozen once the ending is shaped: regenerating them would write the
//! phrase again without the ending, and a cue that no longer stops is not the cue that was asked
//! for. Composing again is the way to a different take.

use auris_core::theory::chart::Chart;
use auris_core::{ClipPreset, ClipRecipe, Note};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Session;
use crate::history::Edit;
use crate::prelude::*;

/// The kind of moment a cue is written for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CueKind {
    /// A win: the bVI–bVII–I fanfare cadence. Four bars by default.
    Victory,
    /// A level-up or a rank gained: IV–V–I, quick. Two bars by default.
    LevelUp,
    /// An item picked up or a door opened: a short V–I. Two bars by default.
    Item,
    /// A loss: borrowed minor harmony falling to the minor tonic. Four bars by default.
    GameOver,
    /// A one-hit accent between scenes: bVI–bVII into the tonic. Two bars by default.
    Stinger,
}

impl CueKind {
    /// Every kind, in the order a picker offers them.
    pub const ALL: [CueKind; 5] = [
        CueKind::Victory,
        CueKind::LevelUp,
        CueKind::Item,
        CueKind::GameOver,
        CueKind::Stinger,
    ];

    /// The name the tools write.
    pub fn key(self) -> &'static str {
        match self {
            CueKind::Victory => "victory",
            CueKind::LevelUp => "level_up",
            CueKind::Item => "item",
            CueKind::GameOver => "game_over",
            CueKind::Stinger => "stinger",
        }
    }

    /// The section label a cue of this kind is marked with.
    fn label(self) -> &'static str {
        match self {
            CueKind::Victory => "Victory",
            CueKind::LevelUp => "Level Up",
            CueKind::Item => "Item",
            CueKind::GameOver => "Game Over",
            CueKind::Stinger => "Stinger",
        }
    }

    /// The bars leading in, cycled to fill, and the cadence that ends the cue. The cadence's
    /// last bar is the final chord, struck on its downbeat and held.
    fn template(self, minor: bool) -> (&'static [&'static str], &'static [&'static str]) {
        match (self, minor) {
            (CueKind::Victory, false) => (&["I", "IV"], &["I IV", "bVI bVII", "I"]),
            (CueKind::Victory, true) => (&["i", "iv"], &["i iv", "bVI bVII", "I"]),
            (CueKind::LevelUp, false) => (&["I", "vi"], &["IV V", "I"]),
            (CueKind::LevelUp, true) => (&["i", "bVI"], &["iv V", "i"]),
            (CueKind::Item, false) => (&["I"], &["I V", "I"]),
            (CueKind::Item, true) => (&["i"], &["i V", "i"]),
            (CueKind::GameOver, _) => (&["i", "iv"], &["bVI", "iv V", "i"]),
            (CueKind::Stinger, false) => (&["I"], &["bVI bVII", "I"]),
            (CueKind::Stinger, true) => (&["i"], &["bVI bVII", "i"]),
        }
    }

    /// Bars a cue of this kind lasts when nobody says.
    fn default_bars(self) -> u32 {
        match self {
            CueKind::Victory | CueKind::GameOver => 4,
            CueKind::LevelUp | CueKind::Item | CueKind::Stinger => 2,
        }
    }
}

/// What to compose: the kind, how long, where, and which tracks play it.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CueRequest {
    /// victory, level_up, item, game_over or stinger.
    pub kind: CueKind,
    /// Length in bars, counting the held final bar. At least the cadence's own length.
    #[serde(default)]
    pub bars: Option<u32>,
    /// Length in seconds instead of bars, rounded to whole bars at the tempo where the cue starts.
    #[serde(default)]
    pub seconds: Option<f64>,
    /// 1-based bar to start at. Default: one bar of rest after the last clip.
    #[serde(default)]
    pub at_bar: Option<u32>,
    /// Track for the tune.
    #[serde(default)]
    pub lead: Option<u64>,
    /// Track for the chords.
    #[serde(default)]
    pub chords: Option<u64>,
    /// Track for the bass.
    #[serde(default)]
    pub bass: Option<u64>,
    /// Drum track.
    #[serde(default)]
    pub drums: Option<u64>,
    /// Seed for the phrase writers. Omitted, one is drawn at random and reported.
    #[serde(default)]
    pub seed: Option<u64>,
}

/// What [`Session::compose_cue`] wrote.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct CueReport {
    /// The 1-based bar the cue starts at.
    pub start_bar: u32,
    /// Its length in bars.
    pub bars: u32,
    /// Its length in seconds.
    pub seconds: f64,
    /// The key it was written in, the document's at that point.
    pub key: String,
    /// The progression written under it.
    pub chart: String,
    /// The clips written, one per track asked for.
    pub clips: Vec<u64>,
    /// The seed the parts were written from: the one asked for, or the one drawn.
    pub seed: u64,
}

/// The progression for a cue of `bars` bars: the lead-in cycled to fill, then the cadence.
pub fn cue_chart(kind: CueKind, minor: bool, bars: u32) -> String {
    let (lead_in, cadence) = kind.template(minor);
    let fill = (bars as usize).saturating_sub(cadence.len());
    let bars: Vec<&str> = lead_in
        .iter()
        .cycle()
        .take(fill)
        .chain(cadence)
        .copied()
        .collect();
    format!("| {} |", bars.join(" | "))
}

/// Ends a part at `downbeat` (relative to the clip): notes after it are dropped, notes crossing
/// it stop there, and notes struck on it are held to `end`.
pub fn hold_final_downbeat(notes: &mut Vec<Note>, downbeat: Ticks, end: Ticks) {
    notes.retain(|note| note.start <= downbeat);
    for note in notes.iter_mut() {
        if note.start == downbeat {
            note.length = end - downbeat;
        } else if note.start + note.length > downbeat {
            note.length = downbeat - note.start;
        }
    }
}

/// Puts the tune's last note on the tonic at `downbeat`, held to `end`.
///
/// The highest note struck on the downbeat is moved to the nearest tonic; with none there, a
/// tonic is added nearest the last note the tune played, so the line resolves where it was rather
/// than leaping to a register of its own.
pub fn land_on_tonic(notes: &mut Vec<Note>, downbeat: Ticks, end: Ticks, tonic: i32) {
    let nearest = |pitch: u8| {
        let pitch = i32::from(pitch);
        let below = pitch - (pitch - tonic).rem_euclid(12);
        let pick = if pitch - below <= below + 12 - pitch {
            below
        } else {
            below + 12
        };
        pick.clamp(0, 127) as u8
    };
    if let Some(note) = notes
        .iter_mut()
        .filter(|note| note.start == downbeat)
        .max_by_key(|note| note.pitch)
    {
        note.pitch = nearest(note.pitch);
        return;
    }
    let previous = notes
        .iter()
        .max_by_key(|note| note.start)
        .map_or(72, |note| note.pitch);
    let mut final_note = Note::new(nearest(previous), downbeat, end - downbeat);
    final_note.velocity = 0.9;
    notes.push(final_note);
}

impl Session {
    /// Composes a cue: writes its progression into the harmony lane, marks it as a section, writes
    /// one clip on each track named, and ends every part on a held final chord. One undo step.
    pub fn compose_cue(&mut self, request: &CueRequest) -> Result<CueReport, SessionError> {
        let seed = request.seed.unwrap_or_else(|| self.fresh_seed());
        let parts: Vec<(TrackId, ClipPreset)> = [
            (request.lead, ClipPreset::Lead),
            (request.chords, ClipPreset::Chords),
            (request.bass, ClipPreset::Bass),
            (request.drums, ClipPreset::Drums),
        ]
        .into_iter()
        .filter_map(|(track, preset)| track.map(|track| (TrackId(track), preset)))
        .collect();
        if parts.is_empty() {
            return Err(SessionError::InvalidNotes(
                "name at least one track: lead, chords, bass or drums".into(),
            ));
        }
        for (track, _) in &parts {
            self.require_track(*track)?;
        }

        let signatures = &self.project.signatures;
        let start_bar = request.at_bar.unwrap_or_else(|| {
            let end = self.project.end_tick();
            if end <= Ticks::ZERO {
                1
            } else {
                // The bar after the one the music ends in, and one bar of rest after that.
                signatures.bar_of(end - Ticks(1)) + 2
            }
        });
        let start = signatures.bar_start(start_bar);
        let bar_ticks = signatures.signature_at(start).ticks_per_bar();
        let shortest = request.kind.template(false).1.len() as u32;
        let bars = match (request.bars, request.seconds) {
            (Some(bars), _) => bars,
            (None, Some(seconds)) if seconds.is_finite() && seconds > 0.0 => {
                let bar_seconds =
                    bar_ticks.raw() as f64 / auris_core::time::TICKS_PER_QUARTER as f64 * 60.0
                        / self.project.tempo_map.bpm_at(start);
                (seconds / bar_seconds).round() as u32
            }
            _ => request.kind.default_bars(),
        }
        .clamp(shortest, 64);
        let length = bar_ticks * i64::from(bars);
        let end = start + length;
        let downbeat = length - bar_ticks;

        let key = self.project.harmony.key_at(start);
        let chart_text = cue_chart(request.kind, key.is_minor(), bars);
        let chart = Chart::parse(&chart_text).ok_or_else(|| {
            SessionError::InvalidNotes(format!("the cue progression {chart_text} did not parse"))
        })?;
        let tonic = key.tonic.semitones();

        self.begin_transaction(Edit::ComposeCue);
        let written = (|| {
            self.clear_harmony(start, end);
            self.stamp_progression(&chart, start, bars as usize);
            self.set_section(start, Some(request.kind.label().to_string()));
            if self
                .project
                .sections
                .points()
                .iter()
                .all(|point| point.tick != end)
            {
                self.set_section(end, None);
            }
            let mut clips = Vec::with_capacity(parts.len());
            for (track, preset) in &parts {
                let clip =
                    self.generate_clip(*track, start, length, ClipRecipe::new(*preset, seed))?;
                if let Some(target) = self.project.midi_clip_mut(clip) {
                    hold_final_downbeat(&mut target.notes, downbeat, length);
                    if *preset == ClipPreset::Lead {
                        land_on_tonic(&mut target.notes, downbeat, length, tonic);
                    }
                    target.recipe = None;
                }
                clips.push(clip.0);
            }
            Ok::<_, SessionError>(clips)
        })();
        self.end_transaction();
        let clips = written?;
        self.invalidate_graph();

        let tempo = &self.project.tempo_map;
        Ok(CueReport {
            start_bar,
            bars,
            seconds: tempo.ticks_to_seconds(end).0 - tempo.ticks_to_seconds(start).0,
            key: String::from(key),
            chart: chart_text,
            clips,
            seed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cue_chart_fills_before_its_cadence() {
        assert_eq!(cue_chart(CueKind::LevelUp, false, 2), "| IV V | I |");
        assert_eq!(
            cue_chart(CueKind::Victory, false, 5),
            "| I | IV | I IV | bVI bVII | I |"
        );
        assert_eq!(cue_chart(CueKind::GameOver, false, 3), "| bVI | iv V | i |");
        // Too short for the cadence: the cadence wins.
        assert_eq!(
            cue_chart(CueKind::Victory, false, 1),
            "| I IV | bVI bVII | I |"
        );
        for kind in CueKind::ALL {
            for minor in [false, true] {
                let text = cue_chart(kind, minor, 6);
                assert!(Chart::parse(&text).is_some(), "{text}");
            }
        }
    }

    #[test]
    fn the_final_downbeat_is_held_and_nothing_follows_it() {
        let bar = Ticks(3840);
        let mut notes = vec![
            Note::new(60, Ticks::ZERO, Ticks(5000)),
            Note::new(64, bar, Ticks(960)),
            Note::new(67, bar + Ticks(960), Ticks(960)),
        ];
        hold_final_downbeat(&mut notes, bar, bar * 2);
        assert_eq!(notes.len(), 2);
        assert_eq!(
            notes[0].length, bar,
            "the crossing note stops at the downbeat"
        );
        assert_eq!(notes[1].length, bar, "the struck note is held to the end");
    }

    #[test]
    fn the_tune_lands_on_the_nearest_tonic() {
        let bar = Ticks(3840);
        let mut struck = vec![Note::new(71, bar, bar)];
        land_on_tonic(&mut struck, bar, bar * 2, 0);
        assert_eq!(struck[0].pitch, 72, "B resolves up to C");
        let mut silent = vec![Note::new(65, Ticks::ZERO, Ticks(960))];
        land_on_tonic(&mut silent, bar, bar * 2, 7);
        assert_eq!(silent.len(), 2);
        assert_eq!(silent[1].pitch, 67, "F to the G above, two semitones away");
        assert_eq!(silent[1].start, bar);
    }

    #[test]
    fn a_cue_is_written_after_the_music_and_ends_held() {
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        let lead = session
            .add_instrument_track("Lead", "auris.synth.chiptune")
            .unwrap();
        let bass = session
            .add_instrument_track("Bass", "auris.synth.chiptune")
            .unwrap();
        session
            .add_midi_clip(lead, "Intro", Ticks::ZERO, Ticks(3840 * 2))
            .unwrap();
        let report = session
            .compose_cue(&CueRequest {
                kind: CueKind::Victory,
                bars: None,
                seconds: None,
                at_bar: None,
                lead: Some(lead.0),
                chords: None,
                bass: Some(bass.0),
                drums: None,
                seed: Some(3),
            })
            .unwrap();
        assert_eq!(report.seed, 3);
        assert_eq!(report.start_bar, 4, "two bars of music, then a bar of rest");
        assert_eq!(report.bars, 4);
        assert_eq!(report.clips.len(), 2);
        let bar = Ticks(3840);
        for clip in &report.clips {
            let (_, clip) = session.project().midi_clip(ClipId(*clip)).unwrap();
            assert!(clip.recipe.is_none(), "frozen so the ending is kept");
            let downbeat = bar * 3;
            assert!(clip.notes.iter().all(|note| note.start <= downbeat));
            assert!(clip.notes.iter().any(|note| note.start == downbeat));
            assert!(
                clip.notes
                    .iter()
                    .all(|note| note.start + note.length <= bar * 4)
            );
        }
        let (_, tune) = session
            .project()
            .midi_clip(ClipId(report.clips[0]))
            .unwrap();
        let last = tune.notes.iter().max_by_key(|note| note.start).unwrap();
        assert_eq!(last.pitch % 12, 0, "the tune ends on C in C major");
        assert_eq!(session.project().sections.repeats("Victory"), 1);
        session.undo();
        assert!(
            session
                .project()
                .midi_clip(ClipId(report.clips[0]))
                .is_none()
        );
    }

    #[test]
    fn a_length_in_seconds_rounds_to_bars() {
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        let lead = session
            .add_instrument_track("Lead", "auris.synth.chiptune")
            .unwrap();
        // 120 BPM in 4/4: a bar is two seconds.
        let report = session
            .compose_cue(&CueRequest {
                kind: CueKind::Item,
                bars: None,
                seconds: Some(5.2),
                at_bar: Some(1),
                lead: Some(lead.0),
                chords: None,
                bass: None,
                drums: None,
                seed: None,
            })
            .unwrap();
        assert!(report.seed > 0, "a seed left out is drawn, and reported");
        assert_eq!(report.bars, 3);
        assert!((report.seconds - 6.0).abs() < 1e-6);
        assert!(
            session
                .compose_cue(&CueRequest {
                    lead: None,
                    ..CueRequest {
                        kind: CueKind::Item,
                        bars: None,
                        seconds: None,
                        at_bar: None,
                        lead: None,
                        chords: None,
                        bass: None,
                        drums: None,
                        seed: None,
                    }
                })
                .is_err()
        );
    }
}
