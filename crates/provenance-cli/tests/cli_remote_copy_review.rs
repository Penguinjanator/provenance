//! A write through the review host of `provenance review` on a copy of a
//! hosted project.

use crate::review_host_support::{request, response, start};
use crate::support::copy_targets::as_copy;
use crate::support::hosted_project::{files_outside_cache, graph_in_files, HostedProject};
use provenance_macros::verifies;
use serde_json::{json, Value};

#[test]
#[verifies("rule_copy_refuses_each_write", examples)]
fn a_review_page_write_on_a_copy_is_refused_with_remote_graph_and_changes_nothing() {
    let copy = graph_in_files();
    let address = as_copy(&copy, &HostedProject::start());
    let before = files_outside_cache(copy.path());
    let host = start(copy.path());

    let body = json!({"data": {"actor":"reviewer", "declared_by":null, "role":"user",
        "body":"A concern."}});
    let answer = response(
        request(
            &host,
            "POST",
            "/sources/source_finance_policy/discussions",
            true,
        )
        .set("Content-Type", "application/json")
        .send_string(&body.to_string()),
    );

    assert_eq!(answer.status(), 409);
    let answer: Value = serde_json::from_str(&answer.into_string().unwrap()).unwrap();
    let failure = &answer["error"];
    assert_eq!(failure["kind"], "remote_graph", "{answer}");
    assert_eq!(failure["project"], address.as_str(), "{answer}");
    let message = failure["message"].as_str().unwrap_or_default();
    assert!(message.contains(&format!("{address}/mcp")), "{answer}");
    assert_eq!(files_outside_cache(copy.path()), before);
}
