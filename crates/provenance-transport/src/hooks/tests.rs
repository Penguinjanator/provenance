use super::*;

const SETTINGS: &str = ".claude/settings.json";

/// A project at a new temporary path with `settings` as its Claude Code settings file.
fn project(settings: Option<&str>) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    if let Some(settings) = settings {
        std::fs::create_dir_all(directory.path().join(".claude")).unwrap();
        std::fs::write(directory.path().join(SETTINGS), settings).unwrap();
    }
    directory
}

/// Plan and write the hooks of `directory` with `command`, and give the settings text.
fn install(directory: &Path, command: Option<&'static str>) -> (HookStatus, String) {
    let plan = plan_at(directory, command).unwrap();
    plan.recheck().unwrap();
    let mut journal = FileRollbackJournal::within(directory);
    plan.apply_in(&mut journal).unwrap();
    journal.commit().unwrap();
    let status = plan.files[0].status;
    (
        status,
        std::fs::read_to_string(directory.join(SETTINGS)).unwrap(),
    )
}

const ADDED: &str = r#"{
  "hooks": {
    "SessionStart": [
      {
        "matcher": "startup|clear|compact",
        "hooks": [
          {
            "type": "command",
            "command": "provenance prime"
          }
        ]
      }
    ]
  }
}
"#;

#[test]
#[provenance_macros::verifies("rule_init_installs_claude_session_hook", examples)]
fn a_missing_settings_file_gets_the_hook() {
    let directory = project(None);
    assert_eq!(
        install(directory.path(), Some("provenance")),
        (HookStatus::Added, ADDED.to_owned())
    );
}

#[test]
#[provenance_macros::verifies("rule_init_installs_codex_session_hook", examples)]
fn a_missing_codex_hook_file_gets_the_same_hook() {
    let directory = project(None);
    let plan = plan_at(directory.path(), Some("provenance")).unwrap();
    let harnesses: Vec<Harness> = plan.files.iter().map(|file| file.harness).collect();
    assert_eq!(harnesses, [Harness::ClaudeCode, Harness::Codex]);
    assert_eq!(plan.files[1].status, HookStatus::Added);
    let mut journal = FileRollbackJournal::within(directory.path());
    plan.apply_in(&mut journal).unwrap();
    journal.commit().unwrap();
    assert_eq!(
        std::fs::read_to_string(directory.path().join(".codex/hooks.json")).unwrap(),
        ADDED
    );
}

#[test]
#[provenance_macros::verifies("rule_hook_install_keeps_user_settings", examples)]
fn the_hook_keeps_each_user_key_and_hook_in_its_order() {
    let user = r#"{"zeta":1,"hooks":{"Stop":[],"SessionStart":[{"matcher":"startup","hooks":[{"type":"command","command":"echo hi"}]}]},"alpha":[1.5,true,null]}"#;
    let directory = project(Some(user));
    let (status, text) = install(directory.path(), Some("provenance"));
    assert_eq!(status, HookStatus::Added);
    let compact: serde_json::Value = serde_json::from_str(&text).unwrap();
    let keys: Vec<&str> = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix('"')?.split_once("\":"))
        .map(|(key, _)| key)
        .collect();
    assert_eq!(
        keys,
        [
            "zeta",
            "hooks",
            "Stop",
            "SessionStart",
            "matcher",
            "hooks",
            "type",
            "command"
        ]
        .into_iter()
        .chain(["matcher", "hooks", "type", "command", "alpha"])
        .collect::<Vec<_>>()
    );
    assert_eq!(
        compact["hooks"]["SessionStart"][0]["hooks"][0]["command"],
        "echo hi"
    );
    assert_eq!(
        compact["hooks"]["SessionStart"][1]["hooks"][0]["command"],
        "provenance prime"
    );
    assert_eq!(compact["alpha"], serde_json::json!([1.5, true, null]));
}

#[test]
#[provenance_macros::verifies("rule_hook_install_repeats_without_change", examples)]
fn a_second_plan_changes_nothing() {
    let directory = project(Some("{ \"hooks\" : { \"SessionStart\": [] } }"));
    install(directory.path(), Some("provenance"));
    let written = std::fs::read(directory.path().join(SETTINGS)).unwrap();
    let plan = plan_at(directory.path(), Some("provenance")).unwrap();
    assert!(plan.is_unchanged());
    assert_eq!(plan.files[0].after, written);
    let plan = plan_at(directory.path(), None).unwrap();
    assert!(plan.is_unchanged());
}

#[test]
#[provenance_macros::verifies("rule_hook_install_repeats_without_change", examples)]
fn a_hook_with_its_keys_in_another_order_is_unchanged() {
    let user = r#"{"hooks":{"SessionStart":[{"hooks":[{"command":"provenance prime","type":"command"}],"matcher":"startup|clear|compact"}]}}"#;
    let directory = project(Some(user));
    let plan = plan_at(directory.path(), Some("provenance")).unwrap();
    assert_eq!(plan.files[0].status, HookStatus::Unchanged);
    assert_eq!(plan.files[0].after, user.as_bytes());
}

#[test]
fn a_new_command_replaces_the_provenance_hook_in_its_place() {
    let user = r#"{"hooks":{"SessionStart":[{"matcher":"startup","hooks":[{"type":"command","command":"provenance prime"},{"type":"command","command":"echo kept"}]},{"hooks":[{"type":"command","command":"echo last"}]}]}}"#;
    let directory = project(Some(user));
    let command = "pnpm exec ./node_modules/.bin/provenance";
    let (status, text) = install(directory.path(), Some(command));
    assert_eq!(status, HookStatus::Updated);
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let groups = value["hooks"]["SessionStart"].as_array().unwrap();
    let commands: Vec<&str> = groups
        .iter()
        .flat_map(|group| group["hooks"].as_array().unwrap())
        .map(|hook| hook["command"].as_str().unwrap())
        .collect();
    assert_eq!(
        commands,
        [
            &format!("{command} prime") as &str,
            "echo kept",
            "echo last"
        ]
    );
    // Without a command, the plan keeps the command of the Provenance hook.
    assert!(plan_at(directory.path(), None).unwrap().is_unchanged());
}

#[test]
#[provenance_macros::verifies("rule_hook_install_refuses_unreadable_settings", examples)]
fn a_settings_file_of_the_wrong_shape_is_refused() {
    for (settings, message) in [
        ("not json", "is not valid JSON"),
        (
            "[]",
            "the root value of .claude/settings.json is not a JSON object",
        ),
        (r#"{"hooks":[]}"#, "the hooks value"),
        (
            r#"{"hooks":{"SessionStart":{}}}"#,
            "the hooks.SessionStart value",
        ),
    ] {
        let directory = project(Some(settings));
        let error = plan_at(directory.path(), Some("provenance")).err().unwrap();
        assert!(
            format!("{error:#}").contains(message),
            "{settings}: {error:#}"
        );
    }
}

#[test]
#[provenance_macros::verifies("rule_init_apply_rolls_back_owned_changes", examples)]
fn a_rollback_restores_the_settings_file() {
    let user = "{\"theme\": \"dark\"}\n";
    let directory = project(Some(user));
    let plan = plan_at(directory.path(), Some("provenance")).unwrap();
    let mut journal = FileRollbackJournal::within(directory.path());
    plan.apply_in(&mut journal).unwrap();
    assert_ne!(
        std::fs::read_to_string(directory.path().join(SETTINGS)).unwrap(),
        user
    );
    journal.rollback().unwrap();
    assert_eq!(
        std::fs::read_to_string(directory.path().join(SETTINGS)).unwrap(),
        user
    );
}
