//! A copy of a hosted project whose graph holds a target for each write.

use super::hosted_project::{files_below, graph_in_files, provenance, text, HostedProject, KEY};

/// A copy in the directory of `graph_in_files`, made by `provenance pull`.
///
/// Its graph holds the Question `question_limit`, the open Topic
/// `topic_records`, the Topic `topic_claimed` that the actor `agent` holds,
/// one Discussion under `req_second_approver`, and the Rule
/// `rule_second_approver` with no pending review. The directory is also a
/// Cargo package, for `cargo-init`.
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
        let run = |args: &[&str], stdin: Option<&str>| {
            let output = provenance(&repo, args, stdin);
            assert!(
                output.status.success(),
                "{args:?}: {}",
                text(&output.stderr)
            );
            serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap_or_default()
        };
        run(
            &[
                "init",
                "--path",
                &repo,
                "--disposition-actor-id",
                "reviewer",
            ],
            None,
        );
        for (id, title) in [
            ("topic_records", "Approval records"),
            ("topic_claimed", "Approval limits"),
        ] {
            run(
                &[
                    id,
                    "create",
                    "--type",
                    "topic",
                    "--repo",
                    &repo,
                    "--title",
                    title,
                    "--requirement-id",
                    "req_second_approver",
                ],
                None,
            );
        }
        run(
            &[
                "topic_claimed",
                "claim",
                "--repo",
                &repo,
                "--actor",
                "agent",
            ],
            None,
        );
        run(
            &[
                "question_limit",
                "create",
                "--type",
                "question",
                "--repo",
                &repo,
                "--question",
                "Which limit applies?",
                "--topic-id",
                "topic_records",
                "--resolution-method",
                "ask",
            ],
            None,
        );
        let review = run(
            &[
                "rule_second_approver",
                "get",
                "--view",
                "review",
                "--repo",
                &repo,
                "--format",
                "json",
            ],
            None,
        );
        let proposal = review["review"]["decision"]["pending"]["proposal_id"]
            .as_str()
            .unwrap_or_else(|| panic!("{review}"));
        run(
            &[
                "api",
                &format!("rules/rule_second_approver/submissions/{proposal}/withdraw"),
                "--method",
                "post",
                "--input",
                "-",
                "--repo",
                &repo,
            ],
            Some(
                r#"{"actor":{"identity_type":"human","id":"reviewer"},"declared_by":null,"reason":null}"#,
            ),
        );
        let started = run(
            &[
                "req_second_approver",
                "discuss",
                "--repo",
                &repo,
                "--body",
                "A concern.",
                "--format",
                "json",
            ],
            None,
        );
        let discussion = started["receipt"]["discussion_id"]
            .as_str()
            .unwrap_or_else(|| panic!("{started}"))
            .to_owned();

        let state = files_below(&dir.path().join(".provenance/state"));
        let hosted = HostedProject::start();
        hosted.project("st", KEY, Some(state.clone()));
        let address = hosted.address("st");
        std::fs::remove_dir_all(dir.path().join(".provenance")).unwrap();
        run(&["pull", "--project", &address, "--repo", &repo], None);
        assert_eq!(files_below(&dir.path().join(".provenance/state")), state);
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
