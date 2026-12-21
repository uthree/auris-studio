//! Embedded provider marks shared by settings and the model picker.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, IntoElement, SharedString, div, prelude::*, svg};

const MARKS: &[(&str, &[u8])] = &[
    (
        "icons/sound-sound.svg",
        include_bytes!("../../assets/icons/sound-sound.svg"),
    ),
    (
        "icons/sound-piano.svg",
        include_bytes!("../../assets/icons/sound-piano.svg"),
    ),
    (
        "icons/sound-organ.svg",
        include_bytes!("../../assets/icons/sound-organ.svg"),
    ),
    (
        "icons/sound-guitar.svg",
        include_bytes!("../../assets/icons/sound-guitar.svg"),
    ),
    (
        "icons/sound-bass.svg",
        include_bytes!("../../assets/icons/sound-bass.svg"),
    ),
    (
        "icons/sound-strings.svg",
        include_bytes!("../../assets/icons/sound-strings.svg"),
    ),
    (
        "icons/sound-brass.svg",
        include_bytes!("../../assets/icons/sound-brass.svg"),
    ),
    (
        "icons/sound-wind.svg",
        include_bytes!("../../assets/icons/sound-wind.svg"),
    ),
    (
        "icons/sound-drum.svg",
        include_bytes!("../../assets/icons/sound-drum.svg"),
    ),
    (
        "icons/sound-bell.svg",
        include_bytes!("../../assets/icons/sound-bell.svg"),
    ),
    (
        "icons/sound-voice.svg",
        include_bytes!("../../assets/icons/sound-voice.svg"),
    ),
    (
        "icons/sound-synth.svg",
        include_bytes!("../../assets/icons/sound-synth.svg"),
    ),
    (
        "icons/sound-pad.svg",
        include_bytes!("../../assets/icons/sound-pad.svg"),
    ),
    (
        "icons/sound-pluck.svg",
        include_bytes!("../../assets/icons/sound-pluck.svg"),
    ),
    (
        "sounds/sound-sound.svg",
        include_bytes!("../../assets/sounds/sound-sound.svg"),
    ),
    (
        "sounds/sound-piano.svg",
        include_bytes!("../../assets/sounds/sound-piano.svg"),
    ),
    (
        "sounds/sound-organ.svg",
        include_bytes!("../../assets/sounds/sound-organ.svg"),
    ),
    (
        "sounds/sound-guitar.svg",
        include_bytes!("../../assets/sounds/sound-guitar.svg"),
    ),
    (
        "sounds/sound-bass.svg",
        include_bytes!("../../assets/sounds/sound-bass.svg"),
    ),
    (
        "sounds/sound-strings.svg",
        include_bytes!("../../assets/sounds/sound-strings.svg"),
    ),
    (
        "sounds/sound-brass.svg",
        include_bytes!("../../assets/sounds/sound-brass.svg"),
    ),
    (
        "sounds/sound-wind.svg",
        include_bytes!("../../assets/sounds/sound-wind.svg"),
    ),
    (
        "sounds/sound-drum.svg",
        include_bytes!("../../assets/sounds/sound-drum.svg"),
    ),
    (
        "sounds/sound-bell.svg",
        include_bytes!("../../assets/sounds/sound-bell.svg"),
    ),
    (
        "sounds/sound-voice.svg",
        include_bytes!("../../assets/sounds/sound-voice.svg"),
    ),
    (
        "sounds/sound-synth.svg",
        include_bytes!("../../assets/sounds/sound-synth.svg"),
    ),
    (
        "sounds/sound-pad.svg",
        include_bytes!("../../assets/sounds/sound-pad.svg"),
    ),
    (
        "sounds/sound-pluck.svg",
        include_bytes!("../../assets/sounds/sound-pluck.svg"),
    ),
    (
        "icons/caption-minimize.svg",
        include_bytes!("../../assets/icons/caption-minimize.svg"),
    ),
    (
        "icons/caption-maximize.svg",
        include_bytes!("../../assets/icons/caption-maximize.svg"),
    ),
    (
        "icons/caption-restore.svg",
        include_bytes!("../../assets/icons/caption-restore.svg"),
    ),
    (
        "icons/caption-close.svg",
        include_bytes!("../../assets/icons/caption-close.svg"),
    ),
    (
        "icons/star.svg",
        include_bytes!("../../assets/icons/star.svg"),
    ),
    (
        "icons/star-filled.svg",
        include_bytes!("../../assets/icons/star-filled.svg"),
    ),
    (
        "providers/openai.svg",
        include_bytes!("../../assets/providers/openai.svg"),
    ),
    (
        "providers/claude.svg",
        include_bytes!("../../assets/providers/claude.svg"),
    ),
    (
        "providers/opencode.svg",
        include_bytes!("../../assets/providers/opencode.svg"),
    ),
    (
        "providers/antigravity.svg",
        include_bytes!("../../assets/providers/antigravity.svg"),
    ),
    (
        "providers/ollama.svg",
        include_bytes!("../../assets/providers/ollama.svg"),
    ),
];

/// Provider artwork included in the executable, with no runtime downloads.
pub(crate) struct ProviderAssets;

impl AssetSource for ProviderAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if path == crate::titlebar::APP_ICON {
            return Ok(Some(Cow::Borrowed(crate::titlebar::APP_ICON_PNG)));
        }
        Ok(MARKS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(MARKS
            .iter()
            .map(|(name, _)| *name)
            .chain([crate::titlebar::APP_ICON])
            .filter(|name| name.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

/// A monochrome provider mark that follows the current theme's foreground.
pub(crate) fn provider_logo(provider: &str, color: Hsla) -> impl IntoElement + use<> {
    let path = match provider {
        "openai" => Some("providers/openai.svg"),
        "claude" => Some("providers/claude.svg"),
        "opencode" => Some("providers/opencode.svg"),
        "antigravity" => Some("providers/antigravity.svg"),
        "ollama" => Some("providers/ollama.svg"),
        _ => None,
    };
    div()
        .size_5()
        .flex_shrink_0()
        .text_color(color)
        .when_some(path, |view, path| {
            view.child(svg().path(path).size_full().text_color(color))
        })
        .when(path.is_none(), |view| {
            view.flex()
                .items_center()
                .justify_center()
                .text_xs()
                .child("API")
        })
}

/// Renders an icon for an [`auris_session::AgentVendor`], falling back to a generic terminal icon
/// for unknown or newly added vendors.
pub(crate) fn vendor_logo(
    vendor: auris_session::AgentVendor,
    color: Hsla,
) -> impl IntoElement + use<> {
    let path = match vendor {
        auris_session::AgentVendor::OpenAi => Some("providers/openai.svg"),
        auris_session::AgentVendor::Anthropic => Some("providers/claude.svg"),
        auris_session::AgentVendor::Google => Some("providers/antigravity.svg"),
        auris_session::AgentVendor::OpenSource => Some("providers/opencode.svg"),
        _ => None,
    };
    div()
        .size_5()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .text_color(color)
        .when_some(path, |view, path| {
            view.child(svg().path(path).size_full().text_color(color))
        })
        .when(path.is_none(), |view| {
            view.child(
                atelier::Icon::new(atelier::IconName::Terminal)
                    .size(gpui::px(16.0))
                    .color(color),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_family_has_a_distinct_embedded_svg() {
        let paths: Vec<_> = auris_session::SoundIcon::ALL
            .iter()
            .copied()
            .map(
                |family| match crate::ui::icons::Icon::Sound(family).source() {
                    atelier::IconSource::Svg(path) => path,
                    other => {
                        panic!("sound family {family:?} must use its embedded SVG, got {other:?}")
                    }
                },
            )
            .collect();
        assert_eq!(
            paths.iter().collect::<std::collections::HashSet<_>>().len(),
            paths.len()
        );
        for path in paths {
            assert!(ProviderAssets.load(&path).unwrap().is_some(), "{path}");
        }
    }

    #[test]
    fn inspector_artwork_is_the_library_icon_at_a_lighter_weight() {
        for &family in auris_session::SoundIcon::ALL {
            let icon = crate::ui::icons::sound_icon_path(family);
            let artwork = crate::ui::icons::sound_artwork_path(family);
            let icon = String::from_utf8(ProviderAssets.load(icon).unwrap().unwrap().into_owned())
                .unwrap();
            let artwork =
                String::from_utf8(ProviderAssets.load(artwork).unwrap().unwrap().into_owned())
                    .unwrap();
            assert_eq!(
                icon.replace(r#"stroke-width="2""#, r#"stroke-width="1""#),
                artwork,
                "{family:?}: the artwork must be the icon's own drawing"
            );
        }
    }

    #[gpui::test]
    fn embedded_provider_and_extension_icons_render_without_external_files(
        cx: &mut gpui::TestAppContext,
    ) {
        let renderer = cx.update(|cx| cx.svg_renderer());
        for (path, _) in MARKS {
            let bytes = ProviderAssets.load(path).unwrap().unwrap();
            let image = gpui::Image::from_bytes(gpui::ImageFormat::Svg, bytes.into_owned())
                .to_image_data(renderer.clone())
                .unwrap();
            assert!(
                image
                    .as_bytes(0)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] > 0),
                "{path} is empty"
            );
        }
    }
}
