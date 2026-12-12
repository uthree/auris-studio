//! Timbre category names, icons and cluster fallbacks used by the sound finders.

use auris_agent::timbre_names::ClusterName;
use auris_i18n::Key;
use auris_session::{SoundIcon, TimbreMap};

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
