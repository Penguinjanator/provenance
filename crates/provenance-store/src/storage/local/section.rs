//! The section lock of the local-disk adapter: a lock file under
//! `.provenance/cache/locks`, the checks of the directories it lives in, and
//! the recovery of an interrupted publication before the section runs.

use super::recovery::{create_real_directory, recover_pending_publication};
use super::transactions::{contained_directory, recovery_needed, TransactionKind};
use crate::layout::ProvenanceLayout;
use crate::publication::recover_pending_source_edit;
use crate::storage::SectionLock;
use anyhow::Context;
use camino::{Utf8Path, Utf8PathBuf};
use fs2::FileExt;
use provenance_macros::rule;
use std::fs::{File, OpenOptions};
use std::sync::{Arc, Mutex, PoisonError};

/// The publication section of one layout.
///
/// An acquire refuses a `.provenance` directory that resolves outside the
/// repository and a symbolic link in place of a cache directory, takes the
/// exclusive lock on the publication lock file, and then completes or rolls
/// back a publication that a crash interrupted and removes the data of each
/// write that stopped before its marker. Other processes take the same lock
/// file, so the section also excludes them.
///
/// A shared acquire takes the lock file in shared mode, so reads do not
/// wait for each other. Each acquire first takes the turnstile lock file: a
/// reader releases it once it holds the shared lock, a writer once it holds
/// the exclusive lock. So a waiting writer stops new readers.
#[derive(Clone, Debug)]
pub struct LocalSectionLock {
    layout: ProvenanceLayout,
}

impl LocalSectionLock {
    pub const fn new(layout: ProvenanceLayout) -> Self {
        Self { layout }
    }

    /// Takes the lock, runs `check` and then recovery. A failed check
    /// releases the lock and runs no recovery.
    pub fn acquire_checked(
        &self,
        check: impl FnOnce() -> anyhow::Result<()>,
    ) -> anyhow::Result<LockedPublicationFile> {
        prepare_publication_lock(&self.layout)?;
        let mut lock = self.through_turnstile(LockMode::Exclusive)?;
        check()?;
        prepare_transaction_dirs(&self.layout)?;
        recover_pending(&self.layout)?;
        let identity = crate::publication::publication_lock_identity(&self.layout)?;
        lock.held = Some(HeldSection::record(identity));
        Ok(lock)
    }

    /// Takes the lock in shared mode and runs `check`. When the entry has
    /// recovery to do, it releases the shared lock and enters as
    /// [`Self::acquire_checked`] does, so the read sees the recovered state.
    /// No writer holds the lock beside a reader, so the work that the entry
    /// finds is the data of a write that stopped.
    #[rule("rule_shared_entry_recovers_under_the_exclusive_lock")]
    pub fn acquire_shared_checked(
        &self,
        check: impl Fn() -> anyhow::Result<()>,
    ) -> anyhow::Result<LockedPublicationFile> {
        prepare_publication_lock(&self.layout)?;
        let lock = self.through_turnstile(LockMode::Shared)?;
        check()?;
        if transaction_dirs_exist(&self.layout)? && !recovery_needed(&self.layout)? {
            return Ok(lock);
        }
        drop(lock);
        self.acquire_checked(check)
    }

    /// Takes the turnstile, then the publication lock in `mode`, then
    /// releases the turnstile.
    ///
    /// When the turnstile file does not exist and this process cannot make
    /// it, because it cannot write the directory of the lock files, the
    /// entry takes only the publication lock. In such a checkout, a write
    /// can wait behind reads that come one after another.
    #[rule("rule_read_waits_for_a_waiting_write")]
    fn through_turnstile(&self, mode: LockMode) -> anyhow::Result<LockedPublicationFile> {
        let path = self.layout.publication_turnstile_path();
        let _turnstile = match LockedPublicationFile::acquire(&path) {
            Ok(turnstile) => Some(turnstile),
            Err(error) if cannot_make(&error) && !path.exists() => None,
            Err(error) => return Err(error),
        };
        LockedPublicationFile::lock(&self.layout.publication_lock_path(), mode)
    }
}

/// Whether `error` says that this process may not write the file system:
/// `PermissionDenied` and `ReadOnlyFilesystem` are permission failures.
fn cannot_make(error: &anyhow::Error) -> bool {
    error.downcast_ref::<std::io::Error>().is_some_and(|error| {
        matches!(
            error.kind(),
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
        )
    })
}

/// Completes the source edit and then the whole set that a marker names, and
/// removes the data of each write that stopped before its marker. The caller
/// holds the section lock.
pub(super) fn recover_pending(layout: &ProvenanceLayout) -> anyhow::Result<()> {
    recover_pending_source_edit(layout)?;
    recover_pending_publication(layout)
}

impl SectionLock for LocalSectionLock {
    fn acquire(&self) -> anyhow::Result<Box<dyn Send>> {
        Ok(Box::new(self.acquire_checked(|| Ok(()))?))
    }

    fn acquire_shared(&self) -> anyhow::Result<Box<dyn Send>> {
        Ok(Box::new(self.acquire_shared_checked(|| Ok(()))?))
    }
}

/// How a holder takes the publication lock file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMode {
    Exclusive,
    Shared,
}

/// An advisory lock on an open publication lock file. Released on drop.
///
/// The lock belongs to the file description and not to a thread, so a
/// holder may move it to another thread.
pub struct LockedPublicationFile {
    file: File,
    /// The record that this process holds the section, from the end of its
    /// recovery until the release of the lock.
    held: Option<HeldSection>,
}

impl LockedPublicationFile {
    /// Takes the lock file at `path` in exclusive mode.
    pub fn acquire(path: &Utf8Path) -> anyhow::Result<Self> {
        Self::lock(path, LockMode::Exclusive)
    }

    /// Takes the lock file at `path` in `mode`.
    pub fn lock(path: &Utf8Path, mode: LockMode) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .with_context(|| format!("open publication lock {path}"))?;
        match mode {
            LockMode::Exclusive => file.lock_exclusive(),
            LockMode::Shared => FileExt::lock_shared(&file),
        }
        .with_context(|| format!("acquire publication lock {path}"))?;
        Ok(Self { file, held: None })
    }
}

impl Drop for LockedPublicationFile {
    fn drop(&mut self) {
        // The record goes before the lock, so a record names a section that
        // this process holds.
        self.held = None;
        let _ = fs2::FileExt::unlock(&self.file);
    }
}

/// The sections that this process holds: the identity of the lock of each,
/// with the lock of its writes through the storage port.
static HELD: Mutex<Vec<(String, Arc<Mutex<()>>)>> = Mutex::new(Vec::new());

fn held() -> std::sync::MutexGuard<'static, Vec<(String, Arc<Mutex<()>>)>> {
    // An entry is added or removed in one step, so a poisoned table is intact.
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The record that this process holds the section with `identity`. Its
/// drop removes the record.
struct HeldSection {
    writes: Arc<Mutex<()>>,
}

impl HeldSection {
    fn record(identity: String) -> Self {
        let writes = Arc::new(Mutex::new(()));
        held().push((identity, Arc::clone(&writes)));
        Self { writes }
    }
}

impl Drop for HeldSection {
    fn drop(&mut self) {
        held().retain(|(_, writes)| !Arc::ptr_eq(writes, &self.writes));
    }
}

/// The lock of the writes through the storage port in the section of
/// `layout`, when this process holds that section, on any thread and also
/// under an async guard. A caller that holds it is the only reader or
/// writer of the port in the section, so it can complete a write that a
/// marker names. With no section of this process, it is `None`: a write of
/// a different process can own the marker.
pub(super) fn section_writes(layout: &ProvenanceLayout) -> anyhow::Result<Option<Arc<Mutex<()>>>> {
    if held().is_empty() {
        return Ok(None);
    }
    let identity = crate::publication::publication_lock_identity(layout)?;
    Ok(held()
        .iter()
        .find(|(held, _)| *held == identity)
        .map(|(_, writes)| Arc::clone(writes)))
}

/// Takes `writes`. A thread that stopped while it held them left no write
/// half done in memory, so a poisoned lock is usable.
pub(super) fn take(writes: &Mutex<()>) -> std::sync::MutexGuard<'_, ()> {
    writes.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Creates the directories of the lock file and refuses a `.provenance`
/// directory that resolves outside the repository.
pub fn prepare_publication_lock(layout: &ProvenanceLayout) -> anyhow::Result<()> {
    let canonical_root = canonical_utf8(
        layout
            .provenance_dir()
            .parent()
            .unwrap_or_else(|| Utf8Path::new(".")),
        "repository path",
    )?;
    let provenance = layout.provenance_dir();
    create_real_directory(&provenance)?;
    let canonical_provenance = canonical_utf8(&provenance, "provenance path")?;
    crate::write_error::ensure!(
        Fault,
        canonical_provenance == canonical_root.join(".provenance"),
        "repository provenance directory is outside the repository"
    );

    let cache = layout.cache_dir();
    create_real_directory(&cache)?;
    let locks = cache.join("locks");
    create_real_directory(&locks)?;
    Ok(())
}

/// Resolves `path`, keeping the failure message that names what the path was.
pub fn canonical_utf8(path: &Utf8Path, description: &str) -> anyhow::Result<Utf8PathBuf> {
    let resolved =
        dunce::canonicalize(path).with_context(|| format!("resolve {description} {path}"))?;
    Utf8PathBuf::from_path_buf(resolved)
        .map_err(|path| crate::refusal::fault!("{description} is not UTF-8: {}", path.display()))
}

/// Whether both transaction directories exist, with the checks that
/// [`prepare_transaction_dirs`] makes; it creates nothing. A directory that
/// is not there is work for the exclusive entry.
fn transaction_dirs_exist(layout: &ProvenanceLayout) -> anyhow::Result<bool> {
    for directory in [
        layout.import_transactions_dir(),
        layout.source_edit_transactions_dir(),
    ] {
        match std::fs::symlink_metadata(&directory) {
            Ok(metadata) => crate::write_error::ensure!(
                Fault,
                metadata.file_type().is_dir() && !metadata.file_type().is_symlink(),
                "publication lock path contains a symlink component: {directory}"
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        }
    }
    contained_directory(layout, TransactionKind::Import)?;
    Ok(true)
}

fn prepare_transaction_dirs(layout: &ProvenanceLayout) -> anyhow::Result<()> {
    create_real_directory(&layout.import_transactions_dir())?;
    contained_directory(layout, TransactionKind::Import)?;
    create_real_directory(&layout.source_edit_transactions_dir())
}
