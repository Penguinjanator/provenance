//! The state manifest of a test repository, and the writes that damage it.
use provenance_core::protocol::read_failure::STATE_CORRECTIONS;
use std::{
    io::Write as _,
    path::{Path, PathBuf},
    time::Duration,
};

/// A manifest that parses as JSON but has a string where the scope list must be.
pub const DAMAGED: &str = "{\"scopes\":\"default\"}\n";

/// The read fault that [`DAMAGED`] gives.
pub fn damaged_reason() -> String {
    format!(
        "manifest.json line 1: invalid type: string \"default\", expected a sequence; \
         {STATE_CORRECTIONS}"
    )
}

pub fn path(root: &Path) -> PathBuf {
    root.join(".provenance/state/manifest.json")
}

/// Saves `text` in place as an editor does: the file is empty for a short time before the
/// text is in it.
pub fn save_in_two_steps(path: &Path, text: &str) {
    let mut file = std::fs::File::create(path).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    file.write_all(text.as_bytes()).unwrap();
}

/// A manifest that a test writes in two parts. The first half of the text replaces the
/// manifest, and the complete file replaces it when other processes have opened it a given
/// number of times. A reader that opened the first part reads it to the end, so each counted
/// read catches the write half done.
#[cfg(target_os = "linux")]
pub struct HalfWritten {
    complete: std::sync::mpsc::Receiver<()>,
    opens: std::sync::Arc<std::sync::Mutex<Opens>>,
    _watcher: notify::RecommendedWatcher,
}

/// The opens of the first part that a [`HalfWritten`] saw, and the open at which it writes
/// the complete file.
#[cfg(target_os = "linux")]
struct Opens {
    seen: usize,
    complete_at: usize,
}

#[cfg(target_os = "linux")]
impl HalfWritten {
    /// Replaces the manifest with the first half of `text`. Linux reports each open of the
    /// file as a file event; the replacements open only files of other names. The complete
    /// file is written before, outside the state directory, so that the second part is one
    /// rename in the event handler, at once after the last counted open.
    pub fn start(path: &Path, text: &str, opens: usize) -> Self {
        use notify::{event::AccessKind, EventKind, RecursiveMode, Watcher as _};
        let root = path.parent().unwrap().parent().unwrap().parent().unwrap();
        let prepared = root.join("manifest.complete");
        std::fs::write(&prepared, text).unwrap();
        let (send, complete) = std::sync::mpsc::channel();
        let manifest = path.to_path_buf();
        let counts = std::sync::Arc::new(std::sync::Mutex::new(Opens {
            seen: 0,
            complete_at: opens,
        }));
        let seen = counts.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else { return };
                if matches!(event.kind, EventKind::Access(AccessKind::Open(_)))
                    && event.paths.contains(&manifest)
                {
                    let mut seen = seen.lock().unwrap();
                    seen.seen += 1;
                    if seen.seen == seen.complete_at {
                        std::fs::rename(&prepared, &manifest).unwrap();
                        let _ = send.send(());
                    }
                }
            })
            .unwrap();
        watcher
            .watch(path.parent().unwrap(), RecursiveMode::NonRecursive)
            .unwrap();
        super::replace_file(path, &text[..text.len() / 2]);
        Self {
            complete,
            opens: counts,
            _watcher: watcher,
        }
    }

    /// Replaces the manifest with the first half of `text`, and waits until no process opens
    /// it for a time longer than the wait of a reader for the file to stop changing. Then the
    /// complete file replaces it at the `opens`-th open that comes after the wait. So the
    /// counted opens are only those of the readers that start after this call.
    pub fn start_after_quiet(path: &Path, text: &str, opens: usize) -> Self {
        const QUIET: Duration = Duration::from_millis(1500);
        let write = Self::start(path, text, usize::MAX);
        let mut last = usize::MAX;
        loop {
            let seen = write.opens.lock().unwrap().seen;
            if seen == last {
                break;
            }
            last = seen;
            std::thread::sleep(QUIET);
        }
        let mut counts = write.opens.lock().unwrap();
        counts.complete_at = counts.seen + opens;
        drop(counts);
        write
    }

    /// Waits until the complete file replaced the first part.
    pub fn wait(self) {
        self.complete
            .recv_timeout(super::waits::LIMIT)
            .expect("the counted reads of the first part did not come");
    }
}
