//! The shared layout and actions above the sound-effect instrument's parameters.

#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::{Key, Language};
use auris_session::{SfxDesign, sfx_categories};
use gpui::{AnyElement, IntoElement, div, prelude::*};

pub(crate) const SFX_ID: &str = "auris.synth.sfx";

#[derive(Clone, Copy)]
pub(crate) enum SfxAction {
    Generate(&'static str, Key),
    Mutate,
}

impl SfxAction {
    pub(crate) fn label(self) -> Key {
        match self {
            Self::Generate(_, label) => label,
            Self::Mutate => Key::SfxMutate,
        }
    }

    pub(crate) fn design(self) -> (u64, SfxDesign) {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos() as u64)
            & 0xffff_ffff;
        let design = match self {
            Self::Generate(category, _) => SfxDesign::Generate {
                category: category.into(),
                seed,
            },
            Self::Mutate => SfxDesign::Mutate { seed, amount: None },
        };
        (seed, design)
    }
}

pub(crate) fn category_label(category: &str) -> Option<Key> {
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

pub(crate) fn designer_row<B: IntoElement>(
    language: Language,
    button: impl FnMut((usize, SfxAction)) -> B,
) -> AnyElement {
    let actions = sfx_categories()
        .into_iter()
        .filter_map(|category| {
            category_label(category).map(|key| SfxAction::Generate(category, key))
        })
        .chain(std::iter::once(SfxAction::Mutate));
    div()
        .id("sfx-designer")
        .flex()
        .flex_shrink_0()
        .flex_wrap()
        .items_center()
        .gap_1()
        .py_1()
        .child(div().text_sm().child(Key::SfxGenerate.get(language)))
        .children(actions.enumerate().map(button))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_session_category_has_a_button_label() {
        for category in sfx_categories() {
            assert!(category_label(category).is_some(), "missing {category}");
        }
    }
}
