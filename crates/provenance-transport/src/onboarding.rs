use anyhow::Context;
use provenance_macros::rule;
use provenance_porcelain::init::{InvocationChannel, PackageManager};
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag};

const HEADING: &str = "## Provenance";
const INSTRUCTIONS: &str = r#"## Provenance

Requirements live in a Provenance graph. Plan changes with the graph and update
it in the same change.

- Use the `provenance-grounded-writing` skill before you write or change a
  Requirement or Rule statement.
- A Requirement or Rule description says how the product behaves, in the present
  tense: its states, what changes them, what the person sees, and an example
  only when it shows a case that the other sentences do not. History goes on the
  record's thread. Unknowns go in a Question.
- Before a graph write, run
  `{command} check --statement "<statement>" --format json`. A clean report covers only the
  ASD-STE100 Issue 9 checks that Provenance implements. It does not prove full
  conformance.
- Run `{command} --version` before the first graph write of a session. If the
  command fails, or the binary is older than this guidance, update the binary
  before you write records. An old binary can accept different flags and refuse
  work that the current CLI allows. Do not change the graph to suit an old binary.
  To update the native binary, run `cargo install provenance-cli --force`. In a
  TypeScript project, update the `@quality-sh/provenance` development dependency
  with the package manager.{skill_command_note}
- Plan: `{command} prime`
- New obligation: `{command} rule_<slug> create --type rule --scope {selected_scope} --requirement-id <req> --statement "<testable clause>"`
- Connect the production code of a Rule to the Rule with a comment directly above
  the function, in each language: `// @provenance rule: <rule_id>`, or
  `# @provenance rule: <rule_id>` in Python. The comment adds no package to the
  application. A comment does not move with its function, so keep the two together.
- Connect a test to a Rule with `@provenance verification: <method>` above its
  `@provenance rule: <rule_id>` line. A test can also use a helper from a development
  dependency: `verifies("<rule_id>", "<method>")` from `@quality-sh/provenance/rules`
  in TypeScript, or `#[verifies("<rule_id>", <method>)]` from `provenance-macros` under
  `[dev-dependencies]` in Rust. The method is exhaustion, property, examples,
  conformance, construction, or proof. For `construction`, put the comment directly
  above the type, not above a test; `#[verifies]` on a type needs `provenance-macros`
  under `[dependencies]`.
- In Rust, `#[rule("<rule_id>")]` from `provenance-macros` is an option for production
  code. It puts `provenance-macros` under `[dependencies]`. That crate is a procedural
  macro: it runs at compile time and adds nothing to the binary.
- Change a Requirement, Rule, or Resolution with a guarded record update.
  A native create command opens its review submission. A content change opens a
  review submission, unless a reviewer accepted that content.
  Git supplies record history and change evidence. Proposal, Disposition, Withdrawal,
  and Discussion records hold review state.
- When a session starts to write records, start or reuse the review host:
  `{command} review --repo . --repository-id local --scope {selected_scope} --detach --no-open`.
  One host serves the repository and scope for all sessions. It keeps running after
  the command returns, and later sessions reuse it, so leave it running. Give the
  person the `review_url` it prints, as plain text in chat. The page follows records
  as they land. A link works once and expires after 24 hours. Run the command
  again for a new link.
- After you create or change a record, run
  `{command} <record-id> --scope {selected_scope} --review-link --format json` and give the
  person `review_url` as plain text in chat, whether or not `opened` is true. In an app
  that shows web pages, such as Claude Desktop or the Codex app, you can also run
  `{command} <record-id> --scope {selected_scope} --review-link --no-open --format json` and
  open `review_url` in the app. Opening the page is extra. Always give the link in chat
  too. Never give the person a record ID.
- The page is served on the machine that runs the host. If that is not the person's
  machine, say so, and give the person this command to run on their own machine:
  `{command} review --repo . --repository-id local --scope {selected_scope} --detach`.
  It opens the page in their browser.
- Before you hand off, read a Requirement and every record under it in order, as a
  builder would: `{command} api requirements/<requirement-id>/document --scope {selected_scope} --format json`.
- Before you update a record, read it with
  `{command} <record-id> --scope {selected_scope} --format json` and give its `edit.etag`
  unchanged to `--if-match`, for example
  `{command} <requirement-id> update --scope {selected_scope} --if-match <etag> --description <text>`.
  On MCP, read the record with `get` and give its `edit.etag` unchanged to `change` as
  `if_match`.
- Read the decision and review feedback with `{command} <record-id> --scope {selected_scope} --view review`.
  Copy `review.edit.etag` unchanged to `--if-match` on the next guarded update.
  If feedback is truncated, use the continuation commands in the review view.
- Receive saved changes while you work with
  `{command} <requirement-id> --scope {selected_scope} --view review --follow --format json`.
  The command needs a running review host. It returns current state, not a delivery journal.
  A reset or disconnect means notification continuity is unknown.
- In Claude Code, run the follow command with the Monitor tool and `timeout_ms`
  1800000. A watch ends at its deadline. Start the same command again after the
  deadline notice, after a `disconnected` line, and when the session resumes.
  The first line of each start is the full document.
- In Codex, register the thread with
  `{command} <requirement-id> --scope {selected_scope} --view review --notify codex --format json`.
  The host must run outside the sandbox. It queues the full document into the
  thread, then each saved change. Codex accepted a message when it is in the
  thread queue. An idle session reads it at its next turn. To stop, run the same
  command with `--notify off`.
- A change of a Rule or a Requirement to active or archived opens a status
  request. The status changes when a reviewer on the reviewer list accepts it with
  `{command} api <rules|requirements>/<id>/submissions/<proposal_id>/decide --scope {selected_scope} --method post --input -`.
  The result of the request names the request and this call.
- A guarded update after a rejection opens a new submission unless a reviewer
  accepted that content. Revise or withdraw a rejected candidate that no later
  submission replaced. To end a pending review without a replacement, withdraw it.
- A Question or Topic update needs the current etag. Read it with
  `{command} <question_id> --scope {selected_scope} --format json` or
  `{command} <topic_id> --scope {selected_scope} --format json` and pass
  `edit.etag` unchanged as `--if-match`.
- To drop a Question or Topic, archive it with its commit evidence. Archiving a
  Topic also archives its Questions. Discussion history stays readable:
  `printf '%s' '{"status":"archived","archived_in_commit":{"commit":"<full_commit_sha>"}}' | {command} api questions/<question_id> --method patch --header "If-Match: <etag>" --input - --scope {selected_scope} --format json`
  `printf '%s' '{"status":"archived","archived_in_commit":{"commit":"<full_commit_sha>"}}' | {command} api topics/<topic_id> --method patch --header "If-Match: <etag>" --input - --scope {selected_scope} --format json`
- Merge a pull request that archives records with a merge commit. A squash or
  rebase merge drops the commit that the archive names.
- Write graph state only through the Provenance CLI or SDK. Do not edit
  `.provenance/state` by hand, with one exception: when a read or `check`
  refuses review rows, do the repair step that the refusal gives, then commit.
- Pre-commit: `{command} check --quiet`. It checks the graph, the statements, and
  the Rule bindings. Commit graph updates with the code.
- ASD owns ASD-STE100. STEMG maintains it. Use the official Issue 9 request page:
  https://www.asd-ste100.org/STE_downloads.html#article02-2l. Provenance names
  only its implemented checks and makes no compliance or endorsement claim."#;

/// The bin file of the project package, relative to the directory that
/// contains `node_modules`. It is a macro so that `concat!` can make each
/// command a `&'static str`.
macro_rules! package_bin {
    () => {
        "node_modules/@quality-sh/provenance/bin/provenance.mjs"
    };
}

/// The command that runs a native Provenance binary from PATH.
pub const NATIVE_COMMAND: &str = "provenance";

pub struct Invocation(&'static str);

impl Invocation {
    /// The command that runs Provenance in the initialized project.
    pub const fn command(&self) -> &'static str {
        self.0
    }

    /// Tells the agent how to run a command from a skill or from the output of
    /// a command in a TypeScript project, because that text shows the native
    /// command.
    fn skill_command_note(&self) -> String {
        if self.0 == NATIVE_COMMAND {
            return String::new();
        }
        format!(
            "\n- The installed skills and the output of each command show commands as\n  `{NATIVE_COMMAND} …`. In this project, run them as `{} …`\n  from the directory that contains `node_modules`.",
            self.0
        )
    }

    pub(super) fn from_cli(
        channel: InvocationChannel,
        package_manager: Option<PackageManager>,
    ) -> anyhow::Result<Self> {
        match (channel, package_manager) {
            (InvocationChannel::Native, None) => Ok(Self(NATIVE_COMMAND)),
            (InvocationChannel::Native, Some(_)) => {
                anyhow::bail!("--package-manager requires the TypeScript invocation channel")
            }
            (InvocationChannel::Typescript, None) => {
                anyhow::bail!("TypeScript initialization requires --package-manager")
            }
            // Each command names a file in the project, or asks the package
            // manager for a binary of the project only. The npm, Bun and Nub
            // commands name the bin file of the package by its path, so these
            // commands cannot download a package, use a cache or use PATH. When
            // the package is missing, runs showed that the npm, pnpm, Yarn and
            // Bun commands fail and do not run a `provenance` executable from
            // PATH. The Deno and Nub commands did not run.
            // `npx --no` can run a cached package of the same name and `bunx
            // --no-install` can run a PATH executable, so this code uses neither.
            (InvocationChannel::Typescript, Some(manager)) => Ok(Self(match manager {
                PackageManager::Npm => concat!("node ", package_bin!()),
                PackageManager::Pnpm => "pnpm exec ./node_modules/.bin/provenance",
                PackageManager::Yarn => "yarn run -B provenance",
                PackageManager::Bun => concat!("bun ", package_bin!()),
                PackageManager::Deno => {
                    "deno task --node-modules-dir=manual --eval \"./node_modules/.bin/provenance\""
                }
                PackageManager::Nub => concat!("nub ", package_bin!()),
            })),
        }
    }
}

/// Reports whether the exact Provenance heading already owns a section, so a
/// summary can tell an added section from an updated one.
pub fn owns_section(existing: &str) -> bool {
    section_headings(existing)
        .iter()
        .any(|offset| line_at(existing, *offset) == HEADING)
}

/// Selects a declared scope before init plans any project writes.
pub fn guidance_scope(
    path: &camino::Utf8Path,
    explicit: Option<&str>,
    manifest: &provenance_core::Manifest,
) -> anyhow::Result<String> {
    if let Some(scope) = explicit {
        return Ok(scope.to_owned());
    }
    if let [only] = manifest.scopes.as_slice() {
        return Ok(only.id.as_str().to_owned());
    }
    let agents = crate::atomic_file::FileSnapshot::read(path.join("AGENTS.md").as_std_path())?;
    let text = std::str::from_utf8(agents.bytes().unwrap_or_default())
        .context("AGENTS.md is not valid UTF-8")?;
    let headings = section_headings(text);
    if let Some(index) = headings
        .iter()
        .position(|offset| line_at(text, *offset) == HEADING)
    {
        let end = headings.get(index + 1).copied().unwrap_or(text.len());
        let section = &text[headings[index]..end];
        if let Some(scope) = section
            .split("--scope ")
            .nth(1)
            .and_then(|tail| tail.split_whitespace().next())
        {
            if manifest.scopes.iter().any(|item| item.id.as_str() == scope) {
                return Ok(scope.to_owned());
            }
        }
    }
    if manifest
        .scopes
        .iter()
        .any(|item| item.id.as_str() == "default")
    {
        return Ok("default".to_owned());
    }
    let scopes = manifest
        .scopes
        .iter()
        .map(|item| item.id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    anyhow::bail!("cannot select an init scope; declared scopes: {scopes}; run init again with --scope <scope>")
}

/// Projects only the instruction section owned by the exact Provenance heading.
#[rule("rule_init_owns_agents_provenance_section")]
pub fn project(existing: &[u8], invocation: &Invocation, scope: &str) -> anyhow::Result<Vec<u8>> {
    let existing = std::str::from_utf8(existing).context("AGENTS.md is not valid UTF-8")?;
    let instructions = instructions(invocation, scope);
    Ok(update_agents(existing, &instructions).into_bytes())
}

/// Writes channel-local commands and the required statement-authoring safeguards.
#[rule("rule_init_typescript_local_command")]
#[rule("rule_init_native_command")]
#[rule("rule_init_grounded_writing_guidance")]
#[rule("rule_init_statement_preflight_guidance")]
#[rule("rule_init_statement_claim_limit")]
#[rule("rule_init_canonical_write_path")]
#[rule("rule_init_review_row_hand_repair")]
#[rule("rule_init_guidance_selected_scope")]
#[rule("rule_init_review_host_guidance")]
#[rule("rule_init_description_guidance")]
#[rule("rule_init_guidance_background_review_host")]
#[rule("rule_init_follow_monitor_guidance")]
#[rule("rule_init_production_binding_comment")]
#[rule("rule_onboarding_runs_prime_without_ignored_flags")]
fn instructions(invocation: &Invocation, scope: &str) -> String {
    INSTRUCTIONS
        .replace("{skill_command_note}", &invocation.skill_command_note())
        .replace("{command}", invocation.0)
        .replace("{selected_scope}", scope)
}

fn update_agents(existing: &str, instructions: &str) -> String {
    let headings = section_headings(existing);
    let Some(index) = headings
        .iter()
        .position(|offset| line_at(existing, *offset) == HEADING)
    else {
        return append_instructions(existing, instructions);
    };
    let start = headings[index];
    let end = headings.get(index + 1).copied().unwrap_or(existing.len());

    let mut updated = String::with_capacity(existing.len() + instructions.len());
    updated.push_str(&existing[..start]);
    updated.push_str(instructions);
    if end == existing.len() {
        updated.push('\n');
    } else {
        updated.push_str("\n\n");
        updated.push_str(&existing[end..]);
    }
    updated
}

fn section_headings(text: &str) -> Vec<usize> {
    Parser::new(text)
        .into_offset_iter()
        .filter_map(|(event, range)| match event {
            Event::Start(Tag::Heading {
                level: HeadingLevel::H1 | HeadingLevel::H2,
                ..
            }) if range.start == 0 || text.as_bytes()[range.start - 1] == b'\n' => {
                Some(range.start)
            }
            _ => None,
        })
        .collect()
}

fn append_instructions(existing: &str, instructions: &str) -> String {
    let mut updated = String::with_capacity(existing.len() + instructions.len() + 2);
    updated.push_str(existing);
    if !existing.is_empty() {
        if !existing.ends_with('\n') {
            updated.push('\n');
        }
        if !updated.ends_with("\n\n") {
            updated.push('\n');
        }
    }
    updated.push_str(instructions);
    updated.push('\n');
    updated
}

fn line_at(text: &str, start: usize) -> &str {
    text[start..]
        .split_once('\n')
        .map_or(&text[start..], |(line, _)| line)
        .trim_end_matches('\r')
}
