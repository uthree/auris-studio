//! Score-level cooperation between a foreground line and its accompaniment.
//!
//! This offline pass edits ordinary notes before they enter the document. The rhythm section
//! keeps its clock; chord and arpeggio parts leave space during busy foreground phrases, stay
//! under the line wherever the two sound together, and can answer in an existing breath.
//! Chords asked to drive keep every strike and only stay under the line, which is
//! [`avoid_foreground_register`]. Authored rhythm patterns bypass both.

use std::ops::Range;

use auris_core::{Note, Ticks, TimeSignature};

use crate::{PerformanceStyle, Role};

/// How much of a chord's subdivision to fill above the ordinary comping range.
///
/// A positive value requests a driving rhythm, whose strikes foreground arrangement must
/// preserve. Full density reaches every subdivision, independently of the part's intensity. A
/// part whose figure was asked for by name plays that figure and is not filled.
pub fn chord_subdivision_fill(density: f32) -> f32 {
    ((density - 0.75) * 4.0).clamp(0.0, 1.0)
}

/// The longest gap between two notes of one strummed chord: a sixteenth, the widest strum a
/// recipe can ask for.
const STRUM_WINDOW: Ticks = Ticks(Ticks::QUARTER.0 / 4);

/// The attacks in `notes`, which are sorted by start and pitch, as ranges into them.
///
/// Notes struck together are one attack. With `strummed`, so are single notes that follow each
/// other within [`STRUM_WINDOW`] while running one way through the chord. The direction is what
/// tells a strum from the strike after it: a chord struck again starts back at its other end.
/// A block chord never joins its neighbour, however close the two are.
fn attacks_of(notes: &[Note], strummed: bool) -> Vec<Range<usize>> {
    let mut attacks: Vec<Range<usize>> = Vec::new();
    let mut from = 0;
    for together in notes.chunk_by(|a, b| a.start == b.start) {
        let range = from..from + together.len();
        from = range.end;
        if strummed
            && let ([next], Some(attack)) = (together, attacks.last_mut())
            && continues_strum(&notes[attack.clone()], next)
        {
            attack.end = range.end;
        } else {
            attacks.push(range);
        }
    }
    attacks
}

/// Whether `next` is the following note of the strum `attack` has begun. See [`attacks_of`].
fn continues_strum(attack: &[Note], next: &Note) -> bool {
    let Some(last) = attack.last() else {
        return false;
    };
    let rising = next.pitch > last.pitch;
    next.pitch != last.pitch
        && next.start - last.start <= STRUM_WINDOW
        && attack
            .windows(2)
            .all(|pair| pair[0].start < pair[1].start && (pair[1].pitch > pair[0].pitch) == rising)
}

/// An attack that survives thinning, and what it stands for.
struct Kept {
    /// The attack's own notes, as a range of the original part.
    attack: Range<usize>,
    /// Where the notes dropped straight after it end, in the original part.
    until: usize,
    /// Whether it sounds under a busy foreground.
    crowded: bool,
}

/// The nearest a voice may sit under a foreground note it sounds with: a minor third. Anything
/// closer, or at the note or above it, is in the line's way.
const CLEARANCE: i32 = 3;

/// The lowest a voice is moved to get out of the line's way: C3, under which the chords share a
/// register with the bass.
const LOWEST_MOVED: i32 = 48;

/// What a voice that cannot be moved out of the line's way is played at instead.
const YIELD: f32 = 0.75;

/// Keeps every note of `notes` under the foreground it sounds with.
///
/// Thinning is about time, and it answers a busy line. A held one leaves the chords their whole
/// rhythm, and used to be covered by them: a voice at its pitch or a second away is heard as part
/// of the tune, and one above it is heard as the tune. Such a voice is put down by octaves, which
/// keeps the chord the same chord, and where there is nowhere to put it, is played softer.
///
/// `notes` are sorted by start and pitch. A voice is never moved onto a pitch its own attack
/// already strikes or that is still sounding, nor, in an arpeggio, onto the note either side of
/// it, which would be a stutter in the figure.
fn stay_under(notes: &mut [Note], foreground: &[Note], arpeggio: bool) {
    for attack in attacks_of(notes, !arpeggio) {
        for index in attack.clone() {
            let (start, end) = (notes[index].start, notes[index].end());
            let lowest_above = foreground
                .iter()
                .filter(|line| line.start < end && line.end() > start)
                .map(|line| i32::from(line.pitch))
                .min();
            let Some(line) = lowest_above else { continue };
            let clear = |pitch: i32| pitch + CLEARANCE <= line;
            let pitch = i32::from(notes[index].pitch);
            if clear(pitch) {
                continue;
            }
            let free = |pitch: i32| {
                !notes.iter().enumerate().any(|(other, note)| {
                    let beside = attack.contains(&other)
                        || (arpeggio && other.abs_diff(index) == 1)
                        || (note.start < end && note.end() > start);
                    other != index && beside && i32::from(note.pitch) == pitch
                })
            };
            let moved = (1..)
                .map(|octaves| pitch - octaves * 12)
                .take_while(|pitch| *pitch >= LOWEST_MOVED)
                .find(|pitch| clear(*pitch))
                .filter(|pitch| free(*pitch));
            match moved {
                Some(pitch) => notes[index].pitch = pitch as u8,
                None => notes[index].velocity *= YIELD,
            }
        }
    }
}

/// Keeps a chord or arpeggio part out of the foreground's register without touching its rhythm.
///
/// The half of [`accompany_foreground`] that is about pitch: a voice that sounds with a
/// foreground note at its pitch, above it or within a second of it moves down by octaves, or is
/// played softer where it cannot. No note is added, removed or moved in time, so this is safe for
/// a part whose driving rhythm was asked for. Bass and drum parts and sustained ambient textures
/// are left alone, and the foreground is never edited.
pub fn avoid_foreground_register(
    notes: &mut [Note],
    foreground: &[Note],
    role: Role,
    style: Option<PerformanceStyle>,
) {
    if foreground.is_empty()
        || !matches!(role, Role::Chords | Role::Arp)
        || style == Some(PerformanceStyle::Ambient)
    {
        return;
    }
    notes.sort_by_key(|note| (note.start, note.pitch));
    stay_under(notes, foreground, role == Role::Arp);
    notes.sort_by_key(|note| (note.start, note.pitch));
}

/// Shapes one generated accompaniment clip around a foreground line in clip-relative ticks.
///
/// The foreground is never edited. Sustained ambient textures keep their attacks, and bass
/// and drum parts are outside this pass. `phrase_ends` bounds the occasional response to a
/// planned breath; an empty list still permits thinning, but never invents a response.
/// `answer_length` bounds a pitch's requested duration to compatible harmony, returning zero
/// if it is invalid at the onset. It also protects harmonic changes during thinning, including
/// a change struck up to half a beat early. A strummed chord is kept, dropped or answered with
/// as a whole, and a thinned arpeggio holds each note it keeps into the next.
///
/// However few notes the foreground has, a voice that sounds with one of them at its pitch, above
/// it or within a second of it moves down by octaves, or is played softer where it cannot. That
/// half alone is [`avoid_foreground_register`].
pub fn accompany_foreground(
    notes: &mut Vec<Note>,
    foreground: &[Note],
    meter: TimeSignature,
    role: Role,
    style: Option<PerformanceStyle>,
    phrase_ends: &[Ticks],
    answer_length: impl Fn(Ticks, u8, Ticks) -> Ticks,
) {
    if foreground.is_empty()
        || notes.is_empty()
        || !matches!(role, Role::Chords | Role::Arp)
        || style == Some(PerformanceStyle::Ambient)
    {
        return;
    }
    let beat = meter.ticks_per_beat().raw().max(1);
    let bar = meter.ticks_per_bar().raw().max(1);
    let mut original = notes.clone();
    original.sort_by_key(|note| (note.start, note.pitch));
    let original = original;
    // Select whole, existing attack groups. An offbeat figure stays offbeat, and each
    // occupied pulse bucket retains a chord rather than falling back to one isolated voice.
    let spacing = match (style, role) {
        (
            Some(PerformanceStyle::Chiptune | PerformanceStyle::Synthwave | PerformanceStyle::Rock),
            _,
        ) => beat,
        (_, Role::Arp) => beat,
        _ => beat * 2,
    };
    // An arpeggio's notes are attacks of their own however close they run.
    let arpeggio = role == Role::Arp;
    let attacks = attacks_of(&original, !arpeggio);
    let onset_of = |attack: &Range<usize>| original[attack.start].start;
    let fits = |at: Ticks, pitch: u8| answer_length(at, pitch, Ticks(1)) > Ticks::ZERO;
    // A change of chord may be struck early, by half a felt beat, by a third of a compound one
    // or, between close changes, by less. The old chord is still the harmony at that onset, so
    // the new one is looked for ahead.
    let half_beat = meter.beat_ticks().raw() / if meter.is_compound() { 3 } else { 2 };
    let anticipates = |onset: Ticks, pitches: &[u8], previous: &[u8]| {
        [half_beat / 2, half_beat].into_iter().any(|ahead| {
            let at = onset + Ticks(ahead);
            pitches.iter().all(|pitch| fits(at, *pitch))
                && previous.iter().any(|pitch| !fits(at, *pitch))
        })
    };
    let mut pillars = std::collections::BTreeSet::new();
    let mut previous_bucket = None;
    let mut previous_pitches: Vec<u8> = Vec::new();
    for attack in &attacks {
        let onset = onset_of(attack);
        let pitches: Vec<u8> = original[attack.clone()].iter().map(|n| n.pitch).collect();
        let raw = onset.raw().max(0);
        let bucket = (raw / bar, raw % bar / spacing);
        if previous_bucket != Some(bucket)
            || previous_pitches.iter().any(|&pitch| !fits(onset, pitch))
            || (!arpeggio && anticipates(onset, &pitches, &previous_pitches))
        {
            pillars.insert(onset);
            previous_bucket = Some(bucket);
            previous_pitches = pitches;
        } else if arpeggio {
            // One note does not name a chord. The change is heard against all of those the
            // figure has broken since the last note kept.
            previous_pitches.extend(pitches);
        }
    }
    // Count attacks once, even if the foreground includes doubled notes.
    let mut struck: Vec<_> = foreground.iter().map(|n| n.start).collect();
    struck.sort_unstable();
    struck.dedup();
    let mut counts = std::collections::BTreeMap::<i64, usize>::new();
    for at in struck {
        *counts.entry(at.raw().max(0) / bar).or_default() += 1;
    }
    let mut intervals: Vec<_> = foreground.iter().map(|n| (n.start, n.end())).collect();
    intervals.sort_unstable();
    let mut sounding_spans: Vec<(Ticks, Ticks)> = Vec::new();
    for (start, end) in intervals {
        if let Some(previous) = sounding_spans.last_mut()
            && start <= previous.1
        {
            previous.1 = previous.1.max(end);
        } else {
            sounding_spans.push((start, end));
        }
    }
    let sounding = |at: Ticks| {
        let next = sounding_spans.partition_point(|(start, _)| *start <= at);
        next > 0 && at < sounding_spans[next - 1].1
    };
    let mut kept: Vec<Kept> = Vec::new();
    for attack in &attacks {
        let onset = onset_of(attack);
        let busy = counts
            .get(&(onset.raw().max(0) / bar))
            .is_some_and(|count| *count >= 4);
        let crowded = busy && sounding(onset);
        if !crowded || pillars.contains(&onset) {
            kept.push(Kept {
                attack: attack.clone(),
                until: attack.end,
                crowded,
            });
        } else if let Some(last) = kept.last_mut() {
            last.until = attack.end;
        }
    }
    notes.clear();
    for (index, held) in kept.iter().enumerate() {
        let from = notes.len();
        let before = notes.last().map(|note| note.pitch);
        notes.extend(original[held.attack.clone()].iter().cloned());
        if held.crowded {
            for note in &mut notes[from..] {
                note.velocity *= 0.90;
            }
        }
        if !arpeggio || held.until == held.attack.end {
            continue;
        }
        // What is left of a thinned arpeggio is a slower one: a different note where the same
        // one would come round again, each held to the next instead of leaving a hole.
        let note = &mut notes[from];
        if held.crowded
            && before == Some(note.pitch)
            && let Some(other) = original[held.attack.end..held.until]
                .iter()
                .map(|dropped| dropped.pitch)
                .find(|pitch| *pitch != note.pitch && fits(note.start, *pitch))
        {
            note.pitch = other;
        }
        let dropped_end = original[held.attack.start..held.until]
            .iter()
            .map(Note::end)
            .max();
        let next = kept.get(index + 1).map(|next| onset_of(&next.attack));
        for note in &mut notes[from..] {
            let Some(end) = next.or(dropped_end) else {
                continue;
            };
            let room = end - note.start;
            note.length = answer_length(note.start, note.pitch, room)
                .min(room)
                .max(note.length);
        }
    }
    // Answer only in the final breath of a phrase, using the most recent chord in that same
    // bar. It cannot anticipate a different bar's harmony or create a new melodic part.
    for &end in phrase_ends {
        let start = foreground
            .iter()
            .filter(|n| n.start < end && n.start >= end - Ticks(bar))
            .map(|n| n.start + n.length)
            .max();
        let Some(start) = start else { continue };
        if end - start < Ticks(beat / 2) || sounding(start) {
            continue;
        }
        let bar_start = Ticks(start.raw().max(0) / bar * bar);
        let source = attacks.iter().rfind(|attack| {
            let onset = onset_of(attack);
            onset >= bar_start && onset < start
        });
        let Some(source) = source else { continue };
        if notes.iter().any(|n| n.start >= start && n.start < end) {
            continue;
        }
        let requested = (end - start).min(Ticks(beat));
        // A strum keeps its stagger, squeezed when the breath is short so that its last note
        // still begins inside the first half of the answer.
        let struck = onset_of(source);
        let spread = (original[source.end - 1].start - struck).raw();
        let widest = spread.min(requested.raw() / 2);
        let answer: Vec<_> = original[source.clone()]
            .iter()
            .take(4)
            .filter_map(|n| {
                let delay = Ticks((n.start - struck).raw() * widest / spread.max(1));
                let length = answer_length(start, n.pitch, requested).min(requested) - delay;
                if length <= Ticks::ZERO {
                    return None;
                }
                let mut n = n.clone();
                n.start = start + delay;
                n.length = length;
                n.velocity *= 0.85;
                Some(n)
            })
            .collect();
        if answer.is_empty() {
            continue;
        }
        // A held accompaniment releases before its own answer.
        for note in notes
            .iter_mut()
            .filter(|n| n.start < start && n.start + n.length > start)
        {
            note.length = start - note.start;
        }
        notes.extend(answer);
    }
    avoid_foreground_register(notes, foreground, role, style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_foreground_has_space_and_an_answer_in_its_breath() {
        let foreground: Vec<_> = (0..6)
            .map(|i| Note::new(72, Ticks(i * 480), Ticks(480)))
            .collect();
        let mut comp: Vec<_> = (0..6)
            .flat_map(|i| [60, 64, 67].map(|p| Note::new(p, Ticks(i * 480), Ticks(480))))
            .collect();
        let original = foreground.clone();
        accompany_foreground(
            &mut comp,
            &foreground,
            TimeSignature::default(),
            Role::Chords,
            Some(PerformanceStyle::PopBand),
            &[Ticks(3840)],
            |_, _, length| length,
        );
        assert_eq!(foreground, original);
        assert!(comp.iter().filter(|n| n.start < Ticks(2880)).count() < 18);
        assert!(comp.iter().any(|n| n.start == Ticks(2880)));
        assert!(
            comp.iter()
                .all(|n| n.length > Ticks::ZERO && n.start + n.length <= Ticks(3840))
        );
    }

    #[test]
    fn a_sustained_texture_and_the_rhythm_section_keep_their_notes() {
        for (role, style) in [
            (Role::Bass, None),
            (Role::Kick, None),
            (Role::Chords, Some(PerformanceStyle::Ambient)),
        ] {
            let mut notes = vec![Note::new(48, Ticks::ZERO, Ticks(3840))];
            let original = notes.clone();
            let foreground: Vec<_> = (0..8)
                .map(|i| Note::new(72, Ticks(i * 480), Ticks(480)))
                .collect();
            accompany_foreground(
                &mut notes,
                &foreground,
                TimeSignature::default(),
                role,
                style,
                &[Ticks(3840)],
                |_, _, length| length,
            );
            assert_eq!(notes, original);
        }
    }

    #[test]
    fn a_response_obeys_the_chord_at_its_destination() {
        let foreground = vec![Note::new(72, Ticks::ZERO, Ticks(2880))];
        let original = vec![Note::new(60, Ticks::ZERO, Ticks(3840))];
        let mut notes = original.clone();
        accompany_foreground(
            &mut notes,
            &foreground,
            TimeSignature::default(),
            Role::Chords,
            None,
            &[Ticks(3840)],
            |at, pitch, length| {
                if at < Ticks(1920) || pitch == 62 {
                    length
                } else {
                    Ticks::ZERO
                }
            },
        );
        assert_eq!(
            notes, original,
            "a rejected answer must not shorten a held chord"
        );
    }

    #[test]
    fn thinning_retains_whole_offbeat_chords_in_every_bar() {
        let foreground: Vec<_> = (0..16)
            .map(|i| Note::new(72, Ticks(i * 480), Ticks(480)))
            .collect();
        let mut notes: Vec<_> = (0..8)
            .flat_map(|i| {
                [60, 64, 67].map(|pitch| Note::new(pitch, Ticks(480 + i * 960), Ticks(480)))
            })
            .collect();
        accompany_foreground(
            &mut notes,
            &foreground,
            TimeSignature::default(),
            Role::Chords,
            None,
            &[],
            |_, _, length| length,
        );
        let expected: Vec<_> = [480, 2400, 4320, 6240]
            .into_iter()
            .flat_map(|start| [60, 64, 67].map(|pitch| (Ticks(start), pitch)))
            .collect();
        assert_eq!(
            notes.iter().map(|n| (n.start, n.pitch)).collect::<Vec<_>>(),
            expected
        );
    }

    #[test]
    fn an_answer_releases_at_the_next_incompatible_chord() {
        let foreground = vec![Note::new(72, Ticks::ZERO, Ticks(3000))];
        let mut notes = vec![Note::new(60, Ticks::ZERO, Ticks(3840))];
        accompany_foreground(
            &mut notes,
            &foreground,
            TimeSignature::default(),
            Role::Chords,
            None,
            &[Ticks(3840)],
            |at, _, length| length.min((Ticks(3360) - at).max_zero()),
        );
        let answer = notes.iter().find(|n| n.start == Ticks(3000)).unwrap();
        assert_eq!(answer.end(), Ticks(3360));
    }

    /// A foreground of eighth notes filling `bars` bars of 4/4.
    fn eighths(bars: i64) -> Vec<Note> {
        (0..bars * 8)
            .map(|i| Note::new(72, Ticks(i * 480), Ticks(480)))
            .collect()
    }

    /// `pitches` struck at `start` one after another, `step` apart, and released together.
    fn strum(pitches: &[u8], start: i64, step: i64, length: i64) -> Vec<Note> {
        pitches
            .iter()
            .enumerate()
            .map(|(index, pitch)| {
                let delay = index as i64 * step;
                Note::new(*pitch, Ticks(start + delay), Ticks(length - delay))
            })
            .collect()
    }

    /// An `answer_length` over a harmony of `before` until `change` and `after` from there on,
    /// each given as pitch classes.
    fn harmony(
        change: i64,
        before: &'static [u8],
        after: &'static [u8],
    ) -> impl Fn(Ticks, u8, Ticks) -> Ticks {
        move |at, pitch, length| {
            let fits = |classes: &[u8]| classes.contains(&(pitch % 12));
            match (at < Ticks(change), fits(before), fits(after)) {
                (true, true, true) | (false, _, true) => length,
                (true, true, false) => length.min(Ticks(change) - at),
                _ => Ticks::ZERO,
            }
        }
    }

    fn placed(notes: &[Note]) -> Vec<(i64, u8)> {
        notes.iter().map(|n| (n.start.raw(), n.pitch)).collect()
    }

    #[test]
    fn a_strummed_chord_is_thinned_and_kept_whole() {
        let chord = [55, 60, 64, 67];
        for step in [30, 60, 120, 240] {
            let mut notes: Vec<_> = (0..4)
                .flat_map(|beat| strum(&chord, beat * 960, step, 960))
                .collect();
            let expected: Vec<_> = [0, 1920]
                .into_iter()
                .flat_map(|start| placed(&strum(&chord, start, step, 960)))
                .collect();
            accompany_foreground(
                &mut notes,
                &eighths(1),
                TimeSignature::default(),
                Role::Chords,
                None,
                &[],
                |_, _, length| length,
            );
            assert_eq!(placed(&notes), expected, "strummed {step} ticks apart");
        }
    }

    #[test]
    fn a_strummed_chord_answers_with_all_its_notes() {
        let foreground: Vec<_> = eighths(1).into_iter().take(6).collect();
        for (step, squeezed) in [(60, 60), (240, 160)] {
            let chord = [55, 60, 64, 67];
            let mut notes = strum(&chord, 0, step, 1920);
            accompany_foreground(
                &mut notes,
                &foreground,
                TimeSignature::default(),
                Role::Chords,
                None,
                &[Ticks(3840)],
                |_, _, length| length,
            );
            let answer: Vec<_> = notes
                .into_iter()
                .filter(|n| n.start >= Ticks(2880))
                .collect();
            assert_eq!(placed(&answer), placed(&strum(&chord, 2880, squeezed, 960)));
            assert!(answer.iter().all(|n| n.end() == Ticks(3840)));
        }
    }

    #[test]
    fn close_strikes_are_not_mistaken_for_a_strum() {
        let count = |notes: &[Note], strummed| attacks_of(notes, strummed).len();
        // Two block chords a sixteenth apart, the second wholly above the first.
        let blocks = [strum(&[60, 64], 0, 0, 240), strum(&[65, 69], 240, 0, 240)].concat();
        assert_eq!(count(&blocks, true), 2);
        // Two strums whose gap is no wider than their own stagger.
        let strums = [
            strum(&[60, 64, 67], 0, 60, 240),
            strum(&[60, 64, 67], 240, 60, 240),
        ]
        .concat();
        assert_eq!(count(&strums, true), 2);
        // A strum may run down as well as up, and an arpeggio is never one.
        assert_eq!(count(&strum(&[67, 64, 60], 0, 120, 960), true), 1);
        assert_eq!(count(&strum(&[60, 64, 67], 0, 240, 960), false), 3);
    }

    #[test]
    fn a_chord_pushed_ahead_of_its_change_survives_thinning() {
        // C until the bar line and F after it.
        let answer_length = harmony(3840, &[0, 4, 7], &[5, 9, 0]);
        let comp = |last: &[u8]| {
            let mut notes: Vec<_> = (0..4)
                .flat_map(|beat| strum(&[60, 64, 67], beat * 960, 0, 480))
                .collect();
            notes.extend(strum(last, 3360, 0, 480));
            accompany_foreground(
                &mut notes,
                &eighths(2),
                TimeSignature::default(),
                Role::Chords,
                None,
                &[],
                &answer_length,
            );
            notes
        };
        let struck = |notes: &[Note], at: i64| {
            notes
                .iter()
                .filter(|n| n.start == Ticks(at))
                .map(|n| n.pitch)
                .collect::<Vec<_>>()
        };
        let pushed = comp(&[60, 65, 69]);
        assert_eq!(struck(&pushed, 3360), [60, 65, 69]);
        assert!(struck(&pushed, 2880).is_empty(), "nothing was thinned");
        // The outgoing chord struck in the same place anticipates nothing.
        assert!(struck(&comp(&[60, 64, 67]), 3360).is_empty());
    }

    /// `notes` accompanying `foreground` in 4/4 over one chord, with no breath to answer in.
    fn accompanied(notes: &[Note], foreground: &[Note], role: Role) -> Vec<Note> {
        let mut notes = notes.to_vec();
        accompany_foreground(
            &mut notes,
            foreground,
            TimeSignature::default(),
            role,
            None,
            &[],
            |_, _, length| length,
        );
        notes
    }

    #[test]
    fn a_chord_stays_under_a_held_foreground_note() {
        // One attack in the bar: nothing here is busy, and the rhythm is left alone.
        let comp: Vec<_> = (0..4)
            .flat_map(|beat| strum(&[60, 64, 67], beat * 960, 0, 960))
            .collect();
        for (held, expected) in [
            // Clear of the chord by a third or more.
            (72, [60, 64, 67]),
            (70, [60, 64, 67]),
            // A second over its top voice, a unison with it, and under it.
            (69, [55, 60, 64]),
            (67, [55, 60, 64]),
            (65, [52, 55, 60]),
            // Under the whole of it.
            (60, [48, 52, 55]),
        ] {
            let line = [Note::new(held, Ticks::ZERO, Ticks(3840))];
            let notes = accompanied(&comp, &line, Role::Chords);
            let whole: Vec<_> = (0..4)
                .flat_map(|beat| expected.map(|pitch| (beat * 960, pitch)))
                .collect();
            assert_eq!(placed(&notes), whole, "under {held}");
            assert!(notes.iter().all(|n| n.velocity == comp[0].velocity));
        }
    }

    #[test]
    fn a_driving_comp_leaves_the_register_and_keeps_every_strike() {
        // Sixteenths under a busy line, which thinning would have opened up.
        let comp: Vec<_> = (0..16)
            .flat_map(|step| strum(&[60, 64, 67], step * 240, 0, 240))
            .collect();
        let line: Vec<_> = (0..8)
            .map(|i| Note::new(67, Ticks(i * 480), Ticks(480)))
            .collect();
        let mut notes = comp.clone();
        avoid_foreground_register(&mut notes, &line, Role::Chords, None);
        let expected: Vec<_> = (0..16)
            .flat_map(|step| [55, 60, 64].map(|pitch| (step * 240, pitch)))
            .collect();
        assert_eq!(placed(&notes), expected);
        assert!(notes.iter().all(|note| note.length == Ticks(240)));

        // Nothing to avoid, or a part that is not this pass's to move.
        let untouched: [(&[Note], Role, Option<PerformanceStyle>); 3] = [
            (&[], Role::Chords, None),
            (&line, Role::Bass, None),
            (&line, Role::Chords, Some(PerformanceStyle::Ambient)),
        ];
        for (line, role, style) in untouched {
            let mut notes = comp.clone();
            avoid_foreground_register(&mut notes, line, role, style);
            assert_eq!(notes, comp, "{role:?}, {style:?}");
        }
    }

    #[test]
    fn a_voice_moves_only_while_the_foreground_sounds() {
        let comp: Vec<_> = (0..2)
            .flat_map(|half| strum(&[60, 64, 67], half * 1920, 0, 1920))
            .collect();
        // Held to the middle of the bar, where the second chord is struck.
        let line = [Note::new(67, Ticks::ZERO, Ticks(1920))];
        assert_eq!(
            placed(&accompanied(&comp, &line, Role::Chords)),
            [
                (0, 55),
                (0, 60),
                (0, 64),
                (1920, 60),
                (1920, 64),
                (1920, 67)
            ]
        );
        // And a chord struck before the line enters is in its way from then on.
        let late = [Note::new(67, Ticks(2880), Ticks(960))];
        assert_eq!(
            placed(&accompanied(&comp, &late, Role::Chords)),
            [
                (0, 60),
                (0, 64),
                (0, 67),
                (1920, 55),
                (1920, 60),
                (1920, 64)
            ]
        );
    }

    #[test]
    fn a_voice_with_nowhere_to_go_is_played_softer() {
        let softened = |chord: &[u8], held: u8| -> Vec<(u8, bool)> {
            let comp = strum(chord, 0, 0, 3840);
            let line = [Note::new(held, Ticks::ZERO, Ticks(3840))];
            accompanied(&comp, &line, Role::Chords)
                .iter()
                .map(|note| (note.pitch, note.velocity < comp[0].velocity))
                .collect()
        };
        // The octave below is already struck.
        assert_eq!(
            softened(&[60, 64, 72], 72),
            [(60, false), (64, false), (72, true)]
        );
        // The octave below is where the bass is.
        assert_eq!(softened(&[52, 55], 55), [(52, false), (55, true)]);
        // Below C3 altogether, under a line that is lower still.
        assert_eq!(softened(&[50], 48), [(50, true)]);
    }

    #[test]
    fn an_arpeggio_stays_under_a_held_foreground_note_without_stuttering() {
        let run = |pitches: &[u8]| -> Vec<Note> {
            (0i64..)
                .zip(pitches)
                .map(|(i, pitch)| Note::new(*pitch, Ticks(i * 480), Ticks(480)))
                .collect()
        };
        let line = [Note::new(72, Ticks::ZERO, Ticks(3840))];
        let pitches = |notes: &[Note]| notes.iter().map(|n| n.pitch).collect::<Vec<_>>();
        let turned = accompanied(&run(&[60, 64, 67, 71, 67, 64]), &line, Role::Arp);
        assert_eq!(pitches(&turned), [60, 64, 67, 59, 67, 64]);
        // Down an octave the top note would be the one that follows it.
        let climbing = run(&[60, 64, 67, 72, 60, 64, 67, 72]);
        let kept = accompanied(&climbing, &line, Role::Arp);
        assert_eq!(pitches(&kept)[..4], [60, 64, 67, 72]);
        assert!(kept[3].velocity < climbing[3].velocity);
    }

    #[test]
    fn a_thinned_arpeggio_stays_connected_and_keeps_moving() {
        let mut notes: Vec<_> = (0..16)
            .map(|i| {
                let pitch = [60, 64, 67, 72][i as usize % 4];
                Note::new(pitch, Ticks(i * 240), Ticks(240))
            })
            .collect();
        accompany_foreground(
            &mut notes,
            &eighths(1),
            TimeSignature::default(),
            Role::Arp,
            None,
            &[],
            |_, _, length| length,
        );
        assert_eq!(
            placed(&notes),
            [(0, 60), (960, 64), (1920, 60), (2880, 64)],
            "one note a beat, and not the same one"
        );
        assert!(notes.iter().all(|n| n.length == Ticks(960)));
    }

    #[test]
    fn a_thinned_arpeggio_changes_with_the_chord_inside_a_beat() {
        // C, then F from the middle of the second beat.
        let answer_length = harmony(1440, &[0, 4, 7], &[5, 9, 0]);
        let pitches = [60, 64, 67, 64, 60, 64, 65, 69, 65, 69, 72, 69];
        let mut notes: Vec<_> = (0i64..)
            .zip(pitches)
            .map(|(i, pitch)| Note::new(pitch, Ticks(i * 240), Ticks(240)))
            .collect();
        accompany_foreground(
            &mut notes,
            &eighths(1),
            TimeSignature::default(),
            Role::Arp,
            None,
            &[],
            &answer_length,
        );
        assert_eq!(placed(&notes), [(0, 60), (960, 64), (1440, 65), (1920, 69)]);
        for pair in notes.windows(2) {
            assert_eq!(pair[0].end(), pair[1].start);
        }
        for note in &notes {
            assert_eq!(
                answer_length(note.start, note.pitch, note.length),
                note.length,
                "a held note ran into a chord it is not in"
            );
        }
        assert_eq!(notes.last().unwrap().end(), Ticks(2880));
    }
}
