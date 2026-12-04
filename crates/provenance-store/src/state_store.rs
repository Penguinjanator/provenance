mod access;
mod archive_history;
mod canonical_artifacts;
#[cfg(feature = "host")]
mod failure_text;
mod family_readers;
mod graph_validation;
mod ideation_batches;
mod ideation_edits;
mod ideation_targets;
mod ideation_validation;
mod ideation_writers;
mod immutable_ids;
mod implementation_bindings;
mod import_reviews;
mod inputs;
mod live_parents;
pub(crate) mod message_ids;
mod proposal_surfaces;
mod proposal_writers;
pub(crate) mod read_budget;
mod read_fence;
pub(crate) mod readers;
pub(crate) mod record_stamps;
mod reference_methods;
mod reference_writers;
mod requirement_reviews;
mod resolution_decisions;
mod review_rows_once;
mod rule_writers;
mod scope_ingestion;
pub(crate) use read_fence::FencedStore;
mod shared_parses;
pub(crate) use shared_parses::SharedParses;
mod shaping_writers;
mod statement_policy;
mod thread_origins;
mod thread_writers;
pub(crate) use thread_writers::MessageWrite;
pub(super) mod typed_specs;
mod typed_statement_policy;
mod updates;
mod verification_bindings;
#[cfg(feature = "host")]
mod verification_runs;
mod withdrawal_writers;
mod writers;
pub use updates::*;

pub use access::GuardedStore;
pub(crate) use access::ViewStore;
pub(crate) use access::{SectionMode, SectionView, StateEntry};
#[cfg(feature = "host")]
pub use archive_history::GitHistory;
pub use archive_history::{ArchiveCommitGap, ArchiveCommitGapReason};
pub use graph_validation::validate_relations;
pub use ideation_batches::{
    assertion_cites_contribution, assertion_cites_synthesis,
    ensure_asserted_contribution_unchanged, ensure_asserted_synthesis_unchanged,
};
pub use ideation_edits::{UpdateContributionInput, UpdateSynthesisPacketInput};
pub use inputs::{
    AddSourceReferenceInput, BeginVerificationInput, CascadedResource, CompleteVerificationInput,
    CreateAssertionInput, CreateContributionInput, CreateDispositionInput, CreateProposalCardInput,
    CreateQuestionInput, CreateRequirementInput, CreateResolutionInput, CreateRuleInput,
    CreateSourceInput, CreateSynthesisPacketInput, CreateTopicInput, DeclarationReferenceInput,
    DeletionRefusal, MaterializeImplementationBindingInput, MaterializeVerificationBindingInput,
    PostMessageInput, ReconcileState, ReconciledResource, TypedAdoptionTarget,
    TypedDeclarationKind, TypedFieldChange, TypedImplementationInput, TypedRequirementInput,
    TypedResourceKind, TypedRuleInput, TypedSourceInput, TypedSpecDiagnostic, TypedSpecInput,
    TypedSpecResult, UpdateQuestionInput,
};
pub use proposal_surfaces::{ProposalDemand, ProposalSurfaceReason, SurfacedProposal, TopicClaim};
pub use requirement_reviews::{requirement_statement_changes, RequirementStatementChange};
pub use scope_ingestion::ScopeShards;
pub(crate) use statement_policy::StatementWriteError;
pub use typed_specs::{decide_typed_spec, ReviewHistory, TypedSpecDecision, TypedSpecView};
pub use typed_statement_policy::TypedSpecWriteError;

use crate::{layout::ProvenanceLayout, repository::RepositoryIdentity};
use provenance_core::{
    ensure_record_id_assignable, AssertionRecord, Contribution, DispositionRecord,
    ImplementationBinding, Manifest, Message, ProposalCard, ScopeId, SynthesisPacket, Thread,
    VerificationBinding,
};

impl StateStore {
    /// The commit history that the record stamps of this store read: the one
    /// of the repository identity, or, for a layout-level store, the git
    /// history of the layout root.
    // The match keeps the host arm and the arm without host side by side.
    #[allow(clippy::option_if_let_else)]
    pub(crate) fn repository_history(
        &self,
    ) -> Option<std::sync::Arc<dyn crate::repository::RepositoryHistory>> {
        match &self.identity {
            Some(identity) => identity.history().cloned(),
            #[cfg(feature = "host")]
            None => Some(std::sync::Arc::new(GitHistory::new(
                self.layout.root().to_owned(),
            ))),
            #[cfg(not(feature = "host"))]
            None => None,
        }
    }

    /// The committed file versions that the history reads of this store
    /// read: the ones that the repository was given, or else the Git
    /// history of the layout root. Without `host` a repository that was
    /// given none has no committed history, as a layout root that is not a
    /// Git work tree has none, so its history lists the saved version only.
    pub(crate) fn file_versions(&self) -> std::sync::Arc<dyn crate::review::history::FileVersions> {
        let given = self
            .identity
            .as_ref()
            .and_then(RepositoryIdentity::file_versions)
            .cloned();
        #[cfg(feature = "host")]
        let git = || {
            Some(
                std::sync::Arc::new(crate::review::history::GitFileVersions::new(
                    self.layout.root().to_owned(),
                )) as _,
            )
        };
        #[cfg(not(feature = "host"))]
        let git = || None;
        given
            .or_else(git)
            .unwrap_or_else(|| std::sync::Arc::new(crate::review::history::NoFileVersions) as _)
    }

    /// The clock that the writes of this store read: the one of the
    /// repository identity, or the system clock for a layout-level store.
    pub(crate) fn clock(&self) -> std::sync::Arc<dyn crate::repository::Clock> {
        self.identity.as_ref().map_or_else(
            || std::sync::Arc::new(crate::repository::SystemClock) as _,
            |identity| identity.clock().clone(),
        )
    }

    /// The source of the IDs that the writes of this store make: the one of
    /// the repository identity, or random IDs for a layout-level store.
    pub(crate) fn ids(&self) -> std::sync::Arc<dyn crate::repository::IdSource> {
        self.identity.as_ref().map_or_else(
            || std::sync::Arc::new(crate::repository::RandomIds) as _,
            |identity| identity.ids().clone(),
        )
    }

    /// The project dictionary that the statement checks of this store use:
    /// the one of the repository identity, or, for a layout-level store, the
    /// one that the reference in the layout names.
    #[allow(clippy::option_if_let_else)]
    pub(crate) fn project_dictionary(
        &self,
    ) -> Option<std::sync::Arc<crate::dictionary_reference::ProjectDictionary>> {
        match &self.identity {
            Some(identity) => identity.dictionary(),
            #[cfg(feature = "host")]
            None => crate::dictionary_reference::load_project_dictionary(&self.layout)
                .map(std::sync::Arc::new),
            #[cfg(not(feature = "host"))]
            None => None,
        }
    }
}

fn ensure_new_ids_assignable<T>(
    existing: &[T],
    incoming: &[T],
    id: impl Fn(&T) -> &str,
) -> anyhow::Result<()> {
    for record in incoming {
        let assigned = id(record);
        if !existing.iter().any(|known| id(known) == assigned) {
            ensure_record_id_assignable(assigned)?;
        }
    }
    Ok(())
}
use readers::{read_jsonl_held, read_message_shards_held};
use serde::{Deserialize, Serialize};

#[derive(Debug)]
enum Access {
    /// Takes the publication lock for each read and write.
    Lock,
    /// Holds the live section: inside a held section, or under a guard. A
    /// store from the repository of a section guard keeps `until`, and its
    /// reads and writes refuse after that section ends. A store of an opened
    /// repository reads and writes through the `view` of the section; a
    /// layout-level store has none and reads the files.
    /// A store in a shared section reads only.
    Section {
        until: Option<crate::publication::SectionHandle>,
        view: Option<std::sync::Arc<access::SectionView>>,
        mode: access::SectionMode,
    },
    /// A store over a stage: it reads the overlay of the stage, and each
    /// write lands there. Each read and write takes the lock that the stage
    /// owns.
    Staged {
        permissions: crate::publication::WritePermissions,
        stage: std::sync::Arc<crate::publication::StageLock>,
    },
    /// The store that a staged section hands its closure. Only a staged store
    /// carries write permissions.
    StagedSection {
        permissions: crate::publication::WritePermissions,
        stage: std::sync::Arc<crate::publication::StageLock>,
    },
    /// Reads with no lock and refuses every write.
    #[cfg_attr(not(feature = "host"), allow(dead_code))]
    ReadOnly,
    /// Reads one view of canonical state with no lock and no disk access,
    /// and refuses every write and stage. A fenced view store reads only
    /// below the directories of its fence.
    View(read_fence::ViewReads),
}

#[derive(Clone, Debug)]
pub(crate) enum RecordStamp {
    ResolveFromRepository,
    Omit,
    Fixed(provenance_core::Stamp),
}

impl RecordStamp {
    /// The stamp a write resolved once before it staged: that stamp, or none.
    pub(crate) fn resolved(stamp: Option<provenance_core::Stamp>) -> Self {
        stamp.map_or(Self::Omit, Self::Fixed)
    }
}

/// A store over one state root.
///
/// A store from [`Repository::store`](crate::repository::Repository::store) or
/// [`Repository::stage`](crate::repository::Repository::stage) carries the live
/// identity; a layout-level store from `init` or a repository-wide `check`
/// has none. A store has no `Clone`, so a staged store exists only as the
/// stage body's borrow.
#[derive(Debug)]
pub struct StateStore {
    identity: Option<RepositoryIdentity>,
    pub(crate) layout: ProvenanceLayout,
    access: Access,
    record_stamp: RecordStamp,
    storage: Storage,
}

/// The adapter that a store publishes through.
#[derive(Clone, Debug)]
enum Storage {
    /// A local-disk adapter over the layout of the store, made at each use.
    /// A layout-level store and a staged store use it.
    #[cfg(feature = "host")]
    Layout,
    /// The adapter of the opened repository and the lock of its section.
    Shared {
        storage: std::sync::Arc<dyn crate::storage::StateStorage>,
        lock: std::sync::Arc<dyn crate::storage::SectionLock>,
        /// Whether the adapter is the local adapter of the layout of the
        /// store, so that a working-tree file can land with the state.
        #[cfg_attr(not(feature = "host"), allow(dead_code))]
        local: bool,
    },
}

/// The records of one swarm run. A landing writes each record to the state
/// file of its kind.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdeationLandingBatch {
    #[serde(default)]
    pub contributions: Vec<Contribution>,
    #[serde(default)]
    pub synthesis_packets: Vec<SynthesisPacket>,
    #[serde(default)]
    pub proposals: Vec<ProposalCard>,
    #[serde(default)]
    pub assertions: Vec<AssertionRecord>,
    #[serde(default)]
    pub dispositions: Vec<DispositionRecord>,
}

#[derive(Debug, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PostMessageResult {
    pub thread: Thread,
    pub message: Message,
}

impl StateStore {
    pub fn manifest(&self) -> anyhow::Result<Manifest> {
        self.with_repository_read(|held| {
            let path = held.layout.manifest_path();
            parse_manifest(&path, &held.read_state(&path)?)
        })
    }

    pub fn list_scope_directories(&self) -> anyhow::Result<Vec<String>> {
        self.with_repository_read(|held| {
            held.state_keys_under(&held.layout.scopes_dir(), StateEntry::Directory, |path| {
                crate::refusal::fault!(
                    "non-UTF-8 scope directory name: {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                )
            })
        })
    }

    pub fn active_verification_bindings(
        &self,
        scope: &ScopeId,
    ) -> anyhow::Result<Vec<VerificationBinding>> {
        Ok(self
            .list_verification_bindings(scope)?
            .into_iter()
            .collect())
    }
    pub fn active_implementation_bindings(
        &self,
        scope: &ScopeId,
    ) -> anyhow::Result<Vec<ImplementationBinding>> {
        Ok(self
            .list_implementation_bindings(scope)?
            .into_iter()
            .collect())
    }
    pub fn list_proposal_cards_with_actor_ids(
        &self,
        scope: &ScopeId,
        disposition_actor_ids: &provenance_core::Reviewers,
    ) -> anyhow::Result<Vec<ProposalCard>> {
        self.project_proposal_cards(scope, Some(disposition_actor_ids), || Ok(()))
    }
    fn project_proposal_cards(
        &self,
        scope: &ScopeId,
        disposition_actor_ids: Option<&provenance_core::Reviewers>,
        after_validation: impl FnOnce() -> anyhow::Result<()>,
    ) -> anyhow::Result<Vec<ProposalCard>> {
        self.with_repository_read(|held| {
            if let Some(disposition_actor_ids) = disposition_actor_ids {
                held.validate_ideation_scope_with_actor_ids(scope, disposition_actor_ids)?;
            } else {
                held.validate_ideation_scope(scope)?;
            }
            held.validate_graph_scope(scope)?;
            after_validation()?;
            held.proposal_cards_of_validated_scope(scope)
        })
    }
    /// The proposal cards with their effective state, for a caller that
    /// validated the ideation and graph records of `scope` under the lock it
    /// still holds.
    pub(crate) fn proposal_cards_of_validated_scope(
        &self,
        scope: &ScopeId,
    ) -> anyhow::Result<Vec<ProposalCard>> {
        self.with_repository_read(|held| {
            let assertions = held.list_assertion_records(scope)?;
            let dispositions = held.list_dispositions(scope)?;
            let proposals = held.list_proposal_definitions(scope)?;
            let withdrawals = held.list_withdrawals(scope)?;
            let reading = provenance_core::review::read_review_rows(
                provenance_core::review::StoredReviewRows {
                    proposals: &proposals,
                    dispositions: &dispositions,
                    withdrawals: &withdrawals,
                },
            );
            // A review submission takes its state from the result of its
            // decisions only when its rows agree; else it keeps its stored
            // state.
            let decided = |proposal: &ProposalCard| {
                !reading.is_submission(&proposal.id)
                    || reading.agreed_decision(&proposal.id).is_some()
            };
            Ok(proposals
                .iter()
                .map(|proposal| {
                    let mut proposal = proposal.clone();
                    let decisions = if decided(&proposal) {
                        dispositions.as_slice()
                    } else {
                        &[]
                    };
                    proposal.promotion_state = provenance_core::effective_proposal_state(
                        &proposal,
                        &assertions,
                        decisions,
                    );
                    proposal
                })
                .collect())
        })
    }
    pub fn list_proposal_definitions(&self, scope: &ScopeId) -> anyhow::Result<Vec<ProposalCard>> {
        self.with_repository_read(|held| held.proposal_file_rows_once(scope))
    }
}

pub fn serde_name<T: serde::Serialize>(value: &T) -> anyhow::Result<String> {
    Ok(serde_json::to_value(value)?
        .as_str()
        .ok_or_else(|| crate::refusal::fault!("expected string enum serialization"))?
        .to_string())
}

/// Parses the manifest at `path`. A manifest that does not parse refuses as
/// `invalid_state_file` with the file below the state directory and its line.
pub fn parse_manifest(path: &camino::Utf8Path, bytes: &[u8]) -> anyhow::Result<Manifest> {
    serde_json::from_slice(bytes).map_err(|error| {
        readers::unparsable(
            path,
            u64::try_from(error.line()).unwrap_or(u64::MAX),
            readers::parse_message(&error),
            None,
        )
        .into()
    })
}

#[cfg(test)]
mod tests;
