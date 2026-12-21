//! Translate Android document provider replies before updating any editor UI.
use std::path::{Component, Path, PathBuf};

// SketchActivity sends an operation code and optional provider detail.
// Only split once: the provider may include a URI or its own error code.
pub(super) fn picker_error(raw: String, language: auris_i18n::Language) -> String {
    use auris_i18n::Key;
    let (code, detail) = raw.split_once(':').unwrap_or((&raw, ""));
    let message = match code {
        "View" => Key::MobilePickerView,
        "Pack" => Key::MobilePickerPack,
        "Unpack" => Key::MobilePickerUnpack,
        "Share" => Key::MobilePickerShare,
        "Busy" => Key::MobilePickerBusy,
        "OpenFile" => Key::MobilePickerOpenFile,
        "OpenFolder" => Key::MobilePickerOpenFolder,
        "Samples" => Key::MobilePickerSamples,
        "ExportFile" => Key::MobilePickerExportFile,
        "ImportFile" => Key::MobilePickerImportFile,
        "Dictionary" => Key::MobilePickerDictionary,
        "Audio" => Key::MobilePickerAudio,
        "ExportProject" => Key::MobilePickerExportProject,
        "Voice" => Key::MobilePickerVoice,
        "ImportProject" => Key::MobilePickerImportProject,
        _ => return raw,
    }
    .get(language);
    let mut result = message.to_owned();
    let incomplete = detail.strip_prefix("Incomplete:");
    let detail = incomplete.unwrap_or(detail);
    let (reason, value) = detail.split_once(':').unwrap_or((detail, ""));
    let key = match reason {
        "ArchivePath" => Some(Key::MobileTransferArchivePath),
        "ArchiveEntry" => Some(Key::MobileTransferArchiveEntry),
        "ArchiveFormat" => Some(Key::MobileTransferArchiveFormat),
        "DocumentUri" => Some(Key::MobileTransferDocumentUri),
        "SampleLimit" => Some(Key::MobileTransferSampleLimit),
        "SampleUri" => Some(Key::MobileTransferSampleUri),
        "Destination" => Some(Key::MobileTransferDestination),
        "FileName" => Some(Key::MobileTransferFileName),
        "SoundFont" => Some(Key::MobileTransferSoundFont),
        "Types" => Some(Key::MobileTransferTypes),
        "Source" => Some(Key::MobileTransferSource),
        "Size" => Some(Key::MobileTransferSize),
        "CreateFolder" => Some(Key::MobileTransferCreateFolder),
        "VoiceName" => Some(Key::MobileTransferVoiceName),
        "ProjectFolder" => Some(Key::MobileTransferProjectFolder),
        "Unavailable" => Some(Key::MobileTransferUnavailable),
        "ChildName" => Some(Key::MobileTransferChildName),
        "Read" => Some(Key::MobileTransferRead),
        "DictionarySize" => Some(Key::MobileTransferDictionarySize),
        "Depth" => Some(Key::MobileTransferDepth),
        "Rename" => Some(Key::MobileTransferRename),
        "Write" => Some(Key::MobileTransferWrite),
        "ExportName" => Some(Key::MobileTransferExportName),
        _ => None,
    };
    let text = match key {
        Some(key) => key.get(language).replace("{value}", value),
        None if reason == "Provider" => value.to_owned(),
        None if detail == "null" => String::new(),
        None => detail.to_owned(),
    };
    if !text.is_empty() {
        result.push('\n');
        result.push_str(&text);
    }
    if incomplete.is_some() {
        result.push('\n');
        result.push_str(Key::MobileTransferIncomplete.get(language));
    }
    result
}

#[test]
fn archive_errors_keep_the_entry_name_and_distinguish_invalid_paths() {
    use auris_i18n::Language::{English, Japanese};
    assert!(
        picker_error("Unpack:ArchiveEntry:Audio/歌.wav".into(), Japanese)
            .ends_with("ZIP内の「Audio/歌.wav」が破損しています。")
    );
    assert!(
        picker_error("Unpack:ArchivePath".into(), English)
            .ends_with("The ZIP contains an invalid path.")
    );
    assert!(
        picker_error("Unpack:ArchiveFormat".into(), Japanese)
            .ends_with("ZIPが破損しているか、未対応の形式です。")
    );
}

#[test]
fn validation_and_cleanup_are_localized_without_parsing_provider_text() {
    use auris_i18n::Language::{English, Japanese};
    assert!(
        picker_error("View:Types:auris, zip".into(), Japanese)
            .ends_with("形式のファイルを選択してください：auris, zip")
    );
    assert!(
        picker_error("ImportFile:Size:12".into(), Japanese).ends_with("上限の12 MiBを超えています")
    );
    assert!(
        picker_error("Samples:SampleLimit:8".into(), English).ends_with("Choose at most 8 samples")
    );
    assert!(picker_error("Audio:Write:a:b.wav".into(), Japanese).contains("「a:b.wav」"));
    assert!(
        picker_error("ExportFile:Incomplete:Provider:Size:12".into(), Japanese)
            .ends_with("Size:12\n書き出し途中のファイルまたはフォルダーを削除できませんでした。")
    );
}

#[test]
fn picker_failures_preserve_provider_context_and_cancellation() {
    use auris_i18n::Language::{English, Japanese};
    assert_eq!(picker_error(String::new(), Japanese), "");
    assert_eq!(
        picker_error("ExportFile:disk: full".into(), Japanese),
        "ファイルを書き出せませんでした
disk: full"
    );
    assert_eq!(
        picker_error("Samples:null".into(), English),
        "Could not import samples"
    );
    assert_eq!(
        picker_error("Busy".into(), Japanese),
        "ファイル選択画面がすでに開いています"
    );
    assert_eq!(
        picker_error("unknown: detail".into(), Japanese),
        "unknown: detail"
    );
}

pub(super) fn resolve(
    location: &Path,
    suggested_name: Option<&str>,
    name: String,
    error: String,
) -> Result<Option<PathBuf>, String> {
    if !error.is_empty() {
        return Err(error);
    }
    if name.is_empty() {
        return Ok(None);
    }
    let mut parts = Path::new(&name).components();
    let basename = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    ) && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
        && !name.trim().is_empty();
    if let Some(suggested) = suggested_name {
        // A provider label is only for display. Never show the temporary staging filename.
        Ok(Some(PathBuf::from(if basename {
            &name
        } else {
            suggested
        })))
    } else if basename {
        Ok(Some(location.join(name)))
    } else {
        Err("Android returned an invalid file name".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_rename_cancel_and_failure_are_distinct() {
        let export = |name: &str, error: &str| {
            resolve(
                Path::new("cache/score.mid"),
                Some("Song.mid"),
                name.into(),
                error.into(),
            )
        };
        assert_eq!(
            export("Renamed.mid", "").unwrap(),
            Some("Renamed.mid".into())
        );
        assert_eq!(export("", "").unwrap(), None);
        assert_eq!(export("Renamed.mid", "disk full").unwrap_err(), "disk full");
        assert_eq!(export("", "write failed").unwrap_err(), "write failed");
        for label in ["../score.mid", "a\\b.mid", "bad\nname", ".", "  "] {
            assert_eq!(export(label, "").unwrap(), Some("Song.mid".into()));
            assert!(resolve(Path::new("cache"), None, label.into(), String::new()).is_err());
        }
        assert_eq!(
            resolve(Path::new("cache"), None, "take.mid".into(), String::new()).unwrap(),
            Some(Path::new("cache").join("take.mid"))
        );
    }
}
