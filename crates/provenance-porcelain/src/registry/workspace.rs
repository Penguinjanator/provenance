//! Declarations of the commands that install skills and hooks and render reports.

use super::{json_format, Declaration, Field, Fields};
use crate::hooks::HooksInstallInput;
use crate::report::{ReportBuildInput, ReportRenderInput};
use crate::skills::{SkillsInstallInput, SkillsListInput, SkillsShowInput};

/// One workspace command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceCommand {
    SkillsList,
    SkillsShow,
    SkillsInstall,
    HooksInstall,
    ReportRender,
    ReportBuild,
}

macro_rules! schema_fn {
    ($name:ident, $input:ty) => {
        fn $name() -> serde_json::Value {
            serde_json::to_value(schemars::schema_for!($input)).expect("schema is JSON")
        }
    };
}

schema_fn!(skills_list_schema, SkillsListInput);
schema_fn!(skills_show_schema, SkillsShowInput);
schema_fn!(skills_install_schema, SkillsInstallInput);
schema_fn!(hooks_install_schema, HooksInstallInput);
schema_fn!(report_render_schema, ReportRenderInput);
schema_fn!(report_build_schema, ReportBuildInput);

const JSON_FORMAT: Field = json_format(Some("json"));

const SKILLS_LIST_FIELDS: &[Field] = &[JSON_FORMAT];

const SKILLS_SHOW_FIELDS: &[Field] = &[Field::text("name").required()];

const SKILLS_INSTALL_FIELDS: &[Field] = &[
    Field::switch("global"),
    Field::switch("copy"),
    Field::switch("force"),
    JSON_FORMAT,
];

const HOOKS_INSTALL_FIELDS: &[Field] = &[JSON_FORMAT];

const REPORT_RENDER_FIELDS: &[Field] = &[
    Field::text("input")
        .required()
        .doc("Report envelope JSON (schema version 1)"),
    Field::text("format")
        .values(&["json", "markdown"])
        .default("markdown"),
    Field::text("output").doc("Write the result to this file instead of standard output"),
];

const REPORT_BUILD_FIELDS: &[Field] = &[
    Field::text("base")
        .required()
        .doc("Older endpoint of the comparison range"),
    Field::text("head")
        .required()
        .doc("Newer endpoint of the comparison range"),
    Field::text("repository")
        .required()
        .doc("Repository identity in `owner/name` form for report links"),
    Field::text("path").doc(
        "Scan this path instead of the repository root; a partial scan is recorded as incomplete",
    ),
    Field::text("output").doc("Write the envelope JSON to this file instead of standard output"),
    JSON_FORMAT,
];

pub(super) const fn declaration(command: WorkspaceCommand) -> Declaration {
    match command {
        WorkspaceCommand::SkillsList => Declaration::named(
            "skills list",
            "List the bundled agent skills.",
            Fields::new(SKILLS_LIST_FIELDS, skills_list_schema),
        ),
        WorkspaceCommand::SkillsShow => Declaration::named(
            "skills show",
            "Show the text of one bundled agent skill.",
            Fields::new(SKILLS_SHOW_FIELDS, skills_show_schema).target(&["name"]),
        ),
        WorkspaceCommand::SkillsInstall => Declaration::named(
            "skills install",
            "Install the bundled agent skills.",
            Fields::new(SKILLS_INSTALL_FIELDS, skills_install_schema),
        ),
        WorkspaceCommand::HooksInstall => Declaration::named(
            "hooks install",
            "Install the session start hooks that give the Provenance guidance to each new \
             Claude Code and Codex session.",
            Fields::new(HOOKS_INSTALL_FIELDS, hooks_install_schema),
        ),
        WorkspaceCommand::ReportRender => Declaration::named(
            "report render",
            "Render the deterministic pull request report from a report envelope.",
            Fields::new(REPORT_RENDER_FIELDS, report_render_schema),
        ),
        WorkspaceCommand::ReportBuild => Declaration::named(
            "report build",
            "Build a report envelope from a real repository at a named base and head.",
            Fields::new(REPORT_BUILD_FIELDS, report_build_schema),
        )
        .bound(),
    }
}
