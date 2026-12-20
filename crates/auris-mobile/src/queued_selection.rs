//! Selection attachments belong to one queued request, independently of its text and files.
use auris_session::conversations::QueuedMessage;
use serde_json::Value;

#[derive(Default, serde::Deserialize, serde::Serialize)]
pub(super) struct Context {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) window: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) choice_question: Option<String>,
}

impl Context {
    pub(super) fn read(item: &QueuedMessage) -> Self {
        let mut context: Self = serde_json::from_str(&item.selection_context).unwrap_or_default();
        context.window = context.window.filter(Value::is_object);
        context
    }

    fn save(&self, item: &mut QueuedMessage) {
        item.selection_context = if self.window.is_none() && self.choice_question.is_none() {
            String::new()
        } else {
            serde_json::to_string(self).expect("selection contains only JSON values")
        };
    }
}

pub(super) fn attach(item: &mut QueuedMessage, selection: Option<Value>) {
    let mut context = Context::read(item);
    context.window = selection.filter(Value::is_object);
    context.save(item);
}

pub(super) fn edit(item: &mut QueuedMessage, text: String) {
    if item.text != text {
        item.text = text;
        // A rewritten answer no longer necessarily answers the original choice card.
        let mut context = Context::read(item);
        context.choice_question = None;
        context.save(item);
    }
}

/// A file-only request must keep a reference until the user supplies text.
pub(super) fn can_detach(text: &str, count: usize) -> bool {
    count > 1 || (count == 1 && !text.trim().is_empty())
}

/// Drop one reference, leaving captured data intact for other messages.
pub(super) fn detach(text: &str, files: &mut Vec<std::path::PathBuf>, slot: usize) -> bool {
    if slot >= files.len() || !can_detach(text, files.len()) {
        return false;
    }
    files.remove(slot);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn selection_survives_text_edits_and_roundtrip_and_can_be_replaced_or_detached() {
        let mut item = QueuedMessage {
            text: "Original".into(),
            attachments: vec!["reference.mid".into()],
            ..Default::default()
        };
        let first = json!({"selected_clip_id": 9, "selected_note_indices":[2, 5]});
        attach(&mut item, Some(first.clone()));
        edit(&mut item, "Shorten these notes".into());
        let mut restored: QueuedMessage =
            serde_json::from_str(&serde_json::to_string(&item).unwrap()).unwrap();
        assert_eq!(Context::read(&restored).window, Some(first));
        let next = json!({"selected_clip_id": 42, "selected_note_indices":[1]});
        attach(&mut restored, Some(next.clone()));
        assert_eq!(Context::read(&restored).window, Some(next));
        attach(&mut restored, None);
        assert!(restored.selection_context.is_empty());
        assert_eq!(restored.attachments, item.attachments);
        assert_eq!(restored.text, "Shorten these notes");
    }

    #[test]
    fn queued_reference_removal_preserves_metadata_and_never_empties_a_request() {
        let mut item = QueuedMessage {
            text: "  ".into(),
            attachments: vec!["keep.mid".into(), "voice.wav".into(), "keep.mid".into()],
            selection_context: json!({"window":{"selected_clip_id":8},"choice_question":"Which?"})
                .to_string(),
        };
        let context = item.selection_context.clone();
        assert!(detach(&item.text, &mut item.attachments, 1));
        assert_eq!(item.attachments[0], item.attachments[1]);
        assert!(!detach(&item.text, &mut item.attachments, 2));
        assert!(detach(&item.text, &mut item.attachments, 0));
        assert!(!detach(&item.text, &mut item.attachments, 0));
        let mut restored: QueuedMessage =
            serde_json::from_str(&serde_json::to_string(&item).unwrap()).unwrap();
        assert_eq!(restored.selection_context, context);
        assert_eq!(restored.attachments, [std::path::PathBuf::from("keep.mid")]);
        restored.text = "Use the selection".into();
        assert!(detach(&restored.text, &mut restored.attachments, 0));
        assert!(restored.attachments.is_empty());
        assert!(!detach(&restored.text, &mut restored.attachments, 0));
    }

    #[test]
    fn removing_selection_preserves_choice_until_the_answer_changes() {
        let mut item = QueuedMessage {
            text: "A".into(),
            selection_context: json!({"choice_question":"A or B?"}).to_string(),
            ..Default::default()
        };
        attach(&mut item, Some(json!({"selected_clip_id": 8})));
        attach(&mut item, None);
        assert_eq!(
            Context::read(&item).choice_question.as_deref(),
            Some("A or B?")
        );
        edit(&mut item, "new request".into());
        assert!(item.selection_context.is_empty());
    }
}
