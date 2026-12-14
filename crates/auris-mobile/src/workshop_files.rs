//! Workshop references are authorized for the current composer only.
use auris_session::workshop::Store;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use auris_session::{AgentPreferences, workshop::Document};

#[derive(Clone, Eq, PartialEq)]
pub(super) struct Destination {
    pub(super) provider: String,
    pub(super) url: String,
    pub(super) model: String,
}
impl From<&AgentPreferences> for Destination {
    fn from(p: &AgentPreferences) -> Self {
        Self {
            provider: p.provider.clone(),
            url: p.url.clone(),
            model: p.model.clone(),
        }
    }
}

// Grants deliberately expire at process exit, including for restored conversations.
#[derive(Default)]
pub(super) struct HistoryAccess(std::collections::HashMap<String, Destination>);
impl HistoryAccess {
    pub(super) fn authorized(&self, thread: &str, target: &Destination) -> bool {
        self.0.get(thread) == Some(target)
    }
    pub(super) fn confirm(&self, doc: &Document, target: &Destination) -> bool {
        (!doc.messages.is_empty()
            || !doc.rounds.is_empty()
            || doc.selected.is_some()
            || !doc.digest.is_empty())
            && !self.authorized(&doc.thread_id, target)
    }
    pub(super) fn dispatched(&mut self, thread: String, target: Destination) {
        self.0.insert(thread, target);
    }
}

#[test]
fn history_access_tracks_only_the_last_dispatch_per_thread() {
    let mut access = HistoryAccess::default();
    let mut doc = Document::default();
    let target = Destination {
        provider: "ollama".into(),
        url: "http://localhost".into(),
        model: "one".into(),
    };
    assert!(!access.confirm(&doc, &target));
    doc.digest = "prior messages".into();
    assert!(access.confirm(&doc, &target));
    access.dispatched(doc.thread_id.clone(), target.clone());
    for other in [
        Destination {
            provider: "relay".into(),
            ..target.clone()
        },
        Destination {
            model: "two".into(),
            ..target.clone()
        },
        Destination {
            url: "https://example.org".into(),
            ..target.clone()
        },
    ] {
        assert!(access.confirm(&doc, &other));
        // Cancelling leaves the previous grant intact.
        assert!(!access.confirm(&doc, &target));
    }
    assert!(HistoryAccess::default().confirm(&doc, &target));
    doc.thread_id = "other".into();
    assert!(access.confirm(&doc, &target));
}

#[derive(Default)]
pub(super) struct Approvals(HashSet<(String, PathBuf)>);

impl Approvals {
    pub(super) fn allow(&mut self, thread: &str, file: &Path) {
        self.0.insert((thread.into(), file.into()));
    }
    pub(super) fn forget(&mut self, thread: &str, file: &Path) {
        self.0.remove(&(thread.into(), file.into()));
    }
    pub(super) fn includes(&self, thread: &str, file: &Path) -> bool {
        self.0.contains(&(thread.into(), file.into()))
    }
    pub(super) fn check<'a>(
        &self,
        store: &Store,
        thread: &str,
        files: &'a [PathBuf],
    ) -> Result<(), &'a Path> {
        for file in files {
            if !self.includes(thread, file)
                || store
                    .owned_attachments(std::slice::from_ref(file))
                    .is_empty()
            {
                return Err(file);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restored_and_foreign_references_cannot_be_sent_implicitly() {
        let root = tempfile::tempdir().unwrap();
        let library = Store::new(root.path().into());
        let store = library.active_thread().unwrap();
        let foreign = library.create_thread().unwrap();
        let path = root.path().join("lyrics.txt");
        std::fs::write(&path, "original").unwrap();
        let files = store
            .capture_attachments(std::slice::from_ref(&path))
            .unwrap();
        let id = store.load().unwrap().thread_id;
        let mut draft = store.load().unwrap();
        draft.draft_attachments = files.clone();
        store.save(&draft).unwrap();
        let restored = store.load().unwrap().draft_attachments;
        std::fs::write(&path, "changed").unwrap();
        assert_eq!(std::fs::read_to_string(&restored[0]).unwrap(), "original");
        let mut approvals = Approvals::default();
        assert!(approvals.check(&store, &id, &restored).is_err());
        approvals.allow(&id, &restored[0]);
        assert!(approvals.check(&store, &id, &restored).is_ok());
        assert!(approvals.check(&foreign, &id, &restored).is_err());
        assert!(approvals.check(&store, "other", &restored).is_err());
        approvals.allow(&id, &path);
        assert!(approvals.check(&store, &id, &[path]).is_err());
        approvals.forget(&id, &restored[0]);
        assert!(approvals.check(&store, &id, &restored).is_err());
    }
}
