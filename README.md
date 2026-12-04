# Provenance

Provenance is a tool for building requirements traceability, from source to requirement to rule. A Rule is an atomic behavioural obligation that can exist before its implementation. A `// @provenance rule: rule_id` comment above production code binds that code to the Rule and adds no package to the application. A test binds evidence with a comment or with a `verifies` helper from a development dependency. See [Rule bindings](docs/rule-bindings.md).

[![Demo of Provenance: project documents become a graph of Requirements and Rules, the agent asks questions, the person approves each Rule in the review pane, the Rules become tickets, rule and verifies annotations link the code to the Rules, and the coverage scan reports what is implemented, what is verified, and the gaps](https://raw.githubusercontent.com/quality-sh/provenance/main/docs/media/demo-preview.webp)](https://raw.githubusercontent.com/quality-sh/provenance/main/docs/media/demo.mp4)

### Installation

Install and initialize Provenance in a TypeScript project:

```sh
npx --yes @quality-sh/create-provenance
```

The initializer detects npm, pnpm, Yarn, Bun, Deno, or Nub. It installs
`@quality-sh/provenance` as an exact development dependency, creates the
default scope, validates the state, and ignores `.provenance/cache/`.

Install and initialize Provenance in an existing Rust project:

```sh
cargo install provenance-cli
cargo provenance init
```

The Cargo initializer finds the current workspace, adds `provenance-sdk` at the
CLI version as a development dependency, creates the default scope, validates
the state, and ignores `.provenance/cache/`. In a workspace with multiple packages, use `cargo
provenance init --package <name>`.

For a TypeScript project, run:

```sh
npx --yes @quality-sh/create-provenance
```

The TypeScript initializer detects npm, pnpm, Yarn, Bun, Deno, or Nub.

To build the CLI from this source tree:

```sh
cargo build --release -p provenance-cli --features scanner
```

The binaries land at `target/release/provenance` and
`target/release/cargo-provenance`. Put them on your PATH.

Development builds and tests retain file and line information for backtraces.
For full variable inspection in a debugger, use
`CARGO_PROFILE_DEV_DEBUG=2 cargo build` or
`CARGO_PROFILE_TEST_DEBUG=2 cargo test`. See the
[operation generation guide](tools/operation-codegen/README.md) before a workspace build.

For parallel test execution, install [cargo-nextest](https://nexte.st/docs/installation/)
and run `cargo nextest run --workspace --all-features`. Run
`cargo test --workspace --all-features --doc` for doctests. The repository
configuration serializes PDF onboarding and limits tests that invoke Cargo.
CI uses the `ci` profile with eight test slots. Ordinary `cargo test`
continues to work.

### Quick start

```sh
# install the development dependency and set up the repository
npx --yes @quality-sh/create-provenance

# put something in the graph
npx @quality-sh/provenance req_exports create \
  --type requirement --scope default \
  --statement "The system must complete each export in one minute."

# see where things stand
npx @quality-sh/provenance prime
```

### Essential commands

| Command | What it does |
| --- | --- |
| `provenance prime` | Introduces Provenance domain concepts and agent actions |
| `provenance check` | Validate the state files |
| `provenance materialize` | Rebuild the SQLite query cache |
| `provenance pull --project <project address>` | Copy the graph of a hosted project; reads and `check --bindings` run on the copy, and the CLI refuses writes to it |
| `provenance <requirement> get --view children` | Show the records below a requirement |
| `provenance <rule> trace` | Walk a Rule back to its Requirement, any producing Resolution, and its Sources |
| `provenance api proposals --scope default --query exclude_terminal=true` | List proposals that do not have a terminal disposition |
| `provenance review --repo . --repository-id local --scope default` | Serve the review page for the working-copy graph on a local host |
| `provenance check --bindings` | Check bindings and report active Rules with no implementation or verification |
| `provenance statement-checks create --statement "<statement>" --format json` / `provenance api authoring-changes --method post --input -` / `provenance api verification-runs` | ASD-STE100 statement preflight, typed desired state, and callback evidence protocol |
| `provenance api rules --query query=stale --query base=main` | Report Rules with evidence paths that changed after `main` |
| `provenance skills install` | Install the bundled agent skills (`provenance-shaping`, `provenance-fork-tournament`, `provenance-swarm-backtrace`, `provenance-grounded-writing`) |

The repository uses the `skills/<name>/SKILL.md` layout, so the bundled skills can also
be installed through the skills.sh ecosystem with `npx skills add quality-sh/provenance`.

Each bundled skill has one tracked source in `skills/`. Crate-local copies are
package outputs. Before Cargo package or publish commands, run
`node tools/skills/prepare.mjs`. The shared generation command also prepares
these files. See [bundled skill preparation](tools/skills/README.md).

### Documentation

- [Shaping](docs/shaping.md), the refinement method and how agent sessions run it
- [CLI](docs/cli.md), the full command surface
- [Rule bindings](docs/rule-bindings.md), how Rust, TypeScript, and other code binds to a Rule
- [State format](docs/state-format.md) and [cache](docs/cache.md), how storage works
- [TypeScript SDK POC](docs/typescript-sdk-poc.md), typed declarations, Node verification, and findings

Licensed under BUSL-1.1.

ASD-STE100 is owned by ASD and maintained by STEMG. Provenance implements its
own checks against the standard and makes no affiliation, endorsement,
certification, or compliance claim. See the notice section in
[LICENSE](LICENSE).
