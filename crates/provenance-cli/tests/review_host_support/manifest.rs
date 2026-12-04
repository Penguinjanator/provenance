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
/// number of times, or when [`HalfWritten::complete_after_next_read`] puts it in place. A reader that opened the first part reads it to the end, so each counted
/// read catches the write half done.
#[cfg(target_os = "linux")]
pub struct HalfWritten {
    complete: std::sync::mpsc::Receiver<()>,
    opens: std::sync::Arc<std::sync::Mutex<Opens>>,
    writer: Option<std::thread::JoinHandle<()>>,
    manifest: PathBuf,
    prepared: PathBuf,
    _watcher: notify::RecommendedWatcher,
}

/// The opens of the first part that a [`HalfWritten`] saw, the open at which it writes the
/// complete file, and whether the complete file is in place.
#[cfg(target_os = "linux")]
struct Opens {
    seen: usize,
    complete_at: usize,
    done: bool,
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
            done: false,
        }));
        let seen = counts.clone();
        let (written, ready) = (manifest.clone(), prepared.clone());
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else { return };
                if matches!(event.kind, EventKind::Access(AccessKind::Open(_)))
                    && event.paths.contains(&manifest)
                {
                    let completed = {
                        let mut opens = seen.lock().unwrap();
                        opens.seen += 1;
                        let completed = opens.seen == opens.complete_at;
                        if completed {
                            std::fs::rename(&prepared, &manifest).unwrap();
                            opens.done = true;
                        }
                        completed
                    };
                    if completed {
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
            writer: None,
            manifest: written,
            prepared: ready,
            _watcher: watcher,
        }
    }

    /// Replaces the manifest with the first half of `text`, and replaces it again with the
    /// same half each 50 ms, as a writer that is still at work, until
    /// [`HalfWritten::complete_after_next_read`]. So a reader that waits for the file to stop
    /// changing waits until the complete file is in place. Returns when the host has opened
    /// the first part.
    pub fn in_progress(path: &Path, text: &str) -> Self {
        let mut write = Self::start(path, text, usize::MAX);
        let limit = std::time::Instant::now() + super::waits::LIMIT;
        while write.opens.lock().unwrap().seen == 0 {
            assert!(
                std::time::Instant::now() < limit,
                "the host did not read the first part"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let counts = write.opens.clone();
        let (manifest, half) = (path.to_path_buf(), text[..text.len() / 2].to_owned());
        write.writer = Some(std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(50));
            if counts.lock().unwrap().done {
                break;
            }
            super::replace_file(&manifest, &half);
        }));
        write
    }

    /// Calls `start_reader`, waits for the next open of the first part, lets the writer of
    /// [`HalfWritten::in_progress`] continue for 300 ms more, and then stops it and puts the
    /// complete file in place. Returns the time after the complete file is in place.
    pub fn complete_after_next_read(mut self, start_reader: impl FnOnce()) -> std::time::Instant {
        const AFTER_READ: Duration = Duration::from_millis(300);
        let base = self.opens.lock().unwrap().seen;
        start_reader();
        let limit = std::time::Instant::now() + super::waits::LIMIT;
        while self.opens.lock().unwrap().seen == base {
            assert!(
                std::time::Instant::now() < limit,
                "no read of the first part came"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(AFTER_READ);
        self.opens.lock().unwrap().done = true;
        // After the join no replacement of the first part comes after the complete file.
        self.writer.take().unwrap().join().unwrap();
        std::fs::rename(&self.prepared, &self.manifest).unwrap();
        std::time::Instant::now()
    }

    /// Waits until the complete file replaced the first part.
    pub fn wait(self) {
        self.complete
            .recv_timeout(super::waits::LIMIT)
            .expect("the counted reads of the first part did not come");
    }
}

#[cfg(target_os = "linux")]
impl Drop for HalfWritten {
    fn drop(&mut self) {
        // The writer at work stops with the write.
        if let Ok(mut counts) = self.opens.lock() {
            counts.done = true;
        }
    }
}
