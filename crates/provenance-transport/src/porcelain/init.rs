use super::SetupPort;
use crate::atomic_file::FileSnapshot;
use crate::init_summary::{scope_phrase, InitEnding, InitSummary};
use crate::skills::{EmbeddedSkill, FileStatus, InstallReport};
use anyhow::Context;
use camino::{Utf8Path, Utf8PathBuf};
use provenance_core::{Manifest, ScopeId};
use provenance_macros::rule;
use provenance_porcelain::init::{
    InitInput, InitPort, InitReport, InvocationChannel, PackageManager,
};
use provenance_porcelain::WorkFuture;
use provenance_store::layout::ProvenanceLayout;
use provenance_store::state_store::parse_manifest;

pub(super) struct InitOptions {
    pub(super) scope: Option<String>,
    pub(super) path_prefix: Option<Utf8PathBuf>,
    pub(super) disposition_actor_ids: Vec<String>,
    pub(super) clear_disposition_actors: bool,
    pub(super) ste_pdf: Option<Utf8PathBuf>,
    pub(super) invocation_channel: InvocationChannel,
    pub(super) package_manager: Option<PackageManager>,
    pub(super) skills: &'static [EmbeddedSkill],
}

impl InitPort for SetupPort {
    type Failure = anyhow::Error;

    fn init(&self, input: InitInput) -> WorkFuture<'_, InitReport, anyhow::Error> {
        let skills = self.skills;
        Box::pin(async move {
            let path = Utf8PathBuf::from(input.path);
            let options = InitOptions {
                scope: input.scope,
                path_prefix: input.path_prefix.map(Utf8PathBuf::from),
                disposition_actor_ids: input.disposition_actor_id,
                clear_disposition_actors: input.clear_disposition_actors,
                ste_pdf: input.ste_pdf.map(Utf8PathBuf::from),
                invocation_channel: input.invocation_channel,
                package_manager: input.package_manager,
                skills,
            };
            tokio::task::spawn_blocking(move || init(&path, options)).await?
        })
    }
}

fn init(path: &Utf8Path, options: InitOptions) -> anyhow::Result<InitReport> {
    let plan = prepare_init(path, options)?;
    Ok(plan.apply()?.into_report())
}

pub(super) struct InitPlan {
    path: Utf8PathBuf,
    manifest: Manifest,
    planned: PlannedFiles,
    skills: crate::skills::InitSkillPlan,
    hooks: crate::hooks::HookPlan,
    dictionary: crate::ste_onboarding::Plan,
    scope_ids: Vec<String>,
    reviewer_notice: Option<String>,
    merge_driver: crate::merge_driver::DriverPlan,
    command: &'static str,
}

#[rule("rule_init_plans_all_project_writes")]
#[rule("rule_init_plan_rejection_preserves_targets")]
pub(super) fn prepare_init(path: &Utf8Path, options: InitOptions) -> anyhow::Result<InitPlan> {
    let InitOptions {
        scope,
        path_prefix,
        disposition_actor_ids,
        clear_disposition_actors,
        ste_pdf,
        invocation_channel,
        package_manager,
        skills,
    } = options;
    crate::check::recover_before_init(path)
        .context("failed to recover an interrupted repository publication")?;
    let invocation = crate::onboarding::Invocation::from_cli(invocation_channel, package_manager)?;
    let layout = ProvenanceLayout::new(path.to_path_buf());
    let manifest_before = FileSnapshot::read(layout.manifest_path().as_std_path())?;
    let manifest_exists = manifest_before.bytes().is_some();
    let reviewer =
        if !manifest_exists && disposition_actor_ids.is_empty() && !clear_disposition_actors {
            Some(crate::reviewer::select(path, invocation.command())?)
        } else {
            None
        };
    let existing = manifest_before
        .bytes()
        .map(|bytes| parse_manifest(&layout.manifest_path(), bytes))
        .transpose()?;
    let manifest = provenance_store::repository_init::plan_manifest(
        existing,
        scope.as_deref(),
        path_prefix,
        disposition_actor_ids,
        clear_disposition_actors,
        reviewer
            .as_ref()
            .and_then(|reviewer| reviewer.actor_id.clone()),
    )?;
    let reviewer_notice = reviewer.map(|reviewer| reviewer.notice);
    let manifest_bytes = format!("{}\n", serde_json::to_string_pretty(&manifest)?).into_bytes();
    let skills = crate::skills::plan_init_at(skills, path.as_std_path(), invocation.command())
        .context("failed to plan the bundled Provenance skills")?;
    let hooks = crate::hooks::plan_at(path.as_std_path(), Some(invocation.command()))?;
    let guidance_scope = crate::onboarding::guidance_scope(path, scope.as_deref(), &manifest)?;
    let planned = PlannedFiles::plan(
        path,
        &invocation,
        &guidance_scope,
        manifest_before,
        manifest_bytes,
    )?;
    crate::check::validate_planned_manifest(path, &manifest)
        .context("the planned Provenance state is not valid")?;
    let dictionary =
        crate::ste_onboarding::prepare(path, ste_pdf.as_deref(), invocation.command())?;
    let merge_driver = crate::merge_driver::plan(path, invocation.command());
    let scope_ids: Vec<String> = manifest
        .scopes
        .iter()
        .map(|scope| scope.id.as_str().to_owned())
        .collect();
    Ok(InitPlan {
        path: path.to_path_buf(),
        manifest,
        planned,
        skills,
        hooks,
        dictionary,
        scope_ids,
        reviewer_notice,
        merge_driver,
        command: invocation.command(),
    })
}

/// The managed file states a planned init would write, kept together so the
/// summary can read them in one place.
struct PlannedFiles {
    manifest_bytes: Vec<u8>,
    manifest_before: FileSnapshot,
    agents_bytes: Vec<u8>,
    agents_before: FileSnapshot,
    agents_had_section: bool,
    gitignore_bytes: Vec<u8>,
    gitignore_before: FileSnapshot,
    gitattributes_bytes: Vec<u8>,
    gitattributes_before: FileSnapshot,
}

impl PlannedFiles {
    fn plan(
        path: &Utf8Path,
        invocation: &crate::onboarding::Invocation,
        scope: &str,
        manifest_before: FileSnapshot,
        manifest_bytes: Vec<u8>,
    ) -> anyhow::Result<Self> {
        let agents_before = FileSnapshot::read(path.join("AGENTS.md").as_std_path())?;
        let without_legacy =
            crate::legacy_cleanup::project_agents(agents_before.bytes().unwrap_or_default());
        let agents_bytes = crate::onboarding::project(&without_legacy, invocation, scope)?;
        let agents_had_section = String::from_utf8(without_legacy)
            .is_ok_and(|text| crate::onboarding::owns_section(&text));
        let gitignore_before = FileSnapshot::read(path.join(".gitignore").as_std_path())?;
        let gitignore_bytes = crate::gitignore::project_ignored(
            gitignore_before.bytes().unwrap_or_default(),
            ".provenance/cache/",
        )
        .context("failed to ignore the Provenance cache")?;
        let gitattributes_before = FileSnapshot::read(path.join(".gitattributes").as_std_path())?;
        let gitattributes_bytes = crate::gitattributes::project_state_merge(
            gitattributes_before.bytes().unwrap_or_default(),
        )
        .context("failed to send the state files to the merge driver")?;
        Ok(Self {
            manifest_bytes,
            manifest_before,
            agents_bytes,
            agents_before,
            agents_had_section,
            gitignore_bytes,
            gitignore_before,
            gitattributes_bytes,
            gitattributes_before,
        })
    }
}

/// The one-line ending for a run that would change nothing.
fn already_ending(
    scope_ids: &[String],
    path: &Utf8Path,
    dictionary: &crate::ste_onboarding::Plan,
    command: &'static str,
) -> InitEnding {
    InitEnding::already(
        format!(
            "Provenance is already set up for {} in {path}. No change.",
            scope_phrase(scope_ids)
        ),
        dictionary.warning(),
        command,
    )
}

/// Builds the new-versus-changed inventory for the printed summary, or
/// returns nothing when this run would not write one byte. `driver_set` is
/// true when this run set the merge driver of the clone.
fn build_summary(
    path: &Utf8Path,
    scope_ids: &[String],
    planned: &PlannedFiles,
    skills: &InstallReport,
    hooks: &crate::hooks::HookPlan,
    dictionary: &crate::ste_onboarding::Plan,
    driver_set: bool,
) -> Option<InitSummary> {
    let manifest_changed =
        planned.manifest_before.bytes() != Some(planned.manifest_bytes.as_slice());
    let agents_changed = planned.agents_before.bytes() != Some(planned.agents_bytes.as_slice());
    let gitignore_changed =
        planned.gitignore_before.bytes() != Some(planned.gitignore_bytes.as_slice());
    let gitattributes_changed =
        planned.gitattributes_before.bytes() != Some(planned.gitattributes_bytes.as_slice());
    let skills_unchanged = skills
        .files()
        .iter()
        .all(|file| file.status == FileStatus::Unchanged);
    let dictionary_change = dictionary.reference_change();
    if !manifest_changed
        && !agents_changed
        && !gitignore_changed
        && !gitattributes_changed
        && !driver_set
        && skills_unchanged
        && hooks.is_unchanged()
        && dictionary_change.is_none()
    {
        return None;
    }
    let mut summary = InitSummary::new(format!(
        "Initialized Provenance for {} in {path}",
        scope_phrase(scope_ids)
    ));
    if manifest_changed {
        let note = format!("manifest for {}", scope_phrase(scope_ids));
        if planned.manifest_before.bytes().is_none() {
            summary.push_new(".provenance/state/manifest.json", note);
        } else {
            summary.push_changed(".provenance/state/manifest.json", "updated the manifest");
        }
    }
    for file in skills.files() {
        let relative = std::path::Path::new(&file.path)
            .strip_prefix(path.as_std_path())
            .map_or_else(
                |_| file.path.clone(),
                |path| {
                    path.iter()
                        .map(|part| part.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/")
                },
            );
        match file.status {
            FileStatus::Unchanged => {}
            FileStatus::Installed => summary.push_new(relative, "added skill file"),
            FileStatus::Linked => summary.push_new(relative, "added link"),
            FileStatus::Updated => summary.push_changed(relative, "updated skill entry"),
            FileStatus::Removed => summary.push_changed(relative, "removed legacy file"),
        }
    }
    push_hooks(&mut summary, hooks);
    if agents_changed {
        let note = if planned.agents_had_section {
            "updated the Provenance section"
        } else {
            "added the Provenance section"
        };
        push_file(&mut summary, "AGENTS.md", &planned.agents_before, note);
    }
    if gitignore_changed {
        if planned.gitignore_before.bytes().is_none() {
            summary.push_new(".gitignore", "added one line");
        } else {
            summary.push_changed(".gitignore", "added one line");
        }
    }
    if gitattributes_changed {
        let note = "sent state files to the merge driver";
        let before = &planned.gitattributes_before;
        push_file(&mut summary, ".gitattributes", before, note);
    }
    if driver_set {
        summary.push_changed(
            "git config of this clone",
            "set the merge driver for state files",
        );
    }
    if let Some(existed) = dictionary_change {
        if existed {
            summary.push_changed(
                ".provenance/state/dictionary.json",
                "updated the dictionary reference",
            );
        } else {
            summary.push_new(
                ".provenance/state/dictionary.json",
                "added the dictionary reference",
            );
        }
    }
    Some(summary)
}

/// Lists each hook file that the plan changes.
fn push_hooks(summary: &mut InitSummary, hooks: &crate::hooks::HookPlan) {
    for file in &hooks.files {
        let note = match file.status {
            crate::hooks::HookStatus::Unchanged => continue,
            crate::hooks::HookStatus::Added => "added the session start hook",
            crate::hooks::HookStatus::Updated => "updated the session start hook",
        };
        let note = file
            .harness
            .next_step()
            .map_or_else(|| note.to_owned(), |step| format!("{note}; {step}"));
        let path = file.harness.path();
        if file.is_new() {
            summary.push_new(path, note);
        } else {
            summary.push_changed(path, note);
        }
    }
}

/// Lists `path` as new when it did not exist before init, else as changed.
fn push_file(summary: &mut InitSummary, path: &str, before: &FileSnapshot, note: &str) {
    if before.bytes().is_none() {
        summary.push_new(path, note);
    } else {
        summary.push_changed(path, note);
    }
}

pub(super) fn scope_path_prefix(
    path: &Utf8Path,
    scope: &str,
) -> anyhow::Result<Option<Utf8PathBuf>> {
    let layout = ProvenanceLayout::new(path.to_path_buf());
    let Some(manifest) = read_manifest(&layout)? else {
        return Ok(None);
    };
    let scope_id = ScopeId::new(scope)?;
    Ok(manifest
        .scopes
        .iter()
        .find(|item| item.id == scope_id)
        .map(|item| item.path_prefix.as_path().to_path_buf()))
}

fn read_manifest(layout: &ProvenanceLayout) -> anyhow::Result<Option<Manifest>> {
    let snapshot = FileSnapshot::read(layout.manifest_path().as_std_path())?;
    snapshot
        .bytes()
        .map(|bytes| parse_manifest(&layout.manifest_path(), bytes))
        .transpose()
}

mod apply;

#[cfg(test)]
mod lock_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[provenance_macros::verifies("rule_init_apply_rolls_back_owned_changes", examples)]
    fn apply_failure_rolls_back_every_owned_init_change() {
        let directory = tempfile::tempdir().unwrap();
        let repo = Utf8PathBuf::from_path_buf(directory.path().join("repo")).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        let plan = prepare_init(
            &repo,
            InitOptions {
                scope: Some("default".to_owned()),
                path_prefix: Some(Utf8PathBuf::from(".")),
                disposition_actor_ids: Vec::new(),
                clear_disposition_actors: false,
                ste_pdf: None,
                invocation_channel: provenance_porcelain::init::InvocationChannel::Native,
                package_manager: None,
                skills: crate::skills::TEST_SKILLS,
            },
        )
        .unwrap();
        // The probe removes the temporary file of the AGENTS.md write before
        // its rename, so init fails after it wrote the skill files.
        let probe_repo = repo.clone();
        crate::test_probes::arm("project_file_compared", move || {
            lock_tests::remove_temporary_files(&probe_repo, "AGENTS.md");
        });

        let error = plan.apply().unwrap_err();
        crate::test_probes::disarm("project_file_compared");

        assert!(
            format!("{error:#}").starts_with(&format!(
                "failed to replace {}: ",
                repo.join("AGENTS.md").as_std_path().display()
            )),
            "{error:#}"
        );
        for path in [
            ".provenance",
            ".agents",
            ".claude",
            ".codex",
            "AGENTS.md",
            ".gitignore",
            ".gitattributes",
        ] {
            assert!(!repo.join(path).exists(), "{path} survived rollback");
        }
    }
}
