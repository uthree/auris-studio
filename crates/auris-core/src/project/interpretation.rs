//! Score-reading performance: stages that decide how to play a note from the notes around it.
//!
//! The wander stages are random and the phrase arch is a fixed shape; neither listens to the
//! line. These three do, and are deterministic for it — the same text always plays the same
//! way, so freezing them writes nothing a seed would have to name.
//!
//! * `contour` shapes dynamics from the melody: higher notes and longer notes carry more
//!   weight, and each phrase's last attack arrives a little late and a little softer.
//! * `voicing` balances a chord: the top voice sings, inner voices recede, and the top note
//!   sounds a few milliseconds ahead of the rest.
//! * `articulate` reads each written-legato connection: steps overlap, leaps breathe and a
//!   repeated key is lifted before it is struck again.
//! * `pedal` holds a sustain pedal through each harmony and changes it where the harmony
//!   changes, the harmony being what the clip itself plays. It does so twice over: it carries
//!   each release on to the change, which every instrument hears, and `pedal_points` writes the
//!   pedal itself as controller 64, which an instrument with dampers hears as dampers lifted
//!   from every string, not only from the keys that were played.
//!
//! The rules are the KTH rule system's high-loud, duration-contrast and final-ritard rules and
//! piano melody lead. The level and lift constants are measured on MAESTRO's piano performances
//! (`tools/eval/performance_stats.py`, `docs/evaluation.md`), sized so that an amount between
//! 0.5 and 0.7 plays what the pianists did; the timing constants are still the literature's
//! sizes.

use super::performance::{chords, milliseconds};
use super::{CurvePoint, Note, PerformanceContext};
use crate::Ticks;
use serde::{Deserialize, Serialize};

/// Longest time the harmonic pedal holds past a written release: one whole note.
const PEDAL_MAX_TICKS: i64 = 4 * crate::time::TICKS_PER_QUARTER;

/// Deterministic score-reading performance: melodic contour, chord voicing, contextual
/// articulation and pitch-register balance, evaluated in that order
/// (articulation -> contour -> voicing -> register).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Interpretation {
    /// Melodic contour strength, in 0..=1: higher and longer notes carry more weight, and each
    /// phrase's last attack arrives a little late and softer.
    pub contour: f32,
    /// Chord voicing strength, in 0..=1: the top voice leads slightly and inner/bass voices recede.
    pub voicing: f32,
    /// Contextual articulation strength, in 0..=1: steps overlap, leaps breathe, repeated keys lift.
    pub articulate: f32,
    /// Pitch-register velocity tilt, in -1..=1: positive plays higher pitches stronger and lower
    /// pitches softer relative to the clip's median pitch; negative emphasizes lower pitches.
    pub register: f32,
}

impl Interpretation {
    /// Whether any score-reading stage is active.
    pub fn is_active(&self) -> bool {
        self.contour > 0.0 || self.voicing > 0.0 || self.articulate > 0.0 || self.register != 0.0
    }

    /// Applies articulation, contour, voicing and register balance in canonical order.
    pub(super) fn apply(&self, notes: &mut [Note], context: PerformanceContext<'_>) {
        if self.articulate > 0.0 {
            articulate(notes, self.articulate, context);
        }
        if self.contour > 0.0 {
            contour(notes, self.contour, context);
        }
        if self.voicing > 0.0 {
            voicing(notes, self.voicing, context);
        }
        if self.register != 0.0 {
            register(notes, self.register);
        }
    }
}

/// Exponential velocity slope per octave relative to the clip's median pitch, at full register tilt.
///
/// At +1.0, notes an octave above the median play about 27% stronger (`e^0.24`) and an octave
/// below about 21% softer (`e^-0.24`), clamped to two octaves either side so extreme registers
/// remain audible and distinct.
const REGISTER_LOG_SLOPE_PER_OCTAVE: f32 = 0.24;
/// Furthest distance from the median pitch read by [`register`], in octaves.
const REGISTER_MAX_OCTAVES: f32 = 2.0;

/// Velocity gained per octave above the phrase's mean top pitch, at full contour.
///
/// Pianists play a melody about 12% louder an octave up, which this reaches at 0.62.
const HIGH_LOUD_PER_OCTAVE: f32 = 0.20;
/// The furthest a note's pitch is read from its phrase's mean, in octaves.
const HIGH_LOUD_MAX_OCTAVES: f32 = 1.5;
/// Velocity gained per doubling of an inter-onset interval against the phrase median.
///
/// About 2% in MAESTRO, reached at 0.63.
const DURATION_CONTRAST: f32 = 0.03;
/// How much softer a phrase's last attack is, at full contour.
///
/// Measured with pitch fitted beside it, since a phrase often ends low: about 4%, reached at
/// 0.61. The plain ratio of the last attack to the rest (0.90) counts the low ending twice.
const FINAL_SOFTEN: f32 = 0.07;
/// How late a phrase's last attack is, as a fraction of the interval before it.
const FINAL_DELAY_FRACTION: f32 = 0.10;
/// The cap on that delay, in milliseconds, so a long final interval does not stall.
const FINAL_DELAY_MAX_MS: f32 = 40.0;

/// How much softer inner chord voices are than the top voice, at full voicing.
const INNER_SOFTEN: f32 = 0.25;
/// How much softer the lowest chord voice is than the top voice, at full voicing.
///
/// Pianists play it about 14% under the top over every chord of two pitches or more (0.48),
/// and 19% in chords of three or more — softer than the inner voices.
const BASS_SOFTEN: f32 = 0.30;
/// How far the top voice sounds ahead of its chord, in milliseconds, at full voicing.
const MELODY_LEAD_MS: f32 = 15.0;

/// How close to the next attack a release must be to read as written legato.
const LEGATO_TOLERANCE: Ticks = Ticks(crate::time::TICKS_PER_QUARTER / 8);
/// The largest top-voice interval, in semitones, played as an overlapping step.
const STEP_SEMITONES: u8 = 2;
/// The smallest top-voice interval, in semitones, played with a breath before it.
const LEAP_SEMITONES: u8 = 5;
/// How far a step overlaps into the next note, in milliseconds, at full articulation.
const STEP_OVERLAP_MS: f32 = 25.0;
/// The silence left before a leap, in milliseconds, at full articulation.
const LEAP_GAP_MS: f32 = 30.0;
/// The silence left before the same key is struck again, in milliseconds, at full articulation.
///
/// A pianist's lift grows with the interval (about two thirds of it), so the median lift is the
/// touch of detached repeats. Only written-legato repeats are lifted here, matched to the most
/// legato quarter of each pianist's lifts, 86 ms, at 0.61; half the written note always stays.
const REPEAT_GAP_MS: f32 = 140.0;

/// How long after a pedal change the dampers fall on what the old pedal held, in milliseconds.
/// The change is a legato pedal: lifted as the new harmony is struck, so the two touch.
const PEDAL_LIFT_MS: f32 = 30.0;

/// Groups of chord indices (into `groups`) that form one phrase: attacks separated by no more
/// than a quarter note of silence, the split the phrase arch uses.
fn phrases(notes: &[Note], groups: &[Vec<usize>]) -> Vec<std::ops::Range<usize>> {
    let group_end = |g: &Vec<usize>| g.iter().map(|&i| notes[i].end()).max();
    let mut out = Vec::new();
    let mut first = 0;
    while first < groups.len() {
        let mut end = group_end(&groups[first]).unwrap_or(notes[groups[first][0]].start);
        let mut last = first + 1;
        while last < groups.len() && notes[groups[last][0]].start <= end + Ticks::QUARTER {
            end = end.max(group_end(&groups[last]).unwrap_or(end));
            last += 1;
        }
        out.push(first..last);
        first = last;
    }
    out
}

fn top(notes: &[Note], group: &[usize]) -> u8 {
    group.iter().map(|&i| notes[i].pitch).max().unwrap_or(0)
}

/// Shapes each phrase's dynamics and its final attack from the written line.
pub(super) fn contour(notes: &mut [Note], amount: f32, context: PerformanceContext<'_>) {
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 {
        return;
    }
    let groups = chords(notes);
    for phrase in phrases(notes, &groups) {
        let groups = &groups[phrase];
        if groups.len() < 2 {
            continue;
        }
        let starts: Vec<_> = groups.iter().map(|g| notes[g[0]].start).collect();
        let tops: Vec<_> = groups.iter().map(|g| f32::from(top(notes, g))).collect();
        let mean = tops.iter().sum::<f32>() / tops.len() as f32;
        let intervals: Vec<_> = starts.windows(2).map(|w| (w[1] - w[0]).raw()).collect();
        let mut sorted = intervals.clone();
        sorted.sort_unstable();
        let median = sorted[sorted.len() / 2].max(1) as f32;
        let last = groups.len() - 1;
        for (g, group) in groups.iter().enumerate() {
            let octaves =
                ((tops[g] - mean) / 12.0).clamp(-HIGH_LOUD_MAX_OCTAVES, HIGH_LOUD_MAX_OCTAVES);
            let mut weight = HIGH_LOUD_PER_OCTAVE * octaves;
            if g < last {
                let ratio = (intervals[g].max(1) as f32 / median)
                    .log2()
                    .clamp(-1.0, 1.0);
                weight += DURATION_CONTRAST * ratio;
            }
            let mut factor = 1.0 + amount * weight;
            if g == last {
                factor *= 1.0 - amount * FINAL_SOFTEN;
            }
            for &i in group {
                notes[i].velocity = (notes[i].velocity * factor).clamp(0.0, 1.0);
            }
        }
        // The last attack arrives late; its release stays where it was written.
        let before = intervals[last - 1] as f32;
        let wanted = (before * FINAL_DELAY_FRACTION * amount)
            .min(milliseconds(FINAL_DELAY_MAX_MS * amount, context.bpm).raw() as f32);
        let delay = Ticks(wanted.round() as i64);
        if delay > Ticks::ZERO {
            for &i in &groups[last] {
                let shift = delay.min(notes[i].length - Ticks(1)).max_zero();
                notes[i].start += shift;
                notes[i].length -= shift;
            }
        }
    }
}

/// Brings out each chord's top voice by level and by a melody lead.
pub(super) fn voicing(notes: &mut [Note], amount: f32, context: PerformanceContext<'_>) {
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 {
        return;
    }
    let lead = milliseconds(MELODY_LEAD_MS * amount, context.bpm);
    // Where each note's key was last released before it, so a lead never reaches back into
    // the previous strike of the same key (its NoteOff would silence the early one).
    let mut order: Vec<_> = (0..notes.len()).collect();
    order.sort_by_key(|&i| (notes[i].pitch, notes[i].start));
    let mut released = vec![None; notes.len()];
    for pair in order.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if notes[a].pitch == notes[b].pitch && notes[a].start < notes[b].start {
            released[b] = Some(notes[a].end());
        }
    }
    for group in chords(notes) {
        let high = top(notes, &group);
        let low = group.iter().map(|&i| notes[i].pitch).min().unwrap_or(high);
        if high == low {
            continue;
        }
        for &i in &group {
            let pitch = notes[i].pitch;
            if pitch == high {
                let floor = released[i].unwrap_or(Ticks::ZERO).max(Ticks::ZERO);
                let shift = lead.min(notes[i].start - floor).max_zero();
                notes[i].start -= shift;
                notes[i].length += shift;
            } else {
                let soften = if pitch == low {
                    BASS_SOFTEN
                } else {
                    INNER_SOFTEN
                };
                notes[i].velocity *= 1.0 - amount * soften;
            }
        }
    }
}

/// Tilts every note's velocity smoothly by its pitch relative to the clip's median pitch.
///
/// Unlike [`voicing`], this acts on single notes, broken chords, arpeggios and independent hands
/// alike: positive values bring higher pitches forward and keep lower accompaniment lighter;
/// negative values emphasize lower pitches.
pub(super) fn register(notes: &mut [Note], amount: f32) {
    let amount = amount.clamp(-1.0, 1.0);
    if amount == 0.0 || notes.len() < 2 {
        return;
    }
    let mut pitches: Vec<u8> = notes.iter().map(|n| n.pitch).collect();
    pitches.sort_unstable();
    if pitches[0] == *pitches.last().unwrap() {
        return;
    }
    let mid = pitches.len() / 2;
    let pivot = if pitches.len().is_multiple_of(2) {
        (f32::from(pitches[mid - 1]) + f32::from(pitches[mid])) * 0.5
    } else {
        f32::from(pitches[mid])
    };
    for note in notes {
        let octaves = ((f32::from(note.pitch) - pivot) / 12.0)
            .clamp(-REGISTER_MAX_OCTAVES, REGISTER_MAX_OCTAVES);
        let factor = (octaves * amount * REGISTER_LOG_SLOPE_PER_OCTAVE).exp();
        note.velocity = (note.velocity * factor).clamp(0.0, 1.0);
    }
}

/// Plays each written-legato connection by what it connects to.
pub(super) fn articulate(notes: &mut [Note], amount: f32, context: PerformanceContext<'_>) {
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 {
        return;
    }
    let overlap = milliseconds(STEP_OVERLAP_MS * amount, context.bpm);
    let leap_gap = milliseconds(LEAP_GAP_MS * amount, context.bpm);
    let repeat_gap = milliseconds(REPEAT_GAP_MS * amount, context.bpm);
    // The next strike of each note's key, which an overlap may never reach.
    let mut order: Vec<_> = (0..notes.len()).collect();
    order.sort_by_key(|&i| (notes[i].pitch, notes[i].start));
    let mut next_strike = vec![None; notes.len()];
    for pair in order.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if notes[a].pitch == notes[b].pitch && notes[a].start < notes[b].start {
            next_strike[a] = Some(notes[b].start);
        }
    }
    let groups = chords(notes);
    let mut ends = Vec::new();
    for pair in groups.windows(2) {
        let (here, next) = (&pair[0], &pair[1]);
        let next_start = notes[next[0]].start;
        let interval = top(notes, here).abs_diff(top(notes, next));
        for &i in here {
            let note = &notes[i];
            let end = note.end();
            if end > next_start || end + LEGATO_TOLERANCE < next_start {
                continue;
            }
            let shortest = Ticks((note.length.raw() / 2).max(1));
            let repeated = next.iter().any(|&j| notes[j].pitch == note.pitch);
            let wanted = if repeated {
                (next_start - repeat_gap).max(note.start + shortest)
            } else if interval <= STEP_SEMITONES {
                let mut end = next_start + overlap;
                if let Some(strike) = next_strike[i] {
                    end = end.min(strike);
                }
                end.min(context.length)
            } else if interval >= LEAP_SEMITONES {
                (next_start - leap_gap).max(note.start + shortest)
            } else {
                next_start
            };
            ends.push((i, wanted));
        }
    }
    for (i, end) in ends {
        if end > notes[i].start {
            notes[i].length = end - notes[i].start;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::SignatureMap;

    fn n(pitch: u8, start: i64, length: i64) -> Note {
        Note {
            velocity: 0.5,
            ..Note::new(pitch, Ticks(start), Ticks(length))
        }
    }

    fn with(signatures: &SignatureMap) -> PerformanceContext<'_> {
        PerformanceContext {
            bpm: 120.0,
            pass: 0,
            start: Ticks::ZERO,
            length: Ticks(3840 * 4),
            signatures,
            dynamics: &[],
            harmony: None,
        }
    }

    // At 120 BPM one millisecond is 1.92 ticks.

    #[test]
    fn contour_weights_high_and_long_notes_and_eases_into_the_phrase_end() {
        let signatures = SignatureMap::default();
        // Four eighths rising, a quarter at the top, then the last note.
        let mut notes = vec![
            n(60, 0, 480),
            n(62, 480, 480),
            n(64, 960, 480),
            n(72, 1440, 960),
            n(67, 2400, 960),
        ];
        contour(&mut notes, 1.0, with(&signatures));
        let v: Vec<_> = notes.iter().map(|n| n.velocity).collect();
        // Mean top pitch 65: middle C sits five semitones under it, the top C seven over.
        assert!(
            (v[0] - 0.5 * (1.0 - 0.20 * 5.0 / 12.0)).abs() < 1e-4,
            "{v:?}"
        );
        // The quarter at the top is both high and twice the median interval long.
        assert!(
            (v[3] - 0.5 * (1.0 + 0.20 * 7.0 / 12.0 + 0.03)).abs() < 1e-4,
            "{v:?}"
        );
        // The last note: slightly above the mean, then 7 % softer.
        assert!(
            (v[4] - 0.5 * (1.0 + 0.20 * 2.0 / 12.0) * 0.93).abs() < 1e-4,
            "{v:?}"
        );
        // Arrives late by 10 % of the 960-tick interval before it, capped at 40 ms = 77 ticks,
        // and still releases where it was written.
        assert_eq!(notes[4].start, Ticks(2400 + 77));
        assert_eq!(notes[4].end(), Ticks(3360));
        assert_eq!(notes[0].start, Ticks::ZERO);
    }

    #[test]
    fn contour_reads_each_phrase_on_its_own_and_does_nothing_at_zero() {
        let signatures = SignatureMap::default();
        let written = vec![
            n(60, 0, 480),
            n(72, 480, 480),
            n(48, 3840, 480),
            n(50, 4320, 480),
        ];
        let mut notes = written.clone();
        contour(&mut notes, 0.0, with(&signatures));
        assert_eq!(notes, written);
        contour(&mut notes, 1.0, with(&signatures));
        // The low second phrase is judged against its own mean, not the first phrase's.
        assert!(notes[3].velocity < 0.5 && notes[2].velocity < notes[3].velocity / 0.93);
        assert!(notes[2].velocity > 0.45, "{:?}", notes[2]);
    }

    #[test]
    fn voicing_softens_the_inner_and_bass_voices_and_leads_with_the_top() {
        let signatures = SignatureMap::default();
        let mut notes = vec![
            n(48, 960, 960),
            n(64, 960, 960),
            n(67, 960, 960),
            n(72, 960, 960),
        ];
        voicing(&mut notes, 1.0, with(&signatures));
        assert!((notes[0].velocity - 0.35).abs() < 1e-6);
        assert!((notes[1].velocity - 0.375).abs() < 1e-6);
        assert!((notes[2].velocity - 0.375).abs() < 1e-6);
        assert_eq!(notes[3].velocity, 0.5);
        // 15 ms ahead, released with the chord.
        assert_eq!(notes[3].start, Ticks(960 - 29));
        assert_eq!(notes[3].end(), Ticks(1920));
        assert_eq!(notes[0].start, Ticks(960));
    }

    #[test]
    fn a_melody_lead_never_reaches_back_into_the_same_key() {
        let signatures = SignatureMap::default();
        // The top C is struck again 10 ticks after its previous release.
        let mut notes = vec![
            n(72, 0, 950),
            n(72, 960, 480),
            n(60, 960, 480),
            n(60, 0, 960),
        ];
        voicing(&mut notes, 1.0, with(&signatures));
        assert_eq!(notes[1].start, Ticks(950));
        assert_eq!(notes[0].start, Ticks::ZERO);
    }

    #[test]
    fn single_lines_are_left_to_contour_by_voicing() {
        let signatures = SignatureMap::default();
        let written = vec![n(60, 0, 480), n(62, 480, 480)];
        let mut notes = written.clone();
        voicing(&mut notes, 1.0, with(&signatures));
        assert_eq!(notes, written);
    }

    #[test]
    fn articulation_overlaps_steps_breathes_before_leaps_and_lifts_repeats() {
        let signatures = SignatureMap::default();
        // At half articulation, where the dial starts.
        let mut notes = vec![
            n(60, 0, 480),    // step up to D: overlaps 12.5 ms = 24 ticks
            n(62, 480, 480),  // leap up to A: leaves 15 ms = 29 ticks
            n(69, 960, 480),  // repeated A: lifts 70 ms = 134 ticks
            n(69, 1440, 480), // third down to F#: as written
            n(66, 1920, 240), // detached: left alone
            n(64, 2400, 480), // last note: nothing follows
        ];
        articulate(&mut notes, 0.5, with(&signatures));
        let ends: Vec<_> = notes.iter().map(|n| n.end().raw()).collect();
        assert_eq!(ends, vec![504, 931, 1306, 1920, 2160, 2880]);
        assert!(
            notes
                .iter()
                .zip([0, 480, 960, 1440, 1920, 2400])
                .all(|(n, s)| n.start.raw() == s)
        );
    }

    #[test]
    fn an_overlap_stops_at_the_next_strike_of_its_key_and_at_the_clip_end() {
        let signatures = SignatureMap::default();
        let context = PerformanceContext {
            length: Ticks(500),
            ..with(&signatures)
        };
        let mut notes = vec![n(60, 0, 480), n(62, 480, 480)];
        articulate(&mut notes, 1.0, context);
        assert_eq!(notes[0].end(), Ticks(500));
        // A step whose own key returns 20 ticks after the next attack.
        let mut notes = vec![n(60, 0, 480), n(62, 480, 20), n(60, 500, 480)];
        articulate(&mut notes, 1.0, with(&signatures));
        assert_eq!(notes[0].end(), Ticks(500));
    }

    #[test]
    fn a_repeat_lift_keeps_at_least_half_the_written_note() {
        let signatures = SignatureMap::default();
        let mut notes = vec![n(60, 0, 60), n(60, 60, 60)];
        articulate(&mut notes, 1.0, with(&signatures));
        assert_eq!(notes[0].length, Ticks(30));
    }
}

/// The bit set of pitch classes among `group`'s notes.
fn classes(notes: &[Note], group: &[usize]) -> u16 {
    group
        .iter()
        .fold(0, |set, &i| set | 1 << (notes[i].pitch % 12))
}

/// Where the pedal changes: the index of each chord group that begins a new pedal.
///
/// The harmony is read from what the clip plays, so a clip needs no chord track to be pedalled
/// and an imported performance is pedalled from its own notes. A pedal holds a bass and the
/// pitch classes its chords have struck; a chord bringing a class the pedal does not hold, or a
/// different bass, changes it, and so does any note under the bass. A single note above the bass
/// never does — that is a melody over the harmony, which a pedal is meant to blur.
fn pedal_changes(notes: &[Note], groups: &[Vec<usize>]) -> Vec<usize> {
    let mut changes = Vec::new();
    let mut bass = u8::MAX;
    let mut held = 0_u16;
    for (g, group) in groups.iter().enumerate() {
        let low = group.iter().map(|&i| notes[i].pitch).min().unwrap_or(0);
        let struck = classes(notes, group);
        let change = g == 0
            || low < bass
            || (group.len() >= 2 && (low % 12 != bass % 12 || struck & !held != 0));
        if change {
            changes.push(g);
            bass = low;
            held = if group.len() >= 2 {
                struck
            } else {
                1 << (low % 12)
            };
        } else if group.len() >= 2 {
            held |= struck;
        }
    }
    changes
}

/// Holds every note on to the next pedal change, the way a pianist pedals through a harmony.
///
/// A note stops where the same key is struck again, no later than a whole note past its own
/// release, and at the content window's end. `amount` is how much of the way to the change the
/// release is carried, so a half pedal blurs half as far; notes already held across the change
/// are left alone.
pub(super) fn pedal(notes: &mut [Note], amount: f32, context: PerformanceContext<'_>) {
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 {
        return;
    }
    let lift = milliseconds(PEDAL_LIFT_MS, context.bpm);
    let mut order: Vec<_> = (0..notes.len()).collect();
    order.sort_by_key(|&i| (notes[i].pitch, notes[i].start));
    let mut next_strike = vec![None; notes.len()];
    for pair in order.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if notes[a].pitch == notes[b].pitch && notes[a].start < notes[b].start {
            next_strike[a] = Some(notes[b].start);
        }
    }
    let groups = chords(notes);
    let changes = pedal_changes(notes, &groups);
    let mut ends = Vec::new();
    for (k, &first) in changes.iter().enumerate() {
        let next = changes.get(k + 1).copied();
        let release = next.map_or(context.length, |next| notes[groups[next][0]].start + lift);
        for group in &groups[first..next.unwrap_or(groups.len())] {
            for &i in group {
                let end = notes[i].end();
                let mut target = release
                    .min(end + Ticks(PEDAL_MAX_TICKS))
                    .min(context.length);
                if let Some(strike) = next_strike[i] {
                    target = target.min(strike);
                }
                if target > end {
                    let carried = ((target - end).raw() as f32 * amount).round() as i64;
                    ends.push((i, end + Ticks(carried)));
                }
            }
        }
    }
    for (i, end) in ends {
        notes[i].length = end - notes[i].start;
    }
}

/// The sustain pedal the pedal stage plays, as controller 64 over `span`, read from `notes` as
/// that stage sees them.
///
/// It goes down as the first harmony sounds and is changed as a legato pedal: up when the old
/// harmony's notes are let go, the same moment `pedal` ends them, and down again once their
/// dampers have fallen. `amount` is how far down it goes, so a half-pedalled clip is half
/// pedalled on an instrument that reads the depth.
pub(super) fn pedal_points(notes: &[Note], amount: f32, bpm: f64, span: Ticks) -> Vec<CurvePoint> {
    let amount = amount.clamp(0.0, 1.0);
    let mut points = vec![CurvePoint {
        at: Ticks::ZERO,
        value: 0.0,
    }];
    if amount <= 0.0 || notes.is_empty() {
        return points;
    }
    let lift = milliseconds(PEDAL_LIFT_MS, bpm);
    let groups = chords(notes);
    let mut steps = Vec::new();
    for (k, g) in pedal_changes(notes, &groups).into_iter().enumerate() {
        let at = notes[groups[g][0]].start + lift;
        if k == 0 {
            steps.push((at, amount));
        } else {
            steps.extend([(at, 0.0), (at + lift, amount)]);
        }
    }
    // And up for good where `pedal` lets the last notes go: a whole note past the last release.
    if let Some(last) = notes.iter().map(Note::end).max() {
        let up = last + Ticks(PEDAL_MAX_TICKS);
        if steps.last().is_some_and(|(at, _)| *at < up) {
            steps.push((up, 0.0));
        }
    }
    let mut now = 0.0;
    for (at, value) in steps {
        let last = points.last().map_or(Ticks::ZERO, |point| point.at);
        if at >= span {
            break;
        }
        if at <= last {
            // Two changes closer than the pedal can move: the later stands.
            if let Some(point) = points.last_mut() {
                point.value = value;
            }
        } else {
            if at - Ticks(1) > last {
                points.push(CurvePoint {
                    at: at - Ticks(1),
                    value: now,
                });
            }
            points.push(CurvePoint { at, value });
        }
        now = value;
    }
    if points.last().is_some_and(|point| point.at < span) {
        points.push(CurvePoint {
            at: span,
            value: now,
        });
    }
    points
}

#[cfg(test)]
mod pedal_tests {
    use super::*;
    use crate::time::SignatureMap;

    fn n(pitch: u8, start: i64, length: i64) -> Note {
        Note::new(pitch, Ticks(start), Ticks(length))
    }

    fn with(signatures: &SignatureMap) -> PerformanceContext<'_> {
        PerformanceContext {
            bpm: 120.0,
            pass: 0,
            start: Ticks::ZERO,
            length: Ticks(3840 * 4),
            signatures,
            dynamics: &[],
            harmony: None,
        }
    }

    #[test]
    fn the_pedal_holds_through_a_harmony_and_changes_with_it() {
        let signatures = SignatureMap::default();
        // A C major chord, a melody passing tone and a return to C, then F major.
        let mut notes = vec![
            n(48, 0, 480),
            n(64, 0, 480),
            n(67, 0, 480),
            n(74, 960, 480), // D above the bass: a melody note, held in the pedal
            n(72, 1920, 480),
            n(53, 3840, 480), // F in the bass: a change
            n(69, 3840, 480),
            n(72, 3840, 480),
        ];
        pedal(&mut notes, 1.0, with(&signatures));
        // Everything in the C pedal rings until 30 ms (58 ticks) after the F chord, except the
        // top C, whose key the F chord strikes again.
        for note in &notes[..4] {
            assert_eq!(note.end(), Ticks(3840 + 58), "{note:?}");
        }
        assert_eq!(notes[4].end(), Ticks(3840));
        // The last pedal holds a whole note past each release, inside the clip.
        assert_eq!(notes[5].end(), Ticks(4320 + 3840));
        assert!(notes.iter().all(|note| note.start.raw() % 480 == 0));
    }

    #[test]
    fn the_pedal_is_written_down_through_a_harmony_and_changed_with_it() {
        let notes = vec![
            n(48, 0, 480),
            n(64, 0, 480),
            n(67, 0, 480),
            n(74, 960, 480),
            n(72, 1920, 480),
            n(53, 3840, 480),
            n(69, 3840, 480),
            n(72, 3840, 480),
        ];
        let points = pedal_points(&notes, 1.0, 120.0, Ticks(3840 * 4));
        let at = |tick: i64| super::super::curve_at(&points, Ticks(tick));
        // Down 30 ms (58 ticks) after the C chord, through the melody note.
        assert_eq!(at(0), 0.0);
        assert_eq!(at(58), 1.0);
        assert_eq!(at(1920), 1.0);
        // Up as the C pedal's notes are let go, 58 ticks after the F chord, and down again
        // once their dampers have fallen.
        assert_eq!(at(3840 + 57), 1.0);
        assert_eq!(at(3840 + 58), 0.0);
        assert_eq!(at(3840 + 115), 0.0);
        assert_eq!(at(3840 + 116), 1.0);
        // Up for good a whole note past the last release, as the notes end.
        assert_eq!(at(4320 + 3840 - 1), 1.0);
        assert_eq!(at(4320 + 3840), 0.0);
        assert!(points.windows(2).all(|pair| pair[0].at < pair[1].at));
        // Half a pedal is half way down.
        let half = pedal_points(&notes, 0.5, 120.0, Ticks(3840 * 4));
        assert_eq!(super::super::curve_at(&half, Ticks(1920)), 0.5);
    }

    #[test]
    fn a_chord_with_a_new_class_changes_the_pedal_and_repeats_are_damped() {
        let signatures = SignatureMap::default();
        let mut notes = vec![
            n(48, 0, 240),
            n(64, 0, 240),
            n(48, 960, 240), // same bass, same classes: no change, but the keys return
            n(64, 960, 240),
            n(48, 1920, 240), // same bass, a new class (A): a change
            n(69, 1920, 240),
        ];
        pedal(&mut notes, 1.0, with(&signatures));
        // The first chord's keys are struck again at 960, so they stop there.
        assert_eq!(notes[0].end(), Ticks(960));
        assert_eq!(notes[1].end(), Ticks(960));
        assert_eq!(notes[2].end(), Ticks(1920));
        assert_eq!(notes[3].end(), Ticks(1920 + 58));
    }

    #[test]
    fn a_half_pedal_carries_half_the_way_and_zero_is_as_written() {
        let signatures = SignatureMap::default();
        let written = vec![
            n(48, 0, 480),
            n(55, 0, 480),
            n(50, 1920, 480),
            n(57, 1920, 480),
        ];
        let mut notes = written.clone();
        pedal(&mut notes, 0.0, with(&signatures));
        assert_eq!(notes, written);
        pedal(&mut notes, 0.5, with(&signatures));
        // Half of the 1440 + 58 ticks between the release and the lift, rounded.
        assert_eq!(notes[0].end(), Ticks(480 + 749));
    }

    #[test]
    fn register_tilts_velocity_across_non_simultaneous_pitches_around_clip_median() {
        let note_half = |pitch, start| Note {
            velocity: 0.5,
            ..n(pitch, start, 480)
        };
        let mut notes = vec![
            note_half(48, 0),   // C3 (-1 oct from median C4)
            note_half(60, 480), // C4 (median)
            note_half(72, 960), // C5 (+1 oct from median C4)
        ];
        register(&mut notes, 1.0);
        assert!(notes[2].velocity > 0.60 && notes[2].velocity < 0.66);
        assert!((notes[1].velocity - 0.5).abs() < 1e-5);
        assert!(notes[0].velocity > 0.37 && notes[0].velocity < 0.42);
        // Negative register tilts the opposite direction (lower stronger, higher softer).
        let mut bass_heavy = vec![note_half(48, 0), note_half(60, 480), note_half(72, 960)];
        register(&mut bass_heavy, -1.0);
        assert!(bass_heavy[0].velocity > bass_heavy[1].velocity);
        assert!(bass_heavy[1].velocity > bass_heavy[2].velocity);
        // Zero and single-pitch clips are exact no-ops.
        let flat = vec![note_half(60, 0), note_half(60, 480)];
        let mut unchanged = flat.clone();
        register(&mut unchanged, 1.0);
        assert_eq!(unchanged, flat);
    }
}
