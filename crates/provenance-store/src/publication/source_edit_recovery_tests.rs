use crate::stopped_child::{files_named, names, run_as_child, stop_in_child, Entry};
use crate::{
    layout::ProvenanceLayout,
    operations::files::RepositoryFiles,
    publication::{
        with_repository_publication, with_staged_state_and_source_edit, SourceEditRecoveryFailure,
    },
    test_probes,
};
use camino::Utf8Path;
use provenance_macros::verifies;

pub(super) const BEFORE: &[u8] = b"before\n";
pub(super) const AFTER: &[u8] = b"after\n";

pub(super) fn canonical_root(temp: &tempfile::TempDir) -> camino::Utf8PathBuf {
    camino::Utf8PathBuf::from_path_buf(dunce::canonicalize(temp.path()).unwrap()).unwrap()
}

pub(super) fn fixture() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root_path = canonical_root(&temp);
    let root = root_path.as_path();
    let layout = ProvenanceLayout::new(root);
    std::fs::create_dir_all(layout.state_dir()).unwrap();
    std::fs::write(layout.state_dir().join("value"), BEFORE).unwrap();
    std::fs::write(root.join("source.txt"), BEFORE).unwrap();
    temp
}

pub(super) fn try_publish(root: &Utf8Path) -> anyhow::Result<()> {
    let layout = ProvenanceLayout::new(root);
    let files = RepositoryFiles::open(root).unwrap();
    let held = files
        .read_bounded(Utf8Path::new("source.txt"), 1024)
        .unwrap();
    with_repository_publication(&layout, |section| {
        with_staged_state_and_source_edit(section, held, AFTER, |staged| {
            staged.publish_shard(&staged.layout.state_dir().join("value"), AFTER.to_vec())
        })
    })
}

pub(super) fn publish(root: &Utf8Path) {
    try_publish(root).unwrap();
}

/// The source file and the state value of the fixture at `root`.
pub(super) fn published(root: &Utf8Path) -> (Vec<u8>, Vec<u8>) {
    let layout = ProvenanceLayout::new(root);
    (
        std::fs::read(root.join("source.txt")).unwrap(),
        std::fs::read(layout.state_dir().join("value")).unwrap(),
    )
}

/// The test that the stop tests run as a child.
pub(super) const CHILD: &str = "operations::files::tests::source_edit_recovery_tests::crash_child";

#[test]
fn crash_child() {
    run_as_child(
        &[
            "state_prepared",
            "repository_file_clone_parent",
            "source_edit_temp_prepared",
            "source_edit_prepared",
            "repository_file_after_displace",
            "state_file_installed",
            "source_edit_state_installed",
            "repository_file_unlink_backup",
            "source_edit_file_installed",
        ],
        publish,
    );
}

/// The test that the recovery stop tests run as a child: its section entry
/// completes the stopped source edit.
const RECOVERY_CHILD: &str = "operations::files::tests::source_edit_recovery_tests::recovery_child";

#[test]
fn recovery_child() {
    run_as_child(
        &[
            "repository_file_after_displace",
            "state_file_installed",
            "source_edit_state_installed",
            "repository_file_unlink_backup",
            "source_edit_file_installed",
        ],
        |root| with_repository_publication(&ProvenanceLayout::new(root), |_| Ok(())).unwrap(),
    );
}

/// At each stop of the write after its marker, and at each stop of the
/// recovery of a write that stopped after its marker, the live state
/// directory exists. The next section entry gives the new file with the new
/// state.
#[test]
#[verifies("rule_stopped_write_completes_after_its_marker", examples)]
#[verifies("rule_shared_entry_recovers_under_the_exclusive_lock", examples)]
fn each_stop_of_a_source_edit_and_of_its_recovery_keeps_the_state_and_completes() {
    let recovery_stops = [
        "repository_file_after_displace",
        "state_file_installed",
        "source_edit_state_installed",
        "repository_file_unlink_backup",
        "source_edit_file_installed",
    ];
    let stops = recovery_stops.iter().map(|phase| (*phase, None)).chain(
        recovery_stops
            .iter()
            .map(|phase| (*phase, Some("source_edit_prepared"))),
    );
    for ((phase, first), entry) in stops.flat_map(|stop| Entry::BOTH.map(|entry| (stop, entry))) {
        let temp = fixture();
        let root_path = canonical_root(&temp);
        let root = root_path.as_path();
        let layout = ProvenanceLayout::new(root);
        if let Some(first) = first {
            stop_in_child(CHILD, root, first);
            stop_in_child(RECOVERY_CHILD, root, phase);
        } else {
            stop_in_child(CHILD, root, phase);
        }
        assert!(layout.state_dir().is_dir(), "{phase} {first:?}");

        let read = entry.run(&layout, || Ok(published(root))).unwrap();
        assert_eq!(
            read,
            (AFTER.to_vec(), AFTER.to_vec()),
            "{phase} {first:?} {entry:?}"
        );
        assert!(
            !layout.source_edit_marker_path().exists(),
            "{phase} {first:?}"
        );
    }
}

#[test]
#[verifies("rule_shared_entry_recovers_under_the_exclusive_lock", examples)]
fn each_source_edit_phase_recovers_matching_file_and_state() {
    for (phase, entry) in Entry::each([
        "source_edit_prepared",
        "state_file_installed",
        "source_edit_state_installed",
        "source_edit_file_installed",
    ]) {
        let temp = fixture();
        let root_path = canonical_root(&temp);
        let root = root_path.as_path();
        stop_in_child(CHILD, root, phase);

        let layout = ProvenanceLayout::new(root);
        let read = entry.run(&layout, || Ok(published(root))).unwrap();
        assert_eq!(read, (AFTER.to_vec(), AFTER.to_vec()), "{phase} {entry:?}");
        assert_eq!(published(root), (AFTER.to_vec(), AFTER.to_vec()), "{phase}");
        assert!(!layout.source_edit_marker_path().exists(), "{phase}");
        assert_eq!(prepared_files(root), Vec::<String>::new(), "{phase}");
    }
}

/// The names of the prepared files of a source edit next to the target.
pub(super) fn prepared_files(root: &Utf8Path) -> Vec<String> {
    files_named(root, ".source.txt.provenance-", ".tmp")
}

/// A stop after the state is staged and before the record of the prepared
/// file, and a stop after the prepared file and before the marker.
#[test]
#[verifies("rule_stopped_write_leaves_no_transaction_data", examples)]
#[verifies("rule_shared_entry_recovers_under_the_exclusive_lock", examples)]
fn a_stopped_source_edit_leaves_no_transaction_after_the_next_section_entry() {
    for (phase, entry) in Entry::each(["state_prepared", "source_edit_temp_prepared"]) {
        let temp = fixture();
        let root_path = canonical_root(&temp);
        let root = root_path.as_path();
        let layout = ProvenanceLayout::new(root);
        stop_in_child(CHILD, root, phase);
        assert_eq!(
            names(&layout.source_edit_transactions_dir()).len(),
            1,
            "{phase}: the stopped write left its transaction"
        );
        assert!(!layout.source_edit_marker_path().exists(), "{phase}");
        assert_eq!(
            prepared_files(root).len(),
            usize::from(phase == "source_edit_temp_prepared"),
            "{phase}: the stopped write left its prepared file"
        );

        let read = entry.run(&layout, || Ok(published(root))).unwrap();
        assert_eq!(
            read,
            (BEFORE.to_vec(), BEFORE.to_vec()),
            "{phase} {entry:?}"
        );

        assert_eq!(
            names(&layout.source_edit_transactions_dir()),
            Vec::<String>::new(),
            "{phase}: the cache keeps no transaction data"
        );
        assert_eq!(
            published(root),
            (BEFORE.to_vec(), BEFORE.to_vec()),
            "{phase}"
        );
        assert_eq!(prepared_files(root), Vec::<String>::new(), "{phase}");
    }
}

/// The marker names the edit, so the entry completes the state before it
/// refuses for the changed file.
#[test]
#[verifies("rule_changed_source_refusal_keeps_a_whole_state", examples)]
#[verifies("rule_shared_entry_recovers_under_the_exclusive_lock", examples)]
fn recovery_refuses_third_file_bytes_without_overwriting_them() {
    for entry in Entry::BOTH {
        let temp = fixture();
        let root_path = canonical_root(&temp);
        let root = root_path.as_path();
        stop_in_child(CHILD, root, "source_edit_prepared");
        std::fs::write(root.join("source.txt"), b"external\n").unwrap();
        let layout = ProvenanceLayout::new(root);

        let error = entry.run(&layout, || Ok(())).unwrap_err();

        assert!(matches!(
            error.downcast_ref::<SourceEditRecoveryFailure>(),
            Some(SourceEditRecoveryFailure::ExternalChange { .. })
        ));
        assert_eq!(published(root), (b"external\n".to_vec(), AFTER.to_vec()));
        assert!(layout.source_edit_marker_path().exists());
    }
}

#[test]
fn file_install_refusal_keeps_the_state_and_the_external_bytes() {
    let temp = fixture();
    let root_path = canonical_root(&temp);
    let root = root_path.as_path();
    let source = root.join("source.txt");
    let changed = source.clone();
    test_probes::arm("source_edit_prepared", move || {
        std::fs::write(&changed, b"external\n").unwrap();
        Ok(())
    });

    let result = std::panic::catch_unwind(|| publish(root));
    test_probes::disarm("source_edit_prepared");

    assert!(result.is_err());
    let layout = ProvenanceLayout::new(root);
    assert_eq!(std::fs::read(source).unwrap(), b"external\n");
    assert_eq!(
        std::fs::read(layout.state_dir().join("value")).unwrap(),
        BEFORE
    );
    assert!(!layout.source_edit_marker_path().exists());
}

#[test]
#[verifies("rule_shared_entry_recovers_under_the_exclusive_lock", examples)]
fn final_marker_clears_when_cleanup_lost_its_result() {
    for entry in Entry::BOTH {
        let temp = fixture();
        let root_path = canonical_root(&temp);
        let root = root_path.as_path();
        stop_in_child(CHILD, root, "source_edit_file_installed");
        let layout = ProvenanceLayout::new(root);
        let marker: serde_json::Value =
            serde_json::from_slice(&std::fs::read(layout.source_edit_marker_path()).unwrap())
                .unwrap();
        let transaction = Utf8Path::new(marker["transaction_dir"].as_str().unwrap());
        std::fs::remove_dir_all(transaction).unwrap();

        let read = entry.run(&layout, || Ok(published(root))).unwrap();

        assert_eq!(read, (AFTER.to_vec(), AFTER.to_vec()), "{entry:?}");
        assert_eq!(published(root), (AFTER.to_vec(), AFTER.to_vec()));
        assert!(!layout.source_edit_marker_path().exists());
    }
}

/// The file install fails after its backup check and puts the target back,
/// so no file changed: the write clears its marker and fails, and the state
/// keeps its old bytes.
#[test]
fn a_file_install_that_puts_the_target_back_ends_the_write_with_no_change() {
    let temp = fixture();
    let root_path = canonical_root(&temp);
    let root = root_path.as_path();
    test_probes::crash_at("repository_file_after_backup_check");

    let result = try_publish(root);
    test_probes::disarm("repository_file_after_backup_check");

    assert!(result.is_err());
    let layout = ProvenanceLayout::new(root);
    assert!(!layout.source_edit_marker_path().exists());
    assert_eq!(published(root), (BEFORE.to_vec(), BEFORE.to_vec()));
    with_repository_publication(&layout, |_| Ok(())).unwrap();
    assert_eq!(published(root), (BEFORE.to_vec(), BEFORE.to_vec()));
    assert_eq!(prepared_files(root), Vec::<String>::new());
}

/// A file and a link in the source-edit transaction directory are entries
/// that no write makes, so the test puts them there itself.
#[cfg(unix)]
#[test]
#[verifies("rule_recovery_stays_in_cache", examples)]
#[verifies("rule_shared_entry_recovers_under_the_exclusive_lock", examples)]
fn a_file_and_a_link_in_the_source_edit_transactions_stay_and_the_section_opens() {
    for entry in Entry::BOTH {
        let temp = fixture();
        let root_path = canonical_root(&temp);
        let root = root_path.as_path();
        let layout = ProvenanceLayout::new(root);
        let outside = root.join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("sentinel"), "keep").unwrap();
        let transactions = layout.source_edit_transactions_dir();
        std::fs::create_dir_all(&transactions).unwrap();
        std::fs::write(transactions.join("file"), "keep").unwrap();
        std::os::unix::fs::symlink(&outside, transactions.join("link")).unwrap();

        entry.run(&layout, || Ok(())).unwrap();

        assert_eq!(names(&transactions), ["file", "link"], "{entry:?}");
        let sentinel = std::fs::read_to_string(outside.join("sentinel")).unwrap();
        assert_eq!(sentinel, "keep", "{entry:?}");
    }
}

/// The probe after the `FileInstalled` marker takes the write permission from
/// the source-edit transaction directory, so the removal of the transaction
/// removes its contents and then fails.
#[cfg(unix)]
#[test]
#[verifies("rule_published_write_succeeds_when_its_cleanup_fails", examples)]
fn a_published_source_edit_answers_success_when_the_removal_of_its_transaction_fails() {
    use std::os::unix::fs::PermissionsExt;
    let temp = fixture();
    let root_path = canonical_root(&temp);
    let root = root_path.as_path();
    let layout = ProvenanceLayout::new(root);
    let transactions = layout.source_edit_transactions_dir();
    let locked = transactions.clone();
    test_probes::arm("source_edit_file_installed", move || {
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500))?;
        Ok(())
    });

    let answer = try_publish(root);
    test_probes::disarm("source_edit_file_installed");
    let left = names(&transactions);
    std::fs::set_permissions(&transactions, std::fs::Permissions::from_mode(0o755)).unwrap();

    answer.unwrap();
    assert_eq!(left.len(), 1, "the transaction stays");
    assert_eq!(names(&transactions.join(&left[0])), Vec::<String>::new());
    assert!(layout.source_edit_marker_path().exists());
    assert_eq!(published(root), (AFTER.to_vec(), AFTER.to_vec()));
    with_repository_publication(&layout, |_| Ok(())).unwrap();
    assert_eq!(names(&transactions), Vec::<String>::new());
    assert!(!layout.source_edit_marker_path().exists());
    assert_eq!(published(root), (AFTER.to_vec(), AFTER.to_vec()));
}

/// The write stops after its `FileInstalled` marker. With no write permission
/// on the source-edit transaction directory, the next section entry removes
/// the contents of the transaction and then fails to remove the transaction.
#[cfg(unix)]
#[test]
#[verifies("rule_stopped_write_leaves_no_transaction_data", examples)]
#[verifies("rule_failed_removal_of_stopped_write_names_its_path", examples)]
#[verifies("rule_shared_entry_recovers_under_the_exclusive_lock", examples)]
fn a_section_entry_ends_a_published_source_edit_whose_transaction_is_removed_in_part() {
    use std::os::unix::fs::PermissionsExt;
    let temp = fixture();
    let root_path = canonical_root(&temp);
    let root = root_path.as_path();
    let layout = ProvenanceLayout::new(root);
    stop_in_child(CHILD, root, "source_edit_file_installed");
    let transactions = layout.source_edit_transactions_dir();
    let transaction = transactions.join(&names(&transactions)[0]);

    std::fs::set_permissions(&transactions, std::fs::Permissions::from_mode(0o500)).unwrap();
    let failed = with_repository_publication(&layout, |_| Ok(()));
    std::fs::set_permissions(&transactions, std::fs::Permissions::from_mode(0o755)).unwrap();
    let error = crate::write_error::WriteError(failed.unwrap_err());
    assert!(matches!(
        error.safe(),
        crate::write_error::WriteFailure::WriteFailed { .. }
    ));
    assert_eq!(
        format!("{:#}", error.0),
        format!(
            "remove transaction directory {transaction}: {}",
            std::io::Error::from_raw_os_error(13)
        )
    );
    assert_eq!(
        names(&transaction),
        Vec::<String>::new(),
        "a part is removed"
    );
    assert!(layout.source_edit_marker_path().exists());
    assert_eq!(published(root), (AFTER.to_vec(), AFTER.to_vec()));

    let read = Entry::Read.run(&layout, || Ok(published(root))).unwrap();

    assert_eq!(read, (AFTER.to_vec(), AFTER.to_vec()));
    assert_eq!(names(&transactions), Vec::<String>::new());
    assert!(!layout.source_edit_marker_path().exists());
    assert_eq!(published(root), (AFTER.to_vec(), AFTER.to_vec()));
}

/// The child stops in the write of the prepared marker: after the probe
/// before that write, the system ends the child at the first byte of the
/// temporary file of the marker.
#[cfg(target_os = "linux")]
#[test]
#[verifies("rule_stopped_write_leaves_no_transaction_data", examples)]
#[verifies("rule_shared_entry_recovers_under_the_exclusive_lock", examples)]
fn a_stop_in_the_write_of_the_source_edit_marker_leaves_no_file_after_the_next_section_entry() {
    for entry in Entry::BOTH {
        let temp = fixture();
        let root_path = canonical_root(&temp);
        let root = root_path.as_path();
        let layout = ProvenanceLayout::new(root);
        crate::stopped_child::stop_in_child_at_file_size(
            CHILD,
            root,
            "source_edit_temp_prepared",
            0,
        );
        let marker_temporaries = || {
            files_named(
                &layout.cache_dir(),
                ".source-edit-publication.json.",
                ".tmp",
            )
        };
        assert_eq!(
            marker_temporaries().len(),
            1,
            "the stop left the temporary file of the marker"
        );
        assert!(!layout.source_edit_marker_path().exists());

        let read = entry.run(&layout, || Ok(published(root))).unwrap();

        assert_eq!(read, (BEFORE.to_vec(), BEFORE.to_vec()), "{entry:?}");
        assert_eq!(marker_temporaries(), Vec::<String>::new());
        assert_eq!(
            names(&layout.source_edit_transactions_dir()),
            Vec::<String>::new()
        );
        assert_eq!(prepared_files(root), Vec::<String>::new());
    }
}

/// A source edit whose stage changes no state key installs its file, and
/// leaves no transaction and no marker. No Rule: the graph has no active Rule
/// that a source edit replaces its file; this test pins the exception to
/// `rule_empty_write_set_writes_no_data` that its description states.
#[test]
fn a_source_edit_with_no_state_key_replaces_its_file() {
    let temp = fixture();
    let root_path = canonical_root(&temp);
    let root = root_path.as_path();
    let layout = ProvenanceLayout::new(root);
    let files = RepositoryFiles::open(root).unwrap();
    let held = files
        .read_bounded(Utf8Path::new("source.txt"), 1024)
        .unwrap();

    with_repository_publication(&layout, |section| {
        with_staged_state_and_source_edit(section, held, AFTER, |_| Ok(()))
    })
    .unwrap();

    assert_eq!(published(root), (AFTER.to_vec(), BEFORE.to_vec()));
    assert_eq!(
        names(&layout.source_edit_transactions_dir()),
        Vec::<String>::new()
    );
    assert!(!layout.source_edit_marker_path().exists());
}
