//! The checks and the files of the first pull into a repository.

use super::{marker_path, write_marker, RemoteCopy};
use crate::layout::ProvenanceLayout;
use crate::write_error::WriteFailure;
use camino::Utf8PathBuf;
use provenance_macros::rule;

/// The `.gitignore` of a copy: Git ignores each file below `.provenance`
/// that it does not track.
const IGNORE: &[u8] = b"*\n";

/// The files that a first pull wrote before its set.
pub(super) struct Written {
    ignore: bool,
}

impl Written {
    /// Removes the marker, and the `.gitignore` when the pull wrote it. The
    /// pull gives its own error, so an error of a removal is not given.
    pub(super) fn undo(&self, layout: &ProvenanceLayout) {
        let _ = std::fs::remove_file(marker_path(layout));
        if self.ignore {
            let _ = std::fs::remove_file(ignore_path(layout));
        }
    }
}

fn ignore_path(layout: &ProvenanceLayout) -> Utf8PathBuf {
    layout.provenance_dir().join(".gitignore")
}

/// Refuses a first pull into a repository with graph files of its own: its
/// state directory holds a file, or Git tracks its state files. A
/// `.provenance/.gitignore` with other lines than `*` is refused too.
/// Nothing changes in a refused repository.
#[rule("rule_first_pull_refused_with_own_graph_files")]
pub(super) fn ensure_place(layout: &ProvenanceLayout) -> anyhow::Result<()> {
    let root = layout.root();
    if holds_a_file(&layout.state_dir())? {
        return Err(crate::refusal::refuse!(
            (WriteFailure::invalid_field("repo")),
            "{root} keeps its graph in its own files; a pull writes a copy only into a repository \
             with no graph files or into an earlier copy"
        ));
    }
    let ignore = ignore_path(layout);
    match std::fs::read(&ignore) {
        Ok(bytes) if bytes != IGNORE => {
            return Err(crate::refusal::refuse!(
                (WriteFailure::invalid_field("repo")),
                "{root}/.provenance/.gitignore holds other lines than `*`. A copy needs a \
                 .provenance/.gitignore that holds only `*`, so that Git ignores the copy. Move \
                 the other lines to a .gitignore outside .provenance, then pull again."
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(crate::refusal::caused(error, format!("read {ignore}"))),
    }
    if git_tracks_state_files(layout) {
        return Err(crate::refusal::refuse!(
            (WriteFailure::invalid_field("repo")),
            "Git tracks state files below .provenance/state in {root}. A pull does not write \
             over files that Git tracks. Remove them from Git with `git rm -r --cached \
             .provenance/state`, commit, then pull again."
        ));
    }
    Ok(())
}

/// Writes the `.gitignore` of a copy when it is absent, and the marker of a
/// copy with no revision.
pub(super) fn begin(layout: &ProvenanceLayout, project: &str) -> anyhow::Result<Written> {
    let ignore = ignore_path(layout);
    let written = Written {
        ignore: !ignore.exists(),
    };
    if written.ignore {
        crate::storage::local::durability::write_synced_state_file(layout, &ignore, IGNORE)?;
    }
    let marker = RemoteCopy {
        project: project.to_owned(),
        revision: None,
    };
    write_marker(layout, &marker).inspect_err(|_| written.undo(layout))?;
    Ok(written)
}

/// Whether `directory` or a directory below it holds an entry that is not
/// a directory.
fn holds_a_file(directory: &camino::Utf8Path) -> anyhow::Result<bool> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(crate::refusal::caused(error, format!("read {directory}"))),
    };
    for entry in entries {
        let entry =
            entry.map_err(|error| crate::refusal::caused(error, format!("read {directory}")))?;
        let path = Utf8PathBuf::try_from(entry.path())?;
        let kind = entry
            .file_type()
            .map_err(|error| crate::refusal::caused(error, format!("read {path}")))?;
        if !kind.is_dir() || holds_a_file(&path)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether Git tracks a file below the state directory. A repository that
/// is not in a Git work tree, or a Git that does not run, tracks none.
fn git_tracks_state_files(layout: &ProvenanceLayout) -> bool {
    crate::stale::git::command(layout.root())
        .args(["ls-files", "-z", "--", ".provenance/state"])
        .output()
        .is_ok_and(|output| output.status.success() && !output.stdout.is_empty())
}
