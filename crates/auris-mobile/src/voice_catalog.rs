//! Explicitly fetched singer catalogs shared by tracks in the open project.
use auris_session::{ShelfVoice, VoicevoxCatalog, VoicevoxConnection, prelude::Session};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) type Catalogs = HashMap<PathBuf, (Arc<VoicevoxConnection>, VoicevoxCatalog)>;

// Connection files can be replaced under the same name. A track's speaker
// may differ, but the service and its synthesis clock must still match.
fn current<'a>(
    session: &Session,
    catalogs: &'a Catalogs,
    path: &Path,
) -> Option<&'a VoicevoxCatalog> {
    let (snapshot, catalog) = catalogs.get(path)?;
    let live = session.voicevox_connection_at(path, None).ok()?;
    (snapshot.url == live.url
        && snapshot.sample_rate == live.sample_rate
        && snapshot.frame_rate == live.frame_rate)
        .then_some(catalog)
}

pub(super) fn rows(
    session: &Session,
    catalogs: &Catalogs,
    installed: &[(String, PathBuf)],
) -> Vec<ShelfVoice> {
    auris_session::library::voice_shelf(installed, |path| current(session, catalogs, path))
}

/// Only a deliberate selection may append a previously unknown pair to the file.
pub(super) fn select(
    session: &mut Session,
    catalogs: &Catalogs,
    voice: &ShelfVoice,
) -> Result<Option<String>, auris_session::SessionError> {
    let Some(style) = &voice.style else {
        return Ok(None);
    };
    if style.saved {
        return Ok(Some(style.choice.name.clone()));
    }
    let Some(catalog) = current(session, catalogs, &voice.path) else {
        return Ok(None);
    };
    session
        .save_voicevox_shelf_style(
            &voice.path,
            catalog,
            style.choice.query_style_id,
            style.choice.decode_style_id,
        )
        .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::{VoicevoxStyle, prelude::SessionOptions};

    #[test]
    fn only_selecting_a_live_style_extends_the_matching_connection() {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.voicevox.json");
        let file = r#"{"format_version":1,"name":"A QA recovery","url":"http://127.0.0.1:54729","sample_rate":24000,"frame_rate":93.75,"styles":[{"name":"QA Singer / Warm","query_style_id":6000,"decode_style_id":3001}]}"#;
        std::fs::write(&path, file).unwrap();
        let installed = vec![("Test".to_string(), path.clone())];
        let connection = session.voicevox_connection_at(&path, None).unwrap();
        let style = |id, name: &str| VoicevoxStyle {
            id,
            name: name.into(),
            singer: "QA Singer".into(),
        };
        let catalog = VoicevoxCatalog {
            version: "test".into(),
            query: vec![style(6000, "Teacher")],
            decode: vec![style(3001, "Warm"), style(3003, "Clear")],
        };
        let cache = Catalogs::from([(path.clone(), (Arc::new(connection), catalog))]);
        let shelf = rows(&session, &cache, &installed);
        assert_eq!(shelf.len(), 2);
        let live = shelf
            .iter()
            .find(|v| !v.style.as_ref().unwrap().saved)
            .unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), file);
        let replacement = file.replace("54729", "54730");
        std::fs::write(&path, &replacement).unwrap();
        assert_eq!(rows(&session, &cache, &installed).len(), 1);
        assert_eq!(select(&mut session, &cache, live).unwrap(), None);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), replacement);
        std::fs::write(&path, file).unwrap();
        let name = select(&mut session, &cache, live).unwrap().unwrap();
        assert!(name.contains("Clear"));
        assert_eq!(select(&mut session, &cache, live).unwrap(), Some(name));
        let offline = rows(&session, &Catalogs::new(), &installed);
        assert_eq!(offline.len(), 2);
        assert!(offline.iter().all(|row| row.style.as_ref().unwrap().saved));
    }
}
