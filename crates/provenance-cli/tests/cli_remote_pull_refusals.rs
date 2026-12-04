//! The answers and the repositories that `provenance pull` refuses, and the
//! directory that a refused first pull leaves.
//!
//! No Rule binds these tests: the Rules of a hosted graph are proposed to
//! the owner of the graph, who writes them first. The tests pin the
//! behaviour of the pull until then.

use crate::cli_remote_pull::{empty_repository, pull};
use crate::support::hosted_project::{
    files_below, files_outside_cache, graph_in_files, provenance, revision, text, HostedProject,
    KEY,
};
use std::collections::BTreeMap;

/// A pull that exits 1 with `said` in its error text, and that wrote no
/// file into the repository at `dir`.
fn refused_with_no_file(output: &std::process::Output, said: &str, dir: &std::path::Path) {
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(said), "{stderr}");
    assert!(!stderr.contains(KEY), "{stderr}");
    assert_eq!(files_outside_cache(dir), BTreeMap::new());
}

#[test]
fn an_address_that_can_give_the_key_away_is_refused_before_a_request() {
    let hosted = HostedProject::start();
    let local = hosted.address("st");
    let cases = [
        (
            "http://example.com/projects/st".to_owned(),
            "the project address http://example.com/projects/st is not an https address",
        ),
        (
            local.replace("http://", "http://user:secret@"),
            "the project address names a user or a password",
        ),
        (format!("{local}?view=all"), "has a query or a fragment"),
        (format!("{local}#top"), "has a query or a fragment"),
        (
            "ftp://example.com/projects/st".to_owned(),
            "is not an https address",
        ),
    ];

    for (address, said) in cases {
        let (dir, repo) = empty_repository();
        let output = pull(&repo, &address);
        refused_with_no_file(&output, said, dir.path());
        assert!(!text(&output.stderr).contains("secret"));
    }
    assert!(hosted.seen().is_empty(), "{:?}", hosted.seen());
}

#[test]
fn an_answer_that_is_not_the_state_of_its_revision_is_refused_before_a_write() {
    let mut state = BTreeMap::new();
    state.insert("manifest.json".to_owned(), b"{\"scopes\":[]}".to_vec());
    let named = revision(&state);
    let body = serde_json::json!({
        "revision": named,
        "entries": {"manifest.json": "eyJzY29wZXMiOlsieCJdfQ=="},
    });
    let hosted = HostedProject::start();
    hosted.body("st", KEY, body.to_string().into_bytes());
    let (dir, repo) = empty_repository();

    let output = pull(&repo, &hosted.address("st"));

    refused_with_no_file(
        &output,
        &format!("the state document names revision {named} but its entries are revision"),
        dir.path(),
    );
}

#[test]
fn an_answer_larger_than_the_limit_is_refused_before_a_write() {
    let hosted = HostedProject::start();
    hosted.body("st", KEY, vec![b' '; 64 * 1024 * 1024 + 1]);
    let (dir, repo) = empty_repository();

    let output = pull(&repo, &hosted.address("st"));

    refused_with_no_file(&output, "is larger than 64 MiB", dir.path());
}

#[test]
fn a_first_pull_that_fails_leaves_the_directory_as_it_was() {
    let graph = graph_in_files();
    let mut state = files_below(&graph.path().join(".provenance/state"));
    // A `:` cannot be in a file name on Windows, so the whole set refuses it.
    state.insert("scopes/default/a:b.jsonl".to_owned(), b"{}\n".to_vec());
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state));
    let (dir, repo) = empty_repository();

    let output = pull(&repo, &hosted.address("st"));

    refused_with_no_file(&output, "a:b.jsonl", dir.path());
    let init = provenance(
        &repo,
        &[
            "init",
            "--path",
            &repo,
            "--scope",
            "default",
            "--path-prefix",
            ".",
        ],
        None,
    );
    assert!(init.status.success(), "{}", text(&init.stderr));
}

#[test]
fn a_first_pull_keeps_a_gitignore_of_other_content_and_is_refused() {
    let graph = graph_in_files();
    let state = files_below(&graph.path().join(".provenance/state"));
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state.clone()));
    let (dir, repo) = empty_repository();
    let ignore = dir.path().join(".provenance/.gitignore");
    std::fs::create_dir_all(dir.path().join(".provenance")).unwrap();
    std::fs::write(&ignore, "cache/\n").unwrap();

    let output = pull(&repo, &hosted.address("st"));

    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains(".provenance/.gitignore holds other lines than `*`"),
        "{stderr}"
    );
    assert_eq!(
        files_outside_cache(dir.path())
            .into_keys()
            .collect::<Vec<_>>(),
        [".provenance/.gitignore"]
    );
    assert_eq!(std::fs::read_to_string(&ignore).unwrap(), "cache/\n");

    std::fs::write(&ignore, "*\n").unwrap();
    let output = pull(&repo, &hosted.address("st"));
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(files_below(&dir.path().join(".provenance/state")), state);
}

/// Runs `git` in `dir` with a made-up author.
fn git(dir: &std::path::Path, args: &[&str]) {
    let output = provenance_store::git_process::git()
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Tester",
            "-c",
            "user.email=tester@example.com",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
}

#[test]
fn a_first_pull_into_a_repository_that_tracks_state_files_is_refused() {
    let graph = graph_in_files();
    let state = files_below(&graph.path().join(".provenance/state"));
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state));
    let (dir, repo) = empty_repository();
    let manifest = dir.path().join(".provenance/state/manifest.json");
    std::fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    std::fs::write(&manifest, "{}\n").unwrap();
    git(dir.path(), &["init", "--quiet"]);
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "--quiet", "-m", "state"]);
    std::fs::remove_file(&manifest).unwrap();
    // A Git read can write the stat cache of its index, so the files of Git
    // are left out.
    let outside_git = || {
        let mut files = files_outside_cache(dir.path());
        files.retain(|path, _| !path.starts_with(".git/"));
        files
    };
    let before = outside_git();

    let output = pull(&repo, &hosted.address("st"));

    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("Git tracks state files below .provenance/state"),
        "{stderr}"
    );
    assert!(
        stderr.contains("git rm -r --cached .provenance/state"),
        "{stderr}"
    );
    assert_eq!(outside_git(), before);
}
