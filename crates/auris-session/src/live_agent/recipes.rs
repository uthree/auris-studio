//! Recipe inspection, partial edits and explicit regeneration through one contract.

use crate::{Edit, Session, prelude::*};
use serde::{Deserialize, Serialize};

/// The figures a part can be asked to play by name, or none for a part that reads no figure.
fn figures(preset: ClipPreset) -> &'static [&'static str] {
    match preset {
        ClipPreset::Bass => &["root", "fifth", "octave", "approach", "walk", "pulse"],
        ClipPreset::Chords => &[
            "held",
            "beats",
            "offbeats",
            "charleston",
            "cross",
            "rolled",
            "power",
        ],
        ClipPreset::Arp => &["up", "down", "up-down", "down-up", "broken", "alberti"],
        _ => &[],
    }
}

/// The figure name that hands the choice back to the writer.
const AUTOMATIC_FIGURE: &str = "auto";

fn figure_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let mut names = vec![serde_json::Value::from(AUTOMATIC_FIGURE)];
    for preset in ClipPreset::ALL {
        names.extend(figures(preset).iter().copied().map(serde_json::Value::from));
    }
    names.push(serde_json::Value::Null);
    serde_json::json!({"type": ["string", "null"], "enum": names})
        .try_into()
        .expect("figure schema is an object")
}

/// Partial score-writing controls. Swing and held length are performance, not writing: they
/// are `set_performance`'s `swing_percent` and `gate`.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecipePatch {
    /// Note density, 0..1.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub density: Option<f32>,
    /// Playing intensity, 0..1.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub intensity: Option<f32>,
    /// Dynamic variation, 0..1.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub dynamics: Option<f32>,
    /// Syncopation, 0..1.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub syncopation: Option<f32>,
    /// Drum fill amount, 0..1.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub fill: Option<f32>,
    /// Every part: beats of silence at the end of the clip, 0..8, for a stop before the next
    /// section. Give the same value to every part in the section to stop them together; 0 clears it.
    #[schemars(range(min = 0.0, max = 8.0))]
    pub break_beats: Option<f32>,
    /// Octave offset -2..2 relative to the writer's native register; 0 keeps it.
    #[schemars(range(min = -2, max = 2))]
    pub octave: Option<i32>,
    /// Exact groove name from this schema or the recipe inspector.
    // `schema_with` alone would list the field as required; the default says it may be omitted.
    #[serde(default)]
    #[schemars(schema_with = "groove_schema")]
    pub groove: Option<String>,
    /// eighth, sixteenth, eighth-triplet or sixteenth-triplet.
    #[schemars(with = "Option<String>", extend("enum" = ["eighth","sixteenth","eighth-triplet","sixteenth-triplet",null]))]
    pub subdivision: Option<Subdivision>,
    /// Chords and pad only: also strike the chord's root (its slash bass) an octave or more
    /// below the voicing, like a pianist's left hand.
    pub low_root: Option<bool>,
    /// Chords and pad only: stagger each chord's onsets from the bottom note upward, by this
    /// note value (16 = a sixteenth between successive notes, 32 = a thirty-second, 64, 128);
    /// 0 strikes them together. Use 0 for guitar performance presets. Positive values write a roll into the notes and prevent simultaneous stroke grouping.
    #[schemars(extend("enum" = [0, 16, 32, 64, 128, null]))]
    pub strum: Option<u16>,
    /// Chords and pad only: the MIDI note (0..127, 60 = middle C) the voicings average to. The
    /// writer picks inversions and spacing around it. Setting octave on a chord part clears it.
    #[schemars(range(min = 0, max = 127))]
    pub centre: Option<u8>,
    /// Chords and pad only: notes per chord, 2..6, or 0 for the chord's own tones. Fewer drops
    /// the fifth first, then the root; more doubles root, fifth, third. A low_root is extra.
    #[schemars(extend("enum" = [0, 2, 3, 4, 5, 6, null]))]
    pub voices: Option<u8>,
    /// Space-separated relative scale steps; empty clears the authored motif.
    pub motif: Option<String>,
    /// x hit, X accent, o ghost and ./~/- rest; empty clears authored rhythm.
    #[schemars(length(max = 4096), regex(pattern = r"^[xXo.~ \t|-]*$"))]
    pub rhythm: Option<String>,
    /// Drum and bass parts: true varies the rhythm as the part varies its own figures; false
    /// plays it exactly.
    pub vary_rhythm: Option<bool>,
    /// The figure played throughout; auto lets the writer choose. bass: root, fifth, octave,
    /// approach, walk, pulse. chords: held, beats, offbeats, charleston, cross, rolled, power.
    /// arp: up, down, up-down, down-up, broken, alberti.
    #[serde(default)]
    #[schemars(schema_with = "figure_schema")]
    pub figure: Option<String>,
    /// The writer's idiom.
    #[schemars(with = "Option<String>", extend("enum" = ["chiptune","pop-band","city-pop","rock","jazz-trio","orchestral","synthwave","ambient",null]))]
    pub style: Option<PerformanceStyle>,
    /// Explicit take seed; omitted preserves the current seed.
    pub seed: Option<u64>,
}

/// A pitch range in MIDI note numbers, inclusive at both ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PitchRange {
    /// Lowest note, 0..127 (60 is middle C).
    pub low: u8,
    /// Highest note, at least an octave above low.
    pub high: u8,
}

/// The score-writing controls a new generated phrase may start from; omitted fields keep the
/// writer's defaults, and every one stays in the clip's recipe for a later regeneration.
#[derive(Clone, Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhraseSettings {
    /// How busy the part is, 0 (sparse) to 1 (a wall of notes); defaults to 0.5.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub density: Option<f32>,
    /// Where the part sits: it moves by whole octaves until the middle of what it wrote is
    /// nearest the middle of this range, at most two octaves from the part's own register, so read the result's pitch_range (range_missed says it could not get there). Melodic parts only;
    /// on a singer track it replaces the default A3..E5 (57..76).
    pub range: Option<PitchRange>,
    /// A repeating grid rhythm the part plays instead of its own: x hit, X accent, o ghost,
    /// ./~/- rest, one character per subdivision step, spaces and | ignored (x..x..x. is a
    /// 3+3+2 figure in sixteenths). A drum or bass part varies it like a groove unless
    /// vary_rhythm is false; other parts play it exactly. Every voice of a drums part plays it,
    /// and on a kit it replaces the groove's pattern. Prefer groove for a kit, and a kick, snare or hat part for one voice.
    #[schemars(length(max = 4096), regex(pattern = r"^[xXo.~ 	|-]*$"))]
    pub rhythm: Option<String>,
    /// Lead only: the tune's contour, as 2..32 space-separated scale steps from -9 to 9 around
    /// the anchor (0 2 4 2). It is the shape alone; the rhythm stays the part's own or rhythm's.
    #[schemars(length(max = 4096))]
    pub motif: Option<String>,
    /// Every part but drums: the grid the figures and rhythm's steps land on, sixteenth by
    /// default: eighth, sixteenth, eighth-triplet or sixteenth-triplet.
    #[schemars(with = "Option<String>", extend("enum" = ["eighth","sixteenth","eighth-triplet","sixteenth-triplet",null]))]
    pub subdivision: Option<Subdivision>,
    /// Drum and bass parts: the groove the kit plays, or whose kick the bass follows. Omitted,
    /// a kit plays basic-rock and a bass follows the generated drums under it.
    // `schema_with` alone would list the field as required; the default says it may be omitted.
    #[serde(default)]
    #[schemars(schema_with = "groove_schema")]
    pub groove: Option<String>,
    /// How hard it is played, 0..1. Omitted, a drum part takes its section's strength.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub intensity: Option<f32>,
    /// How far apart the hardest and softest notes are, 0 (all alike) to 1 (the default).
    #[schemars(range(min = 0.0, max = 1.0))]
    pub dynamics: Option<f32>,
    /// How far figures pull off the beat, 0 (square) to 1; defaults to 0.3.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub syncopation: Option<f32>,
    /// Drum parts only: how much of a bar the kit fills at a phrase end, 0 (a plain loop) to 1;
    /// defaults to 0.5.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub fill: Option<f32>,
    /// Every part: beats of silence at the end of the clip, 0..8, for a stop before the next
    /// section. Give the same value to every part in the section to stop them together; 0 or omitted, none.
    #[schemars(range(min = 0.0, max = 8.0))]
    pub break_beats: Option<f32>,
    /// Chords and pad only: notes per chord, 2..6, or 0 for the chord's own tones.
    #[schemars(extend("enum" = [0, 2, 3, 4, 5, 6, null]))]
    pub voices: Option<u8>,
    /// Chords and pad only: stagger each chord upward by this note value (16, 32, 64 or 128);
    /// 0 strikes the notes together.
    #[schemars(extend("enum" = [0, 16, 32, 64, 128, null]))]
    pub strum: Option<u16>,
    /// Chords and pad only: also strike the chord's root (its slash bass) an octave or more
    /// below the voicing, like a pianist's left hand.
    pub low_root: Option<bool>,
    /// Drum and bass parts given a rhythm: true (the default here) treats it as the part's basic
    /// figure and varies it the way the part varies a groove (answers in every second bar,
    /// pickups and pushes into the next chord, fills at phrase ends, density thinning or
    /// filling it); false plays it exactly, the same every bar, for a riff that must not move.
    pub vary_rhythm: Option<bool>,
    /// Bass, chords and arp only: the figure played throughout; omitted or auto, the writer
    /// chooses. bass: root, fifth, octave, approach, walk, pulse. chords: held, beats, offbeats,
    /// charleston, cross, rolled, power. arp: up, down, up-down, down-up, broken, alberti.
    #[serde(default)]
    #[schemars(schema_with = "figure_schema")]
    pub figure: Option<String>,
    /// The writer's idiom; omitted, it follows the project's genre.
    #[schemars(with = "Option<String>", extend("enum" = ["chiptune","pop-band","city-pop","rock","jazz-trio","orchestral","synthwave","ambient",null]))]
    pub style: Option<PerformanceStyle>,
    /// Chords and arp only: optional foreground clip IDs (1..16, e.g. hand-authored melody or
    /// vocal clips) to make room around. Omitted, singer and generated lead tracks in range are
    /// avoided automatically.
    #[serde(default)]
    #[schemars(length(min = 1, max = 16))]
    pub foreground_clips: Option<Vec<u64>>,
}

impl PhraseSettings {
    /// Writes the supplied controls into a fresh recipe, refusing an out-of-range value, and
    /// returns a note for each control that will not be heard as asked.
    ///
    /// A control the part's writer never reads is left out of the recipe rather than stored —
    /// a chord clip carrying a groove would look as though it played one — and is reported
    /// rather than refused: the phrase it came with is still the one that was asked for, and a
    /// refusal cost a whole call to say so.
    pub(crate) fn apply(&self, recipe: &mut ClipRecipe) -> Result<Vec<String>, String> {
        let preset = recipe.preset;
        let chordal = matches!(preset, ClipPreset::Chords | ClipPreset::Pad);
        let rhythmic = preset.is_drums() || preset == ClipPreset::Bass;
        let mut notes = Vec::new();
        let mut kept = self.clone();
        for (name, supplied, read, parts) in [
            (
                "groove",
                self.groove.is_some(),
                preset.is_drums() || preset == ClipPreset::Bass,
                "drum and bass parts",
            ),
            ("fill", self.fill.is_some(), preset.is_drums(), "drum parts"),
            ("voices", self.voices.is_some(), chordal, "chords and pad"),
            ("strum", self.strum.is_some(), chordal, "chords and pad"),
            (
                "low_root",
                self.low_root.is_some(),
                chordal,
                "chords and pad",
            ),
            (
                "motif",
                self.motif.is_some(),
                preset == ClipPreset::Lead,
                "lead",
            ),
            (
                "subdivision",
                self.subdivision.is_some(),
                !preset.is_drums(),
                "melodic parts",
            ),
            (
                "vary_rhythm",
                self.vary_rhythm.is_some(),
                rhythmic,
                "drum and bass parts",
            ),
            (
                "foreground_clips",
                self.foreground_clips.is_some(),
                matches!(preset, ClipPreset::Chords | ClipPreset::Arp),
                "chords and arp",
            ),
            (
                "figure",
                self.figure.is_some(),
                !figures(preset).is_empty(),
                "bass, chords and arp",
            ),
        ] {
            if supplied && !read {
                notes.push(format!(
                    "{name} ignored: it is for {parts}, and {} does not read it",
                    preset.name()
                ));
                match name {
                    "groove" => kept.groove = None,
                    "fill" => kept.fill = None,
                    "voices" => kept.voices = None,
                    "strum" => kept.strum = None,
                    "low_root" => kept.low_root = None,
                    "motif" => kept.motif = None,
                    "subdivision" => kept.subdivision = None,
                    "foreground_clips" => kept.foreground_clips = None,
                    "figure" => kept.figure = None,
                    _ => kept.vary_rhythm = None,
                }
            }
        }
        let written = kept.rhythm.as_deref().is_some_and(|r| !r.trim().is_empty());
        if written && preset.is_drums() && kept.groove.is_some() {
            notes.push(
                "rhythm replaces the groove's pattern, so the groove is not heard; leave rhythm out to play the groove"
                    .into(),
            );
        }
        // A rhythm handed to a drum or bass part here is its basic figure, varied like a
        // groove, unless the call says to play it exactly. Composers asked for a rhythm and
        // never added vary_rhythm, even when told to, and got a part that repeats one bar
        // for the whole section. The recipe's own default stays exact, so a rhythm written in
        // the window is not rewritten by this.
        if written && rhythmic && kept.vary_rhythm.is_none() {
            kept.vary_rhythm = Some(true);
        }
        if written && rhythmic && kept.vary_rhythm == Some(false) {
            notes.push(
                "rhythm is played exactly, the same every bar, with no fills; leave vary_rhythm out to have the part vary it"
                    .into(),
            );
        }
        RecipePatch {
            density: kept.density,
            rhythm: kept.rhythm,
            vary_rhythm: kept.vary_rhythm,
            groove: kept.groove,
            intensity: kept.intensity,
            dynamics: kept.dynamics,
            syncopation: kept.syncopation,
            fill: kept.fill,
            break_beats: kept.break_beats,
            voices: kept.voices,
            strum: kept.strum,
            motif: kept.motif,
            subdivision: kept.subdivision,
            low_root: kept.low_root,
            figure: kept.figure,
            style: kept.style,
            ..RecipePatch::default()
        }
        .apply(recipe)?;
        if recipe.strum > 0 {
            notes.push("Written roll: leave performance strum off. For alternating guitar strokes generate with strum=0 instead.".into());
        }
        Ok(notes)
    }

    /// The validated range, as `(low, high)`.
    pub(crate) fn range(&self) -> Result<Option<(u8, u8)>, String> {
        match self.range {
            None => Ok(None),
            Some(PitchRange { low, high })
                if high <= 127 && u16::from(low) + 12 <= u16::from(high) =>
            {
                Ok(Some((low, high)))
            }
            Some(_) => Err("range needs high <= 127 and at least an octave above low".into()),
        }
    }
}

fn groove_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let mut names = groove_catalog()
        .iter()
        .map(|groove| serde_json::Value::String(groove.name.to_owned()))
        .collect::<Vec<_>>();
    names.push(serde_json::Value::Null);
    serde_json::json!({"type": ["string", "null"], "enum": names})
        .try_into()
        .expect("groove schema is an object")
}

/// Explicit choice of regeneration take.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Take {
    /// Keep the current seed and rerun the current writer.
    Same,
    /// Increment the current seed.
    Next,
    /// Decrement the current seed: the take before, as the window's step back reaches it.
    Previous,
    /// Select an explicit seed.
    Seed {
        /// Desired deterministic seed.
        seed: u64,
    },
}

/// Read controls, change them or explicitly regenerate the stored score.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Read recipe controls, seeds, writer names and hand-edit state.
    Read,
    /// Change only supplied recipe controls and regenerate the selected clips.
    Patch {
        /// Partial controls; omitted fields are preserved.
        settings: RecipePatch,
        /// Explicitly allow overwriting manually edited generated notes.
        #[serde(default)]
        replace_hand_edits: bool,
    },
    /// Rerun the current recipe without changing its controls.
    Regenerate {
        /// Same, next or an explicitly seeded take.
        take: Take,
        /// Explicitly allow overwriting manually edited generated notes.
        #[serde(default)]
        replace_hand_edits: bool,
    },
}

impl Operation {
    /// Whether this operation only reads the document.
    pub fn is_read_only(&self) -> bool {
        matches!(self, Self::Read)
    }
}

impl RecipePatch {
    pub(crate) fn apply(&self, recipe: &mut ClipRecipe) -> Result<(), String> {
        for (name, value, target) in [
            ("density", self.density, &mut recipe.density),
            ("intensity", self.intensity, &mut recipe.intensity),
            ("dynamics", self.dynamics, &mut recipe.dynamics),
            ("syncopation", self.syncopation, &mut recipe.syncopation),
            ("fill", self.fill, &mut recipe.fill),
        ] {
            if let Some(value) = value {
                if !(0.0..=1.0).contains(&value) {
                    return Err(format!("{name} must be finite within 0..1"));
                }
                *target = value;
            }
        }
        if let Some(value) = self.break_beats {
            if !(0.0..=8.0).contains(&value) {
                return Err("break_beats must be finite within 0..8".into());
            }
            recipe.break_beats = (value > 0.0).then_some(value);
        }
        if let Some(value) = self.octave {
            if !(-2..=2).contains(&value) {
                return Err("octave must be -2..2".into());
            }
            recipe.octave = value;
            // An octave asked of a chord part is a register asked for, and a centre left behind
            // would quietly overrule it.
            recipe.centre = None;
        }
        if let Some(value) = self.centre {
            if value > 127 {
                return Err("centre must be a MIDI note 0..127".into());
            }
            recipe.centre = Some(value);
        }
        if let Some(value) = self.voices {
            if value != 0 && !auris_core::CHORD_VOICES.contains(&value) {
                return Err("voices must be 0 (the chord's own tones) or 2..6".into());
            }
            recipe.voices = value;
        }
        if let Some(value) = &self.groove {
            if !groove_catalog().iter().any(|groove| groove.name == value) {
                return Err("Unknown groove; read recipe controls first".into());
            }
            recipe.groove = value.clone();
        }
        if let Some(value) = self.subdivision {
            recipe.subdivision = value;
        }
        if let Some(value) = self.low_root {
            recipe.low_root = value;
        }
        if let Some(value) = self.strum {
            if value != 0 && !STRUM_VALUES.contains(&value) {
                return Err("strum must be 0, 16, 32, 64 or 128 (a note value)".into());
            }
            recipe.strum = value;
        }
        if let Some(value) = &self.motif {
            if value.len() > 4096 {
                return Err("motif is limited to 4096 bytes".into());
            }
            recipe.motif = if value.trim().is_empty() {
                Vec::new()
            } else {
                parse_motif(value)?
            };
        }
        if let Some(value) = &self.rhythm {
            if value.len() > 4096 {
                return Err("rhythm is limited to 4096 bytes".into());
            }
            recipe.rhythm = if value.trim().is_empty() {
                None
            } else {
                Some(
                    Pattern::parse(value)
                        .ok_or("settings.rhythm uses x (hit), X (accent), o (ghost), ./~/- (rest), with spaces, tabs or | as separators; e.g. x...x...; empty clears it. These are grid steps, not note-duration names. Include at least one step.")?
                        .to_text(),
                )
            };
        }
        if let Some(value) = self.vary_rhythm {
            recipe.vary_rhythm = value;
        }
        if let Some(value) = &self.figure {
            let known = figures(recipe.preset);
            recipe.figure = if value == AUTOMATIC_FIGURE {
                None
            } else if known.is_empty() {
                return Err(format!(
                    "figure is for bass, chords and arp, and {} does not read it",
                    recipe.preset.name()
                ));
            } else if known.contains(&value.as_str()) {
                Some(value.clone())
            } else {
                return Err(format!(
                    "figure for {} must be auto or one of: {}",
                    recipe.preset.name(),
                    known.join(", ")
                ));
            };
        }
        if let Some(value) = self.style {
            recipe.style = Some(value);
        }
        if let Some(seed) = self.seed {
            *recipe = recipe.with_seed(seed);
        }
        Ok(())
    }
}

pub(crate) fn summary(recipe: &ClipRecipe) -> serde_json::Value {
    let mut summary = serde_json::json!({"part":recipe.preset.name(),"seed":recipe.seed,"density":recipe.density,"intensity":recipe.intensity,"dynamics":recipe.dynamics,"syncopation":recipe.syncopation,"fill":recipe.fill,"octave":recipe.octave,"low_root":recipe.low_root,"strum":recipe.strum,"centre":recipe.chord_centre(),"voices":recipe.voices,"groove":recipe.groove,"subdivision":recipe.subdivision,"motif":recipe.motif,"rhythm":recipe.rhythm,"vary_rhythm":recipe.vary_rhythm,"style":recipe.style,"figure":recipe.figure,"foreground_clips":recipe.foreground_clips,"drum_voices":recipe.drum_voices.iter().map(|voice|serde_json::json!({"name":voice.name,"has_recipe":voice.recipe.is_some()})).collect::<Vec<_>>()});
    if let Some(beats) = recipe.break_beats {
        summary["break_beats"] = beats.into();
    }
    summary
}

impl Session {
    /// Inspect or revise 1..16 generated clips, keeping all other score and mix state intact.
    pub fn agent_edit_recipe(
        &mut self,
        clips: Vec<u64>,
        drum_voice: Option<String>,
        operation: Operation,
    ) -> Result<String, String> {
        if clips.is_empty() || clips.len() > 16 {
            return Err("clips must contain 1..16 IDs".into());
        }
        let mut seen = std::collections::HashSet::new();
        let mut prepared = Vec::with_capacity(clips.len());
        for clip in clips {
            let clip = ClipId(clip);
            if !seen.insert(clip) {
                return Err("Duplicate clip ID".into());
            }
            let whole = self
                .clip_recipe(clip)
                .ok_or("Clip has no generation recipe")?;
            let original = match &drum_voice {
                Some(name) => whole
                    .drum_voices
                    .iter()
                    .find(|voice| voice.name == *name)
                    .and_then(|voice| voice.recipe.as_deref())
                    .ok_or("Unknown drum writer or missing recipe")?,
                None => whole,
            };
            let mut candidate = original.clone();
            let (replace_hand_edits, regenerate) = match &operation {
                Operation::Read => (false, false),
                Operation::Patch {
                    settings,
                    replace_hand_edits,
                } => {
                    settings.apply(&mut candidate)?;
                    (*replace_hand_edits, candidate != *original)
                }
                Operation::Regenerate {
                    take,
                    replace_hand_edits,
                } => {
                    let seed = match take {
                        Take::Same => candidate.seed,
                        Take::Next => candidate.seed.wrapping_add(1),
                        Take::Previous => candidate.seed.wrapping_sub(1),
                        Take::Seed { seed } => *seed,
                    };
                    candidate = candidate.with_seed(seed);
                    (*replace_hand_edits, true)
                }
            };
            if regenerate && self.clip_hand_edited(clip) && !replace_hand_edits {
                return Err("Generated notes have hand edits; inspect them and explicitly set replace_hand_edits before regeneration".into());
            }
            prepared.push((clip, candidate, regenerate));
        }
        if !operation.is_read_only() {
            self.begin_transaction(Edit::ExternalChanges);
            for (clip, recipe, regenerate) in &prepared {
                if !regenerate {
                    continue;
                }
                let result = match &drum_voice {
                    Some(name) => self.set_drum_voice_recipe(*clip, name, recipe.clone()),
                    None => self.set_clip_recipe(*clip, recipe.clone()),
                };
                if let Err(error) = result {
                    self.revert_transaction();
                    return Err(error.to_string());
                }
            }
            self.end_transaction();
        }
        let clips:Vec<_>=prepared.into_iter().map(|(clip,recipe,_)|serde_json::json!({"clip":clip.0,"recipe":summary(&recipe),"hand_edited":self.clip_hand_edited(clip),"note_count":self.project().midi_clip(clip).map(|(_,clip)|clip.notes.len())})).collect();
        Ok(serde_json::json!({"clips":clips,"revision":self.agent_document_revision()?,"grooves":groove_catalog().iter().map(|groove|groove.name).collect::<Vec<_>>()}).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipe_grid_values_are_typed_and_rhythm_uses_grid_steps() {
        for subdivision in Subdivision::ALL {
            let patch: RecipePatch = serde_json::from_value(serde_json::json!({
                "subdivision": subdivision.name(), "rhythm": "X... | x.o."
            }))
            .unwrap();
            let mut recipe = ClipRecipe::new(ClipPreset::Lead, 41);
            patch.apply(&mut recipe).unwrap();
            assert_eq!(recipe.subdivision, subdivision);
            assert_eq!(recipe.rhythm.as_deref(), Some("X~~~x~o~"));
            assert_eq!(
                serde_json::to_value(&patch).unwrap()["subdivision"],
                subdivision.name()
            );
        }
        assert!(
            serde_json::from_value::<RecipePatch>(serde_json::json!({"subdivision":"quarter"}))
                .is_err()
        );
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .generate_clip(
                track,
                Ticks::ZERO,
                Ticks::QUARTER * 16,
                ClipRecipe::new(ClipPreset::Lead, 41),
            )
            .unwrap();
        let before = session.project().clone();
        let patch = |rhythm: &str| Operation::Patch {
            settings: RecipePatch {
                density: Some(0.2),
                rhythm: Some(rhythm.into()),
                ..Default::default()
            },
            replace_hand_edits: false,
        };
        let error = session
            .agent_edit_recipe(vec![clip.0], None, patch("h h"))
            .unwrap_err();
        assert!(error.contains("grid steps"), "{error}");
        assert_eq!(session.project(), &before);
        session
            .agent_edit_recipe(vec![clip.0], None, patch("x...x..."))
            .unwrap();
        assert_eq!(
            session.clip_recipe(clip).unwrap().rhythm.as_deref(),
            Some("x~~~x~~~")
        );
        session
            .agent_edit_recipe(vec![clip.0], None, patch(""))
            .unwrap();
        assert!(session.clip_recipe(clip).unwrap().rhythm.is_none());
    }

    #[test]
    fn recipe_batches_keep_seeds_protect_hand_edits_and_undo_together() {
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        session
            .agent_command(super::super::Command::EditHarmony {
                start_bar: 1,
                bars: 4,
                key: Some("C major".into()),
                chords: Some("| I | IV | V | I |".into()),
                section: None,
                clear_chords: false,
                clear_key: false,
                clear_section: false,
            })
            .unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let first = session
            .generate_clip(
                track,
                Ticks::ZERO,
                Ticks::QUARTER * 16,
                ClipRecipe::new(ClipPreset::Lead, 41),
            )
            .unwrap();
        let second = session
            .generate_clip(
                track,
                Ticks::ZERO,
                Ticks::QUARTER * 16,
                ClipRecipe::new(ClipPreset::Chords, 82),
            )
            .unwrap();
        let before = session.project().clone();
        let patch = || Operation::Patch {
            settings: RecipePatch {
                dynamics: Some(0.2),
                ..Default::default()
            },
            replace_hand_edits: false,
        };
        session
            .agent_edit_recipe(vec![first.0, second.0], None, patch())
            .unwrap();
        assert_eq!(session.clip_recipe(first).unwrap().seed, 41);
        assert_eq!(session.clip_recipe(second).unwrap().seed, 82);
        assert_eq!(session.clip_recipe(second).unwrap().dynamics, 0.2);
        session.undo();
        assert_eq!(session.project(), &before);
        assert!(
            session
                .agent_edit_recipe(vec![first.0, u64::MAX], None, patch())
                .is_err()
        );
        assert_eq!(session.project(), &before);
        let mut notes = session.project().midi_clip(first).unwrap().1.notes.clone();
        notes[0].velocity = 0.123;
        session.replace_notes(first, notes).unwrap();
        let authored = session.project().clone();
        assert!(
            session
                .agent_edit_recipe(
                    vec![first.0],
                    None,
                    Operation::Regenerate {
                        take: Take::Next,
                        replace_hand_edits: false
                    }
                )
                .is_err()
        );
        assert_eq!(session.project(), &authored);
        session
            .agent_edit_recipe(
                vec![first.0],
                None,
                Operation::Regenerate {
                    take: Take::Next,
                    replace_hand_edits: true,
                },
            )
            .unwrap();
        assert_eq!(session.clip_recipe(first).unwrap().seed, 42);
        session.undo();
        assert_eq!(session.project(), &authored);
    }
}
