//! The one entry every query read goes through.
//!
//! With `host` a read takes the publication guard for the freshness step
//! only; without `host` it takes none (see the freshness step). It then
//! answers from a snapshot pinned inside one `SQLite` read transaction, so it
//! never queues behind a publication or behind another reader. The stamp
//! on the answer is derived from the handles the read took: a projection
//! table is readable only through the snapshot, which records its family
//! word in `attested`, and a live part (canonical shards, the working-tree
//! scan, the run file, git) only through [`ReadContext::live`], which
//! records its word in `live`. The context is consumed to build the stamp,
//! so nothing reads after stamping.
//!
//! The context guards its transaction with an async mutex and its word
//! sets with plain mutexes, so the future a read runs is `Send`; the
//! operations read one statement at a time, so no lock is contended.
//!
//! The read itself is one read of the repository's read database, and the
//! `complete` method of the freshness step is its one completion point:
//! whatever the answer is, the read database completes its connection
//! before the answer leaves.

mod cursor;
mod freshness;
mod live;
mod refuse_stale;
mod snapshot;

pub(crate) use cursor::Cursor;
pub(crate) use cursor::Position;
#[cfg(feature = "host")]
pub use live::Disturbed;
pub use live::{Live, LiveHandle};
pub use refuse_stale::MovedUnit;
pub(crate) use snapshot::one_row;
pub use snapshot::{ReadSnapshot, RecordIdentities, RecordIdentity, Relations, Table};

pub(crate) use crate::cache::read::page::{check_limit, page_error, PAGE_BYTES, RECORD_BYTES};
/// The projection readers that run over the handles: the fetched relation
/// front and the kind probe. The operations reach them from here, so a
/// query module never names the cache.
pub use crate::cache::read::{kind_of, SqlFront};

use super::read_policy::ReadPolicy;
use crate::repository::Repository;
use crate::write_error::{failure_cause, native};
use camino::{Utf8Path, Utf8PathBuf};
use provenance_core::protocol::{read_failure::MATERIALIZE, StampPolicy, Stamped};
use provenance_macros::rule;
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

/// The future one read runs over its context.
pub type ReadFuture<'c, R> = Pin<Box<dyn Future<Output = anyhow::Result<R>> + Send + 'c>>;

/// The read database of a repository, relative to the repository root.
const READ_DATABASE: &str = ".provenance/cache/provenance.db";

/// Why a read refused. A read with no stored revision refuses here under
/// every freshness policy, and names `provenance materialize` when no cause
/// with a correction of its own stops the read.
#[derive(Debug, thiserror::Error)]
#[rule("rule_no_revision_refuses_and_names_materialize")]
pub enum ReadRefusal {
    #[error("no projection revision in {READ_DATABASE}{}", no_revision_detail(.cause.as_ref()))]
    NoProjection { cause: Option<NoRevisionCause> },
    #[error("refuse_stale: the projection in {} at serial {serial} (digest {digest}, instance {instance_id}) is behind canonical state; moved: {}. Read under catch_up or run `provenance materialize`.", one_line(.database.as_str()), refuse_stale::describe_moved(.moved))]
    Stale {
        database: Utf8PathBuf,
        serial: i64,
        digest: String,
        instance_id: String,
        moved: Vec<MovedUnit>,
    },
    #[error("refuse_stale: cannot hash {unit} at {}: {}", one_line(.path.as_str()), one_line(.error))]
    UnitUnreadable {
        unit: String,
        path: Utf8PathBuf,
        error: String,
    },
    #[error("the projection in {database} has an incompatible cache schema or old validation; run `provenance materialize`")]
    SchemaBehind { database: Utf8PathBuf },
    #[error("the projection in {database} holds a revision but no family digests, so the cache is incomplete; run `provenance materialize`")]
    HalfMigrated { database: Utf8PathBuf },
}

/// The refusal of a [`current`] read whose catch-up failed.
///
/// The error of the catch-up is a field and not a source, so the text of the
/// refusal is this text alone and holds no path.
#[derive(Debug, thiserror::Error)]
#[error("catch-up failed; restart the document read")]
pub struct CatchUpFailed(pub anyhow::Error);

/// The cause of a read with no stored revision. Each error holds the root
/// of its repository, so that its text gives each path relative to it.
#[derive(Debug)]
pub enum NoRevisionCause {
    /// The catch-up that builds the read database failed.
    CatchUp(anyhow::Error),
    /// The read database file does not exist, so it did not open.
    Absent(anyhow::Error),
    /// The read database file exists and did not open.
    Unopened(anyhow::Error),
}

impl NoRevisionCause {
    /// The text of the cause, with no absolute path.
    fn text(error: &anyhow::Error) -> String {
        failure_cause(error, native(error))
    }
}

/// The part of the `NoProjection` display text after the database: the step
/// that corrects the read, and the cause. `provenance materialize` builds an
/// absent database, and refuses with each other cause, so only a read with no
/// cause or an absent database names it.
fn no_revision_detail(cause: Option<&NoRevisionCause>) -> String {
    match cause {
        None => format!("; {MATERIALIZE}"),
        Some(NoRevisionCause::CatchUp(error)) => {
            format!(" (catch-up failed: {})", NoRevisionCause::text(error))
        }
        Some(NoRevisionCause::Absent(error)) => {
            format!("; {MATERIALIZE} ({})", NoRevisionCause::text(error))
        }
        Some(NoRevisionCause::Unopened(error)) => format!(" ({})", NoRevisionCause::text(error)),
    }
}

fn one_line(text: &str) -> String {
    text.replace('\r', "\\r").replace('\n', "\\n")
}

/// Everything one read may reach: the pinned snapshot and the live parts.
pub struct ReadContext {
    snapshot: ReadSnapshot,
    live: Mutex<BTreeSet<Live>>,
    repository: Repository,
    scan_limit: usize,
    policy: StampPolicy,
}

impl ReadContext {
    const fn new(
        snapshot: ReadSnapshot,
        repository: Repository,
        scan_limit: usize,
        policy: StampPolicy,
    ) -> Self {
        Self {
            snapshot,
            live: Mutex::new(BTreeSet::new()),
            repository,
            scan_limit,
            policy,
        }
    }

    #[cfg(test)]
    #[cfg(feature = "host")]
    pub(crate) fn for_test(snapshot: ReadSnapshot, repository: Repository) -> Self {
        Self::new(
            snapshot,
            repository,
            ReadPolicy::default().scan_limit,
            StampPolicy::AnnotateOnly,
        )
    }

    pub const fn snapshot(&self) -> &ReadSnapshot {
        &self.snapshot
    }

    /// A handle on one live part; taking it puts the word on the stamp.
    #[rule("rule_stamp_lists_a_live_word_for_uncovered_parts")]
    pub fn live(&self, what: Live) -> LiveHandle<'_> {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(what);
        LiveHandle::new(self, what)
    }

    /// The working tree of the opened repository.
    pub fn repo(&self) -> &Utf8Path {
        self.repository.working_tree()
    }

    /// The opened repository the read runs over.
    pub const fn repository(&self) -> &Repository {
        &self.repository
    }

    /// The file count the working-tree scan stops at.
    pub const fn scan_limit(&self) -> usize {
        self.scan_limit
    }

    /// Whether the freshness step found the snapshot's revision equal to
    /// the canonical state: a catch-up ran, or `refuse_stale` hashed the
    /// canonical units and found no change.
    pub(crate) const fn matches_canonical(&self) -> bool {
        matches!(self.policy, StampPolicy::CatchUp | StampPolicy::RefuseStale)
    }

    pub(crate) fn into_parts(self) -> (ReadSnapshot, BTreeSet<Live>) {
        let live = self
            .live
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (self.snapshot, live)
    }
}

/// Runs one read: the freshness step under the guard, then `run` over a
/// pinned snapshot, then the stamp. Every query answer leaves through here,
/// so every answer carries a stamp.
///
/// The read of the read database is the read's one completion point: no
/// answer or refusal leaves before its connection completes.
#[rule("rule_query_answer_carries_a_stamp")]
pub async fn answer<R: Send>(
    repository: &Repository,
    policy: ReadPolicy,
    run: impl for<'c> FnOnce(&'c ReadContext) -> ReadFuture<'c, R> + Send,
) -> anyhow::Result<Stamped<R>> {
    let fresh = freshness::run(repository, policy.freshness).await?;
    fresh
        .complete(repository, policy.scan_limit, run)
        .await?
        .answer()
}

/// Runs one read as [`answer`] does, but refuses when the catch-up fails.
///
/// The refusal is [`CatchUpFailed`]. A read with no stored revision refuses
/// with [`ReadRefusal::NoProjection`] first, as under [`answer`].
pub async fn current<R: Send>(
    repository: &Repository,
    policy: ReadPolicy,
    run: impl for<'c> FnOnce(&'c ReadContext) -> ReadFuture<'c, R> + Send,
) -> anyhow::Result<Stamped<R>> {
    let fresh = freshness::run(repository, policy.freshness).await?;
    fresh
        .complete(repository, policy.scan_limit, run)
        .await?
        .current()
}
