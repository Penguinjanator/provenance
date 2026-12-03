//! Current document reconciliation, using the canonical bounded document read.
use super::file_events;
use super::frames::Frame;
use super::output::{Continuity, Document, OutputFrame};
use crate::RepositoryScope;
use provenance_core::protocol::{read_failure::ReadFailure, ReadDocumentQuery};
use provenance_macros::rule;
use provenance_store::{
    layout::ProvenanceLayout,
    operations::{queries, read_policy::ReadPolicy},
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(in crate::host) struct Baseline {
    records: BTreeMap<String, Value>,
    initialized: bool,
}

impl Baseline {
    /// Compares one complete document with the current baseline; no journal is stored.
    #[rule("rule_review_follow_reset")]
    pub async fn reconcile(
        &mut self,
        place: &RepositoryScope,
        root: &str,
        limit: usize,
        position: (&str, u64),
        reset: bool,
        selected: Option<&BTreeSet<String>>,
    ) -> anyhow::Result<Vec<OutputFrame>> {
        let (epoch, sequence) = position;
        let mut cursor = None;
        let mut current = BTreeMap::new();
        let mut ordered = Vec::new();
        let repository = place.open()?;
        loop {
            let page = queries::read_document(
                &repository,
                ReadPolicy::default(),
                ReadDocumentQuery {
                    id: root.to_owned(),
                    exclude_terminal: false,
                    cursor,
                    limit,
                },
            )
            .await?
            .result;
            let records = page
                .entries
                .iter()
                .map(serde_json::to_value)
                .collect::<Result<Vec<_>, _>>()?;
            for record in &records {
                let id = record_id(record)?;
                current.insert(id, record.clone());
            }
            cursor = page.next_cursor;
            ordered.extend(records);
            if cursor.is_none() {
                break;
            }
        }
        let full = reset || !self.initialized;
        let removed = self
            .records
            .keys()
            .filter(|id| {
                !current.contains_key(*id) && (full || selected.is_none_or(|ids| ids.contains(*id)))
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut frames = Vec::new();
        let records = ordered
            .into_iter()
            .filter(|record| {
                full || record_id(record).is_ok_and(|id| {
                    selected.is_none_or(|ids| ids.contains(&id))
                        && self.records.get(&id) != Some(record)
                })
            })
            .collect::<Vec<_>>();
        if full || !records.is_empty() || !removed.is_empty() {
            let document = Document {
                epoch: epoch.to_owned(),
                sequence,
                continuity: if full {
                    Continuity::Unknown
                } else {
                    Continuity::Current
                },
                records,
                removed_ids: removed,
            };
            frames.push(if reset {
                OutputFrame::Reset { document }
            } else {
                OutputFrame::State { document }
            });
        }
        self.initialized = true;
        if full || selected.is_none() {
            self.records = current;
        } else if let Some(ids) = selected {
            // A later page notice must still compare its IDs with the delivered baseline.
            for id in ids {
                if let Some(record) = current.get(id) {
                    self.records.insert(id.clone(), record.clone());
                } else {
                    self.records.remove(id);
                }
            }
        }
        Ok(frames)
    }
}

/// The client state of one review subscription: the delivered baseline and the last host
/// position. The CLI follow stream and the host delivery task use the same step.
pub(in crate::host) struct Follower {
    baseline: Baseline,
    epoch: String,
    sequence: u64,
    initialized: bool,
}

impl Follower {
    pub fn new(epoch: &str) -> Self {
        Self {
            baseline: Baseline::default(),
            epoch: epoch.to_owned(),
            sequence: 0,
            initialized: false,
        }
    }

    /// The last host position, for a disconnected or read-error frame.
    pub fn position(&self) -> (String, u64) {
        (self.epoch.clone(), self.sequence)
    }

    /// Reads current state for one host frame and returns the frames to deliver.
    pub async fn step(
        &mut self,
        place: &RepositoryScope,
        root: &str,
        limit: usize,
        frame: &Frame,
    ) -> anyhow::Result<Vec<OutputFrame>> {
        let (next_epoch, next_sequence) = frame.position();
        let reset = self.initialized
            && (matches!(frame, Frame::Reset { .. })
                || next_epoch != self.epoch
                || next_sequence != self.sequence + 1);
        next_epoch.clone_into(&mut self.epoch);
        self.sequence = next_sequence;
        if self.initialized
            && !reset
            && matches!(frame, Frame::Changed { .. } | Frame::Ready { .. })
        {
            return Ok(Vec::new());
        }
        let selected = match frame {
            Frame::Reviewed { scopes, .. } => Some(
                scopes
                    .iter()
                    .filter(|scope| scope.scope == place.scope)
                    .flat_map(|scope| scope.records.iter().map(|record| record.id.clone()))
                    .collect::<BTreeSet<_>>(),
            ),
            _ => None,
        };
        let position = (self.epoch.as_str(), self.sequence);
        let frames = self
            .baseline
            .reconcile(place, root, limit, position, reset, selected.as_ref())
            .await?;
        self.initialized = true;
        Ok(frames)
    }

    /// Reads current state for one host frame with [`Follower::step`]. When the read fails,
    /// it waits until the state files stop changing and reads once more, so a write that is
    /// only partly done gives no fault. Because the first step has already set the sequence,
    /// the second read sends a full document as a reset.
    pub async fn settled_step(
        &mut self,
        place: &RepositoryScope,
        root: &str,
        limit: usize,
        frame: &Frame,
    ) -> anyhow::Result<Vec<OutputFrame>> {
        let read = self.step(place, root, limit, frame).await;
        if settle_after(place, read.as_ref().err()).await {
            return self.step(place, root, limit, frame).await;
        }
        read
    }

    /// Reads the first full document at the Ready position. A page write that lands during
    /// the read moves the native sequence or makes a later page refuse; then the read runs
    /// again, at most three times, and after that the document goes out as a reset. A page
    /// write also makes a later page of the reset read refuse; then that read runs again, at
    /// most three times, because a reset must hold a complete document. When the page changes
    /// during each reset read, the start refuses with `CursorRevisionChanged`. The moved
    /// frames stay queued, so later steps also deliver their records.
    ///
    /// When the last read fails for another cause, it runs once more after the state files
    /// stop changing.
    #[rule("rule_review_notify_consistent_start")]
    pub async fn start(
        &mut self,
        place: &RepositoryScope,
        root: &str,
        limit: usize,
        ready: &Frame,
        moved: impl Fn() -> bool,
    ) -> anyhow::Result<Vec<OutputFrame>> {
        for _ in 0..3 {
            *self = Self::new(&self.epoch);
            if let Ok(frames) = self.step(place, root, limit, ready).await {
                if !moved() {
                    return Ok(frames);
                }
            }
        }
        let (epoch, sequence) = ready.position();
        let mut read = Err(ReadFailure::CursorRevisionChanged.into());
        // A count, not a time, bounds the reset reads: a large document takes long to read
        // once, and the caller holds the registration lock during each read.
        for _ in 0..RESET_READS {
            *self = Self::new(epoch);
            self.sequence = sequence;
            self.initialized = true;
            read = self
                .baseline
                .reconcile(place, root, limit, (epoch, sequence), true, None)
                .await;
            if !read.as_ref().is_err_and(revision_changed) {
                break;
            }
        }
        if settle_after(place, read.as_ref().err()).await {
            read = self
                .baseline
                .reconcile(place, root, limit, (epoch, sequence), true, None)
                .await;
        }
        read
    }
}

/// The number of reset reads before a start refuses because the page changed during each.
const RESET_READS: usize = 3;

/// A page write between two pages of one read makes the later page refuse.
pub(in crate::host) fn revision_changed(error: &anyhow::Error) -> bool {
    error.downcast_ref::<ReadFailure>() == Some(&ReadFailure::CursorRevisionChanged)
}

/// Waits until the state files stop changing when a read failed for another cause than a
/// page write between two pages, and returns whether the read must run again.
async fn settle_after(place: &RepositoryScope, failure: Option<&anyhow::Error>) -> bool {
    if failure.is_none_or(revision_changed) {
        return false;
    }
    let root = dunce::canonicalize(&place.root)
        .ok()
        .and_then(|root| camino::Utf8PathBuf::from_path_buf(root).ok())
        .unwrap_or_else(|| place.root.clone());
    file_events::settled(&ProvenanceLayout::new(root)).await;
    true
}

fn record_id(entry: &Value) -> anyhow::Result<String> {
    ["node", "thread", "message"]
        .iter()
        .find_map(|key| entry[*key]["id"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| anyhow::anyhow!("document entry has no record identity"))
}
