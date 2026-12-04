//! A write through `provenance mcp` on a copy of a hosted project.
//!
//! No Rule binds this test: the Rules of a hosted graph are proposed to the
//! owner of the graph, who writes them first. The test pins that the
//! storage of a copy refuses a write that no command check names.

use crate::cli_mcp_record_actions::Server;
use crate::support::hosted_project::{
    files_below, files_outside_cache, graph_in_files, provenance, text, HostedProject, KEY,
};
use serde_json::json;

#[tokio::test]
async fn an_mcp_write_on_a_copy_is_refused_with_remote_graph_and_changes_nothing() {
    let graph = graph_in_files();
    let state = files_below(&graph.path().join(".provenance/state"));
    let hosted = HostedProject::start();
    hosted.project("st", KEY, Some(state));
    let address = hosted.address("st");
    let copy = tempfile::tempdir().unwrap();
    let repo = copy.path().to_string_lossy().into_owned();
    let pulled = provenance(
        &repo,
        &["pull", "--project", &address, "--repo", &repo],
        None,
    );
    assert!(pulled.status.success(), "{}", text(&pulled.stderr));
    let before = files_outside_cache(copy.path());

    let server = Server::start(&repo).await;
    let answer = server
        .client
        .call(
            "change",
            json!({"action":"create","target":"req_new","type":"requirement",
                "statement":"The system stores records.","status":"active",
                "depends_on":[],"supersedes":[]}),
        )
        .await;
    server.close().await;

    assert_eq!(answer["isError"], json!(true), "{answer}");
    let failure = &answer["structuredContent"]["error"];
    assert_eq!(failure["kind"], "remote_graph", "{answer}");
    assert_eq!(failure["project"], address.as_str(), "{answer}");
    let message = failure["message"].as_str().unwrap_or_default();
    assert!(message.contains(&format!("{address}/mcp")), "{answer}");
    assert_eq!(files_outside_cache(copy.path()), before);
}
