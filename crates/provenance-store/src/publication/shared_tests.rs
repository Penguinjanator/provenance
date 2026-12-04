//! Reads of canonical state in the shared section: they do not wait for each
//! other, a waiting write stops new reads, and a read that finds the data of
//! a stopped write gets the recovered state.

use crate::layout::ProvenanceLayout;
use crate::publication::with_repository_publication;
use crate::state_store::StateStore;
use crate::storage::local::{recovery_needed, LockMode, LockedPublicationFile};
use camino::Utf8PathBuf;
use provenance_macros::verifies;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Barrier};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_millis(300);

/// A thing that a section entry acts on, and how a test makes it.
type Make = (&'static str, fn(&ProvenanceLayout) -> Utf8PathBuf);

fn initialized() -> (tempfile::TempDir, ProvenanceLayout) {
    let dir = tempfile::tempdir().unwrap();
    let repository = crate::cache::tests::fixtures::initialized(dir.path());
    let layout = repository.layout().clone();
    (dir, layout)
}

fn probe_path(layout: &ProvenanceLayout) -> Utf8PathBuf {
    layout.scopes_dir().join("default/rules/rule.jsonl")
}

/// The bytes of the probe shard, read in a shared section.
fn read_probe(layout: &ProvenanceLayout) -> anyhow::Result<Option<String>> {
    let path = probe_path(layout);
    StateStore::new(layout.clone()).with_repository_read(|held| held.state_text(&path))
}

/// Writes `bytes` to the probe shard in the exclusive section.
fn write_probe(layout: &ProvenanceLayout, bytes: &str) -> anyhow::Result<()> {
    let path = probe_path(layout);
    with_repository_publication(layout, |held| {
        held.publish_shard(&path, bytes.as_bytes().to_vec())
    })
}

/// The lock file in `mode`, as a different process holds it.
fn hold(layout: &ProvenanceLayout, mode: LockMode) -> LockedPublicationFile {
    LockedPublicationFile::lock(&layout.publication_lock_path(), mode).unwrap()
}

/// Runs `read` on a new thread and returns the channel of its result.
fn spawn<R: Send + 'static>(read: impl FnOnce() -> R + Send + 'static) -> mpsc::Receiver<R> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(read());
    });
    receiver
}

#[test]
#[verifies("rule_canonical_reads_share_the_publication_lock", examples)]
fn two_reads_in_one_process_hold_the_section_at_once() {
    let (_dir, layout) = initialized();
    let both = Arc::new(Barrier::new(2));
    let readers: Vec<_> = (0..2)
        .map(|_| {
            let (layout, both) = (layout.clone(), Arc::clone(&both));
            spawn(move || {
                StateStore::new(layout).with_repository_read(|_| {
                    both.wait();
                    Ok(())
                })
            })
        })
        .collect();
    for reader in readers {
        reader
            .recv_timeout(Duration::from_secs(10))
            .expect("each read entered while the other held the section")
            .unwrap();
    }
}

#[test]
#[verifies("rule_canonical_reads_share_the_publication_lock", examples)]
fn a_read_answers_while_a_different_process_reads() {
    let (_dir, layout) = initialized();
    write_probe(&layout, "{\"id\":\"a\"}\n").unwrap();
    let _other = hold(&layout, LockMode::Shared);
    let read = spawn(move || read_probe(&layout));
    let text = read.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    assert_eq!(text.as_deref(), Some("{\"id\":\"a\"}\n"));
}

#[test]
#[verifies("rule_read_waits_for_a_waiting_write", examples)]
fn a_read_that_starts_while_a_write_waits_gets_the_written_state() {
    let (_dir, layout) = initialized();
    write_probe(&layout, "{\"id\":\"old\"}\n").unwrap();
    let reader_a = hold(&layout, LockMode::Shared);

    let writer = {
        let layout = layout.clone();
        spawn(move || write_probe(&layout, "{\"id\":\"new\"}\n"))
    };
    assert!(
        writer.recv_timeout(WAIT).is_err(),
        "the write waits for the read in progress"
    );
    let reader_b = spawn(move || read_probe(&layout));
    assert!(
        reader_b.recv_timeout(WAIT).is_err(),
        "a new read waits for the waiting write"
    );

    drop(reader_a);
    writer
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .unwrap();
    let text = reader_b
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .unwrap();
    assert_eq!(text.as_deref(), Some("{\"id\":\"new\"}\n"));
}

#[test]
#[verifies("rule_read_waits_for_a_waiting_write", examples)]
fn a_read_waits_while_a_write_holds_the_turnstile() {
    let (_dir, layout) = initialized();
    let turnstile = LockedPublicationFile::acquire(&layout.publication_turnstile_path()).unwrap();
    let read = spawn(move || read_probe(&layout));
    assert!(read.recv_timeout(WAIT).is_err(), "the read waits");
    drop(turnstile);
    read.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
}

#[test]
#[verifies("rule_read_waits_for_a_waiting_write", examples)]
fn a_write_lands_within_three_seconds_under_sixteen_looping_readers() {
    let (_dir, layout) = initialized();
    let stop = Arc::new(AtomicBool::new(false));
    let readers: Vec<_> = (0..16)
        .map(|_| {
            let (layout, stop) = (layout.clone(), Arc::clone(&stop));
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    read_probe(&layout).unwrap();
                }
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    write_probe(&layout, "{\"id\":\"w\"}\n").unwrap();
    let took = started.elapsed();
    stop.store(true, Ordering::Relaxed);
    for reader in readers {
        reader.join().unwrap();
    }
    assert!(took < Duration::from_secs(3), "the write took {took:?}");
}

#[test]
fn a_store_in_a_shared_section_refuses_a_write() {
    let (_dir, layout) = initialized();
    let path = probe_path(&layout);
    let error = StateStore::new(layout)
        .with_repository_read(|held| held.publish_shard(&path, b"{}\n".to_vec()))
        .unwrap_err();
    assert!(format!("{error:#}").contains("shared section"), "{error:#}");
}

/// Each thing that the section entry acts on makes the probe find work,
/// and a read removes it. What the entry keeps is not work.
#[test]
#[verifies("rule_shared_entry_recovers_under_the_exclusive_lock", examples)]
fn the_probe_finds_each_thing_that_the_entry_acts_on_and_a_read_removes_it() {
    let make: [Make; 4] = [
        ("an import leftover", |layout| {
            let path = layout.import_transactions_dir().join("stopped");
            std::fs::create_dir(&path).unwrap();
            path
        }),
        ("a source-edit leftover", |layout| {
            let path = layout.source_edit_transactions_dir().join("stopped");
            std::fs::create_dir(&path).unwrap();
            path
        }),
        ("an import marker temporary file", |layout| {
            let path = layout
                .cache_dir()
                .join(".import-publication.json.abc123.tmp");
            std::fs::write(&path, b"").unwrap();
            path
        }),
        ("a source-edit marker temporary file", |layout| {
            let path = layout
                .cache_dir()
                .join(".source-edit-publication.json.abc123.tmp");
            std::fs::write(&path, b"").unwrap();
            path
        }),
    ];
    for (name, make) in make {
        let (_dir, layout) = initialized();
        assert!(!recovery_needed(&layout).unwrap(), "{name}: clean at first");
        let path = make(&layout);
        assert!(
            recovery_needed(&layout).unwrap(),
            "{name}: the probe finds work"
        );
        read_probe(&layout).unwrap();
        assert!(!path.exists(), "{name}: the read leaves none of it");
        assert!(!recovery_needed(&layout).unwrap(), "{name}: clean after");
    }
}

#[test]
fn a_file_in_a_transaction_directory_is_not_work() {
    let (_dir, layout) = initialized();
    let kept = layout.source_edit_transactions_dir().join("a-file");
    std::fs::write(&kept, b"kept").unwrap();
    assert!(!recovery_needed(&layout).unwrap());
    let _other = hold(&layout, LockMode::Shared);
    let read = spawn(move || read_probe(&layout));
    read.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    assert!(kept.exists());
}

#[test]
#[verifies("rule_shared_entry_recovers_under_the_exclusive_lock", examples)]
fn the_first_read_of_a_fresh_repository_makes_the_transaction_directories() {
    let (_dir, layout) = initialized();
    std::fs::remove_dir(layout.import_transactions_dir()).unwrap();
    std::fs::remove_dir(layout.source_edit_transactions_dir()).unwrap();
    read_probe(&layout).unwrap();
    assert!(layout.import_transactions_dir().is_dir());
    assert!(layout.source_edit_transactions_dir().is_dir());
}
