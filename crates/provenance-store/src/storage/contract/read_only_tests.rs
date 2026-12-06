//! The read cases of the contract on the read-only adapter over the memory
//! adapter, and its refusal of each write set.
//!
//! No Rule binds these tests: they are an implementation aid for the
//! read-only adapter over a memory adapter with a made-up refusal. The
//! tests of the commands on a copy are the evidence of the refusal of a copy.

use super::*;
use crate::storage::memory::MemoryStateStorage;
use crate::storage::read_only::ReadOnlyStorage;

#[derive(Default)]
struct ReadOnly {
    entries: BTreeMap<StateKey, Vec<u8>>,
}

impl ReadOnly {
    fn storage(&self) -> ReadOnlyStorage {
        let inner = Arc::new(MemoryStateStorage::new(self.entries.clone()));
        ReadOnlyStorage::new(inner, || anyhow::anyhow!("this copy refuses writes"))
    }
}

impl Harness for ReadOnly {
    fn seed(&mut self, entries: &[(&str, &[u8])]) {
        self.entries.extend(expected(entries));
    }

    fn with_storage<R>(&self, call: impl FnOnce(&dyn StateStorage) -> R) -> R {
        call(&self.storage())
    }

    fn break_key(&mut self, _key: &str) {
        unreachable!("the read cases break no key")
    }

    fn repair_key(&mut self, _key: &str) {
        unreachable!("the read cases break no key")
    }
}

#[test]
fn the_read_only_adapter_reads_as_the_adapter_below_it() {
    view_returns_every_key_with_its_bytes(ReadOnly::default());
    empty_state_reads_as_an_empty_view(&ReadOnly::default());
    revision_follows_every_key_and_byte(ReadOnly::default());
}

#[test]
fn the_read_only_adapter_refuses_each_set_and_lands_no_key() {
    let mut harness = ReadOnly::default();
    harness.seed(SHARDS);
    let storage = harness.storage();
    let sets = [
        WriteSet::new(Atomicity::WholeSet).put(key(A), b"a".to_vec()),
        WriteSet::new(Atomicity::PerKey).delete(key("manifest.json")),
        WriteSet::new(Atomicity::PerKey),
    ];
    for set in sets {
        let refused = storage.publish(set).unwrap_err();
        assert!(
            matches!(&refused, PublishFailure::Refused(error) if error.to_string() == "this copy refuses writes"),
            "{refused:?}"
        );
        assert_eq!(storage.read_view().unwrap().entries(), &expected(SHARDS));
    }
}
