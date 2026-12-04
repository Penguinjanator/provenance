//! A catch-up read whose projection agrees with the canonical files holds
//! the publication lock only with other reads.

use super::super::comparison::test_stores;
use super::get_query;
use crate::cache::tests::fixtures::create_requirement;
use crate::operations::queries::records;
use crate::operations::read_policy::ReadPolicy;
use crate::operations::reader::answer;
use crate::storage::local::{LockMode, LockedPublicationFile};
use provenance_core::protocol::{StampPolicy, Stamped};
use provenance_core::RequirementStatus;
use provenance_macros::verifies;
use std::time::Duration;

async fn read(store: &test_stores::TestStore) -> Stamped<bool> {
    let repository = store.repository();
    let read = answer(&repository, ReadPolicy::default(), |ctx| {
        Box::pin(async move { Ok(records::get(ctx, get_query("req_overtime")).await?.found) })
    });
    tokio::time::timeout(Duration::from_secs(20), read)
        .await
        .expect("the read answers")
        .unwrap()
}

#[tokio::test]
#[verifies("rule_current_projection_answers_under_the_shared_lock", examples)]
async fn a_current_read_answers_beside_a_different_read() {
    let store = test_stores::seeded_queries();
    let first = read(&store).await;

    let other =
        LockedPublicationFile::lock(&store.layout().publication_lock_path(), LockMode::Shared)
            .unwrap();
    let beside = read(&store).await;
    drop(other);

    assert!(beside.result);
    assert_eq!(beside.stamp.policy, StampPolicy::CatchUp);
    assert_eq!(beside.stamp.serial, first.stamp.serial);
    assert_eq!(beside.freshness_error, None);
}

#[tokio::test]
#[verifies("rule_current_projection_answers_under_the_shared_lock", examples)]
async fn an_edit_then_a_read_commits_one_revision() {
    let store = test_stores::seeded_queries();
    let first = read(&store).await;
    create_requirement(
        &store.state_store(),
        &store.scope,
        "req_shared_edit",
        RequirementStatus::Active,
    );
    let caught_up = read(&store).await;
    let again = read(&store).await;
    assert_eq!(caught_up.stamp.serial, first.stamp.serial + 1);
    assert_eq!(again.stamp.serial, caught_up.stamp.serial);
    assert_eq!(caught_up.freshness_error, None);
}
