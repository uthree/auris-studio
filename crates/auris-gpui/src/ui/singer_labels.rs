use auris_i18n::Key;
use auris_session::{BackendKind, SingerTakeState};

pub(crate) fn backend_key(backend: BackendKind) -> Key {
    match backend {
        BackendKind::DiffSinger => Key::VoiceBackendDiffSinger,
        BackendKind::Voicevox => Key::VoiceBackendVoicevox,
        BackendKind::LeapSinger => Key::VoiceBackendLeapSinger,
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
