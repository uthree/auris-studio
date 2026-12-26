//! Writing one part over one stretch of a document's harmony.
//!
//! A recipe, a range, and whatever chords the document already holds under that range: a
//! one-section [`Frame`] is built over the range and handed to [`write_parts`]. Nothing here asks
//! for a key, a form or a roster — a person who has written a chord progression onto a timeline
//! and wants a bass line under bars nine to sixteen has none of that and should not have to
//! invent it.

use auris_core::harmony::Harmony;
use auris_core::time::{SignatureMap, Ticks, TimeSignature};
use auris_core::{ClipPreset, ClipRecipe, Note, Subdivision};

use crate::frame::{Frame, SectionPlan, skeleton};
use crate::parts::{ScoreSettings, write_parts};
use crate::rhythm::{DrumVoice, Grid};
use crate::spec::{Mood, PartSpec, Role};
use crate::theory::chart::HarmonicEvent;
use crate::theory::key::Key;

/// The roles a preset writes.
///
/// One for everything except the drums, where a kick, a snare and a hat share an instrument and so
/// belong in one clip: they are written as three parts and their notes land in one place.
pub fn roles_of(preset: ClipPreset) -> &'static [Role] {
    match preset {
        ClipPreset::Lead => &[Role::Melody],
        ClipPreset::Chords => &[Role::Chords],
        ClipPreset::Pad => &[Role::Pad],
        ClipPreset::Arp => &[Role::Arp],
        ClipPreset::Bass => &[Role::Bass],
        ClipPreset::Drums => &[Role::Kick, Role::Snare, Role::Hat],
        ClipPreset::Kick => &[Role::Kick],
        ClipPreset::Snare => &[Role::Snare],
        ClipPreset::Hat => &[Role::Hat],
    }
}

/// A drum a kit clip strikes that is not one of its parts.
///
/// A kit is three writers and a drummer has more than three things to hit. The ones a join is
/// marked with are reached for by a hand that is already playing: see
/// [`PartSpec::crash`](crate::PartSpec::crash).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct KitReach {
    /// The voice name its notes carry, the way a part's notes carry the part's.
    pub name: &'static str,
    /// The musical role a kit map assigns a sound to.
    pub role: auris_core::project::DrumRole,
    /// The drum itself, for the General MIDI note it has when no map says otherwise.
    pub voice: DrumVoice,
    /// The part whose hand reaches for it, and whose drum is struck instead when a kit has
    /// nothing assigned to [`Self::role`].
    pub hand: Role,
}

/// The drums a preset's clip may strike beyond the ones [`roles_of`] writes.
///
/// Only the whole kit has any. A clip that is one drum is one drum: somebody who asked for a
/// hat on a track of its own did not ask for a cymbal on it.
pub fn kit_reach(preset: ClipPreset) -> &'static [KitReach] {
    use auris_core::project::DrumRole;
    match preset {
        ClipPreset::Drums => &[
            KitReach {
                name: "crash",
                role: DrumRole::Crash,
                voice: DrumVoice::Crash,
                hand: Role::Hat,
            },
            KitReach {
                name: "tom",
                role: DrumRole::Tom,
                voice: DrumVoice::Percussion,
                hand: Role::Snare,
            },
            KitReach {
                name: "open-hat",
                role: DrumRole::OpenHat,
                voice: DrumVoice::OpenHat,
                hand: Role::Hat,
            },
        ],
        _ => &[],
    }
}

/// The clip preset that writes a role on its own.
///
/// The inverse of [`roles_of`] for every preset but [`ClipPreset::Drums`], which names the
/// composite kit; each voice inside it uses the preset of its own role.
pub fn preset_of(role: Role) -> ClipPreset {
    match role {
        Role::Melody => ClipPreset::Lead,
        Role::Chords => ClipPreset::Chords,
        Role::Pad => ClipPreset::Pad,
        Role::Arp => ClipPreset::Arp,
        Role::Bass => ClipPreset::Bass,
        Role::Kick => ClipPreset::Kick,
        Role::Snare => ClipPreset::Snare,
        Role::Hat => ClipPreset::Hat,
    }
}

/// Reads a recipe's motif as it is typed — scale steps such as `0 2 4 2`.
///
/// The steps run from -9 to 9 and there are two to thirty-two of them, which are the bounds
/// [`motif_of`](crate::motif_of) writes within, so a motif read back off a melody can always be
/// typed in again.
pub fn parse_motif(text: &str) -> Result<Vec<i32>, String> {
    let mut motif = Vec::new();
    for token in text.split_whitespace() {
        let degree: i32 = token
            .parse()
            .map_err(|_| format!("`{token}` is not a scale step; write numbers like 0 2 4 2"))?;
        if !(-9..=9).contains(&degree) {
            return Err(format!(
                "`{token}` is further from the anchor than a tune wanders; steps run from -9 to 9"
            ));
        }
        motif.push(degree);
    }
    match motif.len() {
        0 => Err("there are no steps in it; write numbers like 0 2 4 2".to_string()),
        1 => Err("one note is not a line; give it at least two".to_string()),
        2..=32 => Ok(motif),
        _ => Err("more than 32 notes is a melody rather than a motif".to_string()),
    }
}

/// Writes one part over the harmony under `start .. start + length`.
///
/// The notes come back positioned from the *clip's* own start, which is where a
/// [`MidiClip`](auris_core::MidiClip) wants them, and sorted so that two runs of the same recipe
/// compare equal.
///
/// `section` is the label of the timeline stretch the clip sits in, with which occurrence of
/// that label it is — the composer's hint. Every stream the part draws from is keyed by it, so
/// two clips written into stretches both called サビ draw the same figures. With no section
/// named, the preset keys the streams, so an unstructured timeline writes what it always wrote.
///
/// No tempo comes in, and that is a change worth a sentence: the humanisation used to be baked
/// into the notes here, and its dial is a *time* — milliseconds cannot become ticks without a
/// tempo. The wander now happens on the clip's performance stack, at playback, where the
/// document's own tempo map is in force; the text a phrase writes never cared how fast its
/// ticks go by.
///
/// Melodic parts need chords under the range. Drum parts use the range's meter and groove
/// directly, so they also play on an empty timeline without adding any harmony. A positive
/// partial bar is written and clipped to the requested length; an empty range writes nothing.
pub fn write_phrase(
    harmony: &Harmony,
    start: Ticks,
    length: Ticks,
    meter: TimeSignature,
    recipe: &ClipRecipe,
    section: Option<(&str, usize)>,
) -> Vec<Note> {
    write_reaching(harmony, start, length, meter, recipe, section, None)
}

/// The drums one voice of a split kit may reach for, as the notes its kit's map assigns them.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct Reach {
    crash: Option<u8>,
    tom: Option<u8>,
    open_hat: Option<u8>,
}

/// What `voice` of the split kit `kit` reaches for.
///
/// A kit becomes its voices the moment somebody edits one of their rhythms, and a voice is
/// written as a clip of one drum — which reaches for nothing. So the first rewrite after an
/// edit to the kick's rhythm took the crash and the tom away from a hat and a snare nobody had
/// touched. The kit's map still says which notes they are, and the hat and the snare are still
/// the hands that reach: the first voice of each role, and not at all when the kit already has
/// a voice of its own for that drum, whose strokes somebody wrote.
fn reached(kit: &ClipRecipe, voice: &auris_core::DrumVoiceRecipe) -> Reach {
    let mut reach = Reach::default();
    let Some(map) = &kit.drum_map else {
        return reach;
    };
    let first_of_its_role = kit
        .drum_voices
        .iter()
        .find(|other| other.role == voice.role)
        .is_some_and(|first| std::ptr::eq(first, voice));
    for extra in kit_reach(ClipPreset::Drums) {
        if !first_of_its_role
            || extra.hand.drum_role() != Some(voice.role)
            || kit.drum_voices.iter().any(|other| other.role == extra.role)
        {
            continue;
        }
        let note = map.voices.get(&extra.role).copied();
        match extra.voice {
            DrumVoice::Crash => reach.crash = note,
            DrumVoice::OpenHat => reach.open_hat = note,
            _ => reach.tom = note,
        }
    }
    reach
}

/// [`write_phrase`], with what a split kit's voice reaches for handed in: see [`reached`].
fn write_reaching(
    harmony: &Harmony,
    start: Ticks,
    length: Ticks,
    meter: TimeSignature,
    recipe: &ClipRecipe,
    section: Option<(&str, usize)>,
    reach: Option<Reach>,
) -> Vec<Note> {
    if recipe.preset == ClipPreset::Drums && !recipe.drum_voices.is_empty() {
        let mut notes = Vec::new();
        for voice in &recipe.drum_voices {
            let note = match &recipe.drum_map {
                Some(map) => match map.voices.get(&voice.role) {
                    Some(note) => *note,
                    None => continue,
                },
                None => voice.note,
            };
            let written = match &voice.recipe {
                Some(writer) => {
                    let mut writer = *writer.clone();
                    // Nested kits have no musical meaning; keep malformed stored recipes bounded.
                    writer.drum_voices.clear();
                    writer.drum_map = None;
                    writer.drum_note = Some(note.min(127));
                    let reach = Some(reached(recipe, voice));
                    write_reaching(harmony, start, length, meter, &writer, section, reach)
                }
                None => voice.fixed_notes.clone(),
            };
            notes.extend(written.into_iter().filter_map(|mut written| {
                if written.start < Ticks::ZERO || written.start >= length {
                    return None;
                }
                // A drum the voice reached for keeps its own note and its own name; everything
                // else is the voice's.
                let reached = written.pitch != note.min(127)
                    && kit_reach(ClipPreset::Drums)
                        .iter()
                        .any(|reach| reach.name == written.drum_voice);
                if !reached {
                    written.drum_voice = voice.name.clone();
                    written.pitch = note.min(127);
                }
                written.length = written.length.min(length - written.start).max(Ticks(1));
                Some(written)
            }));
        }
        notes.sort_by_key(|note| (note.start.raw(), note.pitch));
        cut_break(&mut notes, recipe, length, meter);
        return notes;
    }
    // The reference grid: the meter at the default subdivision. It decides the bar and the drums,
    // both of which every subdivision agrees on. Which grid a part's own figures land on is the
    // part's business, and is set on the roster below.
    let grid = Grid::new(meter, Subdivision::default().steps_per_beat());
    let bar_ticks = grid.bar_ticks().raw().max(1);
    let positive_length = length.raw().max(0);
    let bars = (positive_length / bar_ticks + i64::from(positive_length % bar_ticks != 0)) as usize;
    if bars == 0 {
        return Vec::new();
    }

    // The harmony under the range, moved so the range's start is zero — which is the frame of
    // reference a `SectionPlan` uses and, conveniently, the one a clip uses too.
    //
    // One meter for the whole range rather than the document's map: `Grid` above has already
    // baked this meter into every figure the parts will play, so a clip is written in the meter
    // it begins in and a change part way through it does not reshape the bars behind it. The
    // caller passes the signature in force at `start`.
    let mut events = harmony.events_in(start, start + length, &SignatureMap::constant(meter));
    for event in &mut events {
        event.start -= start;
    }
    if events.is_empty() && !recipe.preset.is_drums() {
        return Vec::new();
    }
    // Drum writers read the grid and section length, not harmonic events or the melodic
    // skeleton. Passing an empty frame through keeps their existing groove and seed behavior.

    // The key at the range's start goes on the section plan, but nothing melodic hangs off it
    // any more: the skeleton and the melody's scale walk both read each event's own key, which
    // is what lets a modulation inside the range move the scale at the tick it moves the chords.
    let key = harmony.key_at(start);
    // Keyed by the timeline's own section when it names one — the label is the composer's
    // hint, and what makes two clips in stretches both called サビ recognisably one idea — and
    // by the preset otherwise, so that changing the preset writes a different part and an
    // unstructured timeline writes what it always wrote.
    let (section_key, instance) = match section {
        Some((label, instance)) => (label, instance.max(1)),
        None => (recipe.preset.name(), 1),
    };
    let mut frame = frame_over(
        grid,
        events,
        key,
        length,
        recipe.seed,
        (section_key, instance),
        recipe.intensity,
        recipe.style,
        mood_for(recipe),
    );
    // What the clip leads into, which its own events cannot say: they stop at its edge, and the
    // document's harmony does not.
    let next_chord = harmony.chord_at(start + length);
    for section in &mut frame.sections {
        section.next_chord = next_chord;
    }

    let settings = ScoreSettings {
        style: recipe.style,
        mood: frame.mood,
        // A phrase is written straight: its swing is played by the clip's performance stack.
        swing: 50,
        dynamics: recipe.dynamics.clamp(0.0, 1.0),
        fill: recipe.fill.clamp(0.0, 1.0),
        groove: recipe.groove.clone(),
        motif: recipe.motif.clone(),
    };

    let roster: Vec<PartSpec> = roles_of(recipe.preset)
        .iter()
        .filter_map(|role| {
            let mut part = PartSpec::of_role(role.name(), *role);
            part.rhythm = recipe
                .rhythm
                .as_deref()
                .and_then(crate::rhythm::Pattern::parse);
            part.vary_rhythm = recipe.vary_rhythm;
            part.note = recipe.drum_note;
            if let Some(map) = &recipe.drum_map
                && let Some(role) = role.drum_role()
            {
                part.note = Some(*map.voices.get(&role)?);
            }
            // What the part's hand may reach for. A kit with a map strikes what the map
            // assigns and nothing it does not; one with no map at all is General MIDI's; and a
            // recipe that names one note for everything has said what it wants struck.
            for reach in kit_reach(recipe.preset) {
                if reach.hand != *role {
                    continue;
                }
                let note = match &recipe.drum_map {
                    Some(map) => map.voices.get(&reach.role).copied(),
                    None => recipe.drum_note.is_none().then(|| reach.voice.pitch()),
                };
                match reach.voice {
                    DrumVoice::Crash => part.crash = note,
                    DrumVoice::OpenHat => part.open_hat = note,
                    _ => part.tom = note,
                }
            }
            // One voice of a split kit is a clip of one drum, and reaches for what its kit
            // says it may.
            if let Some(reach) = reach {
                match role {
                    Role::Hat => {
                        part.crash = reach.crash;
                        part.open_hat = reach.open_hat;
                    }
                    Role::Snare => part.tom = reach.tom,
                    _ => {}
                }
            }
            // A register somebody asked for, on top of the one the role implies. The one the
            // part chooses for itself is drawn from the seed, which is right for a take and no
            // use at all when the answer wanted is "the same thing, an octave up".
            part.octave += recipe.octave.clamp(-2, 2);
            // The recipe's dial, not the mood's: a person moving a slider expects that slider to
            // be what decides, rather than to be averaged with something they cannot see.
            part.density = Some(recipe.density.clamp(0.0, 1.0));
            // Keep articulation independent of role defaults when another dial moves.
            part.subdivision = recipe.subdivision;
            // Written legato, whatever the role would pick: how much of each note is held is
            // the performance stack's gate, so one dial decides it rather than two.
            part.gate = 1.0;
            part.low_root = recipe.low_root;
            part.strum = recipe.strum;
            part.voices = recipe.voices;
            part.figure = recipe.figure.clone();
            // The recipe decides a chord part's centre, and the octave dial still moves it when
            // nobody has set one.
            if matches!(role, Role::Chords | Role::Pad) {
                part.centre = Some(i32::from(recipe.chord_centre()));
            }
            Some(part)
        })
        .collect();

    let mut notes: Vec<Note> = write_parts(&settings, &roster, &frame)
        .into_iter()
        .zip(&roster)
        .flat_map(|(draft, part)| {
            let drums = recipe.preset.is_drums();
            let name = draft.name;
            draft.notes.into_iter().map(move |note| {
                // A drum the part reached for is a voice of its own: a kit map moves a crash
                // by its role, and one named `hat` would be moved onto the hat.
                let reached = [
                    (part.crash, "crash"),
                    (part.tom, "tom"),
                    (part.open_hat, "open-hat"),
                ]
                .into_iter()
                .find(|(reach, _)| {
                    *reach == Some(note.pitch) && part.drum_note() != Some(note.pitch)
                });
                let voice = match reached {
                    _ if !drums => String::new(),
                    Some((_, reach)) => reach.to_string(),
                    None => name.clone(),
                };
                (voice, note)
            })
        })
        .filter(|(_, draft)| draft.start >= Ticks::ZERO && draft.start < length)
        .map(|(voice, draft)| Note {
            drum_voice: voice,
            velocity: draft.velocity.clamp(0.0, 1.0),
            // Truncate rather than overhang: the scheduler drops a note that runs past its clip.
            ..Note::new(
                draft.pitch.min(127),
                draft.start,
                draft.length.min(length - draft.start).max(Ticks(1)),
            )
        })
        .collect();
    notes.sort_by_key(|note| (note.start.raw(), note.pitch));
    cut_break(&mut notes, recipe, length, meter);
    notes
}

/// Silences the end of a clip for the break its recipe asks for, if it asks for one.
///
/// Done to the notes a part has already written rather than by shortening what it writes over,
/// so a break leaves everything before it exactly as the same take plays it without one. See
/// [`ClipRecipe::break_beats`].
fn cut_break(notes: &mut Vec<Note>, recipe: &ClipRecipe, length: Ticks, meter: TimeSignature) {
    let Some(beats) = recipe.break_beats.filter(|beats| *beats > 0.0) else {
        return;
    };
    let silence = Ticks((f64::from(beats) * meter.beat_ticks().raw() as f64).round() as i64);
    if silence <= Ticks::ZERO || silence >= length {
        return;
    }
    let cutoff = length - silence;
    notes.retain_mut(|note| {
        if note.start >= cutoff {
            return false;
        }
        note.length = note.length.min(cutoff - note.start).max(Ticks(1));
        true
    });
}

/// The one-section frame a phrase is written against.
///
/// `events` are positioned from the range's start, which is the frame of reference a
/// [`SectionPlan`] uses and, conveniently, the one a clip uses too. What follows the range is
/// not in them, so [`SectionPlan::next_chord`] is left for a caller that knows.
#[allow(clippy::too_many_arguments)]
pub(crate) fn frame_over(
    grid: Grid,
    events: Vec<HarmonicEvent>,
    key: Key,
    length: Ticks,
    seed: u64,
    (section, instance): (&str, usize),
    intensity: f32,
    style: Option<crate::PerformanceStyle>,
    mood: Mood,
) -> Frame {
    let bar_ticks = grid.bar_ticks().raw().max(1);
    let positive = length.raw().max(0);
    let bars = (positive / bar_ticks + i64::from(positive % bar_ticks != 0)) as usize;
    // A clip is generated from a recipe, which has dials of its own and no brightness — so the
    // register is the neutral one. A recipe that grows a brightness of its own is what would
    // change this.
    let skeleton = skeleton(&events, seed, section, instance, 0.5);
    Frame {
        grid,
        sections: vec![SectionPlan {
            name: section.to_string(),
            instance,
            start: Ticks::ZERO,
            length,
            bars,
            phrases: crate::phrasing::plan_phrases(bars, style),
            key,
            intensity: intensity.clamp(0.0, 1.0),
            events,
            skeleton,
            next_chord: None,
        }],
        length,
        seed,
        mood,
    }
}

/// Applies an accepted sound assignment to future writes of this recipe.
///
/// Missing roles are omitted, including when the accepted map is empty. The mapping describes
/// musical use and carries no acoustic label or confidence override.
pub fn apply_drum_map(recipe: &mut ClipRecipe, map: &auris_core::project::DrumMap) {
    if !recipe.preset.is_drums() {
        return;
    }
    recipe.drum_map = Some(map.clone());
    for voice in &mut recipe.drum_voices {
        if let Some(note) = map.voices.get(&voice.role) {
            voice.note = *note;
            for accent in &mut voice.fixed_notes {
                accent.pitch = *note;
            }
            if let Some(writer) = &mut voice.recipe {
                writer.drum_note = Some(*note);
            }
        }
    }
}

/// The mood a recipe implies.
///
/// A recipe has two dials where a [`Mood`] has four, because two is what a person can hold in
/// their head while listening. Density is passed to the parts directly, so what is left for the
/// mood to carry is how hard and how loose the playing is.
fn mood_for(recipe: &ClipRecipe) -> Mood {
    Mood {
        energy: recipe.intensity.clamp(0.0, 1.0),
        // The recipe's own, not a number derived from how hard the part is played. Deriving it
        // was defensible while only the melody read it; the comping figures read it now, so
        // "square" and "awkward" is a choice somebody should be able to make on its own.
        syncopation: recipe.syncopation.clamp(0.0, 1.0),
        ..Mood::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::theory::chart::Chart;
    use auris_core::theory::key::Key;

    #[test]
    fn accepted_assignments_never_fill_missing_roles_with_conventional_notes() {
        use auris_core::project::{DrumMap, DrumRole};
        let mut recipe = ClipRecipe::new(ClipPreset::Drums, 4);
        let harmony = axis();
        let meter = TimeSignature::default();
        // A silent map stays silent even though this preset would otherwise write a whole kit.
        apply_drum_map(&mut recipe, &DrumMap::default());
        assert!(
            write_phrase(
                &harmony,
                Ticks::ZERO,
                meter.ticks_per_bar(),
                meter,
                &recipe,
                None
            )
            .is_empty()
        );
        let map = DrumMap::from_voices([(DrumRole::Kick, 73)]);
        apply_drum_map(&mut recipe, &map);
        let notes = write_phrase(
            &harmony,
            Ticks::ZERO,
            meter.ticks_per_bar() * 4,
            meter,
            &recipe,
            None,
        );
        assert!(!notes.is_empty());
        assert!(
            notes
                .iter()
                .all(|note| note.pitch == 73 && note.drum_voice == "kick")
        );
    }

    const BAR: Ticks = Ticks(3840);

    fn four_four() -> TimeSignature {
        TimeSignature::new(4, 4)
    }

    /// Four bars of the axis progression in C major, starting at bar one.
    fn axis() -> Harmony {
        let mut harmony = Harmony::in_key(Key::parse("C major").unwrap());
        harmony.stamp(
            &Chart::parse("| I | V | vi | IV |").unwrap(),
            Ticks::ZERO,
            4,
            four_four(),
        );
        harmony
    }

    fn phrase(preset: ClipPreset, seed: u64) -> Vec<Note> {
        write_phrase(
            &axis(),
            Ticks::ZERO,
            BAR * 4,
            four_four(),
            &ClipRecipe::new(preset, seed),
            None,
        )
    }

    #[test]
    fn local_takes_keep_the_authored_motif_and_rhythm() {
        let mut recipe = ClipRecipe::new(ClipPreset::Lead, 41);
        recipe.motif = vec![1, 3, 5, 3];
        recipe.rhythm = Some("x...x...x...x...".into());
        let write = |recipe: &ClipRecipe| {
            write_phrase(&axis(), Ticks::ZERO, BAR * 4, four_four(), recipe, None)
        };
        let authored = write(&recipe);
        assert!(!authored.is_empty());
        assert_eq!(authored, write(&recipe));
        recipe.motif.clear();
        assert_ne!(
            authored,
            write(&recipe),
            "regeneration must read the stored motif"
        );
        recipe.motif = vec![1, 3, 5, 3];
        recipe.rhythm = Some("x...............".into());
        assert!(
            write(&recipe).len() < authored.len(),
            "authored rhythm must control note onsets"
        );
    }

    #[test]
    fn a_single_drum_voice_writes_only_itself() {
        // A voice can be written independently while sharing its instrument with the whole kit.
        let pitches = |preset| {
            let mut out: Vec<u8> = phrase(preset, 3).iter().map(|note| note.pitch).collect();
            out.sort_unstable();
            out.dedup();
            out
        };
        assert_eq!(pitches(ClipPreset::Kick), vec![36]);
        assert_eq!(pitches(ClipPreset::Snare), vec![38]);
        assert_eq!(pitches(ClipPreset::Hat), vec![42]);
        // And together they are the kit: the same three voices, and the two drums their hands
        // reach for at a join.
        let kit = pitches(ClipPreset::Drums);
        assert!([36, 38, 42].iter().all(|pitch| kit.contains(pitch)));
        assert!(
            kit.iter()
                .all(|pitch| [36, 38, 42, 46, 47, 49].contains(pitch))
        );
    }

    #[test]
    fn a_kit_split_into_its_voices_still_reaches_for_the_crash_and_the_tom() {
        use auris_core::DrumVoiceRecipe;
        use auris_core::project::{DrumMap, DrumRole};
        // What editing one rhythm in the grid does to a kit: every part becomes a voice with
        // a writer of its own. The first rewrite after that used to lose the crash and the
        // tom, from a hat and a snare nobody had touched.
        let split = |seed: u64| {
            let mut kit = ClipRecipe::new(ClipPreset::Drums, seed);
            kit.fill = 1.0;
            kit.intensity = 1.0;
            kit.drum_map = Some(DrumMap::from_voices([
                (DrumRole::Kick, 36),
                (DrumRole::Snare, 38),
                (DrumRole::ClosedHat, 42),
                (DrumRole::Crash, 49),
                (DrumRole::Tom, 47),
            ]));
            for (name, role, preset, note) in [
                ("kick", DrumRole::Kick, ClipPreset::Kick, 36),
                ("snare", DrumRole::Snare, ClipPreset::Snare, 38),
                ("hat", DrumRole::ClosedHat, ClipPreset::Hat, 42),
            ] {
                let mut writer = kit.clone();
                writer.preset = preset;
                writer.drum_voices.clear();
                writer.drum_map = None;
                writer.drum_note = Some(note);
                kit.drum_voices.push(DrumVoiceRecipe {
                    name: name.into(),
                    role,
                    note,
                    recipe: Some(Box::new(writer)),
                    fixed_notes: Vec::new(),
                });
            }
            kit
        };
        let write = |recipe: &ClipRecipe| {
            write_phrase(&axis(), Ticks::ZERO, BAR * 16, four_four(), recipe, None)
        };
        let voices = |notes: &[Note], voice: &str| -> Vec<u8> {
            let mut pitches: Vec<u8> = notes
                .iter()
                .filter(|note| note.drum_voice == voice)
                .map(|note| note.pitch)
                .collect();
            pitches.sort_unstable();
            pitches.dedup();
            pitches
        };
        let mut travelled = 0;
        for seed in 0..16u64 {
            let kit = split(seed);
            let notes = write(&kit);
            assert_eq!(voices(&notes, "crash"), vec![49], "seed {seed}");
            assert_eq!(voices(&notes, "hat"), vec![42]);
            assert_eq!(voices(&notes, "snare"), vec![38]);
            travelled += usize::from(voices(&notes, "tom") == vec![47]);

            // A hat whose rhythm somebody wrote plays what was written, and crashes nowhere.
            let mut authored = kit.clone();
            authored.drum_voices[2].recipe.as_mut().unwrap().rhythm = Some("x.x.x.x.".into());
            assert!(voices(&write(&authored), "crash").is_empty());

            // A kit with a crash voice of its own has had its crashes written for it.
            let mut accented = kit.clone();
            accented.drum_voices.push(DrumVoiceRecipe {
                name: "accent".into(),
                role: DrumRole::Crash,
                note: 49,
                recipe: None,
                fixed_notes: vec![Note::new(49, BAR * 4, Ticks(240))],
            });
            let written = write(&accented);
            assert!(voices(&written, "crash").is_empty(), "seed {seed}");
            assert_eq!(voices(&written, "accent"), vec![49]);

            // And a map that assigns no tom is a kit without one.
            let mut small = kit.clone();
            small
                .drum_map
                .as_mut()
                .unwrap()
                .voices
                .remove(&DrumRole::Tom);
            assert!(voices(&write(&small), "tom").is_empty());
        }
        assert!(
            (3..=13).contains(&travelled),
            "{travelled} of 16 split kits used the tom"
        );
    }

    #[test]
    fn a_break_silences_the_end_of_every_part_and_leaves_the_rest_alone() {
        let length = BAR * 4;
        let write = |recipe: &ClipRecipe, meter: TimeSignature, length: Ticks| {
            write_phrase(&axis(), Ticks::ZERO, length, meter, recipe, None)
        };
        for preset in ClipPreset::ALL {
            let mut recipe = ClipRecipe::new(preset, 3);
            // Busy, so that every part has something in the last bar to lose.
            recipe.density = 0.9;
            let whole = write(&recipe, four_four(), length);
            recipe.break_beats = Some(2.0);
            let stopped = write(&recipe, four_four(), length);
            let cutoff = length - Ticks::QUARTER * 2;
            let expected: Vec<Note> = whole
                .iter()
                .filter(|note| note.start < cutoff)
                .cloned()
                .map(|mut note| {
                    note.length = note.length.min(cutoff - note.start);
                    note
                })
                .collect();
            assert!(!expected.is_empty(), "{}", preset.name());
            assert_eq!(stopped, expected, "{}", preset.name());
            assert_ne!(stopped, whole, "{} played into the break", preset.name());

            // No break, one that rounds to nothing, and one that would leave no clip.
            for beats in [0.0, -1.0, f32::NAN, 16.0, 40.0] {
                recipe.break_beats = Some(beats);
                assert_eq!(
                    write(&recipe, four_four(), length),
                    whole,
                    "{} at {beats} beats",
                    preset.name()
                );
            }
        }

        // In 6/8 a beat is a dotted quarter, so one of them is half of the last bar.
        let six_eight = TimeSignature::new(6, 8);
        let length = six_eight.ticks_per_bar() * 2;
        let mut recipe = ClipRecipe::new(ClipPreset::Drums, 3);
        recipe.groove = "six-eight".into();
        recipe.break_beats = Some(1.0);
        let notes = write(&recipe, six_eight, length);
        let cutoff = length - six_eight.beat_ticks();
        assert!(notes.iter().all(|note| note.start + note.length <= cutoff));
        assert!(
            notes
                .iter()
                .any(|note| note.start >= six_eight.ticks_per_bar())
        );
    }

    #[test]
    fn a_break_stops_every_voice_of_a_split_kit() {
        use auris_core::DrumVoiceRecipe;
        use auris_core::project::DrumRole;
        let mut kit = ClipRecipe::new(ClipPreset::Drums, 3);
        kit.drum_voices.push(DrumVoiceRecipe {
            name: "hat".into(),
            role: DrumRole::ClosedHat,
            note: 42,
            recipe: Some(Box::new(ClipRecipe::new(ClipPreset::Hat, 3))),
            fixed_notes: Vec::new(),
        });
        kit.drum_voices.push(DrumVoiceRecipe {
            name: "crash".into(),
            role: DrumRole::Crash,
            note: 49,
            recipe: None,
            fixed_notes: vec![
                Note::new(49, Ticks::ZERO, BAR * 2),
                Note::new(49, BAR + Ticks::QUARTER * 3, Ticks(120)),
            ],
        });
        kit.break_beats = Some(1.0);
        let notes = write_phrase(&axis(), Ticks::ZERO, BAR * 2, four_four(), &kit, None);
        let cutoff = BAR * 2 - Ticks::QUARTER;
        assert!(notes.iter().all(|note| note.start + note.length <= cutoff));
        assert!(notes.iter().any(|note| note.drum_voice == "hat"));
        let crashes: Vec<_> = notes
            .iter()
            .filter(|note| note.drum_voice == "crash")
            .map(|note| (note.start, note.length))
            .collect();
        assert_eq!(crashes, vec![(Ticks::ZERO, cutoff)]);
    }

    #[test]
    fn two_clips_over_the_same_chords_push_the_same_changes_however_they_are_cut() {
        // A clip is one part with a seed of its own, and a comp that drew its push from that
        // seed pushed alone: the keyboard half a beat early over a bass restriking the old
        // root on the line. Whether a change is pushed is read off the change.
        const HALF_BEAT: Ticks = Ticks(480);
        // The bar lines a part arrives at early: a note begun half a beat before the line and
        // held across it, with nothing struck on the line itself.
        let pushed = |notes: &[Note], bars: i64| -> Vec<i64> {
            (1..bars)
                .filter(|bar| {
                    let line = BAR * *bar;
                    notes.iter().any(|note| {
                        note.start == line - HALF_BEAT && note.start + note.length > line
                    }) && !notes.iter().any(|note| note.start == line)
                })
                .collect()
        };
        let charts = [
            "| I | V | vi | IV |",
            "| IV | V | iii | vi |",
            "| vi | IV | I | V |",
            "| I | vi | IV | V |",
            "| ii | V | I | vi |",
            "| I | IV | V | IV |",
        ];
        let mut pushed_changes = 0;
        for chart in charts {
            let mut harmony = Harmony::in_key(Key::parse("C major").unwrap());
            harmony.stamp(&Chart::parse(chart).unwrap(), Ticks::ZERO, 8, four_four());
            let write = |preset: ClipPreset, seed: u64, syncopation: f32| {
                let mut recipe = ClipRecipe::new(preset, seed);
                recipe.style = Some(crate::PerformanceStyle::Rock);
                recipe.syncopation = syncopation;
                write_phrase(&harmony, Ticks::ZERO, BAR * 8, four_four(), &recipe, None)
            };
            let band = pushed(&write(ClipPreset::Chords, 0, 1.0), 8);
            pushed_changes += band.len();
            // The same eight bars as two clips of four: every change inside either clip is
            // pushed or not as it was in the one clip of eight. The change at the cut is
            // nobody's — neither clip holds both its chords.
            let half = |from: i64| {
                let mut recipe = ClipRecipe::new(ClipPreset::Chords, 5);
                recipe.style = Some(crate::PerformanceStyle::Rock);
                recipe.syncopation = 1.0;
                let notes = write_phrase(&harmony, BAR * from, BAR * 4, four_four(), &recipe, None);
                pushed(&notes, 4)
                    .into_iter()
                    .map(|line| line + from)
                    .collect::<Vec<_>>()
            };
            let cut: Vec<i64> = half(0).into_iter().chain(half(4)).collect();
            let uncut: Vec<i64> = band.iter().copied().filter(|line| *line != 4).collect();
            assert_eq!(
                cut, uncut,
                "{chart}: two clips of four pushed other changes"
            );
            for seed in 1..12u64 {
                assert_eq!(
                    pushed(&write(ClipPreset::Chords, seed, 1.0), 8),
                    band,
                    "{chart}: another take of the comp pushed other changes"
                );
                let bass = write(ClipPreset::Bass, seed * 31, 1.0);
                // A walking line is on every beat by definition and pushes nothing.
                let walks = (0..8).all(|bar| {
                    let mut steps: Vec<i64> = bass
                        .iter()
                        .filter(|note| note.start.raw() / BAR.raw() == bar)
                        .map(|note| note.start.raw() % BAR.raw() / 240)
                        .collect();
                    steps.dedup();
                    steps == vec![0, 4, 8, 12]
                });
                if !walks {
                    assert_eq!(
                        pushed(&bass, 8),
                        band,
                        "{chart}, seed {seed}: the bass and the comp pushed different changes"
                    );
                }
                // The pushed note is the root it arrives at.
                for bar in pushed(&bass, 8) {
                    let line = BAR * bar;
                    let early = bass
                        .iter()
                        .find(|note| note.start == line - HALF_BEAT)
                        .unwrap();
                    let arriving = harmony.chord_at(line).unwrap().bass_class();
                    assert_eq!(
                        crate::theory::pitch::PitchClass::new(i32::from(early.pitch)),
                        arriving,
                        "{chart}, seed {seed}: pushed onto something other than the new root"
                    );
                }
                // And with the dial at zero nobody pushes anything.
                assert!(pushed(&write(ClipPreset::Chords, seed, 0.0), 8).is_empty());
                assert!(pushed(&write(ClipPreset::Bass, seed * 31, 0.0), 8).is_empty());
            }
        }
        // A quarter of all changes at the top of the dial: some of these forty-two, not most.
        assert!(
            (2..24).contains(&pushed_changes),
            "{pushed_changes} of {} changes are pushed",
            charts.len() * 7
        );
    }

    #[test]
    fn a_kit_reaches_for_the_crash_and_the_tom_its_map_assigns_and_no_others() {
        use auris_core::project::{DrumMap, DrumRole};
        let write = |recipe: &ClipRecipe| {
            write_phrase(&axis(), Ticks::ZERO, BAR * 16, four_four(), recipe, None)
        };
        let reached = |recipe: &ClipRecipe, voice: &str| -> Vec<u8> {
            let mut pitches: Vec<u8> = write(recipe)
                .iter()
                .filter(|note| note.drum_voice == voice)
                .map(|note| note.pitch)
                .collect();
            pitches.sort_unstable();
            pitches.dedup();
            pitches
        };
        let mut crashed = 0;
        let mut travelled = 0;
        for seed in 0..16u64 {
            let mut recipe = ClipRecipe::new(ClipPreset::Drums, seed);
            recipe.fill = 1.0;
            recipe.intensity = 1.0;
            // With no map a kit is General MIDI's, and the notes say which drum they are: a
            // kit map moves a note by its voice's role.
            assert_eq!(reached(&recipe, "hat"), vec![42]);
            assert_eq!(reached(&recipe, "snare"), vec![38]);
            assert_eq!(reached(&recipe, "crash"), vec![49], "seed {seed}");
            travelled += usize::from(reached(&recipe, "tom") == vec![47]);
            crashed += 1;

            // A map names what the kit has. What it does not assign is not struck, and the
            // strokes stay with the hands they would have left.
            let full = write(&recipe).len();
            recipe.drum_map = Some(DrumMap::from_voices([
                (DrumRole::Kick, 60),
                (DrumRole::Snare, 61),
                (DrumRole::ClosedHat, 62),
                (DrumRole::Crash, 63),
            ]));
            assert_eq!(reached(&recipe, "crash"), vec![63]);
            assert_eq!(reached(&recipe, "tom"), Vec::<u8>::new());
            assert_eq!(reached(&recipe, "snare"), vec![61]);
            assert_eq!(write(&recipe).len(), full, "a missing tom lost its strokes");

            // One drum on a track of its own is one drum.
            for preset in [ClipPreset::Hat, ClipPreset::Snare] {
                let mut single = ClipRecipe::new(preset, seed);
                single.fill = 1.0;
                single.intensity = 1.0;
                let mut pitches: Vec<u8> = write(&single).iter().map(|n| n.pitch).collect();
                pitches.dedup();
                assert_eq!(pitches.len(), 1, "{preset:?} reached for another drum");
            }
        }
        assert_eq!(crashed, 16);
        assert!(
            (3..=13).contains(&travelled),
            "{travelled} of 16 kits used the tom"
        );
    }

    #[test]
    fn drum_presets_keep_the_same_take_without_harmony() {
        let empty = Harmony::in_key(Key::parse("C major").unwrap());
        for meter in [four_four(), TimeSignature::new(7, 8)] {
            let length = meter.ticks_per_bar() * 2 + Ticks::QUARTER;
            for groove in ["basic-rock", "bossa-nova"] {
                for preset in ClipPreset::ALL
                    .into_iter()
                    .filter(|preset| preset.is_drums())
                {
                    for seed in [1, 7] {
                        let mut recipe = ClipRecipe::new(preset, seed);
                        recipe.groove = groove.to_string();
                        let write = |harmony: &Harmony| {
                            write_phrase(
                                harmony,
                                Ticks::ZERO,
                                length,
                                meter,
                                &recipe,
                                Some(("Verse", 2)),
                            )
                        };
                        let notes = write(&empty);
                        assert!(!notes.is_empty(), "{preset:?}, {meter:?}, {groove}, {seed}");
                        assert_eq!(
                            notes,
                            write(&axis()),
                            "chords must not change the drum take"
                        );
                        assert_eq!(notes, write(&empty), "the seed still pins the take");
                        assert!(notes.iter().all(|note| note.start >= Ticks::ZERO
                            && note.end() <= length
                            && note.velocity > 0.0));
                        assert!(
                            notes.iter().any(|note| note.start >= meter.ticks_per_bar()),
                            "the kit must keep playing after the first bar"
                        );
                    }
                }
            }
        }
        assert!(empty.is_empty(), "generation must leave the harmony empty");
    }

    #[test]
    fn a_drum_clip_can_start_after_the_last_chord_and_clip_a_partial_bar() {
        let recipe = ClipRecipe::new(ClipPreset::Drums, 4);
        let start = BAR * 12;
        let length = Ticks::QUARTER * 2 + Ticks(75);
        let notes = write_phrase(&axis(), start, length, four_four(), &recipe, None);
        assert!(!notes.is_empty());
        assert!(
            notes.iter().any(|note| note.pitch == 38),
            "the backbeat inside this partial bar still plays"
        );
        assert!(
            notes
                .iter()
                .all(|note| note.start >= Ticks::ZERO && note.end() <= length)
        );
        for length in [Ticks::ZERO, Ticks(-1)] {
            assert!(write_phrase(&axis(), start, length, four_four(), &recipe, None).is_empty());
        }
    }

    #[test]
    fn every_preset_writes_something_playable() {
        for preset in ClipPreset::ALL {
            let notes = phrase(preset, 1);
            assert!(!notes.is_empty(), "{} wrote nothing", preset.name());
            for note in &notes {
                assert!(
                    note.start >= Ticks::ZERO,
                    "{} before the clip",
                    preset.name()
                );
                assert!(note.end() <= BAR * 4, "{} past the clip", preset.name());
                assert!(note.velocity > 0.0 && note.velocity <= 1.0);
            }
        }
    }

    #[test]
    fn bar_scoped_parts_write_into_a_fractional_final_bar() {
        let length = BAR * 2 + Ticks::from_beats(3.0);
        for preset in [
            ClipPreset::Lead,
            ClipPreset::Kick,
            ClipPreset::Snare,
            ClipPreset::Hat,
            ClipPreset::Drums,
        ] {
            let notes = write_phrase(
                &axis(),
                Ticks::ZERO,
                length,
                four_four(),
                &ClipRecipe::new(preset, 1),
                None,
            );
            assert!(
                notes.iter().any(|note| note.start >= BAR * 2),
                "{} left the partial bar silent",
                preset.name()
            );
            assert!(notes.iter().all(|note| note.end() <= length));
        }
    }

    #[test]
    fn the_same_recipe_writes_the_same_phrase_every_time() {
        for preset in ClipPreset::ALL {
            assert_eq!(phrase(preset, 9), phrase(preset, 9), "{}", preset.name());
        }
    }

    /// How much two takes have in common, as a fraction of everything either of them plays.
    ///
    /// Compares which pitch lands on which sixteenth, ignoring the few ticks humanisation shakes
    /// a note by — because a listener does too. Counted over the union of both takes, so a sparse
    /// take whose notes all appear inside a busy one still counts as different.
    fn overlap(preset: ClipPreset, one: u64, other: u64) -> f32 {
        let figure = |notes: Vec<Note>| -> Vec<(u8, i64)> {
            let mut out: Vec<(u8, i64)> = notes
                .iter()
                .map(|note| (note.pitch, note.start.snap_nearest(Ticks(240)).raw()))
                .collect();
            out.sort_unstable();
            out.dedup();
            out
        };
        let (a, b) = (figure(phrase(preset, one)), figure(phrase(preset, other)));
        let shared = a.iter().filter(|entry| b.contains(entry)).count();
        let union = a.len() + b.len() - shared;
        shared as f32 / union.max(1) as f32
    }

    #[test]
    fn another_take_is_a_take_a_listener_would_call_different() {
        // The bug this pins, and it is worth spelling out because the obvious test missed it:
        // four of the six presets used to write *byte for byte the same figure* for a different
        // seed, and differ only in the ticks humanisation shook them by. `assert_ne!` passed
        // happily. To a person pressing "another take" nothing happened at all.
        //
        // So the assertion is about what is heard, averaged over several pairs of seeds. An
        // average and not each pair: a part choosing between a handful of figures will sometimes
        // draw the same one twice, and that is honest variance rather than a fault. What it
        // cannot do, and what this catches, is score the same every time.
        let ceiling = |preset: ClipPreset| match preset {
            // A bass plays the root when the chord changes — that is the job — so two takes over
            // one progression share those notes however different the rest of the line is.
            ClipPreset::Bass => 0.85,
            // A pad holds the chord. All it can vary is the register and which notes of the chord
            // it sounds, so two takes of one are alike by design — it is a texture, not a part
            // with a figure in it. The ceiling is here to catch a pad that never changes at all,
            // which is what it used to do, and not to demand one that changes a lot.
            ClipPreset::Pad => 0.92,
            // A kit follows its groove, and the groove is the part somebody chose. This ceiling
            // has been 0.75 and then 0.90, and each time it was only that low because the kit
            // was being *sampled* rather than played: first a third of the hits the groove asked
            // for were dropped at the neutral dial, then four in ten of the hat's offbeats,
            // spelled as ghosts, were dropped in a verse. It was that dropping — not any musical
            // decision — that made one take differ from the next. The pattern as spelled now
            // plays whole, and what tells two takes apart is what a drummer would vary: the one
            // stroke the second bar of the cell answers the first with, and how the last bar
            // fills. Measured: kit 93 %, snare 66, kick 97. The ceilings are here to catch a
            // voice that never changes at all, not to demand one that changes as much as a
            // melody — a backbeat played differently is a different groove rather than another
            // take of this one.
            ClipPreset::Drums => 0.97,
            ClipPreset::Snare => 0.92,
            // A lone kick answers with a kick on the one offbeat eighth basic-rock leaves free,
            // in three cells in ten, and which cells is all two takes of it differ by.
            ClipPreset::Kick => 0.995,
            // And the hat has no room at all. It is the pulse: its line spells strokes and
            // never ghosts, the pattern as spelled always plays, and it has no answer because
            // it is what an answer is heard against — so another take of a lone hat *is* the
            // same line, honestly. What used to differ between takes was which of its strokes
            // were dropped, and that was sampling error wearing variety's clothes. There is
            // nothing here for a ceiling to catch.
            ClipPreset::Hat => f32::INFINITY,
            _ => 0.55,
        };
        // Every offender, not the first: with ten presets a stop at the first hides the rest, and
        // the number each one scores is what a person needs to judge whether a ceiling is right.
        let over: Vec<String> = ClipPreset::ALL
            .into_iter()
            .filter_map(|preset| {
                let pairs = [(1u64, 2), (2, 3), (3, 4), (1, 7), (5, 9)];
                let mean: f32 = pairs
                    .iter()
                    .map(|(one, other)| overlap(preset, *one, *other))
                    .sum::<f32>()
                    / pairs.len() as f32;
                (mean >= ceiling(preset)).then(|| {
                    format!(
                        "{} shares {:.0}% (ceiling {:.0}%)",
                        preset.name(),
                        mean * 100.0,
                        ceiling(preset) * 100.0
                    )
                })
            })
            .collect();
        assert!(
            over.is_empty(),
            "two takes are too alike: {}",
            over.join(", ")
        );
    }

    #[test]
    fn a_different_seed_is_a_different_take_of_the_same_part() {
        // Different notes, but still the same instrument doing the same job — which is what a
        // person pressing "another take" is asking for.
        let first = phrase(ClipPreset::Lead, 1);
        let second = phrase(ClipPreset::Lead, 2);
        assert_ne!(first, second);
        assert!(!second.is_empty());
    }

    #[test]
    fn a_pitched_part_plays_the_chords_underneath_it() {
        // The bass is the strictest case: it should be on the chord, so a wrong reading of the
        // harmony shows up immediately rather than hiding inside a melody's passing notes.
        //
        // Humanisation off, because it nudges notes by a few ticks and a note pushed backwards
        // over a bar line lands under the previous chord. That is correct behaviour and would
        // make this test fail for a reason that has nothing to do with what it is checking.
        let harmony = axis();
        let key = harmony.key_at(Ticks::ZERO);
        let mut checked = 0;
        // A phrase may legitimately sustain one root per chord. Several takes exercise both
        // that restraint and active figures without requiring one seed to write extra notes.
        for seed in 1..=8 {
            let notes = write_phrase(
                &harmony,
                Ticks::ZERO,
                BAR * 4,
                four_four(),
                &ClipRecipe::new(ClipPreset::Bass, seed),
                None,
            );
            for bar in 0..4 {
                let at = BAR * bar;
                let entering = notes
                    .iter()
                    .find(|note| note.start == at)
                    .expect("each change has an entering bass note");
                let chord = harmony.chord_at(at).expect("a chord at each bar");
                assert!(
                    chord.contains_midi(i32::from(entering.pitch)),
                    "seed {seed}: the bass entered {chord} on {}",
                    entering.pitch
                );
            }
            for note in &notes {
                let Some(chord) = harmony.chord_at(note.start) else {
                    continue;
                };
                let class = auris_core::theory::pitch::PitchClass::new(i32::from(note.pitch));
                // An approach may leave the current chord, but stays inside the key.
                assert!(
                    chord.contains(class) || key.scale.contains(key.tonic, class),
                    "the bass played {class} over {chord} in {} at tick {}",
                    key.to_text(),
                    note.start.raw()
                );
                checked += 1;
            }
        }
        assert!(checked > 32, "only {checked} bass notes across eight takes");
    }

    /// Four bars of bass in `figure` over `| I | V | vi | IV |`, with `after` in the bars that
    /// follow the clip, or nothing written there.
    fn bass_into(after: Option<&str>, figure: &str, seed: u64) -> Vec<Note> {
        let mut harmony = axis();
        if let Some(after) = after {
            harmony.stamp(&Chart::parse(after).unwrap(), BAR * 4, 1, four_four());
        } else {
            harmony.chords.clear_range(BAR * 4, BAR * 8);
        }
        let mut recipe = ClipRecipe::new(ClipPreset::Bass, seed);
        recipe.figure = Some(figure.to_string());
        recipe.syncopation = 0.0;
        write_phrase(&harmony, Ticks::ZERO, BAR * 4, four_four(), &recipe, None)
    }

    #[test]
    fn a_bass_clip_steps_into_the_chord_that_follows_it() {
        use auris_core::theory::pitch::PitchClass;
        // The last bar is IV, F major. Its line used to end on the fifth, C, whatever the next
        // clip began on, because the clip's own events stop at its edge.
        for (after, arriving) in [("| V |", 7), ("| ii |", 2), ("| vi |", 9)] {
            for seed in 1..=8u64 {
                let notes = bass_into(Some(after), "walk", seed);
                let last = notes.last().expect("a walking bass writes notes");
                assert!(last.start >= BAR * 3, "{after}, seed {seed}");
                let class = PitchClass::new(i32::from(last.pitch));
                let above = class.distance_up_to(PitchClass::new(arriving));
                let below = PitchClass::new(arriving).distance_up_to(class);
                assert!(
                    (1..=2).contains(&above.min(below)),
                    "{after}, seed {seed}: ended on {class}, which is not a step from the root"
                );
            }
        }
        // And the approach figure ends a scale step under the root it is going to.
        let mut stepped = 0;
        for seed in 1..=16u64 {
            let notes = bass_into(Some("| V |"), "approach", seed);
            let closing: Vec<_> = notes.iter().filter(|note| note.start >= BAR * 3).collect();
            if closing.len() < 2 {
                continue;
            }
            let class = PitchClass::new(i32::from(closing.last().unwrap().pitch));
            assert_eq!(class, PitchClass::new(5), "seed {seed}: F goes up to G");
            stepped += 1;
        }
        assert!(stepped > 0, "no take approached the chord after it");
    }

    #[test]
    fn a_bass_clip_with_nothing_after_it_has_nothing_to_approach() {
        use auris_core::theory::pitch::PitchClass;
        for seed in 1..=16u64 {
            let notes = bass_into(None, "approach", seed);
            let closing: Vec<_> = notes.iter().filter(|note| note.start >= BAR * 3).collect();
            if closing.len() < 2 {
                continue;
            }
            let class = PitchClass::new(i32::from(closing.last().unwrap().pitch));
            assert_eq!(class, PitchClass::new(0), "seed {seed}: the fifth of F");
        }
    }

    #[test]
    fn a_recipe_names_the_bass_figure() {
        // Every bar of a walk is quarter notes; every bar of a held root is one note. Neither
        // is something sixteen seeds would all draw.
        for seed in 1..=16u64 {
            let starts = |figure: &str| -> Vec<i64> {
                bass_into(Some("| I |"), figure, seed)
                    .iter()
                    .map(|note| note.start.raw())
                    .collect()
            };
            let beats: Vec<i64> = (0..16).map(|beat| beat * Ticks::QUARTER.raw()).collect();
            let bars: Vec<i64> = (0..4).map(|bar| (BAR * bar).raw()).collect();
            assert_eq!(starts("walk"), beats, "seed {seed}");
            assert_eq!(starts("Walk"), beats, "seed {seed}: any case");
            assert_eq!(starts("root"), bars, "seed {seed}");
        }
    }

    #[test]
    fn dense_chords_are_released_before_the_next_strike() {
        let mut recipe = ClipRecipe::new(ClipPreset::Chords, 3);
        recipe.density = 1.0;
        let stab = write_phrase(&axis(), Ticks::ZERO, BAR * 4, four_four(), &recipe, None);
        let chords = phrase(ClipPreset::Chords, 3);
        assert!(
            stab.len() > chords.len(),
            "a stab wrote {} notes against a comp's {}",
            stab.len(),
            chords.len()
        );

        let mut by_pitch: std::collections::BTreeMap<u8, Vec<&Note>> =
            std::collections::BTreeMap::new();
        for note in &stab {
            by_pitch.entry(note.pitch).or_default().push(note);
        }
        let mut checked = 0;
        for (pitch, notes) in &by_pitch {
            for pair in notes.windows(2) {
                assert!(
                    pair[0].end() <= pair[1].start,
                    "{pitch} was still sounding at {} when it was struck again",
                    pair[1].start.raw()
                );
                checked += 1;
            }
        }
        assert!(checked > 8, "only {checked} pairs of notes to check");
    }

    #[test]
    fn full_chord_density_reaches_the_selected_grid_even_when_played_softly() {
        use std::collections::BTreeSet;
        for subdivision in Subdivision::ALL {
            for seed in 1..=8 {
                let mut recipe = ClipRecipe::new(ClipPreset::Chords, seed);
                recipe.density = 1.0;
                recipe.intensity = 0.2;
                recipe.subdivision = subdivision;
                let notes = write_phrase(&axis(), Ticks::ZERO, BAR * 4, four_four(), &recipe, None);
                let starts: BTreeSet<_> = notes.iter().map(|note| note.start).collect();
                let step = Ticks(Ticks::QUARTER.raw() / i64::from(subdivision.steps_per_beat()));
                let expected: BTreeSet<_> = (0..16 * subdivision.steps_per_beat())
                    .map(|index| step * i64::from(index))
                    .collect();
                assert_eq!(starts, expected, "{subdivision:?}, seed {seed}");
                assert!(
                    notes
                        .iter()
                        .all(|note| note.length > Ticks::ZERO && note.end() <= BAR * 4)
                );
            }
        }
    }

    /// Chords with no push, so every strike sits inside the bar of the chord it plays.
    fn square_chords(seed: u64, low_root: bool, strum: u16) -> Vec<Note> {
        let mut recipe = ClipRecipe::new(ClipPreset::Chords, seed);
        recipe.syncopation = 0.0;
        recipe.low_root = low_root;
        recipe.strum = strum;
        write_phrase(&axis(), Ticks::ZERO, BAR * 4, four_four(), &recipe, None)
    }

    /// Notes grouped by where they start, lowest first in each group.
    fn strikes(notes: &[Note]) -> std::collections::BTreeMap<Ticks, Vec<&Note>> {
        let mut strikes = std::collections::BTreeMap::<Ticks, Vec<&Note>>::new();
        for note in notes {
            strikes.entry(note.start).or_default().push(note);
        }
        for notes in strikes.values_mut() {
            notes.sort_by_key(|note| note.pitch);
        }
        strikes
    }

    #[test]
    fn a_low_root_sounds_the_chords_root_an_octave_under_every_strike() {
        // I V vi IV in C: the bass notes the four bars should stand on.
        let roots = [0, 7, 9, 5];
        for seed in 1..=8 {
            let plain = square_chords(seed, false, 0);
            let rooted = square_chords(seed, true, 0);
            let (plain, rooted) = (strikes(&plain), strikes(&rooted));
            assert_eq!(
                plain.keys().collect::<Vec<_>>(),
                rooted.keys().collect::<Vec<_>>(),
                "the root changed the rhythm, seed {seed}"
            );
            for (start, notes) in &rooted {
                let bar = (start.raw() / BAR.raw()) as usize;
                let root = notes[0].pitch;
                assert_eq!(i32::from(root) % 12, roots[bar], "seed {seed} at {start:?}");
                assert!(root >= 28, "a root at {root} is rumble");
                assert!(
                    notes[1].pitch >= root + 12,
                    "the root {root} is inside the voicing {:?}",
                    notes.iter().map(|note| note.pitch).collect::<Vec<_>>()
                );
                // The voicing above it is the one the part would have played anyway.
                let above: Vec<_> = notes[1..].iter().map(|note| note.pitch).collect();
                let before: Vec<_> = plain[start].iter().map(|note| note.pitch).collect();
                assert_eq!(above, before, "seed {seed} at {start:?}");
            }
        }
    }

    #[test]
    fn a_strum_delays_each_note_above_the_lowest_by_its_note_value_and_keeps_the_release() {
        let thirty_second = Ticks::QUARTER.raw() / 8;
        for seed in 1..=8 {
            let plain = square_chords(seed, true, 0);
            let together = strikes(&plain).into_iter().collect::<Vec<_>>();
            let strummed = square_chords(seed, true, 32);
            assert_eq!(
                strummed.len(),
                together.iter().map(|(_, notes)| notes.len()).sum::<usize>()
            );
            for (start, notes) in &together {
                let length = notes[0].length.raw();
                let step = thirty_second.min(length / 2 / (notes.len() as i64 - 1));
                for (rank, note) in notes.iter().enumerate() {
                    let delayed = *start + Ticks(rank as i64 * step);
                    let found = strummed
                        .iter()
                        .find(|candidate| {
                            candidate.pitch == note.pitch && candidate.start == delayed
                        })
                        .unwrap_or_else(|| {
                            panic!("seed {seed}: {} not strummed to {delayed:?}", note.pitch)
                        });
                    assert_eq!(found.end(), note.end(), "the strum moved a release");
                }
            }
            // And on the beat it is really a thirty-second apart, not merely ordered.
            let first = strikes(&strummed);
            let (_, opening) = together.first().unwrap();
            if opening[0].length.raw() >= thirty_second * 2 * (opening.len() as i64 - 1) {
                assert!(first.contains_key(&Ticks(thirty_second)), "seed {seed}");
            }
        }
    }

    #[test]
    fn full_chord_density_preserves_authored_rests() {
        let mut recipe = ClipRecipe::new(ClipPreset::Chords, 7);
        recipe.rhythm = Some("x...............".into());
        recipe.density = 0.2;
        let sparse = write_phrase(&axis(), Ticks::ZERO, BAR * 4, four_four(), &recipe, None);
        recipe.density = 1.0;
        let dense = write_phrase(&axis(), Ticks::ZERO, BAR * 4, four_four(), &recipe, None);
        let starts = |notes: &[Note]| {
            notes
                .iter()
                .map(|note| note.start)
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(starts(&sparse), starts(&dense));
        assert_eq!(starts(&dense).len(), 4);
    }

    #[test]
    fn a_triplet_recipe_writes_notes_a_straight_one_cannot() {
        // The dial is the reason the grid became a setting: a third of a beat is 320 ticks, and
        // nothing a sixteenth grid can reach lands between two of them.
        //
        // Over several seeds, because a clip draws one figure for the whole of itself: a seed
        // that draws the held chord puts every note on a downbeat, which is on both grids at
        // once and a perfectly good comp. What must be true is that the setting is reachable.
        let triplet = |seed: u64| {
            write_phrase(
                &axis(),
                Ticks::ZERO,
                BAR * 4,
                four_four(),
                &ClipRecipe {
                    density: 1.0,
                    subdivision: auris_core::Subdivision::EighthTriplet,
                    ..ClipRecipe::new(ClipPreset::Chords, seed)
                },
                None,
            )
        };
        let mut off_the_straight_grid = 0;
        for seed in 1..=8u64 {
            let notes = triplet(seed);
            assert!(!notes.is_empty(), "seed {seed} wrote nothing");
            assert!(
                notes.iter().all(|note| note.start.raw() % 320 == 0),
                "seed {seed} landed off its own grid"
            );
            if notes.iter().any(|note| note.start.raw() % 240 != 0) {
                off_the_straight_grid += 1;
            }
        }
        assert!(
            off_the_straight_grid > 0,
            "not one of eight seeds put a note where a straight grid could not reach"
        );
    }

    #[test]
    fn a_range_with_no_chords_under_it_gets_no_notes() {
        // Silence is the honest answer: a part written over nothing would be a part written over
        // harmony that nobody asked for.
        let empty = Harmony::in_key(Key::parse("C major").unwrap());
        let notes = write_phrase(
            &empty,
            Ticks::ZERO,
            BAR * 4,
            four_four(),
            &ClipRecipe::new(ClipPreset::Chords, 1),
            None,
        );
        assert!(notes.is_empty());

        // A partial final bar is still writable; only the range without harmony stays silent.
        let short = write_phrase(
            &axis(),
            Ticks::ZERO,
            Ticks(960),
            four_four(),
            &ClipRecipe::new(ClipPreset::Chords, 1),
            None,
        );
        assert!(!short.is_empty());
        assert!(short.iter().all(|note| note.end() <= Ticks(960)));
    }

    #[test]
    fn a_section_label_keys_the_material() {
        // Two stretches with identical harmony: the label decides whether they are the same
        // idea. Same label and occurrence, same take; different labels, different figures; no
        // label at all, exactly what the preset alone always wrote.
        let mut harmony = axis();
        harmony.stamp(
            &Chart::parse("| I | V | vi | IV |").unwrap(),
            BAR * 4,
            4,
            four_four(),
        );
        let recipe = ClipRecipe::new(ClipPreset::Lead, 5);
        let write = |start: Ticks, section: Option<(&str, usize)>| {
            write_phrase(&harmony, start, BAR * 4, four_four(), &recipe, section)
        };

        assert_eq!(
            write(Ticks::ZERO, Some(("サビ", 1))),
            write(BAR * 4, Some(("サビ", 1))),
            "the same label over the same harmony is the same take, wherever it sits"
        );
        assert_ne!(
            write(Ticks::ZERO, Some(("Aメロ", 1))),
            write(Ticks::ZERO, Some(("サビ", 1))),
            "a different label is a different idea"
        );
        // Nothing is asserted between occurrence 1 and occurrence 2 on purpose: the streams are
        // keyed by the label, so the second サビ comes out the same take, give or take the
        // skeleton's arch. Which is what 「2番のサビ」 usually means.
        assert_eq!(
            write(Ticks::ZERO, None),
            write(Ticks::ZERO, Some((recipe.preset.name(), 1))),
            "no label keys by the preset, exactly as before"
        );
    }

    #[test]
    fn a_stretch_with_no_chords_is_silent_in_the_melody_too() {
        // The comp, the bass and the arp walk the events and always fell silent over a hole;
        // the melody asked `chord_at`, which used to answer with the nearest chord it could
        // find — and played over bars the person deliberately left empty. Both flavours of
        // hole: bars before the first chord, and a stretch cleared out of the middle.
        let mut leading = Harmony::in_key(Key::parse("C major").unwrap());
        leading.stamp(&Chart::parse("| I | V |").unwrap(), BAR * 2, 2, four_four());

        let mut cleared = axis();
        cleared.chords.clear_range(BAR, BAR * 3);

        for (name, harmony, silent_from, silent_to) in [
            ("leading", &leading, Ticks::ZERO, BAR * 2),
            ("cleared", &cleared, BAR, BAR * 3),
        ] {
            for seed in 1..=32u64 {
                let notes = write_phrase(
                    harmony,
                    Ticks::ZERO,
                    BAR * 4,
                    four_four(),
                    &ClipRecipe::new(ClipPreset::Lead, seed),
                    None,
                );
                assert!(
                    !notes.is_empty(),
                    "{name}: seed {seed} wrote nothing at all"
                );
                for note in &notes {
                    assert!(
                        note.start < silent_from || note.start >= silent_to,
                        "{name}: seed {seed} put a note at tick {} where no chord sounds",
                        note.start.raw()
                    );
                }
            }
        }
    }

    #[test]
    fn a_key_change_inside_the_range_moves_the_scale_with_it() {
        // The other key test puts the change exactly at the range's start — the one position a
        // key frozen at the start got right. Here it lands in the middle, where the melody's
        // weak steps used to walk the old key's scale over the new key's chords: one degree up
        // from a B anchor in C major is C natural, which E major does not contain.
        let mut harmony = axis();
        harmony.stamp(
            &Chart::parse("| I | IV |").unwrap(),
            BAR * 4,
            4,
            four_four(),
        );
        harmony
            .keys
            .set_point(BAR * 4, Key::parse("E major").unwrap());

        let mut after_the_change = 0;
        for seed in 1..=4u64 {
            let notes = write_phrase(
                &harmony,
                Ticks::ZERO,
                BAR * 8,
                four_four(),
                &ClipRecipe::new(ClipPreset::Lead, seed),
                None,
            );
            for note in &notes {
                let key = harmony.key_at(note.start);
                let chord = harmony
                    .chord_at(note.start)
                    .expect("a chord under every note of the range");
                let class = auris_core::theory::pitch::PitchClass::new(i32::from(note.pitch));
                assert!(
                    chord.contains(class) || key.scale.contains(key.tonic, class),
                    "seed {seed} played {class} over {chord} in {} at tick {}",
                    key.to_text(),
                    note.start.raw()
                );
                if note.start >= BAR * 4 {
                    after_the_change += 1;
                }
            }
        }
        assert!(
            after_the_change > 8,
            "only {after_the_change} notes after the modulation to judge"
        );
    }

    #[test]
    fn a_phrase_reads_the_harmony_where_it_sits_rather_than_at_the_start_of_the_song() {
        // Bars 5..9 of a song whose key changes at bar 5: the phrase must be in the new key.
        let mut harmony = axis();
        harmony.stamp(
            &Chart::parse("| I | IV |").unwrap(),
            BAR * 4,
            4,
            four_four(),
        );
        harmony
            .keys
            .set_point(BAR * 4, Key::parse("A major").unwrap());

        let notes = write_phrase(
            &harmony,
            BAR * 4,
            BAR * 4,
            four_four(),
            &ClipRecipe::new(ClipPreset::Bass, 4),
            None,
        );
        assert!(!notes.is_empty());
        let key = harmony.key_at(BAR * 4);
        assert_eq!(key.to_text(), "A major", "the phrase reads the new key");
        for note in &notes {
            let class = auris_core::theory::pitch::PitchClass::new(i32::from(note.pitch));
            let chord = harmony
                .chord_at(BAR * 4 + note.start)
                .expect("a chord under every note of the range");
            assert!(
                chord.contains(class) || key.scale.contains(key.tonic, class),
                "{class} over {chord} in {}",
                key.to_text()
            );
        }
    }

    /// How many notes a preset writes at a density, averaged over several takes.
    ///
    /// Averaged because the dial weighs a choice rather than making it: at a low setting a part
    /// reaches more often for the sparse figure, not always. One seed would be measuring which
    /// figure that seed happened to draw.
    fn at_density(preset: ClipPreset, density: f32) -> f32 {
        let seeds = 1..=8u64;
        let count = seeds.clone().count() as f32;
        seeds
            .map(|seed| {
                write_phrase(
                    &axis(),
                    Ticks::ZERO,
                    BAR * 4,
                    four_four(),
                    &ClipRecipe {
                        density,
                        ..ClipRecipe::new(preset, seed)
                    },
                    None,
                )
                .len() as f32
            })
            .sum::<f32>()
            / count
    }

    #[test]
    fn the_density_dial_reaches_every_pitched_preset() {
        // It used to move the melody and nothing else, because the other parts followed a fixed
        // pattern and had no notion of being asked for more or less. They choose figures now, so
        // the dial weighs that choice: sparse reaches for the held chord and the root alone, busy
        // for the offbeats and the octave line.
        for preset in [
            ClipPreset::Lead,
            ClipPreset::Chords,
            ClipPreset::Pad,
            ClipPreset::Arp,
            ClipPreset::Bass,
        ] {
            let (sparse, busy) = (at_density(preset, 0.05), at_density(preset, 1.0));
            assert!(
                busy > sparse,
                "{}: {busy:.1} notes at full density against {sparse:.1} at a twentieth",
                preset.name()
            );
        }
    }

    #[test]
    fn a_drum_kit_leans_on_its_groove_rather_than_choosing_another_one() {
        // The dial used to stop short of the kit, on the grounds that thinning a groove would
        // wreck it. It does not thin arbitrarily: it goes from the weakest hits upward and never
        // takes a downbeat, and above the middle it fills the free steps with ghost notes, which
        // is how a drummer gets busier without playing something else.
        let (sparse, busy) = (
            at_density(ClipPreset::Drums, 0.05),
            at_density(ClipPreset::Drums, 1.0),
        );
        assert!(
            busy > sparse,
            "the dial does not reach the kit: {busy:.1} against {sparse:.1}"
        );

        // What it is *not* is a second way to spell the groove. A busier groove is busier than a
        // sparse one at the same setting, whatever the setting.
        let kit = |groove: &str, density: f32| {
            write_phrase(
                &axis(),
                Ticks::ZERO,
                BAR * 4,
                four_four(),
                &ClipRecipe {
                    groove: groove.to_string(),
                    density,
                    ..ClipRecipe::new(ClipPreset::Drums, 3)
                },
                None,
            )
            .len()
        };
        for density in [0.05, 0.5, 1.0] {
            assert!(
                kit("sixteen-beat", density) > kit("sparse", density),
                "the groove stopped deciding the shape at {density}"
            );
        }
    }

    #[test]
    fn a_quiet_kit_never_loses_its_downbeat() {
        // Thinning takes the weak hits first and stops before the one the bar stands on. A kit
        // whose downbeat could be thinned away would be a kit that sometimes lost the bar.
        let notes = write_phrase(
            &axis(),
            Ticks::ZERO,
            BAR * 4,
            four_four(),
            &ClipRecipe {
                density: 0.0,
                intensity: 0.0,
                ..ClipRecipe::new(ClipPreset::Drums, 5)
            },
            None,
        );
        for bar in 0..4 {
            assert!(
                notes.iter().any(|note| note.start == BAR * bar),
                "bar {} lost its downbeat at the bottom of every dial",
                bar + 1
            );
        }
    }

    #[test]
    fn a_busy_kit_fills_in_with_ghosts_rather_than_with_more_of_the_groove() {
        // Above the middle, the free steps take quiet hits. Loud ones would not be a busier
        // groove, they would be a different one — so what arrives has to be softer than what the
        // groove itself wrote, and that is the whole of the claim.
        let kit = |density: f32| {
            write_phrase(
                &axis(),
                Ticks::ZERO,
                BAR * 4,
                four_four(),
                &ClipRecipe {
                    density,
                    groove: "eight-beat".to_string(),
                    ..ClipRecipe::new(ClipPreset::Drums, 2)
                },
                None,
            )
        };
        let plain = kit(0.5);
        let busy = kit(1.0);
        assert!(
            busy.len() > plain.len(),
            "the top of the dial added nothing: {} against {}",
            busy.len(),
            plain.len()
        );

        // Every step the groove already had is still struck at the level it was.
        let softest = |notes: &[Note]| {
            notes
                .iter()
                .map(|note| (note.velocity * 1000.0) as i32)
                .min()
                .unwrap_or(0)
        };
        assert!(
            softest(&busy) < softest(&plain),
            "what was added was not quieter than what was there"
        );
    }

    #[test]
    fn a_drum_clip_ends_on_a_fill_and_the_dial_says_how_long() {
        // A loop's last bar joins another playing of itself, which is exactly the bar a fill
        // belongs in — and the clip never got one, because the rule was written for the last
        // section of a piece and a clip is one section.
        let kit = |fill: f32| {
            write_phrase(
                &axis(),
                Ticks::ZERO,
                BAR * 4,
                four_four(),
                &ClipRecipe {
                    fill,
                    ..ClipRecipe::new(ClipPreset::Drums, 4)
                },
                None,
            )
        };
        let last_bar = |notes: &[Note]| notes.iter().filter(|note| note.start >= BAR * 3).count();

        assert!(
            last_bar(&kit(1.0)) > last_bar(&kit(0.5)),
            "a longer fill was not longer"
        );
        assert!(
            last_bar(&kit(0.5)) > last_bar(&kit(0.0)),
            "the middle of the dial ran no fill at all"
        );

        // At zero the last bar is the groove and nothing else, which is what a loop that is not
        // meant to announce its own end wants.
        //
        // Within a hit or two of the first bar rather than equal to it. Thinning draws afresh
        // each bar, so two bars of one groove were never obliged to match — they happened to
        // while so little of the groove survived that both bars came out as the strong steps
        // alone. A fill puts four to eight extra hits in the bar, which is well clear.
        let none = kit(0.0);
        assert!(!none.is_empty(), "turning the fill off silenced the kit");
        let first = none.iter().filter(|note| note.start < BAR).count();
        assert!(
            last_bar(&none).abs_diff(first) <= 2,
            "the last bar has {} hits against the first bar's {first}: a fill ran with the dial \
             at zero",
            last_bar(&none)
        );
    }

    #[test]
    fn a_drum_kit_takes_its_shape_from_its_groove() {
        let kit = |groove: &str| {
            write_phrase(
                &axis(),
                Ticks::ZERO,
                BAR * 4,
                four_four(),
                &ClipRecipe {
                    groove: groove.to_string(),
                    ..ClipRecipe::new(ClipPreset::Drums, 3)
                },
                None,
            )
            .len()
        };
        assert!(kit("sixteen-beat") > kit("sparse"));
        // A groove nobody has heard of leaves the kit silent rather than guessing at one.
        assert_eq!(kit("bossa-nova-from-mars"), 0);
    }
}
