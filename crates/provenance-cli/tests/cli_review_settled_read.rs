//! A graph file that an outside writer saves in place in two steps: the review host reports
//! a fault of the file only when a read after the file stops changing gives the fault.
use crate::review_host_support;
use provenance_macros::verifies;
use review_host_support::{
    events::Socket,
    follow::{page_rule, setup},
    manifest::{self, damaged_reason, save_in_two_steps, DAMAGED},
    repository, start,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
#[cfg(target_os = "linux")]
use {
    crate::codex::{notify, parts, registration, Codex},
    review_host_support::{
        follow::create, manifest::HalfWritten, repository_with_actors, scripted_feed::Feed,
        start_with,
    },
};

#[test]
#[verifies("rule_review_host_reads_settled_state", examples)]
fn a_write_caught_half_done_gives_no_fault() {
    let (repo, host, follow, _) = setup();
    let path = manifest::path(repo.path());
    let text = std::fs::read_to_string(&path).unwrap();

    save_in_two_steps(&path, &text);
    page_rule(&host, "rule_after_save", "req_follow");

    loop {
        let frame = follow.frame();
        assert_ne!(frame["type"], "read-error", "{frame}");
        if frame.to_string().contains("rule_after_save") {
            break;
        }
    }
}

/// The reported fault is the fault of the complete file. On `main` this test is red because
/// the reason is the fault of the empty file that the first step leaves ("EOF while parsing a
/// value"). It is not red for the count: on `main` the follow stream also ends after its
/// first read-error.
#[test]
#[verifies("rule_review_host_reads_settled_state", examples)]
fn a_fault_of_the_settled_file_is_given_one_time() {
    let (repo, _host, mut follow, _) = setup();

    save_in_two_steps(&manifest::path(repo.path()), DAMAGED);

    let frame = follow.frame();
    assert_eq!(frame["type"], "read-error", "{frame}");
    assert_eq!(frame["reason"], damaged_reason());
    assert!(!follow.child.wait().unwrap().success());
    follow.ended();
}

#[test]
#[verifies("rule_review_host_reads_settled_state", examples)]
fn a_file_that_continues_to_change_gets_an_answer() {
    let (repo, _host, follow, _) = setup();
    let path = manifest::path(repo.path());
    save_in_two_steps(&path, DAMAGED);
    let writing = Arc::new(AtomicBool::new(true));
    let writer = {
        let writing = writing.clone();
        std::thread::spawn(move || {
            while writing.load(Ordering::Acquire) {
                review_host_support::replace_file(&path, DAMAGED);
                std::thread::sleep(Duration::from_millis(50));
            }
        })
    };

    let frame = follow.frame();
    writing.store(false, Ordering::Release);
    writer.join().unwrap();

    assert_eq!(frame["type"], "read-error", "{frame}");
    assert_eq!(frame["reason"], damaged_reason());
}

#[test]
#[verifies("rule_review_host_reads_settled_state", examples)]
fn a_write_caught_half_done_resets_the_review_events_socket_as_recovered() {
    let repo = repository();
    let host = start(repo.path());
    let mut socket = Socket::connect(&host);
    let ready = socket.frame();
    let path = manifest::path(repo.path());
    let text = std::fs::read_to_string(&path).unwrap();

    save_in_two_steps(&path, &text);

    let reset = socket.frame();
    assert_eq!(reset["type"], "reset", "{reset}");
    assert_eq!(reset["reason"], "observation-recovered", "{reset}");
    assert_eq!(reset["epoch"], ready["epoch"]);
}

#[verifies("rule_review_host_reads_settled_state", examples)]
#[cfg(target_os = "linux")]
#[test]
fn a_follow_read_that_catches_a_write_half_done_gives_no_fault() {
    let repo = repository();
    create(repo.path(), "req_follow", "requirement", &[]);
    let feed = Feed::start(repo.path());
    feed.send(serde_json::json!({"type":"ready", "epoch":feed.epoch, "sequence":0}));
    let follow = feed.follow(repo.path());
    follow.frame();
    let path = manifest::path(repo.path());
    let text = std::fs::read_to_string(&path).unwrap();

    let write = HalfWritten::start(&path, &text, 1);
    feed.send(
        serde_json::json!({"type":"reset", "epoch":feed.epoch, "sequence":1, "reason":"recovery"}),
    );
    write.wait();

    let frame = follow.frame();
    assert_eq!(frame["type"], "reset", "{frame}");
    assert!(frame.to_string().contains("req_follow"), "{frame}");
}

#[verifies("rule_review_host_reads_settled_state", examples)]
#[cfg(target_os = "linux")]
#[test]
fn a_codex_delivery_read_that_catches_a_write_half_done_gives_no_fault() {
    let repo = repository_with_actors(&["reviewer"]);
    create(repo.path(), "req_notify", "requirement", &[]);
    let codex = Codex::start();
    let thread = codex.thread(repo.path());
    let mut hold = None;
    let host = start_with(repo.path(), |command| {
        command.arg("--no-open");
        codex.configure(command);
        hold = Some(codex.hold_queue(command));
    });
    let hold = hold.unwrap();
    registration(&notify(
        &host,
        &codex,
        repo.path(),
        "req_notify",
        "codex",
        &thread,
    ));
    let mut socket = Socket::connect(&host);
    socket.frame();
    // The delivery waits after the message of the first page write, so the second page write
    // stays in its queue while the manifest is half written.
    hold.arm();
    page_rule(&host, "rule_held", "req_notify");
    hold.wait_until_held();
    page_rule(&host, "rule_read_half_done", "req_notify");
    while !socket.frame().to_string().contains("rule_read_half_done") {}
    let path = manifest::path(repo.path());
    let text = std::fs::read_to_string(&path).unwrap();

    // The host reads the first part when it sees the change of the file, and then waits
    // for the file to stop changing: the write is still at work. Then the delivery starts.
    // It reads the first part, the read fails, and it waits for the file to stop changing.
    // The writer stops 300 ms after that read, and puts the complete file in place.
    let write = HalfWritten::in_progress(&path, &text);
    let calls = hold.calls();
    let complete = write.complete_after_next_read(|| hold.release());
    let delivered = hold.next_call(calls);

    // A delivery that read only the complete file queues at once after it. A delivery that
    // read the first part waits for 500 ms with no file event after the complete file, and
    // not for its limit of 5 s.
    let waited = delivered.duration_since(complete);
    assert!(waited >= Duration::from_millis(450), "{waited:?}");
    assert!(waited < Duration::from_secs(4), "{waited:?}");
    let queued = codex.wait_for(&thread, 3);
    let (_, frame) = parts(&queued[2]);
    assert_ne!(frame["type"], "read-error", "{frame}");
    assert!(frame.to_string().contains("rule_read_half_done"), "{frame}");
}
