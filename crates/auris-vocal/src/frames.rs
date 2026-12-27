//! Notes to frames: the three sequences a voice model is fed, on its own clock.
//!
//! [`render_frames`] reads a whole singer track — every unmuted clip, repeats included, bends
//! and expression and all — and samples it every [`frame_hop`](SingerTrack::frame_hop) seconds
//! into a phoneme id, a pitch in Hz and an energy from 0 to 1 per frame. The rules are few and
//! deliberately plain, and each is asserted on by number in the tests below:
//!
//! * **A singer sings one note at a time.** Where notes overlap, the later-starting note cuts
//!   the earlier one off at its own start — the legato a keyboardist means by overlapping two
//!   notes slightly. Coincident duplicates with identical performance data sing once, for the
//!   longest duration; the stored notes remain editable.
//! * **Consonants are short; syllabics stretch.** Each consonant before the first syllabic
//!   phoneme takes its width at the note's start, each one after the last takes its width at
//!   the end, and everything between shares the remainder equally. The width is the voice
//!   model's own measurement where the track's voice carries a table
//!   ([`ConsonantWidths`]) and [`CONSONANT_SECONDS`] where it
//!   does not. Consonants scale down rather than swallow a short note, never past half of it.
//! * **Pitch is the note plus its bend plus its ornaments, everywhere in the note.** The bend
//!   curve is where a slide is written, and a scoop, fall or vibrato sounds only where the
//!   note carries one ([`ornament_offset`] is the shape). Consonant frames carry the same
//!   pitch as the vowel they lead into, because a model treats f0 as a contour and decides
//!   voicing from the phoneme, not from a zero.
//! * **Where two notes touch, the pitch travels between them.** A singer's pitch takes time
//!   to move, and a voice model trained on singers has never seen it jump: a straight line of
//!   [`GLIDE_SECONDS`] centred on the boundary joins the two pitches, its halves capped at a
//!   quarter of each note. It is the measured shape of a note change, not a portamento — a
//!   fall on the earlier note or a scoop on the later one is a slide somebody wrote, and it
//!   replaces the glide; a rest between the notes leaves each on its own pitch.
//! * **Energy is the velocity, shaped.** A linear rise over [`ATTACK_SECONDS`], a linear fall
//!   over the last [`RELEASE_SECONDS`], scaled by the expression pedal (controller 11) where
//!   one is written — and, where the track's voice carries a table
//!   ([`ConsonantLevels`]), scaled down on each consonant by how far under its vowel the
//!   voice's training data sang it: twenty-odd decibels for a voiceless plosive, three for
//!   an approximant. A consonant at the vowel's level is one the model has never heard, and
//!   the plateau alone was measured to cost half the words. The last
//!   [`CONSONANT_RELEASE_SECONDS`] of a consonant are the exception and come back up to the
//!   vowel's level: that is the release — a plosive's burst, a fricative's run into the
//!   vowel — and a /k/ held at its closure's level to the end is a /k/ that never opens.
//!   Outside every note the energy is zero, the pitch is zero, and the phoneme is
//!   [`SILENCE`].
//! * **A note with no phonemes sings `a`.** Losing the melody line over a missing word would
//!   make every export of a half-written song useless; an open vowel keeps the contour intact
//!   and is obviously a placeholder to the ear.

use serde::{Deserialize, Serialize};

use auris_core::plugin::{CC_EXPRESSION, pitch_to_hz};
use auris_core::project::{ClipCurve, CurvePoint, TENSION_LIMIT, curve_at};
use auris_core::time::{Seconds, TempoMap, Ticks};
use auris_core::{
    ConsonantLevels, ConsonantWidths, Fall, NoteTransform, Scoop, SingerTrack, Tuning, Vibrato,
    default_frame_hop, loop_passes, swing_position,
};

use crate::ornament::ornament_offset;
use crate::phoneme::{SILENCE, is_syllabic};

/// Seconds a consonant is given before its vowel, when its voice measured nothing better.
///
/// Sixty milliseconds sits inside the range measured for Japanese obstruents in running speech
/// and is short enough that a sixteenth note at 120 BPM (125 ms) keeps most of itself for the
/// vowel. Consonant length actually spans a factor of three by phoneme class, which is why a
/// voice model's export can carry its own per-phoneme table
/// ([`ConsonantWidths`]) and the table wins wherever the track's
/// voice has one; this number is the fallback for the models — and the voiceless tracks — that
/// do not.
pub const CONSONANT_SECONDS: f64 = 0.060;

/// Seconds the pitch takes to travel from one note to the next where they touch.
///
/// The JSUT-song corpus was measured : across 1,568 note
/// changes of a semitone or more, the pitch spends a median 60 ms between a tenth and nine
/// tenths of the way, and the travel straddles the boundary — it begins some 20 ms before the
/// next note's first phoneme and ends 50 ms after it, inside the consonant where there is one.
/// Eighty milliseconds of straight line centred on the boundary puts those two marks at −32
/// and +32 ms, inside the corpus's quartiles either side. The straight line is a choice of
/// plainness: the corpus rises slower than it falls, and neither shape is a curve the ear
/// picks out at this length.
pub const GLIDE_SECONDS: f64 = 0.080;

/// Seconds at the end of a consonant that are sung at the vowel's level: its release.
///
/// Measured on JSUT-song from the labels , a voiceless
/// plosive sits 25 dB under its vowel for its closure and 8 dB under it over its last 20 ms,
/// and every consonant class rises the same way into the vowel. A level table carries the
/// closure's number, and held to the last frame it is a stop that never bursts: sung through
/// the host, the composed verse's /k/ was heard right 25 times in 40 with the flat level and
/// 35 with these two frames at the vowel's level, /t/ 22 in 30 against 28, and the phoneme
/// error rate went 0.23 → 0.14 over ten takes. Twenty milliseconds, capped at half the
/// consonant, is the measured window; making it thirty changed nothing.
pub const CONSONANT_RELEASE_SECONDS: f64 = 0.020;

/// Seconds the energy takes to rise from silence at a note's start.
pub const ATTACK_SECONDS: f64 = 0.015;

/// Seconds the energy takes to fall back to silence before a note's end.
pub const RELEASE_SECONDS: f64 = 0.040;

/// Smallest supported feature-frame hop, in seconds.
///
/// A smaller value approaches one frame per audio sample and can turn merely inspecting a
/// malformed project into an unbounded allocation.
const MIN_FRAME_HOP: f64 = 0.001;

/// Largest supported feature-frame hop, in seconds.
const MAX_FRAME_HOP: f64 = 0.100;

/// A singer track sampled onto the model's clock.
///
/// One entry per frame in each of the three sequences, which stay the same length by
/// construction. Phonemes are indices into `inventory` rather than strings so the file a model
/// reads carries each symbol once; `inventory[0]` is always [`SILENCE`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SingerFrames {
    /// Seconds per frame — the hop the track was sampled at.
    pub hop_seconds: f64,
    /// Every phoneme the frames use, [`SILENCE`] first, then in order of first appearance.
    pub inventory: Vec<String>,
    /// Per frame: an index into [`Self::inventory`].
    pub phonemes: Vec<u32>,
    /// Per frame: pitch in Hz, and 0.0 where nothing is sung.
    pub f0_hz: Vec<f32>,
    /// Per frame: energy from 0 to 1 — velocity shaped by the envelope and the expression pedal.
    pub energy: Vec<f32>,
    /// Optional per-frame vocal tension (-3 to +3, 0 is neutral). Empty when no tension curve
    /// was authored on the track.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tension: Vec<f32>,
}

/// One contiguous note or rest on a singing backend's frame clock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingerNote {
    /// Preserve host timing for this entire note if any phoneme has a manual duration.
    /// On a rest, reserve the full gap for a folded Japanese sokuon.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub timing_pinned: bool,
    /// The equal-tempered key nearest where a sung note sounds, or `None` for a rest.
    ///
    /// Nearest because a score-based backend takes whole MIDI keys: in a tuning that puts a
    /// note between two of them, the score can only say which one it is closest to. The
    /// frames' `f0_hz` carries the exact pitch for a backend that reads it.
    pub key: Option<u8>,
    /// Number of feature frames occupied by this note or rest.
    pub frame_length: u32,
    /// Text attached to the note. Rests carry an empty string.
    pub lyric: String,
}

/// A singer track reduced to lyrics, notes, rests, and frame lengths.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingerScore {
    /// Notes and rests in timeline order.
    pub notes: Vec<SingerNote>,
}

/// Who supplies a singing curve's acoustic articulation.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CurveSource {
    /// Auris generates the complete acoustic curve from the document.
    #[default]
    Host,
    /// A backend predicts articulation; Auris supplies only musical edits.
    Backend,
}

/// Independent sources for pitch and energy, including models that predict only one.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct CurveSources {
    /// Source of the pitch contour and voicing.
    pub pitch: CurveSource,
    /// Source of the phoneme volume envelope.
    pub energy: CurveSource,
}

impl SingerFrames {
    /// How many frames there are.
    pub fn len(&self) -> usize {
        self.phonemes.len()
    }

    /// `true` when the track had nothing to sing.
    pub fn is_empty(&self) -> bool {
        self.phonemes.is_empty()
    }

    /// Vocal tension at `frame`, returning `0.0` when no tension curve was authored.
    pub fn tension_at(&self, frame: usize) -> f32 {
        self.tension.get(frame).copied().unwrap_or(0.0)
    }
}

/// One note flattened onto the timeline, with the curves that shape it.
#[derive(PartialEq)]
struct TimedNote<'a> {
    /// Seconds where the note begins.
    start: f64,
    /// Seconds where it ends — possibly cut short by the next note.
    end: f64,
    /// Where the note sounds on the MIDI scale, the document's tuning applied.
    pitch: f32,
    /// A readable lyric, using saved pronunciation for non-kana and continuation notes.
    lyric: String,
    folded_closure: bool,
    /// Attack strength, 0 to 1.
    velocity: f32,
    /// The phonemes sung, `a` where none were written.
    phonemes: Vec<String>,
    /// Seconds each phoneme is pinned to, 0 meaning the rule decides. Empty when the note
    /// carries no pins — or no phonemes, since a pin on the placeholder vowel would be a
    /// pin on nothing the person ever saw.
    phoneme_seconds: Vec<f64>,
    /// The scoop into the note, where one is written.
    scoop: Option<Scoop>,
    /// The fall off its end, where one is written.
    fall: Option<Fall>,
    /// The sway across it, where one is written.
    vibrato: Option<Vibrato>,
    /// Timeline tick the note's clip pass begins at — what the curves are measured from.
    curve_base: Ticks,
    /// The clip's bend, in semitones.
    bend: &'a [CurvePoint],
    /// The clip's vocal tension, -3 to +3, empty meaning neutral (0).
    tension: &'a [CurvePoint],
    /// The clip's expression pedal, 0 to 1, empty meaning "all the way up".
    expression: &'a [CurvePoint],
    /// The track's voice's consonant widths, where its export carried a table.
    widths: Option<&'a ConsonantWidths>,
    /// The track's voice's consonant levels, where its export carried a table.
    levels: Option<&'a ConsonantLevels>,
}

/// Samples a singer track into the frames its voice model is fed.
pub fn render_frames(track: &SingerTrack, tempo_map: &TempoMap, tuning: &Tuning) -> SingerFrames {
    render_frames_with_sources(track, tempo_map, tuning, CurveSources::default())
}

/// Samples musical controls for an engine that predicts its own articulation.
///
/// Pitch contains the written note, bend and ornaments, without the automatic glide.
/// Energy is velocity times expression, without phoneme levels or attack/release:
/// these controls modulate the engine's predictions rather than replacing them.
pub fn render_expression_frames(
    track: &SingerTrack,
    tempo_map: &TempoMap,
    tuning: &Tuning,
) -> SingerFrames {
    render_frames_with_sources(
        track,
        tempo_map,
        tuning,
        CurveSources {
            pitch: CurveSource::Backend,
            energy: CurveSource::Backend,
        },
    )
}

/// Samples acoustic curves or musical edits according to each curve's source.
///
/// Backend pitch receives note pitch plus written bends and ornaments, without the
/// automatic glide. Backend energy receives velocity times expression, without
/// phoneme levels or attack/release. Host curves retain the full articulation.
pub fn render_frames_with_sources(
    track: &SingerTrack,
    tempo_map: &TempoMap,
    tuning: &Tuning,
    sources: CurveSources,
) -> SingerFrames {
    let hop = match track.frame_hop.is_finite() {
        true => track.frame_hop.clamp(MIN_FRAME_HOP, MAX_FRAME_HOP),
        false => default_frame_hop(),
    };

    let notes = timed_notes(track, tempo_map, tuning);
    let has_tension = notes.iter().any(|note| !note.tension.is_empty());
    let mut inventory: Vec<String> = vec![SILENCE.to_string()];
    let mut phonemes = Vec::new();
    let mut f0_hz = Vec::new();
    let mut energy = Vec::new();
    let mut tension = Vec::new();

    let Some(end) = notes.last().map(|note| note.end) else {
        return SingerFrames {
            hop_seconds: hop,
            inventory,
            phonemes,
            f0_hz,
            energy,
            tension,
        };
    };

    // One frame per hop across the material, plus one trailing frame of silence so the
    // sequence a model reads ends closed rather than mid-note.
    let count = (end / hop).ceil() as usize + 1;
    let mut walker = 0usize;
    for frame in 0..count {
        let t = frame as f64 * hop;
        // Notes are sorted and non-overlapping, so the active one only ever moves forward.
        while walker < notes.len() && notes[walker].end <= t {
            walker += 1;
        }
        let note = notes.get(walker).filter(|note| note.start <= t);
        let Some(note) = note else {
            phonemes.push(0);
            f0_hz.push(0.0);
            energy.push(0.0);
            if has_tension {
                tension.push(0.0);
            }
            continue;
        };

        let (token, release) = phoneme_at(note, t);
        let id = match inventory.iter().position(|entry| entry == token) {
            Some(id) => id,
            None => {
                inventory.push(token.to_string());
                inventory.len() - 1
            }
        };
        phonemes.push(id as u32);

        let tick = tempo_map.seconds_to_ticks(Seconds(t));
        let bend = curve_at(note.bend, tick - note.curve_base);
        let ornament = ornament_offset(
            note.scoop.as_ref(),
            note.fall.as_ref(),
            note.vibrato.as_ref(),
            t - note.start,
            note.end - note.start,
        );
        let glide = glide_offset(
            walker.checked_sub(1).and_then(|at| notes.get(at)),
            note,
            notes.get(walker + 1),
            t,
        );
        let glide = if sources.pitch == CurveSource::Backend {
            0.0
        } else {
            glide
        };
        f0_hz.push(pitch_to_hz(note.pitch + glide + bend + ornament));

        let expression = match note.expression.is_empty() {
            true => 1.0,
            false => curve_at(note.expression, tick - note.curve_base).clamp(0.0, 1.0),
        };
        // The release of a consonant comes back up to the vowel; the rest keeps its level.
        let gain = if release {
            1.0
        } else {
            level_gain(note.levels, token)
        };
        let articulation = if sources.energy == CurveSource::Backend {
            1.0
        } else {
            envelope(note, t) * gain
        };
        energy.push(note.velocity * expression * articulation);
        if has_tension {
            let value = match note.tension.is_empty() {
                true => 0.0,
                false => curve_at(note.tension, tick - note.curve_base)
                    .clamp(-TENSION_LIMIT, TENSION_LIMIT),
            };
            tension.push(value);
        }
    }

    SingerFrames {
        hop_seconds: hop,
        inventory,
        phonemes,
        f0_hz,
        energy,
        tension,
    }
}

/// Reduces a singer track to the note/rest score expected by score-based backends.
///
/// Non-kana lyrics and continuation marks use their saved pronunciation when it can
/// be represented in kana. The document's text and phonemes remain unchanged.
///
/// The first frame is always a rest. VOICEVOX requires that opening boundary, and keeping it
/// in the common score avoids shifting the rest of the song in an individual adapter.
pub fn render_score(track: &SingerTrack, tempo_map: &TempoMap, tuning: &Tuning) -> SingerScore {
    render_score_with_origins(track, tempo_map, tuning).0
}

/// The editable clip and note index that produced a score event.
pub type ScoreNoteOrigin = (auris_core::ClipId, usize);

/// Renders a score with one source location per event; rests have no source note.
/// Loop repetitions and duplicate-note filtering retain the original editable index.
pub fn render_score_with_origins(
    track: &SingerTrack,
    tempo_map: &TempoMap,
    tuning: &Tuning,
) -> (SingerScore, Vec<Option<ScoreNoteOrigin>>) {
    let hop = match track.frame_hop.is_finite() {
        true => track.frame_hop.clamp(MIN_FRAME_HOP, MAX_FRAME_HOP),
        false => default_frame_hop(),
    };
    let (notes, origins) = timed_notes_with_origins(track, tempo_map, tuning);
    let Some(end) = notes.last().map(|note| note.end) else {
        return (SingerScore::default(), Vec::new());
    };
    let count = (end / hop).ceil() as usize + 1;
    let mut score = SingerScore::default();
    let mut sources = Vec::new();
    let mut walker = 0usize;
    let mut previous_identity = None;
    for frame in 0..count {
        let t = frame as f64 * hop;
        while walker < notes.len() && notes[walker].end <= t {
            walker += 1;
        }
        let active = (frame != 0)
            .then(|| notes.get(walker).filter(|note| note.start <= t))
            .flatten();
        let identity = active.map(|_| walker);
        let (key, lyric) = match active {
            Some(note) => {
                let lyric = note.lyric.as_str();
                (Some(note.pitch.round().clamp(0.0, 127.0) as u8), lyric)
            }
            None => (None, ""),
        };
        match score.notes.last_mut() {
            Some(previous)
                if previous_identity == identity
                    && previous.key == key
                    && previous.lyric == lyric =>
            {
                previous.frame_length = previous.frame_length.saturating_add(1);
            }
            _ => {
                sources.push(identity.map(|index| origins[index]));
                score.notes.push(SingerNote {
                    timing_pinned: match active {
                        Some(n) => n.phoneme_seconds.iter().any(|&s| s > 0.0),
                        None => previous_identity.is_some_and(|i: usize| notes[i].folded_closure),
                    },
                    key,
                    frame_length: 1,
                    lyric: lyric.to_string(),
                });
            }
        }
        previous_identity = identity;
    }
    (score, sources)
}

/// Resolve saved pronunciation without replacing an unreadable word by a placeholder vowel.
fn score_lyric(lyric: &str, phonemes: &[String]) -> String {
    let lyric = lyric.trim();
    // A phrase's original spelling may live on its first single-mora note.
    // Keep ordinary kana score labels, including their script, unchanged.
    let phrase_on_one_mora = crate::split_kana_lyric(lyric).is_some_and(|moras| moras.len() > 1)
        && crate::phoneme_moras(phonemes).len() == 1;
    if lyric.is_empty()
        || phrase_on_one_mora
        || (lyric != "ー" && crate::kana_phonemes(lyric).is_none())
    {
        crate::kana::phonemes_to_kana(phonemes).unwrap_or_else(|| match lyric {
            "" => "ア".to_string(),
            _ => lyric.to_string(),
        })
    } else {
        spoken_label(lyric, phonemes).unwrap_or_else(|| lyric.to_string())
    }
}

/// The kana a label is said as, where its phonemes say it other than it is written.
///
/// The particle は is stored with *wa*, the う of いこう with the o it holds and the い of いう
/// with *yu*. A backend that reads the label rather than the phonemes must be told わ, お and
/// ゆ. `None` where the two agree, or differ by more than how Japanese is pronounced
/// ([`sings_as`](crate::sings_as)).
fn spoken_label(lyric: &str, phonemes: &[String]) -> Option<String> {
    let written = crate::split_kana_lyric(lyric)?;
    let sung = crate::phoneme_moras(phonemes);
    if written.len() != sung.len() || written.iter().zip(&sung).all(|((_, plain), m)| plain == m) {
        return None;
    }
    let mut label = String::new();
    for (at, ((text, plain), mora)) in written.iter().zip(&sung).enumerate() {
        // The vowel a note's first mora holds is the note's before it, which is not at hand;
        // what is sung there vouches for itself.
        let previous = match at {
            0 => mora,
            _ => &sung[at - 1],
        };
        if !crate::sings_as(text, plain, mora, Some(previous)) {
            return None;
        }
        match plain == mora {
            true => label.push_str(text),
            false => label.push_str(&crate::kana::phonemes_to_kana(mora)?),
        }
    }
    Some(label)
}

/// Every note of every unmuted clip, repeats included, flattened, sorted and made monophonic.
fn timed_notes<'a>(
    track: &'a SingerTrack,
    tempo_map: &TempoMap,
    tuning: &Tuning,
) -> Vec<TimedNote<'a>> {
    timed_notes_with_origins(track, tempo_map, tuning).0
}

fn timed_notes_with_origins<'a>(
    track: &'a SingerTrack,
    tempo_map: &TempoMap,
    tuning: &Tuning,
) -> (Vec<TimedNote<'a>>, Vec<ScoreNoteOrigin>) {
    let widths = track
        .voice
        .as_ref()
        .and_then(|voice| voice.consonants.as_ref());
    let levels = track.voice.as_ref().and_then(|voice| voice.levels.as_ref());
    let mut placed = Vec::new();
    for clip in &track.clips {
        if clip.muted {
            continue;
        }
        let expression = clip.curve(ClipCurve::Controller(CC_EXPRESSION));
        // A swung clip has to be sung swung, or the voice stays on the straight grid while
        // the band it shares the offbeats with plays them late. Both ends move, so a legato
        // line stays legato; the other transforms are the band's and leave the voice alone.
        let swung = |position: Ticks| {
            clip.transforms
                .iter()
                .filter(|slot| slot.enabled)
                .fold(position, |position, slot| match &slot.transform {
                    NoteTransform::Swing {
                        percent,
                        subdivision,
                    } => swing_position(position, *percent, *subdivision),
                    _ => position,
                })
        };
        for (offset, span) in loop_passes(clip.length, clip.loop_end) {
            let base = clip.start + offset;
            for (index, note) in clip.playable_notes_with_indices() {
                if note.start >= span {
                    continue;
                }
                let from = swung(note.start);
                let length =
                    (swung(note.start + note.length.min(span - note.start)) - from).max(Ticks(1));
                let start = base + from;
                let (phonemes, phoneme_seconds) = match note.phonemes.is_empty() {
                    true => (vec!["a".to_string()], Vec::new()),
                    false => (note.phonemes.clone(), note.phoneme_seconds.clone()),
                };
                placed.push((
                    start,
                    start + length,
                    TimedNote {
                        start: 0.0,
                        end: 0.0,
                        pitch: tuning.sounding_pitch(note.pitch) as f32,
                        folded_closure: note.lyric.trim_end().ends_with(['っ', 'ッ'])
                            && !phonemes.iter().any(|p| p == "ʔ"),
                        lyric: score_lyric(&note.lyric, &note.phonemes),
                        velocity: note.velocity.clamp(0.0, 1.0),
                        phonemes,
                        phoneme_seconds,
                        scoop: note.scoop,
                        fall: note.fall,
                        vibrato: note.vibrato,
                        curve_base: base,
                        bend: &clip.bend,
                        tension: &clip.tension,
                        expression,
                        widths,
                        levels,
                    },
                    (clip.id, index),
                ));
            }
        }
    }

    placed.sort_by_key(|(start, end, _, _)| (start.raw(), end.raw()));
    // Before assigning seconds, TimedNote compares only performance data. A shorter duplicate
    // must not invent a second syllable when the frame walker reaches the longer note.
    // Keep the last match: it has the longest end, and other simultaneous notes keep their order.
    let keep: Vec<bool> = placed
        .iter()
        .enumerate()
        .map(|(at, (start, _, note, _))| {
            !placed[at + 1..]
                .iter()
                .take_while(|(other_start, _, _, _)| other_start == start)
                .any(|(_, _, other, _)| note == other)
        })
        .collect();
    let placed: Vec<_> = placed
        .into_iter()
        .zip(keep)
        .filter_map(|(note, keep)| keep.then_some(note))
        .collect();
    let ends: Vec<Ticks> = placed
        .iter()
        .enumerate()
        .map(|(at, (_, end, _, _))| match placed.get(at + 1) {
            // The later note cuts the earlier one off at its own start: one voice, one note.
            Some((next_start, _, _, _)) if *next_start > placed[at].0 => (*end).min(*next_start),
            // Simultaneous starts are a tie, not a "later" note. Keep both timed notes; their
            // end ordering makes the shorter one sound first and hand over to the longer one.
            Some(_) => *end,
            None => *end,
        })
        .collect();

    placed
        .into_iter()
        .zip(ends)
        .filter(|((start, _, _, _), end)| *end > *start)
        .map(|((start, _, mut note, origin), end)| {
            note.start = tempo_map.ticks_to_seconds(start).0;
            note.end = tempo_map.ticks_to_seconds(end).0;
            (note, origin)
        })
        .unzip()
}

/// Which phoneme is sounding `t` seconds into the timeline, for a note known to contain `t`,
/// and whether that moment is inside a consonant's release — its last
/// [`CONSONANT_RELEASE_SECONDS`], capped at half of it.
fn phoneme_at<'a>(note: &'a TimedNote<'a>, t: f64) -> (&'a str, bool) {
    let segments = segment(note);
    let into = t - note.start;
    let Some((from, to, token)) = segments
        .iter()
        .find(|(from, to, _)| into >= *from && into < *to)
        .or(segments.last())
    else {
        return (SILENCE, false);
    };
    let release = CONSONANT_RELEASE_SECONDS.min((to - from) / 2.0);
    let remaining = to - into;
    (
        token.as_str(),
        !is_syllabic(token) && remaining >= 0.0 && remaining <= release,
    )
}

/// The note's phonemes laid across its length: `(from, to, token)` in seconds from its start.
fn segment<'a>(note: &'a TimedNote<'a>) -> Vec<(f64, f64, &'a String)> {
    let length = (note.end - note.start).max(0.0);
    phoneme_layout(&note.phonemes, &note.phoneme_seconds, length, note.widths)
        .into_iter()
        .zip(&note.phonemes)
        .map(|((from, to), token)| (from, to, token))
        .collect()
}

/// The seconds each of a note's phonemes occupies, as `(from, to)` pairs from its start.
///
/// The rule the module doc states — measured-width consonants at the edges, the middle shared
/// equally, consonants scaled down together rather than swallowing a short note — bent by
/// any pins in `pinned` (parallel to `phonemes`, 0 meaning the rule decides): a pinned
/// phoneme takes exactly its seconds, the unpinned middle shares whatever remains, and where
/// the widths alone overrun the note everything is squeezed together proportionally so every
/// phoneme still sounds. A total shorter than the note is left alone — the frames extend the
/// final phoneme over the tail, which is what holding a vowel means.
///
/// `widths` is the track's voice's own consonant table, where its export carried one; `None`
/// gives every consonant [`CONSONANT_SECONDS`], the rule as it stood before models measured.
///
/// Public because an editor that lets a boundary be dragged has to lay the phonemes out
/// exactly as the frames will, and two implementations of this rule would drift.
pub fn phoneme_layout(
    phonemes: &[String],
    pinned: &[f64],
    length: f64,
    widths: Option<&ConsonantWidths>,
) -> Vec<(f64, f64)> {
    let length = length.max(0.0);
    let count = phonemes.len();
    if count == 0 {
        return Vec::new();
    }
    let first_syllabic = phonemes.iter().position(|p| is_syllabic(p));
    let last_syllabic = phonemes.iter().rposition(|p| is_syllabic(p));
    let (prefix, middle) = match (first_syllabic, last_syllabic) {
        (Some(first), Some(last)) => (first, last + 1 - first),
        // No syllabic at all: share the whole note equally rather than inventing an edge.
        _ => (0, count),
    };
    let edge = |index: usize| index < prefix || index >= prefix + middle;
    let pin = |index: usize| pinned.get(index).copied().filter(|seconds| *seconds > 0.0);
    // A width that is not a positive number is a table entry nobody can mean; the fallback
    // keeps a broken export from writing zero-length consonants.
    let width_of = |index: usize| {
        widths
            .map(|table| table.width(&phonemes[index]))
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
            .unwrap_or(CONSONANT_SECONDS)
    };

    // Unpinned edge consonants keep their measured slots, scaled down together so a cluster
    // of them still leaves the vowel half the note.
    let fixed: f64 = (0..count)
        .filter(|index| edge(*index) && pin(*index).is_none())
        .map(&width_of)
        .sum();
    let scale = match fixed > length / 2.0 {
        true => (length / 2.0) / fixed.max(f64::EPSILON),
        false => 1.0,
    };

    let mut widths: Vec<f64> = (0..count)
        .map(|index| match pin(index) {
            Some(seconds) => seconds,
            None if edge(index) => width_of(index) * scale,
            // A placeholder the stretchy middle fills in below.
            None => f64::NAN,
        })
        .collect();
    let reserved: f64 = widths.iter().filter(|width| width.is_finite()).sum();
    let stretchy = widths.iter().filter(|width| width.is_nan()).count();
    let shared = (length - reserved).max(0.0) / stretchy.max(1) as f64;
    for width in &mut widths {
        if width.is_nan() {
            *width = shared;
        }
    }

    // Pins can overrun the note; a squeeze keeps every phoneme audible, proportionally.
    let total: f64 = widths.iter().sum();
    if total > length && total > f64::EPSILON {
        let squeeze = length / total;
        for width in &mut widths {
            *width *= squeeze;
        }
    }

    let mut out = Vec::with_capacity(count);
    let mut at = 0.0;
    for width in widths {
        out.push((at, at + width));
        at += width;
    }
    out
}

/// How much of the note's level a phoneme is given: the voice's measured consonant level
/// as a linear gain, the default for a consonant it never measured, and all of it for a
/// syllabic — or for everything, on a voice with no table.
pub fn level_gain(levels: Option<&ConsonantLevels>, phoneme: &str) -> f32 {
    match levels {
        Some(levels) if levels.measured(phoneme) || !is_syllabic(phoneme) => {
            10f32.powf(levels.db(phoneme) as f32 / 20.0)
        }
        _ => 1.0,
    }
}

/// Semitones the glide between touching notes moves the pitch at `t`, for a frame in `note`.
///
/// Where `prev` ends exactly where `note` begins, the last half-glide of `prev` and the first
/// half-glide of `note` carry a straight line from the one pitch to the other, and the same
/// where `note` ends exactly where `next` begins; each half is capped at a quarter of its own
/// note so a short note keeps its pitch for the half in the middle. A fall written on the
/// earlier note or a scoop on the later one is a slide somebody meant, and switches the glide
/// off at that boundary. Anything but touching — a rest, however short — gets nothing: a note
/// after silence starts on its pitch.
fn glide_offset(
    prev: Option<&TimedNote<'_>>,
    note: &TimedNote<'_>,
    next: Option<&TimedNote<'_>>,
    t: f64,
) -> f32 {
    let touching = |earlier: &TimedNote<'_>, later: &TimedNote<'_>| {
        (later.start - earlier.end).abs() < 1e-9 && earlier.fall.is_none() && later.scoop.is_none()
    };
    let half = |note: &TimedNote<'_>| (GLIDE_SECONDS / 2.0).min((note.end - note.start) / 4.0);
    let progress =
        |from: f64, to: f64| ((t - from) / (to - from).max(f64::EPSILON)).clamp(0.0, 1.0);

    let mut offset = 0.0f64;
    if let Some(prev) = prev.filter(|prev| touching(prev, note)) {
        let travelled = progress(note.start - half(prev), note.start + half(note));
        offset += f64::from(prev.pitch - note.pitch) * (1.0 - travelled);
    }
    if let Some(next) = next.filter(|next| touching(note, next)) {
        let travelled = progress(note.end - half(note), note.end + half(next));
        offset += f64::from(next.pitch - note.pitch) * travelled;
    }
    offset as f32
}

/// The energy envelope at `t` seconds, for a note known to contain it.
fn envelope(note: &TimedNote<'_>, t: f64) -> f32 {
    let length = note.end - note.start;
    let attack = ATTACK_SECONDS.min(length / 2.0).max(f64::EPSILON);
    let release = RELEASE_SECONDS.min(length / 2.0).max(f64::EPSILON);
    let rise = ((t - note.start) / attack).clamp(0.0, 1.0);
    let fall = ((note.end - t) / release).clamp(0.0, 1.0);
    rise.min(fall) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::project::{ClipId, MidiClip, Note};
    use auris_core::{PluginState, Ticks};

    /// A singer track holding one clip with the given notes, at the default hop.
    fn track(notes: Vec<Note>) -> SingerTrack {
        let mut clip = MidiClip::new(ClipId(1), "Verse", Ticks::ZERO, Ticks::from_beats(8.0));
        clip.notes = notes;
        SingerTrack {
            instrument_id: "auris.synth.voice".into(),
            instrument_state: PluginState::empty(),
            clips: vec![clip],
            frame_hop: default_frame_hop(),
            voice: None,
            take: None,
        }
    }

    /// A note singing `phonemes` at `pitch`, from `start` beats for `beats` beats.
    fn sung(pitch: u8, start: f64, beats: f64, phonemes: &[&str]) -> Note {
        let mut note = Note::new(pitch, Ticks::from_beats(start), Ticks::from_beats(beats));
        note.phonemes = phonemes.iter().map(|s| s.to_string()).collect();
        note
    }

    /// 120 BPM: one beat is half a second, so beat arithmetic in tests stays mental.
    fn map() -> TempoMap {
        TempoMap::constant(120.0)
    }

    #[test]
    fn score_uses_stored_readings_for_kanji_and_continuation_notes() {
        let mut first = sung(60, 0.0, 1.0, &["h", "i"]);
        first.lyric = "光".into();
        let mut second = sung(62, 1.0, 1.0, &["k", "a"]);
        second.lyric = "+".into();
        let mut third = sung(64, 2.0, 1.0, &["ɾ", "i"]);
        third.lyric = "+".into();
        let track = track(vec![first, second, third]);
        let score = render_score(&track, &map(), &Tuning::standard());
        assert_eq!(
            score
                .notes
                .iter()
                .filter(|note| note.key.is_some())
                .map(|note| note.lyric.as_str())
                .collect::<Vec<_>>(),
            ["ひ", "か", "り"]
        );
        assert_eq!(track.clips[0].notes[0].lyric, "光");
        assert_eq!(track.clips[0].notes[1].lyric, "+");
    }

    #[test]
    fn a_swung_clip_is_sung_swung_and_stays_legato() {
        let notes = vec![
            sung(60, 0.0, 0.5, &["a"]),
            sung(62, 0.5, 0.5, &["i"]),
            sung(64, 1.0, 0.5, &["u"]),
        ];
        let mut track = track(notes);
        track.clips[0].set_transforms([NoteTransform::Swing {
            percent: 67,
            subdivision: auris_core::Subdivision::Eighth,
        }]);
        let timed = timed_notes(&track, &map(), &Tuning::standard());
        let seconds = |ticks: i64| ticks as f64 / 960.0 * 0.5;
        // The offbeat lands at 643 ticks, and the note before it holds until it does.
        assert!((timed[1].start - seconds(643)).abs() < 1e-9);
        assert!((timed[0].end - seconds(643)).abs() < 1e-9);
        assert!((timed[2].start - seconds(960)).abs() < 1e-9);
        // Without the transform the voice sits on the straight grid.
        track.clips[0].transforms.clear();
        assert!(
            (timed_notes(&track, &map(), &Tuning::standard())[1].start - seconds(480)).abs() < 1e-9
        );
    }

    #[test]
    fn a_kana_label_follows_the_phonemes_it_is_sung_as() {
        let wa = vec!["w".to_string(), "a".to_string()];
        assert_eq!(score_lyric("は", &wa), "わ");
        assert_eq!(score_lyric("へ", &["e".to_string()]), "え");
        // Agreement keeps the label, script and all.
        assert_eq!(score_lyric("ハ", &["h".to_string(), "a".to_string()]), "ハ");
    }

    #[test]
    fn a_full_written_phrase_does_not_repeat_on_its_first_note() {
        for surface in ["さくら さいた", "サクラ", "桜、咲いた！"] {
            let mut first = sung(60, 0.0, 1.0, &["s", "a"]);
            first.lyric = surface.into();
            let mut second = sung(62, 1.0, 1.0, &["k", "ɯ"]);
            second.lyric = "+".into();
            let track = track(vec![first, second]);
            let score = render_score(&track, &map(), &Tuning::standard());
            let lyrics: Vec<_> = score
                .notes
                .iter()
                .filter(|note| note.key.is_some())
                .map(|note| note.lyric.as_str())
                .collect();
            assert_eq!(lyrics, ["さ", "く"]);
            assert_eq!(track.clips[0].notes[0].lyric, surface);
        }
        // An intentionally multi-mora note still sings its full saved pronunciation.
        assert_eq!(
            score_lyric("さくら", &crate::kana_phonemes("さくら").unwrap()),
            "さくら"
        );
    }

    #[test]
    fn a_label_that_spells_another_sound_gives_way_to_the_phonemes() {
        let score = |lyric: &str, phonemes: &[&str]| {
            let phonemes: Vec<String> = phonemes.iter().map(|p| p.to_string()).collect();
            score_lyric(lyric, &phonemes)
        };
        assert_eq!(score("は", &["w", "a"]), "わ");
        assert_eq!(score("へ", &["e"]), "え");
        // 行こう and 先生 hold their vowels; 言う is said ゆう.
        assert_eq!(score("う", &["o"]), "お");
        assert_eq!(score("い", &["e"]), "え");
        assert_eq!(score("い", &["j", "ɯ"]), "ゆ");
        assert_eq!(score("こう", &["k", "o", "o"]), "こお");
        // Agreeing labels keep their script, and one with nothing saved is sung as labelled.
        assert_eq!(score("ウ", &["ɯ"]), "ウ");
        assert_eq!(score("ス", &["s", "ɯ̥"]), "ス");
        assert_eq!(score("コー", &["k", "o", "o"]), "コー");
        assert_eq!(score("ラ", &["a"]), "ラ");
        assert_eq!(score("ー", &["o"]), "ー");
        assert_eq!(score("う", &[]), "う");
    }

    #[test]
    fn score_origins_survive_filtering_sorting_duplicates_and_loops() {
        let outside = sung(50, -1.0, 0.5, &["a"]);
        let later = sung(62, 1.0, 1.0, &["i"]);
        let shorter = sung(60, 0.0, 0.5, &["a"]);
        let longer = sung(60, 0.0, 1.0, &["a"]);
        let mut track = track(vec![outside, later, shorter, longer]);
        track.clips[0].length = Ticks::from_beats(2.0);
        track.clips[0].loop_end = Ticks::from_beats(4.0);
        let (score, origins) = render_score_with_origins(&track, &map(), &Tuning::standard());
        assert_eq!(score.notes.len(), origins.len());
        assert_eq!(
            origins
                .into_iter()
                .flatten()
                .map(|(_, index)| index)
                .collect::<Vec<_>>(),
            [3, 1, 3, 1]
        );
    }

    #[test]
    fn unreadable_lyrics_without_a_saved_pronunciation_are_not_replaced() {
        let mut note = sung(60, 0.0, 1.0, &[]);
        note.lyric = "🙂".into();
        let score = render_score(&track(vec![note]), &map(), &Tuning::standard());
        assert_eq!(
            score
                .notes
                .iter()
                .find(|note| note.key.is_some())
                .unwrap()
                .lyric,
            "🙂"
        );
    }

    #[test]
    fn an_empty_track_is_an_empty_answer() {
        let frames = render_frames(&track(Vec::new()), &map(), &Tuning::standard());
        assert!(frames.is_empty());
        assert_eq!(frames.inventory, [SILENCE]);
        assert_eq!(frames.hop_seconds, default_frame_hop());
    }

    #[test]
    fn a_score_opens_in_silence_and_keeps_repeated_notes_separate() {
        let mut first = sung(60, 0.0, 0.5, &["a"]);
        first.lyric = "ラ".into();
        let mut second = sung(60, 0.5, 0.5, &["a"]);
        second.lyric = "ラ".into();
        let singer = track(vec![first, second]);
        let score = render_score(&singer, &map(), &Tuning::standard());
        assert_eq!(
            score.notes[0].key, None,
            "VOICEVOX requires an opening rest"
        );
        let sung: Vec<&SingerNote> = score
            .notes
            .iter()
            .filter(|note| note.key.is_some())
            .collect();
        assert_eq!(sung.len(), 2, "two attacks remain two score notes");
        assert!(sung.iter().all(|note| note.lyric == "ラ"));
        let frames = render_frames(&singer, &map(), &Tuning::standard());
        assert_eq!(
            score
                .notes
                .iter()
                .map(|note| note.frame_length as usize)
                .sum::<usize>(),
            frames.len()
        );
    }

    #[test]
    fn coincident_duplicates_sing_once_for_the_longest_duration() {
        let mut long = sung(67, 2.0, 1.0, &["k", "a"]);
        long.lyric = "カ".into();
        let mut short = long.clone();
        short.length = Ticks(23);
        let mut expected = track(vec![long.clone()]);
        expected.frame_hop = 256.0 / 24_000.0;

        for notes in [
            vec![short.clone(), long.clone()],
            vec![long.clone(), short],
            vec![long.clone(), long],
        ] {
            let mut singer = track(notes);
            singer.frame_hop = expected.frame_hop;
            let original = singer.clone();
            assert_eq!(
                render_score(&singer, &map(), &Tuning::standard()),
                render_score(&expected, &map(), &Tuning::standard())
            );
            assert_eq!(
                render_frames(&singer, &map(), &Tuning::standard()),
                render_frames(&expected, &map(), &Tuning::standard())
            );
            assert_eq!(
                render_expression_frames(&singer, &map(), &Tuning::standard()),
                render_expression_frames(&expected, &map(), &Tuning::standard())
            );
            assert_eq!(
                singer, original,
                "rendering keeps the editable notes intact"
            );
        }
    }

    #[test]
    fn removing_duplicates_preserves_other_simultaneous_notes_and_later_attacks() {
        let mut long = sung(67, 1.0, 2.0, &["k", "a"]);
        long.lyric = "カ".into();
        let mut short = long.clone();
        short.length = Ticks(23);
        let mut other = sung(64, 1.0, 0.5, &["r", "a"]);
        other.lyric = "ラ".into();
        let mut later = long.clone();
        later.start = Ticks::from_beats(2.0);
        let singer = track(vec![short, other.clone(), long.clone(), later.clone()]);
        let expected = track(vec![other, long, later]);
        let score = render_score(&singer, &map(), &Tuning::standard());
        assert_eq!(score, render_score(&expected, &map(), &Tuning::standard()));
        assert_eq!(
            render_frames(&singer, &map(), &Tuning::standard()),
            render_frames(&expected, &map(), &Tuning::standard())
        );
        assert_eq!(
            score
                .notes
                .iter()
                .filter_map(|note| note.key)
                .collect::<Vec<_>>(),
            [64, 67, 67],
            "a different simultaneous note and the later repeated syllable still sound"
        );
    }

    #[test]
    fn only_the_gap_after_a_folded_closure_is_reserved() {
        for (label, pinned) in [("あっ", true), ("アッ", true), ("あ", false)] {
            let mut first = sung(67, 0., 0.75, &["a"]);
            first.lyric = label.into();
            let singer = track(vec![first, sung(67, 1., 1., &["t", "a"])]);
            let score = render_score(&singer, &map(), &Tuning::standard());
            assert_eq!(score.notes[2].key, None);
            assert_eq!(score.notes[2].timing_pinned, pinned);
            assert!(!score.notes[0].timing_pinned);
        }
    }

    #[test]
    fn simultaneous_notes_with_distinct_performance_are_not_duplicates() {
        let mut long = sung(67, 1.0, 1.0, &["k", "a"]);
        long.lyric = "カ".into();
        let mut short = long.clone();
        short.length = Ticks(23);
        let mut quiet = short.clone();
        quiet.velocity = 0.3;
        let mut pinned = short;
        pinned.phoneme_seconds = vec![0.005, 0.0];
        for variant in [quiet, pinned] {
            let singer = track(vec![variant, long.clone()]);
            assert_eq!(
                render_score(&singer, &map(), &Tuning::standard())
                    .notes
                    .iter()
                    .filter(|note| note.key.is_some())
                    .count(),
                2,
                "authored performance differences are retained"
            );
        }
    }

    #[test]
    fn a_frame_hop_loaded_from_a_project_is_bounded_before_rendering() {
        let mut singer = track(vec![sung(69, 0.0, 1.0, &["a"])]);
        singer.frame_hop = 1e-9;
        let frames = render_frames(&singer, &map(), &Tuning::standard());
        assert_eq!(frames.hop_seconds, MIN_FRAME_HOP);
        assert_eq!(frames.len(), 501);

        singer.frame_hop = 99.0;
        let frames = render_frames(&singer, &map(), &Tuning::standard());
        assert_eq!(frames.hop_seconds, MAX_FRAME_HOP);
        assert_eq!(frames.len(), 6);
    }

    #[test]
    fn curve_sources_select_pitch_and_energy_independently() {
        let singer = track(vec![
            sung(69, 1.0, 2.0, &["k", "a"]),
            sung(81, 3.0, 2.0, &["a"]),
        ]);
        let host = render_frames(&singer, &map(), &Tuning::standard());
        let edits = render_expression_frames(&singer, &map(), &Tuning::standard());
        for pitch in [CurveSource::Host, CurveSource::Backend] {
            for energy in [CurveSource::Host, CurveSource::Backend] {
                let frames = render_frames_with_sources(
                    &singer,
                    &map(),
                    &Tuning::standard(),
                    CurveSources { pitch, energy },
                );
                assert_eq!(
                    frames.f0_hz,
                    if pitch == CurveSource::Host {
                        &host.f0_hz
                    } else {
                        &edits.f0_hz
                    }
                    .clone()
                );
                assert_eq!(
                    frames.energy,
                    if energy == CurveSource::Host {
                        &host.energy
                    } else {
                        &edits.energy
                    }
                    .clone()
                );
                assert_eq!(frames.phonemes, host.phonemes);
                assert_eq!(frames.hop_seconds, host.hop_seconds);
            }
        }
    }

    #[test]
    fn engine_expression_keeps_note_edges_without_adding_a_second_glide() {
        let singer = track(vec![
            sung(69, 1.0, 2.0, &["k", "a"]),
            sung(81, 3.0, 2.0, &["a"]),
        ]);
        let controls = render_expression_frames(&singer, &map(), &Tuning::standard());
        let acoustic = render_frames(&singer, &map(), &Tuning::standard());
        assert_eq!(controls.len(), acoustic.len());
        assert_eq!(controls.energy[0], 0.0);
        for frame in [50, 51, 149, 150, 249] {
            assert!((controls.energy[frame] - 0.8).abs() < 1e-6);
        }
        assert_eq!(acoustic.energy[50], 0.0);
        assert!((controls.f0_hz[149] - 440.0).abs() < 1e-3);
        assert!((controls.f0_hz[150] - 880.0).abs() < 1e-3);
        assert!(acoustic.f0_hz[149] > controls.f0_hz[149]);
        let mut edited = singer.clone();
        edited.clips[0].bend = vec![CurvePoint {
            at: Ticks::ZERO,
            value: 12.0,
        }];
        edited.clips[0].controllers.insert(
            CC_EXPRESSION,
            vec![CurvePoint {
                at: Ticks::ZERO,
                value: 0.5,
            }],
        );
        let edited = render_expression_frames(&edited, &map(), &Tuning::standard());
        assert!((edited.f0_hz[100] - 880.0).abs() < 1e-3);
        assert!((edited.energy[100] - 0.4).abs() < 1e-6);
    }

    #[test]
    fn a_held_note_reads_as_its_pitch_its_vowel_and_its_velocity() {
        // A4 for two beats — one second — starting half a second in.
        let frames = render_frames(
            &track(vec![sung(69, 1.0, 2.0, &["a"])]),
            &map(),
            &Tuning::standard(),
        );

        // 1.5 seconds of material at 10 ms plus the closing frame.
        assert_eq!(frames.len(), 151);
        assert_eq!(frames.inventory, [SILENCE, "a"]);

        // Before the note: silence, no pitch, no energy.
        assert_eq!(frames.phonemes[0], 0);
        assert_eq!(frames.f0_hz[0], 0.0);
        assert_eq!(frames.energy[0], 0.0);

        // In the middle of the note: the vowel at 440 Hz at the default velocity.
        assert_eq!(frames.phonemes[100], 1);
        assert!((frames.f0_hz[100] - 440.0).abs() < 1e-3);
        assert!((frames.energy[100] - 0.8).abs() < 1e-6);

        // The very first frame of the note sits at the foot of the attack ramp.
        assert_eq!(frames.phonemes[50], 1);
        assert_eq!(frames.energy[50], 0.0);
        assert!(frames.energy[51] > 0.0, "the rise is under way by 10 ms");

        // And the last frame is the closing silence.
        assert_eq!(frames.phonemes[150], 0);
    }

    #[test]
    fn a_consonant_takes_its_sixty_milliseconds_and_the_vowel_takes_the_rest() {
        // か — [k a] — for one beat from the start.
        let frames = render_frames(
            &track(vec![sung(60, 0.0, 1.0, &["k", "a"])]),
            &map(),
            &Tuning::standard(),
        );
        assert_eq!(frames.inventory, [SILENCE, "k", "a"]);
        // 60 ms at a 10 ms hop: frames 0..=5 are the k, frame 6 is the vowel.
        for (frame, &phoneme) in frames.phonemes.iter().take(6).enumerate() {
            assert_eq!(phoneme, 1, "frame {frame}");
        }
        assert_eq!(frames.phonemes[6], 2);
        // The consonant carries the note's pitch: f0 is a contour, not a voicing flag.
        assert!((frames.f0_hz[0] - pitch_to_hz(60.0)).abs() < 1e-3);
    }

    #[test]
    fn a_tuning_moves_what_is_sung_and_the_score_names_the_nearest_key() {
        // In 31-tone equal temperament key 61 is one step, 38.7 cents, above middle C — and
        // key 91 is the octave above it, nowhere near MIDI 91.
        let tuning = Tuning::edo(31).unwrap();
        let singer = track(vec![sung(61, 0.0, 1.0, &["a"]), sung(91, 1.0, 1.0, &["a"])]);
        let frames = render_frames(&singer, &map(), &tuning);
        let step = tuning.hz(61) as f32;
        assert!(
            (frames.f0_hz[10] - step).abs() < 1e-2,
            "{}",
            frames.f0_hz[10]
        );
        let octave = tuning.hz(91) as f32;
        assert!(
            (frames.f0_hz[60] - octave).abs() < 1e-2,
            "{}",
            frames.f0_hz[60]
        );
        assert!((octave / (2.0 * tuning.hz(60) as f32) - 1.0).abs() < 1e-5);

        let score = render_score(&singer, &map(), &tuning);
        let keys: Vec<u8> = score.notes.iter().filter_map(|note| note.key).collect();
        assert_eq!(keys, [60, 72], "the nearest equal-tempered keys");
    }

    #[test]
    fn consonants_scale_down_rather_than_swallow_a_short_note() {
        // A 100 ms note singing [k a]: a full 60 ms k would leave the vowel 40 ms; the rule
        // caps the consonant at half the note.
        let frames = render_frames(
            &track(vec![sung(60, 0.0, 0.2, &["k", "a"])]),
            &map(),
            &Tuning::standard(),
        );
        let k_frames = frames.phonemes.iter().filter(|id| **id == 1).count();
        let a_frames = frames.phonemes.iter().filter(|id| **id == 2).count();
        assert_eq!(k_frames, 5, "50 ms of k — half the note, not sixty");
        assert_eq!(a_frames, 5, "and the vowel keeps its half");
    }

    #[test]
    fn a_pinned_phoneme_takes_exactly_its_seconds() {
        // か for one beat, with the k pinned to 120 ms — twice what the rule would give it.
        let mut note = sung(60, 0.0, 1.0, &["k", "a"]);
        note.phoneme_seconds = vec![0.120, 0.0];
        let score = render_score(&track(vec![note.clone()]), &map(), &Tuning::standard());
        assert!(
            score
                .notes
                .iter()
                .any(|n| n.key.is_some() && n.timing_pinned)
        );
        let frames = render_frames(&track(vec![note]), &map(), &Tuning::standard());
        let k_frames = frames.phonemes.iter().filter(|id| **id == 1).count();
        assert_eq!(k_frames, 12, "120 ms of k at a 10 ms hop");
        assert_eq!(
            frames.phonemes[12], 2,
            "the vowel starts where the pin ends"
        );
    }

    #[test]
    fn a_trailing_consonant_held_past_its_pin_is_not_forever_in_release() {
        let mut note = sung(60, 0.0, 4.0, &["a", "s"]);
        note.phoneme_seconds = vec![0.010, 0.010];
        let plain = render_frames(&track(vec![note.clone()]), &map(), &Tuning::standard());

        let mut levelled = track(vec![note]);
        levelled.voice = Some(auris_core::SingerVoice {
            path: auris_core::AssetPath::external("/nowhere/voice.onnx"),
            name: "Measured".into(),
            consonants: None,
            levels: Some(ConsonantLevels {
                default: -12.0,
                db: [("s".to_string(), -20.0)].into_iter().collect(),
            }),
            speaker: None,
        });
        let levelled = render_frames(&levelled, &map(), &Tuning::standard());
        let late = 100;
        let token = plain.inventory[plain.phonemes[late] as usize].as_str();
        assert_eq!(token, "s", "the final phoneme is held over the unused tail");
        assert!(
            (levelled.energy[late] / plain.energy[late] - 0.1).abs() < 1e-3,
            "past its own release, /s/ returns to its measured closure level"
        );
    }

    #[test]
    fn pins_that_overrun_the_note_squeeze_together() {
        // A 200 ms note whose pins ask for two full seconds: everything scales down in
        // proportion, so both phonemes still sound and the note still ends on time.
        let mut note = sung(60, 0.0, 0.4, &["k", "a"]);
        note.phoneme_seconds = vec![1.0, 1.0];
        let frames = render_frames(&track(vec![note]), &map(), &Tuning::standard());
        let k_frames = frames.phonemes.iter().filter(|id| **id == 1).count();
        let a_frames = frames.phonemes.iter().filter(|id| **id == 2).count();
        assert_eq!(k_frames, 10, "equal pins squeeze to equal halves");
        assert_eq!(a_frames, 10);
    }

    #[test]
    fn a_pin_that_ends_early_leaves_the_tail_to_the_last_phoneme() {
        // The vowel pinned to 100 ms of a one-second note: past the pin there is no next
        // segment, and holding the final phoneme is what a held note means.
        let mut note = sung(60, 0.0, 2.0, &["k", "a"]);
        note.phoneme_seconds = vec![0.0, 0.100];
        let frames = render_frames(&track(vec![note]), &map(), &Tuning::standard());
        assert_eq!(frames.phonemes[50], 2, "half a second in, the vowel holds");
    }

    #[test]
    fn the_layout_without_pins_is_the_standing_rule() {
        let phonemes: Vec<String> = ["k", "a"].iter().map(|s| s.to_string()).collect();
        let layout = phoneme_layout(&phonemes, &[], 1.0, None);
        assert_eq!(layout.len(), 2);
        assert!((layout[0].1 - CONSONANT_SECONDS).abs() < 1e-9);
        assert!((layout[1].1 - 1.0).abs() < 1e-9, "the vowel fills the rest");
    }

    /// The table the width tests below hand in: an affricate twice a stop's length, roughly
    /// the spread the auris-singer measurement reports.
    fn measured() -> auris_core::ConsonantWidths {
        auris_core::ConsonantWidths {
            default: 0.070,
            seconds: [("ts".to_string(), 0.120), ("k".to_string(), 0.090)]
                .into_iter()
                .collect(),
        }
    }

    #[test]
    fn a_voice_s_own_widths_replace_the_fixed_sixty_milliseconds() {
        let phonemes: Vec<String> = ["ts", "a"].iter().map(|s| s.to_string()).collect();
        let layout = phoneme_layout(&phonemes, &[], 1.0, Some(&measured()));
        assert!(
            (layout[0].1 - 0.120).abs() < 1e-9,
            "the affricate's measured width"
        );

        // A consonant the table never measured takes the table's own default, not the
        // built-in one.
        let phonemes: Vec<String> = ["m", "a"].iter().map(|s| s.to_string()).collect();
        let layout = phoneme_layout(&phonemes, &[], 1.0, Some(&measured()));
        assert!((layout[0].1 - 0.070).abs() < 1e-9);

        // A pin still beats the table: the by-hand correction outranks the measurement.
        let phonemes: Vec<String> = ["ts", "a"].iter().map(|s| s.to_string()).collect();
        let layout = phoneme_layout(&phonemes, &[0.200, 0.0], 1.0, Some(&measured()));
        assert!((layout[0].1 - 0.200).abs() < 1e-9);
    }

    #[test]
    fn measured_widths_scale_down_together_on_a_short_note() {
        // ts + k ask for 210 ms of a 200 ms note; the half-note cap squeezes them in
        // proportion, so the affricate stays longer than the stop.
        let phonemes: Vec<String> = ["ts", "k", "a"].iter().map(|s| s.to_string()).collect();
        let layout = phoneme_layout(&phonemes, &[], 0.2, Some(&measured()));
        let ts = layout[0].1 - layout[0].0;
        let k = layout[1].1 - layout[1].0;
        assert!(
            (ts + k - 0.1).abs() < 1e-9,
            "together they take half the note"
        );
        assert!(
            (ts / k - 0.120 / 0.090).abs() < 1e-9,
            "in their measured ratio"
        );
    }

    #[test]
    fn the_frames_read_the_widths_off_the_track_s_voice() {
        // The same [ts a] note, sung twice: once voiceless, once by a voice whose export
        // measured its consonants. The frames move without any caller passing a table.
        let note = sung(60, 0.0, 1.0, &["ts", "a"]);
        let plain = render_frames(&track(vec![note.clone()]), &map(), &Tuning::standard());
        let mut voiced = track(vec![note]);
        voiced.voice = Some(auris_core::SingerVoice {
            levels: None,
            path: auris_core::AssetPath::external("/nowhere/voice.onnx"),
            name: "Measured".into(),
            consonants: Some(measured()),
            speaker: None,
        });
        let voiced = render_frames(&voiced, &map(), &Tuning::standard());

        let ts = |frames: &SingerFrames| frames.phonemes.iter().filter(|id| **id == 1).count();
        assert_eq!(ts(&plain), 6, "60 ms at a 10 ms hop, the fallback");
        assert_eq!(ts(&voiced), 12, "120 ms — the voice's own measurement");
    }

    #[test]
    fn the_bend_curve_moves_the_pitch() {
        let mut singer = track(vec![sung(69, 0.0, 2.0, &["a"])]);
        // Two semitones up, flat across the note.
        singer.clips[0].bend = vec![
            CurvePoint {
                at: Ticks::ZERO,
                value: 2.0,
            },
            CurvePoint {
                at: Ticks::from_beats(2.0),
                value: 2.0,
            },
        ];
        let frames = render_frames(&singer, &map(), &Tuning::standard());
        let expected = pitch_to_hz(71.0);
        assert!(
            (frames.f0_hz[50] - expected).abs() < 1e-2,
            "{} should be {expected}",
            frames.f0_hz[50]
        );
    }

    #[test]
    fn ornaments_move_the_frames_the_model_is_fed() {
        // A4 for two beats — one second — with a 100 ms scoop of one semitone.
        let mut note = sung(69, 0.0, 2.0, &["a"]);
        note.scoop = Some(Scoop {
            depth: 1.0,
            seconds: 0.100,
        });
        let frames = render_frames(&track(vec![note]), &map(), &Tuning::standard());
        // The first frame starts the full semitone under, and by the rise's end the note
        // stands at its own pitch.
        assert!((frames.f0_hz[0] - pitch_to_hz(68.0)).abs() < 1e-2);
        assert!((frames.f0_hz[50] - pitch_to_hz(69.0)).abs() < 1e-2);
        assert!(
            frames.f0_hz[5] > frames.f0_hz[0] && frames.f0_hz[5] < frames.f0_hz[50],
            "the rise is under way at 50 ms"
        );
    }

    #[test]
    fn overlapping_notes_sing_one_at_a_time() {
        // The second note starts a beat into the first; the first is cut there.
        let frames = render_frames(
            &track(vec![sung(60, 0.0, 2.0, &["a"]), sung(64, 1.0, 1.0, &["i"])]),
            &map(),
            &Tuning::standard(),
        );
        // Frame 45: 0.45 s, still the first note. Frame 55: 0.55 s, the second.
        assert!((frames.f0_hz[45] - pitch_to_hz(60.0)).abs() < 1e-3);
        assert!((frames.f0_hz[55] - pitch_to_hz(64.0)).abs() < 1e-3);
        assert_eq!(frames.inventory, [SILENCE, "a", "i"]);
    }

    #[test]
    fn touching_notes_glide_into_each_other() {
        // C4 then E4, two beats each: the boundary is at 1.0 s, frame 100.
        let frames = render_frames(
            &track(vec![sung(60, 0.0, 2.0, &["a"]), sung(64, 2.0, 2.0, &["i"])]),
            &map(),
            &Tuning::standard(),
        );
        // Forty milliseconds either side is the glide; outside it each note holds its pitch.
        assert!((frames.f0_hz[95] - pitch_to_hz(60.0)).abs() < 1e-3);
        assert!((frames.f0_hz[105] - pitch_to_hz(64.0)).abs() < 1e-3);
        // A straight line: a quarter of the way at 0.98 s, halfway on the boundary itself.
        assert!((frames.f0_hz[98] - pitch_to_hz(61.0)).abs() < 1e-2);
        assert!((frames.f0_hz[100] - pitch_to_hz(62.0)).abs() < 1e-2);
        assert!((frames.f0_hz[102] - pitch_to_hz(63.0)).abs() < 1e-2);
        // The phoneme changes on the boundary, not with the pitch.
        assert_eq!(frames.phonemes[99], 1);
        assert_eq!(frames.phonemes[100], 2);
    }

    #[test]
    fn a_rest_or_a_written_slide_leaves_the_step_alone() {
        // A sixteenth of rest between the notes: each starts and ends on its own pitch.
        let frames = render_frames(
            &track(vec![
                sung(60, 0.0, 1.75, &["a"]),
                sung(64, 2.0, 2.0, &["i"]),
            ]),
            &map(),
            &Tuning::standard(),
        );
        assert!((frames.f0_hz[86] - pitch_to_hz(60.0)).abs() < 1e-3);
        assert!((frames.f0_hz[100] - pitch_to_hz(64.0)).abs() < 1e-3);

        // A scoop on the second note is the written way in; the first note holds to its end.
        let mut singer = track(vec![sung(60, 0.0, 2.0, &["a"]), sung(64, 2.0, 2.0, &["i"])]);
        singer.clips[0].notes[1].scoop = Some(Scoop {
            depth: 2.0,
            seconds: 0.1,
        });
        let frames = render_frames(&singer, &map(), &Tuning::standard());
        assert!((frames.f0_hz[99] - pitch_to_hz(60.0)).abs() < 1e-3);
        assert!((frames.f0_hz[100] - pitch_to_hz(62.0)).abs() < 1e-2);
    }

    #[test]
    fn a_short_note_keeps_its_pitch_for_its_middle_half() {
        // Sixteenths at 120 BPM: 125 ms each, so each half-glide is capped at 31.25 ms.
        let frames = render_frames(
            &track(vec![
                sung(60, 0.0, 0.25, &["a"]),
                sung(64, 0.25, 0.25, &["i"]),
                sung(60, 0.5, 0.25, &["a"]),
            ]),
            &map(),
            &Tuning::standard(),
        );
        // 0.19 s is 60 ms into the middle note, past its entry and before its exit.
        assert!((frames.f0_hz[19] - pitch_to_hz(64.0)).abs() < 1e-3);
        // Frame 12 is 5 ms short of the first boundary: on the line, and short of halfway.
        assert!(frames.f0_hz[12] > pitch_to_hz(61.0) && frames.f0_hz[12] < pitch_to_hz(62.0));
        // Frame 25 is the second boundary itself: halfway back down.
        assert!((frames.f0_hz[25] - pitch_to_hz(62.0)).abs() < 1e-2);
    }

    #[test]
    fn a_note_with_no_phonemes_sings_an_open_vowel() {
        let frames = render_frames(
            &track(vec![sung(60, 0.0, 1.0, &[])]),
            &map(),
            &Tuning::standard(),
        );
        assert_eq!(frames.inventory, [SILENCE, "a"]);
        assert_eq!(frames.phonemes[25], 1);
    }

    #[test]
    fn the_expression_pedal_scales_the_energy() {
        let mut singer = track(vec![sung(60, 0.0, 2.0, &["a"])]);
        singer.clips[0].controllers.insert(
            CC_EXPRESSION,
            vec![
                CurvePoint {
                    at: Ticks::ZERO,
                    value: 0.5,
                },
                CurvePoint {
                    at: Ticks::from_beats(2.0),
                    value: 0.5,
                },
            ],
        );
        let frames = render_frames(&singer, &map(), &Tuning::standard());
        assert!((frames.energy[50] - 0.8 * 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_looped_clip_sings_its_repeats() {
        let mut singer = track(vec![sung(60, 0.0, 1.0, &["a"])]);
        singer.clips[0].length = Ticks::from_beats(1.0);
        singer.clips[0].length_is_explicit = true;
        singer.clips[0].loop_end = Ticks::from_beats(2.0);
        let frames = render_frames(&singer, &map(), &Tuning::standard());
        // The second pass sings the same note over 0.5..1.0 s.
        assert!((frames.f0_hz[75] - pitch_to_hz(60.0)).abs() < 1e-3);
        // 1.0 s of material and the closing frame.
        assert_eq!(frames.len(), 101);
    }

    #[test]
    fn frames_survive_a_round_trip_through_json() {
        let frames = render_frames(
            &track(vec![sung(69, 0.0, 1.0, &["ɾ", "a"])]),
            &map(),
            &Tuning::standard(),
        );
        let text = serde_json::to_string(&frames).unwrap();
        let back: SingerFrames = serde_json::from_str(&text).unwrap();
        assert_eq!(back, frames);
    }

    #[test]
    fn a_voice_s_own_levels_turn_the_consonants_down_and_leave_the_vowel_alone() {
        // か on one long note at velocity 0.8: once on no voice, once on a voice whose export
        // measured its /k/ at −20 dB. The frames move without any caller passing a table.
        let note = sung(60, 0.0, 4.0, &["k", "a"]);
        let plain = render_frames(&track(vec![note.clone()]), &map(), &Tuning::standard());
        let mut levelled = track(vec![note]);
        levelled.voice = Some(auris_core::SingerVoice {
            path: auris_core::AssetPath::external("/nowhere/voice.onnx"),
            name: "Measured".into(),
            consonants: None,
            levels: Some(ConsonantLevels {
                default: -12.0,
                db: [("k".to_string(), -20.0)].into_iter().collect(),
            }),
            speaker: None,
        });
        let levelled = render_frames(&levelled, &map(), &Tuning::standard());
        let token = |frames: &SingerFrames, at: usize| {
            frames.inventory[frames.phonemes[at] as usize].clone()
        };
        // Well inside the consonant (60 ms at a 10 ms hop), and well inside the vowel.
        let (k, a) = (3usize, 100usize);
        assert_eq!(token(&plain, k), "k");
        assert_eq!(token(&plain, a), "a");
        assert!(
            (levelled.energy[k] / plain.energy[k] - 0.1).abs() < 1e-3,
            "−20 dB is a tenth: {} against {}",
            levelled.energy[k],
            plain.energy[k]
        );
        assert!(
            (levelled.energy[a] - plain.energy[a]).abs() < 1e-6,
            "the vowel keeps its level"
        );
        // The consonant's last 20 ms — frames 4 and 5 of a 60 ms /k/ — are its release, and
        // come back up to the vowel's level; the frame before them is still the closure.
        assert_eq!(token(&plain, 5), "k");
        assert!(
            (levelled.energy[5] - plain.energy[5]).abs() < 1e-6,
            "the burst"
        );
        assert!(
            (levelled.energy[4] - plain.energy[4]).abs() < 1e-6,
            "the burst"
        );
        assert!(
            (levelled.energy[3] / plain.energy[3] - 0.1).abs() < 1e-3,
            "still closed"
        );

        assert_eq!(level_gain(None, "k"), 1.0, "no table, no change");
        let table = ConsonantLevels {
            default: -6.0,
            db: Default::default(),
        };
        assert!(
            (level_gain(Some(&table), "s") - 0.501).abs() < 1e-3,
            "an unmeasured consonant takes the default"
        );
        assert_eq!(
            level_gain(Some(&table), "a"),
            1.0,
            "a vowel never takes the default"
        );
        assert_eq!(
            level_gain(Some(&table), "ɴ"),
            1.0,
            "nor the moraic nasal, a syllabic"
        );
    }

    #[test]
    fn tension_curve_samples_per_frame_and_stays_empty_when_unauthored() {
        let tempo = TempoMap::constant(120.0);
        let tuning = Tuning::default();
        let mut clip = auris_core::MidiClip::new(
            auris_core::ClipId(1),
            "vocal",
            Ticks::ZERO,
            Ticks::QUARTER * 2,
        );
        clip.notes
            .push(auris_core::Note::new(60, Ticks::ZERO, Ticks::QUARTER * 2));
        let mut track = SingerTrack {
            instrument_id: "vocal".into(),
            instrument_state: Default::default(),
            clips: vec![clip],
            frame_hop: 0.01,
            voice: None,
            take: None,
        };
        let plain = render_expression_frames(&track, &tempo, &tuning);
        assert!(plain.tension.is_empty());

        track.clips[0].tension = vec![
            CurvePoint {
                at: Ticks::ZERO,
                value: -2.0,
            },
            CurvePoint {
                at: Ticks::QUARTER * 2,
                value: 2.0,
            },
        ];
        let shaped = render_expression_frames(&track, &tempo, &tuning);
        assert_eq!(shaped.tension.len(), shaped.len());
        assert!((shaped.tension[0] - (-2.0)).abs() < 0.05);
        let mid = shaped.len() / 2;
        assert!(shaped.tension[mid].abs() < 0.2);
        // Trailing silence frame stays neutral.
        assert_eq!(*shaped.tension.last().unwrap(), 0.0);
    }
}
