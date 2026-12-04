use super::source_edit::{
    artifact, backup, complete_install, write_source_edit_marker, PreparedSourceRecord,
    SourceEditMarker, SourceEditPhase, SourceEditRecoveryFailure, PREPARED_SOURCE_RECORD,
    REPLACEMENT,
};
use crate::{
    layout::ProvenanceLayout,
    operations::files::{
        validate_recovery_artifact_leaf, HeldRepositoryFile, RepositoryFileRefusal, RepositoryFiles,
    },
    storage::local::{
        contained_transaction, end_marked_write, install_in_place, read_marker, removal_failure,
        remove_leftovers, remove_unpublished, RemovalStep, TransactionKind,
    },
};
use camino::Utf8Path;
use provenance_macros::rule;
use sha2::{Digest as _, Sha256};

/// Completes the source edit that the marker names, and then removes the
/// data of each source edit that stopped before its marker, with the
/// working-tree file that the record of its transaction names.
///
/// The caller holds the section lock: with no lock, the removal can remove
/// the transaction of a live write.
pub fn recover_pending_source_edit(layout: &ProvenanceLayout) -> anyhow::Result<()> {
    let marker = read_marker::<SourceEditMarker>(layout, TransactionKind::SourceEdit)?;
    if let Some(mut marker) = marker {
        validate_marker_leaves(&marker)?;
        recover_marked_source_edit(layout, &mut marker)?;
    }
    remove_leftovers(layout, TransactionKind::SourceEdit, |transaction| {
        remove_unpublished_source_edit(layout, transaction)
    })
}

/// Removes a source edit that did not publish: the prepared file that the
/// record of its transaction names, and then the transaction. The section
/// entry and the error path of the live write use it, so the record stays
/// until its prepared file is gone.
pub(super) fn remove_unpublished_source_edit(
    layout: &ProvenanceLayout,
    transaction: &Utf8Path,
) -> anyhow::Result<()> {
    remove_prepared_file(layout, transaction)?;
    remove_unpublished(transaction)
}

/// A marker before `FileInstalled` needs the full transaction. The recovery
/// writes the `FileInstalled` marker before it removes the transaction, so a
/// removal that stops or fails leaves a marker that needs no transaction file.
fn recover_marked_source_edit(
    layout: &ProvenanceLayout,
    marker: &mut SourceEditMarker,
) -> anyhow::Result<()> {
    if marker.phase != SourceEditPhase::FileInstalled {
        let transaction =
            contained_transaction(layout, TransactionKind::SourceEdit, &marker.transaction_dir)?;
        let replacement = read_replacement(&transaction, marker.after_digest)?;
        let held = recover_target(layout, marker)
            .map_err(|refusal| refuse_with_state(layout, &transaction, marker, refusal))?;
        let current = require_known_target(layout, &held, marker)
            .map_err(|refusal| refuse_with_state(layout, &transaction, marker, refusal))?;
        complete_state(layout, &transaction, marker)?;
        if current == marker.before_digest {
            install_replacement(layout, &held, marker, &replacement)?;
        }
        complete_install(layout, &held, marker, &replacement)?;
        crate::test_probes::at("source_edit_file_installed")?;
    }
    end_marked_write(layout, TransactionKind::SourceEdit, &marker.transaction_dir)
}

/// Gives the refusal for a target that a person changed, after the state
/// install completes. The state does not depend on the working-tree file,
/// so the recovery completes it in the direction of each recovery before
/// `FileInstalled`: thus the refusal, which holds until a person acts on
/// the target, never stands on a state that is installed in part. A failure
/// of that install is the error, and the next entry tries it again.
#[rule("rule_changed_source_refusal_keeps_a_whole_state")]
fn refuse_with_state(
    layout: &ProvenanceLayout,
    transaction: &Utf8Path,
    marker: &mut SourceEditMarker,
    refusal: anyhow::Error,
) -> anyhow::Error {
    match complete_state(layout, transaction, marker) {
        Ok(()) => refusal,
        Err(error) => error,
    }
}

fn read_replacement(transaction: &Utf8Path, expected: [u8; 32]) -> anyhow::Result<Vec<u8>> {
    let replacement = read_regular_file(&transaction.join(REPLACEMENT))?;
    crate::write_error::ensure!(
        Fault,
        <[u8; 32]>::from(Sha256::digest(&replacement)) == expected,
        "source-edit recovery replacement digest differs from its marker"
    );
    Ok(replacement)
}

fn recover_target(
    layout: &ProvenanceLayout,
    marker: &SourceEditMarker,
) -> anyhow::Result<HeldRepositoryFile> {
    let files = RepositoryFiles::open(layout.root())?;
    let held = match files.read_bounded(&marker.target, usize::MAX) {
        Ok(held) => held,
        Err(RepositoryFileRefusal::Missing) => files
            .restore_recovery_backup(
                &marker.target,
                &marker.backup_leaf,
                &marker.backup_identity,
                marker.backup_digest,
            )
            .map_err(|_| external_change(layout, marker))?,
        Err(_) => return Err(external_change(layout, marker)),
    };
    Ok(held)
}

fn require_known_target(
    layout: &ProvenanceLayout,
    held: &HeldRepositoryFile,
    marker: &SourceEditMarker,
) -> anyhow::Result<[u8; 32]> {
    let current = held.digest();
    let expected = if current == marker.before_digest {
        &marker.target_identity
    } else {
        &marker.prepared_identity
    };
    let known = current == marker.before_digest || current == marker.after_digest;
    if !known || held.identity() != expected {
        return Err(external_change(layout, marker));
    }
    Ok(current)
}

/// The error of a target that a person changed while the marker names a
/// write: it names the target and the marker.
fn external_change(layout: &ProvenanceLayout, marker: &SourceEditMarker) -> anyhow::Error {
    let change = SourceEditRecoveryFailure::ExternalChange {
        file: layout.root().join(&marker.target),
        marker: layout.source_edit_marker_path(),
        backup: artifact(layout, marker, &marker.backup_leaf),
    };
    removal_failure(
        RemovalStep::Marked,
        &layout.source_edit_marker_path(),
        change,
    )
}

/// Installs the replacement with the prepared file that the marker names.
/// When that file is not the one that the marker records, the recovery
/// removes it if it is the store's own data, makes it again at the same
/// name, and records its identity before the swap.
fn install_replacement(
    layout: &ProvenanceLayout,
    held: &HeldRepositoryFile,
    marker: &mut SourceEditMarker,
    replacement: &[u8],
) -> anyhow::Result<()> {
    let leaf = marker.prepared_leaf.clone();
    let prepared = match held.recover_temp(&leaf, &marker.prepared_identity, marker.after_digest) {
        Ok(Some(prepared)) => prepared,
        Ok(None) | Err(RepositoryFileRefusal::Changed | RepositoryFileRefusal::InvalidUtf8) => {
            let path = layout.root().join(&marker.target).with_file_name(&leaf);
            held.remove_own_prepared(&leaf, replacement)
                .map_err(|error| removal_failure(RemovalStep::PreparedFile, &path, error))?;
            let prepared = held.create_temp_at(&leaf, replacement)?;
            marker.prepared_identity = prepared.recovery_identity().clone();
            write_source_edit_marker(layout, marker)?;
            prepared
        }
        Err(error) => return Err(error.into()),
    };
    held.install(prepared, &backup(marker)?)?;
    Ok(())
}

fn validate_marker_leaves(marker: &SourceEditMarker) -> anyhow::Result<()> {
    validate_recovery_artifact_leaf(&marker.target, &marker.prepared_leaf, ".tmp")?;
    validate_recovery_artifact_leaf(&marker.target, &marker.backup_leaf, ".backup")?;
    Ok(())
}

/// Installs the state of a write whose marker is `Installing`, and then
/// records it. A stopped install of the state goes on from where it stopped.
fn complete_state(
    layout: &ProvenanceLayout,
    transaction: &Utf8Path,
    marker: &mut SourceEditMarker,
) -> anyhow::Result<()> {
    if marker.phase == SourceEditPhase::Installing {
        install_in_place(layout, TransactionKind::SourceEdit, transaction)?;
        marker.phase = SourceEditPhase::StateInstalled;
        write_source_edit_marker(layout, marker)?;
        crate::test_probes::at("source_edit_state_installed")?;
    }
    Ok(())
}

/// Removes the prepared working-tree file that the record of `transaction`
/// names, when the file is the store's own data. A write records the file
/// before it makes it, so a transaction with no record has no prepared file.
/// A write makes the file after the replacement is complete, so with no
/// replacement, a file with that name is not the store's.
fn remove_prepared_file(layout: &ProvenanceLayout, transaction: &Utf8Path) -> anyhow::Result<()> {
    let record_path = transaction.join(PREPARED_SOURCE_RECORD);
    let Some(record) = read_if_present(&record_path)? else {
        return Ok(());
    };
    let record: PreparedSourceRecord = serde_json::from_slice(&record)
        .map_err(|error| removal_failure(RemovalStep::Read, &record_path, error))?;
    validate_recovery_artifact_leaf(&record.target, &record.prepared_leaf, ".tmp")
        .map_err(|error| removal_failure(RemovalStep::Read, &record_path, error))?;
    let replacement = read_if_present(&transaction.join(REPLACEMENT))?;
    let file = layout
        .root()
        .join(&record.target)
        .with_file_name(&record.prepared_leaf);
    RepositoryFiles::open(layout.root())?
        .remove_own_prepared(
            &record.target,
            &record.prepared_leaf,
            replacement.as_deref(),
        )
        .map_err(|error| removal_failure(RemovalStep::PreparedFile, &file, error))
}

/// The bytes of the regular file at `path`, or `None` when no entry is
/// there. A failure gives the path.
fn read_if_present(path: &Utf8Path) -> anyhow::Result<Option<Vec<u8>>> {
    let read = || match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
        Ok(metadata) if !metadata.is_file() => {
            Err(std::io::Error::other("the entry is not a regular file"))
        }
        Ok(_) => std::fs::read(path).map(Some),
    };
    read().map_err(|error| removal_failure(RemovalStep::Read, path, error))
}

fn read_regular_file(path: &Utf8Path) -> anyhow::Result<Vec<u8>> {
    let metadata = std::fs::symlink_metadata(path)?;
    crate::write_error::ensure!(
        Fault,
        metadata.is_file() && !metadata.file_type().is_symlink(),
        "source-edit recovery path is not a real file: {path}"
    );
    Ok(std::fs::read(path)?)
}
