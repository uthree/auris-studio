#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::Key;
use auris_session::{BackendKind, SingerTakeState};

pub(crate) fn dictionary_label(
    custom: Option<String>,
    shipped: bool,
    language: auris_i18n::Language,
) -> String {
    custom.unwrap_or_else(|| {
        if shipped {
            Key::ValueShippedDictionary
        } else {
            Key::ValueNotSet
        }
        .get(language)
        .to_owned()
    })
}

pub(crate) fn backend_key(backend: BackendKind) -> Key {
    match backend {
        BackendKind::DiffSinger => Key::VoiceBackendDiffSinger,
        BackendKind::Voicevox => Key::VoiceBackendVoicevox,
        BackendKind::LeapSinger => Key::VoiceBackendLeapSinger,
    }
}

pub(crate) fn header_key(singing: bool, state: SingerTakeState) -> Option<Key> {
    match (singing, state) {
        (true, _) => Some(Key::TakeRendering),
        (false, SingerTakeState::Behind) => Some(Key::TakeBehind),
        _ => None,
    }
}

pub(crate) fn take_key(state: SingerTakeState) -> Key {
    match state {
        SingerTakeState::Absent => Key::SingerTakeAbsent,
        SingerTakeState::Current => Key::SingerTakeCurrent,
        SingerTakeState::Behind => Key::SingerTakeBehind,
    }
}

pub(crate) fn phoneme_hint(capabilities: &auris_session::VoiceCapabilities) -> Option<Key> {
    (!capabilities.manual_phonemes || !capabilities.phoneme_timing)
        .then_some(Key::VoicevoxPhonemesHint)
}

use auris_session::{LeapSingerManifest, LeapSingerVariant};

pub(crate) const LEAP_VARIANTS: [(LeapSingerVariant, Key); 2] = [
    (LeapSingerVariant::Full, Key::VoiceSetupLeapFull),
    (LeapSingerVariant::Diffsinger, Key::VoiceSetupLeapDiffsinger),
];

pub(crate) const LEAP_HOPS: [u32; 2] = [256, 512];

pub(crate) fn supports_hop(variant: LeapSingerVariant, hop: u32) -> bool {
    hop == 256 || (hop == 512 && variant == LeapSingerVariant::Diffsinger)
}

pub(crate) fn select_variant(manifest: &mut LeapSingerManifest, variant: LeapSingerVariant) {
    manifest.variant = variant;
    if !supports_hop(variant, manifest.hop_size) {
        manifest.hop_size = 256;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendering_supersedes_a_stale_take() {
        for state in [
            SingerTakeState::Absent,
            SingerTakeState::Current,
            SingerTakeState::Behind,
        ] {
            assert!(matches!(header_key(true, state), Some(Key::TakeRendering)));
            assert_eq!(
                header_key(false, state).is_some(),
                state == SingerTakeState::Behind
            );
        }
    }

    #[test]
    fn leapsinger_full_resets_the_extended_hop() {
        let mut manifest = LeapSingerManifest::default();
        select_variant(&mut manifest, LeapSingerVariant::Diffsinger);
        assert!(supports_hop(manifest.variant, 512));
        manifest.hop_size = 512;
        select_variant(&mut manifest, LeapSingerVariant::Full);
        assert_eq!(manifest.hop_size, 256);
        assert!(!supports_hop(manifest.variant, 512));
    }
}

pub(crate) fn voice_selected(
    voice: &auris_session::ShelfVoice,
    current: Option<&auris_session::SingerVoiceInfo>,
) -> bool {
    current.is_some_and(|info| voice.is_selected(&info.path, info.speaker.as_deref()))
}

/// Resolve an old connection label only when both style IDs exist on this Engine.
pub(crate) fn live_speaker(
    info: &auris_session::SingerVoiceInfo,
    connection: &auris_session::VoicevoxConnection,
    catalog: &auris_session::VoicevoxCatalog,
) -> Option<String> {
    if info.path != connection.path
        || info.speaker.as_deref() != Some(&connection.speaker)
        || !catalog
            .query
            .iter()
            .any(|style| style.id == connection.query_style_id)
    {
        return None;
    }
    catalog
        .decode
        .iter()
        .find(|style| style.id == connection.decode_style_id)
        .map(|style| style.label())
}

pub(crate) fn style_selected(
    choice: &auris_session::VoicevoxSpeakerChoice,
    connection: &auris_session::VoicevoxConnection,
) -> bool {
    choice.query_style_id == connection.query_style_id
        && choice.decode_style_id == connection.decode_style_id
}

pub(crate) fn take_voice_row(
    project: &auris_session::prelude::Project,
    track: auris_session::prelude::TrackId,
    lang: auris_i18n::Language,
) -> Option<gpui::Div> {
    use gpui::prelude::*;
    let singer = project.track(track)?.kind.as_singer()?;
    let note = super::audio_export_ui::take_voice_note(singer, lang)?;
    Some(
        gpui::div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .text_sm()
            .child(note),
    )
}
