//! The stop of a CLI write at a point of its publish that the test sees from
//! outside the write process.
//!
//! A write of two keys or more publishes through a transaction directory and
//! a publication marker. The order of these steps and the phases of the
//! marker are in `provenance_store::storage::local::whole_set::land`. A write
//! of one key writes a temporary file in the cache, syncs it, and renames it
//! onto the key (`durability::write_synced_state_file`); the store tells its
//! name with `is_state_temporary_name`. The test lists the directory of the
//! transactions, the directory of the marker and the cache, and kills the
//! write process when it sees the point of the stop. A one-key write has one
//! point: its temporary file appears in the cache. The rename comes one file
//! sync later, so the kill can land before or after it. That file can live
//! for less time than the gap between two looks, so the test also gets the
//! file events of the cache: they stay in their queue after the rename, so
//! the test sees the point even then. A kill does not let the process remove
//! its transaction, its marker or its temporary file. So after the kill,
//! these entries, the phase of the marker and the live state tell where the
//! stop landed. The exit status tells if the kill stopped the write: a write
//! that exited before the kill with no answer is a fault of the product, so
//! its case breaks L0. On Windows, a pause holds a write of two keys or more
//! at the rename of its live state, so that a stop after the marker lands
//! before the install (`stop_pause.rs`).

use super::{answer, answered, done, effect, layer, note_no_answer, parse, request, Running};
use crate::fixture::state_entries;
use provenance_simulation::generate::Task;
use provenance_simulation::{stats, Done};
use provenance_store::layout::ProvenanceLayout;
use provenance_store::storage::StateKey;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

#[path = "stop_watch.rs"]
mod watch;
pub use watch::Watch;

/// The time between two looks at the disk. The wait sleeps between its
/// looks, so that it does not keep a core busy.
const LOOK_INTERVAL: Duration = Duration::from_micros(100);

/// The state of a repository, or the error of its read.
pub type Entries = Result<BTreeMap<StateKey, Vec<u8>>, String>;

/// Each file below a directory, with its bytes. A read of the state as
/// [`Entries`] does not show a file that is not a state key, so the probe
/// also compares the files.
pub type Files = BTreeMap<PathBuf, Vec<u8>>;

/// A point of the publish where a stop kills the write process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Point {
    /// The transaction of the write appears, or the temporary file of a
    /// one-key write appears in the cache.
    First,
    /// The publication marker appears while the transaction of the write
    /// exists. A one-key write has no second point: the stop kills it at
    /// its first point.
    Second,
}

impl Point {
    /// The point of a stop at `at`: an even `at` gives the first point, an
    /// odd `at` the second point.
    pub const fn of(at: u8) -> Self {
        if at.is_multiple_of(2) {
            Self::First
        } else {
            Self::Second
        }
    }
}

/// The entry that the write made and that the test saw.
pub enum Made {
    /// The transaction of a write of two keys or more.
    Transaction(PathBuf),
    /// The temporary file of a one-key write, in the cache.
    Temporary(PathBuf),
}

/// Where a stop landed in the publish of its write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    /// The transaction of the write stays and no marker is there, so no
    /// live file changed.
    BeforeMarker,
    /// The marker names the transaction of the write, and the install of
    /// the new state is not complete: the next section entry completes it.
    BeforeInstall,
    /// The new state is installed: the marker says so, or the write removed
    /// its transaction and its marker.
    AfterInstall,
    /// The temporary file of the key is in the cache; the key did not
    /// change.
    BeforeRename,
    /// The key has its new bytes; the write did not answer.
    AfterRename,
}

/// A stop that killed its write before the write gave its answer.
pub struct Landed {
    pub landing: Landing,
    /// The transaction of the write, or the temporary file of a one-key
    /// write.
    pub made: PathBuf,
    /// The state before the write started.
    pub before: Entries,
    /// The files below the state directory and their bytes, before the
    /// write started and after the kill.
    pub files: (Files, Files),
    /// A live state is there after the kill.
    pub live_state: bool,
    /// Each key that the change list of the transaction names, read after
    /// the kill, with its new bytes, or `None` for a delete.
    pub changes: BTreeMap<String, Option<Vec<u8>>>,
}

/// What a stop that a case drew did.
pub enum Stop {
    /// No write of the engine waited, so the stop had no write to kill.
    NoWrite,
    /// The simulation sent no process for the write: the CLI layer has no
    /// route for it, or the read of its etag refused.
    NotSent,
    /// The stop killed the write before its answer.
    Landed(Landed),
    /// The write gave its answer before the kill. `before` is the state
    /// before the write started.
    Answered { before: Entries },
    /// The write ended before the test saw a point. When it gave no
    /// answer, its case breaks L0.
    Ended,
    /// The write reached its point and exited with no answer before the
    /// kill, so its case breaks L0.
    Exited,
    /// The write did not end in the process limit, so its case breaks L0.
    Limit,
}

const BEFORE_MARKER: &str = "stops before the marker";
const BEFORE_INSTALL: &str = "stops after the marker and before the install";
const AFTER_INSTALL: &str = "stops after the install and before the answer";
const BEFORE_RENAME: &str = "stops before the rename of the key";
const AFTER_RENAME: &str = "stops after the rename of the key and before the answer";
const NO_LIVE_STATE: &str = "stops that left no live state";
const ANSWERED: &str = "stops after the answer";
const ENDED: &str = "stops of a write that ended before the test saw a point";
const EXITED: &str = "stops of a write that exited with no answer";
const UNSENT: &str = "stops of a write that the simulation did not send";
const NO_WRITE: &str = "stops with no waiting write of the engine";
const LIMIT: &str = "stops of a write that did not end in its limit";

/// Each row of the job summary that counts stops.
const ROWS: [&str; 12] = [
    BEFORE_MARKER,
    BEFORE_INSTALL,
    AFTER_INSTALL,
    BEFORE_RENAME,
    AFTER_RENAME,
    NO_LIVE_STATE,
    ANSWERED,
    ENDED,
    EXITED,
    UNSENT,
    NO_WRITE,
    LIMIT,
];

impl Stop {
    /// The row of the job summary that counts this stop. It also tells what
    /// the stop did.
    pub const fn row(&self) -> &'static str {
        match self {
            Self::NoWrite => NO_WRITE,
            Self::NotSent => UNSENT,
            Self::Landed(landed) => match landed.landing {
                Landing::BeforeMarker => BEFORE_MARKER,
                Landing::BeforeInstall => BEFORE_INSTALL,
                Landing::AfterInstall => AFTER_INSTALL,
                Landing::BeforeRename => BEFORE_RENAME,
                Landing::AfterRename => AFTER_RENAME,
            },
            Self::Answered { .. } => ANSWERED,
            Self::Ended => ENDED,
            Self::Exited => EXITED,
            Self::Limit => LIMIT,
        }
    }

    /// Counts the stop in the job summary.
    pub fn count(&self) {
        stats::add(&layer(), self.row(), 1);
        if let Self::Landed(landed) = self {
            stats::add(&layer(), NO_LIVE_STATE, u64::from(!landed.live_state));
        }
    }
}

/// Adds 0 to each stop row, so that the rows show on a night with no stop.
pub fn count_none() {
    for row in ROWS {
        stats::add(&layer(), row, 0);
    }
}

/// Runs the write of `task` alone on the repository at `root`, with the
/// layout `layout`, and kills it when it reaches the point of a stop at
/// `at`. Gives what the write did, when the simulation sent it, and what the
/// stop did.
pub fn run_stopped(
    root: &Path,
    layout: &ProvenanceLayout,
    task: &Task,
    at: u8,
) -> (Option<Done>, Stop) {
    let request = match request(root, task) {
        None => return (None, Stop::NotSent),
        Some(Err(refusal)) => return (Some(done(task, Err(refusal), false)), Stop::NotSent),
        Some(Ok(request)) => request,
    };
    let what = format!("write {}", request.path);
    let before = state_entries(root);
    let files_before = files(layout.state_dir().as_std_path());
    let point = Point::of(at);
    let mut watch = Watch::new(layout, point);
    let mut running = Running::start(request.spawn(root));
    let Some(made) = watch.reach(&mut running, point) else {
        drop(watch);
        let output = match running.wait(&what) {
            Ok(output) => output,
            Err(text) => return (Some(done(task, Err(text), false)), Stop::Limit),
        };
        note_no_answer(&output, &what);
        let result = answer(&output).and_then(|data| effect(task, &request, &data));
        return (Some(done(task, result, false)), Stop::Ended);
    };
    match end(running, watch, &what) {
        End::Answered(output) => {
            let result = if output.stdout.is_empty() {
                answer(&output)
            } else {
                Ok(parse(&output.stdout)["data"].clone())
            };
            let result = result.and_then(|data| effect(task, &request, &data));
            return (Some(done(task, result, false)), Stop::Answered { before });
        }
        End::Exited(output) => {
            let result = answer(&output).and_then(|data| effect(task, &request, &data));
            return (Some(done(task, result, false)), Stop::Exited);
        }
        End::Killed => {}
    }
    let landing = match &made {
        Made::Transaction(transaction) => landing(layout, transaction),
        Made::Temporary(temporary) if temporary.exists() => Landing::BeforeRename,
        Made::Temporary(_) => Landing::AfterRename,
    };
    let changes = match &made {
        Made::Transaction(transaction) => changes(layout, transaction),
        Made::Temporary(_) => BTreeMap::new(),
    };
    let landed = Landed {
        landing,
        made: match made {
            Made::Transaction(path) | Made::Temporary(path) => path,
        },
        before,
        files: (files_before, files(layout.state_dir().as_std_path())),
        live_state: layout.state_dir().exists(),
        changes,
    };
    (
        Some(done(task, Err("stopped".into()), true)),
        Stop::Landed(landed),
    )
}

/// How a write that reached the point of its stop ended.
pub enum End {
    /// The write gave its answer before the kill.
    Answered(Output),
    /// The write exited with no answer before the kill, so its case breaks
    /// L0.
    Exited(Output),
    /// The kill stopped the write before its answer.
    Killed,
}

/// Kills the write `running` that reached the point of its stop, drops its
/// watch `watch`, and tells how it ended. The exit status decides, not the
/// time when the test saw the point: a write can exit after the test saw its
/// point and before the kill. The watch drops after the kill, so a write
/// that waits for the pause ends.
pub fn end(running: Running, watch: Watch<'_>, what: &str) -> End {
    let (output, exited) = running.kill(what, || drop(watch));
    if answered(&output) {
        End::Answered(output)
    } else if exited {
        note_no_answer(&output, what);
        End::Exited(output)
    } else {
        End::Killed
    }
}

/// Where the stop of the write with the transaction `transaction` landed,
/// read after the kill.
fn landing(layout: &ProvenanceLayout, transaction: &Path) -> Landing {
    let bytes = match std::fs::read(layout.publication_marker_path()) {
        Ok(bytes) => bytes,
        // With no marker, the transaction stays only before the marker: the
        // write removes its transaction before its marker.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return if transaction.exists() {
                Landing::BeforeMarker
            } else {
                Landing::AfterInstall
            };
        }
        Err(error) => panic!("the marker does not read: {error}"),
    };
    let marker = parse(&bytes);
    let named = marker["transaction_dir"].as_str().map(Path::new);
    assert_eq!(
        named.and_then(Path::file_name),
        transaction.file_name(),
        "the marker {marker} does not name the transaction of the stopped write"
    );
    // The write installs its files in the phase `installing`, and writes the
    // phase `published` after the last one.
    match marker["phase"].as_str() {
        Some("installing") => Landing::BeforeInstall,
        Some("published") => Landing::AfterInstall,
        _ => panic!("the marker {marker} has no phase that the test knows"),
    }
}

/// Each key that the change list of `transaction` names, with the bytes of
/// a put: its staged file, or the live file when the install moved it. A
/// delete has `None`. With no change list, there is no key.
fn changes(layout: &ProvenanceLayout, transaction: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let Ok(bytes) = std::fs::read(transaction.join("changes.json")) else {
        return BTreeMap::new();
    };
    let list = parse(&bytes);
    let keys = |field: &str| -> Vec<String> {
        list[field]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["key"].as_str().or_else(|| entry.as_str()))
            .map(str::to_owned)
            .collect()
    };
    let puts = keys("puts").into_iter().map(|key| {
        let staged = std::fs::read(transaction.join("staged").join(&key));
        let bytes = staged
            .or_else(|_| std::fs::read(layout.state_dir().join(&key).as_std_path()))
            .expect("the bytes of a put are staged or installed");
        (key, Some(bytes))
    });
    let deletes = keys("deletes").into_iter().map(|key| (key, None));
    puts.chain(deletes).collect()
}

/// Each file below `directory` with its bytes, or none when it does not
/// exist.
fn files(directory: &Path) -> Files {
    let mut found = Files::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            found.extend(files(&path));
        } else if let Ok(bytes) = std::fs::read(&path) {
            found.insert(path, bytes);
        }
    }
    found
}
