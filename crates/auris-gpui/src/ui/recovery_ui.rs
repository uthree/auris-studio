//! Recovery dialog text shared by the desktop and Android frontends.

use std::path::Path;

use auris_i18n::{Key, Language, messages};
use auris_session::RecoverySnapshot;

pub(super) fn name(snapshot: &RecoverySnapshot, language: Language) -> String {
    snapshot
        .project_name()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| Key::RecoveryUntitled.get(language))
        .to_owned()
}

pub(super) fn body(source: Option<&Path>, language: Language) -> String {
    source.map_or_else(
        || Key::RecoveryUnsavedBody.get(language).to_owned(),
        |source| messages::recovery_from(language, source.display().to_string()),
    )
}
