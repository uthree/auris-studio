//! What a picture can move with: drum hits, and the mouth of somebody singing.

use auris_core::project::{DrumMap, DrumRole};
use auris_core::time::Ticks;
use auris_core::{AssetPath, ConsonantWidths, Project, Track};
use auris_singer::BackendKind;
use auris_vocal::{is_syllabic, phoneme_layout};
use serde::Serialize;

use super::cuts::{open_slots, slot_of};
use super::{Clock, Moment, Session, TimelineSpan};

/// One drum being struck.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineHit {
    /// When.
    #[serde(flatten)]
    pub at: Moment,
    /// What it does in the kit, when the track's drum map says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<DrumRole>,
    /// The name of its lane, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// The MIDI key.
    pub key: u8,
    /// How hard, 0 to 1.
    pub velocity: f32,
    /// The drum track.
    pub track: String,
}

/// The shape of a singing mouth.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mouth {
    /// Open, as in あ.
    A,
    /// Spread, as in い.
    I,
    /// Rounded and small, as in う.
    U,
    /// Half open, as in え.
    E,
    /// Rounded, as in お.
    O,
    /// Nearly closed, as in ん.
    N,
    /// Lips together, or the breath stopped, as in っ.
    Closed,
}

/// One shape of a singing mouth. Between two of them the mouth is at rest.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineMouth {
    /// When it is held.
    #[serde(flatten)]
    pub span: TimelineSpan,
    /// The shape.
    pub shape: Mouth,
    /// Index into the sung notes of the one it belongs to.
    pub syllable: usize,
    /// The singer track.
    pub track: String,
}

/// A sung note as the mouth needs it, in seconds.
pub(super) struct SungNote<'a> {
    pub(super) start: f64,
    pub(super) end: f64,
    pub(super) phonemes: Vec<String>,
    /// How long each phoneme is pinned to, 0 where the rule decides.
    pub(super) pinned: Vec<f64>,
    pub(super) track: &'a Track,
}

/// The shapes of every singer's mouth, in the order of the notes.
///
/// The phonemes are laid out by the rule the voice is fed with, except that a VOICEVOX voice
/// says the consonant a note begins with before the note. A voice that times its own consonants
/// may be a few hundredths of a second off either.
pub(super) fn mouths(notes: &[SungNote], clock: Clock) -> Vec<TimelineMouth> {
    let mut mouths = Vec::new();
    for (syllable, note) in notes.iter().enumerate() {
        // A voice sings one note at a time: the next one of the same singer ends this one.
        let next = notes[syllable + 1..]
            .iter()
            .find(|next| next.track.id == note.track.id);
        let end = next.map_or(note.end, |next| {
            note.end.min(next.start - lead(next).min(room(note, next)))
        });
        if end <= note.start {
            continue;
        }
        let previous = notes[..syllable]
            .iter()
            .rfind(|previous| previous.track.id == note.track.id);
        let lead = lead(note).min(previous.map_or(note.start, |previous| room(previous, note)));
        let start = note.start - lead;
        let (phonemes, pinned) = said(note);
        let layout = phoneme_layout(phonemes, pinned, end - start, widths(note.track));
        // The vowel starts on the note where the consonant goes ahead of it.
        let onset = onset(phonemes);
        let vowel = layout.get(onset).map_or(0.0, |(from, _)| *from);
        let shapes: Vec<Option<Mouth>> = phonemes.iter().map(|phoneme| shape(phoneme)).collect();
        let mut held: Vec<(f64, f64, Mouth)> = Vec::new();
        for (index, (mut from, mut to)) in layout.into_iter().enumerate() {
            if lead > 0.0 && vowel > 0.0 {
                let place = |at: f64| if at <= vowel { at / vowel * lead } else { at };
                (from, to) = (place(from), place(to));
            }
            // Most consonants are said with the mouth already on its way to the vowel.
            let shape = shapes[index..]
                .iter()
                .chain(shapes[..index].iter().rev())
                .find_map(|shape| *shape);
            match (held.last_mut(), shape) {
                (Some((_, until, last)), Some(shape)) if *last == shape => *until = to,
                (_, Some(shape)) => held.push((from, to, shape)),
                (_, None) => {}
            }
        }
        // The last phoneme is held over whatever the pins left of the note.
        if let Some((_, until, _)) = held.last_mut() {
            *until = end - start;
        }
        mouths.extend(held.into_iter().map(|(from, to, shape)| TimelineMouth {
            span: clock.span(start + from, start + to),
            shape,
            syllable,
            track: note.track.name.clone(),
        }));
    }
    mouths
}

/// What a note is sung as: an open vowel where nothing is written.
fn said<'a>(note: &'a SungNote) -> (&'a [String], &'a [f64]) {
    static PLACEHOLDER: std::sync::LazyLock<[String; 1]> =
        std::sync::LazyLock::new(|| ["a".to_owned()]);
    match note.phonemes.is_empty() {
        true => (&PLACEHOLDER[..], &[]),
        false => (&note.phonemes, &note.pinned),
    }
}

/// How many consonants a note begins with, before its first vowel; none where it has no vowel.
fn onset(phonemes: &[String]) -> usize {
    phonemes
        .iter()
        .position(|phoneme| is_syllabic(phoneme))
        .unwrap_or(0)
}

fn widths(track: &Track) -> Option<&ConsonantWidths> {
    track.kind.as_singer()?.voice.as_ref()?.consonants.as_ref()
}

/// How far ahead of a note its voice says the consonants it begins with, in seconds.
fn lead(note: &SungNote) -> f64 {
    let voice = note.track.kind.as_singer().and_then(|it| it.voice.as_ref());
    let backend = voice.and_then(|voice| match &voice.path {
        AssetPath::Inside(path) | AssetPath::External(path) => BackendKind::from_path(path),
    });
    if backend != Some(BackendKind::Voicevox) {
        return 0.0;
    }
    let (phonemes, pinned) = said(note);
    let layout = phoneme_layout(phonemes, pinned, note.end - note.start, widths(note.track));
    layout.get(onset(phonemes)).map_or(0.0, |(from, _)| *from)
}

/// How much of the time up to a note its consonants may take from the note before.
fn room(before: &SungNote, note: &SungNote) -> f64 {
    let sounding = (before.end.min(note.start) - before.start).max(0.0);
    (note.start - before.start - sounding / 2.0).max(0.0)
}

/// The shape a phoneme asks for, where it asks for one.
fn shape(phoneme: &str) -> Option<Mouth> {
    // A vowel whispered is shaped like the vowel.
    Some(match phoneme.trim_end_matches('\u{325}') {
        "a" | "ɑ" | "æ" | "ʌ" | "ɐ" => Mouth::A,
        "i" | "ɪ" | "y" => Mouth::I,
        "ɯ" | "u" | "ʊ" | "ɨ" | "ə" | "w" => Mouth::U,
        "e" | "ɛ" | "ø" | "œ" => Mouth::E,
        "o" | "ɔ" | "ɒ" => Mouth::O,
        "ɴ" => Mouth::N,
        "p" | "pʲ" | "b" | "bʲ" | "m" | "mʲ" | "ʔ" => Mouth::Closed,
        _ => return None,
    })
}

impl Session {
    /// Every drum heard, in order.
    pub(super) fn timeline_hits(&self, clock: Clock) -> Vec<TimelineHit> {
        let project: &Project = &self.project;
        let slots = slot_of(project.end_tick()).max(0) as usize;
        let mut hits: Vec<(Ticks, TimelineHit)> = Vec::new();
        for (track, audible) in project.tracks.iter().zip(project.solo_resolution()) {
            if !track.kind.is_drum() || track.mixer.mute || !audible {
                continue;
            }
            let Some(played) = project.played_clips(track) else {
                continue;
            };
            let map = self.named_drums(track);
            let open = open_slots(project, track, slots);
            for clip in played.clips.iter().filter(|clip| !clip.muted) {
                let bpm = project.tempo_map.bpm_at(clip.start);
                for note in played.sounding_notes(clip, bpm, project.signatures.clone()) {
                    let at = clip.start + note.start;
                    let slot = slot_of(at).max(0) as usize;
                    if !open.get(slot).copied().unwrap_or(false) {
                        continue;
                    }
                    let role = map
                        .voices
                        .iter()
                        .find(|(_, key)| **key == note.pitch)
                        .map(|(role, _)| *role);
                    let sound = map
                        .lanes
                        .iter()
                        .find(|lane| lane.note == note.pitch && !lane.name.is_empty())
                        .map(|lane| lane.name.clone());
                    hits.push((
                        at,
                        TimelineHit {
                            at: clock.at(project.tempo_map.ticks_to_seconds(at).0),
                            role,
                            sound,
                            key: note.pitch,
                            velocity: (note.velocity * 1000.0).round() / 1000.0,
                            track: track.name.clone(),
                        },
                    ));
                }
            }
        }
        hits.sort_by_key(|(at, _)| *at);
        hits.into_iter().map(|(_, hit)| hit).collect()
    }

    /// A drum track's own map, or the one its source is known to have.
    fn named_drums(&self, track: &Track) -> DrumMap {
        let own = self.drum_assignments(track.id).unwrap_or_default();
        if !own.voices.is_empty() || !own.lanes.is_empty() {
            return own;
        }
        let Some(source) = self.drum_map_source(track.id) else {
            return own;
        };
        if let Some(authored) = auris_synth::authored_drum_map(&source.instrument_id) {
            return authored;
        }
        match source.soundfont {
            Some(preset) if preset.bank == 128 => DrumMap::general_midi(),
            _ => own,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SessionOptions;
    use auris_core::Note;

    fn session() -> Session {
        Session::new(SessionOptions::headless()).unwrap()
    }

    /// Notes of a quarter at 120 BPM, half a second each, with these phonemes.
    fn sing(notes: &[&[&str]]) -> Vec<(f64, f64, Mouth, usize)> {
        let mut session = session();
        let track = session
            .project
            .add_singer_track("Vocal", auris_synth::Vocal::ID);
        let clip = session
            .project
            .add_midi_clip(track, "verse", Ticks::ZERO, Ticks::QUARTER * 8)
            .unwrap();
        for (index, phonemes) in notes.iter().enumerate() {
            let mut note = Note::new(60, Ticks::QUARTER * index as i64, Ticks::QUARTER);
            note.lyric = "x".into();
            note.phonemes = phonemes.iter().map(|text| text.to_string()).collect();
            session
                .project
                .midi_clip_mut(clip)
                .unwrap()
                .notes
                .push(note);
        }
        session
            .song_timeline(None)
            .unwrap()
            .lyrics
            .mouths
            .into_iter()
            .map(|mouth| {
                (
                    mouth.span.start.seconds,
                    mouth.span.end.seconds,
                    mouth.shape,
                    mouth.syllable,
                )
            })
            .collect()
    }

    #[test]
    fn a_consonant_takes_its_vowels_shape_and_lips_close_for_theirs() {
        assert_eq!(
            sing(&[&["k", "a"], &["m", "i"], &["ɴ"]]),
            [
                (0.0, 0.5, Mouth::A, 0),
                (0.5, 0.56, Mouth::Closed, 1),
                (0.56, 1.0, Mouth::I, 1),
                (1.0, 1.5, Mouth::N, 2),
            ]
        );
    }

    #[test]
    fn two_vowels_share_a_note_and_a_whispered_one_is_still_shaped() {
        let held = sing(&[&["a", "o"], &["i\u{325}"], &["s"]]);
        assert_eq!(held[0], (0.0, 0.25, Mouth::A, 0));
        assert_eq!(held[1], (0.25, 0.5, Mouth::O, 0));
        assert_eq!(held[2], (0.5, 1.0, Mouth::I, 1));
        // A consonant on its own says nothing about the mouth.
        assert_eq!(held.len(), 3);
    }

    #[test]
    fn a_voicevox_voice_closes_its_lips_before_the_note() {
        let mut session = session();
        let id = session
            .project
            .add_singer_track("Vocal", auris_synth::Vocal::ID);
        let track = session.project.track_mut(id).unwrap();
        track.kind.as_singer_mut().unwrap().voice = Some(auris_core::project::SingerVoice {
            path: AssetPath::external("/voices/any.voicevox.json"),
            name: "any".into(),
            consonants: None,
            levels: None,
            speaker: None,
        });
        let track = session.project.track(id).unwrap();
        let note = |start: f64, phonemes: &[&str]| SungNote {
            start,
            end: start + 0.5,
            phonemes: phonemes.iter().map(|text| text.to_string()).collect(),
            pinned: Vec::new(),
            track,
        };
        let notes = [
            note(0.0, &["m", "a"]),
            note(0.5, &["m", "i"]),
            note(1.5, &["k", "o"]),
        ];
        let held: Vec<_> = mouths(&notes, Clock { fps: None })
            .into_iter()
            .map(|mouth| {
                let round = |seconds: f64| (seconds * 1e3).round() / 1e3;
                let (from, to) = (mouth.span.start.seconds, mouth.span.end.seconds);
                (round(from), round(to), mouth.shape)
            })
            .collect();
        assert_eq!(
            held,
            [
                // Nothing is said before the song: the first note keeps its consonant.
                (0.0, 0.06, Mouth::Closed),
                (0.06, 0.44, Mouth::A),
                (0.44, 0.5, Mouth::Closed),
                (0.5, 1.0, Mouth::I),
                (1.44, 2.0, Mouth::O),
            ]
        );
    }

    #[test]
    fn the_next_note_of_the_same_singer_ends_the_mouth() {
        let project = {
            let mut session = session();
            session
                .project
                .add_singer_track("A", auris_synth::Vocal::ID);
            session
                .project
                .add_singer_track("B", auris_synth::Vocal::ID);
            session.project.clone()
        };
        let note = |track: usize, start: f64, end: f64| SungNote {
            start,
            end,
            phonemes: vec!["a".into()],
            pinned: Vec::new(),
            track: &project.tracks[track],
        };
        let mouths = mouths(
            &[note(0, 0.0, 1.0), note(1, 0.25, 1.0), note(0, 0.5, 1.0)],
            Clock { fps: None },
        );
        let ends: Vec<f64> = mouths.iter().map(|mouth| mouth.span.end.seconds).collect();
        assert_eq!(ends, [0.5, 1.0, 1.0]);
    }

    #[test]
    fn drum_hits_are_named_by_the_kit_and_left_out_while_it_is_silent() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let mut map = DrumMap::from_voices([(DrumRole::Kick, 36)]);
        map.lanes[0].name = "Boom".into();
        session.set_drum_map(track, map).unwrap();
        let clip = session
            .add_midi_clip(track, "Kit", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        let mut soft = Note::new(50, Ticks::QUARTER, Ticks(120));
        soft.velocity = 0.25;
        session
            .replace_notes(
                clip,
                vec![
                    Note::new(36, Ticks::ZERO, Ticks(120)),
                    soft,
                    Note::new(36, Ticks::QUARTER * 3, Ticks(120)),
                ],
            )
            .unwrap();
        session.project.automation.set_point(
            auris_core::ParamTarget::TrackGain(track),
            None,
            auris_core::AutomationCurve::Hold,
            Ticks::ZERO,
            0.0,
        );
        session.project.automation.set_point(
            auris_core::ParamTarget::TrackGain(track),
            None,
            auris_core::AutomationCurve::Hold,
            Ticks::QUARTER * 2,
            -60.0,
        );
        let hits = session.song_timeline(Some(30.0)).unwrap().hits;
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].role, Some(DrumRole::Kick));
        assert_eq!(hits[0].sound.as_deref(), Some("Boom"));
        assert_eq!((hits[1].at.seconds, hits[1].at.frame), (0.5, Some(15)));
        assert_eq!((hits[1].role, hits[1].velocity), (None, 0.25));
        session.project.track_mut(track).unwrap().mixer.mute = true;
        assert!(session.song_timeline(None).unwrap().hits.is_empty());
    }
}
