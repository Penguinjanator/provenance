//! The review host answers a read while a different process reads the
//! canonical files, and waits for a process that writes them or waits to
//! write them.
use crate::review_host_support;

use fs2::FileExt;
use provenance_macros::verifies;
use review_host_support::{replace_file, repository, request, start, Host};
use serde_json::json;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

const ANSWER: Duration = Duration::from_secs(20);
const WAIT: Duration = Duration::from_secs(1);
const RULE: &str = "rule_shared_read";

fn provenance(root: &Path, args: &[&str], stdin: Option<&serde_json::Value>) {
    let mut command = std::process::Command::new(assert_cmd::cargo::cargo_bin("provenance"));
    command
        .args(args)
        .args(["--repo", root.to_str().unwrap()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().unwrap();
    let input = stdin.map_or_else(String::new, ToString::to_string);
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), input.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A repository with one Requirement and one Rule, read under `policy`.
fn repository_with_rule(policy: &str) -> tempfile::TempDir {
    let repo = repository();
    let root = repo.path();
    provenance(
        root,
        &[
            "req_shared_read",
            "create",
            "--type",
            "requirement",
            "--statement",
            "The system reads each record.",
        ],
        None,
    );
    provenance(
        root,
        &[
            RULE, "create", "--type", "rule", "--stdin", "--format", "json",
        ],
        Some(&json!({
            "statement": "The system keeps each record.", "severity": "medium",
            "status": "review", "requirement_ids": ["req_shared_read"]
        })),
    );
    replace_file(
        &root.join(".provenance/settings.json"),
        json!({ "read": { "freshness_policy": policy } }).to_string(),
    );
    repo
}

/// The lock file `name`, open as a different process opens it.
fn lock_file(root: &Path, name: &str) -> std::fs::File {
    let locks = root.join(".provenance/cache/locks");
    std::fs::create_dir_all(&locks).unwrap();
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(locks.join(name))
        .unwrap()
}

/// Sends `GET /rules/{RULE}` on a new thread and returns the channel of
/// its status.
fn get_rule(host: &Host) -> mpsc::Receiver<u16> {
    get(host, &format!("/rules/{RULE}"))
}

/// Sends `GET path` on a new thread and returns the channel of its status.
fn get(host: &Host, path: &str) -> mpsc::Receiver<u16> {
    let call = request(host, "GET", path, true);
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let status = match call.call() {
            Ok(response) | Err(ureq::Error::Status(_, response)) => response.status(),
            Err(error) => panic!("{error}"),
        };
        let _ = sender.send(status);
    });
    receiver
}

fn answered(host: &Host) -> u16 {
    get_rule(host)
        .recv_timeout(ANSWER)
        .expect("the host answers")
}

#[test]
#[verifies("rule_canonical_reads_share_the_publication_lock", examples)]
fn a_read_answers_while_a_different_process_reads() {
    let repo = repository_with_rule("annotate_only");
    let host = start(repo.path());
    assert_eq!(answered(&host), 200);

    let lock = lock_file(repo.path(), "repository.publication.lock");
    FileExt::lock_shared(&lock).unwrap();
    assert_eq!(answered(&host), 200, "the read answers beside the reader");
    FileExt::unlock(&lock).unwrap();
}

#[test]
#[verifies("rule_canonical_reads_share_the_publication_lock", examples)]
fn a_read_waits_while_a_different_process_writes() {
    let repo = repository_with_rule("annotate_only");
    let host = start(repo.path());
    assert_eq!(answered(&host), 200);

    let lock = lock_file(repo.path(), "repository.publication.lock");
    lock.lock_exclusive().unwrap();
    let read = get_rule(&host);
    assert!(
        read.recv_timeout(WAIT).is_err(),
        "the read waits for the write"
    );
    FileExt::unlock(&lock).unwrap();
    assert_eq!(read.recv_timeout(ANSWER).unwrap(), 200);
}

#[test]
#[verifies("rule_read_waits_for_a_waiting_write", examples)]
fn a_read_waits_while_a_different_process_waits_to_write() {
    let repo = repository_with_rule("annotate_only");
    let host = start(repo.path());
    assert_eq!(answered(&host), 200);

    let turnstile = lock_file(repo.path(), "repository.publication.turnstile.lock");
    turnstile.lock_exclusive().unwrap();
    let read = get_rule(&host);
    assert!(
        read.recv_timeout(WAIT).is_err(),
        "the read waits for the waiting write"
    );
    FileExt::unlock(&turnstile).unwrap();
    assert_eq!(read.recv_timeout(ANSWER).unwrap(), 200);
}
