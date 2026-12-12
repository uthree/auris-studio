//! Writing whole sound-effect patches from a category and a seed.
//!
//! The instrument (`auris.synth.sfx`) plays whatever its parameters say; this is the button that
//! fills them in. What reaches the document is the parameter values, as if somebody had turned
//! every knob — never the seed alone — so a saved effect sounds the same in a build whose recipes
//! have since changed. The seed is reported back so the same draw can be asked for again.

use super::Session;
use super::batch_editing::{InstrumentParamChange, InstrumentParamEdit};
use crate::prelude::*;
use auris_synth::Sfx;
use auris_synth::sfx::{SfxCategory, generate, mutate};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What to write into a sound-effect track's patch.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SfxDesign {
    /// Replace the whole patch with a fresh draw for a category. Play it from middle C (60):
    /// the category's pitch is written into transpose.
    Generate {
        /// pickup, laser, explosion, powerup, hit, jump or blip.
        category: String,
        /// Any integer; the same category and seed give the same patch in this build.
        seed: u64,
    },
    /// Nudge the current patch: about half the continuous controls move by up to `amount` of
    /// their range. Waveform, one_shot, seed and level stay.
    Mutate {
        /// Any integer; the same patch, seed and amount give the same result.
        seed: u64,
        /// Fraction of each control's range, 0..1. Defaults to 0.1.
        amount: Option<f32>,
    },
}

/// The names [`SfxDesign::Generate`] accepts, for error messages and help text.
pub fn sfx_categories() -> Vec<&'static str> {
    SfxCategory::ALL
        .iter()
        .map(|category| category.key())
        .collect()
}

impl Session {
    /// Writes a generated or mutated sound-effect patch into `track`, as one undo step.
    ///
    /// The track must already play `auris.synth.sfx`; this changes its settings, not its
    /// instrument, so a mistaken call on another track cannot replace somebody's sound.
    pub fn design_sfx(
        &mut self,
        track: TrackId,
        design: &SfxDesign,
    ) -> Result<Vec<InstrumentParamChange>, String> {
        let instrument = self
            .project
            .track(track)
            .ok_or_else(|| format!("track {} does not exist", track.0))?
            .kind
            .as_instrument()
            .ok_or_else(|| format!("track {} is not an instrument track", track.0))?;
        if instrument.instrument_id != Sfx::ID {
            return Err(format!(
                "track {} plays {}; set its instrument to {} first",
                track.0,
                instrument.instrument_id,
                Sfx::ID
            ));
        }
        let values = match design {
            SfxDesign::Generate { category, seed } => {
                let category = SfxCategory::from_key(category).ok_or_else(|| {
                    format!(
                        "unknown category {category:?}; use one of {}",
                        sfx_categories().join(", ")
                    )
                })?;
                generate(category, *seed)
            }
            SfxDesign::Mutate { seed, amount } => {
                let descriptors = self.instrument_descriptors(track);
                let current: Vec<(String, f32)> = descriptors
                    .iter()
                    .map(|descriptor| {
                        let target = ParamTarget::Instrument {
                            track,
                            param: descriptor.id,
                        };
                        (
                            descriptor.key.to_string(),
                            self.param_value(target, descriptor),
                        )
                    })
                    .collect();
                mutate(&current, *seed, amount.unwrap_or(0.1))
            }
        };
        let edits: Vec<InstrumentParamEdit> = values
            .into_iter()
            .map(|(param, value)| InstrumentParamEdit {
                track,
                param,
                value,
            })
            .collect();
        self.set_instrument_params(&edits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sfx_track(session: &mut Session) -> TrackId {
        session
            .add_instrument_track("Effects", Sfx::ID)
            .expect("an sfx track")
    }

    #[test]
    fn a_generated_patch_is_written_as_one_undo_step() {
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        let track = sfx_track(&mut session);
        let changes = session
            .design_sfx(
                track,
                &SfxDesign::Generate {
                    category: "laser".into(),
                    seed: 4,
                },
            )
            .unwrap();
        let expected = generate(SfxCategory::Laser, 4);
        assert_eq!(changes.len(), expected.len());
        for (change, (key, value)) in changes.iter().zip(&expected) {
            assert_eq!(&change.param, key);
            assert_eq!(change.value, *value);
        }
        let slide = changes.iter().find(|c| c.param == "slide").unwrap();
        assert!(slide.value < 0.0, "a laser falls");
        session.undo();
        let descriptors = session.instrument_descriptors(track);
        let slide = descriptors.iter().find(|d| d.key == "slide").unwrap();
        let target = ParamTarget::Instrument {
            track,
            param: slide.id,
        };
        assert_eq!(session.param_value(target, slide), 0.0, "undo restored it");
    }

    #[test]
    fn a_mutation_starts_from_the_current_patch() {
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        let track = sfx_track(&mut session);
        session
            .design_sfx(
                track,
                &SfxDesign::Generate {
                    category: "explosion".into(),
                    seed: 1,
                },
            )
            .unwrap();
        let changes = session
            .design_sfx(
                track,
                &SfxDesign::Mutate {
                    seed: 2,
                    amount: Some(0.05),
                },
            )
            .unwrap();
        let waveform = changes.iter().find(|c| c.param == "waveform").unwrap();
        assert_eq!(waveform.previous, waveform.value, "the noise stays noise");
        assert!(changes.iter().any(|c| c.previous != c.value));
    }

    #[test]
    fn another_instrument_or_an_unknown_category_is_refused() {
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        let other = session
            .add_instrument_track("Lead", "auris.synth.chiptune")
            .unwrap();
        let design = SfxDesign::Generate {
            category: "pickup".into(),
            seed: 0,
        };
        assert!(session.design_sfx(other, &design).is_err());
        let track = sfx_track(&mut session);
        let error = session
            .design_sfx(
                track,
                &SfxDesign::Generate {
                    category: "teleport".into(),
                    seed: 0,
                },
            )
            .unwrap_err();
        assert!(error.contains("pickup"), "{error}");
    }
}
