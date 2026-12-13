# Agent Instructions

This project uses **bd** (beads) for issue tracking. Run `bd onboard` to get started.

## Bootstrap

Generated files must never enter source control. Before a native workspace Cargo
build, install the generator dependencies with `npm ci --prefix tools/operation-codegen`
and run `node tools/operation-codegen/ensure-generated.mjs`. Remote Cargo checks
and SDK build and test commands prepare generated source automatically. See
`tools/operation-codegen/README.md` for the build and package flow.

Before Cargo package or publish commands, run `node tools/skills/prepare.mjs`.
The root `skills/<name>/SKILL.md` files are the bundled skill sources. Crate-local
copies are generated package content. The shared generation command also prepares
these copies. See `tools/skills/README.md`.

## Cargo checks on maintainer hosts

On configured maintainer hosts, plain `cargo build`, `cargo check`, `cargo clippy`, `cargo test`, and `cargo package` run in GitHub Actions. The command returns the CI result and pushes a public snapshot branch. Stage new files before a check, and keep secrets out of tracked files. Use `PROVENANCE_CI_LOCAL=1 cargo ...` for native Cargo or `PROVENANCE_CI_ARTIFACT=1 cargo build` to receive a dev CLI binary. Public clones do not enable the shim automatically.

The shim gives exit code 0 when the check passes, 1 when the check fails or the run is cancelled, 2 when it refuses the command or an error stops it, and 3 when the shim cannot read the result. On exit code 3, the shim prints the reason. When a run started, read the result with the `gh run view` command that the shim prints, or give the same cargo command again to watch the same run. When no run appeared after the push, the same cargo command looks for a run on the same branch and does not push again. The shim deletes its snapshot branch when the run completes, and a later call deletes a branch that an interrupted call left. The file header of `scripts/agent-bin/cargo` gives the limits and the branch rules.

A plain `cargo test` of `provenance-store` or `provenance-transport` alone needs `--features host`, because the engine builds only with that feature.

A plain `cargo test` of `provenance-mcp` alone needs `--features test-fixture`, because without that feature most of its integration tests compile to nothing, so a run that selects one of them passes with 0 tests.

## Code standards

Browser UI tests do not belong in this repository. Keep Rust host, authorization,
asset, and API tests, and non-UI session tests here. `provenance-web` owns
Storybook component tests and its one small browser smoke test of built assets.
Do not add a browser suite here or move a broad suite into `provenance-web`.

**No Rust file in this repo may exceed 500 lines.** Unreadable code is not accepted.

- New files must be designed under the limit from the start; split by responsibility, not by line count.
- Never push an existing file over the limit. If your change would, extract a module first.
- When you touch a file already over the limit, leave it smaller than you found it where practical.
- Tests count too: split large test files by the behavior they pin.

Before designing or restructuring modules, use the codebase-design and domain-modeling skills.

Each workspace crate can depend directly only on the crates that `.config/crate-dependencies.json` allows, and the `crate_dependencies` test in `provenance-cli` fails on a new edge until you change that file; do not allow an edge that its `forbidden` list names.

## No versioning before 1.0

Before Provenance 1.0, nothing is versioned. Do not add a schema version, a version
field or marker, a version number in a name (`v1`, `v2`, `V1`), a compatibility shim,
a reader for an older format, or a migration on write. Do not bump an existing version
field. Change a format in place; existing repositories are initialised again, not
migrated. A review rejects a change that adds any of these. Bead provenance-u9mg
removes the versioning that is already in the code.
Exception: the managed skill stamp compares package release numbers to prevent downgrades.

## Technical writing

Use ASD-STE100 Simplified Technical English, Issue 9, for technical prose in
this repository. This rule applies especially to Requirement, Rule, Resolution,
and Source records, and to documentation, code comments, bead text, pull
requests, commit messages, and agent handoffs.

- Treat ASD-STE100 Issue 9 as the authority. Do not invent a substitute writing
  standard or add project-specific language rules in its name.
- Use descriptive writing for Requirement and Rule statements unless the text
  is an instruction that requires procedural writing.
- Run the shared Provenance statement checker before writing Requirement or Rule
  statements when that checker is available in the workflow.
- Do not claim full ASD-STE100 conformance from a clean automated report. The
  report covers only the standard rules that the checker currently implements.

## Research and review reports

Do not commit research reports, code-review reports, or session decision summaries
into repository files or PR diffs unless the user explicitly requests that location.
Publish retained reports as secret GitHub Gists by default. Link the exact Gist
revision from a Provenance Source and from the relevant Resolution input. Keep
accepted product and architecture obligations in the graph; a report does not
replace those records or approve all of its alternatives.

Keep task order, worker status, validation handoffs, and release prerequisites in
Beads. Put a concise change description and validation summary in the PR body.
When moving a report out of the repository, remove its file from the PR and update
all graph and bead references. Do not leave a broken repository-path citation.

## Pull requests

Opening a pull request is not the end of the work. Do not abandon the PR at open.

A `Behaviour` section that claims behaviour has not changed must cover these
surfaces:

- Which error or finding wins when an input has more than one fault.
- Exit codes.
- Diagnostic text and error text.
- Output order, warning order, and finding order.
- Write order and the state left after a failure.
- The public Rust API of each published crate.
- Wire names, route names, CLI names, and CLI help.

Before a large refactor, add focused characterization tests on the base commit.
Do not bind these tests to a Rule. See
`crates/provenance-transport/tests/porcelain_route_inventory.rs` and
`crates/provenance-store/src/state_store/tests/scope_ingestion_order.rs`.
Make an observed order a Rule only when a user or integration depends on it.

When a refactor replaces hand-written sequences with a loop over a table, list
each sequence in the PR body. State its order before and after the refactor.

- Stay with the PR and watch CI until every required check finishes. Use
  `gh pr checks <number> --watch` or read `gh pr view <number>` in a later turn.
- If a check fails, fix the branch and push to the same PR. Do not open a
  replacement PR or leave the failure for someone else.
- A PR is safe to sign off only when all required checks pass on the latest
  commit. Cite the passing run in your handoff.
- If you cannot watch CI to the end, say so in your handoff and mark the PR as
  not verified. Never report a PR as done while checks run or fail.

## Quick Reference

```bash
bd ready              # Find available work
bd show <id>          # View issue details
bd update <id> --claim  # Claim work atomically
bd close <id>         # Complete work
bd sync               # Sync with git
```

## Non-Interactive Shell Commands

**ALWAYS use non-interactive flags** with file operations to avoid hanging on confirmation prompts.

Shell commands like `cp`, `mv`, and `rm` may be aliased to include `-i` (interactive) mode on some systems, causing the agent to hang indefinitely waiting for y/n input.

**Use these forms instead:**
```bash
# Force overwrite without prompting
cp -f source dest           # NOT: cp source dest
mv -f source dest           # NOT: mv source dest
rm -f file                  # NOT: rm file

# For recursive operations
rm -rf directory            # NOT: rm -r directory
cp -rf source dest          # NOT: cp -r source dest
```

**Other commands that may prompt:**
- `scp` - use `-o BatchMode=yes` for non-interactive
- `ssh` - use `-o BatchMode=yes` to fail instead of prompting
- `apt-get` - use `-y` flag
- `brew` - use `HOMEBREW_NO_AUTO_UPDATE=1` env var

## Tests are part of the spec

A test that is bound to a Rule approves that behaviour for release. Use the
bindings and evidence methods that the Rules section defines. An implementation-aid
test is allowed, but it has no Rule binding and states its reason. Each code review
lists the behaviours that the change asks the reviewer to approve. It also flags a
test that has no Rule or has the wrong Rule, uses a private surface, reaches an
otherwise unreachable state, checks non-source content, checks a type guarantee, or
duplicates a mock, fake, or fixture. It flags a weak or overly broad assertion, a
test-only production hook, setup that bypasses the public surface, a redundant test,
the wrong verification method, or a platform gap. The `code-review` skill performs
this work in its Tests axis.

## Rules

A Rule is an identified atomic behavioural obligation that refines a Requirement and may
also be produced by a Resolution. It may exist before any implementation or verification.
`#[rule("rule_id")]` binds the primary production implementation to that Rule; it does
not define the Rule. For now, at most one function or type may be the primary
implementation for an id.

`#[verifies("rule_id", method)]` binds evidence to the Rule, with one method word:

- `exhaustion` — every input in a finite domain is tried
- `property` — generated inputs checked against a stated property
- `examples` — hand-picked cases
- `conformance` — an independent expression of the Rule checked against its primary
  implementation
- `construction` — a type or constraint makes violation impossible; the attribute goes on
  the type, never on a test
- `proof` — a machine-checked proof outside the test runner backs the rule; the marked
  site is the bridge pinning the implementation to the proved model

Both attributes come from `provenance-macros` (`use provenance_macros::rule;`,
`use provenance_macros::verifies;`). They expand to nothing and cost one argument check at
compile time; what they buy is a symbol the scanner finds and refactors carry along.

Unimplemented and Unverified are **absence**, derived and never stored.
`provenance check --bindings --scope default` reports them, along with bindings that
cite unknown Rule ids and a second primary implementation claiming one id. Verification
requires a known Rule, not an implementation binding. Adding `--strict` makes any
bindings finding a non-zero exit; how strictly CI runs the check is a per-repo dial, not
a property of a Rule.

The Rule record's `--source-document` and `--source-section` fields cite source
material. They do not count as an implementation binding; code bindings come from
scanner-recognized attributes, helpers, decorators, or comments. They are citations, not
a planned home for the code: do not write an intended file path or symbol into them. A
Rule record holds no planned code location.

A Requirement alone is enough to anchor a Rule. `--resolution-id` is optional and belongs
only on a Rule that a Resolution really produced. Run `provenance --version` before a
session; an obsolete installed binary can demand a Resolution producer and push you into
recording one that never existed.

Rules follow behavioural obligations, not code shape. Do not mint one Rule per function,
and do not split one obligation across five Rules because the match has five arms. Prose
intent lives in the Requirement, Rule, and any Resolution that produced it. A Rule with
no function or type behind it is unimplemented—an ordinary state, not a different graph
artifact. Never write a `#[verifies]` test that asserts nothing to clear a warning.

Keep four facts independent: Rule lifecycle, decision grounding, implementation binding,
and verification binding. Lifecycle says whether the Rule is draft, under review, active,
deprecated, or archived; it does not say that code or evidence exists. Source evidence, a
Requirement, a ratified Resolution, or explicit human ratification can ground the decision.
`provenance <rule_id> trace` reads the upstream graph chain. Implementation and
verification are separate code bindings, evaluated only by the canonical bindings check
described above.

`prime` explains the Provenance domain. `trace` reads the graph. Neither scans
code. An active Rule can precede its implementation; absence of a binding in a graph
view is not an implementation verdict. Never call a Rule invented, invalid, or unsupported
because no code implements it. This repository plans first, so a Rule can be unimplemented
until somebody writes the code. Where agent-authored behaviour has no source, Requirement,
ratified Resolution, or explicit human ratification behind it, leave the Rule `draft` or
`review`, keep the change a `proposed` proposal, or keep an open Question against it.

## Rule Doc Headers

The doc comment above a `#[rule("...")]` item is one short paragraph saying which
obligation the implementation realizes, followed only by constraints the code cannot
show for itself.
Amendment history, proof inventories, and cross-references belong in the rule's
graph record, not in the source header. `crates/provenance-cli/tests/cli_structure.rs`
enforces this mechanically: it caps how many `///` lines may sit above a
`#[rule]` attribute and fails on record-keeping phrases such as `Amended 20` and
`tracked in beads`.

<!-- BEGIN BEADS INTEGRATION -->
## Issue Tracking with bd (beads)

**IMPORTANT**: This project uses **bd (beads)** for ALL issue tracking. Do NOT use markdown TODOs, task lists, or other tracking methods.

### Why bd?

- Dependency-aware: Track blockers and relationships between issues
- Version-controlled: Built on Dolt with cell-level merge
- Agent-optimized: JSON output, ready work detection, discovered-from links
- Prevents duplicate tracking systems and confusion

### Quick Start

**Check for ready work:**

```bash
bd ready --json
```

**Create new issues:**

```bash
bd create "Issue title" --description="Detailed context" -t bug|feature|task -p 0-4 --json
bd create "Issue title" --description="What this issue is about" -p 1 --deps discovered-from:bd-123 --json
```

**Claim and update:**

```bash
bd update <id> --claim --json
bd update bd-42 --priority 1 --json
```

**Complete work:**

```bash
bd close bd-42 --reason "Completed" --json
```

### Issue Types

- `bug` - Something broken
- `feature` - New functionality
- `task` - Work item (tests, docs, refactoring)
- `epic` - Large feature with subtasks
- `chore` - Maintenance (dependencies, tooling)

### Priorities

- `0` - Critical (security, data loss, broken builds)
- `1` - High (major features, important bugs)
- `2` - Medium (default, nice-to-have)
- `3` - Low (polish, optimization)
- `4` - Backlog (future ideas)

### Workflow for AI Agents

1. **Check ready work**: `bd ready` shows unblocked issues
2. **Claim your task atomically**: `bd update <id> --claim`
3. **Work on it**: Implement, test, document
4. **Discover new work?** Create linked issue:
   - `bd create "Found bug" --description="Details about what was found" -p 1 --deps discovered-from:<parent-id>`
5. **Complete**: `bd close <id> --reason "Done"`

### Auto-Sync

bd automatically syncs with git:

- Exports to `.beads/issues.jsonl` after changes (5s debounce)
- Imports from JSONL when newer (e.g., after `git pull`)
- No manual export/import needed!

### Important Rules

- ✅ Use bd for ALL task tracking
- ✅ Always use `--json` flag for programmatic use
- ✅ Link discovered work with `discovered-from` dependencies
- ✅ Check `bd ready` before asking "what should I work on?"
- ❌ Do NOT create markdown TODO lists
- ❌ Do NOT use external issue trackers
- ❌ Do NOT duplicate tracking systems

For more details, see README.md and docs/QUICKSTART.md.

## Landing the Plane (Session Completion)

**When ending a work session**, you MUST complete ALL steps below. Work is NOT complete until `git push` succeeds.

**MANDATORY WORKFLOW:**

1. **File issues for remaining work** - Create issues for anything that needs follow-up
2. **Run quality gates** (if code changed) - Tests, linters, builds
3. **Update issue status** - Close finished work, update in-progress items
4. **PUSH TO REMOTE** - This is MANDATORY:
   ```bash
   git pull --rebase
   bd sync
   git push
   git status  # MUST show "up to date with origin"
   ```
5. **Clean up** - Clear stashes, prune remote branches
6. **Verify** - All changes committed AND pushed
7. **Hand off** - Provide context for next session

**CRITICAL RULES:**
- Work is NOT complete until `git push` succeeds
- NEVER stop before pushing - that leaves work stranded locally
- NEVER say "ready to push when you are" - YOU must push
- If push fails, resolve and retry until it succeeds

<!-- END BEADS INTEGRATION -->

## Dogfood Notes (dev builds only)

When you hit friction, confusion, a missing capability, or a bug in the
`provenance` CLI itself, file a note before working around it — one command,
local-only (notes append to `~/.provenance/dogfood/`; nothing leaves the
machine):

```sh
provenance dogfood note \
  --surface <subcommand|general> \
  --category friction|confusion|missing|bug|idea \
  --severity blocked|workaround|annoyance \
  --detail "what you tried and what happened" \
  "one-line summary"
```

`provenance dogfood report` aggregates the spool. The command exists only in
dev builds (`--features dogfood`); if your binary lacks it, mention the pain
point in your final message instead.

## Provenance

Requirements live in a Provenance graph. Plan changes with the graph and update
it in the same change.

- Use the `provenance-grounded-writing` skill before you write or change a
  Requirement or Rule statement.
- A Requirement or Rule description says how the product behaves, in the present
  tense: its states, what changes them, what the person sees, and an example
  only when it shows a case that the other sentences do not. History goes on the
  record's thread. Unknowns go in a Question.
- Before a graph write, run
  `provenance check --statement "<statement>" --format json`. A clean report covers only the
  ASD-STE100 Issue 9 checks that Provenance implements. It does not prove full
  conformance.
- Run `provenance --version` before the first graph write of a session. If the
  command fails, or the binary is older than this guidance, update the binary
  before you write records. An old binary can accept different flags and refuse
  work that the current CLI allows. Do not change the graph to suit an old binary.
  To update the native binary, run `cargo install provenance-cli --force`. In a
  TypeScript project, update the `@quality-sh/provenance` development dependency
  with the package manager.
- Plan: `provenance prime`
- New obligation: `provenance rule_<slug> create --type rule --scope default --requirement-id <req> --statement "<testable clause>"`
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
  `provenance review --repo . --repository-id local --scope default --detach --no-open`.
  One host serves the repository and scope for all sessions. It keeps running after
  the command returns, and later sessions reuse it, so leave it running. Give the
  person the `review_url` it prints, as plain text in chat. The page follows records
  as they land. A link works once and expires after 24 hours. Run the command
  again for a new link.
- After you create or change a record, run
  `provenance <record-id> --scope default --review-link --format json` and give the
  person `review_url` as plain text in chat, whether or not `opened` is true. In an app
  that shows web pages, such as Claude Desktop or the Codex app, you can also run
  `provenance <record-id> --scope default --review-link --no-open --format json` and
  open `review_url` in the app. Opening the page is extra. Always give the link in chat
  too. Never give the person a record ID.
- The page is served on the machine that runs the host. If that is not the person's
  machine, say so, and give the person this command to run on their own machine:
  `provenance review --repo . --repository-id local --scope default --detach`.
  It opens the page in their browser.
- Before you hand off, read a Requirement and every record under it in order, as a
  builder would: `provenance api requirements/<requirement-id>/document --scope default --format json`.
- Before you update a record, read it with
  `provenance <record-id> --scope default --format json` and give its `edit.etag`
  unchanged to `--if-match`, for example
  `provenance <requirement-id> update --scope default --if-match <etag> --description <text>`.
  On MCP, read the record with `get` and give its `edit.etag` unchanged to `change` as
  `if_match`.
- Read the decision and review feedback with `provenance <record-id> --scope default --view review`.
  Copy `review.edit.etag` unchanged to `--if-match` on the next guarded update.
  If feedback is truncated, use the continuation commands in the review view.
- Receive saved changes while you work with
  `provenance <requirement-id> --scope default --view review --follow --format json`.
  The command needs a running review host. It returns current state, not a delivery journal.
  A reset or disconnect means notification continuity is unknown.
- In Claude Code, run the follow command with the Monitor tool and `timeout_ms`
  1800000. A watch ends at its deadline. Start the same command again after the
  deadline notice, after a `disconnected` line, and when the session resumes.
  The first line of each start is the full document.
- In Codex, register the thread with
  `provenance <requirement-id> --scope default --view review --notify codex --format json`.
  The host must run outside the sandbox. It queues the full document into the
  thread, then each saved change. Codex accepted a message when it is in the
  thread queue. An idle session reads it at its next turn. To stop, run the same
  command with `--notify off`.
- A change of a Rule or a Requirement to active or archived opens a status
  request. The status changes when a reviewer on the reviewer list accepts it with
  `provenance api <rules|requirements>/<id>/submissions/<proposal_id>/decide --scope default --method post --input -`.
  The result of the request names the request and this call.
- A guarded update after a rejection opens a new submission unless a reviewer
  accepted that content. Revise or withdraw a rejected candidate that no later
  submission replaced. To end a pending review without a replacement, withdraw it.
- A Question or Topic update needs the current etag. Read it with
  `provenance <question_id> --scope default --format json` or
  `provenance <topic_id> --scope default --format json` and pass
  `edit.etag` unchanged as `--if-match`.
- To drop a Question or Topic, archive it with its commit evidence. Archiving a
  Topic also archives its Questions. Discussion history stays readable:
  `printf '%s' '{"status":"archived","archived_in_commit":{"commit":"<full_commit_sha>"}}' | provenance api questions/<question_id> --method patch --header "If-Match: <etag>" --input - --scope default --format json`
  `printf '%s' '{"status":"archived","archived_in_commit":{"commit":"<full_commit_sha>"}}' | provenance api topics/<topic_id> --method patch --header "If-Match: <etag>" --input - --scope default --format json`
- Merge a pull request that archives records with a merge commit. A squash or
  rebase merge drops the commit that the archive names.
- Write graph state only through the Provenance CLI or SDK. Do not edit
  `.provenance/state` by hand, with one exception: when a read or `check`
  refuses review rows, do the repair step that the refusal gives, then commit.
- Pre-commit: `provenance check --quiet`. It checks the graph, the statements, and
  the Rule bindings. Commit graph updates with the code.
- ASD owns ASD-STE100. STEMG maintains it. Use the official Issue 9 request page:
  https://www.asd-ste100.org/STE_downloads.html#article02-2l. Provenance names
  only its implemented checks and makes no compliance or endorsement claim.
