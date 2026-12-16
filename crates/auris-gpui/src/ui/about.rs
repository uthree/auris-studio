//! Product and audio details shown by both GPUI frontends.
use auris_i18n::{Language, messages};
use auris_session::Session;
use std::path::Path;

/// Android may have a storage directory but no open document after a startup failure.
pub(super) fn lines(
    language: Language,
    session: Option<&Session>,
    directory: Option<&Path>,
) -> Vec<String> {
    let mut lines = vec![format!("Auris Studio {}", env!("CARGO_PKG_VERSION"))];
    if let Some(session) = session {
        let status = session.audio_status();
        lines.push(messages::audio_status(
            language,
            &status.device,
            status.sample_rate,
            status.channels,
        ));
    }
    if let Some(path) = directory {
        lines.push(path.display().to_string());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn about_reports_the_running_build_even_without_a_project() {
        let name = format!("Auris Studio {}", env!("CARGO_PKG_VERSION"));
        assert_eq!(lines(Language::English, None, None), vec![name.clone()]);
        let session = Session::new(auris_session::SessionOptions::headless()).unwrap();
        let details = lines(
            Language::English,
            Some(&session),
            Some(Path::new("settings")),
        );
        assert_eq!(details[0], name);
        assert!(details[1].contains("48000 Hz"));
        assert_eq!(details[2], "settings");
    }
}
