//! A stand-in of the hosted project service for `provenance pull`.
//!
//! It answers `GET /projects/<p>/state` as the contract of the state route
//! of provenance-web (`apps/review/service/contracts/front/state.json`)
//! states: `200 {revision, entries}` with the revision as the `ETag`, `304`
//! for an `If-None-Match` that names the revision, `401` for a key that the
//! project does not hold, and `404 unknown_target` for a caller with no key
//! or a project with no state. A project can also answer a body as given,
//! for a test of an answer that the pull refuses. Each key here is made up.

use base64::Engine as _;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// What a project answers to a caller with its key.
enum Answer {
    /// The state wire document of the state.
    State(BTreeMap<String, Vec<u8>>),
    /// `200` with this body.
    Body(Vec<u8>),
    /// `404 unknown_target`: the project holds no graph.
    Missing,
    /// `302` to this location.
    Moved(String),
}

/// One project: its key and its answer.
struct Project {
    key: String,
    answer: Answer,
}

/// One request that the stand-in answered.
#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    pub if_none_match: Option<String>,
    pub status: u16,
}

#[derive(Default)]
struct Shared {
    projects: BTreeMap<String, Project>,
    seen: Vec<Seen>,
}

/// The stand-in, which answers until the test process ends.
pub struct HostedProject {
    origin: String,
    shared: Arc<Mutex<Shared>>,
}

impl HostedProject {
    pub fn start() -> Self {
        Self::start_on("127.0.0.1:0")
    }

    /// The stand-in on the socket address `bind`, such as `[::1]:0`.
    pub fn start_on(bind: &str) -> Self {
        let listener = TcpListener::bind(bind).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let shared = Arc::new(Mutex::new(Shared::default()));
        let serving = Arc::clone(&shared);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                answer(stream, &serving);
            }
        });
        Self { origin, shared }
    }

    /// Sets the key and the state of project `name`.
    pub fn project(&self, name: &str, key: &str, state: Option<BTreeMap<String, Vec<u8>>>) {
        self.answer(name, key, state.map_or(Answer::Missing, Answer::State));
    }

    /// Sets the key of project `name`, which answers `200` with `body`.
    pub fn body(&self, name: &str, key: &str, body: Vec<u8>) {
        self.answer(name, key, Answer::Body(body));
    }

    /// Sets the key of project `name`, which answers `302` to `location`.
    pub fn moved(&self, name: &str, key: &str, location: String) {
        self.answer(name, key, Answer::Moved(location));
    }

    fn answer(&self, name: &str, key: &str, answer: Answer) {
        self.shared.lock().unwrap().projects.insert(
            name.to_owned(),
            Project {
                key: key.to_owned(),
                answer,
            },
        );
    }

    /// The project address of `name`.
    pub fn address(&self, name: &str) -> String {
        format!("{}/projects/{name}", self.origin)
    }

    /// Each request so far, in order.
    pub fn seen(&self) -> Vec<Seen> {
        self.shared.lock().unwrap().seen.clone()
    }
}

/// The revision of a state: the digest that the state wire gives.
pub fn revision(state: &BTreeMap<String, Vec<u8>>) -> String {
    let mut digest = Sha256::new();
    for (key, bytes) in state {
        digest.update((key.len() as u64).to_le_bytes());
        digest.update(key.as_bytes());
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(bytes);
    }
    format!("sha256:{}", hex::encode(digest.finalize()))
}

fn answer(mut stream: TcpStream, shared: &Mutex<Shared>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut words = line.split_whitespace();
    let (method, path) = (
        words.next().unwrap_or("").to_owned(),
        words.next().unwrap_or("").to_owned(),
    );
    let mut headers = BTreeMap::new();
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let mut shared = shared.lock().unwrap();
    let (status, extra, body) = respond(&shared, &method, &path, &headers);
    shared.seen.push(Seen {
        path,
        if_none_match: headers.get("if-none-match").cloned(),
        status,
    });
    drop(shared);
    let mut response =
        format!("HTTP/1.1 {status} X\r\nCache-Control: no-store\r\nConnection: close\r\n");
    for (name, value) in extra {
        write!(response, "{name}: {value}\r\n").unwrap();
    }
    write!(response, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
    // A client that refuses a long body closes the connection before its end.
    let _ = stream
        .write_all(response.as_bytes())
        .and_then(|()| stream.write_all(&body));
}

/// The status, the extra headers and the body of one answer.
type Response = (u16, Vec<(String, String)>, Vec<u8>);

fn failure(status: u16, kind: &str) -> Response {
    let mut extra = vec![("Content-Type".to_owned(), "application/json".to_owned())];
    if status == 401 {
        extra.push((
            "WWW-Authenticate".to_owned(),
            "Bearer error=\"invalid_token\"".to_owned(),
        ));
    }
    let body = serde_json::json!({"error": {"kind": kind}, "meta": {}});
    (status, extra, body.to_string().into_bytes())
}

fn respond(
    shared: &Shared,
    method: &str,
    path: &str,
    headers: &BTreeMap<String, String>,
) -> Response {
    if method != "GET" {
        return failure(405, "method_not_allowed");
    }
    let name = path
        .strip_prefix("/projects/")
        .and_then(|rest| rest.strip_suffix("/state"))
        .unwrap_or_default();
    let project = shared.projects.get(name);
    let Some(key) = headers
        .get("authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
    else {
        return failure(404, "unknown_target");
    };
    let Some(project) = project.filter(|project| project.key == key) else {
        return failure(401, "unauthenticated");
    };
    let state = match &project.answer {
        Answer::State(state) => state,
        Answer::Body(body) => return (200, Vec::new(), body.clone()),
        Answer::Missing => return failure(404, "unknown_target"),
        Answer::Moved(location) => {
            return (
                302,
                vec![("Location".to_owned(), location.clone())],
                Vec::new(),
            );
        }
    };
    let revision = revision(state);
    let etag = format!("\"{revision}\"");
    if headers.get("if-none-match") == Some(&etag) {
        return (304, vec![("ETag".to_owned(), etag)], Vec::new());
    }
    let entries: BTreeMap<&str, String> = state
        .iter()
        .map(|(key, bytes)| {
            let text = base64::engine::general_purpose::STANDARD.encode(bytes);
            (key.as_str(), text)
        })
        .collect();
    let body = serde_json::json!({"revision": revision, "entries": entries});
    (
        200,
        vec![
            ("ETag".to_owned(), etag),
            ("Content-Type".to_owned(), "application/json".to_owned()),
        ],
        body.to_string().into_bytes(),
    )
}

/// Each file below `directory`, by its path below it with `/` between its
/// parts, with its bytes.
pub fn files_below(directory: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let key = path.strip_prefix(directory).unwrap();
                let key = key
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                files.insert(key, std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// A made-up project key of the stand-in.
pub const KEY: &str = "pk_vIeWkEyOfPrOjEcTsT0000000000000000000000000";

/// A repository whose files hold a graph: a Source, a Requirement, a Rule,
/// and code that implements the Rule.
pub fn graph_in_files() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().to_string_lossy().into_owned();
    let run = |args: &[&str]| {
        let output = provenance(&repo, args, None);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            text(&output.stderr)
        );
    };
    run(&[
        "init",
        "--path",
        &repo,
        "--scope",
        "default",
        "--path-prefix",
        ".",
    ]);
    run(&[
        "source_finance_policy",
        "create",
        "--type",
        "source",
        "--repo",
        &repo,
        "--name",
        "Finance Policy v3, section 4.2",
    ]);
    run(&[
        "req_second_approver",
        "create",
        "--type",
        "requirement",
        "--repo",
        &repo,
        "--statement",
        "Expenses above the delegated authority limit need second-approver sign-off",
    ]);
    run(&[
        "rule_second_approver",
        "create",
        "--type",
        "rule",
        "--repo",
        &repo,
        "--requirement-id",
        "req_second_approver",
        "--statement",
        "An expense above the delegated authority limit needs a second approver",
        "--severity",
        "high",
    ]);
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "#[rule(\"rule_second_approver\")]\npub fn approve() {}\n\n#[rule(\"rule_not_in_graph\")]\npub fn other() {}\n",
    )
    .unwrap();
    dir
}

/// Runs the CLI in `repo` with the made-up key in `PROVENANCE_KEY`, and
/// `stdin` as its standard input.
pub fn provenance(repo: &str, args: &[&str], stdin: Option<&str>) -> std::process::Output {
    let mut command = assert_cmd::Command::cargo_bin("provenance").unwrap();
    command
        .current_dir(repo)
        .env("PROVENANCE_KEY", KEY)
        .args(args);
    if let Some(stdin) = stdin {
        command.write_stdin(stdin);
    }
    command.output().unwrap()
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The state files and the copy marker of the repository at `root`.
pub fn graph_files(root: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = files_below(&root.join(".provenance/state"));
    if let Ok(marker) = std::fs::read(root.join(".provenance/remote.json")) {
        files.insert("../remote.json".to_owned(), marker);
    }
    files
}

/// Each directory below the repository at `root`, except the query cache and
/// the directories below it.
pub fn directories_outside_cache(root: &std::path::Path) -> Vec<String> {
    let mut directories = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            let below = path.strip_prefix(root).unwrap().to_string_lossy();
            let below = below.replace('\\', "/");
            if path.is_dir() && below != ".provenance/cache" {
                directories.push(below);
                pending.push(path);
            }
        }
    }
    directories.sort();
    directories
}

/// Each file below the repository at `root`, except the query cache and its
/// locks, which a read writes.
pub fn files_outside_cache(root: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = files_below(root);
    files.retain(|path, _| !path.starts_with(".provenance/cache/"));
    files
}
