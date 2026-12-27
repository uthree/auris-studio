//! Labels passed to native Android dialogs, separate from their unmodified user content.
use auris_i18n::{Key, Language};

/// A prompt translated against the same selection for every supported locale.
#[derive(Clone)]
pub(super) struct DialogTitle(pub(super) String);

impl DialogTitle {
    pub(super) fn new(render: impl Fn(Language) -> String) -> Self {
        let labels: serde_json::Map<_, _> = Language::ALL
            .into_iter()
            .map(|lang| {
                (
                    lang.code().to_owned(),
                    serde_json::Value::from(render(lang)),
                )
            })
            .collect();
        Self(
            serde_json::json!({"labels": labels, "fallback": Language::default().code()})
                .to_string(),
        )
    }
}

impl From<Key> for DialogTitle {
    fn from(key: Key) -> Self {
        Self::new(|lang| key.get(lang).to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_actions_can_switch_languages_after_presentation() {
        for key in [
            Key::AgentSelectText,
            Key::AgentOpenLink,
            Key::Close,
            Key::CopiedToClipboard,
            Key::AgentActionFailed,
        ] {
            let data: serde_json::Value = serde_json::from_str(&DialogTitle::from(key).0).unwrap();
            assert_eq!(data["fallback"], Language::default().code());
            for lang in Language::ALL {
                assert_eq!(data["labels"][lang.code()], key.get(lang));
            }
            assert_ne!(data["labels"]["en"], data["labels"]["ja"]);
        }
    }

    #[test]
    fn translated_prompts_keep_quotes_and_line_breaks() {
        let prompt = DialogTitle::new(|lang| format!("{}\n\"A & B\"", Key::Close.get(lang)));
        let data: serde_json::Value = serde_json::from_str(&prompt.0).unwrap();
        assert_eq!(data["labels"]["ja"], "閉じる\n\"A & B\"");
    }
}
