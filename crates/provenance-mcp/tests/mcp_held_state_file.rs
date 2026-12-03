//! The MCP server of a repository while a different process holds a record
//! file that a write must replace. On Linux and macOS a rename always
//! replaces an open file, so the test runs only on Windows.
#![cfg(all(windows, feature = "test-fixture"))]

use crate::support;

use provenance_macros::verifies;
use provenance_transport::repository;
use serde_json::{json, Value};
use support::mcp::{call, Client, Session};
use support::records::Repository;

const PARENT: &str = "requirements/req_shared/discussions";

/// Starts a Discussion on `req_shared` with the `api` tool.
async fn discuss(client: &Client, body: &str) {
    let input = json!({"actor":"reviewer", "declared_by":null, "role":"user", "body":body});
    let answer = call(
        client,
        "api",
        json!({"path": PARENT, "method": "post", "input": input}),
    )
    .await;
    assert_ne!(answer.is_error, Some(true), "{answer:?}");
}

/// The test keeps the Message shard open with a share mode that lets other
/// handles only read. The second Discussion succeeds, because its marker
/// names all of its changes. The next read of the `api` tool enters the
/// section and cannot complete the install, so it refuses with
/// `state_file_in_use` and the file below the repository. When the holder
/// closes the file, the next read completes the write.
#[tokio::test]
#[verifies("rule_held_record_file_refusal_names_the_file", examples)]
async fn a_read_gives_state_file_in_use_while_a_holder_keeps_a_record_file() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 0x1;
    let repo = Repository::new("The MCP server reads the shared graph.");
    let root = repository::utf8_root(repo.dir.path().to_path_buf(), "default").unwrap();
    let session = Session::start(repository::open(&root, "default").unwrap()).await;
    discuss(&session.client, "First text.").await;
    let threads = repo.layout.state_dir().join("scopes/default/threads");
    let shard = std::fs::read_dir(&threads)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .find(|name| name.as_bytes().first().is_some_and(u8::is_ascii_digit))
        .expect("the Message shard of the month exists");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(threads.join(&shard))
        .unwrap();

    discuss(&session.client, "Second text.").await;
    let get = json!({"path": PARENT, "method": "get"});
    let refused = call(&session.client, "api", get.clone()).await;
    drop(held);
    let read = call(&session.client, "api", get).await;
    session.close().await;

    assert_eq!(refused.is_error, Some(true), "{refused:?}");
    assert_eq!(
        refused.structured_content.unwrap_or(Value::Null)["error"],
        json!({
            "kind": "state_file_in_use",
            "file": format!(".provenance/state/scopes/default/threads/{shard}")
        })
    );
    assert_ne!(read.is_error, Some(true), "{read:?}");
    let read = read.structured_content.unwrap_or(Value::Null);
    assert_eq!(
        read["data"]["items"].as_array().map(Vec::len),
        Some(2),
        "{read}"
    );
}
