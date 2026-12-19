//! The hooks adapter: install the session start hooks in the current directory.

use super::SetupPort;
use crate::atomic_file::FileRollbackJournal;
use crate::hooks::HookStatus;
use provenance_macros::rule;
use provenance_porcelain::hooks::{
    HookFileStatus, HooksInstallInput, HooksInstallReport, HooksPort, InstalledFile,
};
use provenance_porcelain::WorkFuture;
use std::path::Path;

impl HooksPort for SetupPort {
    type Failure = anyhow::Error;

    fn hooks_install(
        &self,
        _input: HooksInstallInput,
    ) -> WorkFuture<'_, HooksInstallReport, anyhow::Error> {
        Box::pin(async move {
            tokio::task::spawn_blocking(|| install(&std::env::current_dir()?)).await?
        })
    }
}

/// Writes the Provenance hook into each hook file of the project at `base`, and no other
/// file, in its own journal. The hook keeps a Provenance command that a hook file already
/// runs, or else runs the native command.
#[rule("rule_hooks_install_adds_only_hooks")]
fn install(base: &Path) -> anyhow::Result<HooksInstallReport> {
    let plan = crate::hooks::plan_at(base, None)?;
    plan.recheck()?;
    let mut journal = FileRollbackJournal::within(base);
    if let Err(error) = plan.apply_in(&mut journal) {
        return Err(match journal.rollback() {
            Ok(()) => error,
            Err(rollback) => error.context(format!("hooks install rollback failed: {rollback:#}")),
        });
    }
    journal.commit()?;
    let files: Vec<InstalledFile> = plan
        .files
        .iter()
        .map(|file| InstalledFile {
            path: file.harness.path().to_owned(),
            status: match file.status {
                HookStatus::Unchanged => HookFileStatus::Unchanged,
                HookStatus::Added => HookFileStatus::Added,
                HookStatus::Updated => HookFileStatus::Updated,
            },
        })
        .collect();
    let status = files
        .iter()
        .map(|file| file.status)
        .max()
        .unwrap_or(HookFileStatus::Unchanged);
    Ok(HooksInstallReport { status, files })
}
