//! The derived device catalogue is separate from connections edited by the user.
use super::*;
use serde_json::json;

/// Reserved file in the device voice shelf. Its display name differs from its
/// filename so editing the normal CORE connection cannot replace this index.
pub const CORE_CONNECTION: &str = "VOICEVOX CORE (Auto).voicevox.json";
const LOCAL: &str = "voicevox://local";
const NAME: &str = "VOICEVOX CORE · automatic";

fn publish(folder: &Path, catalog: Option<&VoicevoxCatalog>) -> Result<(), VoiceSetupError> {
    let path = folder.join(CORE_CONNECTION);
    let previous = match read_voice_config(&path) {
        Ok(bytes) => {
            let value: serde_json::Value = serde_json::from_slice(&bytes)
                .map_err(|e| VoiceSetupError::Invalid(e.to_string()))?;
            if value["name"] != NAME || value["url"] != LOCAL {
                return Err(VoiceSetupError::Invalid(
                    "The automatic CORE connection filename is already in use".into(),
                ));
            }
            Some(bytes)
        }
        Err(VoiceSetupError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let Some(catalog) = catalog else {
        if previous.is_some() {
            std::fs::remove_file(path)?;
        }
        return Ok(());
    };
    let (query, preferred) = catalog
        .initial_style_pair()
        .ok_or_else(|| VoiceSetupError::Invalid("No singing styles installed".into()))?;
    let mut styles = catalog.choices_for(query.id, &[]);
    styles.sort_by_key(|s| s.decode_style_id != preferred.id);
    validate_voicevox_styles(&styles)?;
    let defaults = VoicevoxSetup::default();
    let bytes = serde_json::to_vec_pretty(&json!({"format_version":1,"name":NAME,"url":LOCAL,
        "sample_rate":defaults.sample_rate,"frame_rate":defaults.frame_rate,"styles":styles}))
    .map_err(|e| VoiceSetupError::Encode(e.to_string()))?;
    if previous.as_ref() == Some(&bytes) {
        return Ok(());
    }
    std::fs::create_dir_all(folder)?;
    replace_config_file(
        &path,
        &bytes,
        previous.as_deref(),
        "CORE library changed during registration",
    )
}

/// Publish every local singing style without selecting a voice on a track.
/// Call on a worker. The first lookup for an older installation can load CORE.
#[cfg(target_os = "android")]
pub fn sync_core_library(folder: &Path, refresh: bool) -> Result<(), String> {
    static SYNC: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = SYNC
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !voicevox_core_installed() || auris_singer::voicevox_core_missing_dictionary() {
        return publish(folder, None).map_err(|e| e.to_string());
    }
    if !refresh && folder.join(CORE_CONNECTION).is_file() {
        return Ok(());
    }
    let catalog = fetch_voicevox_catalog(LOCAL).map_err(|e| e.to_string())?;
    publish(folder, Some(&catalog)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_catalog_survives_repeated_migration_and_tracks_model_changes() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = dir.path().join("Voices");
        let manual = write_voicevox_connection_in(&VoicevoxSetup::default(), &shelf).unwrap();
        let original = std::fs::read(&manual).unwrap();
        let style = |id| VoicevoxStyle {
            id,
            singer: "Singer".into(),
            name: "Normal".into(),
        };
        let mut catalog = VoicevoxCatalog {
            version: "0.16.4".into(),
            query: vec![style(6000)],
            decode: vec![style(3000), style(3001)],
        };
        publish(&shelf, Some(&catalog)).unwrap();
        publish(&shelf, Some(&catalog)).unwrap();
        let path = shelf.join(CORE_CONNECTION);
        let read =
            || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap();
        let data = read();
        assert_eq!(data["url"], LOCAL);
        assert_eq!(data["styles"].as_array().unwrap().len(), 2);
        assert_ne!(data["styles"][0]["name"], data["styles"][1]["name"]);
        assert_eq!(data["styles"][1]["query_style_id"], 6000);
        assert_eq!(
            crate::library::installed_voices_in(std::slice::from_ref(&shelf)).len(),
            2
        );
        catalog.decode.remove(0);
        publish(&shelf, Some(&catalog)).unwrap();
        assert_eq!(read()["styles"][0]["decode_style_id"], 3001);
        assert_eq!(read()["styles"].as_array().unwrap().len(), 1);
        publish(&shelf, None).unwrap();
        assert!(!path.exists());
        assert_eq!(std::fs::read(&manual).unwrap(), original);
        std::fs::copy(&manual, &path).unwrap();
        assert!(publish(&shelf, Some(&catalog)).is_err());
        assert!(publish(&shelf, None).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}
