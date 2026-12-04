# API latency

The `API latency` workflow (`.github/workflows/api-latency.yml`) times each
local API call of a release build. Start it from the Actions page with
workflow_dispatch. It does not run on a pull request or a push.

## What it times

- Each operation of the catalog: each route with each of its query variants,
  reads and writes. The list comes from `provenance api --format json`, so a
  new route is timed with no change to the benchmark. That list has no
  schemas, so the run reads each route again with the filter of its method and
  path (`--filter "GET /rules/{id}"`) to get its query forms and its request
  body schema.
- Each porcelain command from `provenance --help` and its subcommands, and each
  action of `provenance <id> <action>`.
- Each MCP tool and each action of a tool, from `tools/list`.

## Ways in

- HTTP: requests to one `provenance review` host, the way the review page
  calls it.
- CLI: one `provenance` process for each call: `provenance api <path>` for the
  catalog routes, and the porcelain commands.
- MCP: tool calls over standard input and output to one `provenance mcp`
  process. The catalog routes go through the `api` tool.

## Input

The run clones the dispatched commit, so the input is the
`.provenance/state` of that commit. When the state has no record for a read
route, for example no Discussion, the run makes one with the catalog writes
and the report names it. Each way in then copies that clone, so the writes of
one way do not change the input of another.

## Timing

- Cold is the first call after the process starts. Before each HTTP or MCP
  call row, the host restarts.
- Warm is the median (p50) and the nearest-rank p95 of the repeats after the
  cold call: 20 for reads and 10 for writes by default.
- For each write, the read of the record that the write changed is its own
  row (`..., then the first read`). This read includes the projection catch-up.
- A write repeat gets new records to act on before it. That setup is not
  timed.

A call that the run cannot make is not timed. The report lists it with the
reason, for example a route for which the state has no record, or a write
that the store refuses.

## Parallel reads

With `--clients 1,4,16` (the `clients` input of the workflow), the run also
starts one more `provenance review` host and times parallel reads of
`GET /rules/{id}` and `GET /requirements/{id}` on it. For each client count,
that number of clients send the same read for `--client-seconds` (5 by
default); each client sends its next request when its answer comes. The
report gives the requests per second and the p50 and p95 of the answers for
each count. With no `--clients`, the run times no parallel reads, and the
results file has no `parallel` list.

## Files

- `run.mjs` runs the calls and writes `results.json`. With `--windows <file>`,
  it also writes the process id and the time window of each timed call. The
  API profile workflow uses that file (see `tools/profile/README.md`).
  `--route-writes MCP` calls the catalog write operations through MCP only;
  the default is `HTTP,MCP,CLI`. Without `--windows`, the run writes only
  `results.json`.
- `options.mjs` reads the options of `run.mjs`, keeps the time windows and
  names the files that a run writes.
- `report.mjs` ranks the rows, slowest warm p50 first, and writes `report.md`
  and `report.json`. A row is marked when its cold, p50 or p95 time is over
  200 ms.
- `catalog.mjs`, `requests.mjs`, `body.mjs` and `commands.mjs` find the calls
  and their input. `ways.mjs` holds the three clients.

- `fixtures/catalog.json` is a sample of the catalog answers of one provenance
  binary, for `catalog.test.mjs`. `fixtures/capture.mjs` writes it:
  `node tools/api-latency/fixtures/capture.mjs <binary> <repository>`. The file
  is the output of this tool with no change: do not edit it by hand. The sample
  does not follow the contract: a contract change does not need a new capture.
  Capture again only when the tests of the tool need a new form of the answer.
  To test the reader on the catalog of a different binary, give an output file
  as a third argument and set `API_LATENCY_CATALOG` to that file when you run
  `catalog.test.mjs`. CI does this with the CLI that it builds.

Run the unit tests with `node --test tools/api-latency/*.test.mjs`.
