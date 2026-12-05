//! The sound-effect instrument's generate row: one button per kind of effect, and one to nudge.
//!
//! The instrument's knobs are drawn by the generic editor like any plugin's; what it lacks is the
//! way such patches are usually found, which is pressing "coin" until one sounds right and then
//! nudging it. Both go through [`Session::design_sfx`](auris_session::Session::design_sfx), so a
//! press is one undo step and what the document keeps is the knob values themselves.

use auris_i18n::{Key, messages};
use auris_session::prelude::*;
use auris_session::{SfxDesign, sfx_categories};
use gpui::{AnyElement, div, prelude::*};

use crate::app::AurisApp;
use crate::ui::widgets::{ButtonStyle, button};

/// The plugin id of the sound-effect instrument.
pub(crate) const SFX_ID: &str = "auris.synth.sfx";

/// How far one press of Mutate moves a control, as a fraction of its range.
const MUTATE_AMOUNT: f32 = 0.1;

/// The label for a category the session names, or `None` for one this window has no word for.
pub(crate) fn sfx_category_label(category: &str) -> Option<Key> {
    Some(match category {
        "pickup" => Key::SfxPickup,
        "laser" => Key::SfxLaser,
        "explosion" => Key::SfxExplosion,
        "powerup" => Key::SfxPowerup,
        "hit" => Key::SfxHit,
        "jump" => Key::SfxJump,
        "blip" => Key::SfxBlip,
        _ => return None,
    })
}

/// A fresh seed for a press. A person pressing the button wants a new draw each time; the seed
/// is reported on the status line so the same draw can be asked for again through a tool.
fn fresh_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64)
        & 0xffff_ffff
}

impl AurisApp {
    /// The generate and mutate buttons for a track playing the sound-effect instrument.
    pub(crate) fn sfx_designer(&self, track: TrackId, cx: &mut gpui::Context<Self>) -> AnyElement {
        let theme = &self.theme;
        let mut row = div()
            .id("pw-sfx-designer")
            .debug_selector(|| "pw-sfx-designer".into())
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .py_1()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(self.t(Key::SfxGenerate).to_string()),
            );
        for (index, category) in sfx_categories().into_iter().enumerate() {
            let Some(label) = sfx_category_label(category) else {
                continue;
            };
            row = row.child(
                button(
                    ("pw-sfx-generate", index),
                    self.t(label).to_string(),
                    ButtonStyle::Ghost,
                    false,
                    theme.accent_soft,
                    theme,
                    cx.listener(move |this, _, _, cx| {
                        this.design_sfx(
                            track,
                            SfxDesign::Generate {
                                category: category.to_string(),
                                seed: fresh_seed(),
                            },
                        );
                        cx.notify();
                    }),
                )
                .tooltip(self.tip(Key::SfxGenerateTip, "")),
            );
        }
        row.child(
            button(
                "pw-sfx-mutate",
                self.t(Key::SfxMutate).to_string(),
                ButtonStyle::Ghost,
                false,
                theme.accent_soft,
                theme,
                cx.listener(move |this, _, _, cx| {
                    this.design_sfx(
                        track,
                        SfxDesign::Mutate {
                            seed: fresh_seed(),
                            amount: Some(MUTATE_AMOUNT),
                        },
                    );
                    cx.notify();
                }),
            )
            .tooltip(self.tip(Key::SfxMutateTip, "")),
        )
        .into_any_element()
    }

    fn design_sfx(&mut self, track: TrackId, design: SfxDesign) {
        let seed = match &design {
            SfxDesign::Generate { seed, .. } | SfxDesign::Mutate { seed, .. } => *seed,
        };
        match self.session.design_sfx(track, &design) {
            Ok(_) => self.set_status(messages::sfx_designed(self.language(), seed)),
            Err(error) => self.set_failed_status(messages::failed(
                self.language(),
                self.t(Key::CmdDesignSfx),
                &error,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_the_session_offers_has_a_button() {
        for category in sfx_categories() {
            assert!(
                sfx_category_label(category).is_some(),
                "{category} has no label, so it would have no button"
            );
        }
    }
}
