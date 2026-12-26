//! The seven helpers every role writer reads.
//!
//! A writer decides what its own part plays. These decide the handful of things a part cannot
//! decide by itself without the band coming apart: which grid it lands on, how busy it is, how
//! hard a note is struck, how a section leans as it goes, and which stream a bar draws its
//! material from. Sharing them is the whole of what makes five independent writers sound like one
//! group of players.
//!
//! A file of its own because that sharing is real rather than incidental — `bar_onsets` is read
//! by the melody and by the comp, so it belongs to neither and would have to be duplicated or
//! reached for across a seam if these lived with one writer.

use auris_core::time::Ticks;

use crate::frame::{Frame, SectionPlan};
use crate::rhythm::{Accent, Grid, Pattern};
use crate::rng::{Key as RngKey, Rng};
use crate::spec::{PartSpec, Role};
use crate::theory::chart::HarmonicEvent;

use super::ScoreSettings;

/// The grid a part's figures land on: the frame's meter at that part's own subdivision.
///
/// Per part and not per song, because a stab hammering triplets over a straight kit is the whole
/// reason for having the setting. The bar is the same length whichever way it is divided, so the
/// parts still line up at every bar line and every chord change.
///
/// A drum part is the exception and reads the frame's own grid. A groove is written in sixteenths
/// and read by index, so a kit on a grid of twelve would wrap its pattern a third of the way
/// through the bar: not a groove in triplets, a scrambled groove.
pub(super) fn part_grid(frame: &Frame, part: &PartSpec) -> Grid {
    if part.role.is_drum() {
        return frame.grid;
    }
    Grid::new(frame.grid.signature, part.subdivision.steps_per_beat())
}

/// How busy a part is, as a fraction of the available steps.
pub(super) fn density(settings: &ScoreSettings, part: &PartSpec, section: &SectionPlan) -> f32 {
    density_at(settings, part, section.intensity)
}

/// [`density`] at a stated intensity, for a caller with no section in hand.
///
/// The melody's take-level germ is drawn through here: a figure that belongs to every stretch a
/// take is written into cannot be drawn at any one section's intensity without becoming that
/// section's figure.
pub(super) fn density_at(settings: &ScoreSettings, part: &PartSpec, intensity: f32) -> f32 {
    let base = part.density.unwrap_or_else(|| settings.mood.density());
    let role = match part.role {
        Role::Melody => 1.0,
        Role::Arp => 1.2,
        Role::Chords => 0.8,
        Role::Pad => 0.4,
        Role::Bass => 0.9,
        _ => 1.0,
    };
    (base * role * (0.55 + 0.45 * intensity)).clamp(0.05, 1.0)
}

/// The grid weight the spread opens around.
///
/// The offbeat eighth, which is not the middle of the hierarchy but is close to the middle of
/// what actually gets written: four steps of a sixteen-step bar carry a beat and twelve do not,
/// and a part that favours the strong steps still puts most of its notes on the weak ones. Taking
/// the *hierarchy's* midpoint would have made flattening the dynamics audibly louder rather than
/// audibly flatter, which is the one thing this is meant not to do.
const MEAN_WEIGHT: f32 = 1.0;

/// How far apart the composer strikes two notes at the top of the `dynamics` dial, as the
/// fraction of a written difference in strength that is actually played.
///
/// A quarter, because the whole of it was too much. Every difference in strength this crate
/// writes — the grid hierarchy, a ghost note, the lean across a phrase, the rise through a fill —
/// arrives as a proportion, and playing all of every one of them put a rock kit's hat between
/// 0.20 and 1.00. That is five to one on an instrument whose every stroke is the same sound, and
/// it reads as a drummer who cannot hit the thing evenly rather than as one who is phrasing.
/// Measured over the eight presets, the velocities of a part were spread by a fifth to nearly a
/// half of their own level; at a quarter they sit within five to ten per cent of it, which is
/// where a stroke varies without the variation becoming the thing being listened to.
///
/// The proportions are scaled and not replaced, so a ghost is still the quietest thing in the bar
/// and a downbeat still the loudest. All that changes is how far apart they sit.
///
/// A section's intensity is not one of these proportions and keeps the whole of its travel: how
/// hard a passage is played is a different question from how much one stroke of it varies, and
/// the answer to the second one is what sounded like bad playing.
const WIDEST: f32 = 0.25;

/// How much of a written difference in strength is played, from the `dynamics` dial.
pub(super) fn width(dynamics: f32) -> f32 {
    dynamics.clamp(0.0, 1.0) * WIDEST
}

/// A velocity for a note at grid weight `weight` in a section of `intensity`.
///
/// `dynamics` opens the spread *around* the level rather than raising the top of it, which is why
/// it is measured from a beat and not from zero. Widening it otherwise would quietly play the
/// whole part louder, and a control that changes two things is a control nobody can aim.
pub(super) fn velocity(weight: u8, intensity: f32, dynamics: f32) -> f32 {
    let spread = (f32::from(weight) - MEAN_WEIGHT) * 0.11 * width(dynamics);
    let base = 0.45 + MEAN_WEIGHT * 0.11 + spread;
    (base * (0.7 + 0.35 * intensity)).clamp(0.08, 1.0)
}

/// A velocity for a drum hit at grid weight `weight` in a section of `intensity`.
///
/// [`velocity`] moves a part by a factor of 1.5 across the whole dial, which is right for a
/// pitched part that also changes register and density with the section. A kit has only how hard
/// it is struck: at that slope a verse at 0.55 and a chorus at 0.90 came out at mean velocities
/// of 0.52 and 0.58, about one decibel apart on a drums-only render. This slope puts them near
/// 0.57 and 0.78, inside what composers wrote when they typed the drums by hand (verses 0.53 to
/// 0.63, choruses 0.81 to 0.90), and meets [`velocity`] at an intensity of about 0.6.
pub(super) fn struck(weight: u8, intensity: f32, dynamics: f32) -> f32 {
    let intensity = intensity.clamp(0.0, 1.0);
    let lift = (DRUM_FLOOR + intensity) / (0.7 + 0.35 * intensity);
    (velocity(weight, intensity, dynamics) * lift).clamp(0.08, 1.0)
}

/// How hard a kit is struck at an intensity of zero, as a fraction of its unit level; the dial
/// adds its own value to this.
const DRUM_FLOOR: f32 = 0.43;

/// A multiplier scaled toward 1 by `dynamics`.
///
/// Every other source of variation — an accent, the lean across a phrase — arrives as a factor
/// either side of unity, and flattening the hierarchy while leaving those at full strength would
/// leave a dial at zero still not flat. This is what makes it mean the same thing everywhere.
pub(super) fn dynamic(factor: f32, dynamics: f32) -> f32 {
    1.0 + (factor - 1.0) * width(dynamics)
}

/// How hard a moment of a section is played, as a multiplier on its notes' velocity.
///
/// A section whose every bar sat at one level sounded like a loop rather than like a passage
/// going somewhere: the only dynamic in the piece was the step between one section's intensity
/// and the next's. This lifts the playing gently across each planned phrase and again across the
/// section as a whole, which is what a player does to a repeated figure without being asked to.
///
/// Every part reads it, so the band leans together rather than one instrument at a time.
pub(super) fn phrase_shape(grid: Grid, section: &SectionPlan, at: Ticks, dynamics: f32) -> f32 {
    let bar = (at.raw().max(0) / grid.bar_ticks().raw().max(1)) as usize;
    let within = section.phrase_at(bar).map_or(0.0, |phrase| {
        (bar - phrase.start_bar) as f32 / phrase.bars.saturating_sub(1).max(1) as f32
    });
    let through = if section.bars <= 1 {
        0.0
    } else {
        (bar.min(section.bars - 1)) as f32 / (section.bars - 1) as f32
    };
    dynamic(0.88 + 0.10 * within + 0.08 * through, dynamics)
}

/// The stream one bar of one pass draws its material from.
///
/// Keyed by the section's *name* and not by which playing of it this is, so a clip in the second
/// chorus reaches for the same numbers as one in the first and comes out the same chorus.
pub(super) fn bar_stream(
    frame: &Frame,
    part: &PartSpec,
    section: &SectionPlan,
    pass: &str,
    bar: usize,
) -> Rng {
    let path = [
        RngKey::Word("part"),
        RngKey::Word(&part.name),
        RngKey::Word(pass),
        RngKey::Word(&section.name),
        RngKey::Index(bar as u64),
    ];
    Rng::stream(frame.seed, &path)
}

/// Whether the band pushes the change from one chord to another: the new chord struck half a
/// beat early and held over the line.
///
/// The one decision two parts have to make alike and cannot make from a seed. A clip is one
/// part with a seed of its own, so a comp that drew its push from its own stream pushed alone:
/// the keyboard came in half a beat early over a bass restriking the old root on the line.
/// What two clips over the same chords do share is the chords, so the draw is keyed by the
/// change itself — the root and the bass note it leaves, and the ones it arrives at — and by
/// nothing else. Every part answers alike whatever its seed, and whatever stretch of the
/// timeline its clip happens to cover.
///
/// It was keyed by the whole stretch at first: how many bars, and every chord in them. Then
/// a bass written over eight bars and a comp written over the same eight as two clips of four
/// asked different questions and got different answers. Keyed by the change, a progression
/// pushes the same change every time it comes round, which is how a band plays one: the
/// anticipation is part of the tune, into the same chord each time.
///
/// The key is in degrees, not note names: the same progression pushes the same change in
/// whatever key it is played, and a song that modulates carries its anticipation with it.
///
/// The price is that another take of a part cannot change it: which changes push is a fact
/// about the song. The dial still decides, the same way every time — each change has one
/// number, and is pushed once the dial is past it. The top of the dial pushes a quarter of
/// them. It was six in ten, the comp's own old rate, and at the default dial a bass then tied
/// two notes over a bar line in sixteen bars where the bass lines of a pop and rock score
/// corpus tie 0.9, and no more than 1.5 whichever of its files are drawn — and those are all
/// its ties, not only its pushes.
pub(super) fn band_pushes(from: &HarmonicEvent, to: &HarmonicEvent, syncopation: f32) -> bool {
    let degree = |event: &HarmonicEvent, class: crate::theory::pitch::PitchClass| {
        RngKey::Index(i64::from(event.key.tonic.distance_up_to(class)).unsigned_abs())
    };
    let path = [
        RngKey::Word("band"),
        RngKey::Word("push"),
        degree(from, from.chord.root),
        degree(from, from.chord.bass_class()),
        degree(to, to.chord.root),
        degree(to, to.chord.bass_class()),
    ];
    Rng::stream(0, &path).chance((syncopation * PUSHED).clamp(0.0, PUSHED))
}

/// The share of chord changes the top of the syncopation dial pushes. See [`band_pushes`].
const PUSHED: f32 = 0.25;

/// Where a note lets go when the note after it is syncopated, as a step of the bar: the last
/// beat before that note, or `None` to hold into it.
///
/// Measured on the bass, where there was something to measure against: a line that held every
/// note into the next was sounding all of the time, where the bass lines of a pop and rock
/// score corpus sound for 87 hundredths of it, and where they rest is here — a note a dotted
/// quarter from the next is followed by a rest half the time, one an eighth from it one time in
/// seven. Letting go on the beat is what makes the hit after it a push rather than a slur, and
/// over a backbeat it is also the part leaving the snare its beat. The comp lets go by the same
/// rule, because the push it makes room for is the same push.
pub(super) fn lift_before(grid: Grid, here: usize, next: usize) -> Option<usize> {
    if grid.weight(next) > 1 {
        return None;
    }
    let beat = grid.steps_per_beat().max(1);
    let boundary = next / beat * beat;
    (boundary > here).then_some(boundary)
}

/// Where a note lets go when the note after it is on a backbeat, as a step of the bar: an
/// offbeat before it (see [`Grid::sub_beat_steps`]), or `None` to hold into it.
///
/// [`lift_before`] makes room before a syncopated hit, and a line on the beats has none: every
/// note of it ran into the next. In the corpus a bass note a beat from the next is followed by
/// a rest three times in ten, and sounds for half the beat when it is. Two and four are where:
/// the snare is struck there, and a part that lets go just before it leaves the backbeat its
/// attack. The comp breathes by the same rule, for the same reason.
pub(super) fn breath_before(grid: Grid, here: usize, next: usize) -> Option<usize> {
    let beat = grid.steps_per_beat().max(1);
    (grid.weight(next) == 2 && next >= here + beat).then(|| next - grid.sub_beat_steps())
}

/// Picks the onsets of one bar, either from a written rhythm or by rolling one.
///
/// The roll leans on the metric hierarchy: a strong step is far likelier to carry a note than a
/// weak one, which is what makes a generated rhythm feel like it is in the bar rather than
/// scattered across it.
pub(super) fn bar_onsets(
    grid: Grid,
    pattern: Option<&Pattern>,
    density: f32,
    syncopation: f32,
    rng: &mut Rng,
) -> Vec<(usize, Accent)> {
    let steps = grid.steps_per_bar();
    if let Some(pattern) = pattern {
        return (0..steps)
            .filter_map(|step| pattern.at(step).map(|accent| (step, accent)))
            .collect();
    }
    let mut onsets = Vec::new();
    for step in 0..steps {
        let weight = f32::from(grid.weight(step));
        // Syncopation lifts the weak steps toward the strong ones rather than adding notes.
        let pull = (weight / 4.0) * (1.0 - syncopation) + syncopation * 0.55;
        if rng.chance((density * (0.35 + 1.1 * pull)).clamp(0.0, 0.95)) {
            let accent = if grid.weight(step) >= 3 {
                Accent::Strong
            } else {
                Accent::Normal
            };
            onsets.push((step, accent));
        }
    }
    // A bar with nothing in it reads as a mistake rather than as a rest, so keep the downbeat.
    if onsets.is_empty() {
        onsets.push((0, Accent::Normal));
    }
    onsets
}

#[cfg(test)]
mod tests {
    use super::breath_before;
    use crate::fixture::{Song, part};
    use crate::parts::PartDraft;
    use crate::rhythm::Grid;
    use crate::spec::{PartSpec, Role};
    use auris_core::{Subdivision, TimeSignature};

    /// The lead alone over the axis progression, for `bars` bars at `seed`.
    fn lead(bars: usize, seed: u64) -> Song {
        Song {
            bars,
            seed,
            ..Song::with_parts([PartSpec::of_role("lead", Role::Melody)])
        }
    }

    #[test]
    fn a_breath_before_a_backbeat_is_an_eighth_in_every_meter() {
        assert_eq!(breath_before(Grid::default(), 0, 4), Some(2));
        // The second dotted beat of 12/8 is six sixteenths in; its last eighth starts at four,
        // where half of the beat would have let go on a dotted eighth at three.
        let twelve_eight = Grid::new(TimeSignature::new(12, 8), 4);
        assert_eq!(breath_before(twelve_eight, 0, 6), Some(4));
    }

    #[test]
    fn a_section_leans_as_it_goes() {
        // Every bar used to be played at one level, so the only dynamic anywhere in a piece was
        // the step from one section's intensity to the next's.
        let (frame, parts) = lead(8, 0).draft();
        let lead = part(&parts, "lead");
        let mean = |from: i64, to: i64| -> f32 {
            let levels: Vec<f32> = lead
                .notes
                .iter()
                .filter(|note| note.start.raw() >= from && note.start.raw() < to)
                .map(|note| note.velocity)
                .collect();
            levels.iter().sum::<f32>() / levels.len().max(1) as f32
        };
        let half = frame.length.raw() / 2;
        let (early, late) = (mean(0, half), mean(half, frame.length.raw()));
        assert!(
            late > early,
            "the second half of the section is no louder than the first: {late} against {early}"
        );
    }

    #[test]
    fn a_part_on_a_triplet_grid_plays_where_no_straight_grid_reaches() {
        // The whole point of the setting: a position a sixteenth grid cannot express. A third of
        // a beat is 320 ticks, and no multiple of 320 but the beats themselves is a multiple of
        // the 240 a sixteenth is.
        //
        // Over several seeds, because the figure is drawn once per section: a seed that draws
        // the held chord puts everything on a downbeat, which is a legitimate comp and lands on
        // both grids at once. What has to be true is that the setting is *reachable*.
        let mut off_the_straight_grid = 0;
        for seed in 1..=8u64 {
            let song = Song {
                seed,
                ..Song::with_parts([Song::part(Role::Chords, |chords| {
                    chords.subdivision = Subdivision::EighthTriplet;
                    chords.density = Some(0.9);
                })])
            };
            let (_, parts) = song.draft();
            let chords = part(&parts, "chords");
            assert!(!chords.notes.is_empty(), "seed {seed} wrote nothing");
            for note in &chords.notes {
                assert_eq!(
                    note.start.raw() % 320,
                    0,
                    "seed {seed} put a note at {}, which is not on a triplet",
                    note.start.raw()
                );
            }
            if chords.notes.iter().any(|note| note.start.raw() % 240 != 0) {
                off_the_straight_grid += 1;
            }
        }
        assert!(
            off_the_straight_grid > 0,
            "not one of eight seeds put a note where a straight grid could not reach"
        );
    }

    /// Every velocity a part writes, as whole percent so a spread can be compared.
    fn levels(draft: &PartDraft) -> Vec<i32> {
        draft
            .notes
            .iter()
            .map(|note| (note.velocity * 100.0).round() as i32)
            .collect()
    }

    #[test]
    fn dynamics_opens_the_spread_without_moving_where_it_sits() {
        // Two claims, and the second is why this is not just a quieter intensity: turning the
        // dial down has to flatten the playing, not turn the part down. A control that changed
        // both would be a control nobody could aim.
        let at = |dynamics: f32| {
            let mut song = lead(4, 4);
            song.settings.dynamics = dynamics;
            song.draft().1
        };
        let flat = at(0.0);
        let wide = at(1.0);
        let (flat, wide) = (part(&flat, "lead"), part(&wide, "lead"));

        let flat_levels = levels(flat);
        let wide_levels = levels(wide);
        assert_eq!(flat_levels.len(), wide_levels.len(), "the notes moved");

        let spread = |levels: &[i32]| {
            levels.iter().max().copied().unwrap_or(0) - levels.iter().min().copied().unwrap_or(0)
        };
        assert_eq!(
            spread(&flat_levels),
            0,
            "at zero every note is struck alike"
        );
        // Both ends of the claim, because both are the decision. A dial that did nothing at 1
        // would leave the hierarchy inaudible; a dial that scattered a part across half its own
        // level is what `WIDEST` was written to stop.
        let opened = spread(&wide_levels);
        assert!(
            (4..=15).contains(&opened),
            "at one the hierarchy is {opened} percent wide, which is not what `WIDEST` asks for"
        );

        // And the level stays roughly where it was. Roughly and not exactly: the spread opens
        // around a fixed point on the hierarchy, and which weights a part actually writes on
        // depends on the part.
        let mean = |levels: &[i32]| levels.iter().sum::<i32>() as f32 / levels.len().max(1) as f32;
        assert!(
            (mean(&flat_levels) - mean(&wide_levels)).abs() < 8.0,
            "flattening moved the level: {} against {}",
            mean(&flat_levels),
            mean(&wide_levels)
        );
    }

    #[test]
    fn syncopation_moves_a_part_off_the_beat_without_making_it_busier() {
        // It lifts the weak steps toward the strong ones rather than adding notes, which is what
        // makes it a separate dial from the density rather than a second way to spell it.
        let at = |syncopation: f32| {
            let mut song = lead(8, 6);
            song.settings.mood.syncopation = syncopation;
            song.draft().1
        };
        let square = at(0.0);
        let awkward = at(1.0);
        let (square, awkward) = (part(&square, "lead"), part(&awkward, "lead"));

        let off_the_beat = |draft: &PartDraft| {
            draft
                .notes
                .iter()
                .filter(|note| note.start.raw() % 960 != 0)
                .count() as f32
                / draft.notes.len().max(1) as f32
        };
        assert!(
            off_the_beat(awkward) > off_the_beat(square),
            "{:.2} of the awkward take is off the beat against {:.2} of the square one",
            off_the_beat(awkward),
            off_the_beat(square)
        );
    }

    /// How far a part's strokes sit from their own mean level, as a fraction of that level.
    fn stroke_spread(draft: &PartDraft) -> f32 {
        let count = draft.notes.len();
        if count < 2 {
            return 0.0;
        }
        let mean = draft.notes.iter().map(|note| note.velocity).sum::<f32>() / count as f32;
        let squares = draft
            .notes
            .iter()
            .map(|note| (note.velocity - mean) * (note.velocity - mean))
            .sum::<f32>();
        (squares / count as f32).sqrt() / mean
    }

    #[test]
    fn no_part_varies_by_more_than_a_stroke_should() {
        // The complaint this came out of was a kit that sounded badly played rather than humanly
        // played: a rock hat ran from 0.20 to 1.00 and its strokes were spread by 43 per cent of
        // their own level, and every lead by a quarter. A stroke varying is a player phrasing; a
        // level varying by half is a player missing.
        //
        // A sixth, which is a little over the ten per cent this was aimed at.
        //
        // A ghost is left out of the count, because it is the one stroke that is quiet on
        // purpose: a different stroke, at about half a full one, and not a full one that came
        // out soft. What the complaint was about is strokes of one kind coming out at different
        // levels, and no hat is spelled with a ghost for exactly that reason. So a kit voice is
        // measured over the strokes its groove spells in full, which leaves out the ghosts the
        // groove spells, the one a snare answers its own bar with, and the fill — a rise is not
        // an unevenness either.
        for groove in ["basic-rock", "eight-beat", "sixteen-beat", "bossa-nova"] {
            for seed in 0..4u64 {
                let mut song = Song {
                    seed,
                    bars: 8,
                    ..Song::default()
                };
                song.settings.groove = groove.to_string();
                let (frame, parts) = song.draft();
                for (mut draft, declared) in parts.into_iter().zip(&song.parts) {
                    if let Some(voice) = declared.role.drum_voice() {
                        let pattern = crate::frame::groove_pattern(groove, voice);
                        draft.notes.retain(|note| {
                            let step = frame.grid.step_of(note.start) % frame.grid.steps_per_bar();
                            matches!(
                                pattern.at(step),
                                Some(crate::rhythm::Accent::Normal | crate::rhythm::Accent::Strong)
                            )
                        });
                    }
                    let spread = stroke_spread(&draft);
                    assert!(
                        spread < 0.16,
                        "{groove} seed {seed} · {} varies by {:.0} per cent of its own level",
                        draft.name,
                        spread * 100.0
                    );
                }
            }
        }
    }
}
