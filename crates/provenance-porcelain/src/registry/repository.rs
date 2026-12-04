//! Declarations of the commands that set up, export, import, merge, and check
//! repository files.

use super::{json_format, Binding, Declaration, Field, Fields, Grammar, Input, Relation};
use crate::cargo_init::CargoInitInput;
use crate::dictionary::{DictionaryImportInput, DictionaryStatusInput};
use crate::export::ExportInput;
use crate::import::ImportInput;
use crate::init::InitInput;
use crate::merge_jsonl::MergeJsonlInput;
use crate::pull::PullInput;
use crate::schema::SchemaShowInput;
use crate::validate::ValidateInput;

/// One repository command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RepositoryCommand {
    Init,
    CargoInit,
    Materialize,
    Export,
    Import,
    Pull,
    MergeJsonl,
    Validate,
    SchemaShow,
    DictionaryImport,
    DictionaryStatus,
}

macro_rules! schema_fn {
    ($name:ident, $input:ty) => {
        fn $name() -> serde_json::Value {
            serde_json::to_value(schemars::schema_for!($input)).expect("schema is JSON")
        }
    };
}

schema_fn!(init_schema, InitInput);
schema_fn!(cargo_init_schema, CargoInitInput);
schema_fn!(export_schema, ExportInput);
schema_fn!(import_schema, ImportInput);
schema_fn!(merge_jsonl_schema, MergeJsonlInput);
schema_fn!(pull_schema, PullInput);
schema_fn!(validate_schema, ValidateInput);
schema_fn!(schema_show_schema, SchemaShowInput);
schema_fn!(dictionary_import_schema, DictionaryImportInput);
schema_fn!(dictionary_status_schema, DictionaryStatusInput);

const STE_PDF_HELP: &str =
    "Import this local Issue 9 dictionary PDF instead of downloading the official asset";

const ARTIFACTS: &[&str] = &[
    "contribution",
    "synthesis-packet",
    "proposal",
    "assertion",
    "disposition",
];

const JSON_FORMAT: Field = json_format(Some("json"));

const INIT_FIELDS: &[Field] = &[
    Field::text("path").default("."),
    Field::text("scope"),
    Field::text("path_prefix"),
    Field::repeated("disposition_actor_id").doc(
        "ID of a person who can make a review decision. The command writes an entry with the \
         identity type human. Repeat for each person. A given value replaces the list; on re-init, \
         omission keeps the list",
    ),
    Field::switch("clear_disposition_actors")
        .doc("Empty the repository-local disposition actor allowlist"),
    Field::text("ste_pdf").doc(STE_PDF_HELP),
    Field::text("invocation_channel")
        .values(&["native", "typescript"])
        .default("native")
        .internal(),
    Field::text("package_manager")
        .values(&["npm", "pnpm", "yarn", "bun", "deno", "nub"])
        .internal(),
];

const CARGO_INIT_FIELDS: &[Field] = &[
    Field::text("package"),
    Field::text("ste_pdf").doc(STE_PDF_HELP),
];

const EXPORT_FIELDS: &[Field] = &[
    Field::text("format")
        .values(&["json", "jsonl", "markdown", "table", "toon"])
        .default("json"),
    Field::text("output"),
];

const IMPORT_FIELDS: &[Field] = &[
    Field::text("input")
        .required()
        .doc("The scope export file to import: the JSON document that export writes."),
    Field::switch("dry_run").doc("Run each check of the import and write nothing."),
];

const PULL_FIELDS: &[Field] = &[Field::text("project").required().doc(
    "The project address, such as https://<host>/projects/<project>. An http address is taken \
     only for a loopback host. The project key is read from the PROVENANCE_KEY environment \
     variable.",
)];

const MERGE_JSONL_FIELDS: &[Field] = &[
    Field::text("base").required(),
    Field::text("ours").required(),
    Field::text("theirs").required(),
    Field::text("output"),
    Field::text("path").doc(
        "Repository path the merged result belongs at. Git merge drivers get three temporary \
         files, so this is how the merge learns which record type the file holds and which \
         write-time checks to re-apply",
    ),
    JSON_FORMAT,
];

const VALIDATE_FIELDS: &[Field] = &[
    Field::text("artifact").values(ARTIFACTS).required(),
    Field::text("input").required(),
    JSON_FORMAT,
];

const SCHEMA_SHOW_FIELDS: &[Field] = &[
    Field::text("artifact").values(ARTIFACTS).required(),
    JSON_FORMAT,
];

const DICTIONARY_IMPORT_FIELDS: &[Field] = &[Field::text("pdf")
    .required()
    .doc("Path to the local official Issue 9 PDF file")];

const DICTIONARY_STATUS_FIELDS: &[Field] = &[JSON_FORMAT];

/// The declaration of one repository command. Programs run `__cargo-init` and
/// `merge-jsonl`, so they are internal.
#[provenance_macros::rule("rule_cli_help_hides_program_commands")]
pub(super) const fn declaration(command: RepositoryCommand) -> Declaration {
    match command {
        RepositoryCommand::Init => Declaration::named(
            "init",
            "Set up Provenance in a repository and install the agent skills.",
            Fields::new(INIT_FIELDS, init_schema).relations(&[
                Relation::Requires("path_prefix", "scope"),
                Relation::Conflicts("clear_disposition_actors", "disposition_actor_id"),
            ]),
        ),
        RepositoryCommand::CargoInit => Declaration::named(
            "__cargo-init",
            "",
            Fields::new(CARGO_INIT_FIELDS, cargo_init_schema),
        )
        .internal(),
        RepositoryCommand::Materialize => Declaration {
            name: "materialize",
            description: "Build the local query cache again from the graph files of the \
                          repository.",
            grammar: Grammar::Name,
            input: Input::None,
            internal: false,
            bound: Binding::Scope,
        },
        RepositoryCommand::Export => Declaration::named(
            "export",
            "Write the records of one scope as a scope export file.",
            Fields::new(EXPORT_FIELDS, export_schema),
        )
        .bound(),
        RepositoryCommand::Import => Declaration::named(
            "import",
            "Replace the records of one scope with a scope export file and delete each \
             record that is not in the file.",
            Fields::new(IMPORT_FIELDS, import_schema),
        )
        .bound(),
        RepositoryCommand::Pull => Declaration::named(
            "pull",
            "Copy the graph of a hosted project into this repository. Reads work on the copy, and \
             each write to it is refused.",
            Fields::new(PULL_FIELDS, pull_schema),
        )
        .bound_repository(),
        // Git runs merge-jsonl as a merge driver.
        RepositoryCommand::MergeJsonl => Declaration::named(
            "merge-jsonl",
            "",
            Fields::new(MERGE_JSONL_FIELDS, merge_jsonl_schema).target(&["base", "ours", "theirs"]),
        )
        .internal(),
        RepositoryCommand::Validate => Declaration::named(
            "validate",
            "Check one artifact file against its schema and its record checks.",
            Fields::new(VALIDATE_FIELDS, validate_schema).target(&["artifact"]),
        ),
        RepositoryCommand::SchemaShow => Declaration::named(
            "schema show",
            "Show the JSON Schema of one artifact type.",
            Fields::new(SCHEMA_SHOW_FIELDS, schema_show_schema).target(&["artifact"]),
        ),
        RepositoryCommand::DictionaryImport => Declaration::named(
            "dictionary import",
            "Import the ASD-STE100 Issue 9 dictionary from one local PDF file.",
            Fields::new(DICTIONARY_IMPORT_FIELDS, dictionary_import_schema),
        )
        .bound(),
        RepositoryCommand::DictionaryStatus => Declaration::named(
            "dictionary status",
            "Report the committed dictionary reference and the analyzer it selects.",
            Fields::new(DICTIONARY_STATUS_FIELDS, dictionary_status_schema),
        )
        .bound_repository(),
    }
}
