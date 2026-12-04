//! Source failures retain native diagnostics separately from the safe wire form.
use crate::state_store::{
    ReconciledResource, StatementWriteError, TypedSpecDiagnostic, TypedSpecWriteError,
};
use provenance_core::protocol::failure::{InvalidInputReason, OperationFailure};
use provenance_core::protocol::read_failure::UnparsableStateFile;
use serde::Serialize;

mod cause;
pub(crate) use cause::{failure_cause, in_repository, native};

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WriteFailure {
    // `InvalidInput` and `AccessDenied` are the common failure kinds of the
    // same name, raised by the store after decoding. Their wire shapes must
    // stay identical to the common ones, so they carry no doc comment: the
    // operation generator merges equal variants and refuses unequal twins.
    InvalidInput {
        field: Option<String>,
        reason: InvalidInputReason,
    },
    AccessDenied {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    AlreadyExists,
    InvalidCommitPin,
    ScopeMismatch,
    EmptyMessageBody,
    StatementInvalid {
        report: provenance_ste100::Report,
    },
    InvalidDeclaration,
    InvalidUpdate {
        message: String,
    },
    ApprovalEvidenceRequired {
        message: String,
    },
    ResolutionNotApproved {
        resolution_id: String,
        message: String,
    },
    RequirementEditConflict {
        current_etag: String,
    },
    RecordEditConflict {
        record_kind: provenance_core::NodeType,
        current_etag: String,
    },
    ReviewSubmissionConflict {
        current_submission: Option<provenance_core::StableId>,
        current_revision: provenance_core::StableId,
    },
    RecordOwnershipConflict {
        owner: Option<String>,
        message: String,
    },
    OwnershipConflict {
        conflicts: Vec<ReconciledResource>,
    },
    EnrolledRecordDeletionConflict {
        record_kind: provenance_core::NodeType,
        record_id: provenance_core::StableId,
        message: String,
    },
    ClaimConflict {
        holder: String,
    },
    MissingReference,
    ResourceNotFound,
    DiscussionVersionConflict,
    DiscussionMembershipMismatch,
    DiscussionClosed,
    DiscussionResolved,
    DiscussionIntentChanged,
    /// The stored state changed after the write read it, so the write
    /// saved nothing. `message` gives the next step.
    StateChanged {
        message: String,
    },
    StatementRejected {
        diagnostics: Vec<TypedSpecDiagnostic>,
    },
    InvalidVerificationTarget,
    InvalidCompletion,
    AlreadyComplete,
    FileAccessDenied,
    FileUnavailable,
    /// The repository holds a copy of a hosted project, so the write saved
    /// nothing. `project` is the project address, and `message` names where
    /// the write goes.
    RemoteGraph {
        project: String,
        message: String,
    },
    /// The write would store a row larger than the budget of its kind, or
    /// the request is larger than the operation budget, so the write saved
    /// nothing. `bytes` is the size and `limit` the budget; `record_id` names
    /// the record when the size is the size of a stored row.
    RecordTooLarge {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        record_id: Option<String>,
        bytes: u64,
        limit: u64,
    },
    // `InvalidStateFile` has the same wire shape as the read failure of the
    // same name, so it carries no doc comment either.
    InvalidStateFile {
        file: String,
        line: u64,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
    },
    // `StateFileInUse` has the same wire shape as the read failure of the
    // same name, so it carries no doc comment either.
    StateFileInUse {
        file: String,
    },
    /// A write failure of no known kind. `cause` is the display chain of the
    /// native error. A path below the repository in it is relative to the
    /// repository root, and any other absolute path is only its file name.
    WriteFailed {
        cause: String,
    },
}

impl WriteFailure {
    /// Refuses an update and gives the top-level text of `source` as the
    /// reason. Nested causes stay in the native diagnostic.
    #[provenance_macros::rule("rule_invalid_update_refusal_gives_reason")]
    pub(crate) fn invalid_update(source: impl Into<anyhow::Error>) -> anyhow::Error {
        let source = source.into();
        let message = source.to_string();
        SourceFailure::wrap(Self::InvalidUpdate { message }, source)
    }

    /// A `record_too_large` refusal of `bytes` over `limit`, for the record
    /// `record_id` when the bytes are the bytes of its stored row.
    pub(crate) fn record_too_large(record_id: Option<&str>, bytes: usize, limit: usize) -> Self {
        let wide = |size: usize| u64::try_from(size).unwrap_or(u64::MAX);
        Self::RecordTooLarge {
            record_id: record_id.map(str::to_owned),
            bytes: wide(bytes),
            limit: wide(limit),
        }
    }

    pub(crate) fn invalid_field(field: &str) -> Self {
        Self::InvalidInput {
            field: Some(field.to_owned()),
            reason: InvalidInputReason::InvalidValue,
        }
    }

    /// An `access_denied` refusal with no message, the same as
    /// [`OperationFailure::access_denied`].
    pub const fn access_denied() -> Self {
        Self::AccessDenied { message: None }
    }

    /// Refuses a review decision or a withdrawal by an actor that the manifest
    /// does not list, with the text of the core refusal as the next step.
    #[provenance_macros::rule("rule_decision_refusal_names_reviewer_field")]
    #[provenance_macros::rule("rule_withdrawal_refusal_is_access_denied")]
    fn disposition_actor_refused(refusal: provenance_core::DispositionActorRefusal) -> Self {
        Self::AccessDenied {
            message: Some(refusal.to_string()),
        }
    }

    #[provenance_macros::rule("rule_ownership_refusal_names_owner")]
    pub(crate) fn record_ownership_conflict(owner: Option<&str>) -> Self {
        let message = owner.map_or_else(
            || "This is a manual record; declared-by claims ownership. CLI: omit --declared-by; MCP: omit declared_by.".to_owned(),
            |owner| format!("Record owner: {owner}; declared-by claims ownership. Set CLI --declared-by or MCP declared_by to {owner} when you act for them, or ask the owner to make the change."),
        );
        Self::RecordOwnershipConflict {
            owner: owner.map(str::to_owned),
            message,
        }
    }
}

/// The `invalid_state_file` write failure has the data of the read failure of
/// the same name.
impl From<&UnparsableStateFile> for WriteFailure {
    fn from(state: &UnparsableStateFile) -> Self {
        Self::InvalidStateFile {
            file: state.file().to_owned(),
            line: state.line(),
            message: state.message().to_owned(),
            hint: state.hint().map(str::to_owned),
        }
    }
}

/// A given actor that is blank is a client fault on `request.actor`, named as the decoder
/// names body fields.
#[provenance_macros::rule("rule_write_actor_required")]
pub(crate) fn ensure_actor(actor: &str) -> anyhow::Result<()> {
    if actor.trim().is_empty() {
        return Err(SourceFailure::wrap(
            WriteFailure::invalid_field("request.actor"),
            anyhow::anyhow!("actor must not be blank"),
        ));
    }
    Ok(())
}

#[derive(Debug)]
pub struct SourceFailure {
    pub failure: WriteFailure,
    pub source: anyhow::Error,
}
impl std::fmt::Display for SourceFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.source, f)
    }
}
impl std::error::Error for SourceFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.source()
    }
}
impl SourceFailure {
    pub fn wrap(failure: WriteFailure, source: impl Into<anyhow::Error>) -> anyhow::Error {
        let source = source.into();
        if source.downcast_ref::<Self>().is_some()
            || source.downcast_ref::<PublicationStarted>().is_some()
        {
            return source;
        }
        Self { failure, source }.into()
    }
}

/// This marker takes precedence over any nested validation failure.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct PublicationStarted(pub anyhow::Error);
pub(crate) fn publication_started(error: anyhow::Error) -> anyhow::Error {
    if error.downcast_ref::<PublicationStarted>().is_some() {
        error
    } else {
        PublicationStarted(error).into()
    }
}

/// The error of a write set that did not land. A failure after landing
/// began is a [`PublicationStarted`]; any other failure landed no key. A
/// moved base is a [`WriteFailure::StateChanged`] that keeps both revisions
/// in its native chain.
#[provenance_macros::rule("rule_moved_base_refusal_is_state_changed")]
pub(crate) fn publish_failure(failure: crate::storage::PublishFailure) -> anyhow::Error {
    match failure {
        crate::storage::PublishFailure::Started(error) => publication_started(error),
        crate::storage::PublishFailure::Refused(error) => error,
        moved @ crate::storage::PublishFailure::BaseMoved { .. } => SourceFailure::wrap(
            WriteFailure::StateChanged {
                message: STATE_CHANGED.to_owned(),
            },
            moved,
        ),
    }
}

/// The error of a state file that a different process holds, which a read
/// and a write both answer as `state_file_in_use`.
#[cfg(feature = "host")]
pub(crate) use crate::storage::local::StateFileInUse;

const STATE_CHANGED: &str = "The stored state changed after this write read it, so the write saved nothing. Read the records again, then send the write again.";

#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct WriteError(pub anyhow::Error);
impl From<anyhow::Error> for WriteError {
    fn from(error: anyhow::Error) -> Self {
        Self(error)
    }
}
impl From<OperationFailure> for WriteError {
    fn from(error: OperationFailure) -> Self {
        Self(error.into())
    }
}
impl WriteError {
    /// The same error with the repository root, so that its cause gives each
    /// path relative to the repository.
    #[cfg_attr(not(feature = "host"), allow(dead_code))]
    pub(crate) fn in_repository(self, root: &camino::Utf8Path) -> Self {
        Self(in_repository(root.as_std_path(), self.0))
    }
    pub fn safe(&self) -> WriteFailure {
        let error = native(&self.0);
        if error.downcast_ref::<PublicationStarted>().is_some() {
            return self.write_failed();
        }
        if let Some(error) = error.downcast_ref::<SourceFailure>() {
            return error.failure.clone();
        }
        if let Some(refusal) = error.downcast_ref::<provenance_core::DispositionActorRefusal>() {
            return WriteFailure::disposition_actor_refused(*refusal);
        }
        if error
            .downcast_ref::<provenance_core::ApprovalEvidenceRequired>()
            .is_some()
        {
            return WriteFailure::ApprovalEvidenceRequired {
                message: "An approval requires a prior assertion or a human canonical_artifact."
                    .into(),
            };
        }
        if let Some(error) = error.downcast_ref::<StatementWriteError>() {
            return WriteFailure::StatementInvalid {
                report: error.report.clone(),
            };
        }
        if let Some(error) = error.downcast_ref::<TypedSpecWriteError>() {
            return WriteFailure::StatementRejected {
                diagnostics: error.diagnostics.clone(),
            };
        }
        #[cfg(feature = "host")]
        if let Some(error) = error.downcast_ref::<crate::operations::files::FileAccessRefusal>() {
            return match error {
                crate::operations::files::FileAccessRefusal::Denied => {
                    WriteFailure::FileAccessDenied
                }
                _ => WriteFailure::FileUnavailable,
            };
        }
        #[cfg(feature = "host")]
        if let Some(held) = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<StateFileInUse>())
        {
            return WriteFailure::StateFileInUse {
                file: held.file.clone(),
            };
        }
        UnparsableStateFile::find(error.as_ref())
            .map_or_else(|| self.write_failed(), WriteFailure::from)
    }
    fn write_failed(&self) -> WriteFailure {
        WriteFailure::WriteFailed {
            cause: failure_cause(&self.0, native(&self.0)),
        }
    }
    /// The native cause chain of a failure of no known kind, with absolute
    /// paths, for the host log. The wire answer gives the cause with each
    /// path relative to the repository.
    pub fn unclassified_cause(&self) -> Option<String> {
        (self.common().is_none() && matches!(self.safe(), WriteFailure::WriteFailed { .. }))
            .then(|| format!("{:#}", native(&self.0)))
    }
    /// The cause of the wire answer for an error of no known kind, with each
    /// path relative to the repository.
    pub(crate) fn unclassified_message(&self) -> Option<String> {
        match (self.common(), self.safe()) {
            (None, WriteFailure::WriteFailed { cause }) => Some(cause),
            _ => None,
        }
    }
    /// A common refusal that a write raised, such as an unknown scope; it
    /// keeps its own kind and status, as a read does.
    #[provenance_macros::rule("rule_caller_refusal_has_declared_kind")]
    fn common(&self) -> Option<&OperationFailure> {
        native(&self.0).downcast_ref::<OperationFailure>()
    }
    pub fn status(&self) -> u16 {
        if let Some(error) = self.common() {
            return error.status_code();
        }
        match self.safe() {
            WriteFailure::WriteFailed { .. } | WriteFailure::InvalidStateFile { .. } => 500,
            WriteFailure::FileAccessDenied | WriteFailure::AccessDenied { .. } => 403,
            WriteFailure::FileUnavailable | WriteFailure::StateFileInUse { .. } => 503,
            WriteFailure::ResourceNotFound => 404,
            WriteFailure::RecordOwnershipConflict { .. }
            | WriteFailure::AlreadyExists
            | WriteFailure::OwnershipConflict { .. }
            | WriteFailure::EnrolledRecordDeletionConflict { .. }
            | WriteFailure::RequirementEditConflict { .. }
            | WriteFailure::RecordEditConflict { .. }
            | WriteFailure::ReviewSubmissionConflict { .. }
            | WriteFailure::DiscussionVersionConflict
            | WriteFailure::DiscussionClosed
            | WriteFailure::DiscussionResolved
            | WriteFailure::DiscussionIntentChanged
            | WriteFailure::StateChanged { .. }
            | WriteFailure::ClaimConflict { .. }
            | WriteFailure::RemoteGraph { .. }
            | WriteFailure::AlreadyComplete => 409,
            _ => 400,
        }
    }
}
impl Serialize for WriteError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.common() {
            Some(error) => error.serialize(serializer),
            None => self.safe().serialize(serializer),
        }
    }
}
#[cfg(feature = "schema")]
impl schemars::JsonSchema for WriteError {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "WriteFailure".into()
    }
    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        WriteFailure::json_schema(generator)
    }
}

/// Returns the error of `refuse!(Kind, ...)` when the condition is false;
/// `ensure!(Fault, ...)` returns a declared internal fault.
macro_rules! ensure {
    (Fault, $condition:expr, $($message:tt)*) => {
        if !$condition { return Err($crate::refusal::fault!($($message)*)); }
    };
    ($kind:ident, $condition:expr, $($message:tt)*) => {
        if !$condition { return Err($crate::refusal::refuse!($kind, $($message)*)); }
    };
}
pub(crate) use ensure;

/// The bytes of one write request.
const REQUEST_BYTES: usize = 1_048_576;

/// Refuses a write request whose serialized form uses more than the
/// operation budget. `request` names the request in the native text.
pub(crate) fn ensure_request_size(bytes: usize, request: &str) -> anyhow::Result<()> {
    if bytes > REQUEST_BYTES {
        return Err(crate::refusal::refuse!(
            (WriteFailure::record_too_large(None, bytes, REQUEST_BYTES)),
            "{request} request exceeds the operation byte budget"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod common_tests {
    use super::{OperationFailure, WriteError};
    use anyhow::Context as _;

    /// Probe: anyhow finds the common refusal below a context layer.
    #[test]
    #[provenance_macros::verifies("rule_caller_refusal_has_declared_kind", examples)]
    fn a_common_refusal_inside_a_write_keeps_its_kind_and_status() {
        let plain = anyhow::Error::from(OperationFailure::UnknownScope);
        let wrapped = Err::<(), _>(OperationFailure::UnknownScope)
            .context("the write reads its scope")
            .unwrap_err();
        for error in [plain, wrapped] {
            let error = WriteError(error);
            assert_eq!(error.status(), 404);
            assert_eq!(
                serde_json::to_value(&error).unwrap(),
                serde_json::json!({"kind":"unknown_scope"})
            );
            assert!(error.unclassified_cause().is_none());
        }
    }
}
