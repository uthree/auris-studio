//! The tune.
//!
//! One figure per part and section — a bar that calls and the bar that answers it — stated
//! before its continuation and answer, which is what leaves a section with something an ear
//! can hold on to. The motif, the way it is varied and the two scale walks it is stated through
//! are all here because nothing else in the band writes one: this is the only part whose notes
//! are a shape rather than a harmony.
//!
//! That is also why it is the hard part. Every other writer is told what to play by the chord
//! under it; this one is only told where to hang. What the rules below are, where their numbers
//! come from and what the line measured like before they existed is [`crate::melodic`] — read it
//! first if any constant here looks arbitrary, because every one of them was argued there.

use crate::PerformanceStyle;
use crate::frame::{Frame, SectionPlan};
use crate::phrasing::{PhrasePlan, PhraseRole};
use crate::rhythm::{Accent, Grid, Pattern};
use crate::rng::{Key as RngKey, Rng};
use crate::spec::PartSpec;
use crate::theory::chord_scale::ChordScale;
use crate::theory::pitch::{OCTAVE, PitchClass, fold_into};

use super::writer::{
    bar_onsets, bar_stream, density, density_at, dynamic, part_grid, phrase_shape, velocity,
};
use super::{Draft, ScoreSettings};

#[path = "melody_rhythm.rs"]
mod melody_rhythm;

#[path = "melody_flow.rs"]
mod melody_flow;

#[path = "melody_phrase.rs"]
mod melody_phrase;

/// A contour needs three positions to express a turn rather than only an interval.
const MOTIF_MINIMUM: usize = 3;

/// The moves a figure may make, in scale steps, and how often each is drawn.
///
/// A scale step is a second, two is a third, three is a fourth — so this table *is* the melodic
/// interval distribution, and it was measured against corpus figures rather than guessed at.
/// See [`crate::melodic`] for where the numbers come from and what the figure used to draw from,
/// which was half seconds and a quarter *fourths*: an arpeggio's distribution rather than a
/// tune's.
///
/// Zero is here because a repeated note is a melodic move like any other, and in a sung line
/// it is more than a quarter of them. The table used to give it one draw in nine, which is
/// Palestrina's share and not a pop singer's; see the sixth pass in [`crate::melodic`].
const MOVES: [i32; 7] = [-3, -2, -1, 0, 1, 2, 3];

/// How often each of [`MOVES`] is drawn.
const MOVE_WEIGHTS: [f32; 7] = [4.5, 10.0, 24.0, 23.0, 24.0, 10.0, 4.5];

/// A style changes the melodic vocabulary without changing the range or disabling any move.
/// Repetition belongs to a hook; a jazz line admits more thirds; sustained textures favour
/// smaller moves. The unstyled writer retains the balanced interval distribution.
fn move_weights(style: Option<PerformanceStyle>) -> [f32; 7] {
    match style {
        Some(PerformanceStyle::Rock | PerformanceStyle::Chiptune) => {
            [4.0, 9.0, 22.5, 29.0, 22.5, 9.0, 4.0]
        }
        Some(PerformanceStyle::JazzTrio | PerformanceStyle::CityPop) => {
            [5.0, 13.0, 23.5, 17.0, 23.5, 13.0, 5.0]
        }
        Some(PerformanceStyle::Ambient | PerformanceStyle::Orchestral) => {
            [2.5, 8.0, 28.5, 22.0, 28.5, 8.0, 2.5]
        }
        _ => MOVE_WEIGHTS,
    }
}

/// How often a figure keeps the move it drew after a leap rather than being turned by
/// [`shaped`].
///
/// The regularity is not a law — a melody that filled in every one of its leaps would be as
/// mechanical as one that never did — and this is the room left for the exceptions. Huron
/// reports post-leap reversal at about seven times in ten, which is what this lands near once
/// the drawn direction is taken into account.
const HOLD: f32 = 0.3;

/// How often a figure that has just stepped *down* is made to step down again when it drew a
/// step either way.
///
/// Step inertia, at the strength and on the side it is actually found. Measured over the PDMX
/// pop and rock vocal parts, a step that follows a descending step goes on down 59 times in a
/// hundred, and one that follows an ascending step goes on *up* 46 times: the regularity
/// belongs to falling lines only, which is how Huron reports it too. It used to be applied
/// both ways at 85 in a hundred, and a quarter of the composer's notes sat inside a scale run
/// of four or more where an eighth of a sung line's do.
const DESCENT: f32 = 0.18;

/// How often a figure that has just repeated a note is made to repeat it again when it drew a
/// move.
///
/// A sung line does not sprinkle its repeated notes, it recites: over the same corpus a
/// repeat follows a repeat 48 times in a hundred and follows a move 21 times. Drawn from the
/// table alone the two would be the same number.
const RECITES: f32 = 0.34;

/// The move a figure makes next, given the one it just made.
///
/// Two regularities a memoryless walk cannot have: after a leap the line turns and fills the
/// gap in, and a line that is falling by step tends to go on falling. `drawn` is what the
/// table gave; `hold` is the caller's roll for leaving a leap unanswered, and `falls` its roll
/// for the descent carrying on.
///
/// A drawn *leap* is never turned by the inertia rule, only a drawn step.
fn shaped(previous: i32, drawn: i32, hold: bool, falls: bool) -> i32 {
    if drawn == 0 || previous == 0 {
        return drawn;
    }
    if previous.abs() >= 2 {
        if hold {
            return drawn;
        }
        // Gap-fill: a leap implies a turn, and what fills a gap is a step rather than a leap back.
        -previous.signum() * drawn.abs().min(2)
    } else if previous < 0 && drawn.abs() == 1 && falls {
        // Step inertia, which only a falling line has.
        -1
    } else {
        drawn
    }
}

/// How far a figure may wander from its anchor before it is turned back.
///
/// Four scale steps is a sixth. The hard clamp is at six, and the point of turning earlier is
/// that the walk never *reaches* the clamp: a walk held against a wall repeats the note it is
/// standing on.
const WANDER: i32 = 4;

/// `move_by` turned back toward the anchor when the figure has wandered too far from it.
///
/// Melodic regression to the mean: pitches at the extremes of a melody's range are followed by
/// pitches nearer the middle. It is also, on von Hippel and Huron's account, where most of
/// post-leap reversal actually comes from — the gap-fill rule seen from one side.
///
/// It earns its place here for a blunter reason. Step inertia gives the walk a memory and so a
/// direction, and a walk with a direction and a clamp ends up against the clamp: adding inertia
/// on its own took the composer from six repeated notes in every hundred intervals to
/// thirty-one, because a figure that reached its ceiling stood there until something turned it
/// round. This is what turns it round.
fn toward_middle(degree: i32, move_by: i32) -> i32 {
    if degree.abs() >= WANDER && degree.signum() == move_by.signum() {
        -move_by
    } else {
        move_by
    }
}

/// Which offset a restated figure takes, so that it carries on from where the last bar left off.
///
/// `landings` are the pitches the figure's first note would sound at, one per offset the caller
/// is willing to shift the whole figure by. The smoothest join wins; ties go to the smallest
/// shift, which keeps the figure near the structural pitch it was written against.
///
/// Without this the figure restarted from its anchor every bar, and the join between one bar and
/// the next was whatever fell out of the difference between two anchors — a leap of a fourth on
/// average, nearly half of them wider than that, and not one of them chosen by anything.
///
/// At a bar line it is called only for a join that needs making: a bar that would enter within
/// a fourth of where the last one left off is left where its own anchor puts it — see `LEAP`.
/// A bar line is where a sung line moves most, by a fourth or wider one crossing in five, and
/// joining every one of them shut that down to one in sixteen. A chord change inside a bar is
/// always joined, because a line is one thing inside a bar.
///
/// A landing on the note the last bar ended on ranks as a third would: it loses to a step and
/// to nothing else. Taking the nearest landing outright restated a third of all bars from the
/// note before, because the smoothest join available is always the one that does not move. The
/// rank was then raised to 5, which left a repeat at one bar crossing in ten — right for the
/// eleven in a hundred the line as a whole was being held to, and half of the 21 a sung line
/// restates across a bar line.
fn join_offset(previous: i32, landings: &[(i32, i32)]) -> i32 {
    landings
        .iter()
        .min_by_key(|(offset, pitch)| {
            let distance = (pitch - previous).abs();
            let ranked = if distance == 0 { 3 } else { distance };
            (ranked, offset.abs())
        })
        .map(|(offset, _)| *offset)
        .unwrap_or(0)
}

/// The narrowest interval, in semitones, that the line is not allowed to carry on from in the
/// direction it was made in: a fourth.
///
/// Measured over the PDMX pop and rock vocal parts, the note after a leap of a fourth or more
/// turns back 55 times in a hundred, says the landed note again 28 times and goes on the same
/// way 17. The composer went on the same way 41 times: the walk turns its own leaps round, but
/// most of the leaps on the page are made afterwards, by the chord a strong beat is moved onto
/// and by the join between two bars, where nothing was looking.
///
/// It is also the widest a bar may enter from where the last one left off before the join is
/// made for it: up to here the line is moving, and past here the anchor is.
const LEAP: i32 = 5;

/// How long the last note of a closing phrase sounds for, so that the phrase is let go of.
///
/// A beat of silence before the bar line, or the length it already had if that was shorter — a
/// note is never *lengthened* here, because a figure that ends early ends early on purpose.
/// Never shorter than one step, because a phrase ending in nothing at all is not an ending.
///
/// A beat and not two: this is a breath between phrases and not a rest between sections.
///
/// Only for a rhythm the composer invented. A written one may strike inside the last beat, where
/// there is no room for a breath and this would leave a single step of the note.
fn breath(grid: Grid, step: usize, length: usize) -> usize {
    let beat = grid.steps_per_beat().max(1);
    let room = grid.steps_per_bar().saturating_sub(step + beat);
    length.min(room).max(1)
}

/// How far a restated figure may be shifted to make its join, in scale steps.
///
/// Two is a third, which is enough to close almost any join and little enough that the figure is
/// still sitting on the structural pitch the skeleton chose for it. Wider, and the arch the
/// skeleton draws over the section stops being what the tune follows.
const JOIN_REACH: i32 = 2;

/// A short figure the melody is built out of.
///
/// Written in scale steps from whatever pitch the frame's skeleton puts under it rather than in
/// absolute notes, so restating it over a different chord keeps its shape while still belonging
/// to the harmony.
#[derive(Clone, Debug)]
struct Motif {
    cells: Vec<Cell>,
}

/// One note of a [`Motif`].
#[derive(Copy, Clone, Debug)]
struct Cell {
    /// Step of the bar it starts on.
    step: usize,
    accent: Accent,
    /// Steps it sounds for. Fewer than the gap to the next cell leaves a rest.
    length: usize,
    /// Scale steps above or below the bar's anchor pitch.
    degree: i32,
}

/// Invents the figure a section is built from.
///
/// Drawn once per part and section and then restated, which is what gives a section something an
/// ear can hold on to. A part with a written rhythm gets that rhythm; only the shape is invented.
fn motif(
    grid: Grid,
    pattern: Option<&Pattern>,
    density: f32,
    syncopation: f32,
    style: Option<PerformanceStyle>,
    rng: &mut Rng,
) -> Motif {
    match pattern {
        Some(_) => contour(grid, pattern, density, syncopation, style, 1, rng),
        None => Motif {
            cells: melody_rhythm::grouped(grid, density, syncopation, style, rng),
        },
    }
}

/// How many bars a written rhythm takes to come round to where it started.
///
/// One when it fits inside a bar, where it repeats under each bar from the bar's own first step.
/// A longer one runs on over the bar lines instead.
fn written_cycle(grid: Grid, pattern: &Pattern) -> usize {
    let steps = grid.steps_per_bar();
    if pattern.len() <= steps {
        return 1;
    }
    (1..pattern.len())
        .find(|bars| (bars * steps).is_multiple_of(pattern.len()))
        .unwrap_or(pattern.len())
}

/// What a written rhythm strikes in `bar`, counted from the section's first.
fn written_bar(grid: Grid, pattern: &Pattern, bar: usize) -> Pattern {
    let steps = grid.steps_per_bar();
    Pattern {
        steps: (0..steps)
            .map(|step| pattern.at_in_section(bar * steps + step, steps))
            .collect(),
    }
}

/// How many bars the tune's own unit lasts: a bar that calls and a bar that answers it.
///
/// One bar was the unit until it was measured. A single bar's rhythm stamped on every bar of a
/// section was the commonest rhythm of more than half its bars, where sung pop lines give
/// their commonest bar a quarter of them, and a bar resembled the bar *four* before it nearly
/// perfectly while real lines resemble the bar two before them more than the one beside them.
/// See [`crate::melodic`], "The fifth pass".
const TUNE_BARS: usize = 2;

/// Draw the pitch contour on its own scaffolding, independently of the section's rhythm.
/// Explicit patterns also keep their original articulation through this path.
///
/// `bars` is how long the walk goes on for. The line does not start again at a bar line: the
/// second bar carries on from wherever the first one got to, which is what makes two bars one
/// shape rather than one shape said twice. A cell's step counts from the first bar's start.
fn contour(
    grid: Grid,
    pattern: Option<&Pattern>,
    density: f32,
    syncopation: f32,
    style: Option<PerformanceStyle>,
    bars: usize,
    rng: &mut Rng,
) -> Motif {
    let steps = grid.steps_per_bar();
    let mut onsets: Vec<(usize, Accent)> = Vec::new();
    for bar in 0..bars.max(1) {
        let written = pattern.map(|pattern| written_bar(grid, pattern, bar));
        let mut drawn = bar_onsets(grid, written.as_ref(), density, syncopation, rng);
        // A figure needs a few notes to be one, and one note cannot be varied at all. A thin
        // roll used to average out because every bar rolled again; now a single roll decides
        // the whole section, so a thin one would leave the section with nothing rather than
        // with a quiet bar. The strongest free steps are filled first, which is where a note
        // would have gone anyway.
        if pattern.is_none() && drawn.len() < MOTIF_MINIMUM {
            let mut spare: Vec<usize> = (0..steps)
                .filter(|step| !drawn.iter().any(|(taken, _)| taken == step))
                .collect();
            spare.sort_by_key(|step| std::cmp::Reverse(grid.weight(*step)));
            for step in spare.into_iter().take(MOTIF_MINIMUM - drawn.len()) {
                drawn.push((step, Accent::Normal));
            }
            drawn.sort_by_key(|(step, _)| *step);
        }
        onsets.extend(
            drawn
                .into_iter()
                .map(|(step, accent)| (bar * steps + step, accent)),
        );
    }

    let mut cells = Vec::with_capacity(onsets.len());
    let mut degree = 0i32;
    let mut previous_move = 0i32;

    for (position, (step, accent)) in onsets.iter().enumerate() {
        // Mostly steps with the occasional leap, and bounded either side of the anchor: a figure
        // that wandered off would not be recognisable when it came back.
        if position > 0 {
            let drawn = MOVES[rng.weighted(&move_weights(style))];
            // Every roll is made whichever of them ends up deciding, so the stream does not
            // shift with the shape of the line it is drawing.
            let (hold, falls, recites) =
                (rng.chance(HOLD), rng.chance(DESCENT), rng.chance(RECITES));
            // A note said twice is likelier to be said a third time: recitation.
            let recited = position > 1 && previous_move == 0 && recites;
            let drawn = if recited { 0 } else { drawn };
            let move_by = toward_middle(degree, shaped(previous_move, drawn, hold, falls));
            let landed = (degree + move_by).clamp(-6, 6);
            // What the figure *did*, not what it was asked to do. At the edge of the clamp the
            // two differ, and remembering the request would have the next note fill in a leap
            // that never happened.
            previous_move = landed - degree;
            degree = landed;
        }
        // A note sounds until the next one or the end of its own bar, whichever comes first.
        let bar_end = (step / steps + 1) * steps;
        let next = onsets
            .get(position + 1)
            .map_or(bar_end, |(next, _)| (*next).min(bar_end));
        let gap = next.saturating_sub(*step).max(1);
        // A bar's last note stops short of the next bar, which is where the rest that lets a
        // phrase breathe comes from. Inside the figure a note is occasionally detached too.
        let detached = match style {
            Some(PerformanceStyle::JazzTrio | PerformanceStyle::CityPop) => 0.40,
            Some(PerformanceStyle::Ambient | PerformanceStyle::Orchestral) => 0.10,
            _ => 0.25,
        };
        let length = if next == bar_end || rng.chance(detached) {
            1 + rng.below(gap)
        } else {
            gap
        };
        cells.push(Cell {
            step: *step,
            accent: *accent,
            length: length.clamp(1, gap),
            degree,
        });
    }
    Motif { cells }
}

/// Choose the response's articulation and a small inflection of its shared pitch target.
///
/// Timing and pitch development have separate responsibilities. Omitting, repeating or delaying
/// an attack still changes the rhythm; the other choices shade the phrase's arrival instead of
/// independently reversing its last few pitches. In particular, an absolute degree is never
/// negated: inversion belongs to intervals around a pivot, not to a distant scale origin.
fn vary_rhythm(figure: &Motif, rng: &mut Rng) -> (Motif, i32) {
    let mut cells = figure.cells.clone();
    if cells.len() < 2 {
        return (Motif { cells }, 0);
    }
    // Two separate draws. They used to be one, with half its outcomes an inflection and nothing
    // else — so half of every phrase's third bars came back as the first bar's rhythm exactly,
    // and a bar matched the bar two before it nearly half the time where sung lines manage a
    // fifth. How the arrival is shaded says nothing about whether the rhythm turns.
    let inflection = [-1, 0, 1][rng.below(3)];
    match rng.below(4) {
        // Take a note out, leaving a hole where the ear expects one.
        1 if cells.len() > 2 => {
            let doomed = 1 + rng.below(cells.len() - 1);
            cells.remove(doomed);
        }
        // Ornament the longest note: struck again halfway through itself, which is the
        // repetition figure singers put on a held syllable.
        2 if cells.iter().any(|cell| cell.length >= 2) => {
            let position = cells
                .iter()
                .enumerate()
                .max_by_key(|(_, cell)| cell.length)
                .map(|(position, _)| position)
                .unwrap_or(0);
            let cell = cells[position];
            let head = cell.length / 2;
            cells[position].length = head;
            cells.insert(
                position + 1,
                Cell {
                    step: cell.step + head,
                    accent: Accent::Normal,
                    length: cell.length - head,
                    degree: cell.degree,
                },
            );
        }
        // Come in late: the first note becomes a rest, and the bar starts on the offbeat the
        // figure left behind.
        3 if cells.len() > 2 => {
            cells.remove(0);
        }
        // The rhythm as it was stated, shaded by the inflection alone.
        _ => {}
    }
    (Motif { cells }, inflection)
}

/// Keep the identifying rhythm while preparing the slots for a phrase's response.
/// Written rhythms own every attack; pitch development is applied after the closing breath.
fn phrase_rhythm(
    figure: &Motif,
    phrase: Option<&PhrasePlan>,
    bar: usize,
    written: bool,
    rng: &mut Rng,
) -> (Motif, i32) {
    let Some(phrase) = phrase else {
        return (figure.clone(), 0);
    };
    let position = bar.saturating_sub(phrase.start_bar);
    let closing = bar + 1 == phrase.end_bar();
    if position < 2.min(phrase.bars.saturating_sub(1)) {
        return (figure.clone(), 0);
    }
    let turn = figure.cells.len().div_ceil(2);
    let mut developed = figure.clone();
    let mut inflection = 0;
    if !written {
        // Variation owns the response, not the identifying head. Applying the operation to
        // the whole figure first could delete or reverse the notes it promised to preserve.
        let tail = Motif {
            cells: figure.cells[turn..].to_vec(),
        };
        let (tail, chosen) = vary_rhythm(&tail, rng);
        inflection = chosen;
        developed.cells.truncate(turn);
        developed.cells.extend(tail.cells);
    }
    let count = developed.cells.len();
    if count < 2 {
        return (developed, inflection);
    }
    if closing && phrase.role == PhraseRole::Release && !written && count > turn + 1 {
        // A release says less. Keep both the identifying head and the final arrival.
        developed.cells.remove(count - 2);
    }
    (developed, inflection)
}

/// A prepared note can remain over a new chord when the next onset resolves it by a step.
/// The note must belong to the new chord's scale; this does not introduce unprepared chromatic
/// pitches or postpone a phrase's final arrival.
fn tension_resolution(
    scale: &ChordScale,
    chord: crate::theory::chord::Chord,
    prepared: i32,
) -> Option<i32> {
    if chord.contains_midi(prepared) || !scale.contains(PitchClass::new(prepared)) {
        return None;
    }
    let resolved = chord.nearest_tone(prepared);
    (1..=2)
        .contains(&(resolved - prepared).abs())
        .then_some(resolved)
}

/// The section's rhythm wearing the piece's contour.
///
/// `rhythm` supplies every cell — its steps, accents and lengths are kept whole — and `contour`
/// supplies the melodic shape, resampled onto those cells: each cell takes the germ degree at
/// its proportional position, interpolating between neighbours where the section is busier than
/// the germ and skipping degrees where it is sparser. A busy chorus therefore *fills in* the
/// tune's line with passing steps, and a sparse verse says the same line in fewer, wider words —
/// which is what a band does with a tune, and the opposite of what drawing every section its own
/// contour did, which was to give one song as many tunes as it had section names.
///
/// A contour too short to have a shape (fewer than two cells) dresses nothing, and the section
/// keeps the figure it drew — a one-note germ has no line for anyone to restate.
fn dressed(rhythm: &Motif, contour: &Motif) -> Motif {
    if rhythm.cells.is_empty() || contour.cells.len() < 2 {
        return rhythm.clone();
    }
    let last = contour.cells.len() - 1;
    let count = rhythm.cells.len();
    let place = |position: usize| {
        if count == 1 {
            0.0
        } else {
            position as f32 * last as f32 / (count - 1) as f32
        }
    };
    if count <= contour.cells.len() {
        // No busier than the germ: every note takes a note the germ wrote, the one nearest its
        // own place in the line, and the ones between are left out. Nothing is interpolated,
        // because there is nothing to fill in — and interpolating anyway blurred the germ's
        // repeated notes into slopes, which the rule below then turned into steps.
        let cells = rhythm
            .cells
            .iter()
            .enumerate()
            .map(|(position, cell)| Cell {
                degree: contour.cells[(place(position).round() as usize).min(last)].degree,
                ..*cell
            })
            .collect();
        return Motif { cells };
    }
    // The germ's line at each cell's proportional position, as a continuous value: rounding is
    // done afterwards, because rounding alone turns every gentle slope into a staircase of
    // repeated notes — landings at 0.0, 0.33, 0.67 and 1.0 came out 0, 0, 1, 1, and the figure
    // stood still twice where the line never stopped moving.
    let line: Vec<f32> = (0..count)
        .map(|position| {
            let t = place(position);
            let before = (t.floor() as usize).min(last);
            let after = (before + 1).min(last);
            let fraction = t - before as f32;
            let a = contour.cells[before].degree as f32;
            let b = contour.cells[after].degree as f32;
            a + (b - a) * fraction
        })
        .collect();
    let mut degrees: Vec<i32> = Vec::with_capacity(count);
    for (position, target) in line.iter().enumerate() {
        let mut degree = target.round() as i32;
        if let Some(&previous) = degrees.last() {
            let moved = target - line[position - 1];
            // The line is moving but the rounding is not: step with it. Where the germ wrote a
            // genuine repeat the line is flat, and the repeat is kept — a repeat the tune asked
            // for is vocabulary, a repeat the arithmetic left behind is a stammer.
            if degree == previous && moved.abs() > f32::EPSILON {
                degree = previous + moved.signum() as i32;
            }
        }
        degrees.push(degree);
    }
    let cells = rhythm
        .cells
        .iter()
        .zip(degrees)
        .map(|(cell, degree)| Cell { degree, ..*cell })
        .collect();
    Motif { cells }
}

/// The figure a section is built from: a bar that calls, the bar that answers it, and the line
/// the two of them draw.
struct Tune {
    /// The call and its answer, each with its own rhythm, in the order a phrase plays them.
    bars: [Motif; TUNE_BARS],
    /// What a phrase develops and recalls once it has been stated. Only the degrees are read.
    ///
    /// Both bars end to end when the germ was drawn, because the line was drawn across both.
    /// The call alone when the germ was given: each bar then says the given line whole, the
    /// second bar is an echo of the first, and running the two together would hand the
    /// development the leap from the end of the line back to its start as if it were a
    /// gesture somebody wrote. The answer stands in for a call that a written rhythm left silent.
    line: Motif,
}

impl Tune {
    /// The two rhythms wearing the piece's contour.
    fn dressed(call: Motif, answer: Motif, germ: &Motif, given: bool) -> Self {
        if given {
            let bars = [dressed(&call, germ), dressed(&answer, germ)];
            let line = bars[usize::from(bars[0].cells.is_empty())].clone();
            return Self { bars, line };
        }
        let split = call.cells.len();
        let mut cells = call.cells;
        cells.extend(answer.cells);
        let line = dressed(&Motif { cells }, germ);
        let bars = [
            Motif {
                cells: line.cells[..split].to_vec(),
            },
            Motif {
                cells: line.cells[split..].to_vec(),
            },
        ];
        Self { bars, line }
    }

    /// The bar a phrase plays `position` bars after it starts: call, answer, call, answer.
    fn bar(&self, position: usize) -> &Motif {
        &self.bars[position % TUNE_BARS]
    }
}

/// The intensity the piece-level germ is drawn at.
///
/// Between a verse's 0.55 and a chorus's 0.9, because the germ belongs to the piece and not to
/// either of them: drawn at any one section's intensity it would be that section's figure, and
/// the others would be wearing a stranger's contour. What the number decides is only how many
/// notes long the germ's shape is — every section restates that shape through its own rhythm.
const GERM_INTENSITY: f32 = 0.7;

/// The tune.
pub(super) fn melody(
    settings: &ScoreSettings,
    frame: &Frame,
    section: &SectionPlan,
    index: usize,
    part: &PartSpec,
) -> Vec<Draft> {
    let grid = part_grid(frame, part);
    let (low, high) = part.range();
    let density = density(settings, part, section);

    // The germ: one contour per part and *piece*, which is what makes a verse and a chorus two
    // statements of one tune rather than two tunes in a row. Keyed by no section at all, so
    // every section of every playing reaches for the same shape. Only its degrees survive —
    // the rhythm it is drawn with is scaffolding for the walk and is discarded below.
    // A motif somebody gave *is* the germ, verbatim: the whole point of giving one is that the
    // piece says your line and not a line of its own. Its cells carry only the shape, because
    // that is all `dressed` reads — the rhythm every section says it in stays the section's.
    // Nothing is drawn from the germ stream in that case, which is safe precisely because it is
    // its own stream: no other decision in the piece shares it, so skipping it shifts nothing.
    //
    // A drawn germ is [`TUNE_BARS`] long, one line across the bar that calls and the bar that
    // answers. A given one is as long as it was typed, and each of the two bars says it whole.
    let given = settings.motif.len() >= 2;
    let germ = if given {
        Motif {
            cells: settings
                .motif
                .iter()
                .enumerate()
                .map(|(position, degree)| Cell {
                    step: position,
                    accent: Accent::Normal,
                    length: 1,
                    degree: *degree,
                })
                .collect(),
        }
    } else {
        let mut germinate = Rng::stream(
            frame.seed,
            &[
                RngKey::Word("part"),
                RngKey::Word(&part.name),
                RngKey::Word("motif"),
            ],
        );
        contour(
            grid,
            part.rhythm.as_ref(),
            density_at(settings, part, GERM_INTENSITY),
            settings.mood.syncopation,
            settings.style,
            TUNE_BARS,
            &mut germinate,
        )
    };

    // One figure per part and section, restated phrase after phrase. Keyed by neither the bar
    // nor the instance, so every phrase of every playing reaches for the same one. Its rhythm is
    // the section's own — a chorus is busier than its verse because the section's intensity is
    // in `density` — and its contour is then re-dressed in the germ's, so what changes between
    // sections is how the tune is said, not which tune it is.
    //
    // The figure is two bars: a call and the bar that answers it, each with a rhythm of its own.
    // A written rhythm is the exception, because somebody typed it and meant every bar of it: one
    // bar is both halves of the figure, and a longer rhythm has a figure starting on each of its
    // bars, so that a phrase can open wherever in the rhythm it falls.
    let mut invent = Rng::stream(
        frame.seed,
        &[
            RngKey::Word("part"),
            RngKey::Word(&part.name),
            RngKey::Word("motif"),
            RngKey::Word(&section.name),
        ],
    );
    let mut figure = |pattern: Option<&Pattern>| {
        motif(
            grid,
            pattern,
            density,
            settings.mood.syncopation,
            settings.style,
            &mut invent,
        )
    };
    let tunes: Vec<Tune> = match part.rhythm.as_ref() {
        Some(pattern) => {
            // One bar past the section, so its last bar still has an answer to be paired with.
            let cycle = written_cycle(grid, pattern).min(section.bars + 1);
            let written: Vec<Motif> = (0..cycle)
                .map(|bar| figure(Some(&written_bar(grid, pattern, bar))))
                .collect();
            (0..cycle)
                .map(|bar| {
                    let answer = written[(bar + 1) % cycle].clone();
                    Tune::dressed(written[bar].clone(), answer, &germ, given)
                })
                .collect()
        }
        None => {
            let call = figure(None);
            let answer = Motif {
                cells: melody_rhythm::answering(
                    grid,
                    density,
                    settings.mood.syncopation,
                    settings.style,
                    &call.cells,
                    &mut invent,
                ),
            };
            vec![Tune::dressed(call, answer, &germ, given)]
        }
    };
    let tune_from = |bar: usize| &tunes[bar % tunes.len()];
    let crossings = melody_flow::Crossings::plan(settings, frame, section, part);

    let mut notes = Vec::new();
    // The pitch the last bar finished on, which the next one is joined to. `None` until the
    // section has sounded a note, where the figure simply starts where its anchor puts it.
    let mut left_off: Option<i32> = None;
    let mut phrase_line = melody_phrase::PhraseLine::default();
    for bar in 0..section.bars {
        let mut rng = bar_stream(frame, part, section, "melody", bar);
        let closing = section.closes_phrase(bar);
        // Which bar of the figure this is: a phrase starts on the call whatever bar of the
        // section it starts in, so a five-bar section's second phrase still opens with it.
        let position = section
            .phrase_at(bar)
            .map_or(bar, |phrase| bar.saturating_sub(phrase.start_bar));
        let role = section.phrase_at(bar).map(|phrase| phrase.role);
        // A continuation leads with the answer: the same two bars the other way round. It is
        // the cheapest contrast there is — nothing new to remember, and the phrase still does
        // not begin the way the one before it did — and without it every phrase of a section
        // opened on the same bar, which is how a bar came to match the one four before it
        // four times in five. A written rhythm keeps the order it was typed in.
        let leading = usize::from(role == Some(PhraseRole::Continuation) && part.rhythm.is_none());
        // The phrase's own statement is what it develops; the pair of bars this one belongs to
        // is what it strikes. They are one tune unless a written rhythm outlasts the pair.
        let statement = tune_from(bar - position);
        let tune = tune_from(bar - position % TUNE_BARS);
        let (mut cells, inflection) = phrase_rhythm(
            tune.bar(position + leading),
            section.phrase_at(bar),
            bar,
            part.rhythm.is_some(),
            &mut rng,
        );
        if closing && part.rhythm.is_none() {
            // A pickup into the next phrase comes first, because it needs the room made for it
            // here; if it is refused later, the phrase has only breathed a little longer.
            // After that, the section's last phrase has arrived whatever it is called, and so
            // has one that answers or releases. The others pause.
            let ending = match role {
                _ if crossings.follow(section, bar) => melody_rhythm::Ending::Early,
                Some(PhraseRole::Answer | PhraseRole::Release) => melody_rhythm::Ending::Closed,
                _ if bar + 1 == section.bars => melody_rhythm::Ending::Closed,
                _ => melody_rhythm::Ending::Open,
            };
            melody_rhythm::close_phrase(grid, &mut cells, ending);
        }
        phrase_line.develop(
            &statement.line,
            &mut cells,
            section.phrase_at(bar),
            bar,
            inflection,
        );
        let bar_start = grid.bar_ticks() * bar as i64;

        // Where the whole figure sits this bar. The shape is the figure's; the height is whatever
        // joins it to the bar before, within `JOIN_REACH` of the structural pitch. Mutable
        // because a chord change *inside* the bar re-joins the figure the same way — see the
        // cell loop below.
        // A phrase after the first starts where its own anchor puts it, as the section's first
        // does, rather than being joined to the note the phrase before was let go of on. The
        // join is what keeps a line together, and across a breath there is no line to keep:
        // a sung line enters after a rest of a beat or more by a fourth or wider one time in
        // three, and the composer, joining every bar alike, did it one time in sixteen.
        let joined = if position == 0 { None } else { left_off };
        let mut offset = match (joined, cells.cells.first()) {
            (Some(previous), Some(first)) => {
                let at = bar_start + grid.tick_of(first.step);
                match section.chord_at(at) {
                    Some(event) => {
                        let scale = ChordScale::new(event.key, event.chord);
                        let anchor = section
                            .skeleton
                            .get(section.event_index_at(at))
                            .copied()
                            .unwrap_or((low + high) / 2);
                        // The landing as it will actually sound. A bar's first note is almost
                        // always on a strong step, where the loop below snaps the pitch onto a
                        // chord tone *after* the join has been chosen — so a join chosen against
                        // the raw pitch was optimising a note that never played, and the snap
                        // pulled a fifth of all bar crossings back onto the very note the last
                        // bar ended on.
                        let snapped = grid.weight(first.step) >= 3;
                        let landings: Vec<(i32, i32)> = (-JOIN_REACH..=JOIN_REACH)
                            .map(|offset| {
                                let pitch =
                                    shift_within(&scale, anchor, first.degree + offset, low, high);
                                let pitch = if snapped {
                                    fold_into(event.chord.nearest_tone(pitch), low, high)
                                } else {
                                    pitch
                                };
                                (offset, pitch)
                            })
                            .collect();
                        let unjoined = landings
                            .iter()
                            .find(|(offset, _)| *offset == 0)
                            .map(|(_, pitch)| (pitch - previous).abs());
                        if unjoined.is_some_and(|interval| interval <= LEAP) {
                            0
                        } else {
                            join_offset(previous, &landings)
                        }
                    }
                    None => 0,
                }
            }
            _ => 0,
        };

        // The bar's pitches, before the harmony has its say over them.
        let mut bar_notes: Vec<(usize, i32, i32)> = Vec::with_capacity(cells.cells.len());
        // Which event the current offset was joined against, so a change is noticed when the
        // figure walks over one.
        let mut carrying: Option<usize> = None;
        for (position, cell) in cells.cells.iter().enumerate() {
            let at = bar_start + grid.tick_of(cell.step);
            let Some(event) = section.chord_at(at) else {
                continue;
            };
            let event_index = section.event_index_at(at);
            let weight = grid.weight(cell.step);
            let anchor = section
                .skeleton
                .get(event_index)
                .copied()
                .unwrap_or((low + high) / 2);

            // The figure is written in scale steps from the chord's structural pitch, so it keeps
            // its shape while the harmony moves under it — in the scale of the *event's* key,
            // so a modulation inside the range moves the scale at the tick it moves the chords,
            // and in the scale the *chord* implies there, so a borrowed note is not answered by
            // the degree it borrowed from.
            let scale = ChordScale::new(event.key, event.chord);
            // A chord change *inside* the bar moves the anchor under a figure that is
            // mid-flight — the same fault the bar line had before the join was chosen, and the
            // same repair: the figure is re-joined to the note it just played, within
            // `JOIN_REACH` of where it already sat. Measured over a two-chords-a-bar chart, a
            // mid-bar change used to cost 3.32 semitones against 2.28 inside one chord; it
            // could not show in the presets, whose charts are all one chord to the bar.
            if carrying != Some(event_index) {
                if let Some(&(_, previous_pitch, _)) = bar_notes.last() {
                    let snapped = weight >= 3;
                    let landings: Vec<(i32, i32)> = (-JOIN_REACH..=JOIN_REACH)
                        .map(|adjust| {
                            let pitch = shift_within(
                                &scale,
                                anchor,
                                cell.degree + offset + adjust,
                                low,
                                high,
                            );
                            let pitch = if snapped {
                                fold_into(event.chord.nearest_tone(pitch), low, high)
                            } else {
                                pitch
                            };
                            (adjust, pitch)
                        })
                        .collect();
                    offset += join_offset(previous_pitch, &landings);
                }
                carrying = Some(event_index);
            }
            let mut pitch = shift_within(&scale, anchor, cell.degree + offset, low, high);
            // Start from a stable reading. The following pass can replace an accented landing
            // with a prepared tension when it also writes the step that resolves it.
            let cadence = closing && position + 1 == cells.cells.len();
            if weight >= 3 || cadence {
                pitch = fold_into(event.chord.nearest_tone(pitch), low, high);
            } else if let Some(&(previous_position, previous_pitch, _)) = bar_notes.last() {
                let asked = cell.degree - cells.cells[previous_position].degree;
                // The interval the line arrived on the note before by, across the bar line
                // when that note opened the bar.
                let arrived = match bar_notes.len().checked_sub(2) {
                    Some(index) => Some(previous_pitch - bar_notes[index].1),
                    None => joined.map(|before| previous_pitch - before),
                };
                let carries_a_leap = arrived.is_some_and(|leap| {
                    leap.abs() >= LEAP && (pitch - previous_pitch).signum() == leap.signum()
                });
                if asked == 0 || carries_a_leap {
                    // The figure said this note twice, so it is the note that was *played* that
                    // is said again — the one before may have been moved onto a chord tone, and
                    // answering it from the scale turned a repeat somebody drew into a step
                    // nobody did. And a line that has just leapt does not carry on the way it
                    // leapt: it turns, which the walk sees to, or it stays where it landed.
                    pitch = previous_pitch;
                } else if pitch == previous_pitch {
                    // Two cells that asked for different degrees and arrived on one pitch: the
                    // range has folded the walk flat, and the repeat is nobody's. See `unstick`.
                    pitch = unstick(&scale, pitch, asked.signum(), low, high);
                }
            }
            bar_notes.push((position, pitch, i32::from(weight)));
        }

        // At a harmonic change, repeat a previously stable pitch over the new chord, then
        // resolve it on the next written onset. This is a two-note decision: allowing a strong
        // dissonance without reserving its resolution would merely loosen the safety rule.
        let tension_rate = settings.mood.tension
            * match settings.style {
                Some(PerformanceStyle::JazzTrio | PerformanceStyle::CityPop) => 0.8,
                Some(PerformanceStyle::Orchestral | PerformanceStyle::Ambient) => 0.6,
                _ => 0.4,
            };
        for position in 0..bar_notes.len().saturating_sub(1) {
            let cell = &cells.cells[bar_notes[position].0];
            let at = bar_start + grid.tick_of(cell.step);
            let Some(event) = section.chord_at(at) else {
                continue;
            };
            let previous = if position == 0 {
                notes
                    .last()
                    .map(|note: &Draft| (note.start - section.start, i32::from(note.pitch)))
            } else {
                let previous = &bar_notes[position - 1];
                Some((
                    bar_start + grid.tick_of(cells.cells[previous.0].step),
                    previous.1,
                ))
            };
            let Some((previous_at, prepared)) = previous else {
                continue;
            };
            let Some(before) = section.chord_at(previous_at) else {
                continue;
            };
            let next_at = bar_start + grid.tick_of(cells.cells[bar_notes[position + 1].0].step);
            if before.start == event.start
                || !before.chord.contains_midi(prepared)
                || next_at >= event.end()
                || !rng.chance(tension_rate.clamp(0.0, 0.9))
            {
                continue;
            }
            let scale = ChordScale::new(event.key, event.chord);
            if let Some(resolved) = tension_resolution(&scale, event.chord, prepared)
                && (low..=high).contains(&resolved)
            {
                bar_notes[position].1 = prepared;
                bar_notes[position + 1].1 = resolved;
            }
        }

        // A dissonance that is left by a leap is not heard as a dissonance leaning on its
        // neighbour; it is heard as a wrong note. Either the note beside it is a step away or it
        // has to be a note of the chord — and the figure's rhythm is what the ear is following, so
        // the pitch is what gives way.
        for position in 0..bar_notes.len() {
            let (_, pitch, _) = bar_notes[position];
            let Some(event) =
                section.chord_at(bar_start + grid.tick_of(cells.cells[bar_notes[position].0].step))
            else {
                continue;
            };
            if event.chord.contains_midi(pitch) {
                continue;
            }
            let leaves_by_leap = match bar_notes.get(position + 1) {
                Some((_, next, _)) => (next - pitch).abs() > 2,
                // The last note of the bar leaves into the next bar's first, and `join_offset`
                // has already put that within a step or two — so it resolves, and pulling it onto
                // a chord tone here only produced a note the next bar then repeated.
                None => false,
            };
            if !leaves_by_leap {
                continue;
            }
            let resolved = fold_into(event.chord.nearest_tone(pitch), low, high);
            // Unless resolving it would make the figure stutter. A dissonance left by a leap is
            // one wrong-sounding note; the same note struck twice in a row where the figure asked
            // for two different ones is a fault the ear hears as the *rhythm* misfiring, which is
            // worse. Measured: this rule on its own put three repeats in every hundred intervals.
            let neighbours = [
                position
                    .checked_sub(1)
                    .and_then(|before| bar_notes.get(before)),
                bar_notes.get(position + 1),
            ];
            if neighbours
                .iter()
                .flatten()
                .any(|(_, beside, _)| *beside == resolved)
            {
                continue;
            }
            bar_notes[position].1 = resolved;
        }

        for (index_in_bar, (position, pitch, weight)) in bar_notes.iter().enumerate() {
            let cell = &cells.cells[*position];
            let at = bar_start + grid.tick_of(cell.step);
            let weight = *weight as u8;
            let last_in_bar = index_in_bar + 1 == bar_notes.len();
            if last_in_bar {
                left_off = Some(*pitch);
            }
            let pitch = *pitch;
            // A phrase has to be let go of. The figure already stops somewhere short of the bar
            // line, but by as little as one step — and how much air it leaves was a draw rather
            // than a decision, so about half of the composer's phrases ran on into the next one
            // with nothing between them. At the end of a four-bar phrase it is a decision: the
            // last note ends a beat before the shared phrase boundary, or sooner if it was
            // already shorter.
            //
            // A written rhythm has already said where its last note falls, and that is often
            // inside the beat the breath would take. Its arrival is held to the next written
            // attack or the bar line: neither the breath nor the drawn articulation may leave
            // a phrase ending on a single step.
            let length = match (closing && last_in_bar, part.rhythm.is_some()) {
                (true, true) => cells
                    .cells
                    .get(position + 1)
                    .map_or(grid.steps_per_bar(), |next| next.step)
                    .saturating_sub(cell.step),
                (true, false) => breath(grid, cell.step, cell.length),
                (false, _) => cell.length,
            };

            notes.push(Draft {
                section: index,
                pitch: pitch.clamp(0, 127) as u8,
                velocity: (velocity(weight, section.intensity, settings.dynamics)
                    * dynamic(cell.accent.scale(), settings.dynamics)
                    * phrase_shape(grid, section, at, settings.dynamics))
                .clamp(0.05, 1.0),
                start: section.start + at,
                length: grid.step_ticks() * length.max(1) as i64,
            });
        }
    }
    melody_flow::connect(settings, frame, section, part, &mut notes);
    melody_flow::cross_bar_lines(settings, frame, section, part, &crossings, &mut notes);
    notes
}

/// The pitch `steps` scale degrees from `from`.
///
/// The scale is a parameter rather than the section's, for two reasons. A section written over a
/// document can modulate inside itself, so the caller passes the key of the chord the note sounds
/// over; and a chord that borrows a note replaces the degree it borrowed from, so what the caller
/// passes is [`ChordScale`] rather than the key's own seven notes.
fn scale_shift(scale: &ChordScale, from: i32, steps: i32) -> i32 {
    let tonic = scale.tonic();
    let semitones = tonic.distance_up_to(PitchClass::new(from));
    let octaves = (from - tonic.midi(0) - semitones) / OCTAVE;
    let degree = scale.nearest_degree(semitones) + octaves * scale.degree_count() as i32;
    tonic.midi(0) + scale.semitone(degree + steps)
}

/// `pitch` moved one scale step off the note before it, for when the range has folded two
/// different degrees onto one pitch.
///
/// Near the edge of its range [`shift_within`] shrinks an interval rather than folding it, and
/// two cells that asked for *different* degrees can arrive on the same note — a repeat nobody
/// drew, at the top of the figure's arch, which is exactly where the line is most audible.
/// Measured over the presets, one repeat in eight sat within two semitones of a range edge.
///
/// The move goes the way the figure was going; at the very edge, where that direction has no
/// room, it turns back instead, which is what regression to the mean would have done a note
/// later anyway. A repeat the figure asked for — two cells on one degree — is not this
/// function's business and never reaches it.
fn unstick(scale: &ChordScale, pitch: i32, direction: i32, low: i32, high: i32) -> i32 {
    for step in [direction, -direction] {
        let moved = scale_shift(scale, pitch, step);
        if (low..=high).contains(&moved) {
            return moved;
        }
    }
    pitch
}

/// `anchor` shifted by `degree` scale steps, kept inside `low..=high` by shrinking the interval.
///
/// Folding an out-of-range note back by octaves moves it twelve semitones, which is a wider leap
/// than any the figure asked for — so a shape chosen to be smooth arrived with a jump in it that
/// nothing had priced. Pulling the interval in instead keeps the direction the figure was going,
/// which is what an ear follows. Folding is kept only for the case where even the anchor is out
/// of range, where there is nothing left to shrink.
fn shift_within(scale: &ChordScale, anchor: i32, degree: i32, low: i32, high: i32) -> i32 {
    let mut steps = degree;
    loop {
        let pitch = scale_shift(scale, anchor, steps);
        if (low..=high).contains(&pitch) {
            return pitch;
        }
        if steps == 0 {
            return fold_into(pitch, low, high);
        }
        steps -= steps.signum();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{Song, bar_steps, notes_of, part};
    use crate::spec::{PartSpec, Role};

    /// The lead alone over `chart` for `bars` bars at `seed`, with `patch` applied to it.
    fn lead(chart: &str, bars: usize, seed: u64, patch: impl FnOnce(&mut PartSpec)) -> Song {
        let mut part = PartSpec::of_role("lead", Role::Melody);
        patch(&mut part);
        Song {
            chords: chart.to_string(),
            bars,
            seed,
            ..Song::with_parts([part])
        }
    }
    use auris_core::time::Ticks;

    #[test]
    fn the_melody_restates_its_call_and_answer_in_the_next_phrase() {
        // Every bar used to roll its own rhythm from its own stream, so no figure ever recurred
        // and a section had nothing in it to recognise. Then one bar's rhythm was every bar's,
        // and there was nothing in it to tell apart. The figure is two bars — a call and the
        // bar that answers it — and it is the two together that the next phrase restates.
        let (frame, parts) = lead("@axis", 8, 0, |_| {}).draft();
        let lead = part(&parts, "lead");
        let call = bar_steps(&frame, lead, 0);
        assert!(!call.is_empty(), "the melody played nothing at all");

        assert_eq!(bar_steps(&frame, lead, 4), call);
        let answer = bar_steps(&frame, lead, 1);
        assert!(!answer.is_empty());
        assert_eq!(bar_steps(&frame, lead, 5), answer);
        assert_ne!(answer, call, "the answer should not be the call again");
    }

    #[test]
    fn the_melody_leaves_room_to_breathe() {
        // A note used to be held until the next onset or the bar line, so every bar was full of
        // sound from end to end and a phrase never finished — it only stopped.
        let (frame, parts) = lead("@axis", 8, 0, |_| {}).draft();
        let lead = part(&parts, "lead");
        let mut longest_rest = Ticks::ZERO;
        let mut sounded_to = Ticks::ZERO;
        for note in &lead.notes {
            longest_rest = longest_rest.max(note.start - sounded_to);
            sounded_to = sounded_to.max(note.start + note.length);
        }
        let beat = frame.grid.signature.ticks_per_beat();
        assert!(
            longest_rest >= beat,
            "the longest rest in eight bars is {} ticks, under one beat of {}",
            longest_rest.raw(),
            beat.raw()
        );
    }

    /// A figure from `(step, degree)` pairs, one step long each, for tests about contour.
    fn figure_of(cells: &[(usize, i32)]) -> Motif {
        Motif {
            cells: cells
                .iter()
                .map(|(step, degree)| Cell {
                    step: *step,
                    accent: Accent::Normal,
                    length: 1,
                    degree: *degree,
                })
                .collect(),
        }
    }

    #[test]
    fn a_phrase_states_its_hook_then_continues_and_recalls_it() {
        let figure = figure_of(&[(0, 0), (2, 1), (4, 2), (6, 1), (8, 0), (10, 1)]);
        let phrase = PhrasePlan {
            start_bar: 0,
            bars: 4,
            role: PhraseRole::Continuation,
        };
        let signature = |motif: &Motif| {
            motif
                .cells
                .iter()
                .map(|cell| (cell.step, cell.degree))
                .collect::<Vec<_>>()
        };
        let mut rng = Rng::stream(12, &[]);
        let mut line = melody_phrase::PhraseLine::default();
        let bars: Vec<_> = (0..4)
            .map(|bar| {
                let (mut cells, inflection) =
                    phrase_rhythm(&figure, Some(&phrase), bar, true, &mut rng);
                line.develop(&figure, &mut cells, Some(&phrase), bar, inflection);
                cells
            })
            .collect();
        let [opening, echo, continuation, answer] = bars.as_slice() else {
            unreachable!("four bars were written")
        };
        assert_eq!(signature(opening), signature(echo));
        assert_ne!(signature(opening), signature(continuation));
        assert_ne!(signature(continuation), signature(answer));
        let relative_head = |motif: &Motif| {
            motif
                .cells
                .iter()
                .take(3)
                .map(|cell| cell.degree - motif.cells[0].degree)
                .collect::<Vec<_>>()
        };
        assert_ne!(relative_head(continuation), relative_head(opening));
        assert_eq!(relative_head(answer), relative_head(opening));
        for developed in [continuation, answer] {
            assert_eq!(
                developed
                    .cells
                    .iter()
                    .map(|cell| cell.step)
                    .collect::<Vec<_>>(),
                figure
                    .cells
                    .iter()
                    .map(|cell| cell.step)
                    .collect::<Vec<_>>(),
                "a written rhythm changed"
            );
        }
    }

    #[test]
    fn a_generated_rhythm_groups_short_notes_around_a_held_target() {
        let grid = Grid::default();
        for seed in 0..64 {
            let figure = motif(
                grid,
                None,
                0.45,
                0.5,
                Some(PerformanceStyle::PopBand),
                &mut Rng::stream(seed, &[]),
            );
            assert!(
                figure
                    .cells
                    .iter()
                    .any(|cell| cell.length >= grid.steps_per_beat()),
                "seed {seed} has no held rhythmic target: {figure:?}"
            );
        }
    }

    #[test]
    fn generated_answers_recall_the_identifying_head_after_the_continuation() {
        let figure = figure_of(&[(0, 0), (2, 1), (4, 2), (6, 1), (8, 0), (10, 1)]);
        let phrase = PhrasePlan {
            start_bar: 0,
            bars: 4,
            role: PhraseRole::Release,
        };
        for seed in 0..64 {
            let mut line = melody_phrase::PhraseLine::default();
            for bar in 0..4 {
                let (mut cells, inflection) = phrase_rhythm(
                    &figure,
                    Some(&phrase),
                    bar,
                    false,
                    &mut Rng::stream(seed, &[]),
                );
                if bar == 3 {
                    melody_rhythm::close_phrase(
                        Grid::default(),
                        &mut cells,
                        melody_rhythm::Ending::Open,
                    );
                }
                let timing: Vec<_> = cells
                    .cells
                    .iter()
                    .map(|cell| (cell.step, cell.length, cell.accent))
                    .collect();
                line.develop(&figure, &mut cells, Some(&phrase), bar, inflection);
                assert_eq!(
                    timing,
                    cells
                        .cells
                        .iter()
                        .map(|cell| (cell.step, cell.length, cell.accent))
                        .collect::<Vec<_>>()
                );
                if bar == 3 {
                    let head = 3.min(cells.cells.len().saturating_sub(1));
                    for index in 0..head {
                        assert_eq!(
                            cells.cells[index].degree - cells.cells[0].degree,
                            figure.cells[index].degree - figure.cells[0].degree,
                            "seed {seed}: {cells:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn phrase_pitch_planning_keeps_every_timing_and_accent_decision() {
        for signature in auris_core::time::TimeSignature::COMMON {
            for subdivision in [1, 3, 4, 8] {
                let grid = Grid::new(signature, subdivision);
                for style in [
                    None,
                    Some(PerformanceStyle::Ambient),
                    Some(PerformanceStyle::CityPop),
                ] {
                    for seed in 0..8 {
                        let rhythm =
                            motif(grid, None, 0.55, 0.6, style, &mut Rng::stream(seed, &[]));
                        let call =
                            dressed(&rhythm, &figure_of(&[(0, 0), (1, -1), (2, -2), (3, -1)]));
                        for bars in [1, 2, 3, 4, 8] {
                            let phrase = PhrasePlan {
                                start_bar: 0,
                                bars,
                                role: PhraseRole::Answer,
                            };
                            let mut line = melody_phrase::PhraseLine::default();
                            for bar in 0..bars {
                                let (mut figure, inflection) = phrase_rhythm(
                                    &call,
                                    Some(&phrase),
                                    bar,
                                    false,
                                    &mut Rng::stream(seed, &[RngKey::Index(bar as u64)]),
                                );
                                if bar + 1 == bars {
                                    melody_rhythm::close_phrase(
                                        grid,
                                        &mut figure,
                                        melody_rhythm::Ending::Open,
                                    );
                                }
                                let signature = |figure: &Motif| {
                                    figure
                                        .cells
                                        .iter()
                                        .map(|cell| (cell.step, cell.length, cell.accent))
                                        .collect::<Vec<_>>()
                                };
                                let before = signature(&figure);
                                line.develop(&call, &mut figure, Some(&phrase), bar, inflection);
                                assert_eq!(
                                    signature(&figure),
                                    before,
                                    "seed {seed}, {grid:?}, bar {bar}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_realized_continuation_answers_a_monotone_call() {
        let mut song = lead("| I |", 4, 0, |lead| {
            lead.rhythm = crate::rhythm::Pattern::parse("x...x.x...x.....");
        });
        song.settings.motif = vec![0, -1, -2, -3];
        let (frame, parts) = song.draft();
        let lead = part(&parts, "lead");
        let bar_ticks = frame.grid.bar_ticks().raw();
        let pitches = |bar: i64| {
            lead.notes
                .iter()
                .filter(|note| note.start.raw() / bar_ticks == bar)
                .map(|note| i32::from(note.pitch))
                .collect::<Vec<_>>()
        };
        let call = pitches(0);
        let response = pitches(2);
        assert_eq!(call.len(), 4);
        assert_eq!(response.len(), 4);
        assert!(call.last().unwrap() < call.first().unwrap(), "{call:?}");
        assert!(
            response.last().unwrap() > response.first().unwrap(),
            "{response:?}"
        );
        for bar in 0..4 {
            assert_eq!(bar_steps(&frame, lead, bar), vec![0, 4, 6, 10]);
        }
    }

    #[test]
    fn generated_phrase_endings_reserve_the_last_felt_beat() {
        for seed in 0..16 {
            let mut song = lead("@axis", 8, seed, |lead| lead.density = Some(0.8));
            song.settings.style = Some(crate::PerformanceStyle::Rock);
            let (frame, parts) = song.draft();
            let lead = part(&parts, "lead");
            let section = &frame.sections[0];
            for phrase in &section.phrases {
                let boundary = frame.grid.bar_ticks() * phrase.end_bar() as i64;
                let last_bar = boundary - frame.grid.bar_ticks();
                // The last felt beat belongs to the next phrase: empty, or holding the one note
                // that leads into it. Everything sounding in the bar before that is this
                // phrase's own — sounding rather than starting, because an arrival that was
                // anticipated starts an offbeat ahead of the bar it arrives in.
                let beat = frame.grid.signature.beat_ticks();
                let (own, pickup): (Vec<&Draft>, Vec<&Draft>) = lead
                    .notes
                    .iter()
                    .filter(|note| note.start + note.length > last_bar && note.start < boundary)
                    .partition(|note| note.start < boundary - beat);
                assert!(!own.is_empty(), "seed {seed}: no phrase arrival");
                let end = own
                    .iter()
                    .map(|note| note.start + note.length)
                    .max()
                    .unwrap();
                assert!(
                    end <= boundary - beat,
                    "seed {seed}: phrase {} ended at {end:?}, boundary {boundary:?}",
                    phrase.start_bar,
                );
                assert!(
                    pickup.len() <= 1,
                    "seed {seed}: {} notes in the breath after phrase {}",
                    pickup.len(),
                    phrase.start_bar,
                );
                if let Some(pickup) = pickup.first() {
                    assert!(
                        phrase.end_bar() < section.bars,
                        "seed {seed}: a pickup leads out of the section's last phrase"
                    );
                    assert_eq!(pickup.start + pickup.length, boundary);
                    assert!(
                        end + beat <= pickup.start,
                        "seed {seed}: phrase {} ran into its successor's pickup",
                        phrase.start_bar,
                    );
                }
            }
        }
    }

    /// The steps each bar of a sixteen-bar generated take starts a note on.
    fn bar_rhythms(seed: u64) -> Vec<Vec<usize>> {
        let (frame, parts) = lead("@axis", 16, seed, |_| {}).draft();
        let lead = part(&parts, "lead");
        (0..16).map(|bar| bar_steps(&frame, lead, bar)).collect()
    }

    #[test]
    fn a_section_is_not_one_bar_said_sixteen_times() {
        // The fifth pass of `crate::melodic`, held at the size of a test. One bar's rhythm
        // used to be stamped on every bar of a section: it was the rhythm of 54 bars in a
        // hundred, and a bar had the onsets of the bar four before it 80 times in a hundred.
        // Sung pop lines give their commonest bar 26 and repeat a bar four on 23 times. The
        // bands sit between what the writer does now and what it did then, and the lower
        // one guards the other way: a section in which nothing ever came back would have
        // nothing in it to recognise.
        let (mut recurring, mut pairs, mut commonest, mut bars) = (0, 0, 0, 0);
        let mut one_bar_figures = 0;
        for seed in 1..=16u64 {
            let rhythms = bar_rhythms(seed);
            // Statement, continuation, statement, release: the third phrase opens exactly as
            // the first did, which is the section's figure coming back.
            assert_eq!(rhythms[8..10], rhythms[0..2], "seed {seed}");
            one_bar_figures += usize::from(rhythms[0] == rhythms[1]);
            for bar in 4..16 {
                pairs += 1;
                recurring += usize::from(rhythms[bar] == rhythms[bar - 4]);
            }
            let mut counts = std::collections::BTreeMap::new();
            for rhythm in &rhythms {
                *counts.entry(rhythm).or_insert(0usize) += 1;
            }
            commonest += counts.values().max().copied().unwrap_or(0);
            bars += rhythms.len();
        }
        assert!(
            one_bar_figures <= 1,
            "{one_bar_figures} of 16 takes answer the call with the call"
        );
        let recurring = 100.0 * recurring as f64 / pairs as f64;
        assert!(
            (8.0..50.0).contains(&recurring),
            "{recurring:.1}% of bars have the rhythm of the bar four before"
        );
        let commonest = 100.0 * commonest as f64 / bars as f64;
        assert!(
            commonest < 43.0,
            "the commonest bar rhythm is {commonest:.1}% of a section"
        );
    }

    #[test]
    fn the_line_crosses_bar_lines_and_some_phrases_are_led_into() {
        // A figure's cells begin and end inside their own bar, so no note was ever held
        // across a bar line and every phrase entered where the one before it had. Both are
        // choices now, and neither is made every time: an anticipation heard in every take
        // and a pickup into every phrase would be the same uniformity moved somewhere else.
        let (mut held_over, mut takes_holding, mut led_in, mut phrases) = (0, 0, 0, 0);
        for seed in 1..=32u64 {
            let (frame, parts) = lead("@axis", 16, seed, |_| {}).draft();
            let lead = part(&parts, "lead");
            let bar = frame.grid.bar_ticks().raw();
            let beat = frame.grid.signature.beat_ticks();
            let held = lead
                .notes
                .iter()
                .filter(|note| {
                    let last = note.start.raw() + note.length.raw() - 1;
                    note.start.raw() / bar != last / bar
                })
                .count();
            held_over += held;
            takes_holding += usize::from(held > 0);
            for phrase in frame.sections[0].phrases.iter().skip(1) {
                let start = frame.grid.bar_ticks() * phrase.start_bar as i64;
                phrases += 1;
                led_in += usize::from(
                    lead.notes
                        .iter()
                        .any(|note| note.start >= start - beat && note.start < start),
                );
            }
        }
        assert!(held_over > 0, "no note is held across a bar line");
        assert!(
            (4..=28).contains(&takes_holding),
            "{takes_holding} of 32 takes hold a note across a bar line"
        );
        assert!(
            led_in * 5 > phrases && led_in * 5 < phrases * 4,
            "{led_in} of {phrases} phrases are led into by a pickup"
        );
    }

    #[test]
    fn a_planned_arrival_keeps_the_answers_final_contour_degree() {
        let mut figure = figure_of(&[(0, 0), (2, 1), (4, 2), (8, 3), (12, 1), (15, -1)]);
        melody_rhythm::close_phrase(Grid::default(), &mut figure, melody_rhythm::Ending::Open);
        assert_eq!(figure.cells.last().unwrap().degree, -1);
    }

    #[test]
    fn written_rhythm_keeps_its_late_attacks_at_a_phrase_ending() {
        let (frame, parts) = lead("@axis", 4, 0, |lead| {
            lead.rhythm = crate::rhythm::Pattern::parse(".X......x..o...x");
        })
        .draft();
        let lead = part(&parts, "lead");
        for bar in 0..4 {
            assert_eq!(bar_steps(&frame, lead, bar), [1, 8, 11, 15]);
        }
    }

    #[test]
    fn a_written_rhythms_last_note_is_held_to_the_end_of_its_phrase() {
        // The breath had nowhere to go when the last attack was inside the last beat, and left
        // one step of the note.
        for (rhythm, held) in [
            ("x...x...x...x...", 4),
            ("x.......x.....x.", 2),
            ("x...x......x....", 5),
            ("x...............", 16),
        ] {
            for seed in 0..8 {
                let (frame, parts) = lead("@axis", 8, seed, |lead| {
                    lead.rhythm = crate::rhythm::Pattern::parse(rhythm);
                    lead.gate = 1.0;
                })
                .draft();
                let lead = part(&parts, "lead");
                for phrase in &frame.sections[0].phrases {
                    let end = frame.grid.bar_ticks() * phrase.end_bar() as i64;
                    let last = lead
                        .notes
                        .iter()
                        .rfind(|note| note.start < end)
                        .expect("the phrase played");
                    assert_eq!(
                        last.length,
                        frame.grid.tick_of(held),
                        "`{rhythm}` seed {seed}, phrase ending at bar {}",
                        phrase.end_bar()
                    );
                    assert_eq!(last.start + last.length, end);
                }
            }
        }
    }

    #[test]
    fn a_written_rhythm_longer_than_a_bar_runs_on_over_the_bar_lines() {
        let onsets = |rhythm: &str, bars: usize, motif: &[i32]| {
            let mut song = lead("@axis", bars, 3, |lead| {
                lead.rhythm = crate::rhythm::Pattern::parse(rhythm);
            });
            song.settings.motif = motif.to_vec();
            let (frame, parts) = song.draft();
            let lead = part(&parts, "lead");
            (0..bars)
                .map(|bar| bar_steps(&frame, lead, bar))
                .collect::<Vec<_>>()
        };
        // Phrases of three bars and of two do not start on the rhythm's own first bar.
        for (rhythm, bars) in [
            ("x...x...x...x... | x.....x.........", 8),
            ("x...x...x...x... | x.....x.........", 5),
            ("x.x.x.x......... | ..x...x...x..... | x...........x...", 10),
            // A bar with nothing in it is a bar of rest, first or last.
            ("x...x...x...x... | ................", 8),
            ("................ | x...x...x...x...", 8),
            // Not a whole number of bars: it comes round over the bar line.
            ("x..x..x..x..x..x..x..x..", 7),
        ] {
            let pattern = crate::rhythm::Pattern::parse(rhythm).unwrap();
            let expected: Vec<Vec<usize>> = (0..bars)
                .map(|bar| {
                    (0..16)
                        .filter(|step| pattern.at(bar * 16 + step).is_some())
                        .collect()
                })
                .collect();
            for motif in [&[][..], &[0, 2, 4, 2]] {
                assert_eq!(onsets(rhythm, bars, motif), expected, "`{rhythm}`");
            }
        }
        // One that fits inside a bar still starts again with each bar.
        assert_eq!(onsets("x.....", 4, &[]), vec![vec![0, 6, 12]; 4]);
    }

    #[test]
    fn a_prepared_tension_has_an_in_scale_stepwise_resolution() {
        let frame = Song::default().frame();
        let chord = crate::theory::chord::Chord::parse("C").unwrap();
        let scale = ChordScale::new(frame.sections[0].key, chord);
        let resolution = tension_resolution(&scale, chord, 65).expect("F can resolve over C");
        assert!(chord.contains_midi(resolution));
        assert!((1..=2).contains(&(resolution - 65).abs()));
        assert_eq!(
            tension_resolution(&scale, chord, 61),
            None,
            "a chromatic tone was admitted"
        );
        assert_eq!(
            tension_resolution(&scale, chord, 60),
            None,
            "a chord tone is not a tension"
        );
    }

    #[test]
    fn generated_accented_tensions_are_prepared_and_resolved() {
        let mut resolved = 0;
        for seed in 0..64 {
            let mut song = lead("| IV | I | IV | I |", 4, seed, |lead| {
                lead.rhythm = crate::rhythm::Pattern::parse("x.x.x.x.x.x.x.x.");
            });
            song.settings.mood.tension = 1.0;
            let (frame, parts) = song.draft();
            let section = &frame.sections[0];
            let lead = part(&parts, "lead");
            for notes in lead.notes.windows(3) {
                let at = notes[1].start - section.start;
                if at.raw() % frame.grid.bar_ticks().raw() != 0 {
                    continue;
                }
                let chord = section.chord_at(at).unwrap().chord;
                if chord.contains_midi(i32::from(notes[1].pitch)) {
                    continue;
                }
                resolved += 1;
                assert_eq!(notes[0].pitch, notes[1].pitch, "a tension was not prepared");
                assert!(
                    chord.contains_midi(i32::from(notes[2].pitch)),
                    "a tension was not resolved"
                );
                assert!(
                    (1..=2)
                        .contains(&(i32::from(notes[2].pitch) - i32::from(notes[1].pitch)).abs())
                );
            }
        }
        assert!(
            resolved >= 4,
            "only {resolved} prepared tensions in 64 takes"
        );
    }

    #[test]
    fn a_dressed_figure_is_the_sections_rhythm_saying_the_pieces_line() {
        let germ = figure_of(&[(0, 0), (2, 2), (4, 4), (6, 2)]);

        // The same number of notes wears the contour exactly.
        let even = dressed(&figure_of(&[(0, 9), (1, 9), (3, 9), (7, 9)]), &germ);
        assert_eq!(
            even.cells
                .iter()
                .map(|cell| cell.degree)
                .collect::<Vec<_>>(),
            [0, 2, 4, 2]
        );
        // And keeps every rhythmic fact its own.
        assert_eq!(
            even.cells.iter().map(|cell| cell.step).collect::<Vec<_>>(),
            [0, 1, 3, 7]
        );

        // A busier section fills the line in: the contour's corners survive at the ends and the
        // extra notes interpolate, so the walk between them is by smaller intervals, not new ones.
        let busy = dressed(
            &figure_of(&[(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0)]),
            &germ,
        );
        let degrees: Vec<i32> = busy.cells.iter().map(|cell| cell.degree).collect();
        assert_eq!(degrees.first(), Some(&0));
        assert_eq!(degrees.last(), Some(&2));
        assert_eq!(*degrees.iter().max().unwrap(), 4, "the peak survives");
        for pair in degrees.windows(2) {
            assert!(
                (pair[1] - pair[0]).abs() <= 2,
                "{degrees:?} leaps where the germ stepped"
            );
        }

        // A sparser one says it in fewer words, ends included.
        let sparse = dressed(&figure_of(&[(0, 0), (4, 0)]), &germ);
        let degrees: Vec<i32> = sparse.cells.iter().map(|cell| cell.degree).collect();
        assert_eq!(degrees, [0, 2]);

        // No busier than the germ, a section says notes the germ wrote and nothing between
        // them — so a note the germ said twice is said twice, where interpolating between its
        // neighbours made a slope of it and the stammer rule then made a step of the slope.
        let recited = dressed(
            &figure_of(&[(0, 9), (2, 9), (4, 9), (6, 9)]),
            &figure_of(&[(0, 0), (1, 0), (2, 1), (3, 1), (4, 3)]),
        );
        assert_eq!(
            recited
                .cells
                .iter()
                .map(|cell| cell.degree)
                .collect::<Vec<_>>(),
            [0, 0, 1, 3]
        );

        // A germ with no line in it dresses nothing.
        let own = figure_of(&[(0, 3), (2, 5)]);
        assert_eq!(
            dressed(&own, &figure_of(&[(0, 7)])).cells[0].degree,
            3,
            "a one-note germ leaves the section its own figure"
        );
    }

    #[test]
    fn a_verse_and_a_chorus_are_two_statements_of_one_tune() {
        // The germ: every section's figure wears one take-level contour. Two clips with the same
        // written rhythm and the same intensity, in stretches with different labels, therefore
        // state the same figure, and the shape survives to the notes — the *pitches* may sit at
        // different heights, because each hangs the figure on its own skeleton, but the
        // intervals inside the opening bar are the same intervals.
        let shape_of = |section: &'static str| -> Vec<i64> {
            let mut song = lead("@axis", 4, 0, |lead| {
                lead.rhythm = crate::rhythm::Pattern::parse("x.x.x.x.x.......");
            });
            song.intensity = 0.7;
            song.section = (section, 1);
            let (frame, parts) = song.draft();
            let notes = notes_of(part(&parts, "lead"));
            let bar = frame.grid.bar_ticks().raw();
            let opening: Vec<i64> = notes
                .iter()
                .filter(|(start, ..)| *start < bar)
                .map(|(_, pitch, ..)| i64::from(*pitch))
                .collect();
            opening.windows(2).map(|pair| pair[1] - pair[0]).collect()
        };
        let verse = shape_of("verse");
        assert!(!verse.is_empty(), "the verse played nothing");
        assert_eq!(
            verse,
            shape_of("chorus"),
            "two sections, two different tunes"
        );
    }

    #[test]
    fn a_given_motif_is_the_tune_every_section_says() {
        // `motif` hands the germ over instead of drawing it: four onsets wearing four degrees
        // wear them one for one, so the opening bar rises where the motif rises and falls where
        // it falls — whatever stretch the clip is written into.
        let shape_of = |section: &'static str| -> Vec<i64> {
            let mut song = lead("@axis", 4, 0, |lead| {
                lead.rhythm = crate::rhythm::Pattern::parse("x.x.x.x.........");
            });
            song.settings.motif = vec![0, 2, 4, 2];
            song.section = (section, 1);
            let (frame, parts) = song.draft();
            let notes = notes_of(part(&parts, "lead"));
            let bar = frame.grid.bar_ticks().raw();
            let opening: Vec<i64> = notes
                .iter()
                .filter(|(start, ..)| *start < bar)
                .map(|(_, pitch, ..)| i64::from(*pitch))
                .collect();
            opening
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).signum())
                .collect()
        };
        assert_eq!(
            shape_of("verse"),
            [1, 1, -1],
            "the verse does not sing the motif"
        );
        assert_eq!(
            shape_of("chorus"),
            [1, 1, -1],
            "the chorus does not sing the motif"
        );
    }

    #[test]
    fn a_variation_is_still_the_figure_and_every_kind_of_it_is_reachable() {
        // Three operations were every answer the composer had, and a listener hears a list. The
        // three that joined — retrograde, the ornament, the late entry — each have a shape only
        // they produce, which is what this looks for; and whatever is drawn, the result is still
        // a playable figure inside the original's own span.
        let figure = Motif {
            cells: vec![
                Cell {
                    step: 0,
                    accent: Accent::Strong,
                    length: 2,
                    degree: 0,
                },
                Cell {
                    step: 2,
                    accent: Accent::Normal,
                    length: 2,
                    degree: 1,
                },
                Cell {
                    step: 4,
                    accent: Accent::Normal,
                    length: 4,
                    degree: 2,
                },
                Cell {
                    step: 8,
                    accent: Accent::Normal,
                    length: 4,
                    degree: 1,
                },
            ],
        };
        let mut seen = std::collections::BTreeSet::new();
        let (mut raised, mut lowered, mut ornamented, mut late) = (false, false, false, false);
        for seed in 0..64u64 {
            let mut rng = Rng::stream(seed, &[RngKey::Word("vary")]);
            let (varied, inflection) = vary_rhythm(&figure, &mut rng);
            assert!(
                varied.cells.len() >= 2,
                "seed {seed} left too little figure"
            );
            for cell in &varied.cells {
                assert!(cell.length >= 1, "seed {seed} wrote a zero-length cell");
                assert!(
                    cell.step + cell.length <= 12,
                    "seed {seed} ran past the figure's own span"
                );
            }
            raised |= inflection > 0;
            lowered |= inflection < 0;
            if varied.cells.len() > figure.cells.len() {
                ornamented = true;
            }
            if varied.cells.len() == 3 && varied.cells[0].step == 2 {
                late = true;
            }
            seen.insert((
                inflection,
                varied
                    .cells
                    .iter()
                    .map(|cell| (cell.step, cell.length, cell.degree))
                    .collect::<Vec<_>>(),
            ));
        }
        assert!(
            raised && lowered,
            "the phrase's inflections are unreachable"
        );
        assert!(ornamented, "the ornament is unreachable");
        assert!(late, "the late entry is unreachable");
        assert!(
            seen.len() >= 5,
            "only {} distinct variations in sixty-four draws",
            seen.len()
        );
    }

    #[test]
    fn a_chord_change_inside_a_bar_is_joined_like_a_bar_line() {
        // The last of the anchor faults. The figure is written in scale steps from each chord's
        // structural pitch, so a chord change *inside* a bar moved the anchor under a figure that
        // was mid-flight — the same fault the bar line had before `join_offset`, surviving there
        // because the presets' charts are all one chord to the bar and nothing measured it. A
        // busy written chart meets it head on.
        let (mut across, mut inside) = (Vec::new(), Vec::new());
        for seed in 1..=16u64 {
            let (frame, parts) = lead("| I V | vi IV | I vi | ii V |", 8, seed, |_| {}).draft();
            let lead = part(&parts, "lead");
            let section = &frame.sections[0];
            let bar = frame.grid.bar_ticks().raw();
            let mut notes = lead.notes.clone();
            notes.sort_by_key(|note| note.start.raw());
            for pair in notes.windows(2) {
                let step = (i32::from(pair[1].pitch) - i32::from(pair[0].pitch)).abs();
                if step == 0 || pair[0].start.raw() / bar != pair[1].start.raw() / bar {
                    continue;
                }
                let a = section.event_index_at(pair[0].start - section.start);
                let b = section.event_index_at(pair[1].start - section.start);
                if a == b {
                    inside.push(step);
                } else {
                    across.push(step);
                }
            }
        }
        let mean = |v: &[i32]| v.iter().map(|s| f64::from(*s)).sum::<f64>() / v.len().max(1) as f64;
        assert!(
            across.len() >= 30,
            "only {} intervals cross a mid-bar change",
            across.len()
        );
        // The same bound the bar-line statistic is held to: crossings in line with the rest of
        // the line rather than wider.
        assert!(
            mean(&across) < mean(&inside) * 1.4,
            "a mid-bar chord change costs {:.2} semitones against {:.2} inside one chord",
            mean(&across),
            mean(&inside)
        );
    }

    #[test]
    fn a_section_of_any_length_ends_its_phrase() {
        // `closes_phrase`: the section's own last bar closes, whatever number it carries. A
        // six-bar verse used to run its figure straight over its own edge — no cadence and no
        // breath, because only `bar % 4 == 3` closed — so the melody's last note could be a
        // passing tone hanging over the bar line into the next section.
        let mut breathed = 0;
        for seed in 1..=8u64 {
            let (frame, parts) = lead("@axis", 6, seed, |_| {}).draft();
            let lead = part(&parts, "lead");
            let section = &frame.sections[0];
            let last = lead
                .notes
                .iter()
                .max_by_key(|note| note.start.raw())
                .expect("the lead played");
            let event = section
                .chord_at(last.start - section.start)
                .expect("a chord under the last note");
            assert!(
                event.chord.contains_midi(i32::from(last.pitch)),
                "seed {seed}: the phrase ended on {} which is not in {}",
                last.pitch,
                event.chord
            );
            let beat = frame.grid.signature.ticks_per_beat();
            if last.start + last.length + beat <= section.length {
                breathed += 1;
            }
        }
        // The breath is `breath`'s business and a note that starts inside the last beat has no
        // room for one, so it is most seeds rather than all of them.
        assert!(
            breathed >= 4,
            "only {breathed} of 8 seeds let the section's last phrase go"
        );
    }

    #[test]
    fn a_leap_is_filled_in_and_only_a_falling_step_carries_on() {
        // The regularities of `crate::melodic`. A memoryless walk has neither, and the
        // composer's line had neither: it drew every move from the same table whatever it had
        // just done.
        assert_eq!(
            shaped(3, 2, false, false),
            -2,
            "a leap up is answered downward"
        );
        assert_eq!(shaped(-3, 1, false, false), 1, "and a leap down, upward");
        assert_eq!(
            shaped(2, 3, false, false),
            -2,
            "what fills a gap is a step, not a leap back"
        );
        // Step inertia belongs to a falling line, and only when the roll says so: a rising
        // step is followed by whatever was drawn.
        assert_eq!(
            shaped(-1, 1, false, true),
            -1,
            "a step down carries on down"
        );
        assert_eq!(shaped(-1, 1, false, false), 1);
        assert_eq!(shaped(1, -1, false, true), -1, "a step up has no inertia");
        assert_eq!(shaped(1, 1, false, true), 1);
        // A drawn leap after a step goes where it was drawn. Redirecting those too would leave a
        // figure that started downward with nothing able to turn it round.
        assert_eq!(shaped(-1, 3, false, true), 3);
        // The gap-fill is not absolute, a repeated note is always allowed, and the first move
        // of a figure has nothing to answer.
        assert_eq!(shaped(3, 2, true, false), 2);
        assert_eq!(shaped(3, 0, false, false), 0);
        assert_eq!(shaped(0, 3, false, true), 3);
    }

    #[test]
    fn a_figure_that_has_wandered_is_turned_back() {
        // Regression to the mean, and the reason it is here: inertia gives the walk a direction,
        // and a walk with a direction meets the clamp and stands there repeating one note.
        assert_eq!(toward_middle(WANDER, 1), -1);
        assert_eq!(toward_middle(-WANDER, -2), 2);
        // Near the anchor it says nothing at all, and it never turns a move already coming home.
        assert_eq!(toward_middle(0, 3), 3);
        assert_eq!(toward_middle(WANDER, -1), -1);
    }

    #[test]
    fn a_restated_figure_joins_where_the_last_bar_left_off() {
        // Offsets paired with the pitch the figure's first note would land on. The join wants a
        // step, and the tie-break wants the smallest shift so the figure stays on its anchor.
        assert_eq!(join_offset(60, &[(-1, 55), (0, 59), (1, 64)]), 0);
        assert_eq!(join_offset(60, &[(-1, 62), (0, 67), (1, 71)]), -1);
        // A landing on the very note the last bar ended on loses to a step away from it: the
        // smoothest join available is always the one that does not move, and taking it outright
        // restated a third of all bars from a repeated note.
        assert_eq!(join_offset(60, &[(-1, 60), (0, 62), (1, 67)]), 0);
        // A minor third ties with it and wins on the smaller shift; a major third or anything
        // wider loses, and the bar starts on the note the last one ended on.
        assert_eq!(join_offset(60, &[(-1, 60), (0, 63), (1, 67)]), 0);
        assert_eq!(join_offset(60, &[(-1, 60), (0, 64), (1, 67)]), -1);
        assert_eq!(join_offset(60, &[(-1, 60), (0, 67), (1, 69)]), -1);
    }

    #[test]
    fn a_repeat_the_range_made_is_unstuck_and_a_drawn_one_never_reaches_it() {
        // Near the edge of the range `shift_within` shrinks intervals, and two cells asking for
        // different degrees can arrive on one pitch — a repeat nobody drew, at the top of the
        // figure's arch. The move goes the way the figure was going, and turns back only at the
        // very edge, where that direction has no room left.
        let frame = Song::default().frame();
        let scale = ChordScale::of_key(frame.sections[0].key);
        let (low, high) = Role::Melody.range();
        let moved = unstick(&scale, 76, 1, low, high);
        assert!(moved > 76, "going up with room above moves up: {moved}");
        assert!(scale.contains(PitchClass::new(moved)));
        // At the ceiling the intended direction has no room, so the note steps back instead —
        // still not a repeat, which is the whole point.
        let at_top = unstick(&scale, high, 1, low, high);
        assert!(
            at_top < high,
            "at the ceiling the walk turns back: {at_top}"
        );
        // A window of one note has nowhere to go at all, and says so.
        assert_eq!(unstick(&scale, 60, 1, 60, 60), 60);
    }

    #[test]
    fn the_tune_moves_mostly_by_step() {
        // The measurement the whole of `crate::melodic` is about, held at the size of one piece.
        // Before the rules above, a third of every melodic interval the composer wrote was a
        // fourth or wider — an arpeggio's distribution rather than a tune's.
        let mut intervals: Vec<i32> = Vec::new();
        for seed in 0..4u64 {
            let (_, parts) = lead("@axis", 8, seed, |_| {}).draft();
            let lead = part(&parts, "lead");
            let mut notes = lead.notes.clone();
            notes.sort_by_key(|note| note.start.raw());
            intervals.extend(
                notes
                    .windows(2)
                    .map(|pair| i32::from(pair[1].pitch) - i32::from(pair[0].pitch)),
            );
        }
        assert!(intervals.len() >= 64, "too few notes to say anything");

        let wide = intervals.iter().filter(|i| i.abs() >= 5).count();
        assert!(
            wide * 4 <= intervals.len(),
            "{wide} of {} intervals are a fourth or wider",
            intervals.len()
        );
        let mean = intervals.iter().map(|i| i.abs()).sum::<i32>() as f32 / intervals.len() as f32;
        assert!(
            mean < 3.0,
            "the mean melodic interval is {mean:.2} semitones"
        );
    }

    #[test]
    fn a_figure_too_wide_for_the_range_shrinks_rather_than_folding() {
        // Folding moves a note a whole octave, which is a wider leap than any figure asks for and
        // usually in the opposite direction to the one it was going.
        let frame = Song::default().frame();
        let section = &frame.sections[0];
        let (low, high) = Role::Melody.range();
        let anchor = high - 2;
        let pitch = shift_within(&ChordScale::of_key(section.key), anchor, 6, low, high);
        assert!(
            (low..=high).contains(&pitch),
            "{pitch} is outside the range"
        );
        assert!(
            pitch > anchor - OCTAVE,
            "a figure reaching upward was folded an octave down: {pitch} from {anchor}"
        );
    }

    /// The lead's notes in every take the measurements are made over, each with its bar length.
    ///
    /// The measurement [`crate::melodic`] describes: eight-bar takes over several charts, keys
    /// and styles at four seeds each, verse and chorus intensities alternating. The seeds count
    /// from one, as a clip's do.
    fn takes() -> Vec<(i64, Vec<Draft>)> {
        let mut takes = Vec::new();
        use crate::PerformanceStyle::{Chiptune, CityPop, Orchestral, PopBand, Rock};
        for (key, chart, style, mood) in [
            ("C major", "@axis", Some(Chiptune), "bright"),
            ("F major", "@royal-road", Some(PopBand), "bright"),
            ("A major", "@marusa", Some(CityPop), "funky"),
            ("E minor", "@canon", Some(Rock), "driving"),
            ("F major", "| I | vi | ii | V |", None, "neutral"),
            ("D minor", "| i | iv | v | i |", Some(Orchestral), "epic"),
        ] {
            for (seed, intensity) in (1..=4u64).zip([0.55, 0.95, 0.45, 0.9]) {
                let mut song = lead(chart, 8, seed, |_| {});
                song.key = key;
                song.intensity = intensity;
                song.section = (if intensity > 0.8 { "chorus" } else { "verse" }, 1);
                song.settings.style = style;
                song.settings.mood = crate::Mood::named(mood).unwrap();
                let (frame, parts) = song.draft();
                let mut notes = part(&parts, "lead").notes.clone();
                notes.sort_by_key(|note| note.start.raw());
                takes.push((frame.grid.bar_ticks().raw().max(1), notes));
            }
        }
        takes
    }

    /// Every melodic interval the lead writes over [`takes`], as the signed difference between
    /// consecutive pitches, and the ones that cross a bar line and the ones that do not.
    fn intervals() -> (Vec<i32>, Vec<i32>, Vec<i32>) {
        let (mut all, mut crossing, mut inside) = (Vec::new(), Vec::new(), Vec::new());
        for (bar, notes) in takes() {
            for pair in notes.windows(2) {
                let step = i32::from(pair[1].pitch) - i32::from(pair[0].pitch);
                all.push(step);
                match pair[0].start.raw() / bar == pair[1].start.raw() / bar {
                    true => inside.push(step),
                    false => crossing.push(step),
                }
            }
        }
        (all, crossing, inside)
    }

    #[test]
    fn the_tune_still_measures_like_a_tune() {
        // [`crate::melodic`] is a page of numbers with nothing checking them, and the constants in
        // this file are what it argues for: move `MOVE_WEIGHTS`, `shaped` or `join_offset` and the
        // page silently stops describing the composer. The bands are wide on purpose — this is
        // not a fingerprint, and taste is allowed to move inside them — but each one sits between
        // the figure that page reports and the figure it reports for the writer *before* those
        // rules existed, so a regression to an old shape cannot pass.
        let (all, crossing, inside) = intervals();
        let share = |count: usize| 100.0 * count as f64 / all.len() as f64;
        let mean = |steps: &[i32]| {
            let moved: Vec<i32> = steps.iter().copied().filter(|step| *step != 0).collect();
            moved.iter().map(|step| f64::from(step.abs())).sum::<f64>() / moved.len().max(1) as f64
        };

        // A third of every move being a fourth or wider is an arpeggio's distribution, not a
        // tune's. It was 34.3 per cent; sung pop lines leap 12 times in a hundred.
        let leaps = share(all.iter().filter(|step| step.abs() >= 5).count());
        assert!(
            leaps < 18.0,
            "a leap of a fourth or wider is {leaps:.1}% of the line"
        );

        // Steps were 31.4 per cent when the line was an arpeggio and 61 when it was a scale;
        // a sung line steps 42 times in a hundred. The band guards both directions: under 34 is
        // the arpeggio coming back and over 54 is the scale.
        let steps = share(
            all.iter()
                .filter(|step| (1..=2).contains(&step.abs()))
                .count(),
        );
        assert!(
            (34.0..54.0).contains(&steps),
            "{steps:.1}% of the line moves by a step"
        );
        assert!(steps > leaps, "the line leaps as readily as it steps");

        // A repeated note is a melodic move like any other, and in a sung line it is 29 of every
        // hundred. The writer was held to an eleven counted in Palestrina until the sixth pass,
        // and wrote 10. Under 18 is that coming back; over 38 is a line that has stopped going
        // anywhere.
        let repeats = share(all.iter().filter(|step| **step == 0).count());
        assert!(
            (18.0..38.0).contains(&repeats),
            "{repeats:.1}% of the line stands still"
        );

        // 3.89 before any of the passes; 2.97 in sung pop with repetitions removed.
        assert!(mean(&all) < 3.3, "the mean interval is {:.2}", mean(&all));

        // The figure used to restart from its anchor every bar, so the join between one bar and
        // the next was whatever fell out of the difference between two structural pitches and
        // nothing had chosen it: a mean of 4.24 against 3.10 inside a bar. A sung line does move
        // more across a bar line than inside one — 3.51 against 2.81 — but by a quarter, not by
        // a third and more.
        let (across, within) = (mean(&crossing), mean(&inside));
        assert!(
            across < within * 1.4,
            "a bar line costs {across:.2} semitones against {within:.2} inside one"
        );
    }

    #[test]
    fn the_tune_moves_the_way_a_sung_line_does() {
        // The sixth pass of `crate::melodic`: what a note does given the one before it, which a
        // table of intervals cannot say. Each band sits between what the writer does now and
        // what it did before that pass.
        let (mut leapt, mut carried) = (0, 0);
        let (mut said, mut said_again, mut moved, mut then_said) = (0, 0, 0, 0);
        let mut spans = Vec::new();
        for (_, notes) in takes() {
            let pitches: Vec<i32> = notes.iter().map(|note| i32::from(note.pitch)).collect();
            spans.push(pitches.iter().max().unwrap() - pitches.iter().min().unwrap());
            for trio in pitches.windows(3) {
                let (first, second) = (trio[1] - trio[0], trio[2] - trio[1]);
                if first.abs() >= LEAP {
                    leapt += 1;
                    carried += usize::from(second != 0 && second.signum() == first.signum());
                }
                if first == 0 {
                    said += 1;
                    said_again += usize::from(second == 0);
                } else {
                    moved += 1;
                    then_said += usize::from(second == 0);
                }
            }
        }
        let percent = |count: usize, of: usize| 100.0 * count as f64 / of.max(1) as f64;

        // After a leap of a fourth or more a sung line goes on the same way 17 times in a
        // hundred. The composer did 41 times.
        assert!(leapt >= 40, "only {leapt} leaps to measure");
        let carried = percent(carried, leapt);
        assert!(
            carried < 32.0,
            "{carried:.1}% of leaps are carried on the way they were made"
        );

        // A sung line recites: a repeated note follows a repeated note 48 times in a hundred and
        // follows a move 21 times. The composer's two figures were 14 and 11.
        let (recited, stopped) = (percent(said_again, said), percent(then_said, moved));
        assert!(
            recited > stopped + 8.0,
            "a repeat follows a repeat {recited:.1}% of the time and a move {stopped:.1}%"
        );

        // Eight bars of lead, where sixteen used to cover nineteen semitones and a sung line's
        // sixteen cover fourteen.
        let span = f64::from(spans.iter().sum::<i32>()) / spans.len() as f64;
        assert!(span < 14.5, "eight bars span {span:.1} semitones");
    }
}
