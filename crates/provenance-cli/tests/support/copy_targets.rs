//! A copy of a hosted project whose graph holds a target for each write.

use super::hosted_project::{files_below, graph_in_files, provenance, text, HostedProject, KEY};
use tempfile::TempDir;

/// A copy in the directory of `graph_in_files`, made by `provenance pull`.
///
/// Its graph holds the Question `question_limit`, the open Topic
/// `topic_records`, the Topic `topic_claimed` that the actor `agent` holds,
/// one Discussion under `req_second_approver`, and the Rule
/// `rule_second_approver` with no pending review. The directory is also a
/// Cargo package, for `__cargo-init`.
pub struct CopyTargets {
    pub dir: tempfile::TempDir,
    pub repo: String,
    pub address: String,
    pub discussion: String,
    /// A swarm run directory with one contribution to `source_finance_policy`.
    pub run: tempfile::TempDir,
}

impl CopyTargets {
    pub fn new() -> Self {
        let dir = graph_in_files();
        let repo = dir.path().to_string_lossy().into_owned();
        add_topics_and_question(&repo);
        withdraw_review(&repo);
        let discussion = discuss(&repo);

        let address = as_copy(&dir, &HostedProject::start());
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"copy\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        Self {
            dir,
            repo,
            address,
            discussion,
            run: swarm_run(),
        }
    }

    /// The etag of `req_second_approver`, for a write that names it.
    pub fn etag(&self) -> String {
        let record = run(
            &self.repo,
            &[
                "req_second_approver",
                "get",
                "--repo",
                &self.repo,
                "--format",
                "json",
            ],
            None,
        );
        record["edit"]["etag"]
            .as_str()
            .unwrap_or_else(|| panic!("{record}"))
            .to_owned()
    }
}

/// Makes the graph in the files of `graph` a copy in the same directory, so
/// that each path stays the same: `hosted` holds the state as the project
/// `st`, the graph files go, and `provenance pull` writes the copy. The
/// address of the project.
pub fn as_copy(graph: &TempDir, hosted: &HostedProject) -> String {
    let repo = graph.path().to_string_lossy().into_owned();
    let state = files_below(&graph.path().join(".provenance/state"));
    hosted.project("st", KEY, Some(state.clone()));
    let address = hosted.address("st");
    std::fs::remove_dir_all(graph.path().join(".provenance")).unwrap();
    run(
        &repo,
        &["pull", "--project", &address, "--repo", &repo],
        None,
    );
    assert_eq!(files_below(&graph.path().join(".provenance/state")), state);
    address
}

/// Runs the CLI in `repo` and asserts success; the JSON of its output, or
/// `null` for a text output.
fn run(repo: &str, args: &[&str], stdin: Option<&str>) -> serde_json::Value {
    let output = provenance(repo, args, stdin);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        text(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap_or_default()
}

/// Lets `reviewer` decide a review, and adds the Topics and the Question.
fn add_topics_and_question(repo: &str) {
    run(
        repo,
        &["init", "--path", repo, "--disposition-actor-id", "reviewer"],
        None,
    );
    for (id, title) in [
        ("topic_records", "Approval records"),
        ("topic_claimed", "Approval limits"),
    ] {
        run(
            repo,
            &[
                id,
                "create",
                "--type",
                "topic",
                "--repo",
                repo,
                "--title",
                title,
                "--requirement-id",
                "req_second_approver",
            ],
            None,
        );
    }
    run(
        repo,
        &["topic_claimed", "claim", "--repo", repo, "--actor", "agent"],
        None,
    );
    run(
        repo,
        &[
            "question_limit",
            "create",
            "--type",
            "question",
            "--repo",
            repo,
            "--question",
            "Which limit applies?",
            "--topic-id",
            "topic_records",
            "--resolution-method",
            "ask",
        ],
        None,
    );
}

/// Withdraws the pending review of `rule_second_approver`, so that a submit
/// of it is a write.
fn withdraw_review(repo: &str) {
    let review = run(
        repo,
        &[
            "rule_second_approver",
            "get",
            "--view",
            "review",
            "--repo",
            repo,
            "--format",
            "json",
        ],
        None,
    );
    let proposal = review["review"]["decision"]["pending"]["proposal_id"]
        .as_str()
        .unwrap_or_else(|| panic!("{review}"));
    run(
        repo,
        &[
            "api",
            &format!("rules/rule_second_approver/submissions/{proposal}/withdraw"),
            "--method",
            "post",
            "--input",
            "-",
            "--repo",
            repo,
        ],
        Some(
            r#"{"actor":{"identity_type":"human","id":"reviewer"},"declared_by":null,"reason":null}"#,
        ),
    );
}

/// Starts a Discussion under `req_second_approver`; its id.
fn discuss(repo: &str) -> String {
    let started = run(
        repo,
        &[
            "req_second_approver",
            "discuss",
            "--repo",
            repo,
            "--body",
            "A concern.",
            "--format",
            "json",
        ],
        None,
    );
    started["receipt"]["discussion_id"]
        .as_str()
        .unwrap_or_else(|| panic!("{started}"))
        .to_owned()
}

fn swarm_run() -> tempfile::TempDir {
    let run = tempfile::tempdir().unwrap();
    let contributions = run.path().join("contributions");
    std::fs::create_dir_all(&contributions).unwrap();
    let contribution = serde_json::json!({"contribution": {
        "scope_id": "default", "id": "contrib_copy",
        "target": {"artifact_type": "source", "artifact_id": "source_finance_policy"},
        "participant_slot": "extract", "stance": "support",
        "strongest_finding": "The policy names a second approver.",
        "evidence_references": [], "material_claims": [], "risks": [], "objections": [],
        "challenges": [], "suggested_artifact_changes": [], "unsupported_recommendations": [],
        "uncertainty": {"level": "low", "rationale": "The policy text."}, "open_questions": []
    }});
    std::fs::write(contributions.join("copy.json"), contribution.to_string()).unwrap();
    run
}
