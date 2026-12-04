//! The swarm-backtrace land adapter: the records of one swarm run directory in one scope.

use super::RepositoryPort;
use crate::repository::RepoContext;
use crate::snapshot::Store;
use anyhow::Context;
use camino::{Utf8Path, Utf8PathBuf};
use provenance_core::{
    packet_qualifies_proposal, validate_optional_confidence_score, AssertionRecord, Contribution,
    DispositionRecord, IdeationRecord, ProposalCard, ScopeId, SynthesisPacket,
};
use provenance_macros::rule;
use provenance_porcelain::swarm_backtrace::{
    SwarmBacktraceLandInput, SwarmBacktraceLandOutput, SwarmBacktraceLandPort,
};
use provenance_porcelain::WorkFuture;
use provenance_store::state_store::IdeationLandingBatch;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::Value;
use std::collections::BTreeSet;

impl SwarmBacktraceLandPort for RepositoryPort {
    type Failure = anyhow::Error;

    fn swarm_backtrace_land(
        &self,
        input: SwarmBacktraceLandInput,
    ) -> WorkFuture<'_, SwarmBacktraceLandOutput, anyhow::Error> {
        Box::pin(async move { land(&self.context, Utf8Path::new(&input.run_dir), input.replace) })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergeOutput {
    #[serde(default)]
    synthesis_packet: Option<SynthesisPacket>,
    #[serde(default, alias = "synthesis")]
    synthesis_packets: Vec<SynthesisPacket>,
    #[serde(default, alias = "proposal_cards")]
    proposals: Vec<ProposalCard>,
    #[serde(default)]
    assertions: Vec<AssertionRecord>,
    #[serde(default)]
    dispositions: Vec<DispositionRecord>,
}

type MergeRecords = (
    Vec<SynthesisPacket>,
    Vec<ProposalCard>,
    Vec<AssertionRecord>,
    Vec<DispositionRecord>,
);

fn land(
    context: &RepoContext,
    run_dir: &Utf8Path,
    replace: bool,
) -> anyhow::Result<SwarmBacktraceLandOutput> {
    anyhow::ensure!(run_dir.is_dir(), "run_dir must be an existing directory");
    let scope_id = context.scope_id()?;
    let (contributions, (synthesis_packets, proposals, assertions, dispositions)) =
        read_run_dir(run_dir)?;
    anyhow::ensure!(
        dispositions.is_empty(),
        "swarm merge output cannot contain dispositions"
    );

    anyhow::ensure!(
        !contributions.is_empty()
            || !synthesis_packets.is_empty()
            || !proposals.is_empty()
            || !assertions.is_empty(),
        "swarm run contains no landable records: land reads each .json file in {run_dir}/extractors/, \
         {run_dir}/refuters/ and {run_dir}/contributions/, and the merge output at \
         {run_dir}/merge/merged.json, {run_dir}/merged.json or {run_dir}/merge.json"
    );

    for contribution in &contributions {
        validate_contribution_record(contribution)?;
        ensure_scope(&scope_id, contribution, &contribution.scope_id)?;
    }
    for synthesis_packet in &synthesis_packets {
        ensure_scope(&scope_id, synthesis_packet, &synthesis_packet.scope_id)?;
    }
    for proposal in &proposals {
        validate_proposal_card_record(proposal)?;
        ensure_scope(&scope_id, proposal, &proposal.scope_id)?;
    }
    for assertion in &assertions {
        ensure_scope(&scope_id, assertion, &assertion.scope_id)?;
    }
    for disposition in &dispositions {
        ensure_scope(&scope_id, disposition, &disposition.scope_id)?;
    }

    let contribution_count = contributions.len();
    let synthesis_count = synthesis_packets.len();
    let proposal_count = proposals.len();
    let assertion_count = assertions.len();
    let store = Store::new(&context.open()?);
    preflight_land(
        &store,
        &scope_id,
        &contributions,
        &synthesis_packets,
        &proposals,
        &assertions,
        replace,
    )?;

    store.land_ideation_batch(
        &scope_id,
        IdeationLandingBatch {
            contributions,
            synthesis_packets,
            proposals,
            assertions,
            dispositions,
        },
        replace,
    )?;

    Ok(SwarmBacktraceLandOutput {
        run_dir: run_dir.to_string(),
        contributions: contribution_count,
        synthesis_packets: synthesis_count,
        proposals: proposal_count,
        assertions: assertion_count,
        replace,
    })
}

/// Reads the records of a swarm directory only from these files: each `.json`
/// file in `extractors/`, `refuters/` and `contributions/`, and the merge
/// output in `merge/merged.json`, `merged.json` and `merge.json`. The function
/// does not read other files. If `merge/` has a `.json` file but no
/// `merged.json`, the function refuses the swarm directory and names that file.
#[rule("rule_swarm_land_reads_contract_paths")]
fn read_run_dir(run_dir: &Utf8Path) -> anyhow::Result<(Vec<Contribution>, MergeRecords)> {
    Ok((read_contributions(run_dir)?, read_merge_outputs(run_dir)?))
}

fn read_contributions(run_dir: &Utf8Path) -> anyhow::Result<Vec<Contribution>> {
    let mut contributions = Vec::new();
    for directory in ["extractors", "refuters", "contributions"] {
        for path in json_files(&run_dir.join(directory))? {
            contributions.extend(read_contribution_file(&path)?);
        }
    }
    Ok(contributions)
}

fn read_contribution_file(path: &Utf8Path) -> anyhow::Result<Vec<Contribution>> {
    let value: Value = read_json(path)?;
    if let Some(contribution) = value.get("contribution") {
        return deserialize_landing_value(path, "contribution", contribution.clone())
            .map(|contribution| vec![contribution]);
    }
    if let Some(contributions) = value.get("contributions") {
        return deserialize_landing_value(path, "contributions", contributions.clone());
    }
    if value.is_array() {
        return deserialize_landing_value(path, "contributions", value);
    }
    deserialize_landing_value(path, "contribution", value).map(|contribution| vec![contribution])
}

/// Reads the merge output from `merge/merged.json`, `merged.json` and
/// `merge.json`, each when it exists.
///
/// A `merge/` directory that holds `.json` files but no `merged.json` is
/// refused: its merge output has another name and would not land.
fn read_merge_outputs(run_dir: &Utf8Path) -> anyhow::Result<MergeRecords> {
    // Joined by components, so that on Windows the path has one separator form.
    let merged = run_dir.join("merge").join("merged.json");
    if !merged.exists() {
        if let Some(other) = json_files(&run_dir.join("merge"))?.first() {
            anyhow::bail!(
                "{other} is not read: land reads the merge output in the merge directory \
                 only from {merged}"
            );
        }
    }
    let paths = [
        merged,
        run_dir.join("merged.json"),
        run_dir.join("merge.json"),
    ]
    .into_iter()
    .filter(|path| path.exists());

    let mut synthesis_packets = Vec::new();
    let mut proposals = Vec::new();
    let mut assertions = Vec::new();
    let mut dispositions = Vec::new();
    for path in paths {
        let merge_output: MergeOutput = read_json(&path)?;
        if let Some(synthesis_packet) = merge_output.synthesis_packet {
            synthesis_packets.push(synthesis_packet);
        }
        synthesis_packets.extend(merge_output.synthesis_packets);
        proposals.extend(merge_output.proposals);
        assertions.extend(merge_output.assertions);
        dispositions.extend(merge_output.dispositions);
    }
    Ok((synthesis_packets, proposals, assertions, dispositions))
}

fn json_files(directory: &Utf8Path) -> anyhow::Result<Vec<Utf8PathBuf>> {
    if !directory.exists() {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in
        std::fs::read_dir(directory).with_context(|| format!("failed to read {directory}"))?
    {
        let path = utf8_path(entry?.path())?;
        if path.extension() == Some("json") {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

fn read_json<T: DeserializeOwned>(path: &Utf8Path) -> anyhow::Result<T> {
    let json = std::fs::read_to_string(path).with_context(|| format!("failed to read {path}"))?;
    serde_json::from_str(&json).with_context(|| format!("{path} must be valid landing JSON"))
}

fn deserialize_landing_value<T: DeserializeOwned>(
    path: &Utf8Path,
    field: &str,
    value: Value,
) -> anyhow::Result<T> {
    serde_json::from_value(value)
        .with_context(|| format!("{path} {field} must be valid landing JSON"))
}

fn preflight_land(
    store: &Store,
    scope_id: &ScopeId,
    contributions: &[Contribution],
    synthesis_packets: &[SynthesisPacket],
    proposals: &[ProposalCard],
    assertions: &[AssertionRecord],
    replace: bool,
) -> anyhow::Result<()> {
    ensure_unique_run_ids(contributions)?;
    ensure_unique_run_ids(synthesis_packets)?;
    ensure_unique_run_ids(proposals)?;
    // Same decision the store applies when it validates the merged aggregate,
    // run early over the run's own records so a bad run fails before the
    // landing lock is taken.
    for proposal in proposals {
        let qualifying = synthesis_packets
            .iter()
            .any(|packet| packet_qualifies_proposal(packet, proposal, assertions));
        anyhow::ensure!(
            !qualifying
                || assertions
                    .iter()
                    .any(|assertion| assertion.proposal_id == proposal.id),
            "qualifying proposal {} requires an assertion",
            proposal.id.as_str()
        );
    }

    if replace {
        for proposal in proposals {
            store.ensure_proposal_card_replaceable(scope_id, &proposal.id)?;
        }
        return Ok(());
    }

    ensure_no_existing_ids(&store.list_contributions(scope_id)?, contributions)?;
    ensure_no_existing_ids(&store.list_synthesis_packets(scope_id)?, synthesis_packets)
}

fn ensure_unique_run_ids<T: IdeationRecord>(records: &[T]) -> anyhow::Result<()> {
    let kind = T::KIND;
    let mut seen = BTreeSet::new();
    for id in records.iter().map(IdeationRecord::immutable_id) {
        anyhow::ensure!(seen.insert(id), "duplicate {kind} id {id} in run");
    }
    Ok(())
}

fn ensure_no_existing_ids<T: IdeationRecord>(existing: &[T], incoming: &[T]) -> anyhow::Result<()> {
    let kind = T::KIND;
    let existing_ids = existing
        .iter()
        .map(IdeationRecord::immutable_id)
        .collect::<BTreeSet<_>>();
    for id in incoming.iter().map(IdeationRecord::immutable_id) {
        anyhow::ensure!(
            !existing_ids.contains(id),
            "{kind} {id} already exists; land again with replace to replace generated records"
        );
    }
    Ok(())
}

fn utf8_path(path: std::path::PathBuf) -> anyhow::Result<Utf8PathBuf> {
    Utf8PathBuf::from_path_buf(path)
        .map_err(|path| anyhow::anyhow!("path is not valid UTF-8: {}", path.display()))
}

/// Refuses `record` when its scope `actual` is not `expected`.
fn ensure_scope<T: IdeationRecord>(
    expected: &ScopeId,
    record: &T,
    actual: &ScopeId,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        actual == expected,
        "{} {} scope_id must match --scope {}",
        T::KIND,
        record.immutable_id(),
        expected.as_str()
    );
    Ok(())
}

/// Checks the confidence scores of one contribution.
pub fn validate_contribution_record(contribution: &Contribution) -> anyhow::Result<()> {
    for claim in &contribution.material_claims {
        validate_optional_confidence_score(claim.confidence).with_context(|| {
            format!(
                "material claim {} confidence is invalid",
                claim.claim_id.as_str()
            )
        })?;
    }
    Ok(())
}

/// Checks the intrinsic rules and the confidence of one proposal.
pub fn validate_proposal_card_record(proposal: &ProposalCard) -> anyhow::Result<()> {
    provenance_core::validate_proposal_intrinsic(proposal)?;
    validate_optional_confidence_score(proposal.confidence)
        .with_context(|| format!("proposal {} confidence is invalid", proposal.id.as_str()))?;
    Ok(())
}
