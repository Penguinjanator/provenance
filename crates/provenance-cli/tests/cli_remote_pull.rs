//! `provenance pull` against a stand-in of the hosted project service.

use crate::support::hosted_project::{
    files_below, graph_files, graph_in_files, provenance, revision, text, HostedProject, KEY,
};
use provenance_macros::verifies;
use std::collections::BTreeMap;

/// The made-up key of a project that the stand-in does not hold.
const REVOKED: &str = "pk_rEvOkEdKeYoFpRoJeCtSt0000000000000000000000";

pub fn empty_repository() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().to_string_lossy().into_owned();
    (dir, repo)
}

pub fn pull(repo: &str, address: &str) -> std::process::Output {
    provenance(repo, &["pull", "--project", address, "--repo", repo], None)
}

#[test]
#[verifies("rule_pull_holds_no_key", examples)]
fn a_pull_writes_the_state_of_the_project_as_the_copy() {
    let graph = graph_in_files();
    let state = files_below(&graph.path().join(".provenance/state"));
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state.clone()));
    let (dir, repo) = empty_repository();

    let output = pull(&repo, &hosted.address("st"));

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(files_below(&dir.path().join(".provenance/state")), state);
    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join(".provenance/remote.json")).unwrap())
            .unwrap();
    assert_eq!(
        marker,
        serde_json::json!({"project": hosted.address("st"), "revision": revision(&state)})
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".provenance/.gitignore")).unwrap(),
        "*\n"
    );
    let stdout = text(&output.stdout);
    assert!(stdout.contains(&revision(&state)), "{stdout}");
    assert!(!stdout.contains(KEY) && !text(&output.stderr).contains(KEY));
    assert!(files_below(dir.path())
        .values()
        .all(|bytes| !text(bytes).contains(KEY)));
}

/// No Rule binds this test: it pins the read that names the revision of the
/// copy, which no Rule states.
#[test]
fn a_second_pull_of_an_unchanged_project_writes_nothing_and_a_change_replaces_the_copy() {
    let graph = graph_in_files();
    let state = files_below(&graph.path().join(".provenance/state"));
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state.clone()));
    let (dir, repo) = empty_repository();
    assert!(pull(&repo, &hosted.address("st")).status.success());
    let state_dir = dir.path().join(".provenance/state");
    let modified = |key: &str| {
        std::fs::metadata(state_dir.join(key))
            .unwrap()
            .modified()
            .unwrap()
    };
    let before = (graph_files(dir.path()), modified("manifest.json"));

    let output = pull(&repo, &hosted.address("st"));

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(
        text(&output.stdout).contains("Nothing was written"),
        "{}",
        text(&output.stdout)
    );
    assert_eq!((graph_files(dir.path()), modified("manifest.json")), before);
    let seen = hosted.seen();
    assert_eq!(seen[1].status, 304);
    assert_eq!(
        seen[1].if_none_match,
        Some(format!("\"{}\"", revision(&state)))
    );

    let mut changed = state;
    let removed = changed
        .keys()
        .find(|key| key.ends_with("source.jsonl"))
        .cloned()
        .unwrap();
    changed.remove(&removed);
    changed.insert("scopes/default/notes.jsonl".to_owned(), b"{}\n".to_vec());
    hosted.project("st", KEY, Some(changed.clone()));
    let output = pull(&repo, &hosted.address("st"));
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(files_below(&state_dir), changed);
    assert!(
        text(&output.stdout).contains("1 state files written, 1 removed"),
        "{}",
        text(&output.stdout)
    );
}

#[test]
#[verifies("rule_pull_holds_no_key", examples)]
fn a_refused_key_and_an_unknown_project_fail_with_no_key_in_the_text_and_keep_the_copy() {
    let graph = graph_in_files();
    let state = files_below(&graph.path().join(".provenance/state"));
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state));
    hosted.project("none", KEY, None);
    let (dir, repo) = empty_repository();
    assert!(pull(&repo, &hosted.address("st")).status.success());
    let copy = graph_files(dir.path());

    let revoked = assert_cmd::Command::cargo_bin("provenance")
        .unwrap()
        .env("PROVENANCE_KEY", REVOKED)
        .args(["pull", "--project", &hosted.address("st"), "--repo", &repo])
        .output()
        .unwrap();
    let unknown = pull(&repo, &hosted.address("none"));

    for (output, expected) in [
        (&revoked, "refused the project key in PROVENANCE_KEY: the key is wrong, revoked or of another project (401 unauthenticated)"),
        (&unknown, "is not found, or it holds no graph (404 unknown_target)"),
    ] {
        assert_eq!(output.status.code(), Some(1));
        let stderr = text(&output.stderr);
        assert!(stderr.contains(expected), "{stderr}");
        assert!(stderr.contains("The copy is unchanged."), "{stderr}");
        assert!(!stderr.contains(KEY) && !stderr.contains(REVOKED), "{stderr}");
        let stdout = text(&output.stdout);
        assert!(!stdout.contains(KEY) && !stdout.contains(REVOKED), "{stdout}");
    }
    assert_eq!(graph_files(dir.path()), copy);
    assert!(files_below(dir.path())
        .values()
        .all(|bytes| !text(bytes).contains(KEY) && !text(bytes).contains(REVOKED)));
}

/// No Rule binds this test: it pins the refusal of a pull with no key, which
/// no Rule states.
#[test]
fn a_pull_with_no_key_is_refused_before_a_request() {
    let hosted = HostedProject::start();
    let (dir, repo) = empty_repository();

    let output = assert_cmd::Command::cargo_bin("provenance")
        .unwrap()
        .env_remove("PROVENANCE_KEY")
        .args(["pull", "--project", &hosted.address("st"), "--repo", &repo])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("set PROVENANCE_KEY to a project key"));
    assert!(hosted.seen().is_empty());
    assert!(!dir.path().join(".provenance").exists());
}

#[test]
#[verifies("rule_first_pull_refused_with_own_graph_files", examples)]
fn a_repository_with_graph_files_refuses_a_pull_and_keeps_its_writes() {
    let graph = graph_in_files();
    let repo = graph.path().to_string_lossy().into_owned();
    let hosted = HostedProject::start();
    hosted.project(
        "st",
        KEY,
        Some(files_below(&graph.path().join(".provenance/state"))),
    );
    let before = graph_files(graph.path());

    let output = pull(&repo, &hosted.address("st"));

    assert_eq!(output.status.code(), Some(1));
    assert!(
        text(&output.stderr).contains("keeps its graph in its own files"),
        "{}",
        text(&output.stderr)
    );
    assert_eq!(graph_files(graph.path()), before);
    let created = provenance(
        &repo,
        &[
            "source_more",
            "create",
            "--type",
            "source",
            "--repo",
            &repo,
            "--name",
            "More",
        ],
        None,
    );
    assert!(created.status.success(), "{}", text(&created.stderr));
}

/// No Rule binds this test: the owner of the graph decides the Rule of a
/// pull that does not complete.
#[test]
fn a_pull_that_the_copy_cannot_take_keeps_the_last_copy() {
    let graph = graph_in_files();
    let state = files_below(&graph.path().join(".provenance/state"));
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state.clone()));
    let (dir, repo) = empty_repository();
    assert!(pull(&repo, &hosted.address("st")).status.success());
    let copy = graph_files(dir.path());
    let mut changed = state;
    changed.insert("scopes/default/notes.jsonl".to_owned(), b"{}\n".to_vec());
    // A `:` cannot be in a file name on Windows, so the whole set refuses it.
    changed.insert("scopes/default/a:b.jsonl".to_owned(), b"{}\n".to_vec());
    hosted.project("st", KEY, Some(changed));

    let output = pull(&repo, &hosted.address("st"));

    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stdout));
    assert_eq!(graph_files(dir.path()), copy);
}

/// No Rule binds this test: it pins the repair of a copy whose files changed,
/// which no Rule states.
#[test]
fn a_pull_repairs_a_copy_whose_files_are_not_its_revision() {
    let graph = graph_in_files();
    let state = files_below(&graph.path().join(".provenance/state"));
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state.clone()));
    let (dir, repo) = empty_repository();
    assert!(pull(&repo, &hosted.address("st")).status.success());
    let state_dir = dir.path().join(".provenance/state");
    let key = |end: &str| state.keys().find(|key| key.ends_with(end)).unwrap().clone();
    std::fs::write(state_dir.join(key("source.jsonl")), b"{}\n").unwrap();
    std::fs::remove_file(state_dir.join(key("rule.jsonl"))).unwrap();
    let edited = files_below(&state_dir);

    let output = pull(&repo, &hosted.address("st"));

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(files_below(&state_dir), state);
    assert!(
        text(&output.stdout).contains("2 state files written, 0 removed"),
        "{}",
        text(&output.stdout)
    );
    let seen = hosted.seen();
    assert_eq!(seen[1].status, 200);
    assert_eq!(
        seen[1].if_none_match,
        Some(format!("\"{}\"", revision(&edited)))
    );
}

/// The answer of the state read in the state wire contract of provenance-web
/// (`apps/review/service/contracts/state-wire/read.json`). Its thread shard is
/// not UTF-8, and its sources shard has CRLF line ends.
const CONTRACT_READ: &str = r#"{"revision":"sha256:1de84b9c3e4fde2ed80c5d395ce2779f7dcb3bf0d6180120f1e2d265365b8cf4","entries":{"manifest.json":"eyJzY29wZXMiOltdfQ==","scopes/default/rules/rule.jsonl":"","scopes/default/sources/source.jsonl":"eyJpZCI6ImEifQ0KeyJpZCI6ImIifQ==","scopes/default/threads/2026-10.jsonl":"//4gcmF3"}}"#;

/// No Rule binds this test: it pins the state wire contract with
/// provenance-web, which no Rule states.
#[test]
fn a_pull_of_the_contract_read_copies_each_byte() {
    let expected: BTreeMap<String, Vec<u8>> = [
        ("manifest.json", b"{\"scopes\":[]}".to_vec()),
        ("scopes/default/rules/rule.jsonl", Vec::new()),
        (
            "scopes/default/sources/source.jsonl",
            b"{\"id\":\"a\"}\r\n{\"id\":\"b\"}".to_vec(),
        ),
        (
            "scopes/default/threads/2026-10.jsonl",
            b"\xff\xfe raw".to_vec(),
        ),
    ]
    .into_iter()
    .map(|(key, bytes)| (key.to_owned(), bytes))
    .collect();
    let contract_revision =
        "sha256:1de84b9c3e4fde2ed80c5d395ce2779f7dcb3bf0d6180120f1e2d265365b8cf4";
    assert_eq!(revision(&expected), contract_revision);
    let hosted = HostedProject::start();
    hosted.body("st", KEY, CONTRACT_READ.as_bytes().to_vec());
    let (dir, repo) = empty_repository();

    let output = pull(&repo, &hosted.address("st"));

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(files_below(&dir.path().join(".provenance/state")), expected);
    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join(".provenance/remote.json")).unwrap())
            .unwrap();
    assert_eq!(marker["revision"], contract_revision);
}
