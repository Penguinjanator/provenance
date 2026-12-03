// Implementation aid: the pinned renderer ships its own SDK build, so this flow checks the
// host's read responses, and the write receipts that the page uses (Discussions, review
// decisions, and withdrawals), against the response validators that the renderer bundles.
import { readFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { withFixtureHost, type FixtureRepository } from './fixture-host.ts';
import { refusedFields, type Validator } from './renderer-reads-report.ts';

const [binaryArg, assetsArg, sdkArg] = process.argv.slice(2);
if (!binaryArg || !assetsArg || !sdkArg) throw new Error('Usage: node verify-renderer-reads.ts BINARY COMPOSED_ASSETS SDK_PACKAGE');
const assets = resolve(assetsArg);
const review = await readFile(join(assets, 'review.js'), 'utf8');
const { HttpClient } = await import(pathToFileURL(join(resolve(sdkArg), 'dist/client.js')).href);

// The renderer client loads the validators of each operation from a chunk with a hashed name.
// The chunk is found from the client method of the operation, so a new renderer build needs no edit.
// With no name, the validator is the one success validator that the method uses: the bundler
// can give two operations with the same response one chunk, under the name of either.
async function rendererValidator(operation: string, name?: string): Promise<Validator> {
  const start = review.indexOf(`async ${operation}(`);
  const end = start < 0 ? -1 : review.indexOf('async ', start + 6);
  const method = start < 0 ? '' : review.slice(start, end < 0 ? undefined : end);
  const chunk = /import\(`(\.\/assets\/[^`]+\.js)`\)/.exec(method);
  if (!chunk) throw new Error(`The renderer client has no ${operation} operation`);
  const used = [...new Set([...method.matchAll(/\.(\w+Success)\b/g)].map(match => match[1]))];
  const selected = name ?? (used.length === 1 ? used[0] : undefined);
  if (!selected) throw new Error(`The renderer ${operation} method uses ${used.length} success validators`);
  const validator = (await import(pathToFileURL(join(assets, chunk[1])).href))[selected];
  if (typeof validator !== 'function') throw new Error(`The renderer ${operation} chunk has no ${selected} validator`);
  return validator;
}

// The record types on which the page starts Discussions and decides or withdraws reviews.
// `plural` is the prefix of the Discussion validators. `owner` is the field that the page
// copies into `declared_by` of a Discussion write, a rejection, and a withdrawal: a
// Resolution keeps its owner in `made_by`, and a Topic or a Question has no owner.
const kinds = [
  { kind: 'requirement', type: 'Requirement', plural: 'Requirements', owner: 'declared_by' },
  { kind: 'rule', type: 'Rule', plural: 'Rules', owner: 'declared_by' },
  { kind: 'resolution', type: 'Resolution', plural: 'Resolutions', owner: 'made_by' },
  { kind: 'source', type: 'Source', plural: 'Sources', owner: 'declared_by' },
  { kind: 'topic', type: 'Topic', plural: 'Topics', owner: undefined },
  { kind: 'question', type: 'Question', plural: 'Questions', owner: undefined },
] as const;
type Kind = (typeof kinds)[number];
// Each decision of the page gets its own record of each type.
const decisions = ['discussed', 'accepted', 'rejected', 'withdrawn'] as const;
const statement = 'The record is readable.';

// Each record type that a document can hold gets a real body: Requirements, a Rule, a
// Resolution, a Topic, and a Question. The records for the writes have the child as parent.
const requirements: [string, string[]][] = [
  ['req_root', []], ['req_child', ['req_root']], ['req_joint', ['req_root', 'req_child']],
];
function seedRecord(repository: FixtureRepository, kind: Kind['kind'], id: string, suffix: string) {
  switch (kind) {
    case 'requirement': return repository.create('requirements', {
      actor: 'review-test', id, statement, status: 'active', depends_on: [], supersedes: [], refines: ['req_child'],
    });
    case 'rule': return repository.create('rules', { id, requirement_ids: ['req_child'], statement, status: 'draft' });
    case 'resolution': return repository.create('resolutions', {
      id, requirement_ids: ['req_child'], title: 'Readable record', position: statement, rationale: statement,
      made_by: 'agent',
    });
    case 'source': return repository.create('sources', { id, name: id });
    case 'topic': return repository.create('topics', { id, requirement_id: 'req_child', title: 'Readable record' });
    case 'question': return repository.create('questions', {
      id, topic_id: `topic_${suffix}`, question: 'Is the record readable?', resolution_method: 'research',
    });
  }
}
const recordId = (kind: Kind, decision: string) => `${kind.kind}_${decision}`;
const reviewer = { id: 'reviewer', identity_type: 'human' };

const { failures, summary } = await withFixtureHost(binaryArg, repository => {
  for (const [id, refines] of requirements) {
    repository.create('requirements', {
      actor: 'review-test', id, statement, status: 'discovery',
      depends_on: [], supersedes: [], ...(refines.length ? { refines } : {}),
    });
  }
  repository.create('rules', { id: 'rule_readable', requirement_ids: ['req_child'], statement, status: 'draft' });
  repository.create('resolutions', {
    id: 'res_readable', requirement_ids: ['req_child'], title: 'Readable record', position: statement, rationale: statement,
  });
  repository.create('topics', { id: 'topic_readable', requirement_id: 'req_child', title: 'Readable record' });
  repository.create('questions', {
    id: 'q_readable', topic_id: 'topic_readable', question: 'Is the record readable?', resolution_method: 'research',
  });
  // A Topic goes before the Question of the same decision, which it holds.
  for (const kind of kinds) {
    for (const decision of decisions) seedRecord(repository, kind.kind, recordId(kind, decision), decision);
  }
}, async config => {
  let body: unknown;
  let status = 0;
  const recording: typeof fetch = async (input, init) => {
    const response = await fetch(input, init);
    status = response.status;
    body = await response.clone().json().catch(() => undefined);
    return response;
  };
  const client = await HttpClient.connectWithBearer(
    config.endpoint, config.bearer, recording, { repository: 'fixture', scope: 'default' },
  );
  const failures: string[] = [];
  const counts: Record<string, number> = {};
  // Reads every page of one read, or sends one write, and checks each response body with the
  // renderer validator. A refused request is a failure too: the page sends the same request.
  async function check(operation: string, name: string | undefined, label: string, read: (cursor?: string) => Promise<unknown>) {
    const validator = await rendererValidator(operation, name);
    let cursor: string | undefined;
    let page = 0;
    do {
      page += 1;
      try {
        await read(cursor);
      } catch (error) {
        // A 2xx body that the client of this repository refuses still goes to the renderer validator.
        if (!name?.endsWith('Failure') && (status < 200 || status > 299)) {
          failures.push(`${operation} ${label} page ${page}: the host refused the request (${status}): ${JSON.stringify(body) ?? String(error)}`);
          return;
        }
      }
      for (const field of refusedFields(validator, body)) failures.push(`${operation} ${label} page ${page}: ${field}`);
      counts[operation] = (counts[operation] ?? 0) + 1;
      cursor = (body as { meta?: { next_cursor?: string | null } }).meta?.next_cursor ?? undefined;
    } while (cursor);
  }
  const data = () => (body as { data?: Record<string, any> } | undefined)?.data ?? {};

  // Reads a record as the page does before a write. The page copies the owner field of the
  // record that it names into `declared_by` of the write.
  async function readRecord(kind: Kind, id: string, label = id) {
    const get = `get${kind.type}`;
    await check(get, `Get${kind.type}BaseSuccess`, label, () => client[get]({ id }));
    const record = data();
    const owner = (field: string | undefined) =>
      field && typeof record[field] === 'string' ? { declared_by: record[field] } : {};
    return { record, owner };
  }

  // A Discussion with a reply on a record of each type: the start, the reply, and the status
  // change go through the write validators, and the reads below then hold its Message entries.
  const messages: Record<string, string> = {};
  for (const kind of kinds) {
    const id = recordId(kind, 'discussed');
    const call = (suffix: string) => `${kind.kind}${suffix}`;
    const validator = (suffix: string) => `${kind.plural}${suffix}Success`;
    const owned = (await readRecord(kind, id)).owner(kind.owner);
    await check(call('CreateDiscussion'), validator('CreateDiscussion'), id,
      () => client[call('CreateDiscussion')]({ id, data: { actor: 'reviewer', ...owned, role: 'user', body: statement } }));
    const discussion_id = data().discussion_id;
    if (!discussion_id) continue;
    await check(call('CreateDiscussionMessage'), validator('CreateDiscussionMessage'), id,
      () => client[call('CreateDiscussionMessage')]({
        id, discussion_id, if_match: '1', data: { actor: 'reviewer', ...owned, role: 'user', body: statement },
      }));
    const message_id = data().message_ids?.[1];
    messages[kind.kind] = message_id;
    await check(call('ListDiscussions'), validator('ListDiscussions'), id, () => client[call('ListDiscussions')]({ id }));
    await check(call('GetDiscussion'), validator('GetDiscussion'), id, () => client[call('GetDiscussion')]({ id, discussion_id }));
    await check(call('ListDiscussionMessages'), validator('ListDiscussionMessages'), id,
      cursor => client[call('ListDiscussionMessages')]({ id, discussion_id, limit: 1, ...(cursor ? { cursor } : {}) }));
    await check(call('GetDiscussionMessage'), validator('GetDiscussionMessage'), id,
      () => client[call('GetDiscussionMessage')]({ id, discussion_id, message_id }));
    await check(call('UpdateDiscussion'), validator('UpdateDiscussion'), id,
      () => client[call('UpdateDiscussion')]({
        id, discussion_id, if_match: '2', data: { actor: 'reviewer', ...owned, status: 'resolved' },
      }));
  }

  // The review decisions, with the request bodies that the page sends: an acceptance names
  // the record, a rejection has feedback and the owner, and a withdrawal has the actor object
  // and the owner.
  for (const kind of kinds) {
    for (const decision of ['accepted', 'rejected', 'withdrawn'] as const) {
      const id = recordId(kind, decision);
      const { record, owner } = await readRecord(kind, id);
      const proposal_id = record.decision?.pending?.proposal_id;
      if (!proposal_id) {
        failures.push(`get${kind.type} ${id}: the record has no pending review to decide`);
        continue;
      }
      if (decision === 'withdrawn') {
        const withdraw = `withdraw${kind.type}Review`;
        await check(withdraw, undefined, id,
          () => client[withdraw]({ id, proposal_id, data: { actor: reviewer, ...owner(kind.owner) } }));
      } else {
        const decide = `decide${kind.type}Review`;
        await check(decide, undefined, `${id} ${decision}`, () => client[decide]({
          id, proposal_id, data: decision === 'accepted'
            ? { actor: reviewer, decision, canonical_artifact: { artifact_type: kind.kind, artifact_id: id } }
            : { actor: reviewer, decision, rationale: statement, ...owner(kind.owner), feedback: { body: statement, role: 'user' } },
        }));
      }
      // The page shows a withdrawn review from the next read of the record.
      const after = (await readRecord(kind, id, `${id} after`)).record.decision;
      if (decision === 'withdrawn' && (after?.pending !== null || !after?.withdrawn?.includes(proposal_id))) {
        failures.push(`get${kind.type} ${id}: the withdrawn review ${proposal_id} is still pending or is not in withdrawn`);
      }
      const history = `list${kind.type}History`;
      await check(history, undefined, id,
        cursor => client[history]({ id, limit: 1, ...(cursor ? { cursor } : {}) }));
    }
  }

  for (const [id] of requirements) {
    await check('getRequirementDocument', 'GetRequirementDocumentSuccess', id,
      cursor => client.getRequirementDocument({ id, limit: 1, ...(cursor ? { cursor } : {}) }));
    await check('getRequirement', 'GetRequirementBaseSuccess', id, () => client.getRequirement({ id }));
    await check('listRequirementHistory', 'ListRequirementHistorySuccess', id,
      cursor => client.listRequirementHistory({ id, limit: 1, ...(cursor ? { cursor } : {}) }));
  }
  await check('listRequirements', 'ListRequirementsBaseSuccess', 'list',
    cursor => client.listRequirements({ limit: 1, ...(cursor ? { cursor } : {}) }));
  await check('listRequirements', 'ListRequirementsSearchSuccess', 'search',
    cursor => client.listRequirements({ query: 'search', text: 'readable', limit: 1, ...(cursor ? { cursor } : {}) }));
  await check('listMessages', 'ListMessagesSuccess', 'list',
    cursor => client.listMessages({ limit: 1, ...(cursor ? { cursor } : {}) }));
  for (const message_id of Object.values(messages)) {
    await check('getMessage', 'GetMessageSuccess', message_id, () => client.getMessage({ id: message_id }));
  }
  // The page shows a refusal when a document root is gone, so its failure body is checked too.
  await check('getRequirementDocument', 'GetRequirementDocumentFailure', 'req_missing',
    () => client.getRequirementDocument({ id: 'req_missing' }).then(
      () => { throw new Error('The host read a document for a missing root'); },
      () => undefined,
    ));
  return { failures, summary: Object.entries(counts).map(([operation, count]) => `${operation} ${count}`).join(', ') };
});
if (failures.length) {
  for (const failure of failures) console.error(failure);
  throw new Error(`The renderer validators refused ${failures.length} host responses or fields (${summary} pages)`);
}
console.log(`The renderer validators accepted every host response (${summary} pages): ${binaryArg}`);
