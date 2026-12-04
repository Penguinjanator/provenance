// The command line options of run.mjs, and the files that a run writes.
import { parseArgs } from 'node:util';

export const WAYS = 'HTTP,MCP,CLI';

/** The options of run.mjs from `args`. */
export function readOptions(args) {
  return parseArgs({
    args,
    options: {
      bin: { type: 'string' },
      source: { type: 'string', default: '.' },
      work: { type: 'string' },
      out: { type: 'string', default: 'results.json' },
      reads: { type: 'string', default: '20' },
      writes: { type: 'string', default: '10' },
      ways: { type: 'string', default: WAYS },
      // The ways that call the catalog write operations. The profile workflow uses MCP only, to fit its time limit.
      'route-writes': { type: 'string', default: WAYS },
      filter: { type: 'string', default: '' },
      windows: { type: 'string' },
      // The client counts of the parallel read rows, for example `1,4,16`. Empty: no parallel rows.
      clients: { type: 'string', default: '' },
      'client-seconds': { type: 'string', default: '5' },
    },
  }).values;
}

/** The client counts of `--clients`: positive whole numbers, in the given order. */
export function clientCounts(options) {
  const counts = options.clients.split(',').map(item => item.trim()).filter(Boolean).map(Number);
  for (const count of counts) {
    if (!Number.isInteger(count) || count < 1) {
      throw new Error(`--clients takes positive whole numbers, separated by commas: ${options.clients}`);
    }
  }
  return counts;
}

/** True when the way named `way` calls the catalog write operations. */
export function routesWrites(options, way) {
  return options['route-writes'].split(',').includes(way);
}

/**
 * Adds the process and the time window of one timed call to `list`, for the
 * profile. A result with no process id or no start time adds nothing. `cold`
 * marks the first call of a row.
 */
export function keepWindow(list, way, call, result, { cold = false } = {}) {
  if (result?.pid && result.at !== undefined) {
    list.push({ way, call, pid: result.pid, start: result.at, end: result.at + result.ms, ...(cold ? { cold } : {}) });
  }
}

/**
 * The files of a run as [path, text] pairs. Without --windows, only the results file. The
 * results have the parallel rows only when the run timed them.
 */
export function outputFiles(options, { meta, calls, unmeasured, windows, parallel = [] }) {
  const results = parallel.length ? { meta, calls, unmeasured, parallel } : { meta, calls, unmeasured };
  const files = [[options.out, `${JSON.stringify(results, null, 2)}\n`]];
  if (options.windows) {
    files.push([options.windows, `${JSON.stringify({ meta, windows })}\n`]);
  }
  return files;
}
