#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::Key;
use auris_session::{BackendKind, SingerTakeState};

/// The local catalog is read from imported models without starting an Engine.
pub(crate) fn local_catalog(url: &str) -> bool {
    url.trim().trim_end_matches('/') == "voicevox://local"
}

pub(crate) fn catalog_loading(url: &str) -> Key {
    if local_catalog(url) {
        Key::VoiceCoreChecking
    } else {
        Key::VoiceSetupChecking
    }
}

pub(crate) fn catalog_failure(url: &str, language: auris_i18n::Language, detail: &str) -> String {
    if local_catalog(url) {
        auris_i18n::messages::voice_core_catalog_failed(language, detail)
    } else {
        auris_i18n::messages::voicevox_connection_failed(language, detail)
    }
}

pub(crate) fn speaker_title(language: auris_i18n::Language, track: &str) -> String {
    let label = Key::SingerSpeakerLabel.get(language);
    if track.is_empty() {
        label.to_owned()
    } else {
        format!("{label} · {track}")
    }
}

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

/// Only the current synthesis state should be visible and actionable.
pub(crate) enum TakeStatus {
    Rendering(String),
    Queued,
    Failed(String),
    NoVoice,
    Ready(SingerTakeState),
}

impl TakeStatus {
    pub(crate) fn idle(
        queued: bool,
        failure: Option<String>,
        take: impl FnOnce() -> Option<SingerTakeState>,
    ) -> Self {
        if queued {
            Self::Queued
        } else if let Some(message) = failure {
            Self::Failed(message)
        } else {
            take().map_or(Self::NoVoice, Self::Ready)
        }
    }

    pub(crate) fn action(&self) -> Option<Key> {
        match self {
            Self::Ready(_) => Some(Key::CmdSing),
            Self::Failed(_) => Some(Key::SingerRetry),
            _ => None,
        }
    }

    pub(crate) fn row(
        &self,
        lang: auris_i18n::Language,
        muted: gpui::Hsla,
        danger: gpui::Hsla,
        indicator: Option<gpui::AnyElement>,
    ) -> gpui::Div {
        use gpui::prelude::*;
        let text = match self {
            Self::Rendering(message) | Self::Failed(message) => message.clone(),
            Self::Queued => Key::SingerQueued.get(lang).to_owned(),
            Self::NoVoice => Key::SingerNoVoice.get(lang).to_owned(),
            Self::Ready(state) => take_key(*state).get(lang).to_owned(),
        };
        gpui::div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(if matches!(self, Self::Failed(_)) {
                danger
            } else {
                muted
            })
            .children(indicator)
            .child(gpui::div().flex_1().min_w_0().child(text))
    }
}

/// Check the whole track because one take can cover multiple clips.
fn tension_hint(
    session: &auris_session::Session,
    track: auris_session::prelude::TrackId,
    capabilities: &auris_session::VoiceCapabilities,
) -> Option<Key> {
    let clips = session.project().track(track)?.kind.note_clips()?;
    clips
        .iter()
        .any(|clip| !clip.tension.is_empty())
        .then_some(if capabilities.tension {
            Key::SingerTensionConditional
        } else {
            Key::SingerTensionUnsupported
        })
}

#[test]
fn tension_hint_follows_the_tracks_clips_and_voice() {
    use auris_session::prelude::*;
    let mut session = Session::new(SessionOptions::headless()).unwrap();
    let singer = session.add_singer_track("Voice");
    let other = session.add_singer_track("Other");
    session
        .add_midi_clip(singer, "Verse", Ticks::ZERO, Ticks::QUARTER)
        .unwrap();
    let clip = session
        .add_midi_clip(singer, "Chorus", Ticks::QUARTER, Ticks::QUARTER)
        .unwrap();
    let voicevox = BackendKind::Voicevox.capabilities();
    assert!(tension_hint(&session, singer, &voicevox).is_none());
    assert!(session.set_curve_point(clip, ClipCurve::Tension, Ticks::ZERO, 0.5));
    assert!(tension_hint(&session, other, &voicevox).is_none());
    assert!(matches!(
        tension_hint(&session, singer, &voicevox),
        Some(Key::SingerTensionConditional)
    ));
    assert!(matches!(
        tension_hint(&session, singer, &BackendKind::LeapSinger.capabilities()),
        Some(Key::SingerTensionUnsupported)
    ));
    session.remove_clips(&[clip]).unwrap();
    assert!(tension_hint(&session, singer, &voicevox).is_none());
}

/// Keep the two inspectors in sync while inheriting each panel's type and colour.
pub(crate) fn capability_rows(
    session: &auris_session::Session,
    track: auris_session::prelude::TrackId,
    capabilities: &auris_session::VoiceCapabilities,
    lang: auris_i18n::Language,
) -> impl Iterator<Item = gpui::Div> + use<> {
    use gpui::prelude::*;
    let phonemes = (!capabilities.manual_phonemes || !capabilities.phoneme_timing)
        .then_some(Key::VoicevoxPhonemesHint);
    [
        (
            "singer-tension-limits",
            tension_hint(session, track, capabilities),
        ),
        ("singer-phoneme-limits", phonemes),
    ]
    .into_iter()
    .filter_map(move |(selector, hint)| {
        Some(
            gpui::div()
                .debug_selector(|| selector.into())
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .child(hint?.get(lang)),
        )
    })
}

use auris_session::{LeapSingerManifest, LeapSingerVariant};

/// Both frontends supply themed labels and buttons for the same model fields.
pub(crate) fn leap_fields(
    field: impl Fn(Key) -> gpui::Div,
    variants: gpui::Div,
    hops: gpui::Div,
    speakers: String,
    note: impl gpui::IntoElement,
) -> [gpui::Div; 3] {
    use gpui::prelude::*;
    [
        field(Key::VoiceSetupModelFormat).child(variants),
        field(Key::VoiceSetupHopSize).child(hops),
        field(Key::VoiceSetupSpeakers)
            .child(gpui::div().min_w_0().child(speakers))
            .child(note),
    ]
}

/// Keep the exported speaker order in both setup forms.
pub(crate) fn leap_speakers(
    speakers: &[auris_session::LeapSingerSpeaker],
    language: auris_i18n::Language,
) -> String {
    if speakers.is_empty() {
        Key::VoiceSetupBakedSpeaker.get(language).to_owned()
    } else {
        speakers
            .iter()
            .map(|speaker| speaker.name.as_str())
            .collect::<Vec<_>>()
            .join(" / ")
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaker_title_targets_the_track_and_omits_empty_names() {
        use auris_i18n::Language::Japanese;
        let label = Key::SingerSpeakerLabel.get(Japanese);
        assert_eq!(speaker_title(Japanese, ""), label);
        assert_eq!(speaker_title(Japanese, "歌 2"), format!("{label} · 歌 2"));
    }

    #[test]
    fn catalog_recovery_distinguishes_imports_from_engine_connections() {
        use auris_i18n::Language;
        let local = " voicevox://local/ ";
        let remote = "http://localhost:50021";
        assert!(matches!(catalog_loading(local), Key::VoiceCoreChecking));
        assert!(matches!(catalog_loading(remote), Key::VoiceSetupChecking));
        for lang in [Language::Japanese, Language::English] {
            let core = catalog_failure(local, lang, "detail-42");
            assert!(core.contains("CORE") && core.contains("detail-42"));
            assert!(!core.contains("Engine"));
            assert_eq!(
                catalog_failure(remote, lang, "detail-42"),
                auris_i18n::messages::voicevox_connection_failed(lang, "detail-42")
            );
        }
    }

    #[test]
    fn queued_and_running_takes_cannot_start_a_second_render() {
        let queued = TakeStatus::idle(true, Some("old failure".into()), || unreachable!());
        assert!(matches!(queued, TakeStatus::Queued));
        assert!(queued.action().is_none());
        assert!(TakeStatus::Rendering("50%".into()).action().is_none());
        assert!(TakeStatus::idle(false, None, || None).action().is_none());
        let failed = TakeStatus::idle(false, Some("bad lyric".into()), || unreachable!());
        assert!(matches!(failed.action(), Some(Key::SingerRetry)));
        let ready = TakeStatus::idle(false, None, || Some(SingerTakeState::Behind));
        assert!(matches!(ready.action(), Some(Key::CmdSing)));
    }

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
