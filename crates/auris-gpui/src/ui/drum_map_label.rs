//! Source details for the saved drum map picker on desktop and Android.
use auris_i18n::{Language, audio};
use auris_session::{SavedDrumMap, Session};

pub(super) fn label(saved: &SavedDrumMap, session: &Session, lang: Language) -> String {
    let source = &saved.source;
    let name = &saved.name;
    let id = &source.instrument_id;
    if let Some(font) = &source.soundfont {
        let file = font.path.file_name().and_then(|s| s.to_str()).unwrap_or(id);
        return format!("{name} · {file} · {}:{}", font.bank, font.patch);
    }
    if let Some(file) = source
        .plugin_file
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
    {
        return format!("{name} · {file} · {id}");
    }
    let instrument = session
        .registry()
        .descriptor(id)
        .map_or(id.as_str(), |entry| audio::plugin_name(&entry.name, lang));
    format!("{name} · {instrument}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_named_maps_distinguish_presets_without_showing_directories() {
        let session = Session::new(auris_session::SessionOptions::headless()).unwrap();
        let mut saved = SavedDrumMap {
            name: "Drums".into(),
            source: auris_session::DrumMapSource {
                instrument_id: "auris.sampler".into(),
                plugin_file: None,
                soundfont: Some(auris_session::DrumMapSoundFont {
                    path: "private/Kit.sf2".into(),
                    byte_size: 1,
                    bank: 128,
                    patch: 0,
                }),
            },
            map: Default::default(),
        };
        assert_eq!(
            label(&saved, &session, Language::Japanese),
            "Drums · Kit.sf2 · 128:0"
        );
        saved.source.soundfont.as_mut().unwrap().patch = 8;
        assert_eq!(
            label(&saved, &session, Language::English),
            "Drums · Kit.sf2 · 128:8"
        );
    }
}
