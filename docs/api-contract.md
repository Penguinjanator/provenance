# API contract

This document is the contract for the restructured Provenance API. It records the
settled decisions of 2026-09-13.

## 1. Connection and identity

The client binds one repository, one scope, and one credential at connection.
Authorization applies to every call. Resource paths carry no repository or scope
segments. Path identity repeats no connection fact.

`GET /metadata` returns the compatibility tuple, the package identity, and the
authorized facts about the bound repository and scope. It is the sole version
advertisement.

## 2. Route patterns

The catalog defines the closed collection set, the permitted methods, the type
schemas, the actions, the queries, the preconditions, the receipts, the paging
rules, and the statuses. These patterns apply once, generically:

- `POST /{collection}` creates one typed resource.
- `GET /{collection}` lists resources. Filters and queries are GET parameters.
- `GET /{collection}/{id}` reads one typed resource.
- `PATCH /{collection}/{id}` changes the editable fields, including
  relationships.
- The surface has no DELETE method. Removal from an editable set is a PATCH.

Collections:

- Graph: `sources`, `requirements`, `resolutions`, `rules`, `topics`,
  `questions`.
- Draft and ideation: `contributions`, `synthesis-packets`, `proposals`,
  `verification-runs`, `verification-bindings`.
- Read-only scope indexes: `discussion-containers`, `messages`, `assertions`,
  `dispositions`. An index entry carries the canonical parent address.
- The optional `exclude_terminal` Boolean query parameter applies to graph
  collection lists and searches. When it is `true`, the result excludes
  archived Rules and abandoned or rejected Resolutions. A superseded
  Resolution stays in the result. The default is `false`.

Subresources have parent-owned addresses:

- `GET /requirements/{id}/document` reads the assembled document. The optional
  `exclude_terminal` Boolean query parameter excludes archived Rules and
  abandoned or rejected Resolutions when it is `true`. A superseded Resolution stays in the
  document. Each record follows its own lifecycle. An active Rule stays in the
  document when its only document link is an abandoned Resolution. The
  abandoned Resolution and its discussions stay out of the document. When
  `exclude_terminal` is `true`, the document also excludes a record that no
  review accepted, that has no pending submission, and whose latest decision
  is a rejection. Its lifecycle status does not change, and its decision
  history still shows the rejection. A rejected change to an accepted record
  keeps that record in the document. The review totals count only the records
  in the document. The
  default is `false` so that omission keeps the complete historical view.
- `GET /{collection}/{id}/history[/{entry_id}]` reads immutable outcomes for
  each graph record kind.
- `GET /{collection}/{id}/history/{entry_id}/evidence/{side}` reads a before or
  after snapshot span for each graph record kind.
- `GET /rules/{id}/evidence` reads implementation, verification, and
  Requirement-change evidence. `implementations` and `verifications` have the
  names and item shape of `affected_rules[]` in the impact answer: the
  binding sites from the file scan (`@provenance` comments, `#[rule]` and
  `#[verifies]` attributes, and helper calls) and the typed bindings. `implementation_bindings` and `verification_bindings` hold only the
  typed records. The two site lists stop at `limit` and `has_more` says so;
  `scan_cut` says the scan stopped at the configured file count. The stamp
  gives `scanned_sites` as live.
- `GET|POST /{collection}/{id}/discussions` lists or starts concerns for Source,
  Requirement, Resolution, Rule, Topic, and Question records.
- `GET|PATCH /{collection}/{id}/discussions/{discussion_id}` reads a concern or
  changes its permitted status.
- `GET|POST /{collection}/{id}/discussions/{discussion_id}/messages[/{message_id}]`
  lists or appends messages; the GET also supports one message ID.
- `GET /{collection}/{id}/discussion-containers/{container_id}/legacy-messages[/{message_id}]`
  preserves unassigned history. It invents no concern membership. Existing
  container and message identities stay readable.
- `GET|POST /proposals/{id}/assertions` and `GET|POST /proposals/{id}/dispositions`
  expose immutable proposal facts. Immutable facts support creation and reads
  only. Derived verification bindings support creation through their one write
  path and reads only.

Actions are POSTs on a resource path with one declared action name:

- Topics: `claim`, `release`, `close`. Questions: `claim`, `release`, `answer`.
  `claim` and `release` name their actor. A claim is held by one actor: a
  claim or release by another actor returns `claim_conflict` with the holder
  and status 409, and a repeated claim by the holder returns the unchanged
  record.
- Record review: `POST /{collection}/{id}/submit`, and
  `POST /{collection}/{id}/submissions/{proposal_id}/decide|withdraw`, for each
  graph record kind.
  Submit creates the Proposal ID and Proposal key and returns both values. A
  client uses the returned Proposal ID in a later decide or withdraw path.
  Decide creates and returns the Disposition ID. The separate submit and
  withdraw operations remain available. The `actor` of decide and of withdraw
  is the object `{"identity_type":"human|agent|service","id":"..."}`. Decide
  needs an actor whose identity type and ID equal one entry of the manifest
  field `disposition_actor_ids`. Withdraw needs the author of the submission
  or such an actor; each other actor gets 403 `access_denied`. A submission
  from a write that gives no actor has no author. The stored Withdrawal records
  the actor object that the check used.
- Verification: `POST /verification-runs/begin-verification`, and
  `POST /verification-runs/{run_id}/complete-verification`. Begin retains
  Rule-ID and declaration-reference targeting.

Queries are GETs with query parameters on their owning path. The query name is a
declared parameter. The closed query set is `search`, `stale`, `impact`, `trace`,
`neighbors`, `resolve-symbol`. No query has its own route.

Three computation exceptions stay collection POSTs:

- `POST /statement-checks` and `POST /authoring-plans` return computed results
  with `MUTATES=false`.
- `POST /authoring-changes` applies the typed specification with `MUTATES=true`.

These exceptions imply no new persistent plan records, no generic action
dispatch, and no weaker authoring ownership checks.

Typed-spec apply (`POST /authoring-changes`) records an occurrence for each
changed enrolled record and refuses to delete an enrolled record. The plan
(`POST /authoring-plans`) shows each deletion that apply refuses with the state
`refused` and a `refusal`. Its `kind` is `review_submission` or `disposition`,
and its `message` is the text of the apply refusal. The plan counts the entry
in `refused`, not in `deleted`. A Disposition that names a record that the
scope does not have fails the plan, the apply and each other read of the
ideation records with `invalid_state_file` at the line that stores the
Disposition: its line in the Disposition file, or the line of its landing.
Apply continues
to replace un-enrolled graph state without journal entries because those
records have not entered review. When apply deletes a record, also by cascade,
it deletes the Discussions of that record, active or resolved, with their
Threads and Messages, in the same publication. Git keeps their history.
Full-scope import still requires separate lossless support for review history.

Receipts stay internal. A write returns success or an error. The client does not
replay a write, and no client-side uncertain-write ledger exists. The journal
resolves an interrupted publication inside the Store. The legacy receipt
operations have no public replacement.

Graph record writes use one guarded path for each kind. The review layer is the
editing interface. A collection POST creates a record. A collection member PATCH
edits a record under its enrollment preconditions. A Requirement PATCH also
uses its ETag precondition. No parallel write surface exists. The read side
merges the same way: a graph record member GET returns one resource read carrying
the edit state, the relationships, the ETag, and the decision state together.
The separate edit-state and decision-state reads of the #273 review surface have
no successor.

A collection POST publishes the new graph record and its first review submission
in one state write. A PATCH that changes review content publishes the new
revision and a new submission in one state write. The prior pending submission
becomes superseded; the client does not withdraw it. A PATCH that changes only
lifecycle status keeps the current revision and submission, except a change of a
Rule or a Requirement to active or archived. That change opens a status request
at the current revision, and the status changes when an allowed reviewer accepts
it. For a Requirement archive, the acceptance also runs the archive cascade. The
current member
read carries the current submission under `decision.pending`, including its
server-created Proposal ID and revision. Each decision binds the exact submitted
record revision. Superseded Proposals, decisions, feedback, and before and after
evidence remain readable through their history resources.

## 3. Envelope

Every response uses `{data, meta}` or `{error, meta}`. A list uses `data.items`.
MCP uses the same envelope as HTTP. No surface returns a raw array, a flattened
result, or an MCP-only wrapper. `meta` carries the response machinery kept
unchanged from the current surface — stamps, freshness policy, the HMAC-bound
cursor, and limits — per the plan's kept-unchanged list.

A body-bearing request uses `{data}`. A route that gets each input field from
its path, its bound context and its request headers takes no body, and refuses
a request that has one. HTTP binds catalog-defined controls to headers. MCP
and native calls use the same typed controls. `If-Match` and the response
`ETag` map to Store-supported precondition checks. The surface never
advertises an unsupported guarantee.

Review writes do not accept `Idempotency-Key`, and their bodies do not accept a
request ID. The server creates the request identity. Review record updates and
versioned Discussion writes take their guard in `If-Match`; MCP takes it as
`if_match`. Requirement, Topic, and Question updates require it. A body that
carries `expected_etag` is refused with `invalid_input`. A repeated Requirement create
with the same caller-selected Stable ID returns `already_exists` with status
409.

A repeated Discussion start after a lost response creates a new Discussion. A
repeated Discussion reply or status change uses the old `If-Match` value and
returns `discussion_version_conflict` with status 409. The client reads the
Discussion before it sends another write. A status change to the status the
Discussion already has returns the unchanged Discussion with status 200.

A submit body does not accept `proposal_id` or `proposal_key`, and a decide
body does not accept `disposition_id`. The server creates these identities and
returns them.

A decide request can omit `rationale` for an accepted or deferred decision. A
rejected decision must include a nonempty `rationale`.

## 4. PATCH semantics

PATCH applies a partial delta. A single-field change, an add, or a remove is a
valid PATCH. Omission means unchanged. `null` clears a nullable field. An array
supplies that field's complete final set. The journal holds the canonical final
set.

PATCH never creates a missing resource. PATCH preserves the replacement
eligibility checks. Relationship edits belong to the owning resource's PATCH; no
relationship has its own URL, endpoint, add or remove command, or edge identity.

Text and relationship changes in one PATCH validate and publish atomically. The
Store adapter enforces the atomic final-set validation and the journal
publication. A transport handler never implements a relationship
read-modify-write loop. Required sets, target kinds, cycles, ownership, and
enrollment rules validate against the final resource state.

## 5. Failure statuses

A failure variant declares its status with the variant. The declared statuses of
an operation are its advertised statuses. The runtime returns no undeclared
status. The declared set omits no status that the variants produce.
Under-declaration is impossible.

The base status set is 400, 401, 403, 404, 500, 503. A mutating operation also
declares 409. A read POST declares `MUTATES=false`. The generator linter checks
the live OpenAPI document. It requires the base set, 409 on a mutating route,
and a declared status for each runtime failure variant.

A stale Requirement edit returns 409 with `requirement_edit_conflict` and the
current ETag. A decide or withdraw request returns 409 with
`review_submission_conflict` when the named submission is superseded,
withdrawn, or already decided. This failure carries the current Proposal ID,
when one is pending, and the current revision ID. The client applies its update
only after a person resolves the conflict. The server does not merge changes.
The CLI reports when the current Proposal is already pending and names
`provenance <record-id> get --view review` as the read command. A guarded update
after a rejection creates the replacement submission.

A write returns 409 with `state_changed` when the stored state changed after
the write read it and before the write landed. The write saved nothing. The
`message` field gives the next step: read the records again, then send the
write again. The server does not repeat the write.

A read or a write returns 500 with `invalid_state_file` when a file in the
state directory does not parse, or when stored records do not agree. The
refusal has `file`, the path below the state directory, `line`, from 1, and
`message`, the cause without its location. It can also have the optional
member `hint`, the step that corrects the state. When the reader of the file
has a correction of its own, `hint` is that correction. Else `hint` first
tells the person to correct the line that `file` and `line` name and to do
the operation again, and then gives the two procedures that give a state
that reads, each with what it removes. A file that is not in the state directory has no `hint`.

A document read whose catch-up fails returns 409 with
`document_catch_up_failed`. The document read does not answer from the
stored projection. With no stored revision, the read refuses with
`no_projection` first. `message` is the cause as text, without its
location. When a state line does not parse, the refusal also has the
location fields of `invalid_state_file`: `file`, the path below the state
directory, and `line`, from 1. The refusal has `file` and `line` together,
or neither. A cause that has no file has only `message`, which says what
the cause is. A state line that does not parse also gives `hint`, the step
that corrects it, as `invalid_state_file` gives it. The client reads the
document again after a temporary cause, such as a cache close that did not
finish in time. It corrects a cause in the record files first. The client
reads these fields and does not parse the text.

A read with no stored revision returns 409 with `no_projection`. Its
members `file`, `line`, `message` and `hint` have the meaning that they have
in `document_catch_up_failed`, and each of them is optional:

- When the catch-up of the read failed, the refusal gives the cause as
  `document_catch_up_failed` gives it. A state line that does not parse
  gives `file`, `line`, `message` and `hint`, the correction of that line.
  A cause with no file, such as a `depends_on` cycle, gives only `message`,
  which names the records. Such a refusal does not name
  `provenance materialize`, because that command refuses with the same cause.
- When the read database file does not exist, `message` is the error of the
  database, and `hint` is `` run `provenance materialize` ``, which builds
  the file.
- When the read database file exists and does not open, `message` is the
  error of the database, and the refusal has no `hint`, because
  `provenance materialize` refuses with the same error.
- When the read has no cause, the refusal has only `hint`:
  `` run `provenance materialize` ``.

`file` is the path below the state directory, as `invalid_state_file` gives
it. A path in `hint` that the reader of a record file gives is relative to
the directory of the scope. In `message`, a path below the repository is
relative to the repository root, and any other absolute path is only its file
name.

## 6. Compatibility tuple and gate

One authoritative compatibility tuple contains `wire` and `read_derivation`.
Stored records carry no format field, so the tuple has no state member.
`/metadata` is its sole public
advertisement. Generated constants derive from that one definition. A client
supports exactly one tuple and refuses a mismatch at connection.

The release removes versioned URLs, per-call version fields, response version
echoes, old operation aliases, and compatibility translators.
Phase 2b removed the legacy versioned operation wire.

A breaking change requires human authorization. Agents never bump a version, a
release, or the tuple without express approval from the owner.

## 7. Grammar

Collections use plural lowercase kebab-case. Payload fields use snake_case, with
closed schemas and no alternate wire aliases. Path parameters use snake_case and
declare their resource. Subresource addresses name the parent resource and the
parent-owned child, never an edge.

The catalog declares ownership, cardinality, allowed methods, action and query
names, mutation classification, preconditions, receipts, paging, and statuses.
Query parameter names use snake_case. A parameter that is omitted uses the
default in its request schema.

Collection, search, and document cursors bind `exclude_terminal`. The document
cursor also binds the page limit and Requirement ID. A client must send the
same values on each continuation. A filtered cursor is invalid in an
unfiltered request, and an unfiltered cursor is invalid in a filtered request.
The filter applies before the page limit and the `has_more` calculation.

The generator linter rejects repository or scope path prefixes, relationship
routes, legacy verb routes, duplicate bindings, unresolved path parameters,
generated-name collisions, GET bodies, required-null requests, request data
with no field, raw arrays, flattened envelopes, MCP-only wrappers, undeclared
actions, mutating GETs, read POSTs without an explicit `MUTATES=false`, and
missing status declarations.

Generated clients and MCP expose the collapsed contract. They do not reproduce
the 90 legacy commands under new names. MCP tool descriptions stay
resource-focused and useful.

`payload-identity-repetition` rejects a payload that repeats a connection or
path identity fact: repository, scope, collection, or resource ID.
`tool-description-usefulness` requires each MCP tool description to identify
its resource behavior. The generator checks both rules against the live
OpenAPI and MCP documents.

## 8. Decision record — 2026-09-13 (binding)

1. Requirements have one guarded write path. The review layer is the editing
   interface, not a parallel feature.
2. Relationships are PATCH fields. No relationship surface exists. Partial
   nondestructive deltas are allowed; the full set stays canonical in the
   journal.
3. Addressed Discussions extend to all six parent kinds. No capability retires.
4. A write returns success or an error. No receipt-replay client workflow and no
   uncertain-write UX exist in this contract. Journal publication recovery stays
   internal to the Store. The SDK uncertain-write ledger is dropped.
5. Agents never bump versions, releases, or compatibility values without express
   human authorization. A required check enforces this; a standing Rule repeats
   it.
6. The restructure lands before W2 starts. No parallel web work uses candidate
   artifacts. Queries are GETs with query parameters on their owning path; no
   `/query/{name}` subroutes exist. This rule supersedes the draft
   `GET /query/{query}` family.

## 9. Permanent enforcement

The generator checks the live OpenAPI and MCP documents against this grammar.
It rejects a prohibited route shape, request shape, response envelope, status,
payload identity, or tool description before it writes generated output.

Requirement refinement parents use an ID list in `refines`. A record omits an empty
list. An empty list identifies a root. Creation accepts a list. A relationship edit
accepts a complete list or an `add`/`remove` delta. The scalar shape is not accepted.
The protocol version stays unchanged. Both generated clients use this contract.

For one selected child, the CLI accepts `update --replace-parent P --with-parent B`
with `--actor`. For a Requirement owned by a declaration, `--declared-by` supplies
the existing owner precondition to both writes. The helper reads the child guard,
adds B, and uses the returned guard to remove P.
An explicit `--if-match` controls the first write. A failed second write can leave
both parents. A retry preserves the other parents. If B is a parent and P is
not, the helper makes no write: it refuses a P that does not exist. Otherwise it
writes a message to standard error that the replacement is already done, exits with
success, and prints the unchanged record. Because it makes no write, it does
not check `--if-match` or `--declared-by` in that case. Each write uses the existing
Requirement PATCH operation. The helper changes no descendant and does not declare
supersession. A supersession declaration alone changes no child or prior status.
