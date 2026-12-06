//! The project addresses that `provenance pull` takes, the project that an
//! address names, and an answer that sends the pull to another origin.
//!
//! A test with no Rule binding states its reason.

use crate::cli_remote_pull::{empty_repository, pull};
use crate::cli_remote_pull_refusals::refused_with_no_file;
use crate::support::hosted_project::{files_below, graph_in_files, text, HostedProject, Seen, KEY};
use provenance_macros::verifies;
use std::collections::BTreeMap;

fn state() -> BTreeMap<String, Vec<u8>> {
    files_below(&graph_in_files().path().join(".provenance/state"))
}

fn statuses(seen: &[Seen]) -> Vec<u16> {
    seen.iter().map(|seen| seen.status).collect()
}

fn marker_project(dir: &std::path::Path) -> serde_json::Value {
    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join(".provenance/remote.json")).unwrap())
            .unwrap();
    marker["project"].clone()
}

#[test]
#[verifies("rule_pull_key_only_to_secure_address", examples)]
fn an_answer_that_sends_the_pull_to_another_origin_is_refused_and_the_key_stays() {
    let other = HostedProject::start();
    other.project("st", KEY, Some(state()));
    let hosted = HostedProject::start();
    hosted.moved("st", KEY, format!("{}/state", other.address("st")));
    let (dir, repo) = empty_repository();

    let output = pull(&repo, &hosted.address("st"));

    refused_with_no_file(
        &output,
        "answered the state read with status 302",
        dir.path(),
    );
    assert_eq!(statuses(&hosted.seen()), [302]);
    assert!(other.seen().is_empty(), "{:?}", other.seen());
}

#[test]
#[verifies("rule_pull_key_only_to_secure_address", examples)]
fn an_http_address_of_the_ipv6_loopback_is_taken() {
    let state = state();
    let hosted = HostedProject::start_on("[::1]:0");
    hosted.project("st", KEY, Some(state.clone()));
    let address = hosted.address("st");
    assert!(address.starts_with("http://[::1]:"), "{address}");
    let (dir, repo) = empty_repository();

    let output = pull(&repo, &address);

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(files_below(&dir.path().join(".provenance/state")), state);
}

/// No Rule binds this test: it pins the project that an address names, which
/// no Rule states.
#[test]
fn a_scheme_in_upper_case_is_taken_and_the_copy_names_it_in_lower_case() {
    let state = state();
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state.clone()));
    let address = hosted.address("st");
    let (dir, repo) = empty_repository();

    let output = pull(&repo, &address.replace("http://", "HTTP://"));

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(files_below(&dir.path().join(".provenance/state")), state);
    assert_eq!(marker_project(dir.path()), address.as_str());
}

/// No Rule binds this test: it pins the project that an address names, which
/// no Rule states.
#[test]
fn a_second_pull_with_the_scheme_and_the_host_in_another_case_is_of_the_same_copy() {
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state()));
    let lower = hosted.address("st").replace("127.0.0.1", "localhost");
    let upper = lower
        .replace("http://", "HTTP://")
        .replace("localhost", "LocalHost");
    let (dir, repo) = empty_repository();
    let first = pull(&repo, &format!("{lower}/"));
    assert!(first.status.success(), "{}", text(&first.stderr));
    assert_eq!(marker_project(dir.path()), lower.as_str());

    let output = pull(&repo, &upper);

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(statuses(&hosted.seen()), [200, 304]);
    assert_eq!(marker_project(dir.path()), lower.as_str());
}
