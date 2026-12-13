//! `provenance hooks install` writes the session start hook that runs prime into the hook
//! file of each agent harness, writes no other file, keeps the hooks of the user and a
//! Provenance command that a hook already runs, and writes nothing on a second run.

use assert_cmd::Command;
use provenance_macros::verifies;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SETTINGS: &str = ".claude/settings.json";
const CODEX: &str = ".codex/hooks.json";
const TYPESCRIPT_HOOK: &str = "pnpm exec ./node_modules/.bin/provenance prime";

/// `provenance hooks install --format json` in `project`, as JSON.
fn hooks_install(project: &Path) -> Value {
    let output = Command::cargo_bin("provenance")
        .unwrap()
        .current_dir(project)
        .args(["hooks", "install", "--format", "json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice(&output).unwrap()
}

/// Each file under `root`, by its path relative to `root`, with its bytes.
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                files.insert(path.strip_prefix(root).unwrap().to_path_buf(), bytes);
            }
        }
    }
    files
}

fn read_json(project: &Path, file: &str) -> Value {
    serde_json::from_slice(&std::fs::read(project.join(file)).unwrap()).unwrap()
}

/// The commands of the `SessionStart` hooks of a hook file.
fn session_start_commands(project: &Path, file: &str) -> Vec<String> {
    read_json(project, file)["hooks"]["SessionStart"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["hooks"].as_array().unwrap())
        .map(|hook| hook["command"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
#[verifies("rule_hooks_install_adds_only_hooks", examples)]
#[verifies("rule_hook_install_keeps_user_settings", examples)]
#[verifies("rule_hook_install_repeats_without_change", examples)]
fn hooks_install_writes_only_the_hook_files_and_repeats_without_change() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir_all(root.join(".claude")).unwrap();
    std::fs::write(root.join("AGENTS.md"), "# Agents\n").unwrap();
    std::fs::write(root.join(".claude/other.json"), "{}").unwrap();
    let user = json!({
        "model": "opus",
        "hooks": {"SessionStart": [
            {"matcher": "startup", "hooks": [{"type": "command", "command": "echo user"}]},
            {"matcher": "startup|clear|compact",
             "hooks": [{"type": "command", "command": TYPESCRIPT_HOOK}]}
        ]}
    });
    std::fs::write(root.join(SETTINGS), user.to_string()).unwrap();
    let before = tree(root);

    let report = hooks_install(root);

    assert_eq!(
        report,
        json!({"status": "added", "files": [
            {"path": SETTINGS, "status": "unchanged"},
            {"path": CODEX, "status": "added"}
        ]})
    );
    let mut after = tree(root);
    assert!(after.remove(Path::new(CODEX)).is_some());
    assert_eq!(
        after, before,
        "hooks install changed a file other than {CODEX}"
    );
    assert_eq!(read_json(root, SETTINGS), user);
    assert_eq!(session_start_commands(root, CODEX), ["provenance prime"]);

    let written = tree(root);
    let second = hooks_install(root);
    assert_eq!(second["status"], "unchanged");
    assert_eq!(tree(root), written);
}

#[test]
#[verifies("rule_hooks_install_adds_only_hooks", examples)]
fn hooks_install_in_an_empty_folder_adds_only_the_two_hook_files() {
    let project = tempfile::tempdir().unwrap();
    let report = hooks_install(project.path());
    assert_eq!(report["status"], "added");
    let files: Vec<PathBuf> = tree(project.path()).into_keys().collect();
    assert_eq!(files, [PathBuf::from(SETTINGS), PathBuf::from(CODEX)]);
    for file in [SETTINGS, CODEX] {
        assert_eq!(
            session_start_commands(project.path(), file),
            ["provenance prime"]
        );
    }
}
