//! Timbre category names, icons and cluster fallbacks used by the sound finders.

use auris_agent::timbre_names::ClusterName;
use auris_i18n::Key;
use auris_session::{SoundIcon, TimbreMap};

/// A singleton is unclassified even when a previous scan suggested a name.
pub(super) fn group_name(
    group: &auris_session::TimbreCluster,
    names: &[ClusterName],
    language: auris_i18n::Language,
) -> String {
    if group.sound_count == 1 {
        return format!(
            "{} · {}",
            Key::TimbreUnclassified.get(language),
            group.representative.name
        );
    }
    names.iter().find(|name| name.id == group.id).map_or_else(
        || auris_i18n::audio::plugin_name(&group.representative.name, language).to_string(),
        |name| name.name.clone(),
    )
}

/// The first entry restores the automatic assignment for this scan.
pub(super) fn group_choices(
    map: &TimbreMap,
    names: &[ClusterName],
    language: auris_i18n::Language,
) -> Vec<(Option<usize>, String)> {
    std::iter::once((None, Key::TimbreRestoreGroup.get(language).to_owned()))
        .chain(
            map.cluster_summaries()
                .iter()
                .map(|group| (Some(group.id), group_name(group, names, language))),
        )
        .collect()
}

pub(super) fn sound_icon_label(icon: SoundIcon) -> Key {
    match icon {
        SoundIcon::Sound => Key::SoundIconSound,
        SoundIcon::Piano => Key::SoundIconPiano,
        SoundIcon::Organ => Key::SoundIconOrgan,
        SoundIcon::Guitar => Key::SoundIconGuitar,
        SoundIcon::Bass => Key::SoundIconBass,
        SoundIcon::Strings => Key::SoundIconStrings,
        SoundIcon::Brass => Key::SoundIconBrass,
        SoundIcon::Wind => Key::SoundIconWind,
        SoundIcon::Drum => Key::SoundIconDrum,
        SoundIcon::Bell => Key::SoundIconBell,
        SoundIcon::Voice => Key::SoundIconVoice,
        SoundIcon::Synth => Key::SoundIconSynth,
        SoundIcon::Pad => Key::SoundIconPad,
        SoundIcon::Pluck => Key::SoundIconPluck,
    }
}

pub(super) fn cluster_icon(
    map: Option<&TimbreMap>,
    names: &[ClusterName],
    cluster: usize,
) -> SoundIcon {
    names
        .iter()
        .find(|name| name.id == cluster)
        .map(|name| name.icon)
        .or_else(|| {
            map?.cluster_summaries()
                .iter()
                .find(|summary| summary.id == cluster)
                .map(|summary| summary.icon())
        })
        .unwrap_or_default()
}

// GPUI Mobile accepts inline SVG data. Use the exact monochrome artwork embedded on desktop.
#[cfg(target_os = "android")]
pub(super) fn sound_icon_data(icon: SoundIcon) -> &'static [u8] {
    macro_rules! icons {
        ($($variant:ident => $name:literal),+ $(,)?) => {
            match icon {
                $(SoundIcon::$variant => include_bytes!(concat!("../../assets/icons/sound-", $name, ".svg")),)+
            }
        };
    }
    icons! {
        Sound => "sound",
        Piano => "piano",
        Organ => "organ",
        Guitar => "guitar",
        Bass => "bass",
        Strings => "strings",
        Brass => "brass",
        Wind => "wind",
        Drum => "drum",
        Bell => "bell",
        Voice => "voice",
        Synth => "synth",
        Pad => "pad",
        Pluck => "pluck",
    }
}
