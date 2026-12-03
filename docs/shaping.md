# Shaping

*How requirements get defined in Provenance: a turn-based loop over the graph.*

This is the canonical statement of the shaping design. The beads that implement it
(`provenance-d2t`, `provenance-y3o`, `provenance-ekd`, `provenance-kud`, `provenance-qho`)
summarize parts of this document; where they diverge, this document wins.

## Credits

Appetite and no-gos come from Shape Up (Ryan Singer, basecamp.com/shapeup). The typed
graph and its review gates come from Statesman Provenance, the Convex original. The turn
structure with claims and handoffs is adapted from Matt Pocock's skills
(github.com/mattpocock/skills). The loop continues past shaping into Rules, the functions
that implement them, and the tests that verify them.

## The anchor

A shaping effort is anchored by a **requirement** — any requirement, at any depth.
Requirements are recursive, so a feature-sized idea ("provenance docs shareable via a
short-lived link"), a compliance program ("be SCHADS compliant"), and a sub-effort under
either all get the identical loop. There is no separate epic or project record.

A session first reads a summary: the anchor requirement, the decisions so far (Resolutions,
one line each), the open Questions, and the gaps that `provenance check --gaps` reports. It
reads full records only when it needs them. An obligation lives in a Requirement or Rule. A choice among alternatives lives in
a Resolution. The session anchor does not determine where every new record belongs.

### The tree is the spec

The anchor's requirement tree is the product spec, and a developer must be able to build
from it without the chat. A statement is one obligation in one plain clause. A description
says how the product behaves, in the present tense: its states, what moves it between them,
what the person sees, and an example only when it shows a case that the other sentences
do not. History, the person's words, and the
brief's words go on the record's thread. Unknowns go in a Question, never in a list of
open items inside a description; one closing `Open:` line may name them. A Question is answered only when the answer covers all of
it; a partial answer lands what it settled and narrows the Question. Before each handoff the
session reads the rendered tree as a builder would, and fixes what does not read as a spec.

## Invocation

Two modes. The first action of every session opens the requirements view where the person
can see it. This occurs before the first question and before the first graph write. A
desktop app with a browser pane opens the review page in that pane. Claude Desktop and
ChatGPT desktop open the MCP document view. A plain CLI session runs `provenance review
--detach` without `--no-open`, so the system browser opens the page.

The view shows the tree of the anchor's parent, so the anchor is inside that tree and is
not a root. When the session creates a new anchor, it opens the view of the parent first, then
creates the anchor under that parent. There is one exception: an anchor with no parent. The session
creates that anchor first, then opens its own page. This is the only graph write before the
view opens, and the only page that has the anchor as its root.

The page stays open, and the person watches each record land after each answer. Every
session ends with a handoff that gives the link again.

### Start an anchor

A loose idea arrives. This is one session's work. Do **not** also resolve questions.

1. Create (or select) the anchor requirement, in the order that "Invocation" gives.
2. Ask the person, one question at a time, to surface:
   - **Appetite** (Shape Up): how much time is this worth? Re-checked as requirements
     accumulate.
   - **First questions**: each minted with a `resolution_method` (see below), sized to
     one agent session, ordered by `depends_on` where order matters.
3. Handoff.

### Answer Questions

The turn loop, against an anchor requirement:

1. **Prime**: read the graph summary. `provenance check --gaps` computes the gaps from
   the graph: requirements that cite no source, unresolved `contradicts` pairs,
   requirements that can't produce a rule, open questions and unexplored topics.
2. **Recover before each turn** — at the start of every turn, read the full stored
   Topic and each Question that the turn will work on, before the first write or
   Question work. This includes accepted answers supplied by the owner. Complete
   the reads as a separate tool step and inspect the output before any claim or
   write. Do not combine a recovery read and a claim or write in one command or
   tool call. A get after a claim does not count, even in the same call. Read the
   Topic again for note-only, audit, and handoff turns. Run record get commands
   without output filters; keep claim and method fields visible. Do not pipe these
   reads through grep, rg, jq, sed, head, or another filter. A previous turn's read,
   a claim command, or a handoff does not replace these reads. If output is cut
   short, repeat the read with enough output capacity before work.
   Check the Topic claim, Question claim, Topic membership, status, and Question method.
   Repeat these reads after a restart or context compaction. A Topic claim does not
   select a method: each Question has its own method. Stop work on the selected item
   if another actor holds a required claim, recovery is incomplete, or the Question
   is no longer open. Read `provenance <topic_id> get --view children --format json`
   for the bounded shaping summary. Use it for selection only when `complete` is true.
   A filtered, depth-limited, truncated, or unchecked read is incomplete. Use record
   reads and all collection pages to recover the missing data.
   If the owner directly settles a prototype Question before prototypes are made,
   record the choice and why it settles the Question without prototypes.
3. **Claim** — at method-dependent granularity (see table below). Complete the
   recovery step first. A claim is a graph write. Claim before Question work so
   concurrent sessions skip claimed items.
4. **Resolve and land as you go** — each question is recorded the moment it resolves,
   before the dialogue moves on or the turn ends. For each accepted owner decision,
   read its resulting graph records and check that they state that decision. Check
   every decision in the reply. A thread note or a promise is insufficient. Use
   only the record kinds the answer requires. Do not add prerequisites that
   postpone an accepted decision. Preserve existing prerequisites and claims;
   if they prevent landing, report the blocker and the unlanded decision, then
   stop the interview. Expect fan-out (see below).
5. **Add new Questions** for the unknowns that the answers made precise. Update or answer
   the Questions that the decisions made invalid.
6. **Stop and hand off** — the turn ends at the first stop condition:
   context budget nearing its threshold, human done, a fork/verify spawn
   (two-phase boundary), or the topic drained.

### Question prerequisites

A Question can name same-Topic Questions in `depends_on`. Create and update accept
this list through JSON input. An update replaces the list; `[]` clears it. IDs are
stored once, in ID order. Missing, cross-Topic, self, and cyclic references are
refused before the write is published. A prerequisite change is a content change
and changes the review revision with the other Question content.

Only an answered prerequisite permits readiness. An open, human-blocked, or
archived prerequisite blocks the dependent Question. Closed and archived Topics
have no ready Questions. Claims restrict work on an item; they do not hide it from
discovery. Several ready IDs are choices. ID order is display order, not priority.

The children view retains its records and adds Topic and Question claims, Question
methods, ready IDs, and blocked reasons. The existing item limit and a 64 KiB
summary limit bound the read. An incomplete summary cannot authorize selection.

### Invariants

"One question per session" is deliberately **not** the rule: `ask` turns are cheap to
continue and expensive to restart, and answers don't respect question boundaries. The
real invariants:

1. Every decision is recorded the moment it resolves — never carry a
   resolved-but-unrecorded decision in conversation state. If the session dies mid-topic,
   everything answered so far is already in the graph.
2. The session never outruns its context budget.
3. The agent never proceeds past a decision the human hasn't ratified.
4. The graph is consistent at handoff.

## Resolution methods

Questions are typed by the **verb that resolves them** — chosen when the question is
minted, telling the next session what to do. This complements the content-noun typing
(source/requirement/resolution/rule) that tells the auditor what an artifact *is*.

| Method | What it is | Claim granularity |
|---|---|---|
| `ask` | One-question-at-a-time dialogue with the human; a recommended answer offered each time. The default. | A whole **topic**, drained question by question |
| `prototype` | Fork tournament — competing concrete artifacts to react to (below) | Single **question** (two-phase) |
| `research` | Reading sources, docs, codebases; summary linked as evidence | Single **question**, but incidental answers are recorded on whatever questions they actually resolve |
| `verify` | Adversarial refuters on an expensive-if-wrong claim (regulatory / SCHADS tier) | Single **question** (two-phase) |
| `task` | Human-world work — provisioning, signups, data moves. The answer records resulting facts later work depends on | The task |

## Landing fan-out

An answer creates only the records its meaning requires. A fact can answer a Question
without a Resolution. A broad obligation creates a Requirement. A precise atomic
behavioural obligation creates a Rule. A choice among alternatives creates a Resolution.
A Resolution states the unresolved problem in context, the choice in position, and the
comparative reasons in rationale. Source quotations belong in citations or inputs.

Read the Question's Topic and its Requirement, then select the lowest Requirement whose
obligation the answer concerns. Read its children before selection. Use that Requirement
for the discussion and new records. Re-select when the answer concerns another child.

The tree reads as a spec:

- A decision that settles a Question creates a Resolution. The Resolution spawns a child
  Requirement. The child `refines` the selected Requirement and is `spawned_by` the
  Resolution.
- The Rules of that decision go under the child. They name the Resolution as their producer
  while it is still proposed, so its impact view shows them before approval.
- No Rule goes directly under the anchor.
- A person who accepts one option and rejects another has made a choice. This is true for
  every Question method. When the person gives no reason, the rationale records their
  selection in their words. The Resolution is still created.
- The spawned Requirement states the product behaviour that the decision sets, not that a
  choice was made. It must add meaning beyond the position.
- Identical statements require a meaning check. Rewriting the words does not remove a
  repeated obligation. A precise obligation can correctly occur in a position and in an
  independently needed Rule.

Every record that a session creates goes to review at once, so the person can approve each
record on its own. Requirement create opens a review submission; a Rule, Resolution,
or Source is submitted right after its create.

Examples:

- "The owner can set the mascot appearance" creates a direct child Requirement under
  appearance. No choice among alternatives needs to be recorded.
- "A share link expires after seven days" creates a direct Rule under the link expiry
  child Requirement. A Requirement alone can ground it; a Resolution producer is optional.
- Selecting a robot instead of an animal to show repair without suggesting injury
  creates a Resolution under appearance. It spawns the child Requirement "The mascot is a
  robot that shows a repair state when the product fails", and the Rules of that state go
  under the child.
- Selecting configurable expiry instead of a fixed duration creates a Resolution that
  spawns the child Requirement "The owner sets the expiry period of each link". Its parent
  link is `refines`; its producing Resolution link is `spawned_by`. These links have
  different meanings.

Read acceptance for the current content revision from review records. Read lifecycle
separately. Answer text and `made_by` prove neither acceptance nor lifecycle. Omit guessed
authorship. An independently grounded active Rule can coexist with a proposed Resolution;
that pair of lifecycle values alone does not show unsupported behaviour.

Record the dialogue on the relevant Requirement thread and answer the actual Question.
Apply `provenance-grounded-writing` before each record write.

## Fork tournaments (`prototype`)

A prototype's job is to **raise the fidelity of the discussion** — a cheap, concrete
artifact the human reacts to. The artifact is a conversation move, not a deliverable;
the tournament serves the dialogue, and its primary output is the human's extracted
reactions plus the recorded decision.

**Phase 1** (turn N — agent work, parallelizable, no human needed): at a genuine design
fork, spawn N agents with **stance-based personas**. A stance is a value system + quality
bar + exit criterion ("reduce until it fails the 5-second test" vs. "disclose
progressively by altitude") — **not a character**. Each produces a competing artifact
opening with a design-principles manifesto. Artifacts land as proposals linked to the
question; the question's status is set to `blocked_on_human` until the human disposal
turn.

**Phase 2** (turn N+1 — human disposal, the promotion gate with a clock): the human
reacts, picks a winner, grafts ideas from runners-up. The decision lands as a Resolution
referencing the competing proposals; losers are marked rejected/superseded; grafted ideas
stay traceable to their origin proposal.

**Empirical caveats** (from the Statesman provenance scoping record): same-model hats
*converge* on central insights — the Steve and Jony canvas prototypes independently
arrived at "territory, not pipeline." Don't expect independence from personas alone;
engineer real divergence via **evidence partition** (each participant grounded in
different material) and **task framing** (advocate vs. refuter). What personas reliably
do provide: they break sycophancy, license ruthlessness and taste, and force articulated
values before output. A tournament at forks — not a standing committee on everything.

## The output contract

All producers — the shaping dialogue, tournaments, verifiers, and the swarm backtrace —
land their candidates through the same durable shapes (ported from the Convex
`ideationRuns` design; see `provenance-ekd`):

- **Contributions**: claims cite typed evidence; speculation is explicitly marked
  `unsupported`/`exploratory`; uncertainty is rated with rationale.
- **Synthesis**: consensus, contested claims, and minority objections are kept separate —
  never averaged; evidence gaps can block promotion; required human decisions are explicit.
- **Proposals**: typed candidates (`requirement_candidate`, `rule_candidate`,
  `source_gap`, …) with traceability. Definitions are immutable and always authored
  `proposed`. A positive, unblocked **Assertion** derives `asserted`; an immutable
  **Disposition** is the sole authority for `accepted`, `rejected`, or `deferred`.
  Lineage uses assertion IDs so it cannot silently retarget when proposal views change.

### Dispose on demand

The proposal shard is evidence-backed context, not a batch-review inbox. A Topic claim
surfaces undisposed proposals when the claim enters territory they already name:

- a diff touches an exact repository-relative `file_path` in the proposal's evidence;
- a shaping session claims the proposal's target topic, the topic's anchor requirement,
  or one of the topic's explicit artifact links; or
- an external work item such as a bug explicitly identifies one of those typed targets.

Run `provenance <topic_id> claim --scope <scope> --actor <actor> --format json`.
The result includes proposals that match the Topic, its anchor Requirement, or its explicit
artifact links. The command persists the claim and returns the matching `proposed` and
`asserted` views in one operation. Provenance does not infer territory from issue text,
titles, graph proximity, or similar filenames. The CLI does not have a changed-path
proposal query.

Review all proposals together only when a small set jointly blocks the work: competing
fork proposals, explicitly contested synthesis claims, or conflicting backtrace findings.
Do not turn the complete backtrace output into a disposal queue.

When a human action both resolves the problem and produces an existing canonical artifact
(source, requirement, resolution, or rule), record one accepted disposition with
that human actor and `canonical_artifact`. The action is then the ratification evidence;
do not require a second ceremonial review. A commit or bug ID alone is not a canonical
artifact in the current model and must not be disguised as one. The current writer records
and verifies the exact scoped, typed artifact reference before persistence. When the action is
owned by another system, record its generic system/scope/kind/key correlation on the immutable
disposition; do not add issue-, commit-, ticket-, or deployment-specific lifecycle fields.

Both `proposed` and `asserted` remain undisposed and surface only on exact path or typed
territory demand. `provenance prime` does not globally consult proposals. Dispositions
require a repository-allowlisted actor ID; this is an audit attestation under repository
and CLI access, not cryptographic identity verification.

The run-status machinery of the original (queued/running/failed_retryable…) is *not*
ported — skills and workflows own execution; only durable outputs enter state.

## Relationship to the swarm backtrace

The backtrace (`provenance-qho`) is shaping in reverse: agents partition an existing
codebase, extract candidate requirements ("what must be true for this code to be
correct"), dedup keeping *all* evidence sites, and land everything as `proposed` — never
`active` — with the codebase source carrying a validated `commit_pin`. Proposals and
material claims may carry `0.0`-`1.0` confidence scores. Its output becomes consultable
context and surfaces for disposition only when later work enters its explicit territory,
apart from small contested or conflicting sets that already block a decision.

## Rules and their implementations

A Rule is an identified atomic behavioural obligation that refines a Requirement. A
Resolution may produce it, but is not required. The Rule can exist before production
code realizes it or evidence verifies it.

A binding marks the Rule's primary production implementation. It keeps the relationship
next to the code without making the function the Rule itself. A comment
(`// @provenance rule: <id>`) directly above the item binds in every language and adds no
package to the application. In Rust, `#[rule]` from `provenance-macros` is the
alternative; this repository uses it:

```rust
#[rule("rule_prov_relation_vocabulary_closed")]
pub const fn declared_relations() -> &'static [&'static [RelationDecl]] {
    // the one hand-written concatenation of the seven derived tables
}
```

A relation field carries its declaration on the struct, and the derive writes
the table the function above concatenates:

```rust
#[derive(Relations)]
pub struct Rule {
    #[relation(target = Requirement, flow = target_upstream, required)]
    pub requirement_ids: Vec<StableId>,
    // ...
}
```

Sometimes a type is the primary implementation: a value that cannot be built wrong
needs no check at the call sites. Construction can also be the evidence method.

The attribute is a compiled symbol. It moves when the implementation moves, it dies when
the implementation is deleted, and the id it cites can be checked against the graph.
`provenance-macros` runs at compile time and adds nothing to the binary. A comment does
not move with its item, so it stays directly above it. One Rule may have at most one
primary implementation.

Tests bind evidence to a Rule and say how it was shown:

```rust
#[test]
#[verifies("rule_prov_relation_vocabulary_closed", exhaustion)]
fn every_owner_kind_appears_once_in_the_declared_tables() {
    // every derived table against the hand-written list
}
```

Six methods, and the word is the claim:

- `exhaustion`: every input in a finite domain is tried. Over a finite domain that is
  proof, not a sample.
- `property`: generated inputs are checked against a stated property.
- `examples`: hand-picked cases.
- `conformance`: a copy of the rule living elsewhere is checked against the rule itself.
- `construction`: a type or a constraint makes the violation unbuildable. The marker
  goes on the type, not on a test.
- `proof`: a machine-checked proof outside the test runner backs the rule — a Lean
  theorem, for example. The marked site is the bridge that pins the implementation to
  the proved model, such as a golden-vector test whose expected values come from the
  model. The proof checker runs in the adopter's CI; the scan reads the claim.

The scan reads both:

```sh
provenance check --bindings --scope default
```

The check loads the scope's Rules, so a binding citing an id no Rule has is
reported, and so are active Rules with no implementation or no verification anywhere.
Unimplemented and Unverified are not fields anyone writes. They are absence, worked out
at scan time and thrown away after. A verification binding needs a known Rule, not an
implementation binding.

How hard that lands is a per-repo dial. Plain, the scan reports and succeeds. With
`--strict` it exits non-zero on any warning, so a repo that wants every active rule
verified before merge gets that from CI, while a repo still filling in its rules gets
the same report with no gate.

In every supported language, production code binds with a `@provenance` comment, which
adds no package to the application. The scanner also reads a `verifies` call in a
JavaScript or TypeScript test, and a decorator or wrapper that a Python, JavaScript,
TypeScript, Go, or Java project defines in its own code.
[`rule-bindings.md`](rule-bindings.md) gives each form.
A comment can drift from the function it sits above, so keep the two together.

Rules follow behavioural obligations, not code shape. Do not mint one Rule per function,
and do not split one obligation across five Rules because the match has five arms. An
unimplemented Rule remains useful: it says precisely what production code still needs to
realize.

## Beyond "shaped"

Shape Up ends at the bet. This loop continues:
requirements are refined into Rules, resolutions record decisions that produce Rules,
implementation bindings name where production code realizes them, tests say how they
were verified, and the scan names each active Rule still missing either relationship.
