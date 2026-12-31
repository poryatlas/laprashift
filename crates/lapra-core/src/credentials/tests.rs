use super::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

#[derive(Default)]
struct MemoryStore {
    entries: RefCell<BTreeMap<(String, u64), String>>,
    fail_write: Cell<bool>,
    fail_remove: Cell<bool>,
}

impl CredentialStore for MemoryStore {
    fn read(&self, e: Entry<'_>) -> Result<String, StoreError> {
        self.entries
            .borrow()
            .get(&(e.address.into(), e.version))
            .cloned()
            .ok_or(StoreError::Missing)
    }
    fn write(&self, e: Entry<'_>, value: &str) -> Result<(), StoreError> {
        if self.fail_write.get() {
            return Err(StoreError::Unavailable);
        }
        self.entries
            .borrow_mut()
            .insert((e.address.into(), e.version), value.into());
        Ok(())
    }
    fn remove(&self, e: Entry<'_>) -> Result<(), StoreError> {
        if self.fail_remove.get() {
            return Err(StoreError::Unavailable);
        }
        self.entries
            .borrow_mut()
            .remove(&(e.address.into(), e.version))
            .map(|_| ())
            .ok_or(StoreError::Missing)
    }
}

const OLD: Entry<'static> = Entry {
    address: "https://fixture.invalid/v1",
    version: 2,
};
const NEW: Entry<'static> = Entry { version: 3, ..OLD };
const OTHER: Entry<'static> = Entry {
    address: "https://fixture.invalid/v2",
    ..OLD
};

fn fixture() -> MemoryStore {
    let store = MemoryStore::default();
    store.write(OLD, "old").unwrap();
    store.write(OTHER, "unrelated").unwrap();
    store
}

#[test]
fn rotation_keeps_both_versions_during_commit_and_does_not_cross_receivers() {
    let store = fixture();
    let result = NEW.replace(&store, Some(OLD.version), "new", || {
        assert_eq!(store.read(OLD).as_deref(), Ok("old"));
        assert_eq!(store.read(NEW).as_deref(), Ok("new"));
        Ok(())
    });
    assert_eq!(result, Ok(Cleanup::Complete));
    assert_eq!(store.read(NEW).as_deref(), Ok("new"));
    assert_eq!(store.read(OLD), Err(StoreError::Missing));
    assert_eq!(store.read(OTHER).as_deref(), Ok("unrelated"));
}

#[test]
fn failed_write_and_reused_versions_cannot_replace_the_live_entry() {
    let store = fixture();
    for version in [0, OLD.version, NEW.version] {
        assert_eq!(
            OLD.replace(&store, Some(version), "new", || panic!()),
            Err("invalid")
        );
    }
    store.fail_write.set(true);
    assert_eq!(
        NEW.replace(&store, Some(OLD.version), "new", || panic!()),
        Err("vault")
    );
    assert_eq!(store.read(OLD).as_deref(), Ok("old"));
    assert_eq!(store.read(NEW), Err(StoreError::Missing));
}

#[test]
fn failed_settings_write_rolls_back_only_the_new_entry_and_reports_failed_cleanup() {
    let store = fixture();
    for (failed, error) in [(false, "storage"), (true, "rollback_failed")] {
        store.fail_remove.set(failed);
        assert_eq!(
            NEW.replace(&store, Some(OLD.version), "new", || Err("storage")),
            Err(error)
        );
        assert_eq!(store.read(OLD).as_deref(), Ok("old"));
        assert_eq!(store.read(NEW).is_ok(), failed);
        assert_eq!(store.read(OTHER).as_deref(), Ok("unrelated"));
    }
}

#[test]
fn committed_change_warns_when_retired_version_cannot_be_removed() {
    let store = fixture();
    store.fail_remove.set(true);
    assert_eq!(
        NEW.replace(&store, Some(OLD.version), "new", || Ok(())),
        Ok(Cleanup::Failed)
    );
    assert_eq!(store.read(NEW).as_deref(), Ok("new"));
    assert_eq!(NEW.forget(&store, || Ok(())), Ok(Cleanup::Failed));
}

#[test]
fn forget_commits_first_and_already_missing_is_successful() {
    let store = fixture();
    assert_eq!(OLD.forget(&store, || Err("storage")), Err("storage"));
    assert_eq!(store.read(OLD).as_deref(), Ok("old"));
    assert_eq!(OLD.forget(&store, || Ok(())), Ok(Cleanup::Complete));
    assert_eq!(store.read(OLD), Err(StoreError::Missing));
    assert_eq!(OLD.forget(&store, || Ok(())), Ok(Cleanup::Complete));
    assert_eq!(store.read(OTHER).as_deref(), Ok("unrelated"));
}
