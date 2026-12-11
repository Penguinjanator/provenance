//! The storage reads of one review write through the public operations.
//!
//! Implementation aid: no Rule covers how many times a write reads the
//! storage. Over a network storage each read is one round trip, so these
//! tests show the reads of a create, a save and a decision. The counting
//! adapter wraps the memory adapter.

use provenance_core::{DispositionActor, Manifest, NodeType, RepoPathPrefix, ScopeId, StableId};
use provenance_store::operations::catalog::{
    invoke_typed, CreateRequirementResource, DecideRecordReview, Operation, PreparedContext,
    PreparedScope, UpdateRequirementResource,
};
use provenance_store::repository::{Repository, RepositoryIdentity};
use provenance_store::settings::Settings;
use provenance_store::storage::memory::{MemorySectionLock, MemoryStateStorage};
use provenance_store::storage::{
    PublishFailure, StateKey, StateStorage, StateView, StorageError, WriteSet,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// The memory adapter, with a count of the views that the engine reads.
#[derive(Debug)]
struct Counting {
    inner: MemoryStateStorage,
    reads: AtomicUsize,
}

impl StateStorage for Counting {
    fn read_view(&self) -> Result<StateView, StorageError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read_view()
    }

    fn publish(&self, writes: WriteSet) -> Result<(), PublishFailure> {
        self.inner.publish(writes)
    }
}

impl Counting {
    /// The reads since the last call.
    fn taken(&self) -> usize {
        self.reads.swap(0, Ordering::SeqCst)
    }
}

fn scope() -> ScopeId {
    ScopeId::new("default").unwrap()
}

/// A repository whose manifest declares the default scope and allowlists
/// the human reviewer `reviewer`.
pub fn repository() -> (tempfile::TempDir, Arc<Counting>, Repository) {
    let mut manifest = Manifest::default_with_scope(scope(), RepoPathPrefix::new("."));
    manifest.disposition_actor_ids = std::iter::once(DispositionActor::human("reviewer")).collect();
    let entries = BTreeMap::from([(
        StateKey::new("manifest.json").unwrap(),
        serde_json::to_vec(&manifest).unwrap(),
    )]);
    let storage = Arc::new(Counting {
        inner: MemoryStateStorage::new(entries),
        reads: AtomicUsize::new(0),
    });
    let root = tempfile::tempdir().unwrap();
    let working_tree =
        camino::Utf8PathBuf::from_path_buf(dunce::canonicalize(root.path()).unwrap()).unwrap();
    let identity = RepositoryIdentity::new(working_tree, scope(), Settings::default());
    let repository = Repository::with_storage(
        identity,
        storage.clone(),
        Arc::new(MemorySectionLock::default()),
        None,
    )
    .unwrap();
    (root, storage, repository)
}

async fn call<O: Operation>(repository: &Repository, request: serde_json::Value) -> O::Success
where
    O::Failure: std::fmt::Debug,
{
    let context = PreparedContext::for_scope(PreparedScope {
        repository: repository.clone(),
        requested_target: "selected".into(),
    });
    invoke_typed::<O>(context, serde_json::from_value(request).unwrap())
        .await
        .unwrap()
}

/// A create, a save and a decision each read the storage once for the
/// check that the manifest declares the scope, and once for the write.
#[tokio::test]
async fn each_review_write_reads_the_storage_once_after_the_scope_check() {
    let (_root, storage, repository) = repository();
    storage.taken();

    let created = call::<CreateRequirementResource>(
        &repository,
        json!({
            "actor": "agent", "id": "req_a", "statement": "The system stores records.",
            "description": null, "status": "discovery", "depends_on": [], "supersedes": [],
            "spawned_by": null, "origin_thread": null, "origin_message": null, "origin": null
        }),
    )
    .await;
    let create_reads = storage.taken();

    let saved = call::<UpdateRequirementResource>(
        &repository,
        json!({
            "actor": "agent", "expected_etag": created.edit.etag, "declared_by": null,
            "statement": "The system keeps records.", "description": null, "status": null,
            "clear_fields": [], "relationships": null, "id": "req_a"
        }),
    )
    .await;
    let save_reads = storage.taken();

    let proposal = saved.decision.pending.unwrap().proposal_id;
    call::<DecideRecordReview>(
        &repository,
        json!({
            "scope_id": "default", "record_kind": NodeType::Requirement,
            "record_id": StableId::new("req_a").unwrap(),
            "actor": {"identity_type": "human", "id": "reviewer"},
            "proposal_id": proposal, "decision": "rejected", "rationale": "Because"
        }),
    )
    .await;
    let decision_reads = storage.taken();

    assert_eq!(
        (create_reads, save_reads, decision_reads),
        (2, 2, 2),
        "reads of the create, the save and the decision"
    );
}
