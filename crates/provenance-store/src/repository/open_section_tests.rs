//! The reads of `Repository::open` in the publication section.

use super::Repository;
use crate::cache::tests::fixtures::seeded_layout;
use crate::publication::with_repository_publication;
use provenance_macros::verifies;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A writer changes the settings file in two steps in each of its
/// sections: first to bytes that do not parse, then back to valid
/// settings. Each open on a second thread reads the settings in its own
/// section, so it never reads the bytes of the first step. Threads that
/// keep each core busy make the open stop for a time between two of its
/// steps, as a loaded machine does.
#[test]
#[verifies("rule_open_reads_settings_in_the_section", examples)]
fn an_open_never_reads_the_settings_that_a_section_changes_in_part() {
    let (_directory, layout, _scope) = seeded_layout();
    let settings = layout.provenance_dir().join("settings.json");
    std::fs::write(&settings, "{}").unwrap();
    let stop = AtomicBool::new(false);
    let cores = std::thread::available_parallelism().map_or(2, usize::from);

    let failures = std::thread::scope(|scope| {
        for _ in 0..cores {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        scope.spawn(|| {
            while !stop.load(Ordering::SeqCst) {
                with_repository_publication(&layout, |_| {
                    std::fs::write(&settings, "{")?;
                    std::thread::sleep(Duration::from_millis(2));
                    std::fs::write(&settings, "{}")?;
                    Ok(())
                })
                .unwrap();
            }
        });
        let failures = (0..500)
            .filter_map(|_| Repository::open(layout.root(), "default").err())
            .map(|failure| failure.to_string())
            .collect::<Vec<_>>();
        stop.store(true, Ordering::SeqCst);
        failures
    });

    assert_eq!(failures, Vec::<String>::new());
}
