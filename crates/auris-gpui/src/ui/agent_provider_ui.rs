//! Model discovery status shared by desktop and mobile settings.
use auris_i18n::{Key, Language};

pub(crate) fn connected(count: usize) -> Key {
    if count == 0 {
        Key::AgentProviderNoModels
    } else {
        Key::AgentProviderConnected
    }
}

pub(crate) fn model_count(count: usize, language: Language) -> String {
    Key::AgentProviderModelCount
        .get(language)
        .replace("{count}", &count.to_string())
}

#[test]
fn provider_discovery_distinguishes_empty_catalogs() {
    assert_eq!(connected(0), Key::AgentProviderNoModels);
    assert_eq!(connected(2), Key::AgentProviderConnected);
    assert_eq!(model_count(2, Language::Japanese), "2 モデル");
    assert_eq!(model_count(2, Language::English), "2 models");
}
