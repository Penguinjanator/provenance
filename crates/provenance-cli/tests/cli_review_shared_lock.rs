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
    let (sender, receiver) = mpsc::channel();
    let answer = get_body(host, path);
    std::thread::spawn(move || {
        if let Ok((status, _)) = answer.recv() {
            let _ = sender.send(status);
        }
    });
    receiver
}

/// Sends `GET path` on a new thread and returns the channel of its status
/// and body.
fn get_body(host: &Host, path: &str) -> mpsc::Receiver<(u16, String)> {
    let call = request(host, "GET", path, true);
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let response = match call.call() {
            Ok(response) | Err(ureq::Error::Status(_, response)) => response,
            Err(error) => panic!("{error}"),
        };
        let status = response.status();
        let _ = sender.send((status, response.into_string().unwrap_or_default()));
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

#[test]
#[verifies("rule_current_projection_answers_under_the_shared_lock", examples)]
fn a_current_catch_up_read_answers_while_a_different_process_reads() {
    let repo = repository_with_rule("catch_up");
    let host = start(repo.path());
    assert_eq!(answered(&host), 200);

    let lock = lock_file(repo.path(), "repository.publication.lock");
    FileExt::lock_shared(&lock).unwrap();
    assert_eq!(
        answered(&host),
        200,
        "a current read answers beside the reader"
    );
    FileExt::unlock(&lock).unwrap();

    // A change of the canonical files that no write of this host made, as
    // a pull makes: the projection no longer agrees with the files.
    let shard = repo
        .path()
        .join(".provenance/state/scopes/default/requirements/req.jsonl");
    let text = std::fs::read_to_string(&shard).unwrap().replace(
        "The system reads each record.",
        "The system reads each edit.",
    );
    replace_file(&shard, text);
    FileExt::lock_shared(&lock).unwrap();
    let read = get_body(&host, "/requirements/req_shared_read");
    assert!(
        read.recv_timeout(WAIT).is_err(),
        "the catch-up of the change waits for the reader"
    );
    FileExt::unlock(&lock).unwrap();
    let (status, body) = read.recv_timeout(ANSWER).unwrap();
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("The system reads each edit."), "{body}");
}

/// Modes that a test sets on paths of a repository, and that it sets back
/// on drop so that the temporary directory can be removed.
#[cfg(unix)]
struct Modes(Vec<(std::path::PathBuf, std::fs::Permissions)>);

#[cfg(unix)]
impl Modes {
    /// Sets each path to `mode`. `None` when this user writes through the
    /// mode, so that the test cannot make a directory that it cannot write.
    fn read_only(paths: &[std::path::PathBuf]) -> Option<Self> {
        use std::os::unix::fs::PermissionsExt;
        let mut modes = Self(Vec::new());
        for path in paths {
            let old = std::fs::metadata(path).unwrap().permissions();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o555)).unwrap();
            modes.0.push((path.clone(), old));
        }
        let probe = paths[0].join("probe");
        if std::fs::write(&probe, b"").is_ok() {
            std::fs::remove_file(probe).unwrap();
            eprintln!("SKIPPED: this user writes through mode 0o555");
            return None;
        }
        Some(modes)
    }
}

#[cfg(unix)]
impl Drop for Modes {
    fn drop(&mut self) {
        for (path, permissions) in self.0.drain(..).rev() {
            std::fs::set_permissions(path, permissions).unwrap();
        }
    }
}

/// The first value at `key` in `value`, depth first.
fn find<'v>(value: &'v serde_json::Value, key: &str) -> Option<&'v serde_json::Value> {
    match value {
        serde_json::Value::Object(fields) => fields
            .get(key)
            .or_else(|| fields.values().find_map(|field| find(field, key))),
        serde_json::Value::Array(items) => items.iter().find_map(|item| find(item, key)),
        _ => None,
    }
}

/// The policy word of the stamp and the freshness error of a read answer.
fn stamp_of(body: &str) -> (String, Option<String>) {
    let answer: serde_json::Value = serde_json::from_str(body).unwrap();
    let stamp = find(&answer, "stamp").unwrap_or_else(|| panic!("no stamp: {body}"));
    (
        stamp["policy"].as_str().unwrap_or_default().to_owned(),
        find(&answer, "freshness_error")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
    )
}

/// The status, the policy word and the freshness error of `GET /rules/{RULE}`.
fn rule_read(host: &Host) -> (u16, String, Option<String>) {
    let (status, body) = get_body(host, &format!("/rules/{RULE}"))
        .recv_timeout(ANSWER)
        .expect("the host answers");
    assert_eq!(status, 200, "{body}");
    let (policy, error) = stamp_of(&body);
    (status, policy, error)
}

#[cfg(unix)]
#[test]
#[verifies("rule_current_projection_answers_under_the_shared_lock", examples)]
fn a_current_catch_up_read_of_a_checkout_that_cannot_be_written_answers_catch_up() {
    let repo = repository_with_rule("catch_up");
    let host = start(repo.path());
    assert_eq!(rule_read(&host).1, "catch_up");

    let cache = repo.path().join(".provenance/cache");
    let Some(_modes) = Modes::read_only(&[cache]) else {
        return;
    };
    assert_eq!(
        rule_read(&host),
        (200, "catch_up".to_owned(), None),
        "a current projection has nothing to catch up"
    );
}

/// A checkout that a binary with no turnstile made: the publication lock
/// file exists and can be written, the directory of the lock files cannot.
#[cfg(unix)]
#[test]
#[verifies("rule_canonical_reads_share_the_publication_lock", examples)]
fn a_read_answers_when_the_turnstile_cannot_be_made() {
    for policy in ["annotate_only", "catch_up"] {
        let repo = repository_with_rule(policy);
        let host = start(repo.path());
        assert_eq!(rule_read(&host).1, policy);

        let locks = repo.path().join(".provenance/cache/locks");
        std::fs::remove_file(locks.join("repository.publication.turnstile.lock")).unwrap();
        let Some(_modes) = Modes::read_only(&[locks]) else {
            return;
        };
        assert_eq!(rule_read(&host), (200, policy.to_owned(), None), "{policy}");
    }
}
