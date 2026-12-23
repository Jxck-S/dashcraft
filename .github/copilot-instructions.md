# Copilot instructions for DashCraft

**Read [`AGENTS.md`](../AGENTS.md) first in every session.** It is the canonical guide for every
agent (Copilot, Claude, Codex, …) and for people: project overview, layer map, golden rules,
parallel-agent protocol, build/test commands, fixtures and expected values, how to pick work,
definition of done, dev log, naming and trademark policy. This file only adds Copilot-specific
notes; if the two disagree, `AGENTS.md` wins (and fix the disagreement).

## Quick commands

Run these from the repository root. `dashcraft-app` is a workspace member but is not a default
member, so app checks are explicit.

```sh
cargo fmt --all --check
cargo xtask layers
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --no-fail-fast

# Iterate on one crate or test
cargo clippy -p <crate> --all-targets --no-deps -- -D warnings
cargo test -p <crate> <test_name_filter>
cargo test -p <crate> --test <integration_test> <test_name_filter>

# Run one app test file or an app test filter
(cd app && node --test tests/editing.test.ts)
(cd app && node --test --test-name-pattern=<pattern> tests/editing.test.ts)

# App frontend
cd app && npm run check && npm run build
```

For workspace-specific gates, fixtures, snapshots, performance checks and generated files, follow
[AGENTS.md §7](../AGENTS.md#7-build-test-validate).

The app crate is outside the default Cargo members. Run its checks explicitly with
`cargo clippy -p dashcraft-app --all-targets -- -D warnings` and
`cargo test -p dashcraft-app`; do not require it for every default-member iteration.

## Architecture and extension points

The data path is format detection and safe containers in `pbi-core` → format readers and the
`pbi-model` document → `pbi-session` (M refresh, VertiPaq loading and DAX evaluation) →
`pbi-render` (visual query, DataView, scene graph, SVG/PNG). `pbi-engine` owns Arrow-backed storage
and relationships; `pbi-dax` owns formula semantics. The app and CLI are adapters, not alternate
places for domain behavior.

User-facing capabilities belong in the typed `pbi-ops` command registry first; CLI, app, RPC and
MCP surfaces should execute through it. Dependencies point down the crate layers; put cross-crate
orchestration in `pbi-session` or `pbi-ops`, and update the layer checker and architecture graph
when intentionally adding an edge. Consult `docs/ARCHITECTURE.md` and the relevant ADR before
changing these boundaries.

Preserve format fidelity: unknown fields and source details must round-trip, model edits use
`Document` commands, and unsupported M/DAX returns a typed result rather than failing silently or
crashing. Engine entry points are async and cancellable. New parsers need bounded input handling
and a fuzz target; new DAX functions, visuals, formats and registry commands each have their
documented coverage/catalog update requirements in `AGENTS.md` §8 and `docs/ARCHITECTURE.md`.

## Change scope

- User-facing capabilities start in `pbi-ops`, with camelCase `deny_unknown_fields` parameters,
  JSON-Schema-bearing outputs and metadata. The CLI, app, RPC and MCP surfaces should remain thin
  adapters over `Registry::execute`.
- Mutations use `pbi_model::Command`/undo history; do not mutate model structs directly from
  front-end or CLI code. Preserve unknown fields in format-specific `extra`/CST bags and keep view
  state separate from document state.
- Do not add an upward or cyclic crate dependency. The root
  `[workspace.dependencies]` is orchestrator-owned; a new dependency or edge requires the layer
  checker and architecture documentation to be updated together.
- Keep scratch output and private/performance renders under `target/`. Tests use only synthetic
  Acme Outfitters data or committed/licensed fixtures; optional golden and downloaded files may
  print `SKIP: <file> missing` and must not be committed.
- When changing an operation or DTO, regenerate
  `docs/COMMANDS.md` with `dashcraft commands --markdown`, app registry bindings with
  `cd app && npm run gen:ops`, and app IPC bindings with `cd app && npm run bindings` when IPC
  changed. A registry/DTO change must have a test through `Registry::execute`.

Before finishing a user-visible change, use `AGENTS.md` §8: run the touched-crate gates, update
relevant support matrices and docs, add a `CHANGELOG.md` `[Unreleased]` line, and append a dated
`docs/DEVLOG.md` entry. Before a commit, scan staged names for private fixtures, credentials and
real report data.

## Where to find what

| Topic | Section |
|---|---|
| What DashCraft is (library crates are named `pbi-*`), phases and status | [AGENTS.md §1](../AGENTS.md#1-what-this-is), [docs/ROADMAP.md](../docs/ROADMAP.md) |
| Crates, layers (`cargo xtask layers`), dependency edges, where files live | [AGENTS.md §2](../AGENTS.md#2-layer-map-and-where-things-live) |
| Golden rules (clean-room, no real or internal report data, private data, credentials, offline, no execution, no panics, registry-first, layers, workspace deps, goldens, perf, determinism) | [AGENTS.md §3](../AGENTS.md#3-golden-rules) |
| Architecture decisions (ADR-0001 … 0015, 0017, 0021, 0029 … 0031), crate layers and dependency edges | [AGENTS.md §4](../AGENTS.md#4-architecture-decisions-summary), [docs/adr/](../docs/adr/README.md) |
| Porting BIcraft features (attribution, crate map, phases, checklist) | [docs/PORTING-BICRAFT.md](../docs/PORTING-BICRAFT.md), [ADR-0031](../docs/adr/0031-bicraft-port-and-platform-expansion.md) |
| Coding rules (errors, unknown fields, display names, unsupported M/DAX, async) | [AGENTS.md §5](../AGENTS.md#5-coding-rules) |
| Working next to other agents; disk hygiene | [AGENTS.md §6](../AGENTS.md#6-parallel-agent-protocol) |
| Validation commands, required test kinds, fixtures and expected values | [AGENTS.md §7](../AGENTS.md#7-build-test-validate) |
| Picking work, definition of done, staged-file scan | [AGENTS.md §8](../AGENTS.md#8-picking-work-and-definition-of-done), [docs/GAPS.md](../docs/GAPS.md) |
| Dev log | [AGENTS.md §9](../AGENTS.md#9-dev-log), [docs/DEVLOG.md](../docs/DEVLOG.md) |
| Naming (DashCraft) and trademarks | [AGENTS.md §10](../AGENTS.md#10-naming-and-trademark-policy) |
| Commits and the trailer | [AGENTS.md §11](../AGENTS.md#11-commits) |

## Copilot-specific notes

- **Copilot CLI sessions** keep notes and artifacts in the session-state folder outside the
  repository. Some of those folders contain an `azpbi/` az-login config or MSAL token caches:
  never read them into context, copy them or reference their contents (golden rule 4). Scratch
  output goes under `target/` (for example `target/tmp/`), never the system temp directory and
  never the repository tree.
- **Copilot cloud agent and code review** run on a fresh clone without the optional gitignored
  data (golden images, `reference/samples/downloads/`; AGENTS.md golden rule 3). Tests that
  need it print `SKIP: <file> missing` and pass; that is expected, not a failure. Tests use only
  the synthetic Acme Outfitters example and the licensed public samples (golden rule 2); never
  try to obtain other data or any credential, and never add it to a branch.
- **Sub-agents and parallel waves**: give each sub-agent the files it owns and the gates of
  AGENTS.md §7 for its crate (`cargo clippy -p <crate> --all-targets --no-deps -- -D warnings`,
  `cargo test -p <crate>`); the orchestrator alone edits the root `Cargo.toml`
  `[workspace.dependencies]` and commits each wave.
- **Reviewing a change**, check first for: internal data or credentials in the diff (golden
  rules 2 to 4: real report names, numbers, screenshots or URLs; gitignored paths); new
  `unwrap`/`expect`/indexing on untrusted input; an upward or new cross-layer dependency; a capability added outside `pbi-ops`; a lowered SSIM
  threshold or weakened expected-value assert; perf budgets loosened; missing tests, CHANGELOG
  `[Unreleased]` line, `docs/GAPS.md` row or `docs/DEVLOG.md` entry.
- **Public repository rule** (golden rule 17): this repository is the public
  `github.com/Jxck-S/dashcraft` (MIT OR Apache-2.0); everything committed is published, so review the
  staged diff for internal data before every push.
- **Commit trailer** for every commit Copilot authors:

```
Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>
```
