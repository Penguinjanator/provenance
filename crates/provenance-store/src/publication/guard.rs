//! The owned publication guard.
//!
//! The guard owns what the section lock of its repository gave it: for the
//! local-disk adapter, the open lock file. That lock belongs to the file
//! description and not to a thread, so a holder may await while it is held.
//! Helpers that need the lock take `&PublicationGuard`.
//!
//! Constraint: a synchronous `with_repository_publication` section entered
//! on a runtime worker thread blocks that worker in `flock` while a guard is
//! held elsewhere. Enough such callers starve the runtime, and the guard
//! holder can never run to release the lock. The one-command CLI cannot
//! reach this. A served process must move synchronous publication sections
//! to `spawn_blocking` or make them async first.

use crate::cache::CatchUpRunning;
use crate::layout::ProvenanceLayout;
use crate::repository::Repository;
use crate::state_store::{SectionMode, SectionView};
#[cfg(all(test, feature = "host"))]
pub(super) use crate::storage::local::LockedPublicationFile;
use provenance_macros::rule;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A held publication lock.
///
/// A guard of a repository that already holds a section holds no second
/// lock. The private fields restrict construction to this module.
pub struct PublicationGuard {
    // The mutex makes the guard `Sync`, so a holder can borrow it across an await.
    // An async guard keeps the close of its section here too, and the guard of a
    // catch-up pass keeps the claim of the pass.
    _lock: Option<std::sync::Mutex<Box<dyn Send>>>,
    repository: Repository,
}

impl PublicationGuard {
    /// Supplies the protected repository layout to guarded readers.
    #[rule("rule_guarded_reads_use_guard_repository")]
    #[cfg_attr(not(feature = "host"), allow(dead_code))]
    pub(crate) fn layout(&self) -> &ProvenanceLayout {
        self.repository.layout()
    }

    /// A guard whose exclusion of the other publishes the caller holds
    /// itself: it takes no lock and never waits. It holds the catch-up
    /// claim of the repository, or refuses at once when another pass holds
    /// it.
    pub(crate) fn held_by_caller(repository: &Repository) -> Result<Self, CatchUpRunning> {
        Self {
            _lock: None,
            repository: repository.clone(),
        }
        .for_pass()
    }

    /// This guard, holding the catch-up claim of its repository until it is
    /// dropped. Refuses at once when another pass holds the claim.
    pub(crate) fn for_pass(self) -> Result<Self, CatchUpRunning> {
        let claim = self.repository.claim_catch_up()?;
        let Self {
            _lock: lock,
            repository,
        } = self;
        // The claim is released before the lock, so a holder that waits for the lock finds
        // the claim free when it takes the lock.
        let held: Box<dyn Send> = Box::new((claim, lock));
        Ok(Self {
            _lock: Some(std::sync::Mutex::new(held)),
            repository,
        })
    }

    /// The opened repository the guard protects. Under a synchronous section
    /// its stores hold that section: they read and write, stage and take a
    /// guard with no second lock. After the section ends, each state access
    /// through it or its clones refuses.
    pub const fn repository(&self) -> &Repository {
        &self.repository
    }
}

/// The life of one synchronous section, shared by the repository handles it
/// gives out.
#[derive(Clone, Debug)]
pub struct SectionHandle {
    open: Arc<AtomicBool>,
    view: Arc<SectionView>,
    mode: SectionMode,
}

impl SectionHandle {
    /// An open section in `mode`.
    fn opened(mode: SectionMode) -> Self {
        Self {
            open: Arc::new(AtomicBool::new(true)),
            view: Arc::default(),
            mode,
        }
    }

    /// How the stores of this section hold it.
    pub(crate) const fn mode(&self) -> SectionMode {
        self.mode
    }

    /// The view that the stores of this section read and write.
    pub(crate) fn view(&self) -> Arc<SectionView> {
        Arc::clone(&self.view)
    }

    /// Refuses after the section ended.
    #[rule("rule_section_repository_stops_with_its_section")]
    pub(crate) fn ensure_open(&self) -> anyhow::Result<()> {
        crate::write_error::ensure!(
            Fault,
            self.open.load(Ordering::Acquire),
            "the publication section of this repository handle has ended"
        );
        Ok(())
    }
}

/// Closes a section handle when the section ends, also on unwind.
struct SectionClose(SectionHandle);

impl Drop for SectionClose {
    fn drop(&mut self) {
        self.0.open.store(false, Ordering::Release);
    }
}

/// Holds one synchronous publication section and supplies its guarded read
/// view. The guard's repository holds the section. A repository that already
/// holds a section runs `operation` in that section.
pub fn with_publication_guard<R>(
    repository: &Repository,
    operation: impl FnOnce(&PublicationGuard) -> anyhow::Result<R>,
) -> anyhow::Result<R> {
    if let Some(section) = repository.section() {
        section.ensure_open()?;
        return operation(&PublicationGuard {
            _lock: None,
            repository: repository.clone(),
        });
    }
    let lock = repository.section_lock();
    super::with_section(repository.layout(), lock.as_ref(), || {
        let section = SectionHandle::opened(SectionMode::Exclusive);
        let _close = SectionClose(section.clone());
        operation(&PublicationGuard {
            _lock: None,
            repository: repository.within_section(section),
        })
    })
}

/// Acquires the publication lock for an async holder.
///
/// The blocking wait runs on the blocking pool. Pending-publication recovery
/// runs before the caller sees the guard. The guard adds no holder entry: it
/// can move to another thread, and a synchronous section on any thread then
/// waits for it. As under a synchronous guard, the stores of the guard's
/// repository read and write one view of the section, and they refuse after
/// the guard drops.
#[cfg(feature = "host")]
pub async fn publication_guard(repository: &Repository) -> anyhow::Result<PublicationGuard> {
    guard_in(repository, SectionMode::Exclusive).await
}

/// Acquires the publication lock for an async holder that only reads, as
/// [`publication_guard`] does. Other readers hold the lock at the same time,
/// and the stores of the guard's repository refuse each write.
#[cfg(feature = "host")]
pub async fn shared_publication_guard(repository: &Repository) -> anyhow::Result<PublicationGuard> {
    guard_in(repository, SectionMode::Shared).await
}

#[cfg(feature = "host")]
async fn guard_in(repository: &Repository, mode: SectionMode) -> anyhow::Result<PublicationGuard> {
    let key = super::publication_lock_identity(repository.layout())?;
    // A stage body that waits on this guard would wait on its own publication. The stage is
    // recorded on the calling thread, and the wait below runs on a blocking-pool thread, so
    // the refusal runs here, before the wait.
    super::staged::refuse_during_stage(&key, repository.layout().root())?;
    if let Some(section) = repository.section() {
        section.ensure_open()?;
        return Ok(PublicationGuard {
            _lock: None,
            repository: repository.clone(),
        });
    }
    let repository = repository.clone();
    tokio::task::spawn_blocking(move || {
        let lock = match mode {
            SectionMode::Exclusive => repository.section_lock().acquire()?,
            SectionMode::Shared => repository.section_lock().acquire_shared()?,
        };
        let section = SectionHandle::opened(mode);
        // The section closes before the lock is released.
        let held: Box<dyn Send> = Box::new((SectionClose(section.clone()), lock));
        Ok(PublicationGuard {
            _lock: Some(std::sync::Mutex::new(held)),
            repository: repository.within_section(section),
        })
    })
    .await
    .map_err(|error| crate::refusal::fault!("publication guard acquisition failed: {error}"))?
}

#[cfg(test)]
#[cfg(feature = "host")]
mod tests {
    use crate::publication::{
        publication_guard, with_publication_guard, with_read_only_validation,
        with_repository_publication,
    };
    use crate::repository::Repository;
    use provenance_macros::verifies;
    use std::sync::mpsc;
    use std::time::Duration;

    fn repo() -> (tempfile::TempDir, Repository) {
        let dir = tempfile::tempdir().unwrap();
        let repository = crate::cache::tests::fixtures::initialized(dir.path());
        (dir, repository)
    }

    #[tokio::test]
    async fn guard_excludes_the_synchronous_publication_path_until_dropped() {
        let (_dir, repository) = repo();
        let guard = publication_guard(&repository).await.unwrap();

        let (sender, receiver) = mpsc::channel();
        let thread_layout = repository.layout().clone();
        let waiter = std::thread::spawn(move || {
            with_repository_publication(&thread_layout, |_| {
                sender.send(()).unwrap();
                Ok(())
            })
        });
        assert_eq!(
            receiver.recv_timeout(Duration::from_millis(300)),
            Err(mpsc::RecvTimeoutError::Timeout),
            "a canonical write must wait while the guard is held"
        );

        drop(guard);
        receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("the waiting write must proceed after the guard drops");
        waiter.join().unwrap().unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[verifies("rule_publication_holders_grant_nothing", examples)]
    async fn a_guard_dropped_on_another_worker_leaves_no_holder() {
        let (_dir, repository) = repo();
        let guard = publication_guard(&repository).await.unwrap();
        let taken_on = std::thread::current().id();
        let layout = repository.layout().clone();
        let dropped_on = tokio::task::spawn_blocking(move || {
            drop(guard);
            with_repository_publication(&layout, |_| Ok(()))
                .expect("a section on the thread that dropped the guard proceeds");
            std::thread::current().id()
        })
        .await
        .unwrap();
        assert_ne!(taken_on, dropped_on);
        with_repository_publication(repository.layout(), |_| Ok(()))
            .expect("a section on the thread that took the guard proceeds");
    }

    #[tokio::test]
    #[verifies("rule_section_repository_stops_with_its_section", examples)]
    async fn an_async_guard_repository_reads_one_view_and_stops_with_the_guard() {
        let (_dir, repository) = repo();
        let guard = publication_guard(&repository).await.unwrap();
        let held = guard.repository().clone();
        let scopes = held.store().manifest().unwrap().scopes.len();
        // A file change under the guard is not in the view of its section.
        std::fs::write(repository.layout().manifest_path(), b"{").unwrap();
        assert_eq!(held.store().manifest().unwrap().scopes.len(), scopes);
        drop(guard);
        assert!(held.store().manifest().is_err());
    }

    #[test]
    #[verifies("rule_publication_section_is_not_entered_twice", examples)]
    fn the_guard_repository_stages_and_reads_in_the_section() {
        let (_dir, repository) = repo();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let manifest = with_publication_guard(&repository, |guard| {
            let held = guard.repository();
            held.stage(false, None, crate::state_store::StateStore::manifest)?;
            with_publication_guard(held, |inner| inner.repository().manifest())?;
            drop(runtime.block_on(publication_guard(held))?);
            held.store().manifest()
        })
        .unwrap();
        assert_eq!(manifest, repository.manifest().unwrap());
    }

    #[test]
    #[verifies("rule_section_repository_stops_with_its_section", examples)]
    fn a_guard_repository_kept_past_its_section_is_refused() {
        let (_dir, repository) = repo();
        let kept =
            with_publication_guard(&repository, |guard| Ok(guard.repository().clone())).unwrap();
        let lock_path = repository.layout().publication_lock_path();
        std::fs::remove_file(&lock_path).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        assert!(kept.store().list_scope_directories().is_err());
        assert!(kept.manifest().is_err());
        assert!(kept.stage(false, None, |_| Ok(())).is_err());
        assert!(with_publication_guard(&kept, |_| Ok(())).is_err());
        assert!(runtime.block_on(publication_guard(&kept)).is_err());
        // No lock file means no refused access took the lock.
        assert!(!lock_path.exists());
        repository
            .store()
            .list_scope_directories()
            .expect("the handle that opened the repository still reads");
    }

    #[test]
    fn a_read_only_store_reads_with_no_lock() {
        let (_dir, repository) = repo();
        let lock_path = repository.layout().publication_lock_path();
        // The open took the lock once; the read-only store must not take it again.
        std::fs::remove_file(&lock_path).unwrap();
        with_read_only_validation(repository.layout(), |store| {
            store.manifest()?;
            store.list_scope_directories()
        })
        .unwrap();
        // No lock file means no lock was taken.
        assert!(!lock_path.exists());
    }
}
