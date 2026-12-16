//! Localized preflight for drafts and queued references on both platforms.
use auris_agent::{AttachmentKind, attachment_kind};
use auris_i18n::{Key, Language};
use auris_session::AgentPreferences;
use std::path::PathBuf;

/// Match the worker's first failure without exposing a private staging directory.
pub(crate) fn validate(
    prefs: &AgentPreferences,
    paths: &[PathBuf],
    lang: Language,
) -> Result<(), String> {
    if paths.len() > auris_agent::ATTACHMENT_COUNT_LIMIT {
        return Err(Key::AgentAttachmentLimit.get(lang).into());
    }
    for path in paths {
        auris_agent::validate_attachments(prefs, std::slice::from_ref(path)).map_err(|error| {
            match attachment_kind(path) {
                Some(AttachmentKind::Audio) => {
                    Key::AgentAttachmentAudioUnsupported.get(lang).into()
                }
                Some(AttachmentKind::Image) if prefs.backend == "antigravity" => {
                    Key::AgentAttachmentImageUnsupported.get(lang).into()
                }
                None => Key::AgentAttachmentUnsupported.get(lang).replace(
                    "{name}",
                    &path.file_name().unwrap_or_default().to_string_lossy(),
                ),
                _ => error,
            }
        })?;
    }
    Ok(())
}

/// Reserve song slots for earlier queued briefs. Ordinary files have a separate limit.
pub(crate) fn song_capacity<'a>(
    captured: usize,
    waiting: impl IntoIterator<Item = &'a PathBuf>,
    draft: impl IntoIterator<Item = &'a PathBuf>,
    lang: Language,
) -> Result<(), String> {
    use auris_agent::workshop::{MAX_CONVERSATION_INPUTS, is_project_file};
    let requested = draft
        .into_iter()
        .filter(|file| is_project_file(file))
        .count();
    if requested == 0 {
        return Ok(());
    }
    let reserved = waiting
        .into_iter()
        .filter(|file| is_project_file(file))
        .count();
    if requested
        > MAX_CONVERSATION_INPUTS
            .saturating_sub(captured)
            .saturating_sub(reserved)
    {
        return Err(Key::WorkshopSongLimit
            .get(lang)
            .replace("{limit}", &MAX_CONVERSATION_INPUTS.to_string()));
    }
    Ok(())
}

/// Workshop projects are opened locally, outside the model attachment pipeline.
pub(crate) fn workshop(
    prefs: &AgentPreferences,
    paths: &[PathBuf],
    lang: Language,
) -> Result<(), String> {
    let references = paths
        .iter()
        .filter(|p| !auris_agent::workshop::is_project_file(p))
        .cloned()
        .collect::<Vec<_>>();
    validate(prefs, &references, lang)
}

/// Only show the relay upload notice on a connection explicitly configured as a relay.
pub(crate) fn audio_hint<'a>(
    prefs: &AgentPreferences,
    paths: impl IntoIterator<Item = &'a PathBuf>,
    relay: bool,
) -> Option<Key> {
    let audio = paths
        .into_iter()
        .find(|path| attachment_kind(path) == Some(AttachmentKind::Audio))?;
    if auris_agent::validate_attachments(prefs, std::slice::from_ref(audio)).is_err() {
        Some(Key::AgentAttachmentAudioUnsupported)
    } else if relay {
        Some(Key::AgentAttachmentAudioRelayHint)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workshop_song_capacity_counts_only_projects_and_keeps_text_available() {
        let max = auris_agent::workshop::MAX_CONVERSATION_INPUTS;
        let queue = [PathBuf::from("one.AURIS"), PathBuf::from("lyrics.txt")];
        let draft = [PathBuf::from("two.auris"), PathBuf::from("beat.mid")];
        for lang in [Language::English, Language::Japanese] {
            assert!(song_capacity(max - 2, &queue, &draft, lang).is_ok());
            let error = song_capacity(max - 1, &queue, &draft, lang).unwrap_err();
            assert!(error.contains(&max.to_string()) && !error.contains('{'));
            assert!(song_capacity(max, &queue, &draft[1..], lang).is_ok());
            assert!(song_capacity(max, &queue, [], lang).is_ok());
            assert!(song_capacity(max - 1, [], &draft, lang).is_ok());
        }
    }

    #[test]
    fn attachment_feedback_tracks_the_destination_and_keeps_projects_local() {
        let lang = Language::Japanese;
        let mut prefs = AgentPreferences {
            provider: "ollama".into(),
            ..Default::default()
        };
        let files = [
            PathBuf::from("private/song.auris"),
            PathBuf::from("voice.WAV"),
        ];
        assert!(workshop(&prefs, &files[..1], lang).is_ok());
        let error = validate(&prefs, &files, lang).unwrap_err();
        assert!(!error.contains("private") && error.contains("song.auris"));
        for provider in ["ollama", "chatgpt"] {
            prefs.provider = provider.into();
            assert_eq!(
                workshop(&prefs, &files, lang).unwrap_err(),
                Key::AgentAttachmentAudioUnsupported.get(lang)
            );
            assert!(matches!(
                audio_hint(&prefs, &files, false),
                Some(Key::AgentAttachmentAudioUnsupported)
            ));
        }
        prefs.provider = "openai".into();
        assert!(workshop(&prefs, &files, lang).is_ok());
        assert!(matches!(
            audio_hint(&prefs, &files, true),
            Some(Key::AgentAttachmentAudioRelayHint)
        ));
        assert!(audio_hint(&prefs, &[PathBuf::from("notes.mid")], true).is_none());
        prefs.backend = "antigravity".into();
        assert_eq!(
            validate(&prefs, &[PathBuf::from("photo.png")], lang).unwrap_err(),
            Key::AgentAttachmentImageUnsupported.get(lang)
        );
        assert_eq!(
            validate(
                &prefs,
                &vec![PathBuf::from("notes.mid"); auris_agent::ATTACHMENT_COUNT_LIMIT + 1],
                lang
            )
            .unwrap_err(),
            Key::AgentAttachmentLimit.get(lang)
        );
    }
}
