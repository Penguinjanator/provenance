//! A copy of the graph of a hosted project, which a pull writes.
//!
//! The copy is the state directory of a repository and the file
//! `.provenance/remote.json`, which names the project address and the
//! revision of the copy. A repository with that file opens over the
//! read-only adapter: a read runs as on a repository whose files hold its
//! graph, and each write is refused with `remote_graph` and a text that
//! names the hosted MCP address and the file route of the project. A
//! repository without that file opens as before.

use crate::layout::ProvenanceLayout;
use crate::storage::local::LocalStateStorage;
use crate::storage::read_only::ReadOnlyStorage;
use crate::storage::{Atomicity, Revision, StateKey, StateStorage, WriteSet};
use crate::write_error::WriteFailure;
use base64::Engine as _;
use camino::{Utf8Path, Utf8PathBuf};
use provenance_macros::rule;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

mod first_copy;
#[cfg(test)]
mod tests;

/// The file that marks a copy, below the `.provenance` directory.
const MARKER: &str = "remote.json";

/// The project of a copy, and the revision that its state directory holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteCopy {
    project: String,
    /// Absent while the first pull of the copy writes its state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
}

impl RemoteCopy {
    /// The copy of the repository at `root`, or `None` for a repository
    /// that keeps its graph in its own files.
    pub fn read(root: &Utf8Path) -> anyhow::Result<Option<Self>> {
        Self::of(&ProvenanceLayout::new(root))
    }

    fn of(layout: &ProvenanceLayout) -> anyhow::Result<Option<Self>> {
        let path = marker_path(layout);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(crate::refusal::caused(error, format!("read {path}")));
            }
        };
        serde_json::from_slice(&bytes).map(Some).map_err(|error| {
            crate::refusal::fault!("{path} is not a copy marker of a hosted project: {error}")
        })
    }

    /// The project address, such as `https://<host>/projects/<p>`.
    pub fn project(&self) -> &str {
        &self.project
    }

    /// The revision of the state that the copy holds.
    pub fn revision(&self) -> Option<&str> {
        self.revision.as_deref()
    }

    /// The refusal of a write to the copy: `remote_graph`, with a text that
    /// names the hosted MCP address and the file route of the project.
    pub fn refusal(&self) -> anyhow::Error {
        let project = &self.project;
        let message = format!(
            "this repository holds a copy of the hosted project {project}, and the CLI does not \
             change the copy. Write through the hosted MCP address {project}/mcp. To add a file \
             Source, send the file through the file route {project}/files. Then run \
             `provenance pull --project {project}` to update the copy."
        );
        crate::refusal::refuse!(
            (WriteFailure::RemoteGraph {
                project: project.clone(),
                message: message.clone(),
            }),
            "{message}"
        )
    }

    /// The revision of the state files of the repository at `root`: the
    /// revision that a pull asks the project to compare.
    pub fn files_revision(root: &Utf8Path) -> anyhow::Result<String> {
        let storage = LocalStateStorage::new(ProvenanceLayout::new(root));
        Ok(storage.read_view()?.revision().as_str().to_owned())
    }
}

fn marker_path(layout: &ProvenanceLayout) -> Utf8PathBuf {
    layout.provenance_dir().join(MARKER)
}

/// The refusal of each write to the repository of `layout` when it holds a
/// copy: `remote_graph`, with the project address. Each write path of a
/// command and of the MCP server takes this refusal, through the storage of
/// `storage_of` or through `refuse_writes`. `merge-jsonl` is a file tool for
/// git: it writes the file that git names and does not read the marker.
#[rule("rule_copy_refuses_each_write")]
fn write_refusal(
    layout: &ProvenanceLayout,
) -> anyhow::Result<Option<impl Fn() -> anyhow::Error + Send + Sync + 'static>> {
    Ok(RemoteCopy::of(layout)?.map(|copy| move || copy.refusal()))
}

/// Refuses a write to the repository of `layout` when it holds a copy.
pub fn refuse_writes(layout: &ProvenanceLayout) -> anyhow::Result<()> {
    write_refusal(layout)?.map_or(Ok(()), |refusal| Err(refusal()))
}

/// The storage of the repository of `layout`, and whether it is the local
/// adapter: the read-only adapter over the local one for a copy.
pub(crate) fn storage_of(
    layout: &ProvenanceLayout,
) -> anyhow::Result<(Arc<dyn StateStorage>, bool)> {
    let local = Arc::new(LocalStateStorage::new(layout.clone()));
    Ok(match write_refusal(layout)? {
        None => (local, true),
        Some(refusal) => (Arc::new(ReadOnlyStorage::new(local, refusal)), false),
    })
}

/// The state that a hosted project answered, checked against its revision.
#[derive(Debug)]
pub struct PulledState {
    revision: Revision,
    entries: BTreeMap<StateKey, Vec<u8>>,
}

/// The state wire document of a read: each key with its bytes in base64.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireState {
    revision: String,
    entries: BTreeMap<String, String>,
}

impl PulledState {
    /// Reads the state wire document `{revision, entries}`. A key that is
    /// not a state key, bytes that are not base64, a state with no
    /// manifest and a revision that is not the digest of the entries are
    /// refused.
    pub fn from_wire(body: &[u8]) -> anyhow::Result<Self> {
        let wire: WireState = serde_json::from_slice(body).map_err(|error| {
            crate::refusal::fault!("the state document does not parse: {error}")
        })?;
        let mut entries = BTreeMap::new();
        for (key, bytes) in wire.entries {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&bytes)
                .map_err(|error| {
                    crate::refusal::fault!("the bytes of state key `{key}` are not base64: {error}")
                })?;
            entries.insert(StateKey::new(key)?, bytes);
        }
        if !entries.contains_key(&manifest_key()) {
            return Err(crate::refusal::fault!(
                "the state document has no manifest.json"
            ));
        }
        let revision = Revision::of(&entries);
        if revision.as_str() != wire.revision {
            return Err(crate::refusal::fault!(
                "the state document names revision {} but its entries are revision {}",
                wire.revision,
                revision.as_str()
            ));
        }
        Ok(Self { revision, entries })
    }

    /// The revision of the state.
    pub fn revision(&self) -> &str {
        self.revision.as_str()
    }
}

fn manifest_key() -> StateKey {
    StateKey::new("manifest.json").expect("the manifest key is valid")
}

/// What a pull changed in the copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The keys that the pull put.
    pub written: usize,
    /// The keys that the pull deleted.
    pub removed: usize,
}

/// Writes `state` as the copy of `project` in the repository at `root`.
///
/// The keys land as one whole set in the publication section, so a failed
/// write keeps the last copy. The checks of a first pull, the marker and
/// the set all run in that section. The marker names the project before
/// the first key of a new copy lands, and names the revision after the set
/// lands. When the set of a first pull does not land, the pull removes the
/// marker and the `.gitignore` that it wrote. When the set lands and the
/// marker write after it fails, the marker keeps no revision: the copy
/// refuses writes, and the next pull completes it. A repository that keeps
/// its graph in its own files is refused, and nothing changes in it.
#[rule("rule_pull_writes_one_set")]
pub fn install(root: &Utf8Path, project: &str, state: &PulledState) -> anyhow::Result<Installed> {
    let layout = ProvenanceLayout::new(root);
    crate::publication::with_repository_publication(&layout, |_| {
        let installed = if RemoteCopy::of(&layout)?.is_some() {
            land(&layout, state)?
        } else {
            first_copy::ensure_place(&layout)?;
            let written = first_copy::begin(&layout, project)?;
            // A publish that fails lands no key, so the undo removes only
            // the files of `begin`.
            land(&layout, state).inspect_err(|_| written.undo(&layout))?
        };
        write_marker(
            &layout,
            &RemoteCopy {
                project: project.to_owned(),
                revision: Some(state.revision().to_owned()),
            },
        )?;
        Ok(installed)
    })
}

/// Lands the keys of `state` that the state directory does not hold, and
/// deletes the keys that `state` does not hold.
fn land(layout: &ProvenanceLayout, state: &PulledState) -> anyhow::Result<Installed> {
    let storage = LocalStateStorage::new(layout.clone());
    let current = storage.read_view()?;
    let mut writes = WriteSet::new(Atomicity::WholeSet);
    let mut installed = Installed {
        written: 0,
        removed: 0,
    };
    for key in current.entries().keys() {
        if !state.entries.contains_key(key) {
            writes = writes.delete(key.clone());
            installed.removed += 1;
        }
    }
    for (key, bytes) in &state.entries {
        if current.get(key) != Some(bytes.as_slice()) {
            writes = writes.put(key.clone(), bytes.clone());
            installed.written += 1;
        }
    }
    if writes.key_count() > 0 {
        storage
            .publish(writes.on_base(Arc::new(current)))
            .map_err(crate::write_error::publish_failure)?;
    }
    Ok(installed)
}

fn write_marker(layout: &ProvenanceLayout, copy: &RemoteCopy) -> anyhow::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(copy)?;
    bytes.push(b'\n');
    crate::storage::local::durability::write_synced_state_file(layout, &marker_path(layout), &bytes)
}
