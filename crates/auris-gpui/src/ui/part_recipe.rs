//! Generation controls shared by the desktop inspector and the touch UI.

use auris_i18n::Key;
use auris_session::prelude::*;

impl Dial {
    /// What the row is called.
    pub fn label(self) -> Key {
        match self {
            Dial::Density => Key::PartDensity,
            Dial::Syncopation => Key::PartSyncopation,
            Dial::Intensity => Key::PartIntensity,
            Dial::Dynamics => Key::PartDynamics,
            Dial::Fill => Key::PartFill,
            Dial::Centre => Key::PartCentre,
        }
    }
}

/// The name a preset goes by on screen.
pub(crate) fn preset_key(preset: ClipPreset) -> Key {
    match preset {
        ClipPreset::Lead => Key::PresetLead,
        ClipPreset::Chords => Key::PresetChords,
        ClipPreset::Pad => Key::PresetPad,
        ClipPreset::Arp => Key::PresetArp,
        ClipPreset::Bass => Key::PresetBass,
        ClipPreset::Drums => Key::PresetDrums,
        ClipPreset::Kick => Key::PresetKick,
        ClipPreset::Snare => Key::PresetSnare,
        ClipPreset::Hat => Key::PresetHat,
    }
}

/// The note value a subdivision goes by on screen.
pub(crate) fn subdivision_key(subdivision: Subdivision) -> Key {
    match subdivision {
        Subdivision::Eighth => Key::SubdivisionEighth,
        Subdivision::Sixteenth => Key::SubdivisionSixteenth,
        Subdivision::EighthTriplet => Key::SubdivisionEighthTriplet,
        Subdivision::SixteenthTriplet => Key::SubdivisionSixteenthTriplet,
    }
}

/// The shared label for a measured sound or an independent kit writer.
pub(crate) fn role_key(role: DrumRole) -> Key {
    match role {
        DrumRole::Kick => Key::RoleKick,
        DrumRole::Snare => Key::RoleSnare,
        DrumRole::ClosedHat => Key::DrumClosedHat,
        DrumRole::OpenHat => Key::DrumOpenHat,
        DrumRole::Crash => Key::RoleCrash,
        DrumRole::Tom => Key::DrumTom,
    }
}

/// Accompaniment reads pitches from nonempty melodic clips only.
pub(crate) fn can_accompany(project: &Project, clip: ClipId) -> bool {
    project.midi_clip(clip).is_some_and(|(track, midi)| {
        !midi.notes.is_empty() && project.track(track).is_some_and(|t| !t.kind.is_drum())
    })
}

/// Keep both editors on the same backing parts and report the inferred key.
pub(crate) fn accompany(
    session: &mut Session,
    clip: ClipId,
    seed: u64,
    language: auris_i18n::Language,
) -> Result<String, SessionError> {
    let report = session.accompany(clip, &DEFAULT_PARTS, seed)?;
    Ok(auris_i18n::messages::accompaniment_written(
        language,
        &report.key.to_text(),
        report.parts.len(),
        report.chords,
    ))
}

/// One continuous dial on a [`ClipRecipe`].
///
/// The seed, the preset, the groove and the subdivision are all choices from a set and are picked
/// from a menu; these are the ones with a range, and so the ones that get a bar to drag. Every one
/// of them changes *what is written*. How the text is played — how loose, how swung, how much of
/// each note is held — is the performance section's (`crate::ui::performance`), with one dial
/// there rather than a second here.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Dial {
    /// How busy the part is.
    Density,
    /// How far the figures pull off the beat.
    Syncopation,
    /// How hard it is played.
    Intensity,
    /// How far apart the hardest and softest notes are struck.
    Dynamics,
    /// How much of the last bar the snare runs as a fill.
    Fill,
    /// The MIDI note a chord part's voicings average to. In no [`dials_for`] list: it is drawn
    /// with the chord's other hand controls, where the octave would be.
    Centre,
}

impl Dial {
    /// Where the bar is filled to, from 0 to 1.
    pub fn fraction(self, recipe: &ClipRecipe) -> f32 {
        let value = match self {
            Dial::Density => recipe.density,
            Dial::Syncopation => recipe.syncopation,
            Dial::Intensity => recipe.intensity,
            Dial::Dynamics => recipe.dynamics,
            Dial::Fill => recipe.fill,
            Dial::Centre => f32::from(recipe.chord_centre()) / 127.0,
        };
        value.clamp(0.0, 1.0)
    }

    /// Writes a bar position back onto the recipe, rounded to what the readout can show.
    ///
    /// Quantising is not tidiness. Every write here reruns the composer over the clip, and outside
    /// a drag it also pushes an undo step and rebuilds the render graph — so a value that moved by
    /// a thousandth would cost all of that to change nothing anybody can see or hear. Landing on
    /// whole percent lets the caller recognise the no-op and do none of it.
    ///
    /// It also makes the readout true: two stored densities that printed as `52%` were two
    /// different parts, and only one of them was the one on screen.
    pub fn set(self, recipe: &mut ClipRecipe, fraction: f32) {
        let fraction = fraction.clamp(0.0, 1.0);
        match self {
            Dial::Density => recipe.density = whole_percent(fraction),
            Dial::Syncopation => recipe.syncopation = whole_percent(fraction),
            Dial::Intensity => recipe.intensity = whole_percent(fraction),
            Dial::Dynamics => recipe.dynamics = whole_percent(fraction),
            Dial::Fill => recipe.fill = whole_percent(fraction),
            Dial::Centre => {
                recipe.centre = Some((fraction * 127.0).round() as u8);
                // The centre says where the part sits to the semitone; an octave left set under
                // it would be a second register control that no longer does anything.
                recipe.octave = 0;
            }
        }
    }
}

/// A fraction rounded to the nearest whole percent, which is the resolution the readout has.
fn whole_percent(fraction: f32) -> f32 {
    (fraction * 100.0).round() / 100.0
}

/// The dials a recipe actually reads, in the order they are drawn.
///
/// The rule throughout: a control that cannot change what is heard is not drawn. It is the same
/// rule the composer itself keeps, stated where the interface can break it, and it costs a
/// changing row count in exchange for never lying about what is reachable.
pub fn dials_for(recipe: &ClipRecipe) -> &'static [Dial] {
    // An authored arpeggio strikes exactly the supplied rhythm. Its generated rate and
    // syncopation cannot change those onsets, so neither belongs on the pad or in a slider.
    if recipe.preset == ClipPreset::Arp && recipe.rhythm.is_some() {
        return &[Dial::Intensity, Dial::Dynamics];
    }
    // A kit reads no syncopation: where it plays is which groove it plays. The fill is its
    // alone — nothing else has a last bar to announce.
    if recipe.preset.is_drums() {
        if matches!(recipe.preset, ClipPreset::Kick | ClipPreset::Hat) {
            return &[Dial::Density, Dial::Intensity, Dial::Dynamics];
        }
        return &[Dial::Density, Dial::Fill, Dial::Intensity, Dial::Dynamics];
    }
    // A pad has no figure for the syncopation to pull off the beat: it sounds each chord once,
    // where the chord is, and a dial that moved that would be moving the harmony rather than the
    // part.
    if recipe.preset == ClipPreset::Pad {
        return &[Dial::Density, Dial::Intensity, Dial::Dynamics];
    }
    &[
        Dial::Density,
        Dial::Syncopation,
        Dial::Intensity,
        Dial::Dynamics,
    ]
}

/// How far the octave picker reaches either way.
///
/// Two is as far as a register offset stays the same part. Past that a bass is a lead and a lead
/// is out of the range its role was given, which is a different preset rather than a nudge.
pub const OCTAVE_REACH: i32 = 2;

/// Every octave offset the picker offers, lowest first.
pub fn octave_choices() -> std::ops::RangeInclusive<i32> {
    -OCTAVE_REACH..=OCTAVE_REACH
}

/// How an octave offset reads on its row: signed, because zero is not "no octave" but "the one
/// the preset chose", and `+1` says which way the other rows go.
pub fn octave_text(octave: i32) -> String {
    match octave.clamp(-OCTAVE_REACH, OCTAVE_REACH) {
        0 => "±0".to_string(),
        other => format!("{other:+}"),
    }
}

/// Whether a preset plays chords, and so reads the root below and the strum.
///
/// The chords and the pad: the two presets written by the comping writer, which is the one that
/// strikes several notes at once.
pub fn takes_a_chord_hand(preset: ClipPreset) -> bool {
    matches!(preset, ClipPreset::Chords | ClipPreset::Pad)
}

/// Every strum the picker offers, together first.
pub fn strum_choices() -> impl Iterator<Item = u16> {
    std::iter::once(0).chain(STRUM_VALUES)
}

/// How a strum reads on its button: a note value, or the word for "together".
pub fn strum_text(strum: u16, off: &str) -> String {
    if strum == 0 {
        off.to_string()
    } else {
        format!("1/{strum}")
    }
}

/// Whether a preset's groove is worth offering, which is to say whether anything reads it.
pub fn takes_a_groove(preset: ClipPreset) -> bool {
    preset.is_drums()
}

/// Whether a preset's subdivision is worth offering.
///
/// Everything but the kit, for the reason the composer gives: a groove is sixteen steps read by
/// index, so a kit on any other grid would scramble it rather than divide it.
pub fn takes_a_subdivision(preset: ClipPreset) -> bool {
    !preset.is_drums()
}

/// Whether a preset's octave is worth offering.
///
/// Everything but the kit, whose pitches are General MIDI drum numbers rather than notes: moving
/// a kick up an octave would not raise it, it would turn it into a different drum. And everything
/// but the chord parts, which take a centre note instead: a semitone is the step a chord part
/// needs, and two register controls on one part would be one too many.
pub fn takes_an_octave(preset: ClipPreset) -> bool {
    !preset.is_drums() && !takes_a_chord_hand(preset)
}

/// Whether a drum control reaches at least one writer rather than an authored fixed rhythm.
pub(super) fn drum_control_applies(recipe: &ClipRecipe, dial: Dial) -> bool {
    if !recipe.drum_voices.is_empty() {
        return recipe.drum_voices.iter().any(|voice| {
            recipe
                .drum_map
                .as_ref()
                .is_none_or(|map| map.voices.contains_key(&voice.role))
                && voice
                    .recipe
                    .as_deref()
                    .is_some_and(|writer| drum_control_applies(writer, dial))
        });
    }
    match dial {
        Dial::Density => recipe.rhythm.is_none(),
        Dial::Fill => {
            recipe.rhythm.is_none()
                && matches!(recipe.preset, ClipPreset::Drums | ClipPreset::Snare)
        }
        Dial::Intensity | Dial::Dynamics => true,
        Dial::Syncopation | Dial::Centre => false,
    }
}

/// The recipe a clip takes when its preset changes.
///
/// A dial somebody moved is theirs, and follows them across the change. A dial still sitting
/// exactly where the old preset put it is the old preset's opinion rather than anybody's, and
/// becomes the new preset's instead.
///
/// Deliberately adjusted articulation belongs to the clip when its musical role changes.
pub fn with_preset(recipe: &ClipRecipe, preset: ClipPreset) -> ClipRecipe {
    let was = ClipRecipe::new(recipe.preset, recipe.seed);
    let becomes = ClipRecipe::new(preset, recipe.seed);
    let untouched = |current: f32, before: f32, after: f32| {
        if current == before { after } else { current }
    };
    ClipRecipe {
        preset,
        density: untouched(recipe.density, was.density, becomes.density),
        intensity: untouched(recipe.intensity, was.intensity, becomes.intensity),
        dynamics: untouched(recipe.dynamics, was.dynamics, becomes.dynamics),
        syncopation: untouched(recipe.syncopation, was.syncopation, becomes.syncopation),
        // The seed and the octave are nobody's default: one is which take this is and the other
        // is a register somebody asked for, and neither is an opinion a preset holds.
        ..recipe.clone()
    }
}

/// What a dial reads as.
pub fn dial_text(dial: Dial, recipe: &ClipRecipe) -> String {
    match dial {
        Dial::Centre => centre_text(recipe.chord_centre()),
        _ => format!("{}%", (dial.fraction(recipe) * 100.0).round() as i32),
    }
}

/// How a centre reads: the note's name, for reading, and its number, for anything else that
/// counts in MIDI.
pub fn centre_text(centre: u8) -> String {
    format!("{} ({centre})", midi_name(i32::from(centre)))
}

/// Every note count the chord picker offers, the chord's own first.
pub fn voice_choices() -> impl Iterator<Item = u8> {
    std::iter::once(0).chain(CHORD_VOICES)
}

/// A seed no clip in the project is using, for the next one that needs one.
///
/// Counted up from the highest in use rather than drawn at random, so a session writes the same
/// run of clips twice and a phrase somebody wants back can be reached again.
pub(crate) fn next_seed(project: &Project) -> u64 {
    project
        .tracks
        .iter()
        // Every note clip, not only the instrument tracks': a generated clip dragged onto a
        // singer track keeps its recipe — clips move freely between the two kinds — and a seed
        // that walked out of the survey came back as somebody else's "new" phrase.
        .filter_map(|track| track.kind.note_clips())
        .flatten()
        .filter_map(|clip| clip.recipe.as_ref())
        .map(|recipe| recipe.seed)
        .max()
        .map_or(1, |highest| highest.wrapping_add(1))
}

/// Beat numbers are only printed above the first subdivision of each beat.
pub(crate) fn rhythm_heading(step: usize, steps_per_beat: usize) -> String {
    if step.is_multiple_of(steps_per_beat) {
        (step / steps_per_beat + 1).to_string()
    } else {
        String::new()
    }
}

/// The marker shared by the desktop matrix and the touch grid.
pub(crate) fn rhythm_mark(active: bool) -> &'static str {
    if active { "●" } else { "" }
}
