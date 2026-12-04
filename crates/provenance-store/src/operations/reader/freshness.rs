//! The freshness step a read runs before it answers.
//!
//! `catch_up` takes the publication guard, runs one catch-up pass in a
//! write of the read database, drops the guard, and reads on the same open
//! of the database. When the pass fails and the database holds a revision,
//! the read goes on at the stored serial with the policy word
//! `catch_up_failed` and the error text beside the answer; a read that
//! needs a current answer refuses with that error instead. `annotate_only`
//! takes no guard and refuses an absent database. `refuse_stale` hashes
//! canonical units and refuses any digest change. The read database owns
//! the connection through its completion, so no step decides how a
//! connection closes.
//!
//! Without `host` a read takes no publication guard and never writes the
//! read database: the embedder catches the database up after each of its
//! publishes ([`catch_up_in_publish`]). A `catch_up` read then answers as
//! an `annotate_only` read does, and its stamp says `annotate_only`.
//!
//! [`catch_up_in_publish`]: crate::cache::catch_up_in_publish

use super::{CatchUpFailed, NoRevisionCause, ReadContext, ReadFuture, ReadRefusal, ReadSnapshot};
#[cfg(feature = "host")]
use crate::cache::catch_up_work;
use crate::current_schema::{self, Compatibility};
use crate::layout::ProvenanceLayout;
use crate::operations::read_policy::FreshnessPolicy;
use crate::operations::stamp;
use crate::publication::PublicationGuard;
#[cfg(feature = "host")]
use crate::publication::{publication_guard, shared_publication_guard};
use crate::read_database::{ReadDatabase, ReadWork, SqlColumns, Transaction, Unopened};
use crate::repository::Repository;
use provenance_core::protocol::{Stamp, StampPolicy, Stamped};
use provenance_macros::rule;

pub(super) struct Freshness {
    pub(super) check: Check,
    pub(super) policy: StampPolicy,
    /// The error of a failed catch-up.
    pub(super) failure: Option<anyhow::Error>,
}

/// A read that completed: the result of its operation, its stamp, and the
/// error of a failed catch-up when the read answered at the stored serial.
pub(super) struct Completed<R> {
    result: anyhow::Result<R>,
    stamp: Stamp,
    failure: Option<anyhow::Error>,
}

impl<R> Completed<R> {
    /// The answer, with the text of a failed catch-up beside it.
    pub(super) fn answer(self) -> anyhow::Result<Stamped<R>> {
        Ok(Stamped {
            result: self.result?,
            stamp: self.stamp,
            freshness_error: self.failure.map(|failure| format!("{failure:#}")),
        })
    }

    /// The answer of a read that needs a current answer. A failed catch-up
    /// refuses with [`CatchUpFailed`], before an error of the operation.
    pub(super) fn current(mut self) -> anyhow::Result<Stamped<R>> {
        if let Some(failure) = self.failure.take() {
            return Err(CatchUpFailed(failure).into());
        }
        self.answer()
    }
}

/// What the read checks in its transaction before it opens the snapshot.
pub(super) enum Check {
    /// A catch-up pass under this guard, in a write just before the read.
    #[cfg(feature = "host")]
    CatchUp(PublicationGuard),
    /// Nothing: the catch-up failed.
    #[cfg(feature = "host")]
    None,
    /// A check under this shared guard, in the transaction of the read, that
    /// the projection agrees with the canonical files, else [`NotCurrent`].
    #[cfg(feature = "host")]
    Current(PublicationGuard),
    /// The schema, under `annotate_only`.
    Schema,
    /// The schema and the canonical digests, under `refuse_stale`, hashed
    /// `passes` times. The guard, when the read has one, is held until the
    /// digests are hashed.
    Stale {
        guard: Option<PublicationGuard>,
        passes: usize,
    },
}

/// The operation of one read, and the answer that its work leaves.
struct Reading<'r, R, F> {
    repository: &'r Repository,
    scan_limit: usize,
    run: Option<F>,
    answer: Option<(anyhow::Result<R>, Stamp)>,
    /// The shared guard of a check that ended the read, until its close.
    held: Option<PublicationGuard>,
}

impl<R, F> Reading<'_, R, F>
where
    R: Send,
    F: for<'c> FnOnce(&'c ReadContext) -> ReadFuture<'c, R> + Send,
{
    /// The work of the read: the check, the pinned snapshot, the operation
    /// and the stamp.
    fn work(&mut self, check: Check, policy: StampPolicy) -> ReadWork<'_> {
        Box::new(move |transaction| {
            Box::pin(async move {
                let snapshot =
                    open_snapshot(transaction, check, self.repository, &mut self.held).await?;
                let run = self
                    .run
                    .take()
                    .ok_or_else(|| crate::refusal::fault!("a read runs its operation once"))?;
                let context =
                    ReadContext::new(snapshot, self.repository.clone(), self.scan_limit, policy);
                let result = run(&context).await;
                self.answer = Some((result, stamp::seal(context, policy)));
                Ok(())
            })
        })
    }
}

impl Freshness {
    /// Answers from this freshness state through the read database. This
    /// is the one completion point of a read: the snapshot opens, the body
    /// runs, the stamp seals, and the read completes its connection before
    /// the answer leaves.
    pub(super) async fn complete<R: Send>(
        self,
        repository: &Repository,
        scan_limit: usize,
        run: impl for<'c> FnOnce(&'c ReadContext) -> ReadFuture<'c, R> + Send,
    ) -> anyhow::Result<Completed<R>> {
        let database = repository.read_database()?;
        let mut reading = Reading {
            repository,
            scan_limit,
            run: Some(run),
            answer: None,
            held: None,
        };
        let failure = match self.check {
            #[cfg(feature = "host")]
            check @ Check::Current(_) => {
                let read = Self { check, ..self }.read(database, &mut reading).await;
                drop(reading.held.take());
                match read {
                    Ok(failure) => failure,
                    // The check ended the read before its operation ran.
                    Err(error) if reading.run.is_some() => {
                        let freshness = if error.is::<NotCurrent>() {
                            exclusive_catch_up(repository).await
                        } else {
                            stored(error)
                        };
                        freshness.settle(database, &mut reading).await?
                    }
                    Err(error) => return Err(error),
                }
            }
            _ => self.settle(database, &mut reading).await?,
        };
        let (result, stamp) = reading.answer.ok_or_else(|| {
            crate::refusal::fault!("the read database ended a read without its work")
        })?;
        Ok(Completed {
            result,
            stamp,
            failure,
        })
    }

    /// Runs the pass of a `CatchUp` check, then the work of `reading`, and
    /// gives back the error of a failed catch-up.
    async fn settle<R, F>(
        self,
        database: &dyn ReadDatabase,
        reading: &mut Reading<'_, R, F>,
    ) -> anyhow::Result<Option<anyhow::Error>>
    where
        R: Send,
        F: for<'c> FnOnce(&'c ReadContext) -> ReadFuture<'c, R> + Send,
    {
        #[cfg(feature = "host")]
        let policy = self.policy;
        match self.check {
            #[cfg(feature = "host")]
            Check::CatchUp(guard) => match catch_up(guard, database, reading).await {
                Ok(outcome) => {
                    outcome.map_err(|failure| {
                        unopened(reading.repository.layout(), policy, None, failure)
                    })?;
                    Ok(None)
                }
                Err(error) => stored(error).read(database, reading).await,
            },
            check => Self { check, ..self }.read(database, reading).await,
        }
    }

    /// Runs the work of `reading` on the snapshot that the check opens, and
    /// gives back the error of a failed catch-up. A database that did not
    /// open refuses as [`unopened`] says.
    async fn read<R, F>(
        self,
        database: &dyn ReadDatabase,
        reading: &mut Reading<'_, R, F>,
    ) -> anyhow::Result<Option<anyhow::Error>>
    where
        R: Send,
        F: for<'c> FnOnce(&'c ReadContext) -> ReadFuture<'c, R> + Send,
    {
        let Self {
            check,
            policy,
            failure,
        } = self;
        let repository = reading.repository;
        match database.read(reading.work(check, policy)).await {
            Ok(()) => Ok(failure),
            Err(outcome) => Err(unopened(repository.layout(), policy, failure, outcome)),
        }
    }
}

/// Runs the check of the freshness step, then pins the snapshot.
#[cfg_attr(
    not(feature = "host"),
    allow(unused_variables, clippy::needless_pass_by_ref_mut)
)]
async fn open_snapshot(
    mut transaction: Transaction,
    check: Check,
    repository: &Repository,
    held: &mut Option<PublicationGuard>,
) -> anyhow::Result<ReadSnapshot> {
    let layout = repository.layout();
    match check {
        #[cfg(feature = "host")]
        Check::CatchUp(_) | Check::None => {}
        #[cfg(feature = "host")]
        Check::Current(guard) => {
            let current = crate::cache::projection_is_current(&guard, &mut transaction).await;
            if !matches!(current, Ok(Some(_))) {
                *held = Some(guard);
            }
            if current?.is_none() {
                return Err(NotCurrent.into());
            }
        }
        Check::Schema => {
            ensure_current_schema(&mut transaction, layout).await?;
        }
        Check::Stale { guard, passes } => {
            let snapshot = super::refuse_stale::check(transaction, repository, passes).await;
            drop(guard);
            let snapshot = snapshot?;
            crate::test_probes::at("refuse_stale_after_hash")?;
            return Ok(snapshot);
        }
    }
    ReadSnapshot::open(transaction, repository.scope())
        .await?
        .ok_or_else(|| ReadRefusal::NoProjection { cause: None }.into())
}

/// The refusal of a read that found no stored revision or whose database did
/// not open. The error `caught_up` of a failed catch-up is the cause of each
/// such refusal. Any other failure, such as a transaction that did not begin,
/// is the failure of the read.
fn unopened(
    layout: &ProvenanceLayout,
    policy: StampPolicy,
    caught_up: Option<anyhow::Error>,
    outcome: anyhow::Error,
) -> anyhow::Error {
    let caught_up = caught_up.map(|error| NoRevisionCause::CatchUp(located(layout, error)));
    let cause = match Unopened::cause(outcome) {
        Ok(cause) => cause,
        Err(mut outcome) => {
            if let Some(ReadRefusal::NoProjection { cause, .. }) = outcome.downcast_mut() {
                *cause = caught_up;
            }
            return outcome;
        }
    };
    match (policy, caught_up) {
        (StampPolicy::CatchUpFailed, Some(caught_up)) => ReadRefusal::NoProjection {
            cause: Some(caught_up),
        }
        .into(),
        (StampPolicy::AnnotateOnly | StampPolicy::RefuseStale, _) => no_projection(layout, &cause),
        _ => cause,
    }
}

pub(super) async fn run(
    repository: &Repository,
    policy: FreshnessPolicy,
) -> anyhow::Result<Freshness> {
    match policy {
        FreshnessPolicy::CatchUp => {
            #[cfg(feature = "host")]
            let freshness = match shared_check(repository).await {
                Some(freshness) => freshness,
                None => exclusive_catch_up(repository).await,
            };
            // No catch-up runs without `host`, so the read is an
            // `annotate_only` read and its stamp says so.
            #[cfg(not(feature = "host"))]
            let freshness = annotate_only();
            Ok(freshness)
        }
        FreshnessPolicy::AnnotateOnly => Ok(annotate_only()),
        FreshnessPolicy::RefuseStale => super::refuse_stale::run(repository).await,
    }
}

/// A catch-up read checks under a shared guard that the projection agrees
/// with the canonical files, and then takes no exclusive lock. `None` with
/// no database file: the first pass makes it under the exclusive guard.
#[rule("rule_current_projection_answers_under_the_shared_lock")]
#[cfg(feature = "host")]
async fn shared_check(repository: &Repository) -> Option<Freshness> {
    if !repository.layout().cache_db_path().is_file() {
        return None;
    }
    Some(match shared_publication_guard(repository).await {
        Ok(guard) => Freshness {
            check: Check::Current(guard),
            policy: StampPolicy::CatchUp,
            failure: None,
        },
        Err(error) => stored(error),
    })
}

/// A pass under the exclusive guard. A read whose pass finds the claim held,
/// as by `catch_up_in_publish`, answers as a read whose catch-up failed.
#[cfg(feature = "host")]
async fn exclusive_catch_up(repository: &Repository) -> Freshness {
    match publication_guard(repository)
        .await
        .and_then(|guard| guard.for_pass().map_err(anyhow::Error::from))
    {
        Ok(guard) => Freshness {
            check: Check::CatchUp(guard),
            policy: StampPolicy::CatchUp,
            failure: None,
        },
        Err(error) => stored(error),
    }
}

/// The projection does not agree with the canonical files.
#[cfg(feature = "host")]
#[derive(Debug, thiserror::Error)]
#[error("the projection does not agree with the canonical files")]
struct NotCurrent;

/// A read at the stored serial with no freshness step but the schema check.
const fn annotate_only() -> Freshness {
    Freshness {
        check: Check::Schema,
        policy: StampPolicy::AnnotateOnly,
        failure: None,
    }
}

/// The guard is held across the open, so two first reads on a fresh clone
/// cannot both create the file. On a file still in DELETE mode the open
/// waits for the switch to WAL, at most the retry's deadline plus one
/// busy timeout (`cache::WalSwitchRetry`); once the file is WAL the switch
/// costs nothing. A pass that succeeds frees the guard when it ends, and
/// the read runs on the same open of the database, which completes after
/// the read. A pass that fails frees the guard after that completion. A
/// failure of the write of the pass, its commit included, is the error of
/// the freshness step, even when the pass gave its report; an error after
/// it is the error of the read.
#[rule("rule_read_holds_guard_for_freshness_only")]
#[cfg(feature = "host")]
async fn catch_up<R, F>(
    guard: PublicationGuard,
    database: &dyn ReadDatabase,
    reading: &mut Reading<'_, R, F>,
) -> Result<anyhow::Result<()>, anyhow::Error>
where
    R: Send,
    F: for<'c> FnOnce(&'c ReadContext) -> ReadFuture<'c, R> + Send,
{
    let mut guard = Some(guard);
    let mut report = None;
    let outcome = database
        .write_then_read(
            catch_up_work(&mut guard, &mut report, database.max_bound_values()),
            reading.work(Check::None, StampPolicy::CatchUp),
        )
        .await;
    drop(guard);
    outcome
}

/// The read at the stored serial after a failed freshness step. A cache
/// directory this process cannot write is the one case WAL changes: the
/// `-shm` file cannot be created, so the database opens as an immutable
/// image.
#[rule("rule_failed_freshness_answers_at_stored_serial")]
#[cfg(feature = "host")]
const fn stored(error: anyhow::Error) -> Freshness {
    Freshness {
        check: Check::None,
        policy: StampPolicy::CatchUpFailed,
        failure: Some(error),
    }
}

/// Under `annotate_only`, an incompatible schema or old validation refuses.
/// No freshness step will rebuild it. A revision beside no family digests
/// is also incomplete, so a read-only operation does not answer from it. Digest rows are
/// one per scope, so a manifest that names no scope has none to lose and
/// is not read as that window.
#[rule("rule_annotate_only_refuses_a_half_migrated_projection")]
pub(super) async fn ensure_current_schema(
    transaction: &mut Transaction,
    layout: &ProvenanceLayout,
) -> anyhow::Result<()> {
    let behind = ReadRefusal::SchemaBehind {
        database: layout.cache_db_path(),
    };
    if current_schema::compatibility(transaction).await? != Compatibility::Current {
        return Err(behind.into());
    }
    let validation = crate::cache::stored_validation_version(transaction).await?;
    if validation.is_none_or(|version| version < i64::from(crate::VALIDATION_VERSION)) {
        return Err(behind.into());
    }
    let rows = transaction
        .fetch(
            "SELECT EXISTS (SELECT 1 FROM projection_revision) \
             AND NOT EXISTS (SELECT 1 FROM projection_family_digests)",
            Vec::new(),
        )
        .await?;
    let half_migrated = super::one_row(&rows)?.integer(0)? != 0;
    if half_migrated && !crate::cache::scope_ids(&layout.state_dir())?.is_empty() {
        return Err(ReadRefusal::HalfMigrated {
            database: layout.cache_db_path(),
        }
        .into());
    }
    Ok(())
}

/// The refusal of a read whose database did not open with `error`. A
/// database file that does not exist is [`NoRevisionCause::Absent`].
fn no_projection(layout: &ProvenanceLayout, error: &anyhow::Error) -> anyhow::Error {
    let absent = std::fs::symlink_metadata(layout.cache_db_path())
        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
    let error = located(layout, once(error));
    let cause = if absent {
        NoRevisionCause::Absent(error)
    } else {
        NoRevisionCause::Unopened(error)
    };
    ReadRefusal::NoProjection { cause: Some(cause) }.into()
}

/// The display chain of a read database error, with each cause whose text
/// already ends the chain left out. An error of the database gives the text
/// of its source in its own text, so that the chain gives that text one time.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct DatabaseError(String);

/// The [`DatabaseError`] of `error`.
fn once(error: &anyhow::Error) -> anyhow::Error {
    let text = error.chain().fold(String::new(), |text, cause| {
        let cause = cause.to_string();
        match text.as_str() {
            "" => cause,
            shown if shown.ends_with(&cause) => text,
            _ => format!("{text}: {cause}"),
        }
    });
    DatabaseError(text).into()
}

/// `error` with the root of the repository of `layout`, so that its text
/// gives each path relative to the repository.
fn located(layout: &ProvenanceLayout, error: anyhow::Error) -> anyhow::Error {
    crate::write_error::in_repository(layout.root().as_std_path(), error)
}
