//! Writes through `provenance mcp` on a copy of a hosted project.

use crate::cli_mcp_record_actions::Server;
use crate::support::copy_targets::CopyTargets;
use crate::support::hosted_project::{files_outside_cache, provenance};
use provenance_macros::verifies;
use serde_json::{json, Value};

/// Each write of the MCP server, as a tool and its arguments, on the copy of
/// `targets`: each action of the `change` tool, and the `api` tool with a
/// write method.
fn writes(targets: &CopyTargets) -> Vec<(&'static str, Value)> {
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
    let record: Value = serde_json::from_slice(&read.stdout).unwrap();
    let etag = record["edit"]["etag"].as_str().unwrap();
    let run = targets.run.path().to_string_lossy();
    let change = [
        json!({"action":"create","target":"req_new","type":"requirement",
            "statement":"The system stores records.","status":"active",
            "depends_on":[],"supersedes":[]}),
        json!({"action":"update","target":"req_second_approver","if_match":etag,
            "statement":"The system keeps all records."}),
        json!({"action":"answer","target":"question_limit",
            "answer":"The delegated authority limit."}),
        json!({"action":"claim","target":"topic_records","actor":"agent"}),
        json!({"action":"release","target":"topic_claimed","actor":"agent"}),
        json!({"action":"submit","target":"rule_second_approver","actor":"agent",
            "title":"Review","summary":"Review the record.","source_ids":[],
            "evidence_references":[],"builds_on":[]}),
        json!({"action":"discuss","target":"req_second_approver","role":"user",
            "body":"A concern."}),
        json!({"action":"reply","target":targets.discussion,"role":"user",
            "body":"A reply.","expected_version":1}),
        json!({"action":"materialize"}),
        json!({"action":"import","input":"export.json"}),
        json!({"action":"dictionary_import","pdf":"missing.pdf"}),
        json!({"action":"swarm_backtrace_land","run_dir":run}),
    ];
    let mut writes: Vec<_> = change.into_iter().map(|call| ("change", call)).collect();
    writes.push((
        "api",
        json!({"path":"sources","method":"post","input":{"id":"source_catalog",
            "name":"Catalog source","source_type":"document","supersedes":[]}}),
    ));
    writes
}

#[tokio::test]
#[verifies("rule_copy_refuses_each_write", examples)]
async fn each_mcp_write_on_a_copy_is_refused_with_remote_graph_and_changes_nothing() {
    let targets = CopyTargets::new();
    let address = &targets.address;
    let before = files_outside_cache(targets.dir.path());
    let writes = writes(&targets);

    let server = Server::start(&targets.repo).await;
    let mut answers = Vec::new();
    for (tool, arguments) in &writes {
        answers.push(server.client.call(tool, arguments.clone()).await);
    }
    server.close().await;

    for ((tool, arguments), answer) in writes.iter().zip(&answers) {
        assert_eq!(
            answer["isError"],
            json!(true),
            "{tool} {arguments}: {answer}"
        );
        let failure = &answer["structuredContent"]["error"];
        assert_eq!(
            failure["kind"], "remote_graph",
            "{tool} {arguments}: {answer}"
        );
        assert_eq!(
            failure["project"],
            address.as_str(),
            "{arguments}: {answer}"
        );
        let message = failure["message"].as_str().unwrap_or_default();
        assert!(
            message.contains(&format!("{address}/mcp")),
            "{arguments}: {answer}"
        );
    }
    assert_eq!(files_outside_cache(targets.dir.path()), before);
}
