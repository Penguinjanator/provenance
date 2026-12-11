//! The search operation through the read operations port: the request and
//! the answer of `search` that the route `GET /<family>?query=search` runs.

use crate::memory::scope;
use crate::{read, repository};
use provenance_core::{ResolutionStatus, StableId};
use provenance_macros::verifies;
use provenance_store::cache::catch_up_in_publish;
use provenance_store::state_store::CreateResolutionInput;
use serde_json::{json, Value};

/// The ids of the records of a search answer, in their order.
fn found(answer: &Value) -> Vec<&str> {
    answer["nodes"]
        .as_array()
        .unwrap_or_else(|| panic!("no records in {answer}"))
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect()
}

#[verifies("rule_porcelain_search_crosses_kinds", examples)]
#[tokio::test]
async fn a_search_finds_records_of_each_kind_by_text() {
    let (_root, repository, _) = repository().await;
    catch_up_in_publish(&repository).await.unwrap();

    let answer = read(&repository, "search", json!({ "text": "Share Link" })).await;

    assert_eq!(answer["operation"], "search", "{answer}");
    assert_eq!(
        found(&answer),
        [
            "source_expiry",
            "req_expiry",
            "res_expiry",
            "rule_expiry",
            "q_expiry"
        ],
        "{answer}"
    );
    assert_eq!(answer["has_more"], false, "{answer}");
    assert_eq!(answer["next_cursor"], Value::Null, "{answer}");
}

#[verifies("rule_search_page_with_more_holds_a_record", examples)]
#[tokio::test]
async fn a_search_with_no_match_gives_one_empty_page() {
    let (_root, repository, _) = repository().await;
    catch_up_in_publish(&repository).await.unwrap();

    let answer = read(
        &repository,
        "search",
        json!({ "text": "no record holds this text" }),
    )
    .await;

    assert_eq!(found(&answer), Vec::<&str>::new(), "{answer}");
    assert_eq!(answer["has_more"], false, "{answer}");
    assert_eq!(answer["next_cursor"], Value::Null, "{answer}");
}

#[verifies("rule_porcelain_search_text_optional", examples)]
#[tokio::test]
async fn a_search_with_no_text_finds_records_by_the_filters() {
    let (_root, repository, _) = repository().await;
    catch_up_in_publish(&repository).await.unwrap();

    let answer = read(
        &repository,
        "search",
        json!({ "node_types": ["rule", "question"], "exclude_terminal": true }),
    )
    .await;

    assert_eq!(found(&answer), ["rule_expiry", "q_expiry"], "{answer}");
    assert_eq!(answer["has_more"], false, "{answer}");
}

#[verifies("rule_porcelain_search_predicates_intersect", examples)]
#[tokio::test]
async fn the_kind_and_lifecycle_filters_narrow_a_search() {
    let (_root, repository, _) = repository().await;
    repository
        .store()
        .create_resolution(rejected("res_rejected_link"))
        .unwrap();
    catch_up_in_publish(&repository).await.unwrap();

    let kinds = read(
        &repository,
        "search",
        json!({ "text": "share link", "node_types": ["resolution", "question"] }),
    )
    .await;
    assert_eq!(
        found(&kinds),
        ["res_expiry", "res_rejected_link", "q_expiry"],
        "{kinds}"
    );

    let live = read(
        &repository,
        "search",
        json!({
            "text": "share link",
            "node_types": ["resolution"],
            "exclude_terminal": true,
        }),
    )
    .await;
    assert_eq!(found(&live), ["res_expiry"], "{live}");
}

/// A rejected Resolution `id` whose title holds the text "share link".
fn rejected(id: &str) -> CreateResolutionInput {
    CreateResolutionInput {
        scope_id: scope(),
        id: StableId::new(id).unwrap(),
        title: "Keep share links open".into(),
        requirement_ids: vec![StableId::new("req_expiry").unwrap()],
        supersedes: Vec::new(),
        position: "Share links do not expire.".into(),
        rationale: "An old link must stay usable.".into(),
        status: ResolutionStatus::Rejected,
        context: None,
        inputs: Vec::new(),
        made_by: None,
        approved_by: None,
        approved_at: None,
        origin_thread: None,
        origin_message: None,
    }
}

#[verifies("rule_search_page_with_more_holds_a_record", examples)]
#[tokio::test]
async fn the_limit_and_the_cursor_page_a_search() {
    let (_root, repository, _) = repository().await;
    catch_up_in_publish(&repository).await.unwrap();

    let first = read(
        &repository,
        "search",
        json!({ "text": "expir", "limit": 4 }),
    )
    .await;
    assert_eq!(
        found(&first),
        ["source_expiry", "req_expiry", "res_expiry", "rule_expiry"],
        "{first}"
    );
    assert_eq!(first["has_more"], true, "{first}");

    let cursor = first["next_cursor"].clone();
    let rest = read(
        &repository,
        "search",
        json!({ "text": "expir", "limit": 4, "cursor": cursor }),
    )
    .await;
    assert_eq!(found(&rest), ["topic_expiry", "q_expiry"], "{rest}");
    assert_eq!(rest["has_more"], false, "{rest}");
}
