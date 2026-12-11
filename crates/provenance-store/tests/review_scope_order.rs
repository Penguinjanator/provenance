//! Which refusal wins when a review write names a scope that the manifest
//! does not declare and its record or request is also wrong.
//!
//! Characterization: these tests pin the order of the checks before a
//! change of how a review write reads the state. No Rule covers the order.
//! The checks of the request alone come first; the scope check comes before
//! each check of the stored records. A refused write changes no key.

use crate::review_state_reads::repository;
use provenance_core::protocol::failure::OperationError;
use provenance_core::{Manifest, RepoPathPrefix, ScopeId};
use provenance_store::operations::catalog::{
    invoke_typed, CreateRequirementResource, DecideRecordReview, Operation, PreparedContext,
    PreparedScope, UpdateRequirementResource,
};
use provenance_store::state_store::StateStore;
use provenance_store::storage::{Atomicity, StateKey, StateStorage, WriteSet};
use provenance_store::write_error::WriteError;
use serde_json::{json, Value};

/// The kind, status and text of `error`, as the write operation frames it.
fn refusal(error: anyhow::Error) -> (Value, u16, String) {
    let text = format!("{error:#}");
    let error = WriteError(error);
    (serde_json::to_value(&error).unwrap(), error.status(), text)
}

fn unknown_scope() -> (Value, u16, String) {
    (
        json!({"kind": "unknown_scope"}),
        404,
        "unknown scope".to_owned(),
    )
}

/// Runs `write` on a store with the default scope only, and returns its
/// refusal. The stored state does not change.
fn refused<R>(write: impl FnOnce(&StateStore) -> anyhow::Result<R>) -> (Value, u16, String) {
    let (_root, storage, repository) = repository();
    let before = storage.read_view().unwrap();
    let Err(error) = write(&repository.store()) else {
        panic!("the write was not refused");
    };
    assert_eq!(
        storage.read_view().unwrap(),
        before,
        "a refused write changes no key"
    );
    refusal(error)
}

fn input<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_create_in_an_unknown_scope_that_refines_a_missing_record_is_an_unknown_scope() {
    let refused = refused(|store| {
        store.create_review_requirement(input(json!({
            "actor": "agent", "origin": null,
            "create": {
                "scope_id": "ghost", "id": "req_a", "statement": "The system stores records.",
                "status": "discovery", "refines": ["req_missing"], "depends_on": [],
                "supersedes": []
            }
        })))
    });
    assert_eq!(refused, unknown_scope());
}

#[test]
fn a_create_in_an_unknown_scope_with_no_actor_is_refused_for_the_actor() {
    let (body, status, text) = refused(|store| {
        store.create_review_requirement(input(json!({
            "actor": "", "origin": null,
            "create": {
                "scope_id": "ghost", "id": "req_a", "statement": "The system stores records.",
                "status": "discovery", "depends_on": [], "supersedes": []
            }
        })))
    });
    assert_eq!(body["kind"], "invalid_input", "{body}");
    assert_eq!((status, text.as_str()), (400, "actor must not be blank"));
}

#[test]
fn a_save_in_an_unknown_scope_of_a_missing_record_is_an_unknown_scope() {
    let refused = refused(|store| {
        store.save_requirement(input(json!({
            "actor": "agent", "expected_etag": "stale", "relationships": null,
            "update": {"scope_id": "ghost", "id": "req_missing", "statement": "Changed."}
        })))
    });
    assert_eq!(refused, unknown_scope());
}

#[test]
fn a_submission_in_an_unknown_scope_of_a_missing_record_is_an_unknown_scope() {
    let refused = refused(|store| {
        store.submit_record_review(input(json!({
            "scope_id": "ghost", "actor": "agent", "record_kind": "requirement",
            "record_id": "req_missing", "title": "Title", "summary": "Summary",
            "source_ids": [], "evidence_references": [], "builds_on": [],
            "revises": null, "expected_revision": null
        })))
    });
    assert_eq!(refused, unknown_scope());
}

#[test]
fn a_decision_in_an_unknown_scope_of_a_missing_submission_is_an_unknown_scope() {
    let refused = refused(|store| {
        store.decide_record_review(input(json!({
            "scope_id": "ghost", "actor": {"identity_type": "human", "id": "reviewer"},
            "proposal_id": "proposal_missing", "decision": "rejected", "rationale": "Because"
        })))
    });
    assert_eq!(refused, unknown_scope());
}

#[test]
fn a_withdrawal_in_an_unknown_scope_of_a_missing_submission_is_an_unknown_scope() {
    let refused = refused(|store| {
        store.withdraw_record_review(input(json!({
            "scope_id": "ghost", "actor": {"identity_type": "agent", "id": "agent"},
            "proposal_id": "proposal_missing"
        })))
    });
    assert_eq!(refused, unknown_scope());
}

/// Runs operation `O` on a repository whose manifest stops declaring its
/// selected scope after it opened, and returns its refusal. The stored
/// state does not change.
async fn refused_operation<O: Operation<Failure = OperationError<WriteError>>>(
    request: Value,
) -> (Value, u16, String) {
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
    refusal(error.0)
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
    let (body, status, text) = refusal(error.0);
    assert_eq!(
        (body, status, text.as_str()),
        (
            json!({"kind": "scope_mismatch"}),
            400,
            "request scope `other` does not match the selected scope `default`"
        )
    );
}
