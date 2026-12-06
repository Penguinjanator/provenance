//! Reads and writes on a copy of a hosted project that `provenance pull`
//! wrote.
//!
use crate::support::copy_targets::CopyTargets;
use crate::support::hosted_project::{
    files_below, files_outside_cache, graph_in_files, provenance, text, HostedProject, KEY,
};
use provenance_macros::verifies;

/// The reads whose output on the copy is the output on the files.
fn reads(repo: &str) -> Vec<Vec<String>> {
    let words = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    vec![
        words(&[
            "rule_second_approver",
            "get",
            "--repo",
            repo,
            "--format",
            "json",
        ]),
        words(&[
            "rule_second_approver",
            "trace",
            "--depth",
            "6",
            "--repo",
            repo,
            "--format",
            "json",
        ]),
        words(&[
            "req_second_approver",
            "get",
            "--repo",
            repo,
            "--format",
            "json",
        ]),
        words(&["api", "sources", "--repo", repo, "--format", "json"]),
        words(&[
            "check",
            "--bindings",
            "--repo",
            repo,
            "--path",
            repo,
            "--format",
            "json",
        ]),
        words(&["check", "--bindings", "--repo", repo, "--path", repo]),
        words(&["check", "--repo", repo, "--format", "json"]),
        words(&["check", "--graph", "--repo", repo, "--format", "json"]),
    ]
}

/// The lines of the projection stamp that name the cache file and its pass
/// count. A copy has its own cache, so these lines differ.
const CACHE_LINES: [&str; 2] = ["\"instance_id\":", "\"serial\":"];

/// `text` without the lines of [`CACHE_LINES`].
fn without_cache_lines(text: &str) -> String {
    text.lines()
        .filter(|line| {
            !CACHE_LINES
                .iter()
                .any(|name| line.trim_start().starts_with(name))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The exit code and output of each read, without the cache lines.
fn answers(repo: &str) -> Vec<(Option<i32>, String, String)> {
    reads(repo)
        .iter()
        .map(|args| {
            let args = args.iter().map(String::as_str).collect::<Vec<_>>();
            let output = provenance(repo, &args, None);
            (
                output.status.code(),
                without_cache_lines(&text(&output.stdout)),
                without_cache_lines(&text(&output.stderr)),
            )
        })
        .collect()
}

/// The graph of `graph_in_files` as a copy in the same directory, so that
/// each path in an answer is the same. The stand-in holds the state.
fn as_copy(graph: &tempfile::TempDir, hosted: &HostedProject) {
    let repo = graph.path().to_string_lossy().into_owned();
    let state = files_below(&graph.path().join(".provenance/state"));
    hosted.project("st", KEY, Some(state.clone()));
    std::fs::remove_dir_all(graph.path().join(".provenance")).unwrap();
    let output = provenance(
        &repo,
        &["pull", "--project", &hosted.address("st"), "--repo", &repo],
        None,
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(files_below(&graph.path().join(".provenance/state")), state);
}

/// No Rule binds this test: no Rule states the reads on a copy.
#[test]
fn reads_and_the_bindings_check_on_a_copy_answer_as_on_the_files() {
    let graph = graph_in_files();
    let repo = graph.path().to_string_lossy().into_owned();
    let on_files = answers(&repo);
    assert!(
        on_files.iter().all(|(code, ..)| *code == Some(0)),
        "{on_files:?}"
    );
    assert!(
        on_files[4].1.contains("rule_not_in_graph"),
        "{}",
        on_files[4].1
    );

    let hosted = HostedProject::start();
    as_copy(&graph, &hosted);

    let on_copy = answers(&repo);
    for ((args, files), copy) in reads(&repo).iter().zip(&on_files).zip(&on_copy) {
        assert_eq!(copy, files, "{args:?}");
    }
}

/// Each write command of the CLI with its standard input, on the copy of
/// `targets`: each record action, `api` with a write method, each
/// repository command that writes the graph and `swarm-backtrace land`.
/// `pull` writes the copy, and `merge-jsonl` is a file tool for git.
fn writes(targets: &CopyTargets) -> Vec<(Vec<String>, Option<&'static str>)> {
    let repo = targets.repo.as_str();
    let read = provenance(
        repo,
        &[
            "req_second_approver",
            "get",
            "--repo",
            repo,
            "--format",
            "json",
        ],
        None,
    );
    let record: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
    let etag = record["edit"]["etag"].as_str().unwrap();
    let run = targets.run.path().to_string_lossy();
    let source = r#"{"id":"source_catalog","name":"Catalog source","source_type":"document","supersedes":[]}"#;
    let submission = r#"{"actor":"agent","title":"Review","summary":"Review the record.","source_ids":[],"evidence_references":[],"builds_on":[]}"#;
    let on_repo: [(&[&str], Option<&str>); 13] = [
        (
            &["source_new", "create", "--type", "source", "--name", "New"],
            None,
        ),
        (
            &[
                "req_second_approver",
                "update",
                "--if-match",
                etag,
                "--statement",
                "The system keeps all records.",
            ],
            None,
        ),
        (
            &[
                "question_limit",
                "answer",
                "--answer",
                "The delegated authority limit.",
            ],
            None,
        ),
        (&["topic_records", "claim", "--actor", "agent"], None),
        (&["topic_claimed", "release", "--actor", "agent"], None),
        (
            &["rule_second_approver", "submit", "--stdin"],
            Some(submission),
        ),
        (&["req_second_approver", "discuss", "--body", "hello"], None),
        (
            &[
                &targets.discussion,
                "reply",
                "--body",
                "A reply.",
                "--expected-version",
                "1",
            ],
            None,
        ),
        (
            &["api", "sources", "--method", "post", "--input", "-"],
            Some(source),
        ),
        (&["import", "--input", "export.json"], None),
        (&["materialize"], None),
        (&["dictionary", "import", "--pdf", "missing.pdf"], None),
        (&["swarm-backtrace", "land", "--run-dir", &run], None),
    ];
    let mut writes: Vec<(Vec<String>, Option<&'static str>)> = on_repo
        .iter()
        .map(|(args, stdin)| {
            let mut args: Vec<String> = args.iter().map(|word| (*word).to_owned()).collect();
            args.extend(["--repo".to_owned(), repo.to_owned()]);
            (args, *stdin)
        })
        .collect();
    let init = [
        "init",
        "--path",
        repo,
        "--scope",
        "default",
        "--path-prefix",
        ".",
    ];
    writes.push((init.map(str::to_owned).to_vec(), None));
    writes.push((vec!["__cargo-init".to_owned()], None));
    writes
}

#[test]
#[verifies("rule_copy_refuses_each_write", examples)]
fn each_write_on_a_copy_is_refused_with_where_to_write_and_changes_nothing() {
    let targets = CopyTargets::new();
    let address = &targets.address;
    let before = files_outside_cache(targets.dir.path());

    for (args, stdin) in writes(&targets) {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = provenance(&targets.repo, &args, stdin);
        let said = format!("{}{}", text(&output.stdout), text(&output.stderr));
        assert_eq!(output.status.code(), Some(1), "{args:?}: {said}");
        for named in [
            format!("a copy of the hosted project {address}"),
            format!("Write through the hosted MCP address {address}/mcp."),
            format!("send the file through the file route {address}/files."),
        ] {
            assert!(said.contains(&named), "{args:?}: {said}");
        }
        assert_eq!(files_outside_cache(targets.dir.path()), before, "{args:?}");
    }
}

#[test]
#[verifies("rule_copy_refuses_each_write", examples)]
fn a_write_on_a_copy_gives_the_kind_remote_graph_to_a_json_caller() {
    let targets = CopyTargets::new();
    let address = &targets.address;

    // `init` and `__cargo-init`, which `cargo provenance init` runs, have no
    // JSON output.
    for (mut args, stdin) in writes(&targets)
        .into_iter()
        .filter(|(args, _)| !["init", "__cargo-init"].contains(&args[0].as_str()))
    {
        args.extend(["--format".to_owned(), "json".to_owned()]);
        let output = provenance(
            &targets.repo,
            &args.iter().map(String::as_str).collect::<Vec<_>>(),
            stdin,
        );
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let stderr = text(&output.stderr);
        let refusal: serde_json::Value = serde_json::from_str(stderr.trim())
            .unwrap_or_else(|error| panic!("{args:?}: {error}: {stderr}"));
        let failure = &refusal["error"];
        assert_eq!(failure["kind"], "remote_graph", "{args:?}: {stderr}");
        assert_eq!(failure["project"], address.as_str(), "{args:?}: {stderr}");
        let message = failure["message"].as_str().unwrap_or_default();
        assert!(
            message.contains(&format!("{address}/mcp")),
            "{args:?}: {stderr}"
        );
    }
}
