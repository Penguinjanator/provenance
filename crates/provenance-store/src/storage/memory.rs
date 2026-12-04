//! The in-memory adapter: canonical state as a map of keys to bytes.
//!
//! A host that loads a project into memory, such as a Worker, gives the
//! adapter a persistence that keeps each write set. Tests use the adapter
//! with no persistence.
//!
//! One mutex serializes each call. A set with a persistence goes to the
//! persistence before the memory changes.

use super::{
    Atomicity, PublishFailure, SectionLock, StateKey, StatePersistence, StateStorage, StateView,
    StorageError, WriteSet,
};
use entries::Entries;
use provenance_macros::rule;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

mod entries;

/// Canonical state in memory. One mutex serializes every call. A set with no
/// failing key lands whole, which satisfies a per-key set too.
#[derive(Debug, Default)]
pub struct MemoryStateStorage {
    state: Mutex<State>,
    persistence: Option<Arc<dyn StatePersistence>>,
}

#[derive(Debug, Default)]
struct State {
    entries: Entries,
}

impl MemoryStateStorage {
    pub const fn new(entries: BTreeMap<StateKey, Vec<u8>>) -> Self {
        Self {
            state: Mutex::new(State {
                entries: Entries::new(entries),
            }),
            persistence: None,
        }
    }

    /// Canonical state loaded from `view`. Each publish gives its write set
    /// to `persistence` before the set changes the memory.
    pub fn loaded(view: StateView, persistence: Arc<dyn StatePersistence>) -> Self {
        Self {
            persistence: Some(persistence),
            ..Self::new(view.into_entries())
        }
    }

    /// Makes each later write of `key` fail in the stored keys, whichever
    /// set makes the write. The failure comes before the persistence sees
    /// the set.
    #[cfg(test)]
    pub(crate) fn fail_on(&self, key: StateKey) {
        self.state().entries.break_key(key);
    }

    /// Lets later writes of `key` land again.
    #[cfg(test)]
    pub(crate) fn repair(&self, key: &StateKey) {
        self.state().entries.repair_key(key);
    }

    /// Gives `writes` to the persistence, if there is one.
    fn persist(&self, writes: &WriteSet) -> Result<(), PublishFailure> {
        self.persistence
            .as_ref()
            .map_or(Ok(()), |persistence| persistence.persist(writes))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        // Every change replaces whole values, so a poisoned state is intact.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl StateStorage for MemoryStateStorage {
    fn read_view(&self) -> Result<StateView, StorageError> {
        Ok(StateView::new(self.state().entries.map().clone()))
    }

    /// A per-key set lands its keys in key order up to a failing key; a
    /// whole set lands on a copy that replaces the state only when every key
    /// landed. The persistence keeps the keys that land before any of them
    /// lands: the whole set, or the prefix of a per-key set up to a failing
    /// key. When it refuses them, no key changes. A set with no key, or a
    /// per-key set that fails at its first key, goes to no persistence.
    #[rule("rule_memory_storage_persists_each_publish")]
    fn publish(&self, writes: WriteSet) -> Result<(), PublishFailure> {
        writes.ensure_disjoint()?;
        let mut state = self.state();
        writes.ensure_base(state.entries.map())?;
        if writes.key_count() == 0 {
            return Ok(());
        }
        let mut landed = state.entries.clone();
        let mut changes: BTreeMap<&StateKey, Option<&Vec<u8>>> = BTreeMap::new();
        changes.extend(writes.deletes().iter().map(|key| (key, None)));
        changes.extend(writes.puts().iter().map(|(key, bytes)| (key, Some(bytes))));
        for (key, bytes) in changes {
            if let Err(error) = landed.write(key, bytes) {
                let prefix = prefix_before(&writes, key);
                if writes.atomicity() == Atomicity::WholeSet || prefix.key_count() == 0 {
                    return Err(PublishFailure::Refused(error));
                }
                self.persist(&prefix)?;
                state.entries = landed;
                return Err(PublishFailure::Started(error));
            }
        }
        self.persist(&writes)?;
        state.entries = landed;
        drop(state);
        Ok(())
    }
}

/// The section of a repository whose state is in memory: a lock in the
/// process. A clone shares the lock.
///
/// Shared holders read at the same time; an exclusive holder has no other
/// holder. A waiting exclusive acquire stops new shared holders, so a steady
/// stream of reads cannot hold off a write.
///
/// The lock that `default` makes waits until a held section is free. The
/// lock that [`MemorySectionLock::refusing`] makes never waits: an acquire
/// of a held section refuses at once, so no thread blocks.
#[derive(Clone, Debug, Default)]
pub struct MemorySectionLock {
    held: Arc<(Mutex<Holders>, Condvar)>,
    refuses: bool,
}

/// The holders of a memory section and the exclusive acquires that wait.
#[derive(Debug, Default)]
struct Holders {
    exclusive: bool,
    shared: usize,
    waiting: usize,
}

impl MemorySectionLock {
    /// A lock whose acquire of a held section refuses at once instead of
    /// waiting, for an embedder whose thread must not block.
    pub fn refusing() -> Self {
        Self {
            refuses: true,
            ..Self::default()
        }
    }

    /// Waits until `busy` is false, or refuses at once for a refusing lock,
    /// then records the new holder with `take`.
    fn enter(
        &self,
        exclusive: bool,
        busy: impl Fn(&Holders) -> bool,
        take: impl FnOnce(&mut Holders),
    ) -> anyhow::Result<Box<dyn Send>> {
        let (held, released) = &*self.held;
        let entry = held.lock().unwrap_or_else(PoisonError::into_inner);
        if self.refuses && busy(&entry) {
            drop(entry);
            return Err(crate::refusal::fault!(
                "the section is held, and this section lock refuses instead of waiting"
            ));
        }
        let mut holders = released
            .wait_while(waiting(entry, exclusive), |holders| busy(holders))
            .unwrap_or_else(PoisonError::into_inner);
        holders.waiting -= usize::from(exclusive);
        take(&mut holders);
        drop(holders);
        Ok(Box::new(MemorySection {
            held: Arc::clone(&self.held),
            exclusive,
        }))
    }
}

impl SectionLock for MemorySectionLock {
    fn acquire(&self) -> anyhow::Result<Box<dyn Send>> {
        self.enter(
            true,
            |holders| holders.exclusive || holders.shared > 0,
            |holders| holders.exclusive = true,
        )
    }

    fn acquire_shared(&self) -> anyhow::Result<Box<dyn Send>> {
        self.enter(
            false,
            |holders| holders.exclusive || holders.waiting > 0,
            |holders| holders.shared += 1,
        )
    }
}

/// `holders` with one more waiting exclusive acquire when `exclusive`.
fn waiting(
    mut holders: std::sync::MutexGuard<'_, Holders>,
    exclusive: bool,
) -> std::sync::MutexGuard<'_, Holders> {
    holders.waiting += usize::from(exclusive);
    holders
}

/// A held memory section. Released on drop.
struct MemorySection {
    held: Arc<(Mutex<Holders>, Condvar)>,
    exclusive: bool,
}

impl Drop for MemorySection {
    fn drop(&mut self) {
        let (held, released) = &*self.held;
        let mut holders = held.lock().unwrap_or_else(PoisonError::into_inner);
        if self.exclusive {
            holders.exclusive = false;
        } else {
            holders.shared -= 1;
        }
        drop(holders);
        released.notify_all();
    }
}

/// The keys of a per-key `writes` that land before `failing`, in key order.
fn prefix_before(writes: &WriteSet, failing: &StateKey) -> WriteSet {
    let mut prefix = WriteSet::new(Atomicity::PerKey);
    for key in writes.deletes().range(..failing) {
        prefix = prefix.delete(key.clone());
    }
    for (key, bytes) in writes.puts().range(..failing) {
        prefix = prefix.put(key.clone(), bytes.clone());
    }
    prefix
}

#[cfg(test)]
mod tests {
    use super::*;
    use provenance_macros::verifies;

    #[derive(Debug, Default)]
    struct Kept(Mutex<Vec<WriteSet>>);

    impl StatePersistence for Kept {
        fn persist(&self, writes: &WriteSet) -> Result<(), PublishFailure> {
            self.0.lock().unwrap().push(writes.clone());
            Ok(())
        }
    }

    fn key(key: &str) -> StateKey {
        StateKey::new(key).unwrap()
    }

    /// Memory that holds `old` at `b`, keeps each set in the returned
    /// persistence, and fails to land `b`.
    fn failing_on_b() -> (MemoryStateStorage, Arc<Kept>) {
        let kept = Arc::new(Kept::default());
        let view = StateView::new(BTreeMap::from([(key("b"), b"old".to_vec())]));
        let storage = MemoryStateStorage::loaded(view, kept.clone());
        storage.fail_on(key("b"));
        (storage, kept)
    }

    fn put_a_b_c(atomicity: Atomicity) -> WriteSet {
        WriteSet::new(atomicity)
            .put(key("a"), b"a".to_vec())
            .put(key("b"), b"b".to_vec())
            .put(key("c"), b"c".to_vec())
    }

    #[test]
    #[verifies("rule_memory_storage_persists_each_publish", examples)]
    fn a_refused_whole_set_reaches_no_persistence() {
        let (storage, kept) = failing_on_b();
        let before = storage.read_view().unwrap();
        let result = storage.publish(put_a_b_c(Atomicity::WholeSet));
        assert!(matches!(result, Err(PublishFailure::Refused(_))));
        assert!(kept.0.lock().unwrap().is_empty());
        assert_eq!(storage.read_view().unwrap(), before);
    }

    #[test]
    #[verifies("rule_memory_storage_persists_each_publish", examples)]
    fn the_persistence_keeps_only_the_landed_prefix_of_a_per_key_set() {
        let (storage, kept) = failing_on_b();
        let result = storage.publish(put_a_b_c(Atomicity::PerKey));
        assert!(matches!(result, Err(PublishFailure::Started(_))));
        let prefix = WriteSet::new(Atomicity::PerKey).put(key("a"), b"a".to_vec());
        assert_eq!(*kept.0.lock().unwrap(), [prefix]);
        let landed = BTreeMap::from([(key("a"), b"a".to_vec()), (key("b"), b"old".to_vec())]);
        assert_eq!(storage.read_view().unwrap().into_entries(), landed);
    }
}
