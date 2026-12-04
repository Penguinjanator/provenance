use super::held_file_tests::stage_two_new_shards;
use super::read_only::tests::{record_kind_repositories, scope};
use super::*;
use crate::state_store::RecordStamp::ResolveFromRepository as StampFromGit;
use provenance_core::NodeType;
use provenance_macros::verifies;

/// The probe reads the record kinds on another thread while the
/// publication installs its files. The read takes no lock, so it does not
/// wait, and it reads the live files.
#[test]
#[verifies("rule_read_only_section_stays_inside_the_store", examples)]
fn read_only_record_kinds_in_the_publication_install_read_the_live_files() {
    let (_directory, live, _copy) = record_kind_repositories();
    let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
    crate::test_probes::arm("state_installed", {
        let answer = answer.clone();
        let live = live.clone();
        move || {
            let live = live.clone();
            let reader =
                std::thread::spawn(move || read_only_record_kinds(&live, &scope(), "source_help"));
            answer.replace(Some(reader.join().expect("the reader does not panic")));
            Ok(())
        }
    });
    let published = with_repository_publication(&live, |held| {
        with_staged_state(held, false, StampFromGit, stage_two_new_shards)
    });
    crate::test_probes::disarm("state_installed");
    published.unwrap();
    let answer = answer.take().expect("the publication reached the install");
    assert_eq!(answer.unwrap(), vec![NodeType::Source]);
    assert_eq!(
        read_only_record_kinds(&live, &scope(), "source_help").unwrap(),
        vec![NodeType::Source],
        "after the publication the record is found again"
    );
}

#[test]
#[verifies("rule_read_only_store_refuses_writes", examples)]
fn a_read_only_write_is_refused_and_creates_no_path() {
    let (_directory, _live, copy) = record_kind_repositories();
    let shard = crate::shards::path_for(&copy, &scope(), NodeType::Source);
    let before = std::fs::read(&shard).unwrap();
    let imported = provenance_core::ScopeId::new("imported").unwrap();
    with_read_only_validation(&copy, |store| {
        assert!(store
            .mutate_jsonl_records(&shard, |records: &mut Vec<serde_json::Value>| {
                records.clear();
                Ok(())
            })
            .is_err());
        assert!(store
            .mutate_jsonl_records_if(&shard, |_: &mut Vec<serde_json::Value>| Ok(true))
            .is_err());
        assert!(store
            .permitting(&[shard.as_path()], "*", |_| Ok(()))
            .is_err());
        assert!(with_staged_state(store, false, StampFromGit, |_| Ok(())).is_err());
        let mut sources = store.list_sources(&scope())?;
        sources[0].id = provenance_core::StableId::new("source_not_in_repository")?;
        let refusals = [
            store
                .import_scope(
                    &imported,
                    &crate::state_store::ScopeShards {
                        sources: &sources,
                        ..Default::default()
                    },
                )
                .map(drop),
            store
                .begin_verification(
                    scope(),
                    crate::state_store::BeginVerificationInput {
                        rule: Some("rule_absent".to_string()),
                        declaration: None,
                        key: "check".to_string(),
                        method: "examples".to_string(),
                        declared_by: "tester".to_string(),
                        file: Some("tests/check.rs".into()),
                        symbol: None,
                        commit: None,
                    },
                    provenance_core::VerificationMethod::Examples,
                )
                .map(drop),
            store
                .complete_verification(
                    &scope(),
                    crate::state_store::CompleteVerificationInput {
                        run: "run_absent".to_string(),
                        status: "passed".to_string(),
                        error: None,
                    },
                )
                .map(drop),
        ];
        for refusal in refusals {
            assert!(refusal.unwrap_err().to_string().contains("cannot write"));
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(std::fs::read(&shard).unwrap(), before);
    for path in [
        copy.scopes_dir().join(imported.as_str()),
        copy.verification_runs_path(&scope()),
        copy.verification_runs_lock_path(&scope()),
        copy.publication_lock_path(),
        copy.cache_dir(),
        copy.import_transactions_dir(),
    ] {
        assert!(!path.exists(), "{path} exists");
    }
}
