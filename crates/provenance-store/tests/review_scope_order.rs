//! Which refusal wins when a scoped write names a scope that the manifest
//! does not declare and its record or request is also wrong.
//!
//! Characterization: these tests pin the order of the checks and the answer
//! that a user sees, through the operations. No Rule covers the order. The
//! scope check comes before each check of the stored records. A refused
//! write changes no key.

use crate::review_state_reads::repository;
use provenance_core::protocol::failure::OperationError;
use provenance_core::{Manifest, RepoPathPrefix, ScopeId};
use provenance_store::layout::ProvenanceLayout;
use provenance_store::operations::catalog::{
    invoke_typed, ClaimQuestion, CreateRequirementResource, DecideRecordReview, Operation,
    PreparedContext, PreparedScope, UpdateRequirementResource, WriteDiscussion,
};
use provenance_store::repository::Repository;
use provenance_store::storage::{Atomicity, StateKey, StateStorage, WriteSet};
use provenance_store::write_error::WriteError;
use serde_json::{json, Value};

/// The answer body and status of `error`, as a CLI or API user sees them.
fn refusal(error: &WriteError) -> (Value, u16) {
    (serde_json::to_value(&error).unwrap(), error.status())
}

fn unknown_scope() -> (Value, u16) {
    (json!({"kind": "unknown_scope"}), 404)
}

fn input<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

/// Runs operation `O` on a repository whose manifest stops declaring its
/// selected scope after it opened, and returns its refusal. The stored
/// state does not change.
async fn refused_operation<O: Operation<Failure = OperationError<WriteError>>>(
    request: Value,
) -> (Value, u16) {
    let (_root, storage, repository) = repository();
    let manifest =
        Manifest::default_with_scope(ScopeId::new("other").unwrap(), RepoPathPrefix::new("other"));
    storage
        .publish(WriteSet::new(Atomicity::WholeSet).put(
            StateKey::new("manifest.json").unwrap(),
            serde_json::to_vec(&manifest).unwrap(),
        ))
        .unwrap();
    let before = storage.read_view().unwrap();
    let context = PreparedContext::for_scope(PreparedScope {
        repository,
        requested_target: "selected".into(),
    });
    let Err(error) = invoke_typed::<O>(context, input(request)).await else {
        panic!("the write was not refused");
    };
    assert_eq!(
        storage.read_view().unwrap(),
        before,
        "a refused write changes no key"
    );
    let OperationError::Handler(error) = error else {
        panic!("expected a write refusal");
    };
    refusal(&error)
}

#[tokio::test]
async fn an_operation_create_with_no_actor_in_an_undeclared_scope_is_an_unknown_scope() {
    let refused = refused_operation::<CreateRequirementResource>(json!({
        "actor": "", "id": "req_a", "statement": "The system stores records.",
        "description": null, "status": "discovery", "refines": ["req_missing"],
        "depends_on": [], "supersedes": [], "spawned_by": null, "origin_thread": null,
        "origin_message": null, "origin": null
    }))
    .await;
    assert_eq!(refused, unknown_scope());
}

#[tokio::test]
async fn an_operation_save_of_a_missing_record_in_an_undeclared_scope_is_an_unknown_scope() {
    let refused = refused_operation::<UpdateRequirementResource>(json!({
        "actor": "agent", "expected_etag": "stale", "declared_by": null,
        "statement": "Changed.", "description": null, "status": null,
        "clear_fields": [], "relationships": null, "id": "req_missing"
    }))
    .await;
    assert_eq!(refused, unknown_scope());
}

#[tokio::test]
async fn an_operation_decision_for_another_scope_in_an_undeclared_scope_is_an_unknown_scope() {
    let refused = refused_operation::<DecideRecordReview>(json!({
        "scope_id": "other", "record_kind": "requirement", "record_id": "req_missing",
        "actor": {"identity_type": "human", "id": "reviewer"},
        "proposal_id": "proposal_missing", "decision": "rejected", "rationale": "Because"
    }))
    .await;
    assert_eq!(refused, unknown_scope());
}

/// A decision for another scope in a declared scope is a scope mismatch,
/// which comes before every check of the stored records.
#[tokio::test]
async fn an_operation_decision_for_another_scope_of_a_missing_submission_is_a_scope_mismatch() {
    let (_root, storage, repository) = repository();
    let before = storage.read_view().unwrap();
    let context = PreparedContext::for_scope(PreparedScope {
        repository,
        requested_target: "selected".into(),
    });
    let request = json!({
        "scope_id": "other", "record_kind": "requirement", "record_id": "req_missing",
        "actor": {"identity_type": "human", "id": "reviewer"},
        "proposal_id": "proposal_missing", "decision": "rejected", "rationale": "Because"
    });
    let error = invoke_typed::<DecideRecordReview>(context, input(request))
        .await
        .unwrap_err();
    assert_eq!(storage.read_view().unwrap(), before);
    let OperationError::Handler(error) = error else {
        panic!("expected a write refusal");
    };
    assert_eq!(refusal(&error), (json!({"kind": "scope_mismatch"}), 400));
}

#[tokio::test]
async fn an_operation_reply_to_a_missing_discussion_in_an_undeclared_scope_is_an_unknown_scope() {
    let refused = refused_operation::<WriteDiscussion>(json!({
        "scope_id": "default", "parent": {"node_type": "requirement", "node_id": "req_missing"},
        "actor": "agent", "declared_by": null,
        "action": {"kind": "reply", "discussion_id": "missing", "expected_version": 1,
                   "role": "user", "body": "A reply"}
    }))
    .await;
    assert_eq!(refused, unknown_scope());
}

#[tokio::test]
async fn an_operation_claim_of_a_missing_question_in_an_undeclared_scope_is_an_unknown_scope() {
    let refused = refused_operation::<ClaimQuestion>(json!({
        "scope_id": "default", "id": "question_missing", "actor": "agent"
    }))
    .await;
    assert_eq!(refused, unknown_scope());
}

/// A write on a local repository whose publication lock cannot be opened
/// gives a cause with the path of the lock relative to the repository root.
#[tokio::test]
async fn an_operation_that_cannot_enter_the_write_section_gives_the_lock_path_in_the_repository() {
    let root = tempfile::tempdir().unwrap();
    let layout = ProvenanceLayout::new(root.path().to_str().unwrap());
    std::fs::create_dir_all(layout.state_dir()).unwrap();
    let manifest =
        Manifest::default_with_scope(ScopeId::new("default").unwrap(), RepoPathPrefix::new("."));
    std::fs::write(
        layout.manifest_path(),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    let repository = Repository::open(root.path(), "default").unwrap();
    // A directory in place of the lock file: the lock cannot be opened.
    let lock = layout.publication_lock_path();
    if lock.exists() {
        std::fs::remove_file(&lock).unwrap();
    }
    std::fs::create_dir_all(&lock).unwrap();
    let context = PreparedContext::for_scope(PreparedScope {
        repository,
        requested_target: "selected".into(),
    });
    let request = json!({
        "actor": "agent", "id": "req_a", "statement": "The system stores records.",
        "description": null, "status": "discovery", "refines": [], "depends_on": [],
        "supersedes": [], "spawned_by": null, "origin_thread": null,
        "origin_message": null, "origin": null
    });
    let Err(OperationError::Handler(error)) =
        invoke_typed::<CreateRequirementResource>(context, input(request)).await
    else {
        panic!("expected a write refusal");
    };
    let (body, status) = refusal(&error);
    assert_eq!((body["kind"].as_str(), status), (Some("write_failed"), 500));
    let cause = body["cause"].as_str().unwrap_or_default();
    assert!(
        cause.starts_with(
            "open publication lock .provenance/cache/locks/repository.publication.lock: "
        ),
        "{body}"
    );
}
