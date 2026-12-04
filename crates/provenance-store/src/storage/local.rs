//! The local-disk adapter: canonical state as files under `.provenance/state`.
//!
//! A per-key set lands each key under the advisory lock of its shard. A put
//! is a temporary file in the cache, a sync of it, a rename onto the key, and
//! a sync of the directory of the key and of each directory that the put
//! made. A delete is a remove and a sync of its directory. A whole set
//! stages its changed files, writes a marker, and then installs each file
//! in place.

use super::{Atomicity, PublishFailure, StateKey, StateStorage, StateView, StorageError, WriteSet};
use crate::layout::ProvenanceLayout;
use crate::shards;
use camino::Utf8Path;
use provenance_macros::rule;
use std::collections::BTreeMap;

#[cfg(all(test, unix))]
mod directory_sync_tests;
pub(crate) mod durability;
#[cfg(all(test, unix))]
mod durability_tests;
#[cfg(any(unix, windows))]
mod file_install;
mod in_place;
#[cfg(test)]
mod in_place_tests;
#[cfg(test)]
mod install_guard_tests;
mod live_entry;
#[cfg(test)]
mod marked_write_tests;
#[cfg(test)]
mod outside_change_tests;
mod recovery;
mod section;
mod state_file_changed;
mod transactions;
pub(crate) mod whole_set;
pub use durability::is_state_temporary_name;
#[cfg(any(unix, windows))]
pub(crate) use file_install::FileInstall;
pub(crate) use in_place::{install as install_in_place, StateFileInUse};
#[cfg(all(test, unix))]
pub(crate) use recovery::validated_transaction_dir;
pub use recovery::{write_publication_marker, PublicationPhase};
#[cfg(test)]
pub(crate) use section::LockedPublicationFile;
pub use section::{LocalSectionLock, LockMode};
#[cfg(all(test, unix))]
pub(crate) use transactions::contained_missing_transaction;
#[cfg(test)]
pub(crate) use transactions::recovery_needed;
pub(crate) use transactions::{
    contained_transaction, end_marked_write, read_marker, removal_failure, remove_leftovers,
    remove_unpublished, write_marker, RemovalStep, TransactionKind,
};

/// Canonical state in the files of one state directory.
///
/// The engine calls this adapter in the section that [`LocalSectionLock`]
/// holds, after recovery, so no publication runs while it reads or writes,
/// and publishes are serialized.
///
/// A per-key set takes the advisory lock of each key it changes, which other
/// processes take to change that shard. Each key lands with a temporary file
/// and a rename, so one key lands completely or not at all, and the keys land
/// one by one, in key order. The temporary file is in the cache, so a put
/// that stops leaves no file in the state directory, and the next section
/// entry removes the temporary file. The adapter syncs the file before the
/// rename, and after the rename its directory and each directory that the put
/// made. After a delete, it syncs the directory. Thus on Unix, a key that
/// landed keeps its new bytes, or stays deleted, after a power loss. On
/// Windows, a directory has no sync: the file sync occurs, but a power loss
/// can lose a rename, a new directory or a delete. A whole set stages its
/// changed files and a change list, and a marker names them before the
/// first key changes, so after a stop the next section entry completes it:
/// every key lands or no key lands.
#[derive(Clone, Debug)]
pub struct LocalStateStorage {
    layout: ProvenanceLayout,
}

impl LocalStateStorage {
    pub const fn new(layout: ProvenanceLayout) -> Self {
        Self { layout }
    }
}

impl StateStorage for LocalStateStorage {
    fn read_view(&self) -> Result<StateView, StorageError> {
        let section = section::section_writes(&self.layout).map_err(StorageError::Read)?;
        let _writes = section.as_deref().map(section::take);
        self.complete_marked_write(section.is_some())
            .map_err(StorageError::Read)?;
        self.read_state()
    }

    /// With a base, the adapter reads the tree under the lock and compares
    /// its keys and bytes with the base before any key lands. With no base,
    /// it reads nothing. A set with no key then returns: it makes no
    /// transaction, file or marker.
    ///
    /// A per-key set lands each key in key order: a put with a temporary
    /// file and a rename, a delete with a remove. It syncs as
    /// `durability::write_synced_state_file` and
    /// `durability::remove_synced_file` state. A whole set installs each
    /// changed file in place; see `whole_set` and `in_place`.
    fn publish(&self, writes: WriteSet) -> Result<(), PublishFailure> {
        let section = section::section_writes(&self.layout).map_err(PublishFailure::Refused)?;
        let _writes = section.as_deref().map(section::take);
        self.ensure_publishable(&writes, section.is_some())?;
        self.land(&writes)
    }
}

impl LocalStateStorage {
    /// The keys and bytes of the state directory, with no completion.
    fn read_state(&self) -> Result<StateView, StorageError> {
        crate::test_probes::at("state_tree_read").map_err(StorageError::Read)?;
        let mut entries = BTreeMap::new();
        let state = self.layout.state_dir();
        if state.try_exists().map_err(read_error(&state))? {
            read_tree(&state, "", &mut entries)?;
        }
        Ok(StateView::new(entries))
    }

    /// Lands a set that passed its checks. A set with no key returns before
    /// it lands, so it makes no transaction, file or marker.
    #[rule("rule_empty_write_set_writes_no_data")]
    fn land(&self, writes: &WriteSet) -> Result<(), PublishFailure> {
        if writes.key_count() == 0 {
            return Ok(());
        }
        match writes.atomicity() {
            Atomicity::WholeSet => self.land_whole_set(writes, &mut whole_set::StatePublication),
            Atomicity::PerKey => self.land_per_key(writes),
        }
    }

    /// Refuses a set whose puts and deletes share a key, and, under the lock,
    /// a set whose base is not the stored tree. A set with no base reads
    /// nothing. The caller holds the writes of the section when `in_section`.
    fn ensure_publishable(
        &self,
        writes: &WriteSet,
        in_section: bool,
    ) -> Result<(), PublishFailure> {
        writes.ensure_disjoint()?;
        self.complete_marked_write(in_section)
            .map_err(PublishFailure::Refused)?;
        if writes.base_view().is_some() {
            let view = self
                .read_state()
                .map_err(|error| PublishFailure::Refused(error.into()))?;
            writes.ensure_base(view.entries())?;
        }
        Ok(())
    }

    /// Completes a write whose marker stays after its install failed, when
    /// the caller holds the writes of a section that this process holds
    /// (`in_section`), on any thread. No other write through the port in
    /// the process runs while the caller holds them, so the marker belongs
    /// to a write that ended. Thus no read or write through the port in the
    /// section sees a set that landed in part: the call completes the set
    /// first, or fails with the error of the install, such as a state file
    /// that a different process holds. With no marker, it reads nothing
    /// more. Out of a section of this process it does nothing, because a
    /// write of a different process can own the marker.
    #[rule("rule_section_reads_no_partial_whole_set")]
    fn complete_marked_write(&self, in_section: bool) -> anyhow::Result<()> {
        let marked = [TransactionKind::Import, TransactionKind::SourceEdit]
            .into_iter()
            .any(|kind| kind.marker(&self.layout).exists());
        if marked && in_section {
            section::recover_pending(&self.layout)?;
        }
        Ok(())
    }

    /// A failure that leaves the marker of the transaction began to land:
    /// recovery completes it. Any other failure landed no key.
    fn land_whole_set(
        &self,
        writes: &WriteSet,
        hook: &mut dyn whole_set::WholeSetHook,
    ) -> Result<(), PublishFailure> {
        let marker = hook.kind().marker(&self.layout);
        whole_set::land(&self.layout, writes, hook).map_err(|error| {
            if marker.exists() {
                PublishFailure::Started(error)
            } else {
                match error.downcast::<crate::write_error::PublicationStarted>() {
                    Ok(started) => PublishFailure::Refused(started.0),
                    Err(error) => PublishFailure::Refused(error),
                }
            }
        })
    }

    /// A failure before the first key changed lands no key: the set is
    /// refused. A failure after it, or a failed sync of a changed key, began
    /// to land.
    #[rule("rule_failure_before_a_key_changes_is_refused")]
    fn land_per_key(&self, writes: &WriteSet) -> Result<(), PublishFailure> {
        let mut changes: BTreeMap<&StateKey, Option<&[u8]>> = BTreeMap::new();
        changes.extend(writes.deletes().iter().map(|key| (key, None)));
        changes.extend(
            writes
                .puts()
                .iter()
                .map(|(key, bytes)| (key, Some(bytes.as_slice()))),
        );
        // Other processes take the advisory lock of a shard to change it, so
        // the adapter holds the lock of each key while the set lands.
        let _locks = changes
            .keys()
            .map(|key| {
                let path = self.layout.state_dir().join(key.as_str());
                let lock_path = self.layout.state_shard_lock_path(&path)?;
                crate::jsonl::AdvisoryLock::acquire(&lock_path)
            })
            .collect::<anyhow::Result<Vec<_>>>()
            .map_err(PublishFailure::Refused)?;
        let mut touched = false;
        for (key, bytes) in changes {
            let path = self.layout.state_dir().join(key.as_str());
            let landed = bytes.map_or_else(
                || durability::remove_synced_file(&path),
                |bytes| {
                    durability::write_synced_state_file(&self.layout, &path, bytes).map(|()| true)
                },
            );
            match landed {
                Ok(landed) => touched |= landed,
                Err(error) if touched || error.is::<durability::ChangedUnsynced>() => {
                    return Err(PublishFailure::Started(error));
                }
                Err(error) => return Err(PublishFailure::Refused(error)),
            }
        }
        Ok(())
    }
}

/// The manifest and each shard below `directory`, keyed by `prefix` and
/// their path below it. The walk enters only a directory that can hold the
/// manifest or a shard. The view leaves out a name that is not UTF-8, a
/// directory that cannot hold the manifest or a shard, and any other entry
/// at a key that is not the manifest or a shard and cannot hold one. A
/// symbolic link or a special entry at the key of a shard, and any entry
/// that is not a directory at the key of a directory that can hold a shard,
/// is an error: the view cannot read it, and a view without its shards
/// would delete their rows. A shard that the
/// process cannot read is an error.
fn read_tree(
    directory: &Utf8Path,
    prefix: &str,
    entries: &mut BTreeMap<StateKey, Vec<u8>>,
) -> Result<(), StorageError> {
    for entry in std::fs::read_dir(directory).map_err(read_error(directory))? {
        let entry = entry.map_err(read_error(directory))?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let path = directory.join(&name);
        let key = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let kind = entry.file_type().map_err(read_error(&path))?;
        let holds_keys = shards::can_hold_canonical_keys(&key);
        if kind.is_dir() {
            if holds_keys {
                read_tree(&path, &key, entries)?;
            }
        } else if holds_keys || (!kind.is_file() && shards::is_canonical_key(&key)) {
            return Err(StorageError::Read(crate::refusal::fault!(
                "unsupported state entry: {path}"
            )));
        } else if kind.is_file() && shards::is_canonical_key(&key) {
            let bytes = std::fs::read(&path).map_err(read_error(&path))?;
            entries.insert(StateKey::new(key)?, bytes);
        }
    }
    Ok(())
}

fn read_error(path: &Utf8Path) -> impl Fn(std::io::Error) -> StorageError + '_ {
    move |error| StorageError::Read(crate::refusal::caused(error, format!("read {path}")))
}
