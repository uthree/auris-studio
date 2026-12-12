//! Workshop references are authorized for the current composer only.
use auris_session::workshop::Store;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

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
