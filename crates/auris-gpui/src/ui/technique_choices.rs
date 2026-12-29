//! Playing techniques offered in desktop and touch inspectors.
use super::performance_dials::{PerformDial, offers_stage};
use auris_i18n::Key;
use auris_session::{live_agent::performance::ResetStage, prelude::*};

/// One technique a clip may use, with the dials and details that belong to it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Technique {
    /// Releases extended toward the next onset.
    Legato,
    /// Written-legato connections played by what they connect.
    Articulate,
    /// Each chord's top voice brought out.
    Voicing,
    /// Quiet ghost notes inserted on silent grid positions.
    Ghost,
    /// Chords spread across a strumming hand.
    Strum,
    /// Scoops, vibrato, falls, glides and brightness.
    Pitch,
}

impl Technique {
    /// Every technique, in the order the panel lists them — the order the stack plays them.
    pub const ALL: [Technique; 6] = [
        Technique::Articulate,
        Technique::Voicing,
        Technique::Ghost,
        Technique::Strum,
        Technique::Legato,
        Technique::Pitch,
    ];

    /// What the technique is called in the add menu.
    pub fn label(self) -> Key {
        match self {
            Technique::Legato => Key::PerformLegato,
            Technique::Articulate => Key::PerformArticulate,
            Technique::Voicing => Key::PerformVoicing,
            Technique::Ghost => Key::PerformTechniqueGhost,
            Technique::Strum => Key::PerformTechniqueStrum,
            Technique::Pitch => Key::PerformPitchSettings,
        }
    }

    /// The stage families the technique installs.
    pub fn stages(self) -> &'static [ResetStage] {
        match self {
            Technique::Legato => &[ResetStage::Legato],
            Technique::Articulate | Technique::Voicing => &[ResetStage::Interpretation],
            Technique::Ghost => &[ResetStage::Ghost],
            Technique::Strum => &[ResetStage::Strum],
            Technique::Pitch => &[ResetStage::Pitch],
        }
    }

    /// The dial adding the technique turns, and how far. Melodic expression has no single dial
    /// to start, so it only opens.
    pub fn start(self) -> Option<(PerformDial, f32)> {
        Some(match self {
            Technique::Legato => (PerformDial::Legato, 1.0),
            Technique::Articulate => (PerformDial::Articulate, 0.5),
            Technique::Voicing => (PerformDial::Voicing, 0.5),
            Technique::Ghost => (PerformDial::GhostDensity, 0.5),
            Technique::Strum => (PerformDial::Stroke, 0.2),
            Technique::Pitch => return None,
        })
    }

    /// Whether the clip's stack holds any of the technique's stages.
    pub fn in_use(self, stack: &[NoteTransform]) -> bool {
        match self {
            Technique::Articulate => stack.iter().any(|stage| {
                matches!(stage, NoteTransform::Interpretation { settings } if settings.articulate > 0.0)
            }),
            Technique::Voicing => stack.iter().any(|stage| {
                matches!(stage, NoteTransform::Interpretation { settings } if settings.voicing > 0.0)
            }),
            _ => stack
                .iter()
                .filter_map(ResetStage::of)
                .any(|stage| self.stages().contains(&stage)),
        }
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
