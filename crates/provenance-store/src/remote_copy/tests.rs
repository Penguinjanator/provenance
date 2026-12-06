//! The state wire documents that a pull takes and refuses.
//!
//! A test with no Rule binding states its reason.

use super::PulledState;
use crate::storage::{Revision, StateKey};
use base64::Engine as _;
use provenance_macros::verifies;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const MANIFEST: &[u8] = b"{\"scopes\":[]}";

fn encoded(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The revision of the state of `entries`.
fn revision(entries: &[(&str, &[u8])]) -> String {
    let state: BTreeMap<StateKey, Vec<u8>> = entries
        .iter()
        .map(|(key, bytes)| (StateKey::new(*key).unwrap(), bytes.to_vec()))
        .collect();
    Revision::of(&state).as_str().to_owned()
}

/// The text of the refusal of `body`.
fn refusal(body: &Value) -> String {
    let error = PulledState::from_wire(body.to_string().as_bytes()).unwrap_err();
    format!("{error:#}")
}

/// No Rule binds this test: it pins the state wire contract with
/// provenance-web, which no Rule states.
#[test]
fn the_contract_read_is_taken_with_its_revision() {
    let body = json!({
        "revision": "sha256:1de84b9c3e4fde2ed80c5d395ce2779f7dcb3bf0d6180120f1e2d265365b8cf4",
        "entries": {
            "manifest.json": "eyJzY29wZXMiOltdfQ==",
            "scopes/default/rules/rule.jsonl": "",
            "scopes/default/sources/source.jsonl": "eyJpZCI6ImEifQ0KeyJpZCI6ImIifQ==",
            "scopes/default/threads/2026-10.jsonl": "//4gcmF3",
        },
    });

    let state = PulledState::from_wire(body.to_string().as_bytes()).unwrap();

    assert_eq!(state.revision(), body["revision"]);
    let thread = StateKey::new("scopes/default/threads/2026-10.jsonl").unwrap();
    assert_eq!(state.entries[&thread], b"\xff\xfe raw");
}

#[test]
#[verifies("rule_pull_refuses_bad_answer", examples)]
fn a_revision_that_is_not_the_digest_of_the_entries_is_refused() {
    let other = revision(&[("manifest.json", b"{}")]);
    let body = json!({"revision": other, "entries": {"manifest.json": encoded(MANIFEST)}});

    let text = refusal(&body);

    assert!(
        text.contains(&format!(
            "the state document names revision {other} but its entries are revision {}",
            revision(&[("manifest.json", MANIFEST)])
        )),
        "{text}"
    );
}

/// No Rule binds this test: it pins a check of the wire document, which no
/// Rule states.
#[test]
fn bytes_that_are_not_base64_are_refused() {
    let body = json!({
        "revision": revision(&[("manifest.json", MANIFEST)]),
        "entries": {"manifest.json": "not base64!"},
    });

    let text = refusal(&body);

    assert!(
        text.contains("the bytes of state key `manifest.json` are not base64"),
        "{text}"
    );
}

/// No Rule binds this test: it pins a check of the wire document, which no
/// Rule states.
#[test]
fn a_key_that_leaves_the_state_directory_is_refused() {
    for key in ["../x", "/x", "scopes//x", "a\\b"] {
        let body = json!({
            "revision": revision(&[("manifest.json", MANIFEST)]),
            "entries": {"manifest.json": encoded(MANIFEST), key: ""},
        });

        let text = refusal(&body);

        assert!(text.contains(key), "{key}: {text}");
    }
}

/// No Rule binds this test: it pins a check of the wire document, which no
/// Rule states.
#[test]
fn a_state_with_no_manifest_is_refused() {
    let entries: [(&str, &[u8]); 1] = [("scopes/default/notes.jsonl", b"{}\n")];
    let body = json!({
        "revision": revision(&entries),
        "entries": {"scopes/default/notes.jsonl": encoded(b"{}\n")},
    });

    let text = refusal(&body);

    assert!(
        text.contains("the state document has no manifest.json"),
        "{text}"
    );
}
