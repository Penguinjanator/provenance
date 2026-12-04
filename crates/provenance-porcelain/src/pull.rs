//! Pull: copy the graph of a hosted project into a repository.

use serde::{Deserialize, Serialize};

/// The `pull` input.
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PullInput {
    pub project: String,
}

/// What a pull did to the copy.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PullOutput {
    /// The project address.
    pub project: String,
    /// The revision of the state that the copy holds.
    pub revision: String,
    /// Whether the pull wrote the copy. A copy at the revision of the
    /// project is not written.
    pub changed: bool,
    /// The state files that the pull wrote.
    pub written: usize,
    /// The state files that the pull removed.
    pub removed: usize,
}

/// One line that tells a person what the pull did.
pub fn render_readable(output: &PullOutput) -> String {
    if output.changed {
        format!(
            "The copy of {} is at revision {}: {} state files written, {} removed.",
            output.project, output.revision, output.written, output.removed
        )
    } else {
        format!(
            "The copy of {} is at revision {}, the revision of the project. Nothing was written.",
            output.project, output.revision
        )
    }
}
