//! The bass line.
//!
//! Locked to the kick *pattern* rather than to the kick *part*: reading the groove keeps the two
//! together without making one part depend on another's notes, which is the rule the whole module
//! is built on. That is also why the arithmetic that reads a groove on the drums' grid rather than
//! the bass's own lives here and not with the kit — it is the bass following, not the drummer
//! leading.

use auris_core::time::Ticks;

use crate::PerformanceStyle;
use crate::frame::{Frame, SectionPlan};
use crate::rhythm::{DrumVoice, Grid};
use crate::rng::Rng;
use crate::spec::PartSpec;
use crate::theory::chord::Chord;
use crate::theory::chord_scale::ChordScale;
use crate::theory::pitch::{OCTAVE, PitchClass, fold_into};

use super::drums::accent_level;
use super::writer::{
    band_pushes, bar_stream, breath_before, density, lift_before, part_grid, phrase_shape, velocity,
};
use super::{Draft, ScoreSettings};

/// The octave a bass leaps to from `root`, staying inside `low..=high`.
///
/// Up where there is room and down where there is not, which is what a player does: the octave
/// above a high root is off the end of the instrument and the one below is right there.
///
/// It used to fold `root + OCTAVE` back into the range, and the range is exactly two octaves wide
/// with the roster's roots sitting in the upper one — so for every root from F upward the octave
/// above fell outside, `fold_into` subtracted it straight back, and the answer was the root
/// itself. The figure silently stopped being an octave for four of the seven diatonic degrees,
/// the subdominant and the dominant among them: the bass restruck the note it was already on
/// while the recipe said it was leaping.
fn octave_leap(root: i32, low: i32, high: i32) -> i32 {
    if root + OCTAVE <= high {
        root + OCTAVE
    } else if root - OCTAVE >= low {
        root - OCTAVE
    } else {
        // A range narrower than an octave holds no leap at all. Restriking the root is the honest
        // answer, and the only one left.
        root
    }
}

/// Voices a chord tone above or below its bass anchor when that octave fits the instrument.
fn voice_on_side(pitch: i32, root: i32, above: bool, low: i32, high: i32) -> i32 {
    let preferred = |pitch| if above { pitch > root } else { pitch < root };
    let step = if above { OCTAVE } else { -OCTAVE };
    let mut candidate = pitch;
    while !preferred(candidate) {
        candidate += step;
        if !(low..=high).contains(&candidate) {
            return pitch;
        }
    }
    candidate
}

/// The shape of a bass line through a bar.
///
/// Same reason as [`CompFigure`](super::comp::CompFigure): the bass followed the kick and
/// alternated root and fifth, which is one bass line and not a choice of them. And the same
/// lifetime: one is drawn for a section and kept.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum BassFigure {
    /// The root, and nothing else. Solid, and what most of rock does.
    Root,
    /// The root, with the fifth on the one hit where the chord turns: the oldest bass line
    /// there is. See `answering_hit`.
    Fifth,
    /// The root, jumping an octave on the weak hits: the kick's own where it leaves the beat,
    /// and the half-beats where it never does. See `offbeat`.
    Octave,
    /// Root and fifth, stepping into the next chord on the last hit before it.
    Approach,
    /// A quarter-note line that reads the chord upward and steps into the next one: the walking
    /// bass. The one figure that does not follow the kick — the walk *is* the timekeeping, which
    /// is the whole reason a trio can play without one.
    Walk,
    /// A repeated root carrying the pulse, rather than a held root or an octave walk.
    Pulse,
}

impl BassFigure {
    /// The figure called `name` in any case, or `None` for a name the bass has no line for.
    fn named(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "root" => Some(Self::Root),
            "fifth" => Some(Self::Fifth),
            "octave" => Some(Self::Octave),
            "approach" => Some(Self::Approach),
            "walk" => Some(Self::Walk),
            "pulse" => Some(Self::Pulse),
            _ => None,
        }
    }
}

/// A section keeps its bass vocabulary while the chord changes underneath it. Density sets how
/// active the line is; style changes the relative likelihood of coherent ways to play it.
fn pick_figure(rng: &mut Rng, busy: f32, style: Option<PerformanceStyle>) -> BassFigure {
    const FIGURES: [BassFigure; 6] = [
        BassFigure::Root,
        BassFigure::Fifth,
        BassFigure::Approach,
        BassFigure::Octave,
        BassFigure::Walk,
        BassFigure::Pulse,
    ];
    let mut weights = [
        // Weighted where the comp weights its held chord, and for the comp's reason: a figure
        // lasts a whole section now, so drawing this one is whole notes for the whole of it.
        // At the neutral dial it was the likeliest line a bass could draw, and in a pop and
        // rock score corpus two sixteen-bar stretches in a hundred are played that way.
        0.1 + (1.0 - busy) * 0.8,
        1.0,
        0.2 + busy,
        0.2 + busy * 1.6,
        0.1 + busy * 1.3,
        0.2 + busy,
    ];
    let vocabulary = match style {
        Some(PerformanceStyle::JazzTrio) => [0.4, 0.6, 1.2, 0.3, 6.0, 0.3],
        Some(PerformanceStyle::CityPop) => [0.3, 0.8, 2.8, 1.6, 0.5, 0.7],
        Some(PerformanceStyle::Rock) => [0.5, 1.0, 0.8, 0.6, 0.15, 4.0],
        Some(PerformanceStyle::Ambient) => [6.0, 0.6, 0.5, 0.2, 0.15, 0.3],
        Some(PerformanceStyle::Orchestral) => [3.0, 1.2, 1.0, 0.5, 0.3, 0.8],
        Some(PerformanceStyle::Synthwave | PerformanceStyle::Chiptune) => {
            [0.3, 0.8, 0.6, 2.0, 0.15, 3.0]
        }
        Some(PerformanceStyle::PopBand) => [0.7, 1.2, 1.8, 0.7, 0.3, 1.6],
        // With no idiom named, the figures are weighted by what the bass lines of a pop and
        // rock score corpus play, where every one but the root-and-fifth pair used to be as
        // likely as its dial made it. The walk is an idiom of its own: quarter notes through
        // the third over a kit playing a backbeat is a jazz player sitting in, and a take
        // nobody asked for. The held root was one take in six, and two of the corpus's
        // intervals in a hundred are a bar long. The octave figure was one take in five and
        // put an octave leap into 15 intervals in a hundred, where the corpus leaps one in
        // five. And the pulse is the line those scores play most: 46 of their intervals in a
        // hundred are an eighth apart and 42 are the same note again, where these takes had
        // 22 and 28.
        None => [0.5, 1.0, 1.0, 0.4, 0.2, 2.5],
    };
    for (weight, preference) in weights.iter_mut().zip(vocabulary) {
        *weight *= preference;
    }
    FIGURES[rng.weighted(&weights)]
}

/// The pitches of a walking line: `count` beats over one chord, from its root toward the next.
///
/// A walking bass is a line rather than a series of answers, so it is built whole: beat one
/// states the root, the middle beats read the chord — third then fifth heading up to a chord
/// above, fifth then third heading down to one below, round again where there are beats left —
/// each placed in the octave nearest the note before it, and the last beat steps to one scale
/// note beside the next chord's root. What comes out is the root–third–fifth–approach of every
/// method book one way, and G–F–D–B into C the other, which is the same idea upside down.
///
/// With nowhere to go — the last chord of a piece — the last beat reads the chord like the
/// middle ones, because an approach into nothing is a question nobody answers.
fn walk_line(
    chord: &Chord,
    scale: &ChordScale,
    root: i32,
    target: Option<i32>,
    count: usize,
    low: i32,
    high: i32,
) -> Vec<i32> {
    let classes = chord.classes();
    let direction = target.map_or(1, |next| if next >= root { 1 } else { -1 });
    let mut line = Vec::with_capacity(count);
    let mut previous = root;
    for position in 0..count {
        let pitch = if position == 0 {
            root
        } else if position + 1 == count
            && let Some(next) = target
        {
            approach(scale, previous, next, low, high)
        } else {
            let others = classes.len().saturating_sub(1).max(1);
            let step = (position - 1) % others;
            // Read toward where the line is going: third then fifth on the way up is fifth
            // then third on the way down.
            let index = if direction >= 0 {
                1 + step
            } else {
                classes.len().saturating_sub(1 + step)
            };
            let class = classes.get(index).copied().unwrap_or(chord.root);
            climbing(class, previous, direction, low, high)
        };
        previous = pitch;
        line.push(pitch);
    }
    line
}

/// The octave of `class` nearest `previous`, inside the range. Ties break toward `direction`,
/// which is the way the walking line is heading.
fn climbing(class: PitchClass, previous: i32, direction: i32, low: i32, high: i32) -> i32 {
    let mut best = fold_into(class.midi(2), low, high);
    let mut nearest = i32::MAX;
    for octave in 0..9 {
        let pitch = class.midi(octave);
        if pitch < low || pitch > high {
            continue;
        }
        // Twice the distance, plus one against the line's direction: -d loses the tie to +d
        // heading up, and wins it heading down, and nothing else changes.
        let distance =
            (pitch - previous).abs() * 2 + i32::from((pitch - previous).signum() != direction);
        if distance < nearest {
            nearest = distance;
            best = pitch;
        }
    }
    best
}

/// One scale note beside `target`, for the last beat of a walking line.
///
/// A walking line does not land on the next chord's root — the next chord does that — it stops
/// one step beside it so that the change answers the line. The semitone wins where the scale
/// offers one, which is what puts a leading note under an arriving tonic; at the same distance
/// the side the line comes from wins; and the note the line is already standing on is taken only
/// when nothing else fits, because an approach that does not move is not approaching.
fn approach(scale: &ChordScale, previous: i32, target: i32, low: i32, high: i32) -> i32 {
    let side = if previous > target { 1 } else { -1 };
    let mut candidates = Vec::with_capacity(4);
    for distance in 1..=2 {
        for step in [side, -side] {
            candidates.push(target + step * distance);
        }
    }
    let mut fitting: Vec<i32> = candidates
        .into_iter()
        .filter(|pitch| (low..=high).contains(pitch) && scale.contains(PitchClass::new(*pitch)))
        .collect();
    if fitting.len() > 1 {
        fitting.retain(|pitch| *pitch != previous);
    }
    fitting
        .into_iter()
        .min_by_key(|pitch| (pitch - target).abs())
        .unwrap_or_else(|| fold_into(target, low, high))
}

/// Which hit of a chord's figure leaves the root for the fifth: the first one, after the
/// chord's own start, in the second half of the chord.
///
/// A root-and-fifth line is mostly root. It used to give the fifth to every hit off a beat,
/// and a kick is mostly off the beat: over basic-rock's kick the line was root, fifth, fifth in
/// every bar — a bass standing on the fifth and visiting the root. One hit answers, where the
/// bar turns, and the rest hold the chord down: root, root, fifth over that kick, root and
/// fifth on one and three over an eight-beat's.
fn answering_hit(onsets: &[usize], steps: usize) -> Option<usize> {
    onsets
        .iter()
        .position(|offset| *offset > 0 && *offset * 2 >= steps)
}

/// Whether `step` is the half-beat an octave line leaps on, over a kick that never leaves the
/// beat.
///
/// The halfway point of a simple beat, and the last third of one that divides in three — a
/// compound beat, or a triplet grid — because half of a dotted beat is a syncopation and not a
/// position the meter offers. A grid with nothing between its beats has none.
fn offbeat(grid: Grid, step: usize) -> bool {
    let beat = grid.steps_per_beat().max(1);
    let thirds = grid.signature.is_compound() || !beat.is_multiple_of(2);
    let at = if thirds && beat.is_multiple_of(3) {
        // Not `Grid::sub_beat_steps`, which divides by the meter: a triplet grid in simple time
        // has thirds too.
        beat - beat / 3
    } else {
        beat / 2
    };
    at > 0 && step % beat == at
}

/// How many bars a bass line's cell is: the bar that states the figure and the bar that turns
/// it. See [`Turn`].
///
/// Two, like the kit's cell: a bar that states the figure and a bar that says it again and
/// steps into what follows. With one figure for the section and nothing else, a bass wrote the
/// same bar sixteen times — the bar before it 99 times in a hundred, where the corpus lines
/// repeat the bar before them 39 times and the bar *two* before them 52.
const PICKUP_EVERY: usize = 2;

/// What the second bar of a bass line's cell does to the first.
///
/// One answer for a take — pick up into the next bar, or play the figure plain — left a line
/// that was its commonest bar 83 times in a hundred and never once dropped a note. The bass
/// lines of a pop and rock score corpus play their commonest bar 51 times in a hundred, and
/// the bars that depart from it add notes, drop them and do both about as often as each other:
/// 14, 14 and 20 in a hundred. So every second bar draws for itself, from those three and from
/// playing the bar plain.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Turn {
    /// The figure as it is.
    Plain,
    /// The figure, and a pickup on the last offbeat: see [`Grid::sub_beat_steps`].
    Add,
    /// The figure without its last hit, so the one before it rings on.
    Drop,
    /// The last hit moved onto the pickup.
    Move,
}

impl Turn {
    fn pick(rng: &mut Rng) -> Self {
        const TURNS: [Turn; 4] = [Turn::Plain, Turn::Add, Turn::Drop, Turn::Move];
        TURNS[rng.weighted(&[0.25, 0.22, 0.22, 0.31]).min(TURNS.len() - 1)]
    }
}

/// How many takes let a note go before the next: see `lift_before` and `breath_before`.
///
/// Half of them was the first figure, and over 24 seeds it measured as it should. Over 3,000
/// takes a line sounded 94 hundredths of the time, outside what the corpus's lines can be said
/// to do: 87, and between 83 and 90 whichever of its files are drawn. A lifting take sounds
/// 88 hundredths and a holding one all of it, so the corpus is mostly lifting takes.
const LIFTS: f32 = 0.85;

/// Where a bass puts a chord's root: the twelve notes from a fourth above the bottom of its
/// range, A1 to G♯2 for a bass nobody has moved.
///
/// The roots used to sit in the octave the part's octave names, C2 to B2, and a line averaged
/// E2 where the corpus's lines average D2 and reach G1 — two and a half semitones lower, well
/// outside the interval on their mean. A bass player takes A and B on the string below, not at
/// the top of the neck.
fn root_window(low: i32, high: i32) -> (i32, i32) {
    let floor = (low + 5).min(high);
    (floor, (floor + OCTAVE - 1).min(high))
}

/// What a root-and-fifth line is played on.
///
/// It was the kick and nothing else, and over the default groove that is one bar: the downbeat,
/// the half-beat after two and the half-beat after three. A third of all takes had it for
/// their commonest bar and 22 onset spacings in a hundred were a dotted quarter, where the
/// corpus lines have five and no such bar among their dozen commonest. What they play instead
/// is plainer: a note on every beat is the commonest bar of one line in ten, and a note on the
/// downbeat and the middle of the bar of one in twelve. The kick is still the likeliest
/// ground, because a rhythm section locked together is worth more than a figure.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Ground {
    /// Wherever the groove's kick is.
    Kick,
    /// Every beat.
    Beats,
    /// The downbeat and the middle of the bar: root, then fifth.
    Halves,
}

impl Ground {
    fn pick(rng: &mut Rng, busy: f32) -> Self {
        const GROUNDS: [Ground; 3] = [Ground::Kick, Ground::Beats, Ground::Halves];
        let weights = [1.0, 0.5, 0.1 + (1.0 - busy.clamp(0.0, 1.0)) * 0.5];
        GROUNDS[rng.weighted(&weights).min(GROUNDS.len() - 1)]
    }
}

/// The dial setting from which a pulse runs eighths rather than quarters, whatever the idiom.
///
/// Just under the middle, so a bass nobody has touched plays the eighths a pop bass plays. Rock
/// and the sequenced idioms run them at any setting.
const PULSE_EIGHTHS_FROM: f32 = 0.45;

/// The dial setting from which a root-and-fifth or an approach line runs eighths between the
/// kick's hits, rather than waiting for them.
///
/// Those two figures follow the kick, so how busy they were was the groove's decision and not
/// the dial's: an approach asked for at 0.88 over `open-rock` played 23 notes in eight bars,
/// where a pulse at 0.72 played 64. A drawn sparse ground stands aside here for the same reason.
const DRIVE_FROM: f32 = 0.7;

/// The dial setting from which the run into a new phrase is two sixteenths, not two eighths.
const QUICK_RUN_FROM: f32 = 0.66;

/// The scale note under `pitch`, a step away: what a line stands on before it steps up to it.
fn step_below(scale: &ChordScale, pitch: i32) -> Option<i32> {
    (1..=3)
        .map(|step| pitch - step)
        .find(|below| scale.contains(PitchClass::new(*below)))
}

/// The bass line.
///
/// Locked to the kick pattern rather than to the kick *part*: reading the groove keeps the two
/// together without making one part depend on another's notes.
pub(super) fn bass(
    settings: &ScoreSettings,
    frame: &Frame,
    section: &SectionPlan,
    index: usize,
    part: &PartSpec,
) -> Vec<Draft> {
    let (low, high) = part.range();
    let grid = part_grid(frame, part);
    let kick = crate::frame::groove_pattern(&settings.groove, DrumVoice::Kick);
    // Asked in ticks and answered on the *drums'* grid, not the bass's. A groove is read by index,
    // so a bass dividing its beats any other way would have wrapped the pattern partway through
    // the bar and followed a kick nobody was playing.
    //
    // Mapped onto the bar the same way the drummer maps it, too. Reading the raw index instead
    // wrapped a groove shorter than the bar and truncated one longer, so in every meter the
    // groove was not written for the bass followed a kick the kit was not striking.
    let drums = frame.grid;
    let drum_bar = drums.bar_ticks().raw().max(1);
    let own = crate::frame::groove_steps_per_beat(&settings.groove);
    let kick_at = |at: Ticks| {
        let step = drums.step_of(Ticks(at.raw().rem_euclid(drum_bar)));
        kick.at_in_bar(step, drums.steps_per_bar(), drums.steps_per_beat(), own)
            .is_some()
    };
    // Whether the kick is ever off the beat, as this part's grid hears it. An octave line leaps
    // on the hits between the beats, and a kick on the beats alone gives it none.
    let kick_leaves_the_beat =
        (0..grid.steps_per_bar()).any(|step| grid.weight(step) < 2 && kick_at(grid.tick_of(step)));
    let mut notes: Vec<Draft> = Vec::new();

    // How the part plays, drawn once for the section and kept over every chord in it.
    //
    // Per phrase was wrong, and wrong the way the comp's per-bar draw was: a player picks a line
    // and keeps it. Drawn again every four bars, not one sixteen-bar take in 432 kept one
    // figure, and four in five put four bars of whole notes beside four bars of something
    // busy — the busiest phrase of a take carried four times the notes of its sparsest, where
    // the corpus lines carry not quite twice. The comp was already drawing once a section, so
    // under one stretch of chords the keyboard held its figure and the bass changed players.
    let busy = density(settings, part, section);
    let mut choose = bar_stream(frame, part, section, "figure", 0);
    // Drawn whether or not somebody named one, so naming the figure a take already plays leaves
    // the rest of the take alone.
    let drawn_figure = pick_figure(&mut choose, busy, settings.style);
    let named_figure = part.figure.as_deref().and_then(BassFigure::named);
    let section_figure = named_figure.unwrap_or(drawn_figure);
    // Whether this player lets go before a syncopated hit or holds into it: a property of the
    // take, like the figure. See `lift_before`.
    let lifting = choose.chance(LIFTS);
    // Without a chosen idiom, a take can voice its fifth above or below the root, and keeps
    // that relationship throughout. Styled parts retain the register their vocabulary
    // establishes.
    let fifth_above = bar_stream(frame, part, section, "voicing", 0).chance(0.5);
    // The dial as it was set, for the things it switches rather than scales.
    let dial = part.density.unwrap_or_else(|| settings.mood.density());
    // Whether a line that follows the kick also drives between its hits. A rhythm somebody
    // wrote already says where its notes are.
    let driving = part.rhythm.is_none() && dial >= DRIVE_FROM;
    // What a root-and-fifth line is played on, for the section. A driving one is always the
    // kick's: the eighths under it already cover the beats and the halves.
    let ground = if driving {
        Ground::Kick
    } else {
        Ground::pick(&mut bar_stream(frame, part, section, "ground", 0), busy)
    };
    // Whether the chord in hand was pushed into by the one before it. See `band_pushes`.
    let mut pushed_in = false;

    for (position_in_section, event) in section.events.iter().enumerate() {
        let (root_low, root_high) = root_window(low, high);
        let root = fold_into(
            event.chord.bass_class().midi(part.octave),
            root_low,
            root_high,
        );
        // The chord's own fifth, read off the chord rather than assumed perfect and measured
        // from the chord's root rather than from a slash bass. A blind `root + 7` played F# over
        // a B diminished and a C over a G/F — notes in neither the chord nor the key.
        let fifth_class = event
            .chord
            .classes()
            .get(2)
            .copied()
            .unwrap_or(event.chord.root);
        let fifth = fold_into(fifth_class.midi(part.octave), low, high);

        let steps = grid.step_of(event.length).max(1);
        // The groove is written as one bar, so it is read modulo the bar rather than modulo its
        // own length — otherwise a meter that is not sixteen steps drifts against the drums.
        let per_bar = grid.steps_per_bar().max(1);
        let from = grid.step_of(event.start);
        let first = from % per_bar;
        // What a rhythm somebody wrote says at a step of this chord. Counted from the start of
        // the section and not of the bar, so one longer than a bar is heard to its end.
        let written_at = |offset: usize| {
            part.rhythm
                .as_ref()
                .and_then(|pattern| pattern.at_in_section(from + offset, per_bar))
        };
        let bar = from / per_bar;
        let fifth = if settings.style.is_none() {
            voice_on_side(fifth, root, fifth_above, low, high)
        } else {
            fifth
        };
        // Only the closing bar of a phrase may turn the established line into an approach,
        // and each closing bar asks for itself. A figure somebody named is not a suggestion.
        let mut figure = section_figure;
        if named_figure.is_none()
            && section.closes_phrase(bar)
            && matches!(figure, BassFigure::Root | BassFigure::Fifth)
            && bar_stream(frame, part, section, "turn", bar).chance(0.35)
        {
            figure = BassFigure::Approach;
        }

        // The figure decides how busy the line is as well as what it plays. Two lines that hit
        // the same beats and differ only on the weak ones are the same line to a listener.
        // A rhythm the user wrote replaces the figure's rhythm outright — the figure still
        // chooses the notes, which is the half of the job the field never claimed.
        let mut onsets: Vec<usize> = if part.rhythm.is_some() {
            (0..steps)
                .filter(|offset| written_at(*offset).is_some())
                .collect()
        } else {
            match figure {
                // One note under the chord, held: the sound of a bass player staying out of
                // the way.
                BassFigure::Root => Vec::new(),
                // Follow the kick, which is what locks a rhythm section together — or the
                // beats, or the two halves of the bar. See `Ground`. Past `DRIVE_FROM` the
                // eighths between those hits are struck as well.
                BassFigure::Fifth | BassFigure::Approach => (0..steps)
                    .filter(|offset| {
                        let at = (first + offset) % per_bar;
                        let beat = grid.steps_per_beat().max(1);
                        // Two notes a bar leave an approach figure one root and one way
                        // out of it, which is not mostly root: it takes the beats instead.
                        let ground = match (ground, figure) {
                            (Ground::Halves, BassFigure::Approach) => Ground::Beats,
                            (ground, _) => ground,
                        };
                        let grounded = match ground {
                            Ground::Kick => kick_at(event.start + grid.tick_of(*offset)),
                            Ground::Beats => at.is_multiple_of(beat),
                            Ground::Halves => {
                                at == 0 || ((per_bar / beat).is_multiple_of(2) && at * 2 == per_bar)
                            }
                        };
                        grounded || (driving && at.is_multiple_of(grid.sub_beat_steps()))
                    })
                    .collect(),
                // The kick and the beats: a busier, walking feel. The leaps are the kick's hits
                // between the beats, and over a kick that has none — house, an eight-beat,
                // half-time — the half-beats carry them, or the octave line would be the root
                // on every beat and never leap at all.
                BassFigure::Octave => (0..steps)
                    .filter(|offset| {
                        let at = (first + offset) % per_bar;
                        kick_at(event.start + grid.tick_of(*offset))
                            || at.is_multiple_of(grid.steps_per_beat().max(1))
                            || (!kick_leaves_the_beat && offbeat(grid, at))
                    })
                    .collect(),
                // Every beat and nothing else. The walk does not follow the kick because the
                // walk is the timekeeping: quarter notes whatever the groove is doing, which is
                // what the figure *is*.
                BassFigure::Walk => (0..steps)
                    .filter(|offset| {
                        ((first + offset) % per_bar).is_multiple_of(grid.steps_per_beat().max(1))
                    })
                    .collect(),
                BassFigure::Pulse => {
                    let division = if dial >= PULSE_EIGHTHS_FROM
                        || matches!(
                            settings.style,
                            Some(
                                PerformanceStyle::Rock
                                    | PerformanceStyle::Synthwave
                                    | PerformanceStyle::Chiptune
                            )
                        ) {
                        grid.sub_beat_steps()
                    } else {
                        grid.steps_per_beat().max(1)
                    };
                    (0..steps)
                        .filter(|offset| {
                            kick_at(event.start + grid.tick_of(*offset))
                                || (first + offset).is_multiple_of(division)
                        })
                        .collect()
                }
            }
        };
        // Always sound the chord's start, so a change of chord is heard whatever the figure —
        // except under a written rhythm, whose rests are part of the instruction even when it
        // is handed over to be varied: an offbeat house bass given a root on every downbeat
        // is a different figure, landing on the kick it was written to answer.
        // And except where the chord before pushed into this one: the change has been heard,
        // half a beat ago, and striking it again on the line is a stutter.
        if pushed_in {
            onsets.retain(|offset| *offset != 0);
        } else if part.rhythm.is_none() && !onsets.contains(&0) {
            onsets.insert(0, 0);
        }
        // The pickup: in every second bar the last half-beat steps into the bar after it. A
        // held root and a walk are left alone — the one is a player keeping out of the way and
        // the other approaches every chord already.
        //
        // Where a phrase closes the pickup is a run: two notes up the scale into the bar
        // after it, eighths, or sixteenths once the dial is past two thirds. A take that
        // picked up the same way every second bar wrote a bar and a half of different rhythms
        // in sixteen, where the corpus lines write five; the end of a phrase is where a bass
        // player says something else.
        //
        // The last third of a dotted beat rather than its half: a pickup a dotted eighth before
        // the line is a duplet against the eighths of a 6/8 bar.
        let half = grid.sub_beat_steps();
        let closing = section.closes_phrase(bar);
        // The push: the next chord's root, half a beat before its line and held over it. The
        // comp strikes the same change at the same moment — see `band_pushes` — and a bass
        // that waited for the line would be restriking the old root under the new chord. A
        // walk does not push: it is on every beat by definition.
        // A rhythm somebody wrote says where its notes are.
        let pushes_out = !part.exact_rhythm()
            && figure != BassFigure::Walk
            && steps > half
            && section
                .events
                .get(position_in_section + 1)
                .is_some_and(|next| {
                    next.start == event.end() && band_pushes(event, next, settings.mood.syncopation)
                })
            && !section.continues_chord(position_in_section + 1);
        let varies = !part.exact_rhythm()
            && (bar % PICKUP_EVERY == PICKUP_EVERY - 1 || closing)
            // A push is already the way into the next bar, and takes the same half-beat.
            && !pushes_out
            && !matches!(figure, BassFigure::Root | BassFigure::Walk)
            && first + steps == per_bar
            && steps > half;
        // Drawn for the bar, so each second bar of the section turns its own way, and drawn
        // whether or not the bar can vary, like every roll in this crate.
        let drawn = Turn::pick(&mut bar_stream(frame, part, section, "vary", bar));
        let turn = if varies { drawn } else { Turn::Plain };
        let stride = if dial >= QUICK_RUN_FROM {
            (half / 2).max(1)
        } else {
            half
        };
        // Saturating: a chord shorter than half a beat has no room for a pickup, and `varies`
        // already says so, but the step is named before that is asked.
        let pickup = steps.saturating_sub(half);
        // Only a bar that would have picked up runs: one that drew a dropped note drops it.
        // With every turn but the plain one running, 38 bar lines in a hundred were stepped
        // into, where the corpus's lines step into 26 and no more than 31.
        let running_up = closing && matches!(turn, Turn::Add | Turn::Move) && steps > 2 * stride;
        if running_up {
            // The run owns the end of the bar: nothing of the figure is struck inside it.
            onsets.retain(|offset| *offset < steps - 2 * stride);
            onsets.extend([steps - 2 * stride, steps - stride]);
        } else {
            // The last hit that is neither the chord's own start nor the pickup itself.
            let last_hit = onsets
                .iter()
                .rposition(|offset| *offset != 0 && *offset != pickup);
            if matches!(turn, Turn::Drop | Turn::Move)
                && let Some(index) = last_hit
            {
                onsets.remove(index);
            }
            if matches!(turn, Turn::Add | Turn::Move) && !onsets.contains(&pickup) {
                onsets.push(pickup);
                onsets.sort_unstable();
            }
        }
        let picking_up = running_up || matches!(turn, Turn::Add | Turn::Move);
        if pushes_out {
            onsets.retain(|offset| *offset < steps - half);
            onsets.push(steps - half);
        }
        // Stepping into whatever comes next, on the last hit before it: what the approach
        // figure does under every chord, and the pickup in its own bar.
        let approaching = figure == BassFigure::Approach || picking_up;

        // Where the next chord's root is, for a line that steps into it. The section's last
        // chord leads into whatever the section does.
        let target = section
            .events
            .get(position_in_section + 1)
            .map(|next| next.chord)
            .or(section.next_chord)
            .map(|next| fold_into(next.bass_class().midi(part.octave), root_low, root_high));

        // The whole walk at once, because a walking bass is a line rather than a series of
        // answers: each beat is chosen by where the last one was and where the next chord is,
        // and neither is a question one onset can answer for itself.
        let walk = (figure == BassFigure::Walk).then(|| {
            let scale = ChordScale::new(event.key, event.chord);
            walk_line(&event.chord, &scale, root, target, onsets.len(), low, high)
        });

        let last = onsets.len().saturating_sub(1);
        // The note that pushed into this chord is held to the first thing the chord plays for
        // itself, or through all of it.
        if pushed_in && let Some(held) = notes.last_mut() {
            let until = onsets
                .first()
                .map_or(event.length, |offset| grid.tick_of(*offset));
            held.length = (section.start + event.start + until - held.start).max(Ticks(1));
        }
        let answering = answering_hit(&onsets, steps);
        for (position, offset) in onsets.iter().enumerate() {
            let at = event.start + grid.tick_of(*offset);
            let next = onsets
                .get(position + 1)
                .map(|next| grid.tick_of(*next))
                .unwrap_or(event.length);
            let mut length = (next - grid.tick_of(*offset)).max(grid.step_ticks());
            // A rhythm somebody wrote keeps its notes as long as it spelled them: where it
            // wanted a rest it wrote one.
            if lifting
                && !part.exact_rhythm()
                && let Some(next) = onsets.get(position + 1)
                && let Some(boundary) = lift_before(grid, first + offset, first + next)
                    .or_else(|| breath_before(grid, first + offset, first + next))
            {
                length = grid.tick_of(boundary - (first + offset));
            }
            let strong = position == 0 || grid.weight(grid.step_of(at)) >= 2;
            // On the two halves of the bar the fifth answers once a cell, not once a bar:
            // root, root, root, fifth. Every bar would be a line standing on its fifth half
            // of the time.
            let answers = answering == Some(position)
                && (ground != Ground::Halves || bar % PICKUP_EVERY == PICKUP_EVERY - 1);
            let pitch = match figure {
                // Stepping into whatever comes next, on the last hit before it. A bass player
                // reaching for the next chord is the sound of a line going somewhere, and it is
                // the one thing here that needs to know what the next chord is.
                //
                // From inside the key, not a semitone below. A chromatic approach is what a jazz
                // player would reach for, but every other note this crate writes belongs to the
                // chord or to the key, and one part quietly breaking that would be a wrong note
                // to anybody reading the piano roll. Inside the scale the chord implies, so an
                // approach into a dominant does not walk through the degree it just altered.
                _ if pushes_out && position == last => target.unwrap_or(root),
                _ if approaching && position == last && last > 0 => target
                    .and_then(|next| {
                        let scale = ChordScale::new(event.key, event.chord);
                        step_below(&scale, next).map(|pitch| fold_into(pitch, low, high))
                    })
                    .unwrap_or(fifth),
                // The note before it in a run: one more step down the same scale.
                _ if running_up && position + 1 == last && last > 1 => target
                    .and_then(|next| {
                        let scale = ChordScale::new(event.key, event.chord);
                        let under = step_below(&scale, next)?;
                        step_below(&scale, under).map(|pitch| fold_into(pitch, low, high))
                    })
                    .unwrap_or(root),
                BassFigure::Root | BassFigure::Pulse => root,
                BassFigure::Fifth | BassFigure::Approach => {
                    if answers {
                        fifth
                    } else {
                        root
                    }
                }
                BassFigure::Octave => {
                    if strong {
                        root
                    } else {
                        octave_leap(root, low, high)
                    }
                }
                BassFigure::Walk => walk
                    .as_ref()
                    .and_then(|line| line.get(position))
                    .copied()
                    .unwrap_or(root),
            };
            // The strength somebody wrote. A figure of the bass's own has none, and neither has
            // a note it put where the written rhythm rests.
            let accent =
                written_at(*offset).map_or(1.0, |accent| accent_level(accent, settings.dynamics));
            notes.push(Draft {
                section: index,
                pitch: pitch.clamp(0, 127) as u8,
                velocity: (velocity(
                    grid.weight(grid.step_of(at)),
                    section.intensity,
                    settings.dynamics,
                ) * accent
                    * phrase_shape(grid, section, at, settings.dynamics))
                .clamp(0.05, 1.0),
                start: section.start + at,
                // Floored at a tick, not at a step. A step is often *longer* than the room left
                // in the chord — nine chords in a four-four bar leave 426 ticks and an eighth-note
                // grid asks for 480 — and flooring there put the note straight back over the
                // boundary the `min` had just brought it inside, so two chords' bass notes sounded
                // on top of each other. Every other writer in this crate floors at `Ticks(1)`,
                // which can never exceed a `min` that is itself a real length.
                length: length.min(event.end() - at).max(Ticks(1)),
            });
        }
        pushed_in = pushes_out;
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{Song, part};
    use crate::spec::{PartSpec, Role};

    #[test]
    fn fifth_voicings_keep_the_chord_tone_on_the_selected_side_when_it_fits() {
        let (low, high) = crate::spec::Role::Bass.range();
        for root in low..=high {
            for interval in [6, 7, 8] {
                let fifth = fold_into(root + interval, low, high);
                for above in [false, true] {
                    let pitch = voice_on_side(fifth, root, above, low, high);
                    assert!((low..=high).contains(&pitch));
                    assert_eq!(PitchClass::new(pitch), PitchClass::new(fifth));
                    let available = (low..=high).any(|candidate| {
                        PitchClass::new(candidate) == PitchClass::new(fifth)
                            && if above {
                                candidate > root
                            } else {
                                candidate < root
                            }
                    });
                    if available {
                        assert!(
                            if above { pitch > root } else { pitch < root },
                            "root {root}, fifth {fifth}, above {above}: got {pitch}"
                        );
                    }
                }
            }
        }
    }

    /// The bass alone for sixteen bars at `seed`, in `style`.
    fn line(seed: u64, style: Option<PerformanceStyle>) -> Song {
        let mut song = Song {
            seed,
            bars: 16,
            ..Song::with_parts([PartSpec::of_role("bass", Role::Bass)])
        };
        song.settings.style = style;
        song
    }

    #[test]
    fn a_bass_in_six_eight_stays_on_the_eighths_of_the_bar() {
        // Half of a dotted beat is a dotted eighth, so the pulse, the pickup and the run into a
        // new phrase were duplets against the three eighths the kit was counting.
        use crate::fixture::bar_steps;
        let mut pulsing = line(0, None);
        pulsing.meter = auris_core::TimeSignature::new(6, 8);
        pulsing.settings.groove = "six-eight".into();
        pulsing.settings.mood.syncopation = 0.0;
        pulsing.parts[0].subdivision = auris_core::Subdivision::Sixteenth;
        pulsing.parts[0].density = Some(0.5);
        pulsing.parts[0].figure = Some("pulse".into());
        let (frame, parts) = pulsing.draft();
        assert_eq!(
            bar_steps(&frame, part(&parts, "bass"), 0),
            vec![0, 2, 4, 6, 8, 10]
        );

        let mut picked_up = 0;
        for figure in ["root", "fifth", "octave", "approach", "walk", "pulse"] {
            for syncopation in [0.0, 1.0] {
                for seed in 0..16u64 {
                    let mut song = pulsing.clone();
                    song.seed = seed;
                    song.settings.mood.syncopation = syncopation;
                    song.parts[0].figure = Some(figure.into());
                    let (frame, parts) = song.draft();
                    let bass = part(&parts, "bass");
                    for bar in 0..16 {
                        let steps = bar_steps(&frame, bass, bar);
                        assert!(
                            steps.iter().all(|step| step.is_multiple_of(2)),
                            "{figure}, seed {seed}: bar {bar} plays {steps:?}"
                        );
                        picked_up += usize::from(figure == "fifth" && steps.contains(&10));
                    }
                }
            }
        }
        assert!(picked_up > 0, "no take picked up on the last eighth");
    }

    #[test]
    fn a_named_figure_is_played_whatever_the_seed_would_have_drawn() {
        use crate::fixture::{bar_steps, notes_of};
        assert_eq!(BassFigure::named(" WALK "), Some(BassFigure::Walk));
        assert_eq!(BassFigure::named("Pulse"), Some(BassFigure::Pulse));
        assert_eq!(BassFigure::named("slap"), None);

        for seed in 0..16u64 {
            let draw = |figure: Option<&str>| {
                let mut song = line(seed, None);
                song.settings.mood.syncopation = 0.0;
                song.parts[0].density = Some(0.5);
                song.parts[0].figure = figure.map(str::to_string);
                song.draft()
            };
            for (figure, stated) in [
                ("root", vec![0]),
                ("octave", vec![0, 4, 6, 8, 10, 12]),
                ("walk", vec![0, 4, 8, 12]),
                ("pulse", vec![0, 2, 4, 6, 8, 10, 12, 14]),
            ] {
                let (frame, parts) = draw(Some(figure));
                assert_eq!(
                    bar_steps(&frame, part(&parts, "bass"), 0),
                    stated,
                    "{figure}, seed {seed}"
                );
            }
            // A held root stays one through the bars that close a phrase, where a drawn one
            // may turn into an approach.
            let (frame, parts) = draw(Some("root"));
            for bar in 0..16 {
                assert_eq!(bar_steps(&frame, part(&parts, "bass"), bar), vec![0]);
            }
            // A name nobody knows is no name, and the take is the one the seed drew.
            let (_, plain) = draw(None);
            let (_, unknown) = draw(Some("slap"));
            assert_eq!(
                notes_of(part(&plain, "bass")),
                notes_of(part(&unknown, "bass")),
                "seed {seed}"
            );
        }
    }

    #[test]
    fn the_last_chord_of_a_section_approaches_the_chord_after_it() {
        // The axis ends on F. With nothing said about what follows, the line ends on its fifth;
        // told that G does, it ends a scale step under G.
        use crate::theory::chord::Quality;
        let mut song = line(0, None);
        song.bars = 4;
        song.settings.mood.syncopation = 0.0;
        // A rhythm with a hit after the first in every bar, so there is one to approach on.
        song.parts[0].rhythm = crate::rhythm::Pattern::parse("x...x...x...x...");
        song.parts[0].figure = Some("approach".into());
        let mut frame = song.frame();
        let last = |frame: &Frame| {
            let parts = crate::parts::write_parts(&song.settings, &song.parts, frame);
            PitchClass::new(i32::from(parts[0].notes.last().expect("notes").pitch))
        };
        assert_eq!(last(&frame), PitchClass::parse("C").unwrap());
        frame.sections[0].next_chord =
            Some(Chord::new(PitchClass::parse("G").unwrap(), Quality::Major));
        assert_eq!(last(&frame), PitchClass::parse("F").unwrap());
    }

    #[test]
    fn a_rhythm_handed_over_to_be_varied_turns_its_second_bars() {
        // The same written figure: exact, every bar is the figure; handed over, the bass turns
        // its second bars and closes its phrases the way it does its own figures, and the
        // figure's own hits stay where they were written in the bars it states plainly.
        use crate::fixture::bar_steps;
        let mut turned = 0;
        for seed in 0..16u64 {
            let bars = |vary: bool| {
                let mut song = line(seed, Some(PerformanceStyle::PopBand));
                song.parts[0].rhythm = crate::rhythm::Pattern::parse("x..x..x.x.......");
                song.parts[0].vary_rhythm = vary;
                let (frame, parts) = song.draft();
                (0..16)
                    .map(|bar| bar_steps(&frame, part(&parts, "bass"), bar))
                    .collect::<Vec<_>>()
            };
            let exact = bars(false);
            assert!(
                exact.iter().all(|bar| *bar == vec![0, 3, 6, 8]),
                "seed {seed}: {exact:?}"
            );
            let varied = bars(true);
            assert_eq!(varied[0], vec![0, 3, 6, 8], "seed {seed}");
            turned += usize::from(varied.iter().any(|bar| *bar != varied[0]));
        }
        assert!(turned >= 12, "{turned} of 16 takes ever turned a bar");
    }

    #[test]
    fn a_varied_offbeat_rhythm_keeps_its_rest_on_the_downbeat() {
        // A trial's house bass, ~~x~~~x~~~x~~~x~ handed over to be varied, came back with a
        // root on every downbeat: the chord-start note meant for the bass's own figures. A
        // written rest is an instruction whether or not the rhythm is varied; a push from the
        // bar before may still land there, since that is the figure turning, not restated.
        use crate::fixture::bar_steps;
        for seed in 0..16u64 {
            let mut song = line(seed, Some(PerformanceStyle::PopBand));
            song.parts[0].rhythm = crate::rhythm::Pattern::parse("..x...x...x...x.");
            song.parts[0].vary_rhythm = true;
            let (frame, parts) = song.draft();
            let bars: Vec<_> = (0..16)
                .map(|bar| bar_steps(&frame, part(&parts, "bass"), bar))
                .collect();
            assert_eq!(bars[0], vec![2, 6, 10, 14], "seed {seed}");
            let struck = bars.iter().filter(|bar| bar.contains(&0)).count();
            assert!(struck <= 4, "seed {seed}: {struck} downbeats in {bars:?}");
        }
    }

    /// The bass alone for `bars` bars, playing `rhythm` exactly.
    fn written(rhythm: &str, bars: usize) -> Song {
        Song {
            bars,
            ..Song::with_parts([Song::part(Role::Bass, |bass| {
                bass.rhythm = crate::rhythm::Pattern::parse(rhythm);
            })])
        }
    }

    #[test]
    fn a_written_rhythm_longer_than_a_bar_runs_over_the_bar_line() {
        // Every bar read the pattern from its own first step, so the second bar of a two-bar
        // riff was never played.
        use crate::fixture::bar_steps;
        let (frame, parts) = written("x...x...x...x...|x.....x...x.....", 5).draft();
        let bass = part(&parts, "bass");
        for bar in 0..5 {
            let expected = if bar % 2 == 0 {
                vec![0, 4, 8, 12]
            } else {
                vec![0, 6, 10]
            };
            assert_eq!(bar_steps(&frame, bass, bar), expected, "bar {bar}");
        }

        // One no longer than the bar still starts again at every bar line, and so it does under
        // two chords in one bar.
        for chords in ["@axis", "| I IV | V I |"] {
            let mut song = written("x.....x.....", 4);
            song.chords = chords.into();
            let (frame, parts) = song.draft();
            for bar in 0..4 {
                assert_eq!(
                    bar_steps(&frame, part(&parts, "bass"), bar),
                    vec![0, 6, 12],
                    "{chords}, bar {bar}"
                );
            }
        }
    }

    #[test]
    fn the_accents_of_a_written_rhythm_are_played() {
        // The same step under the three strengths, so nothing but the accent differs. All three
        // used to come out at one velocity.
        let struck = |rhythm: &str, dynamics: f32| {
            let mut song = written(rhythm, 1);
            song.settings.dynamics = dynamics;
            let (_, parts) = song.draft();
            let notes = &part(&parts, "bass").notes;
            assert_eq!(notes.len(), 2, "{rhythm}");
            notes[1].velocity
        };
        let [strong, normal, ghost] = ["x.......X.......", "x.......x.......", "x.......o......."];
        let plain = struck(normal, 1.0);
        for (rhythm, accent) in [
            (strong, crate::rhythm::Accent::Strong),
            (ghost, crate::rhythm::Accent::Ghost),
        ] {
            let ratio = struck(rhythm, 1.0) / plain;
            assert!(
                (ratio - accent_level(accent, 1.0)).abs() < 1e-4,
                "{accent:?} is struck at {ratio} of a plain note"
            );
        }
        assert!(struck(strong, 1.0) > plain);
        assert!(
            struck(ghost, 1.0) < plain * 0.6,
            "a ghost is another stroke"
        );

        // The dial closes them like every other difference in strength.
        for rhythm in [strong, ghost] {
            assert!((struck(rhythm, 0.0) - struck(normal, 0.0)).abs() < 1e-6);
        }
    }

    #[test]
    fn an_octave_line_leaps_over_a_kick_that_stays_on_the_beat() {
        // The leap was given to the hits between the beats, and over a kick with none there the
        // octave figure was the root on every beat: another name for a plain line.
        use crate::fixture::bar_steps;
        let octaves = |groove: &str, meter: auris_core::TimeSignature| {
            let mut found = Vec::new();
            for seed in 0..64u64 {
                let mut song = line(seed, Some(PerformanceStyle::Synthwave));
                // A push into the next chord takes the last half-beat, which is not the figure's.
                song.settings.mood.syncopation = 0.0;
                song.bars = 4;
                song.meter = meter;
                song.settings.groove = groove.into();
                song.parts[0].density = Some(1.0);
                let frame = song.frame();
                let section = &frame.sections[0];
                let busy = density(&song.settings, &song.parts[0], section);
                let mut choose = bar_stream(&frame, &song.parts[0], section, "figure", 0);
                if pick_figure(&mut choose, busy, song.settings.style) == BassFigure::Octave {
                    found.push(song.draft());
                }
            }
            assert!(found.len() > 8, "{} octave takes", found.len());
            found
        };
        let four_four = auris_core::TimeSignature::default();
        for groove in [
            "house",
            "eight-beat",
            "four-on-the-floor",
            "build",
            "half-time",
            "bossa-nova",
            "sparse",
        ] {
            for (frame, parts) in octaves(groove, four_four) {
                let bass = part(&parts, "bass");
                assert_eq!(
                    bar_steps(&frame, bass, 0),
                    vec![0, 2, 4, 6, 8, 10, 12, 14],
                    "{groove}"
                );
                let root = i32::from(bass.notes[0].pitch);
                for (index, note) in bass.notes.iter().take(8).enumerate() {
                    let leap = (i32::from(note.pitch) - root).abs();
                    let expected = if index % 2 == 0 { 0 } else { OCTAVE };
                    assert_eq!(leap, expected, "{groove}: note {index} of the bar");
                }
            }
        }
        // A kick that leaves the beat already says where the leaps are.
        for (frame, parts) in octaves("basic-rock", four_four) {
            assert_eq!(
                bar_steps(&frame, part(&parts, "bass"), 0),
                vec![0, 4, 6, 8, 10, 12]
            );
        }
        // A dotted beat is answered on its last eighth, not half way through it.
        for (frame, parts) in octaves("six-eight", auris_core::TimeSignature::new(6, 8)) {
            assert_eq!(
                bar_steps(&frame, part(&parts, "bass"), 0),
                vec![0, 4, 6, 10]
            );
        }
    }

    #[test]
    fn a_bass_keeps_one_figure_through_a_section() {
        // Drawn again every four bars, not one sixteen-bar take in 432 kept one figure, and
        // four in five put four bars of whole notes beside four bars of something busy. A
        // player picks a line and keeps it: every bar that states the figure is the first bar,
        // and every second bar is that bar turned — a hit dropped, a pickup added, or both.
        use crate::fixture::bar_steps;
        for style in [
            None,
            Some(PerformanceStyle::PopBand),
            Some(PerformanceStyle::Rock),
            Some(PerformanceStyle::JazzTrio),
        ] {
            for seed in 0..16 {
                let (frame, parts) = line(seed, style).draft();
                let bass = part(&parts, "bass");
                let section = &frame.sections[0];
                assert!(
                    section.phrases.len() > 1,
                    "more than one phrase to hold across"
                );
                let stated = bar_steps(&frame, bass, 0);
                for bar in (0..16).filter(|bar| !section.closes_phrase(*bar)) {
                    let steps = bar_steps(&frame, bass, bar);
                    if bar % PICKUP_EVERY == 0 {
                        assert_eq!(
                            steps, stated,
                            "{style:?}, seed {seed}: bar {bar} changed its bass figure"
                        );
                        continue;
                    }
                    let added: Vec<_> = steps.iter().filter(|s| !stated.contains(s)).collect();
                    let dropped = stated.iter().filter(|s| !steps.contains(s)).count();
                    assert!(
                        added.iter().all(|step| **step == 14) && dropped <= 1,
                        "{style:?}, seed {seed}: bar {bar} is {steps:?} against {stated:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_root_and_fifth_line_is_mostly_root() {
        // The fifth went to every hit off a beat, and a kick is mostly off the beat: over
        // basic-rock's kick the line was root, fifth, fifth. One hit answers now.
        assert_eq!(answering_hit(&[0, 6, 10], 16), Some(2), "root, root, fifth");
        assert_eq!(answering_hit(&[0, 8], 16), Some(1), "one and three");
        assert_eq!(answering_hit(&[0, 4, 8, 12], 16), Some(2));
        assert_eq!(
            answering_hit(&[0], 16),
            None,
            "a held root has nothing to answer"
        );
        assert_eq!(
            answering_hit(&[0, 2], 8),
            None,
            "nothing in the chord's second half"
        );

        // And in the line: whatever the figure and the seed, most of what a bass plays under a
        // chord is that chord's bass note.
        for seed in 0..16u64 {
            let (frame, parts) = line(seed, None).draft();
            let bass = part(&parts, "bass");
            let section = &frame.sections[0];
            // A walk reads the whole chord on purpose and is asserted where it lives.
            let third = section.events[0].chord.classes().get(1).copied();
            if bass
                .notes
                .iter()
                .take(4)
                .any(|note| Some(PitchClass::new(i32::from(note.pitch))) == third)
            {
                continue;
            }
            let roots = bass
                .notes
                .iter()
                .filter(|note| {
                    section
                        .chord_at(note.start - section.start)
                        .is_some_and(|event| {
                            event.chord.bass_class() == PitchClass::new(i32::from(note.pitch))
                        })
                })
                .count();
            assert!(
                roots * 2 > bass.notes.len(),
                "seed {seed}: {roots} of {} notes are the root",
                bass.notes.len()
            );
        }
    }

    #[test]
    fn a_note_lets_go_on_the_beat_before_a_syncopated_hit() {
        let grid = crate::rhythm::Grid::default();
        assert_eq!(
            lift_before(grid, 0, 6),
            Some(4),
            "a quarter, then an eighth of rest"
        );
        assert_eq!(lift_before(grid, 6, 10), Some(8));
        assert_eq!(lift_before(grid, 10, 16), None, "into a downbeat it holds");
        assert_eq!(lift_before(grid, 0, 4), None, "into a beat it holds");
        assert_eq!(
            lift_before(grid, 0, 2),
            None,
            "there is no beat between to let go on"
        );
        assert_eq!(lift_before(grid, 4, 6), None);

        // Some takes rest and some hold, and none ever overlaps itself. Sounding all of the
        // time is what every take used to do, where the corpus lines sound for 87 hundredths.
        let (mut resting, mut holding) = (0, 0);
        for seed in 0..32u64 {
            let (frame, parts) = line(seed, None).draft();
            let bass = part(&parts, "bass");
            let sounding: i64 = bass.notes.iter().map(|note| note.length.raw()).sum();
            if sounding < frame.length.raw() {
                resting += 1;
            } else {
                holding += 1;
            }
            for pair in bass.notes.windows(2) {
                assert!(
                    pair[0].start + pair[0].length <= pair[1].start,
                    "seed {seed}: the note at {} overlaps the next",
                    pair[0].start.raw()
                );
            }
        }
        assert!(
            resting > 4 && holding > 4,
            "{resting} takes rest and {holding} hold"
        );
    }

    #[test]
    fn every_second_bar_turns_the_figure_its_own_way() {
        // One answer for a take left a line that was its commonest bar 83 times in a hundred
        // and never dropped a note. Each second bar draws for itself: the figure plain, a
        // pickup added, the last hit dropped, or the last hit moved onto the pickup.
        use crate::fixture::bar_steps;
        let mut kinds = [0usize; 4];
        for seed in 0..32u64 {
            let (frame, parts) = line(seed, Some(PerformanceStyle::PopBand)).draft();
            let bass = part(&parts, "bass");
            let section = &frame.sections[0];
            let stated = bar_steps(&frame, bass, 0);
            // A held root is a player keeping out of the way and a walk approaches every
            // chord already; neither turns.
            if stated.len() < 2 || stated == vec![0, 4, 8, 12] {
                continue;
            }
            let bar_ticks = frame.grid.bar_ticks();
            let mut seen = std::collections::BTreeSet::new();
            for bar in [1usize, 5, 9, 13] {
                let steps = bar_steps(&frame, bass, bar);
                let adds = steps.iter().any(|step| !stated.contains(step));
                let drops = stated.iter().any(|step| !steps.contains(step));
                let kind = match (adds, drops) {
                    (false, false) => 0,
                    (true, false) => 1,
                    (false, true) => 2,
                    (true, true) => 3,
                };
                kinds[kind] += 1;
                seen.insert(steps.clone());
                if adds {
                    // What is added is the pickup, a scale step under the root it goes to.
                    let pickup = bass
                        .notes
                        .iter()
                        .find(|note| note.start == bar_ticks * (bar as i64 + 1) - Ticks(480))
                        .expect("the pickup itself");
                    let arriving = section
                        .chord_at(bar_ticks * (bar as i64 + 1))
                        .expect("a chord in the bar after")
                        .chord
                        .bass_class();
                    let below = PitchClass::new(i32::from(pickup.pitch)).distance_up_to(arriving);
                    assert!(
                        (1..=3).contains(&below),
                        "seed {seed}: the pickup sits {below} semitones under its root"
                    );
                }
            }
        }
        assert!(
            kinds.iter().all(|count| *count >= 4),
            "plain, added, dropped and moved bars: {kinds:?}"
        );
    }

    #[test]
    fn a_pulse_runs_eighths_from_the_middle_of_the_dial() {
        // A repeated root on every beat was the unstyled pulse at any setting, and eighths the
        // property of two idioms. Eighths are what the corpus's bass lines play most.
        use crate::fixture::bar_steps;
        let pumping = |density: f32| -> usize {
            (0..64u64)
                .filter(|seed| {
                    let mut song = line(*seed, None);
                    song.parts[0].density = Some(density);
                    let (frame, parts) = song.draft();
                    bar_steps(&frame, part(&parts, "bass"), 0) == vec![0, 2, 4, 6, 8, 10, 12, 14]
                })
                .count()
        };
        assert_eq!(pumping(0.3), 0, "a sparse pulse stays on the beat");
        let middle = pumping(0.5);
        assert!(
            (12..=44).contains(&middle),
            "{middle} of 64 unstyled takes run eighths"
        );
    }

    #[test]
    fn a_dense_approach_or_fifth_drives_eighths_over_a_sparse_kick() {
        // Both figures waited for the kick whatever the dial said: three notes a bar over
        // open-rock at a density of 0.88.
        use crate::fixture::bar_steps;
        const EIGHTHS: [usize; 8] = [0, 2, 4, 6, 8, 10, 12, 14];
        for figure in ["approach", "fifth"] {
            for seed in 0..16u64 {
                let draw = |density: f32, rhythm: Option<&str>| {
                    let mut song = line(seed, None);
                    song.bars = 8;
                    song.settings.groove = "open-rock".into();
                    song.settings.mood.syncopation = 0.0;
                    song.parts[0].figure = Some(figure.into());
                    song.parts[0].density = Some(density);
                    song.parts[0].rhythm = rhythm.and_then(crate::rhythm::Pattern::parse);
                    song.draft()
                };
                let (frame, parts) = draw(0.88, None);
                let bass = part(&parts, "bass");
                assert_eq!(bar_steps(&frame, bass, 0), EIGHTHS, "{figure}, seed {seed}");
                assert!(
                    bass.notes.len() >= 48,
                    "{figure}, seed {seed}: {} notes in eight bars",
                    bass.notes.len()
                );

                let section = &frame.sections[0];
                let class = |note: &Draft| PitchClass::new(i32::from(note.pitch));
                let bar_ticks = frame.grid.bar_ticks();
                if figure == "approach" {
                    // Each bar still ends a scale step under the chord it is going to.
                    for bar in 1..8 {
                        let line = bar_ticks * bar;
                        let last = bass
                            .notes
                            .iter()
                            .rfind(|note| note.start < line)
                            .expect("a note before the bar line");
                        let arriving = section.chord_at(line).expect("a chord").chord.bass_class();
                        let below = class(last).distance_up_to(arriving);
                        assert!(
                            (1..=3).contains(&below),
                            "seed {seed}: bar {bar} is entered from {below} semitones under it"
                        );
                    }
                } else {
                    let chord = section.events[0].chord;
                    let fifths = bass
                        .notes
                        .iter()
                        .filter(|note| note.start < bar_ticks && class(note) == chord.classes()[2])
                        .count();
                    assert_eq!(fifths, 1, "seed {seed}: one hit answers with the fifth");
                }

                // Under the threshold the line still waits for its ground, and a written rhythm
                // is played as it was written wherever the dial stands.
                let (frame, parts) = draw(0.5, None);
                assert!(bar_steps(&frame, part(&parts, "bass"), 0).len() <= 4);
                let (frame, parts) = draw(0.88, Some("x.......x......."));
                assert_eq!(bar_steps(&frame, part(&parts, "bass"), 0), vec![0, 8]);
            }
        }
    }

    #[test]
    fn a_bass_that_picks_up_runs_into_a_new_phrase() {
        // The pickup came round every second bar and never changed, so a take had a bar and a
        // half of different rhythms in sixteen. Where a phrase closes it is two notes up the
        // scale into the bar after: eighths, and sixteenths once the dial is past two thirds.
        use crate::fixture::bar_steps;
        for (density, run) in [(0.5, [12usize, 14]), (0.8, [14, 15])] {
            let mut running = 0;
            for seed in 0..48u64 {
                let mut song = line(seed, Some(PerformanceStyle::PopBand));
                song.parts[0].density = Some(density);
                let (frame, parts) = song.draft();
                let bass = part(&parts, "bass");
                let (plain, pickup, close) = (
                    bar_steps(&frame, bass, 0),
                    bar_steps(&frame, bass, 1),
                    bar_steps(&frame, bass, 3),
                );
                // A take that plays the figure plain, a held root or a walk has no run.
                if plain == pickup && !plain.contains(&14) || plain == vec![0, 4, 8, 12] {
                    continue;
                }
                let bar = frame.grid.bar_ticks();
                let step = frame.grid.step_ticks();
                let at = |index: usize| {
                    bass.notes
                        .iter()
                        .find(|note| note.start == bar * 3 + step * index as i64)
                        .map(|note| i32::from(note.pitch))
                };
                let (Some(first), Some(second)) = (at(run[0]), at(run[1])) else {
                    continue;
                };
                let arriving = bass
                    .notes
                    .iter()
                    .find(|note| note.start == bar * 4)
                    .map(|note| i32::from(note.pitch))
                    .expect("the downbeat of bar five");
                if !(first < second && (1..=3).contains(&(second - first))) {
                    continue;
                }
                running += 1;
                assert!(
                    close
                        .iter()
                        .all(|step| *step < run[0] || run.contains(step)),
                    "seed {seed}: the figure struck inside the run: {close:?}"
                );
                // The line may fold at the edge of the instrument, so it is the pitch class
                // the run arrives under.
                let under = (arriving - second).rem_euclid(12);
                assert!(
                    (1..=3).contains(&under),
                    "seed {seed}: {second} into {arriving}"
                );
            }
            assert!(
                running >= 8,
                "{running} of 48 takes ran into bar five at {density}"
            );
        }
    }

    #[test]
    fn with_no_idiom_named_a_bass_seldom_walks() {
        // Quarter notes through the third over a kit playing a backbeat is a jazz player
        // sitting in. The figure stays reachable, and stays the jazz trio's own.
        let walks = |style| {
            (0..512)
                .filter(|seed| {
                    let mut rng = Rng::stream(*seed, &[]);
                    pick_figure(&mut rng, 0.6, style) == BassFigure::Walk
                })
                .count()
        };
        let plain = walks(None);
        assert!(plain > 0, "the walk is out of reach");
        assert!(plain < 40, "{plain} of 512 unstyled takes walk");
        assert!(walks(Some(PerformanceStyle::JazzTrio)) > plain * 8);
    }

    #[test]
    fn bass_styles_distinguish_pulse_walk_and_sustain() {
        let count = |style, figure| {
            (0..256)
                .filter(|seed| {
                    let mut rng = Rng::stream(*seed, &[]);
                    pick_figure(&mut rng, 0.6, Some(style)) == figure
                })
                .count()
        };
        assert!(
            count(PerformanceStyle::JazzTrio, BassFigure::Walk)
                > count(PerformanceStyle::Rock, BassFigure::Walk) * 4
        );
        assert!(
            count(PerformanceStyle::Rock, BassFigure::Pulse)
                > count(PerformanceStyle::Ambient, BassFigure::Pulse) * 3
        );
        assert!(
            count(PerformanceStyle::Ambient, BassFigure::Root)
                > count(PerformanceStyle::JazzTrio, BassFigure::Root) * 3
        );
    }

    #[test]
    fn the_octave_figure_always_moves_an_octave() {
        // The range a bass actually writes in, which is exactly two octaves wide.
        let (low, high) = crate::spec::Role::Bass.range();
        assert_eq!(
            high - low,
            2 * OCTAVE,
            "the range this test is about changed"
        );

        // Every root the roster can sit on — `Role::Bass` puts them in octave 2, so 36..=47.
        for root in 36..=47 {
            let leapt = octave_leap(root, low, high);
            assert_eq!(
                (leapt - root).abs(),
                OCTAVE,
                "the root {root} did not move an octave"
            );
            assert!(
                (low..=high).contains(&leapt),
                "the root {root} leapt out of the range"
            );
        }

        // Which way it goes: up while there is room above, down once there is not. Both are an
        // octave and both are what a player would reach for.
        assert_eq!(octave_leap(36, low, high), 48);
        assert_eq!(octave_leap(40, low, high), 52);
        assert_eq!(
            octave_leap(41, low, high),
            29,
            "F used to answer with itself"
        );
        assert_eq!(
            octave_leap(47, low, high),
            35,
            "B used to answer with itself"
        );

        // A window with no octave in it has no leap, and says so rather than pretending.
        assert_eq!(octave_leap(40, 36, 44), 40);
    }

    #[test]
    fn the_walking_line_reads_the_chord_and_steps_into_the_next() {
        use crate::theory::chord::Quality;
        use crate::theory::key::Key;

        let key = Key::parse("C major").unwrap();
        let (low, high) = crate::spec::Role::Bass.range();

        // Heading up: C to F is the method-book line — root, third, fifth, and the step below
        // the arriving root. E twice is not a repeat: the notes are two beats apart.
        let c = Chord::new(PitchClass::parse("C").unwrap(), Quality::Major);
        let up = walk_line(&c, &ChordScale::new(key, c), 36, Some(41), 4, low, high);
        assert_eq!(up, vec![36, 40, 43, 40]);

        // Heading down: G7 to C reads the chord the other way — G, F, D — and arrives on the
        // leading note, so the tonic lands a semitone above the line that prepared it.
        let g7 = Chord::new(PitchClass::parse("G").unwrap(), Quality::Dominant7);
        let down = walk_line(&g7, &ChordScale::new(key, g7), 43, Some(36), 4, low, high);
        assert_eq!(down, vec![43, 41, 38, 35]);

        // Every note of both belongs to the chord or the key, which is the crate's own rule.
        for line in [&up, &down] {
            for pitch in line {
                let class = PitchClass::new(*pitch);
                assert!(
                    key.scale.contains(key.tonic, class) || c.contains(class) || g7.contains(class),
                    "{pitch} is outside the harmony"
                );
            }
        }

        // Three beats is the same idea one note shorter, and the last chord of a piece has
        // nothing to approach, so it reads the chord to the end instead.
        assert_eq!(
            walk_line(&c, &ChordScale::new(key, c), 36, Some(41), 3, low, high),
            vec![36, 40, 43],
            "root, third, and an approach that will not stand on the note it just played"
        );
        let nowhere = walk_line(&c, &ChordScale::new(key, c), 36, None, 4, low, high);
        assert_eq!(
            nowhere,
            vec![36, 40, 43, 40],
            "third again, not an approach"
        );
    }

    #[test]
    fn a_busy_bass_can_walk() {
        // The figure has to be reachable: some bar of some seed walks quarter notes through
        // the chord's third, which no other figure plays — the rest are root, fifth and octave.
        let mut walked = false;
        for seed in 1..=16u64 {
            let mut song = Song {
                seed,
                ..Song::with_parts([Song::part(Role::Bass, |bass| bass.density = Some(1.0))])
            };
            // In the idiom that walks: with none named the figure is one draw in twenty, and
            // a section draws once.
            song.settings.style = Some(PerformanceStyle::JazzTrio);
            let (frame, parts) = song.draft();
            let bass = part(&parts, "bass");
            let section = &frame.sections[0];
            for event in &section.events {
                let third = event.chord.classes().get(1).copied();
                let in_event: Vec<&Draft> = bass
                    .notes
                    .iter()
                    .filter(|note| {
                        note.start >= section.start + event.start
                            && note.start < section.start + event.end()
                    })
                    .collect();
                if third.is_some_and(|third| {
                    in_event
                        .iter()
                        .any(|note| PitchClass::new(i32::from(note.pitch)) == third)
                }) {
                    walked = true;
                }
            }
        }
        assert!(walked, "no bar in sixteen seeds walked through a third");
    }

    #[test]
    fn the_bass_sounds_every_chord_change() {
        let (frame, parts) = Song::default().draft();
        let bass = part(&parts, "bass");
        let section = &frame.sections[0];
        for event in &section.events {
            let at = section.start + event.start;
            assert!(
                bass.notes.iter().any(|note| note.start == at),
                "the bass missed the change at {}",
                event.start.raw()
            );
        }
    }

    #[test]
    fn the_bass_plays_the_sounding_bass_of_a_slash_chord() {
        let (frame, parts) = Song {
            chords: "@koakuma".into(),
            ..Song::default()
        }
        .draft();
        let bass = part(&parts, "bass");
        let section = &frame.sections[0];
        // Bar two is V over the subdominant, so the bass must play the subdominant.
        let event = &section.events[1];
        let expected = event.chord.bass_class();
        let note = bass
            .notes
            .iter()
            .find(|note| note.start == section.start + event.start)
            .expect("a note at the change");
        assert_eq!(PitchClass::new(i32::from(note.pitch)), expected);
    }

    #[test]
    fn a_chord_shorter_than_half_a_beat_is_still_written() {
        // Nine chords in four four on a sixteenth grid leave each one a single step, where half
        // a beat is two: the pickup, measured back from the chord's end, was taken before
        // anything asked whether the chord had room for one, and underflowed. Dragging a
        // generated clip's edge in the window wrote such a chord and took the process down.
        let (_, parts) = Song {
            chords: "| I ii iii IV V vi vii I bII |".into(),
            bars: 1,
            ..Song::with_parts([Song::part(Role::Bass, |bass| {
                bass.subdivision = auris_core::Subdivision::Sixteenth;
            })])
        }
        .draft();
        assert!(part(&parts, "bass").notes.len() >= 9, "one note per chord");
    }

    #[test]
    fn no_bass_note_outlives_the_chord_it_belongs_to() {
        // More chords in a bar than the grid has steps, which the chart syntax allows and a dial
        // can ask for: nine chords in four four leave 426 ticks each, and an eighth-note step is
        // 480. Flooring the length at a whole step re-inflated every note past its chord, so eight
        // of the nine overlapped the next by 54 ticks — two roots sounding at once on one
        // instrument, which is the one thing a bass part must not do.
        let (frame, parts) = Song {
            chords: "| I ii iii IV V vi vii I bII |".into(),
            bars: 1,
            ..Song::with_parts([Song::part(Role::Bass, |bass| {
                bass.subdivision = auris_core::Subdivision::Eighth;
            })])
        }
        .draft();
        let bass = part(&parts, "bass");
        let section = &frame.sections[0];
        assert!(bass.notes.len() >= 9, "one note per chord at least");

        for event in &section.events {
            let from = section.start + event.start;
            let to = section.start + event.end();
            for note in bass
                .notes
                .iter()
                .filter(|note| note.start >= from && note.start < to)
            {
                assert!(
                    note.start + note.length <= to,
                    "a note at {} ran {} ticks past its chord's end at {}",
                    note.start.raw(),
                    (note.start + note.length - to).raw(),
                    to.raw()
                );
            }
        }

        // And the general form of it: no two bass notes overlap at all.
        let mut sorted = bass.notes.clone();
        sorted.sort_by_key(|note| note.start);
        for pair in sorted.windows(2) {
            assert!(
                pair[0].start + pair[0].length <= pair[1].start,
                "the note at {} overlaps the one at {}",
                pair[0].start.raw(),
                pair[1].start.raw()
            );
        }
    }

    #[test]
    fn the_bass_follows_the_kick_in_an_odd_meter() {
        // The groove is a bar long, so it has to be read modulo the bar rather than modulo its
        // own sixteen steps, or it drifts against the drums in anything but four four.
        let (frame, parts) = Song {
            meter: auris_core::TimeSignature::new(3, 4),
            ..Song::default()
        }
        .draft();
        let bass = part(&parts, "bass");
        let kick = part(&parts, "kick");
        assert!(!bass.notes.is_empty() && !kick.notes.is_empty());
        // Every kick that survived thinning should have a bass note with it somewhere in the bar.
        let bar = frame.grid.bar_ticks();
        for note in &kick.notes {
            let bar_index = note.start.raw() / bar.raw();
            assert!(
                bass.notes
                    .iter()
                    .any(|other| other.start.raw() / bar.raw() == bar_index),
                "no bass in the bar with a kick at {}",
                note.start.raw()
            );
        }
    }
}
