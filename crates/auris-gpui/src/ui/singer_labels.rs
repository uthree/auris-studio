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
