//! Playing techniques offered in desktop and touch inspectors.
use super::performance_dials::{PerformDial, offers_stage};
use auris_i18n::Key;
use auris_session::{live_agent::performance::ResetStage, prelude::*};

/// One technique a clip may use, with the dials and details that belong to it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Technique {
    /// Releases held on, like a sustain pedal.
    Sustain,
    /// Releases carried to the next change of harmony.
    Pedal,
    /// Written-legato connections played by what they connect.
    Articulate,
    /// Each chord's top voice brought out.
    Voicing,
    /// Ghost notes, and the brush's quiet chords.
    Ghost,
    /// Intermediate notes joining a single-note line.
    Slide,
    /// Damped retriggers in the tail of held notes.
    Mute,
    /// Chords spread across a strumming hand.
    Strum,
    /// Scoops, vibrato, falls, glides and octave doubling.
    Pitch,
}

impl Technique {
    /// Every technique, in the order the panel lists them — the order the stack plays them.
    pub const ALL: [Technique; 9] = [
        Technique::Articulate,
        Technique::Voicing,
        Technique::Ghost,
        Technique::Slide,
        Technique::Mute,
        Technique::Strum,
        Technique::Sustain,
        Technique::Pedal,
        Technique::Pitch,
    ];

    /// What the technique is called in the add menu.
    pub fn label(self) -> Key {
        match self {
            Technique::Sustain => Key::PerformSustain,
            Technique::Pedal => Key::PerformPedal,
            Technique::Articulate => Key::PerformArticulate,
            Technique::Voicing => Key::PerformVoicing,
            Technique::Ghost => Key::PerformTechniqueGhost,
            Technique::Slide => Key::PerformTechniqueSlide,
            Technique::Mute => Key::PerformTechniqueMute,
            Technique::Strum => Key::PerformTechniqueStrum,
            Technique::Pitch => Key::PerformPitchSettings,
        }
    }

    /// The stage families the technique installs.
    pub fn stages(self) -> &'static [ResetStage] {
        match self {
            Technique::Sustain => &[ResetStage::Sustain],
            Technique::Pedal => &[ResetStage::Pedal],
            Technique::Articulate => &[ResetStage::Articulation],
            Technique::Voicing => &[ResetStage::Voicing],
            Technique::Ghost => &[ResetStage::Ghost],
            Technique::Slide => &[ResetStage::Slide],
            Technique::Mute => &[ResetStage::Mute],
            Technique::Strum => &[ResetStage::Strum],
            Technique::Pitch => &[ResetStage::Pitch, ResetStage::Octaves],
        }
    }

    /// The dial adding the technique turns, and how far. Melodic expression has no single dial
    /// to start, so it only opens.
    ///
    /// Where a corpus measures the technique, the start is the amount that reproduces the median
    /// human performance (`tools/eval/performance_stats.py`, MAESTRO piano and GuitarSet
    /// strums; the figures are in `tools/eval/references/performance-dials-2026-11-19.json`).
    /// Ghost notes, slides and mutes have no such corpus here and start halfway.
    pub fn start(self) -> Option<(PerformDial, f32)> {
        Some(match self {
            // Pianists hold a released key on for about three quarters of a beat at 120 BPM
            // (0.78), in sixteenth steps of the dial's whole note.
            Technique::Sustain => (PerformDial::Sustain, 0.1875),
            // About seven notes in ten are released under the pedal (0.71).
            Technique::Pedal => (PerformDial::Pedal, 0.7),
            // Leaps are detached by about half the stage's full gap (0.48) and the most legato
            // quarter of repeated keys lifted at 0.61. A performance cannot show which steps
            // were written legato, so the step overlap does not set it.
            Technique::Articulate => (PerformDial::Articulate, 0.5),
            // Inner voices about 13% under the top (0.52) and the top about 6 ms ahead (0.38).
            Technique::Voicing => (PerformDial::Voicing, 0.5),
            Technique::Ghost => (PerformDial::GhostDensity, 0.5),
            Technique::Slide => (PerformDial::Slide, 0.5),
            Technique::Mute => (PerformDial::Mute, 0.5),
            // A guitarist's stroke spans 20 ms from first to last string (0.20); a pianist's
            // chord about 22 ms (0.22).
            Technique::Strum => (PerformDial::Stroke, 0.2),
            Technique::Pitch => return None,
        })
    }

    /// Whether the clip's stack holds any of the technique's stages.
    pub fn in_use(self, stack: &[NoteTransform]) -> bool {
        stack
            .iter()
            .filter_map(ResetStage::of)
            .any(|stage| self.stages().contains(&stage))
    }

    /// Whether the technique is offered on an instrument of `family` with this stack.
    pub fn offered(self, family: PresetFamily, stack: &[NoteTransform]) -> bool {
        self.stages()
            .iter()
            .any(|stage| offers_stage(family, stack, *stage))
    }
}

/// The techniques the panel draws: the ones in use, and the ones somebody added and may not have
/// turned up yet. An added technique stays drawn when its dial goes back to zero, so a bar being
/// dragged down does not vanish from under the pointer.
pub fn techniques_shown(
    family: PresetFamily,
    stack: &[NoteTransform],
    added: &[Technique],
) -> Vec<Technique> {
    Technique::ALL
        .into_iter()
        .filter(|technique| {
            technique.in_use(stack)
                || (added.contains(technique) && technique.offered(family, stack))
        })
        .collect()
}

/// The techniques the add menu lists: offered on this instrument and not drawn already.
pub fn techniques_to_add(
    family: PresetFamily,
    stack: &[NoteTransform],
    added: &[Technique],
) -> Vec<Technique> {
    let shown = techniques_shown(family, stack, added);
    Technique::ALL
        .into_iter()
        .filter(|technique| technique.offered(family, stack) && !shown.contains(technique))
        .collect()
}
