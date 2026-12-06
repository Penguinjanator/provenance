//! The answers and the repositories that `provenance pull` refuses, and the
//! directory that a refused first pull leaves.

use crate::cli_remote_pull::{empty_repository, pull};
use crate::support::hosted_project::{
    directories_outside_cache, files_below, files_outside_cache, graph_in_files, provenance,
    revision, text, HostedProject, KEY,
};
use provenance_macros::verifies;
use std::collections::BTreeMap;

/// A pull that exits 1 with `said` in its error text, and that wrote no
/// file into the repository at `dir`.
pub fn refused_with_no_file(output: &std::process::Output, said: &str, dir: &std::path::Path) {
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(said), "{stderr}");
    assert!(!stderr.contains(KEY), "{stderr}");
    assert_eq!(files_outside_cache(dir), BTreeMap::new());
}

#[test]
#[verifies("rule_pull_key_only_to_secure_address", examples)]
#[verifies("rule_pull_refuses_address_with_extra_parts", examples)]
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
        (
            local.replace("http://", "http://:secret@"),
            "the project address names a user or a password",
        ),
        (format!("{local}?view=all"), "has a query or a fragment"),
        (format!("{local}#top"), "has a query or a fragment"),
        (
            "ftp://example.com/projects/st".to_owned(),
            "is not an https address",
        ),
        (
            "http://localhost.evil/projects/st".to_owned(),
            "the project address http://localhost.evil/projects/st is not an https address",
        ),
        (
            "http://127.0.0.1@evil/projects/st".to_owned(),
            "the project address names a user or a password",
        ),
    ];

    for (address, said) in cases {
        let (dir, repo) = empty_repository();
        let output = pull(&repo, &address);
        refused_with_no_file(&output, said, dir.path());
        assert!(!text(&output.stderr).contains("secret"));
        assert!(!text(&output.stdout).contains("secret"));
    }
    assert!(hosted.seen().is_empty(), "{:?}", hosted.seen());
}

#[test]
#[verifies("rule_pull_refuses_bad_answer", examples)]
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
#[verifies("rule_pull_refuses_bad_answer", examples)]
fn an_answer_larger_than_the_limit_is_refused_before_a_write() {
    let hosted = HostedProject::start();
    hosted.body("st", KEY, vec![b' '; 64 * 1024 * 1024 + 1]);
    let (dir, repo) = empty_repository();

    let output = pull(&repo, &hosted.address("st"));

    refused_with_no_file(&output, "is larger than 64 MiB", dir.path());
}

#[test]
#[verifies("rule_pull_writes_one_set", examples)]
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
    assert_eq!(directories_outside_cache(dir.path()), [".provenance"]);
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

/// No Rule binds this test: a `.gitignore` is not a graph file, and no Rule
/// states this refusal.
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
#[verifies("rule_first_pull_refused_with_own_graph_files", examples)]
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

/// A pull with a limit of `limit` bytes on the size of each file that it
/// writes. A process that ignores SIGXFSZ gets an error from a write past
/// the limit. The limit is set in bytes with setrlimit, because the unit of
/// the shell `ulimit -f` is not the same on each platform: the bash of macOS
/// counts 1024-byte blocks. Windows has no file size limit, so the tests
/// that use it are Unix only.
#[cfg(unix)]
fn pull_under_file_limit(repo: &str, address: &str, limit: u64) -> std::process::Output {
    use rustix::process::{getrlimit, setrlimit, Resource, Rlimit};
    use std::os::unix::process::CommandExt;

    let mut command = std::process::Command::new("sh");
    command
        .args(["-c", "trap '' XFSZ; exec \"$0\" \"$@\""])
        .arg(assert_cmd::cargo::cargo_bin("provenance"))
        .args(["pull", "--project", address, "--repo", repo])
        .current_dir(repo)
        .env("PROVENANCE_KEY", KEY);
    let maximum = getrlimit(Resource::Fsize).maximum;
    // SAFETY: the closure calls only setrlimit, which is safe to call
    // between fork and exec.
    unsafe {
        command.pre_exec(move || {
            let limit = Rlimit {
                current: Some(limit),
                maximum,
            };
            setrlimit(Resource::Fsize, limit).map_err(std::io::Error::from)
        });
    }
    command.output().unwrap()
}

/// A first pull whose marker write after the set fails: a file size limit
/// of 512 bytes takes the marker with no revision and refuses it with its
/// revision.
#[cfg(unix)]
#[test]
#[verifies("rule_pull_writes_one_set", examples)]
fn a_first_pull_whose_revision_write_fails_leaves_a_copy_that_refuses_writes() {
    let state: BTreeMap<String, Vec<u8>> =
        [("manifest.json".to_owned(), b"{\"scopes\":[]}".to_vec())].into();
    let hosted = HostedProject::start();
    let name = "p".repeat(512 - 20 - hosted.address("").len());
    hosted.project(&name, KEY, Some(state.clone()));
    let address = hosted.address(&name);
    let marker = |copy: serde_json::Value| {
        let mut bytes = serde_json::to_vec_pretty(&copy).unwrap();
        bytes.push(b'\n');
        bytes
    };
    let begun = marker(serde_json::json!({"project": address}));
    assert_eq!(begun.len(), 512);
    let (dir, repo) = empty_repository();

    let output = pull_under_file_limit(&repo, &address, 512);

    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    assert_eq!(files_below(&dir.path().join(".provenance/state")), state);
    let marker_path = dir.path().join(".provenance/remote.json");
    assert_eq!(std::fs::read(&marker_path).unwrap(), begun);
    let write = provenance(
        &repo,
        &["materialize", "--repo", &repo, "--format", "json"],
        None,
    );
    assert_eq!(write.status.code(), Some(1), "{}", text(&write.stdout));
    let refusal: serde_json::Value = serde_json::from_slice(&write.stderr)
        .unwrap_or_else(|error| panic!("{error}: {}", text(&write.stderr)));
    assert_eq!(refusal["error"]["kind"], "remote_graph", "{refusal}");

    let output = pull(&repo, &address);

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        std::fs::read(&marker_path).unwrap(),
        marker(serde_json::json!({"project": address, "revision": revision(&state)}))
    );
}

/// A second pull whose set fails part way: a file size limit of 64 KiB
/// lets the stage of the small changed files complete and refuses the
/// large file after them, so the pull stops in the write of the set.
#[cfg(unix)]
#[test]
#[verifies("rule_pull_writes_one_set", examples)]
fn a_second_pull_whose_set_fails_part_way_keeps_each_file_of_the_last_copy() {
    let graph = graph_in_files();
    let state = files_below(&graph.path().join(".provenance/state"));
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state.clone()));
    let address = hosted.address("st");
    let (dir, repo) = empty_repository();
    assert!(pull(&repo, &address).status.success());
    let copy = files_outside_cache(dir.path());
    let mut changed = state.clone();
    let source = state
        .keys()
        .find(|key| key.ends_with("source.jsonl"))
        .unwrap();
    changed.get_mut(source).unwrap().extend_from_slice(b"{}\n");
    changed.insert("scopes/default/a.jsonl".to_owned(), b"{}\n".to_vec());
    changed.insert("scopes/default/z.jsonl".to_owned(), vec![b' '; 128 * 1024]);
    hosted.project("st", KEY, Some(changed));

    let output = pull_under_file_limit(&repo, &address, 64 * 1024);

    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("File too large"), "{stderr}");
    assert_eq!(files_outside_cache(dir.path()), copy);
    let second = pull(&repo, &address);
    assert!(second.status.success(), "{}", text(&second.stderr));
}
