//! Init adds a session start hook that runs prime to the hook file of each agent harness,
//! keeps the other settings and hooks of the user, writes nothing on a second run, and
//! refuses a hook file that is not a JSON object before any write.

use provenance_macros::verifies;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SETTINGS: &str = ".claude/settings.json";
const CODEX: &str = ".codex/hooks.json";

/// A command of the built binary, with its folder first on `PATH`, so that a hook that
/// runs `provenance` finds it.
fn with_binary_on_path(mut command: Command) -> Command {
    let binary = PathBuf::from(assert_cmd::cargo::cargo_bin!("provenance"));
    let mut path = vec![binary.parent().unwrap().to_path_buf()];
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    command.env("PATH", std::env::join_paths(path).unwrap());
    command
}

fn init(repo: &Path) -> Output {
    let mut command =
        with_binary_on_path(Command::new(assert_cmd::cargo::cargo_bin!("provenance")));
    command
        .args(["init", "--path"])
        .arg(repo)
        .args(["--scope", "default", "--path-prefix", "."]);
    command.output().unwrap()
}

/// The stdout of the hook command `hook`, run by the shell in `repo`.
fn run_hook(repo: &Path, hook: &str) -> String {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.arg("/C").arg(hook);
        command
    } else {
        let mut command = Command::new("sh");
        command.arg("-c").arg(hook);
        command
    };
    let output = with_binary_on_path(command)
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn settings(repo: &Path) -> Value {
    json(repo, SETTINGS)
}

fn json(repo: &Path, file: &str) -> Value {
    serde_json::from_slice(&std::fs::read(repo.join(file)).unwrap()).unwrap()
}

/// The commands of the SessionStart hooks of a settings value.
fn session_start_commands(settings: &Value) -> Vec<String> {
    settings["hooks"]["SessionStart"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["hooks"].as_array().unwrap())
        .map(|hook| hook["command"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
#[verifies("rule_init_installs_claude_session_hook", examples)]
fn init_adds_a_claude_code_hook_that_prints_prime() {
    let temporary = tempfile::tempdir().unwrap();
    let repo = temporary.path().join("repo");
    let output = init(&repo);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains(&format!("  {SETTINGS} (added the session start hook)\n")),
        "{stdout}"
    );
    let settings = settings(&repo);
    let group = &settings["hooks"]["SessionStart"][0];
    assert_eq!(group["matcher"], "startup|clear|compact");
    assert_eq!(group["hooks"][0]["type"], "command");
    let hook = group["hooks"][0]["command"].as_str().unwrap();
    assert_eq!(hook, "provenance prime");
    let context = run_hook(&repo, hook);
    assert_eq!(context, run_hook(&repo, "provenance prime"));
    assert!(
        context.contains("\n## Read before you change code\n"),
        "{context}"
    );
}

#[test]
#[verifies("rule_hook_install_keeps_user_settings", examples)]
#[verifies("rule_hook_install_repeats_without_change", examples)]
fn init_keeps_user_hooks_and_a_second_init_writes_nothing() {
    let temporary = tempfile::tempdir().unwrap();
    let repo = temporary.path().join("repo");
    std::fs::create_dir_all(repo.join(".claude")).unwrap();
    let user = r#"{"permissions":{"allow":["Bash(ls)"]},"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo pre"}]}],"SessionStart":[{"matcher":"startup","hooks":[{"type":"command","command":"echo user"}]}]},"model":"opus"}"#;
    std::fs::write(repo.join(SETTINGS), user).unwrap();

    assert!(init(&repo).status.success());

    let mut after = settings(&repo);
    assert_eq!(
        session_start_commands(&after),
        ["echo user", "provenance prime"]
    );
    after["hooks"]["SessionStart"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    assert_eq!(after, serde_json::from_str::<Value>(user).unwrap());
    let text = std::fs::read_to_string(repo.join(SETTINGS)).unwrap();
    let order: Vec<usize> = ["\"permissions\"", "\"hooks\"", "\"model\""]
        .iter()
        .map(|key| text.find(key).unwrap())
        .collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{text}");

    let written = std::fs::read(repo.join(SETTINGS)).unwrap();
    let modified = std::fs::metadata(repo.join(SETTINGS))
        .unwrap()
        .modified()
        .unwrap();
    let second = init(&repo);
    assert!(second.status.success(), "{second:?}");
    let stdout = String::from_utf8(second.stdout).unwrap();
    assert!(!stdout.contains(SETTINGS), "{stdout}");
    assert_eq!(std::fs::read(repo.join(SETTINGS)).unwrap(), written);
    assert_eq!(
        std::fs::metadata(repo.join(SETTINGS))
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );
}

#[test]
#[verifies("rule_init_installs_codex_session_hook", examples)]
fn init_adds_a_codex_hook_that_prints_prime_and_tells_to_trust_it() {
    let temporary = tempfile::tempdir().unwrap();
    let repo = temporary.path().join("repo");
    std::fs::create_dir_all(repo.join(".codex")).unwrap();
    let user = r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo stop"}]}]}}"#;
    std::fs::write(repo.join(CODEX), user).unwrap();
    let output = init(&repo);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains(&format!(
            "  {CODEX} (added the session start hook; trust it in Codex with /hooks)\n"
        )),
        "{stdout}"
    );
    let codex = json(&repo, CODEX);
    assert_eq!(
        codex["hooks"]["Stop"][0]["hooks"][0]["command"],
        "echo stop"
    );
    assert_eq!(
        codex["hooks"]["SessionStart"],
        settings(&repo)["hooks"]["SessionStart"]
    );
    let hook = codex["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert_eq!(run_hook(&repo, hook), run_hook(&repo, "provenance prime"));
    let second = init(&repo);
    assert!(!String::from_utf8(second.stdout).unwrap().contains(CODEX));
}

#[test]
#[verifies("rule_hook_install_refuses_unreadable_settings", examples)]
fn init_refuses_settings_that_are_not_a_json_object_before_any_write() {
    let users = [
        "{ not json",
        "[1, 2]",
        r#"{"hooks": {"SessionStart": "x"}}"#,
    ];
    for (file, user) in [SETTINGS, CODEX]
        .into_iter()
        .flat_map(|file| users.map(|user| (file, user)))
    {
        let temporary = tempfile::tempdir().unwrap();
        let repo = temporary.path().join("repo");
        let (folder, _) = file.split_once('/').unwrap();
        std::fs::create_dir_all(repo.join(folder)).unwrap();
        std::fs::write(repo.join(file), user).unwrap();

        let output = init(&repo);

        assert!(!output.status.success(), "{file} {user}: {output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(file), "{file} {user}: {stderr}");
        assert_eq!(std::fs::read_to_string(repo.join(file)).unwrap(), user);
        let entries: Vec<_> = std::fs::read_dir(&repo)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, [folder], "{file} {user}");
        assert_eq!(std::fs::read_dir(repo.join(folder)).unwrap().count(), 1);
    }
}
