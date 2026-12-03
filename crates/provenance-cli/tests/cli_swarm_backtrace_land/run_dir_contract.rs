use super::bounded_process::{provenance, Bounded};
use super::support::{create_source, init_repo, write_run_dir};
use provenance_macros::verifies;

fn land(repo: &str, run_dir: &std::path::Path) -> assert_cmd::assert::Assert {
    let run_dir = run_dir.to_string_lossy().to_string();
    provenance()
        .args([
            "swarm-backtrace",
            "land",
            "--repo",
            repo,
            "--scope",
            "default",
            "--run-dir",
            &run_dir,
            "--format",
            "json",
        ])
        .bounded_assert()
}

#[test]
#[verifies("rule_swarm_land_reads_contract_paths", examples)]
fn swarm_backtrace_land_refuses_merge_output_under_another_name() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo").to_string_lossy().to_string();
    let run_dir = dir.path().join("run");
    init_repo(&repo);
    create_source(&repo);
    write_run_dir(&run_dir, "Publishing is guarded by worker assignment.");
    std::fs::rename(
        run_dir.join("merge/merged.json"),
        run_dir.join("merge/merge.json"),
    )
    .unwrap();
    let other = run_dir.join("merge").join("merge.json");
    let expected = run_dir.join("merge").join("merged.json");

    let assert = land(&repo, &run_dir).failure();
    // The error is JSON, so a Windows path in stderr has escaped separators.
    let error: serde_json::Value = serde_json::from_slice(&assert.get_output().stderr).unwrap();
    let message = error["error"]["message"].as_str().unwrap();
    assert!(
        message.contains(other.to_string_lossy().as_ref()),
        "{message}"
    );
    assert!(
        message.contains(expected.to_string_lossy().as_ref()),
        "{message}"
    );
}

#[test]
fn swarm_backtrace_land_names_the_read_paths_when_the_run_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo").to_string_lossy().to_string();
    let run_dir = dir.path().join("run");
    init_repo(&repo);
    create_source(&repo);
    std::fs::create_dir_all(&run_dir).unwrap();
    std::fs::write(run_dir.join("notes.json"), r#"{"scratch": true}"#).unwrap();

    land(&repo, &run_dir)
        .failure()
        .stderr(predicates::str::contains(
            "swarm run contains no landable records",
        ))
        .stderr(predicates::str::contains("extractors/"))
        .stderr(predicates::str::contains("refuters/"))
        .stderr(predicates::str::contains("contributions/"))
        .stderr(predicates::str::contains("merge/merged.json"));
}

/// Splits the merge output across its three named files, adds a
/// contribution under `contributions/`, and puts a copy of a record beside
/// each of them. The copies would collide if land read them.
#[test]
#[verifies("rule_swarm_land_reads_contract_paths", examples)]
fn swarm_backtrace_land_reads_each_contract_path_and_no_other_file() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo").to_string_lossy().to_string();
    let run_dir = dir.path().join("run");
    init_repo(&repo);
    create_source(&repo);
    write_run_dir(&run_dir, "Publishing is guarded by worker assignment.");
    let read = |path: &str| -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(run_dir.join(path)).unwrap()).unwrap()
    };
    let write = |path: &str, value: &serde_json::Value| {
        let path = run_dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, value.to_string()).unwrap();
    };
    let merge = read("merge/merged.json");
    write(
        "merge/merged.json",
        &serde_json::json!({"synthesis_packet": merge["synthesis_packet"]}),
    );
    write(
        "merged.json",
        &serde_json::json!({"proposals": merge["proposals"]}),
    );
    write(
        "merge.json",
        &serde_json::json!({"assertions": merge["assertions"]}),
    );
    let mut extra = read("extractors/auth.json");
    extra["contribution"]["id"] = serde_json::json!("contrib_backtrace_extract_auth_more");
    extra["contribution"]["participant_slot"] = serde_json::json!("extract_auth_more");
    extra["contribution"]["material_claims"] = serde_json::json!([]);
    extra["contribution"]["evidence_references"][0]["reference_id"] =
        serde_json::json!("evidence_auth_guard_more");
    write("contributions/auth.json", &extra);

    write("merge/assertion.sample.json", &merge["assertions"][0]);
    write(
        "notes.json",
        &serde_json::json!({"proposals": merge["proposals"]}),
    );
    write("scratch/auth.json", &read("extractors/auth.json"));
    std::fs::copy(
        run_dir.join("refuters/auth.json"),
        run_dir.join("refuters/auth.json.bak"),
    )
    .unwrap();

    let output = land(&repo, &run_dir).success().get_output().stdout.clone();
    let landed: serde_json::Value = serde_json::from_slice(&output).unwrap();
    for (field, count) in [
        ("contributions", 3),
        ("synthesis_packets", 1),
        ("proposals", 1),
        ("assertions", 1),
    ] {
        assert_eq!(
            landed[field],
            serde_json::json!(count),
            "{field} in {landed}"
        );
    }
}
