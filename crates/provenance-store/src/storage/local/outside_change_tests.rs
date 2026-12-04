//! A whole set whose live file a person changes after the marker of its
//! write and before its install completes, as a `git pull` can do while a
//! reader holds a state file on Windows.

use super::live_entry::key_path;
use super::marked_write_tests::{live, new_set, on_disk, KEYS};
use super::LocalStateStorage;
use crate::publication::with_repository_publication;
use crate::storage::StateStorage;
use crate::test_probes;
use provenance_macros::verifies;

/// The install fails after the first key, so the write answers success and
/// its marker stays. A person then writes the third key. The next section
/// entry refuses with the path of that file and the marker, names the two
/// keys that are not installed, and the file keeps the bytes of the person.
#[test]
#[verifies("rule_recovery_keeps_a_state_file_changed_outside_the_write", examples)]
fn the_next_section_entry_refuses_a_file_that_changed_outside_the_write() {
    let temp = tempfile::tempdir().unwrap();
    let layout = live(&temp);
    test_probes::arm("state_file_installed", || {
        anyhow::bail!("injected install failure")
    });
    with_repository_publication(&layout, |_| {
        LocalStateStorage::new(layout.clone()).publish(new_set())?;
        Ok(())
    })
    .unwrap();
    test_probes::disarm("state_file_installed");
    assert!(layout.publication_marker_path().exists());
    let changed = key_path(&layout.state_dir(), KEYS[2]);
    std::fs::write(&changed, "pulled").unwrap();

    let error = with_repository_publication(&layout, |_| Ok(())).unwrap_err();

    let error = format!("{error:#}");
    let marker = layout.publication_marker_path();
    assert!(
        error.contains(&format!("state file {changed} changed")),
        "{error}"
    );
    assert!(error.contains(&format!("remove {marker}")), "{error}");
    assert!(
        error.contains(&format!("not installed: {}, {}.", KEYS[1], KEYS[2])),
        "{error}"
    );
    assert!(
        error.contains("has the only copy of their content"),
        "{error}"
    );
    assert_eq!(on_disk(&layout), ["new", "old", "pulled"]);
    assert!(marker.exists());
}

/// A person removes a file that the write puts and that existed before
/// the write. The next section entry refuses, and installs no file.
#[test]
#[verifies("rule_recovery_keeps_a_state_file_changed_outside_the_write", examples)]
fn the_next_section_entry_refuses_a_file_that_was_removed_outside_the_write() {
    let temp = tempfile::tempdir().unwrap();
    let layout = live(&temp);
    test_probes::arm("state_file_installed", || {
        anyhow::bail!("injected install failure")
    });
    with_repository_publication(&layout, |_| {
        LocalStateStorage::new(layout.clone()).publish(new_set())?;
        Ok(())
    })
    .unwrap();
    test_probes::disarm("state_file_installed");
    let removed = key_path(&layout.state_dir(), KEYS[1]);
    std::fs::remove_file(&removed).unwrap();

    let error = with_repository_publication(&layout, |_| Ok(())).unwrap_err();

    let error = format!("{error:#}");
    assert!(
        error.contains(&format!("state file {removed} changed")),
        "{error}"
    );
    assert!(!removed.exists());
    assert_eq!(
        std::fs::read_to_string(layout.state_dir().join(KEYS[2])).unwrap(),
        "old"
    );
}

/// The install fails after the first key, so the write answers success and
/// its marker stays. A person then changes the first key, which the write
/// installed. The next section entry refuses with the path of that file and
/// names the two keys that are not installed, with the staged directory as
/// the only copy of them.
#[test]
#[verifies("rule_recovery_keeps_a_state_file_changed_outside_the_write", examples)]
fn the_next_section_entry_refuses_an_installed_file_that_changed_outside_the_write() {
    let temp = tempfile::tempdir().unwrap();
    let layout = live(&temp);
    test_probes::arm("state_file_installed", || {
        anyhow::bail!("injected install failure")
    });
    with_repository_publication(&layout, |_| {
        LocalStateStorage::new(layout.clone()).publish(new_set())?;
        Ok(())
    })
    .unwrap();
    test_probes::disarm("state_file_installed");
    let changed = key_path(&layout.state_dir(), KEYS[0]);
    std::fs::write(&changed, "pulled").unwrap();

    let error = with_repository_publication(&layout, |_| Ok(())).unwrap_err();

    let error = format!("{error:#}");
    assert!(
        error.contains(&format!("state file {changed} changed")),
        "{error}"
    );
    assert!(
        error.contains(&format!("not installed: {}, {}.", KEYS[1], KEYS[2])),
        "{error}"
    );
    assert!(error.contains("the only copy"), "{error}");
    assert_eq!(on_disk(&layout), ["pulled", "old", "old"]);
    assert!(layout.publication_marker_path().exists());
}
