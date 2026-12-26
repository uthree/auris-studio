//! The mobile workshop must see the same private voice shelf as the editor.
use super::{Session, Settings, live_voices_page};

pub(super) const UNAVAILABLE: &str = "No automatic singing voice is available for this workshop";

// Only intercept explicit singing requests. Ordinary music, lyric-only and
// ambiguous requests can reach the director without an installed singer.
pub(super) fn requested(brief: &str) -> bool {
    let text = brief.to_ascii_lowercase();
    let excludes = [
        "歌なし",
        "歌無し",
        "歌ものではな",
        "歌物ではな",
        "歌モノではな",
        "歌ものじゃな",
        "歌詞だけ",
        "歌詞のみ",
        "歌声なし",
        "ボーカルなし",
        "ボーカル無し",
        "ボーカル抜き",
        "歌わせない",
        "インストのみ",
        "without vocals",
        "no vocals",
        "lyrics only",
        "instrumental only",
    ];
    if excludes.iter().any(|s| text.contains(s)) {
        return false;
    }
    [
        "歌もの",
        "歌モノ",
        "歌物",
        "歌入り",
        "歌声合成して",
        "歌わせて",
        "ボーカル入り",
        "ボーカル曲",
        "with vocals",
        "vocal song",
        "synthesize vocals",
        "sung vocals",
    ]
    .iter()
    .any(|s| text.contains(s))
}

pub(super) fn missing_track_voice(session: &Session) -> Vec<u64> {
    session
        .project()
        .tracks
        .iter()
        .filter(|track| {
            track.kind.as_singer().is_some_and(|s| s.voice.is_none())
                && session.singer_take_state(track.id).ok()
                    != Some(auris_session::SingerTakeState::Current)
        })
        .map(|t| t.id.0)
        .collect()
}

pub(super) fn check(session: &mut Session, settings: &Settings) -> Result<(), String> {
    #[cfg(target_os = "android")]
    if let Some(shelf) = settings.voice_paths.first()
        && let Err(e) = auris_session::voice_setup::sync_core_library(shelf, false)
    {
        log::warn!("Could not register local singing models: {e}");
    }
    let mut offset = 0;
    loop {
        let page = live_voices_page(session, settings, offset)?;
        if page["voices"]
            .as_array()
            .is_some_and(|list| list.iter().any(|v| v["automatic_access"] != false))
        {
            return Ok(());
        }
        let Some(next) = page["next_offset"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n > offset)
        else {
            return Err(UNAVAILABLE.into());
        };
        offset = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocal_briefs_and_instrumental_edits_are_distinct() {
        for text in [
            "歌もののユーロビートを一曲",
            "ボーカル入りの曲",
            "rock WITH VOCALS",
        ] {
            assert!(requested(text));
        }
        for text in [
            "歌詞だけ作って",
            "歌ものではなくBGM",
            "歌なし",
            "作曲してください",
            "rock without vocals",
        ] {
            assert!(!requested(text));
        }
    }

    #[test]
    fn workshop_discovers_late_registration_and_skips_manual_only_connections() {
        // macOS temp paths can start with the /var symlink. Resolve only the system
        // temp root so automatic access still checks every component of the fixture.
        let root = std::env::temp_dir();
        let root = if cfg!(target_os = "macos") {
            root.canonicalize().unwrap()
        } else {
            root
        };
        let temp = tempfile::tempdir_in(root).unwrap();
        let shelf = temp.path().join("Voices");
        let settings = Settings {
            voice_paths: vec![shelf.clone()],
            ..Default::default()
        };
        let mut session = Session::new(auris_session::SessionOptions::headless()).unwrap();
        let track = session.add_singer_track("Lead");
        assert_eq!(missing_track_voice(&session), [track.0]);
        use auris_session::voice_setup::{VoicevoxSetup, write_voicevox_connection_in};
        for i in 0..17 {
            write_voicevox_connection_in(
                &VoicevoxSetup {
                    name: format!("A{i:02}"),
                    url: "http://192.168.1.5:50021".into(),
                    ..Default::default()
                },
                &shelf,
            )
            .unwrap();
        }
        let page = live_voices_page(&mut session, &settings, 0).unwrap();
        assert_eq!(page["voices"][0]["automatic_access"], false);
        if page["total"] == 17 {
            assert_eq!(check(&mut session, &settings), Err(UNAVAILABLE.into()));
        }
        write_voicevox_connection_in(&VoicevoxSetup::default(), &shelf).unwrap();
        check(&mut session, &settings).unwrap();
        assert_eq!(missing_track_voice(&session), [track.0]);
    }
}
