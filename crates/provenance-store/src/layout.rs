use camino::{Utf8Path, Utf8PathBuf};
#[cfg(feature = "host")]
use provenance_core::Manifest;

#[derive(Debug, Clone)]
pub struct ProvenanceLayout {
    root: Utf8PathBuf,
}

impl ProvenanceLayout {
    pub fn new(root: impl Into<Utf8PathBuf>) -> Self {
        Self { root: root.into() }
    }
    pub fn provenance_dir(&self) -> Utf8PathBuf {
        self.root.join(".provenance")
    }
    pub(crate) fn root(&self) -> &Utf8Path {
        &self.root
    }
    pub fn state_dir(&self) -> Utf8PathBuf {
        self.provenance_dir().join("state")
    }
    /// The layout of the repository whose state directory holds `path`: the
    /// nearest ancestor of `path` that is named `state` and is in a directory
    /// named `.provenance`. `None` when no state directory holds `path`. The
    /// test reads only the names in `path` and does not resolve links.
    pub(crate) fn holding_state_path(path: &Utf8Path) -> Option<Self> {
        path.ancestors()
            .find(|ancestor| {
                ancestor.file_name() == Some("state")
                    && ancestor.parent().and_then(Utf8Path::file_name) == Some(".provenance")
            })
            .and_then(|state| state.parent().and_then(Utf8Path::parent))
            .map(Self::new)
    }
    pub fn manifest_path(&self) -> Utf8PathBuf {
        self.state_dir().join("manifest.json")
    }
    pub fn scopes_dir(&self) -> Utf8PathBuf {
        self.state_dir().join("scopes")
    }
    pub fn cache_dir(&self) -> Utf8PathBuf {
        self.provenance_dir().join("cache")
    }
    pub fn cache_db_path(&self) -> Utf8PathBuf {
        self.cache_dir().join("provenance.db")
    }
    pub fn verification_runs_path(&self, scope: &provenance_core::ScopeId) -> Utf8PathBuf {
        self.cache_dir()
            .join("scopes")
            .join(scope.as_str())
            .join("verification-runs.jsonl")
    }
    pub fn verification_runs_lock_path(&self, scope: &provenance_core::ScopeId) -> Utf8PathBuf {
        self.cache_dir()
            .join("locks")
            .join("scopes")
            .join(scope.as_str())
            .join("verification-runs.jsonl.lock")
    }
    pub fn state_shard_lock_path(&self, shard_path: &Utf8Path) -> anyhow::Result<Utf8PathBuf> {
        let relative = shard_path.strip_prefix(self.state_dir()).map_err(|_| {
            crate::refusal::fault!("state shard path {shard_path} is outside the state directory")
        })?;
        Ok(self
            .cache_dir()
            .join("locks")
            .join(relative)
            .with_extension("jsonl.lock"))
    }
    pub fn publication_lock_path(&self) -> Utf8PathBuf {
        self.cache_dir()
            .join("locks")
            .join("repository.publication.lock")
    }
    /// The lock that each entry of the publication section takes before the
    /// publication lock. A writer holds it while it waits for the readers,
    /// so new readers wait for the writer.
    pub fn publication_turnstile_path(&self) -> Utf8PathBuf {
        self.cache_dir()
            .join("locks")
            .join("repository.publication.turnstile.lock")
    }
    /// The file of the key that signs read cursors.
    #[cfg(feature = "host")]
    pub(crate) fn cursor_key_path(&self) -> Utf8PathBuf {
        self.cache_dir().join("read-cursor.key")
    }
    /// The lock that a process holds while it makes or replaces the key
    /// that signs read cursors.
    #[cfg(feature = "host")]
    pub(crate) fn cursor_key_lock_path(&self) -> Utf8PathBuf {
        self.cache_dir().join("locks").join("read-cursor.key.lock")
    }
    pub fn publication_marker_path(&self) -> Utf8PathBuf {
        self.cache_dir().join("import-publication.json")
    }
    pub fn import_transactions_dir(&self) -> Utf8PathBuf {
        self.cache_dir().join("import-transactions")
    }
    pub fn source_edit_marker_path(&self) -> Utf8PathBuf {
        self.cache_dir().join("source-edit-publication.json")
    }
    pub fn source_edit_transactions_dir(&self) -> Utf8PathBuf {
        self.cache_dir().join("source-edit-transactions")
    }
}

/// The project that holds `directory`.
///
/// The project is the nearest of `directory` and its ancestors with a manifest
/// file or a `.git`. A repository open with no root and a refusal of a file
/// that no store holds both take the project from this rule.
pub fn enclosing_project(directory: &Utf8Path) -> Option<&Utf8Path> {
    directory.ancestors().find(|ancestor| {
        ancestor
            .join(".provenance")
            .join("state")
            .join("manifest.json")
            .is_file()
            || ancestor.join(".git").exists()
    })
}

#[derive(Debug)]
pub struct GraphNotInitialized;

impl std::fmt::Display for GraphNotInitialized {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "Provenance graph is not initialized; run `provenance init`"
        )
    }
}

impl std::error::Error for GraphNotInitialized {}

#[cfg(feature = "host")]
fn path_exists(path: &Utf8Path) -> anyhow::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Tells if a publication can hold or hide the live state.
///
/// A publisher creates its lock before it can move the live state.
#[cfg(feature = "host")]
pub(crate) fn publication_can_run(layout: &ProvenanceLayout) -> anyhow::Result<bool> {
    Ok(path_exists(&layout.publication_marker_path())?
        || path_exists(&layout.publication_lock_path())?)
}

/// Run a graph operation after publication recovery and manifest validation.
#[cfg(feature = "host")]
pub fn with_initialized_graph<R>(
    layout: &ProvenanceLayout,
    operation: impl FnOnce(Manifest) -> anyhow::Result<R>,
) -> anyhow::Result<R> {
    initialized_graph(
        layout,
        crate::storage::local::LockMode::Exclusive,
        operation,
    )
}

/// Like [`with_initialized_graph`], but `operation` only reads: other reads
/// hold the section at the same time.
#[cfg(feature = "host")]
pub(crate) fn with_initialized_graph_read<R>(
    layout: &ProvenanceLayout,
    operation: impl FnOnce(Manifest) -> anyhow::Result<R>,
) -> anyhow::Result<R> {
    initialized_graph(layout, crate::storage::local::LockMode::Shared, operation)
}

#[cfg(feature = "host")]
fn initialized_graph<R>(
    layout: &ProvenanceLayout,
    mode: crate::storage::local::LockMode,
    operation: impl FnOnce(Manifest) -> anyhow::Result<R>,
) -> anyhow::Result<R> {
    if !path_exists(&layout.manifest_path())? && !publication_can_run(layout)? {
        return Err(GraphNotInitialized.into());
    }
    let check = || {
        if !path_exists(&layout.manifest_path())?
            && !path_exists(&layout.publication_marker_path())?
        {
            return Err(GraphNotInitialized.into());
        }
        Ok(())
    };
    let read = || {
        let path = layout.manifest_path();
        let manifest = match std::fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                crate::state_store::parse_manifest(&path, &std::fs::read(&path)?)?
            }
            Ok(_) => {
                return Err(crate::refusal::fault!(
                    "Provenance graph manifest is not a file"
                ))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                crate::write_error::ensure!(
                    Fault,
                    !path_exists(&path)?,
                    "Provenance graph manifest is not a file"
                );
                return Err(GraphNotInitialized.into());
            }
            Err(error) => return Err(error.into()),
        };
        manifest.ensure_has_scopes()?;
        operation(manifest)
    };
    match mode {
        crate::storage::local::LockMode::Exclusive => {
            crate::publication::with_repository_publication_checked(layout, check, read)
        }
        crate::storage::local::LockMode::Shared => {
            crate::publication::with_repository_read_checked(layout, check, read)
        }
    }
}

/// Runs a repository-wide operation after the initialized-graph gate, with a
/// store over every scope of the layout that holds the section. The store has
/// no repository identity.
#[cfg(feature = "host")]
pub fn with_initialized_state<R>(
    layout: &ProvenanceLayout,
    operation: impl FnOnce(Manifest, &crate::state_store::StateStore) -> anyhow::Result<R>,
) -> anyhow::Result<R> {
    with_initialized_graph(layout, |manifest| {
        operation(
            manifest,
            &crate::state_store::StateStore::in_section(layout.clone()),
        )
    })
}

/// Require a valid manifest before a caller opens a graph operation.
#[cfg(feature = "host")]
pub fn require_initialized_graph(layout: &ProvenanceLayout) -> anyhow::Result<()> {
    with_initialized_graph(layout, |_| Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_paths_are_under_provenance_directory() {
        let root = Utf8PathBuf::from("repo");
        let layout = ProvenanceLayout::new(root.clone());
        assert_eq!(
            layout.manifest_path(),
            root.join(".provenance/state/manifest.json")
        );
        assert_eq!(
            layout.cache_db_path(),
            root.join(".provenance/cache/provenance.db")
        );
        assert_eq!(
            layout.source_edit_marker_path(),
            root.join(".provenance/cache/source-edit-publication.json")
        );
        assert_eq!(
            layout.source_edit_transactions_dir(),
            root.join(".provenance/cache/source-edit-transactions")
        );
        assert_ne!(
            layout.source_edit_transactions_dir(),
            layout.import_transactions_dir()
        );
        assert_eq!(
            layout
                .state_shard_lock_path(&layout.scopes_dir().join("default/sources/source.jsonl"))
                .unwrap(),
            root.join(".provenance/cache/locks/scopes/default/sources/source.jsonl.lock")
        );
    }
}
