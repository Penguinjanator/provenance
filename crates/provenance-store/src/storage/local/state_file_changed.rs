//! The refusal of the install of a whole set for a live state file that
//! changed outside the write after its marker.

use camino::Utf8PathBuf;

/// A live state file that changed outside a write after its marker: its
/// bytes are not the bytes before the write and not the bytes of the write.
/// The install keeps the file and stops, so that the change of the person
/// is not lost. The write answered success, so the staged directory is the
/// only copy of the puts that it did not install.
#[derive(Debug)]
pub struct StateFileChanged {
    pub(super) path: Utf8PathBuf,
    pub(super) staged: Utf8PathBuf,
    pub(super) marker: Utf8PathBuf,
    pub(super) puts: Vec<String>,
    pub(super) deletes: Vec<String>,
}

/// The largest count of keys that the text of a [`StateFileChanged`] names
/// in one list.
const NAMED_KEYS: usize = 5;

/// `keys` joined with `, ` when the list is short, or else their count.
fn key_list(keys: &[String]) -> String {
    if keys.len() <= NAMED_KEYS {
        keys.join(", ")
    } else {
        format!("{} keys", keys.len())
    }
}

impl std::fmt::Display for StateFileChanged {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            path,
            staged,
            marker,
            puts,
            deletes,
        } = self;
        write!(
            formatter,
            "state file {path} changed outside the pending write, so the store did not write \
             over it. Make {path} have the content that you want. The write answered success"
        )?;
        if puts.is_empty() && deletes.is_empty() {
            return write!(
                formatter,
                ". Remove {marker}: the next command removes the rest of the write"
            );
        }
        if !puts.is_empty() {
            write!(
                formatter,
                ", but these keys are not installed: {}. {staged} has the only copy of their \
                 content",
                key_list(puts)
            )?;
        }
        if !deletes.is_empty() {
            write!(
                formatter,
                ". These keys are not removed: {}",
                key_list(deletes)
            )?;
        }
        write!(
            formatter,
            ". When you remove {marker}, the next command removes {staged}, and the store does \
             not change these keys. To keep the write, copy the files that you want from \
             {staged} to the state directory and remove the files of the keys that are not removed. \
             Do these steps before you remove {marker}"
        )
    }
}

impl std::error::Error for StateFileChanged {}
