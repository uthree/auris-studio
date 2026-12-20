//! Glissandi: a run of notes written as one line rather than as the notes themselves.
//!
//! A pianist's or a harpist's glissando is written in a score as a line between two pitches, and
//! the player decides which keys or strings the hand passes over. A [`Glissando`] is that line on
//! a clip: a path through time and pitch, and the set of pitch classes the run is allowed to
//! strike. It is **text** — it moves, copies and splits with the clip the way a note does — but
//! the notes it stands for are never stored. They are produced as the clip answers
//! [`sounding_notes`](super::MidiClip::sounding_notes), beside the written notes and through the
//! same performance stack, so a transposition moves the run with everything else and an edit to
//! the line is heard at once.
//!
//! Every reader that asks what a clip *plays* therefore hears the run: playback, export, a MIDI
//! file, the piano roll's performed overlay. Every reader that asks what was *written* — the
//! linter, the analyses — sees the line and not a hundred notes nobody typed. Baking writes the
//! run into the text, which is how a glissando is handed to anything that does not know the line.
//!
//! The run is struck wherever the line crosses one of its pitches. A segment strikes the steps
//! from where it starts, that one included, up or down to where it ends, that one not. The end of each
//! segment is the start of the next, so a corner is struck once, and the very end of the line is
//! not struck at all — that is the note the glissando arrives at, and it is written as a note.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::clip::Note;
use super::curve::{CurvePoint, curve_at};
use crate::time::Ticks;

/// The highest MIDI pitch, which is where a line is clamped.
const TOP_PITCH: f32 = 127.0;

/// Identifies a glissando within its clip.
///
/// Unique among one clip's glissandi only, the way a comment's id is: a clip is copied and split
/// whole, and an id that had to be unique across the document would have to be renumbered by every
/// one of those.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct GlissandoId(pub u64);

/// The pitch classes a run may strike, C as 0 up to B as 11.
///
/// A set rather than a named mode, because the names are only the common sets — the white keys,
/// the black keys, every key — and a harp tuned with its pedals, or the key of the song, is just
/// another set. Stored as the list of classes so that a saved file reads as music: `[0, 2, 4, 5,
/// 7, 9, 11]` is the white keys to anybody who has seen a keyboard.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PitchClasses(u16);

impl PitchClasses {
    /// C D E F G A B — a pianist's glissando on the white keys.
    pub const WHITE: Self = Self(0b1010_1011_0101);
    /// C♯ D♯ F♯ G♯ A♯ — the black keys.
    pub const BLACK: Self = Self(0b0101_0100_1010);
    /// All twelve: a chromatic run.
    pub const CHROMATIC: Self = Self(0b1111_1111_1111);

    /// The set of the given classes; each is read modulo 12.
    pub fn from_classes(classes: impl IntoIterator<Item = u8>) -> Self {
        Self(
            classes
                .into_iter()
                .fold(0, |mask, class| mask | 1 << (class % 12)),
        )
    }

    /// The notes of a key's scale: a run that stays in the key.
    ///
    /// Read once, when the run is written, and stored as the set. A run is text, and a key
    /// changed later must not reach back and rewrite which notes it strikes.
    pub fn of_key(key: crate::theory::key::Key) -> Self {
        Self::from_classes(
            key.scale
                .classes(key.tonic)
                .into_iter()
                .map(|class| class.semitones().rem_euclid(12) as u8),
        )
    }

    /// The notes of a chord: a run that outlines the harmony without semitone clashes.
    ///
    /// Read once, when the run is written, and stored as the set.
    pub fn of_chord(chord: crate::theory::chord::Chord) -> Self {
        Self::from_classes(
            chord
                .classes()
                .into_iter()
                .map(|class| class.semitones().rem_euclid(12) as u8),
        )
    }

    /// The classes in the set, lowest first.
    pub fn classes(self) -> impl Iterator<Item = u8> {
        (0..12).filter(move |class| self.0 & 1 << class != 0)
    }

    /// Whether `pitch` belongs to the set.
    pub fn contains(self, pitch: u8) -> bool {
        self.0 & 1 << (pitch % 12) != 0
    }

    /// Whether the set strikes nothing at all.
    pub fn is_empty(self) -> bool {
        self.0 & Self::CHROMATIC.0 == 0
    }
}

impl Serialize for PitchClasses {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.classes())
    }
}

impl<'de> Deserialize<'de> for PitchClasses {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let classes = Vec::<u8>::deserialize(deserializer)?;
        if let Some(class) = classes.iter().find(|class| **class > 11) {
            return Err(serde::de::Error::custom(format!(
                "a pitch class runs from 0 to 11, not {class}"
            )));
        }
        Ok(Self::from_classes(classes))
    }
}

/// A run of notes written as a line through time and pitch.
///
/// A key in [`Self::steps`] is struck wherever the line crosses it. Each straight stretch strikes
/// the key it starts on and stops short of the one it ends on, so a corner is struck once and the
/// note the run arrives at is left to be written as a note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Glissando {
    /// Unique among the clip's glissandi.
    pub id: GlissandoId,
    /// The line, in time order: `at` from the clip's own start, `value` a MIDI pitch that may
    /// fall between keys. Straight between the points, and at least two of them.
    pub path: Vec<CurvePoint>,
    /// Which pitches the run strikes as the line passes them.
    pub steps: PitchClasses,
    /// How hard the first note is struck, 0 to 1.
    pub velocity: f32,
    /// How hard the last note is struck; the notes between move in a straight line in time.
    pub velocity_end: f32,
    /// How long each note is held, as a multiple of the time to the next one.
    ///
    /// One is legato — each key let go as the next is struck — below it the run is detached, and
    /// above it the notes ring into one another the way a harp's strings do.
    pub legato: f32,
}

impl Glissando {
    /// How far [`Self::legato`] may go either way.
    pub const LEGATO_RANGE: std::ops::RangeInclusive<f32> = 0.1..=8.0;

    /// A straight line from `from` to `to`, each a time and a pitch, struck at a moderate force
    /// and held legato.
    pub fn new(id: GlissandoId, from: (Ticks, f32), to: (Ticks, f32), steps: PitchClasses) -> Self {
        let mut glissando = Self {
            id,
            path: vec![
                CurvePoint {
                    at: from.0,
                    value: from.1,
                },
                CurvePoint {
                    at: to.0,
                    value: to.1,
                },
            ],
            steps,
            velocity: 0.7,
            velocity_end: 0.7,
            legato: 1.0,
        };
        glissando.normalise();
        glissando
    }

    /// Puts the line in time order, drops points stacked on one tick, clamps pitches to the
    /// keyboard and the numbers to their ranges.
    ///
    /// Run on everything that comes from outside — a command, a file — so that the rest of this
    /// module can rely on a path whose times strictly rise.
    pub fn normalise(&mut self) {
        self.path.retain(|point| point.value.is_finite());
        self.path.sort_by_key(|point| point.at);
        // A later point on the same tick is the one that was meant: it is where a drag ended.
        self.path.reverse();
        self.path.dedup_by_key(|point| point.at);
        self.path.reverse();
        for point in &mut self.path {
            point.value = point.value.clamp(0.0, TOP_PITCH);
        }
        self.velocity = finite_or(self.velocity, 0.7).clamp(0.0, 1.0);
        self.velocity_end = finite_or(self.velocity_end, self.velocity).clamp(0.0, 1.0);
        self.legato = finite_or(self.legato, 1.0)
            .clamp(*Self::LEGATO_RANGE.start(), *Self::LEGATO_RANGE.end());
    }

    /// Whether the line is long enough to strike anything: two points or more.
    pub fn is_drawn(&self) -> bool {
        self.path.len() >= 2
    }

    /// Where the line begins, from the clip's own start.
    pub fn start(&self) -> Ticks {
        self.path.first().map_or(Ticks::ZERO, |point| point.at)
    }

    /// Where the line ends.
    pub fn end(&self) -> Ticks {
        self.path.last().map_or(Ticks::ZERO, |point| point.at)
    }

    /// The pitch the line passes through at `at`, which is held flat outside it.
    pub fn pitch_at(&self, at: Ticks) -> f32 {
        curve_at(&self.path, at)
    }

    /// The lowest and highest pitch the line reaches.
    pub fn pitch_range(&self) -> Option<(f32, f32)> {
        let mut values = self.path.iter().map(|point| point.value);
        let first = values.next()?;
        Some(values.fold((first, first), |(low, high), value| {
            (low.min(value), high.max(value))
        }))
    }

    /// The same line moved `by` later.
    pub fn shifted(&self, by: Ticks) -> Self {
        let mut moved = self.clone();
        for point in &mut moved.path {
            point.at += by;
        }
        moved
    }

    /// The notes the run strikes, from the clip's own start, in time order.
    ///
    /// Allocates; this is read while a graph is prepared, never on the audio thread.
    pub fn notes(&self) -> Vec<Note> {
        let strikes = self.strikes();
        let (start, end) = (self.start(), self.end());
        let span = (end - start).raw().max(1) as f32;
        strikes
            .iter()
            .enumerate()
            .map(|(index, &(at, pitch))| {
                let next = strikes.get(index + 1).map_or(end, |(next, _)| *next);
                let gap = (next - at).raw().max(1) as f32;
                let length = Ticks(((gap * self.legato).round() as i64).max(1));
                let through = ((at - start).raw() as f32 / span).clamp(0.0, 1.0);
                let mut note = Note::new(pitch, at, length);
                note.velocity = self.velocity + (self.velocity_end - self.velocity) * through;
                note
            })
            .collect()
    }

    /// A count no smaller than the number of notes [`Self::notes`] produces, without producing
    /// them: one per key each segment passes, plus one for where it begins.
    pub fn note_bound(&self) -> u128 {
        self.path
            .windows(2)
            .map(|pair| (pair[1].value - pair[0].value).abs().ceil() as u128 + 1)
            .sum()
    }

    /// Where the line crosses each of its steps, as a time and a pitch.
    fn strikes(&self) -> Vec<(Ticks, u8)> {
        let mut strikes = Vec::new();
        if self.steps.is_empty() {
            return strikes;
        }
        for pair in self.path.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            if to.at <= from.at || to.value == from.value {
                continue;
            }
            let (first, last) = (from.value as f64, to.value as f64);
            let duration = (to.at - from.at).raw() as f64;
            let at = |pitch: f64| {
                from.at + Ticks(((pitch - first) / (last - first) * duration).round() as i64)
            };
            // Rising: from the first key at or above the start, up to the last below the end.
            // Falling: from the first key at or below the start, down to the last above the end.
            let pitches: Box<dyn Iterator<Item = i64>> = if last > first {
                Box::new(first.ceil() as i64..last.ceil() as i64)
            } else {
                Box::new((last.floor() as i64 + 1..=first.floor() as i64).rev())
            };
            for pitch in pitches {
                if let Ok(key) = u8::try_from(pitch)
                    && key <= TOP_PITCH as u8
                    && self.steps.contains(key)
                {
                    strikes.push((at(pitch as f64), key));
                }
            }
        }
        strikes
    }

    /// The part of the line before `offset`, or `None` when none of it is.
    ///
    /// A line cut through the middle gets a corner at the cut, so each half keeps its slope and
    /// the two together strike what the whole did.
    pub fn before(&self, offset: Ticks) -> Option<Self> {
        if self.start() >= offset {
            return None;
        }
        let mut left = self.clone();
        let cut = self.pitch_at(offset);
        left.path.retain(|point| point.at < offset);
        if self.end() > offset {
            left.path.push(CurvePoint {
                at: offset,
                value: cut,
            });
            left.velocity_end = self.velocity_at(offset);
        }
        left.is_drawn().then_some(left)
    }

    /// The part of the line from `offset` on, measured from `offset`, or `None` when none of it
    /// is.
    pub fn after(&self, offset: Ticks) -> Option<Self> {
        if self.end() <= offset {
            return None;
        }
        let mut right = self.clone();
        let cut = self.pitch_at(offset);
        right.path.retain(|point| point.at > offset);
        if self.start() <= offset {
            right.path.insert(
                0,
                CurvePoint {
                    at: offset,
                    value: cut,
                },
            );
            right.velocity = self.velocity_at(offset);
        }
        right
            .is_drawn()
            .then(|| right.shifted(Ticks::ZERO - offset))
    }

    fn velocity_at(&self, at: Ticks) -> f32 {
        let span = (self.end() - self.start()).raw().max(1) as f32;
        let through = ((at - self.start()).raw() as f32 / span).clamp(0.0, 1.0);
        self.velocity + (self.velocity_end - self.velocity) * through
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[(i64, f32)], steps: PitchClasses) -> Glissando {
        let mut glissando = Glissando::new(GlissandoId(1), (Ticks(0), 0.0), (Ticks(1), 0.0), steps);
        glissando.path = points
            .iter()
            .map(|&(at, value)| CurvePoint {
                at: Ticks(at),
                value,
            })
            .collect();
        glissando.normalise();
        glissando
    }

    fn pitches(glissando: &Glissando) -> Vec<u8> {
        glissando.notes().iter().map(|note| note.pitch).collect()
    }

    #[test]
    fn a_rising_white_key_run_strikes_every_white_key_but_the_one_it_arrives_at() {
        let run = line(&[(0, 60.0), (960, 72.0)], PitchClasses::WHITE);
        assert_eq!(pitches(&run), [60, 62, 64, 65, 67, 69, 71]);
    }

    #[test]
    fn the_black_keys_and_the_chromatic_run_are_other_sets_of_the_same_line() {
        let black = line(&[(0, 60.0), (960, 72.0)], PitchClasses::BLACK);
        assert_eq!(pitches(&black), [61, 63, 66, 68, 70]);
        let chromatic = line(&[(0, 60.0), (960, 72.0)], PitchClasses::CHROMATIC);
        assert_eq!(pitches(&chromatic), (60..72).collect::<Vec<_>>());
    }

    #[test]
    fn a_falling_run_strikes_where_it_starts_and_not_where_it_arrives() {
        let run = line(&[(0, 72.0), (960, 60.0)], PitchClasses::WHITE);
        assert_eq!(pitches(&run), [72, 71, 69, 67, 65, 64, 62]);
    }

    #[test]
    fn each_key_is_struck_where_the_line_crosses_it() {
        let run = line(&[(0, 60.0), (1200, 72.0)], PitchClasses::CHROMATIC);
        let starts: Vec<i64> = run.notes().iter().map(|note| note.start.raw()).collect();
        assert_eq!(starts, (0..12).map(|step| step * 100).collect::<Vec<_>>());
    }

    #[test]
    fn a_corner_is_struck_once_on_the_way_up_and_over() {
        let run = line(
            &[(0, 60.0), (480, 64.0), (960, 60.0)],
            PitchClasses::CHROMATIC,
        );
        assert_eq!(pitches(&run), [60, 61, 62, 63, 64, 63, 62, 61]);
    }

    #[test]
    fn a_curve_bends_the_timing_without_changing_the_keys() {
        // Quick at first, then slow: the first half of the keys go by in a quarter of the time.
        let run = line(
            &[(0, 60.0), (240, 66.0), (960, 72.0)],
            PitchClasses::CHROMATIC,
        );
        let notes = run.notes();
        assert_eq!(notes.len(), 12);
        assert_eq!(notes[6].start, Ticks(240));
        assert!(notes[1].start - notes[0].start < notes[11].start - notes[10].start);
    }

    #[test]
    fn legato_holds_each_note_for_its_share_of_the_gap() {
        let mut run = line(&[(0, 60.0), (1200, 72.0)], PitchClasses::CHROMATIC);
        assert!(run.notes().iter().all(|note| note.length == Ticks(100)));
        run.legato = 2.0;
        assert!(run.notes().iter().all(|note| note.length == Ticks(200)));
    }

    #[test]
    fn velocity_moves_in_a_straight_line_across_the_run() {
        let mut run = line(&[(0, 60.0), (1200, 72.0)], PitchClasses::CHROMATIC);
        run.velocity = 0.2;
        run.velocity_end = 0.8;
        let notes = run.notes();
        assert!((notes[0].velocity - 0.2).abs() < 1e-6);
        assert!((notes[6].velocity - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_flat_line_and_an_empty_set_strike_nothing() {
        assert!(
            line(&[(0, 60.0), (960, 60.0)], PitchClasses::CHROMATIC)
                .notes()
                .is_empty()
        );
        let none = PitchClasses::from_classes([]);
        assert!(line(&[(0, 60.0), (960, 72.0)], none).notes().is_empty());
    }

    #[test]
    fn the_line_is_kept_on_the_keyboard() {
        let run = line(&[(0, 120.0), (960, 140.0)], PitchClasses::CHROMATIC);
        assert_eq!(pitches(&run), (120..127).collect::<Vec<_>>());
        assert!(run.note_bound() >= run.notes().len() as u128);
    }

    #[test]
    fn the_bound_is_never_below_the_notes() {
        let run = line(
            &[(0, 60.3), (100, 71.9), (110, 40.2), (900, 88.5)],
            PitchClasses::CHROMATIC,
        );
        assert!(run.note_bound() >= run.notes().len() as u128);
    }

    #[test]
    fn the_two_halves_of_a_cut_strike_what_the_whole_did() {
        let whole = line(&[(0, 60.0), (960, 72.0)], PitchClasses::WHITE);
        let left = whole.before(Ticks(500)).unwrap();
        let right = whole.after(Ticks(500)).unwrap();
        let mut halves: Vec<(i64, u8)> = left
            .notes()
            .iter()
            .map(|note| (note.start.raw(), note.pitch))
            .chain(
                right
                    .notes()
                    .iter()
                    .map(|note| (note.start.raw() + 500, note.pitch)),
            )
            .collect();
        halves.sort();
        let all: Vec<(i64, u8)> = whole
            .notes()
            .iter()
            .map(|note| (note.start.raw(), note.pitch))
            .collect();
        assert_eq!(halves, all);
        assert!(whole.before(Ticks(0)).is_none());
        assert!(whole.after(Ticks(960)).is_none());
    }

    #[test]
    fn a_key_gives_its_scale_as_the_set() {
        use crate::theory::key::Key;
        use crate::theory::pitch::PitchClass;
        use crate::theory::scale::ScaleId;
        let c_major = Key::new(PitchClass::new(0), ScaleId::Major);
        assert_eq!(PitchClasses::of_key(c_major), PitchClasses::WHITE);
        let g_major = Key::new(PitchClass::new(7), ScaleId::Major);
        let classes: Vec<u8> = PitchClasses::of_key(g_major).classes().collect();
        assert_eq!(classes, [0, 2, 4, 6, 7, 9, 11]);
    }

    #[test]
    fn a_chord_gives_its_chord_tones_as_the_set() {
        use crate::theory::chord::{Chord, Quality};
        use crate::theory::pitch::PitchClass;
        let b7 = Chord::new(PitchClass::new(11), Quality::Dominant7);
        let classes: Vec<u8> = PitchClasses::of_chord(b7).classes().collect();
        assert_eq!(classes, [3, 6, 9, 11]);
        let f_sharp_dim7 = Chord::new(PitchClass::new(6), Quality::Diminished7);
        let dim_classes: Vec<u8> = PitchClasses::of_chord(f_sharp_dim7).classes().collect();
        assert_eq!(dim_classes, [0, 3, 6, 9]);
    }

    #[test]
    fn a_set_of_pitch_classes_is_saved_as_the_classes() {
        let json = serde_json::to_string(&PitchClasses::WHITE).unwrap();
        assert_eq!(json, "[0,2,4,5,7,9,11]");
        let back: PitchClasses = serde_json::from_str(&json).unwrap();
        assert_eq!(back, PitchClasses::WHITE);
        assert!(serde_json::from_str::<PitchClasses>("[12]").is_err());
    }

    #[test]
    fn normalising_orders_the_line_and_keeps_the_last_point_on_a_tick() {
        let run = line(
            &[(960, 72.0), (0, 60.0), (0, 61.0), (480, f32::NAN)],
            PitchClasses::CHROMATIC,
        );
        assert_eq!(run.path.len(), 2);
        assert_eq!(run.path[0].value, 61.0);
    }
}

#[cfg(test)]
mod clip_tests {
    use super::*;
    use crate::project::fixtures::demo_project;
    use crate::project::{MidiClip, NoteTransform};

    fn run_up_an_octave() -> Glissando {
        Glissando::new(
            GlissandoId(1),
            (Ticks::from_beats(2.0), 60.0),
            (Ticks::from_beats(3.0), 72.0),
            PitchClasses::WHITE,
        )
    }

    fn heard(clip: &MidiClip) -> Vec<(Ticks, u8)> {
        let mut notes: Vec<_> = clip
            .sounding_notes(120.0)
            .map(|note| (note.start, note.pitch))
            .collect();
        notes.sort();
        notes
    }

    #[test]
    fn a_glissando_is_heard_but_never_written() {
        let mut project = demo_project();
        let id = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        let clip = project.midi_clip_mut(id).unwrap();
        clip.glissandi.push(run_up_an_octave());
        assert_eq!(clip.notes.len(), 2);
        assert_eq!(clip.sounding_notes(120.0).count(), 2 + 7);
        assert_eq!(clip.playable_notes().count(), 2);
    }

    #[test]
    fn the_performance_stack_plays_the_run_with_everything_else() {
        let mut clip = MidiClip::new(crate::ClipId(1), "Run", Ticks::ZERO, Ticks::from_beats(4.0));
        clip.glissandi.push(run_up_an_octave());
        let plain: Vec<_> = clip.sounding_notes(120.0).collect();
        clip.push_transform(NoteTransform::Gate { amount: 0.5 });
        let gated: Vec<_> = clip.sounding_notes(120.0).collect();
        assert_eq!(gated.len(), plain.len());
        assert!(gated.iter().zip(&plain).all(|(g, p)| g.length < p.length));
    }

    #[test]
    fn a_clip_edge_cuts_the_run_as_it_cuts_a_note() {
        let mut clip = MidiClip::new(crate::ClipId(1), "Run", Ticks::ZERO, Ticks::from_beats(2.5));
        clip.glissandi.push(run_up_an_octave());
        assert!(
            heard(&clip)
                .iter()
                .all(|(at, _)| *at < Ticks::from_beats(2.5))
        );
        assert!(clip.sounding_notes(120.0).count() < 7);
    }

    #[test]
    fn splitting_a_clip_through_a_run_leaves_the_same_run_heard() {
        let mut project = demo_project();
        let id = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        project
            .midi_clip_mut(id)
            .unwrap()
            .glissandi
            .push(run_up_an_octave());
        let before = heard(project.midi_clip(id).unwrap().1);

        let right = project.split_clip(id, Ticks::from_beats(2.5)).unwrap();
        let left = project.midi_clip(id).unwrap().1;
        let right = project.midi_clip(right).unwrap().1;
        let offset = right.start;
        let mut after = heard(left);
        after.extend(
            heard(right)
                .into_iter()
                .map(|(at, pitch)| (at + offset, pitch)),
        );
        after.sort();
        assert_eq!(after, before);
        assert_eq!(left.glissandi.len(), 1);
        assert_eq!(right.glissandi.len(), 1);
    }

    #[test]
    fn joining_lays_a_run_on_every_pass_it_was_heard() {
        let mut project = demo_project();
        let id = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        let clip = project.midi_clip_mut(id).unwrap();
        clip.glissandi.push(run_up_an_octave());
        clip.loop_end = Ticks::from_beats(8.0);
        let looped = heard(clip);
        let neighbour = project.duplicate_clip(id).unwrap();

        let joined = project.join_midi_clips(&[id, neighbour]).unwrap();
        let joined = project.midi_clip(joined).unwrap().1;
        // Two passes of the original and two of its copy, which loops the same way.
        assert_eq!(joined.glissandi.len(), 4);
        let ids: std::collections::BTreeSet<_> = joined.glissandi.iter().map(|g| g.id).collect();
        assert_eq!(ids.len(), 4, "every laid run is numbered afresh");
        assert_eq!(heard(joined)[..looped.len()], looped[..]);
    }

    #[test]
    fn a_run_counts_against_the_loop_budget() {
        let mut clip = MidiClip::new(crate::ClipId(1), "Run", Ticks::ZERO, Ticks::from_beats(4.0));
        let empty = clip.looped_note_instances().unwrap();
        clip.glissandi.push(run_up_an_octave());
        assert!(clip.looped_note_instances().unwrap() >= empty + 7);
    }

    #[test]
    fn a_clip_with_a_run_round_trips_through_a_file() {
        let mut clip = MidiClip::new(crate::ClipId(1), "Run", Ticks::ZERO, Ticks::from_beats(4.0));
        clip.glissandi.push(run_up_an_octave());
        let json = serde_json::to_string(&clip).unwrap();
        let back: MidiClip = serde_json::from_str(&json).unwrap();
        assert_eq!(back, clip);
        let plain = MidiClip::new(crate::ClipId(1), "Plain", Ticks::ZERO, Ticks::QUARTER);
        assert!(!serde_json::to_string(&plain).unwrap().contains("glissandi"));
    }

    #[test]
    fn a_run_widens_the_pitch_range_and_the_fitted_length() {
        let mut clip = MidiClip::new(crate::ClipId(1), "Run", Ticks::ZERO, Ticks::QUARTER);
        clip.notes
            .push(crate::Note::new(64, Ticks::ZERO, Ticks::QUARTER));
        clip.glissandi.push(run_up_an_octave());
        assert_eq!(clip.pitch_range(), Some((60, 72)));
        clip.fit_length_to_notes(Ticks::QUARTER);
        assert_eq!(clip.length, Ticks::from_beats(3.0));
    }
}
