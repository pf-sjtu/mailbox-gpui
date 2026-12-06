use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

const BASE: &str = "fixture/credential";

#[derive(Default)]
struct MemoryKeyring {
    records: RefCell<HashMap<String, String>>,
    fail_write: Cell<Option<&'static str>>,
    fail_remove: Cell<Option<&'static str>>,
}

impl RawCredentials for MemoryKeyring {
    fn read(&self, name: &str) -> Result<Option<String>, Error> {
        Ok(self.records.borrow().get(name).cloned())
    }

    fn write(&self, name: &str, value: &str) -> Result<(), Error> {
        if self.fail_write.get() == Some(name) {
            return Err(Error::System("fixture write failure".into()));
        }
        self.records.borrow_mut().insert(name.into(), value.into());
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<bool, Error> {
        if self.fail_remove.get() == Some(name) {
            return Err(Error::System("fixture removal failure".into()));
        }
        Ok(self.records.borrow_mut().remove(name).is_some())
    }
}

#[test]
fn failed_inline_replacement_keeps_previous_value() {
    let store = MemoryKeyring::default();
    store.write(BASE, "old").unwrap();
    store.fail_write.set(Some(BASE));

    assert!(replace(&store, BASE, "new").is_err());
    assert_eq!(read(&store, BASE).unwrap().as_deref(), Some("old"));
}

#[test]
fn failed_migration_keeps_legacy_data_and_can_retry() {
    for failure in ["fixture/credential/chunks", "fixture/credential/a/c1", BASE] {
        let store = MemoryKeyring::default();
        store.write(BASE, "mailbox-chunked:v1:2").unwrap();
        store.write("fixture/credential/c0", "original ").unwrap();
        store.write("fixture/credential/c1", "legacy").unwrap();
        let next = "新💌".repeat(850);
        store.fail_write.set(Some(failure));

        assert!(replace(&store, BASE, &next).is_err());
        assert_eq!(
            read(&store, BASE).unwrap().as_deref(),
            Some("original legacy")
        );
        store.fail_write.set(None);
        replace(&store, BASE, &next).unwrap();
        assert_eq!(read(&store, BASE).unwrap().as_deref(), Some(next.as_str()));
        assert!(store.read("fixture/credential/c0").unwrap().is_none());
    }
}

#[test]
fn interrupted_alternating_write_retains_active_generation() {
    let store = MemoryKeyring::default();
    let previous = "甲".repeat(1500);
    replace(&store, BASE, &previous).unwrap();
    store.fail_write.set(Some(BASE));
    assert!(replace(&store, BASE, &"中断".repeat(1800)).is_err());
    assert_eq!(
        read(&store, BASE).unwrap().as_deref(),
        Some(previous.as_str())
    );
    assert_eq!(
        store.read("fixture/credential/chunks").unwrap().as_deref(),
        Some("0:2:3")
    );

    let next = "乙".repeat(1600);
    store.fail_write.set(None);
    replace(&store, BASE, &next).unwrap();
    assert_eq!(read(&store, BASE).unwrap().as_deref(), Some(next.as_str()));
    assert!(store.read("fixture/credential/a/c0").unwrap().is_none());
    assert!(store.read("fixture/credential/b/c2").unwrap().is_none());
    assert_eq!(
        store.read("fixture/credential/chunks").unwrap().as_deref(),
        Some("0:0:2")
    );
}

#[test]
fn failed_postcommit_cleanup_does_not_invalidate_success() {
    let store = MemoryKeyring::default();
    replace(&store, BASE, &"旧".repeat(1500)).unwrap();
    store.fail_remove.set(Some("fixture/credential/a/c0"));
    replace(&store, BASE, "new").unwrap();
    assert_eq!(read(&store, BASE).unwrap().as_deref(), Some("new"));
    assert_eq!(
        store.read("fixture/credential/chunks").unwrap().as_deref(),
        Some("0:2:0")
    );
    store.fail_remove.set(None);
    replace(&store, BASE, "updated").unwrap();
    assert_eq!(store.records.borrow().len(), 1);
    assert_eq!(read(&store, BASE).unwrap().as_deref(), Some("updated"));
}

#[test]
fn failed_delete_keeps_cleanup_info_after_root_is_removed() {
    let store = MemoryKeyring::default();
    replace(&store, BASE, &"旧".repeat(1500)).unwrap();
    store
        .write("fixture/credential/c63", "unindexed legacy orphan")
        .unwrap();
    store.fail_remove.set(Some("fixture/credential/a/c1"));
    assert!(delete(&store, BASE).is_err());
    assert!(read(&store, BASE).unwrap().is_none());
    assert!(store.read("fixture/credential/chunks").unwrap().is_some());
    store.fail_remove.set(None);
    assert!(delete(&store, BASE).unwrap());
    assert!(store.records.borrow().is_empty());
    assert!(!delete(&store, BASE).unwrap());
}

#[test]
fn reserved_prefix_is_escaped_and_corrupt_metadata_does_not_return_a_secret() {
    let store = MemoryKeyring::default();
    for legacy_literal in ["mailbox-chunked:private-value", "mailbox-chunked:v1:0"] {
        store.write(BASE, legacy_literal).unwrap();
        assert_eq!(read(&store, BASE).unwrap().as_deref(), Some(legacy_literal));
        replace(&store, BASE, "new").unwrap();
    }
    let literal = "mailbox-chunked:v1:2";
    replace(&store, BASE, literal).unwrap();
    assert_eq!(read(&store, BASE).unwrap().as_deref(), Some(literal));
    assert!(matches!(
        replace(&store, BASE, &"x".repeat(MAX_UTF16_UNITS * MAX_CHUNKS + 1)),
        Err(Error::InvalidChunks)
    ));
    assert_eq!(read(&store, BASE).unwrap().as_deref(), Some(literal));
    store.write(BASE, "mailbox-chunked:v2:a:0").unwrap();
    assert!(matches!(read(&store, BASE), Err(Error::InvalidChunks)));
    assert!(delete(&store, BASE).unwrap());
    assert!(store.records.borrow().is_empty());
}
