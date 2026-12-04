//! Reads and writes on a copy of a hosted project that `provenance pull`
//! wrote.
//!
//! No Rule binds these tests: the Rules of a hosted graph are proposed to
//! the owner of the graph, who writes them first. The tests pin the
//! behaviour of the copy until then.

use crate::support::hosted_project::{
    files_below, graph_files, graph_in_files, provenance, text, HostedProject, KEY,
};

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

#[test]
fn each_write_on_a_copy_is_refused_with_where_to_write_and_changes_nothing() {
    let graph = graph_in_files();
    let repo = graph.path().to_string_lossy().into_owned();
    let hosted = HostedProject::start();
    as_copy(&graph, &hosted);
    let address = hosted.address("st");
    let before = (graph_files(graph.path()), files_below(graph.path()));
    let source = r#"{"id":"source_catalog","name":"Catalog source","source_type":"document","supersedes":[]}"#;
    let writes: [(&[&str], Option<&str>); 7] = [
        (
            &[
                "source_new",
                "create",
                "--type",
                "source",
                "--repo",
                &repo,
                "--name",
                "New",
            ],
            None,
        ),
        (
            &[
                "req_second_approver",
                "discuss",
                "--repo",
                &repo,
                "--body",
                "hello",
            ],
            None,
        ),
        (
            &[
                "api", "sources", "--method", "post", "--input", "-", "--repo", &repo,
            ],
            Some(source),
        ),
        (&["import", "--repo", &repo, "--input", "export.json"], None),
        (&["materialize", "--repo", &repo], None),
        (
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
        ),
        (
            &[
                "dictionary",
                "import",
                "--repo",
                &repo,
                "--pdf",
                "missing.pdf",
            ],
            None,
        ),
    ];

    for (args, stdin) in writes {
        let output = provenance(&repo, args, stdin);
        let said = format!("{}{}", text(&output.stdout), text(&output.stderr));
        assert_eq!(output.status.code(), Some(1), "{args:?}: {said}");
        for named in [
            format!("a copy of the hosted project {address}"),
            format!("Write through the hosted MCP address {address}/mcp."),
            format!("send the file through the file route {address}/files."),
        ] {
            assert!(said.contains(&named), "{args:?}: {said}");
        }
        let after = (graph_files(graph.path()), files_below(graph.path()));
        assert_eq!(after.0, before.0, "{args:?}");
        let changed = after
            .1
            .iter()
            .filter(|(path, bytes)| {
                !path.starts_with(".provenance/cache/") && before.1.get(*path) != Some(*bytes)
            })
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>();
        assert!(changed.is_empty(), "{args:?}: {changed:?}");
    }
}
