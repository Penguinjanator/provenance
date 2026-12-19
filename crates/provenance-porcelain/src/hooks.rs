//! Hooks: install the session start hooks that load the prime text into a new session of
//! Claude Code and Codex.

use crate::WorkFuture;
use serde::{Deserialize, Serialize};

/// The `hooks install` input.
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HooksInstallInput {
    pub format: String,
}

/// What a hooks install did to one hook file. The status of the run is the strongest
/// status of its files.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HookFileStatus {
    /// The file already held the Provenance hook.
    Unchanged,
    /// The file got the Provenance hook.
    Added,
    /// The Provenance hook of the file changed.
    Updated,
}

/// What one hooks install did: its status, and each hook file.
#[derive(Clone, Debug, Serialize)]
pub struct HooksInstallReport {
    pub status: HookFileStatus,
    pub files: Vec<InstalledFile>,
}

/// What a hooks install did to one hook file, by its path relative to the project.
#[derive(Clone, Debug, Serialize)]
pub struct InstalledFile {
    pub path: String,
    pub status: HookFileStatus,
}

/// The port that installs the session start hooks.
pub trait HooksPort: Send + Sync {
    /// The failure that this port reports.
    type Failure;

    fn hooks_install(
        &self,
        input: HooksInstallInput,
    ) -> WorkFuture<'_, HooksInstallReport, Self::Failure>;
}

impl<P: HooksPort> crate::Porcelain<P> {
    /// Installs the session start hooks in the current directory.
    pub async fn hooks_install(
        &self,
        input: HooksInstallInput,
    ) -> Result<HooksInstallReport, P::Failure> {
        self.port.hooks_install(input).await
    }
}
