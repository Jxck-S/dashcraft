# Porting BIcraft into DashCraft: playbook for agents

This is the working guide for bringing [BIcraft](https://github.com/digorpeptra/BIcraft) features
into DashCraft. The decision is [ADR-0031](adr/0031-bicraft-port-and-platform-expansion.md).
[AGENTS.md](../AGENTS.md) still applies in full; this file only adds what is specific to the port.
Read both before starting a port wave.

**Goal:** DashCraft becomes a superset of BIcraft and better than it. It should:

- take every BIcraft feature where BIcraft is ahead;
- keep DashCraft's code where we are ahead;
- verify more than BIcraft does;
- run in four modes from one command registry:

| Mode | What the user gets | Network |
|---|---|---|
| **Local** (default) | Open, edit, refresh from local files, save PBIP/PBIT/PBIX, render, export. Works on a plane | None |
| **Own server** | `dashcraft-server`: shared workspaces, sign-in (OIDC/Entra, LDAP), access levels, scheduled refresh, embedding, browser app; Docker, Helm, Kubernetes | Only to the user's server and the sources they configure |
| **Microsoft Fabric** | Workspaces, semantic models and reports as items (definitions as TMDL/PBIR), OneLake, Lakehouse/Warehouse SQL endpoints, Git integration, deployment pipelines | Microsoft endpoints, after sign-in |
| **Power BI service and Microsoft services** | Publish and download (PBIX/PBIP), refresh, the XMLA endpoint (read/write the model), Power BI REST APIs; SharePoint, OneDrive, Azure storage, Dataverse, Kusto, SQL as data sources | Microsoft endpoints, after sign-in |

## 1. Non-negotiables

1. **Attribution from the first commit that copies code.**
   - BIcraft is MIT OR Apache-2.0. We use it under MIT, which requires the copyright and permission notice in every copy.
   - Every push to this public repository is a copy, so the notice cannot wait for a release.
   - A short notice costs nothing. The owner can still add a prominent thank-you at a main release on top of it.
   - The mechanics are in §3. A port PR without them is not mergeable.
2. **Port into our architecture, don't vendor.**
   - Code lands in `pbi-*` crates or in new crates allowed by `cargo xtask layers`.
   - Every capability is a `pbi-ops` registry command first (golden rule 8); the CLI, app, server and MCP stay thin adapters.
   - One model (`pbi-model` `Document` + `Command`), one DAX engine (`pbi-dax`), one M engine (`pbi-m`), one registry. Never run a second copy side by side.
3. **Ours wins where ours is better.** Compare before replacing. Keep DashCraft's code where it:
   - is checked against Power BI Desktop (ADR-0011, ADR-0029): DAX values, M library, TMDL validity, FORMAT, calculation groups, RLS and OLS;
   - is byte-identical on round-trips (TMDL, PBIR, TMSL);
   - is covered by fuzz targets or screen-reader tests.

   Take BIcraft's code only for what is missing or measurably better (faster under `cargo xtask perf`, more correct against ground truth, more formats). Say which in the PR.
4. **Rename everything.**
   - No `bicraft`, `BIcraft` or `BICRAFT_` identifiers, crate names, env variables, annotations, file names, branding, icons, logos, fonts or colours (AGENTS.md §10, ADR-0010).
   - Use `pbi-*` and `dashcraft*`, `DASHCRAFT_*` and `dashcraft.*`.
   - The provenance header and the notices are the only places the name BIcraft appears.
5. **Keep our look.**
   - BIcraft's egui chrome (`crates/ui/src/theme.rs`, `widgets.rs`, `icons.rs`, `backstage.rs`) is itself ported from DeckCraft (storytold/ArtCraft).
   - Take the widget logic if useful, with both notices.
   - Style it as DashCraft's Power BI Desktop-style shell, never like ArtCraft (AGENTS.md §10).
   - Copy nothing from any *Craft repository without a licence.
6. **Golden rules still hold**, as amended by ADR-0031:
   - **Data:** synthetic data only (rules 2 to 4). Check every BIcraft fixture, example and template before copying it. Their `examples/ridgeline-cycles.json` and templates are synthetic by their account; verify it.
   - **Credentials:** keychain only.
   - **Panics:** no panics on untrusted input (rule 7). Network and wire-format parsers count as untrusted input and get fuzz targets.
   - **No script execution** (rule 6, unchanged): don't port BIcraft's R and Python script execution (`crates/scripts`, R/Python steps in Power Query, R/Python visuals) until a new ADR decides sandboxing and consent. Reading R data files is fine; running R is not.
   - **Network (rule 5 as amended):** only in the crates `xtask/src/layers.rs` allows. Only when the user starts it or a server operator configures it. Never in tests.
7. **Verify more than they do.** BIcraft documents that:
   - most of its connectors were tested only against fakes;
   - DirectQuery was never compared with Desktop;
   - the server is a preview.

   For each port, record the validation level in the PR and in `FORMATS.md` or `docs/GAPS.md`:

   | Level | Meaning |
   |---|---|
   | `fake` | Tested against an in-process fake |
   | `container` | Tested against a real server in a local container, in an opt-in CI job, no secrets |
   | `service` | Checked by a person against the real service |
   | `desktop` | Values match Power BI Desktop ground truth |

   Ported tests come along. Computed values (DAX, M, FORMAT, DirectQuery folding, connector type mapping) also get ground-truth cases in `scripts/groundtruth/gen_corpus.py`.

## 2. Wave workflow

One wave ports one subsystem (one row group of §4) on one branch, by one owner (AGENTS.md §6).

1. **Pin.** Record the BIcraft commit:

   ```sh
   gh api repos/digorpeptra/BIcraft/commits/main --jq .sha
   ```

   The playbook baseline is `688fe948a6b41111b88e6b553aa31bd065201773` (2026-12-23, v0.13.0). Clone into `target/tmp/bicraft/` (gitignored, never the repository tree) and check out the pinned SHA.
2. **Read their notes.** Before copying, read BIcraft's `ATTRIBUTION.md` entry for the crate: what the crate itself derives from (Microsoft MIT code and schemas, DeckCraft, d3, Lucide, CLDR, fonts, our own DashCraft code).
3. **Inventory.** List the files, public API, tests and fixtures. Map each feature to the DashCraft crate and registry command it becomes, and note what DashCraft already has. Put the mapping in the PR description.
4. **Port.** Copy, then adapt:
   - Errors become `thiserror` enums of the target crate.
   - `unwrap`, `expect`, indexing and unchecked arithmetic on input become checked code.
   - Async engine entry points take a `CancellationToken`.
   - New dependencies go through the orchestrator (rule 10) and `cargo deny check`.
5. **Attribute** (§3) in the same commit as the code.
6. **Test.** Port their tests and add ours:
   - registry tests through `Registry::execute`;
   - round-trips;
   - Acme Outfitters expected values;
   - fuzz targets for new parsers;
   - ground-truth cases for computed values;
   - perf scenarios for engine work.
7. **Gate.** Run the AGENTS.md §7 gates for every touched crate: fmt, clippy `-D warnings`, tests, `cargo xtask layers`, `cargo deny check` and `python3 scripts/license-inventory.py --check`. For app work, also run the app gates. Run `cargo xtask perf` for engine work.
8. **Document.**
   - Regenerate `docs/COMMANDS.md`.
   - Update `FORMATS.md`, `docs/VISUALS.md`, `docs/GAPS.md` (with the validation level), `docs/ROADMAP.md`, `CHANGELOG.md` `[Unreleased]` and `docs/DEVLOG.md`.
   - The DEVLOG entry names the BIcraft SHA.
   - Mark the row of §4 below as ported.
9. **Re-sync later.** BIcraft keeps moving. To bring a ported crate forward, diff their crate between the pinned SHA and the new one:

   ```sh
   git -C target/tmp/bicraft diff <old>..<new> -- crates/<crate>
   ```

   Port the relevant hunks and bump the SHA in the header and notices.

## 3. Attribution mechanics

Do all three in the commit that first copies BIcraft code. They follow the existing pattern of
`THIRD_PARTY_NOTICES.md`: an entry with the exact copyright line, and the shared MIT text in its §6.

1. **`THIRD_PARTY_NOTICES.md` entry.** The hand-written subsection "BIcraft" is in §4 "Ported code" (placed before §5 "References consulted"), outside the generated `<!-- license-inventory:… -->` blocks so `scripts/license-inventory.py` keeps it. Each wave adds its paths to it. It contains:
   - Source: `https://github.com/digorpeptra/BIcraft`, pinned at commit `<sha>`.
   - Licence: "MIT (the project is MIT OR Apache-2.0; used under MIT)", with the notice "Copyright (c) 2026 BIcraft contributors". The MIT text in §6 applies.
   - Use: the DashCraft paths that contain derived code, one line each.
   - Every third-party item that came with it, as its own subsection with its notice: DeckCraft (storytold/ArtCraft), d3 (BSD-3-Clause), Lucide (ISC), Microsoft MIT schemas, BPARules.json or XPress9, CLDR (Unicode-3.0), Natural Earth (public domain). Licences other than MIT get their full text in a file next to the bundled asset, as the fonts' `OFL.txt` does today, or a new section of `THIRD_PARTY_NOTICES.md`.
2. **File header.** Put a provenance header at the top of every file that contains ported code, and keep it on later edits:

   ```rust
   // Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at <sha>,
   // MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
   ```

   For a file that also carries DeckCraft or other upstream code, add that line too.
3. **Bundled assets** (templates, visuals, icons, schemas):
   - List each one in the entry.
   - Licence files that the assets need ship with them. The release workflow already ships `THIRD_PARTY_NOTICES.md` and `THIRD_PARTY_LICENSES.txt` in every artifact. The installers must include any new licence file next to its asset.
   - Fonts keep their OFL Reserved Font Names. Don't ship BIcraft's renamed Carlito ("BIcraft Metric Sans"); we already bundle Carlito and Selawik.

Code BIcraft took from DashCraft (its `crates/data`, `crates/xpress8`, parts of `mlang` such as the M stdlib and formatter) is ours. Porting it back needs no BIcraft notice unless BIcraft changed it. If it did, attribute the changed file.

## 4. Crate map

BIcraft's crates at the baseline SHA, with what each becomes in DashCraft.

- **Merge** means DashCraft already has the subsystem: port only what is missing or better.
- **New** means a new crate. It needs an orchestrator-approved edge in `xtask/src/layers.rs` and `docs/ARCHITECTURE.md`.
- Phase 1 (2026-12-23) read every crate at the baseline: the rows once marked † (inferred from the crate name) now say what the crate does, and the rows it found wrong are corrected. Per-feature scores, gap lists and validation levels are in [GAPS.md §13](GAPS.md#13-bicraft-parity).

### Formats, model and engines (Phase 2)

| BIcraft | DashCraft target | Action |
|---|---|---|
| `tmdl` | `pbi-tmdl` | Merge. Ours is byte-identical and checked against Microsoft's TMDL reader (ADR-0029); take only missing syntax |
| `tmsl` | `pbi-tmsl` | Merge |
| `pbir`, `report` | `pbi-pbir`, `pbi-model` report AST | Merge: missing visual types, properties and schema versions |
| `pbip` | `pbi-core` (PBIP reader/writer) | Merge |
| `pbix`, `opc`, `parts` | `pbi-core` containers and readers | Merge; keep our container caps and zip-slip guard. `pbix`'s `fresh.rs` and `structural.rs` (building and editing a `DataModel`) are ported into `pbi_vertipaq::datamodel` (wave 2b part 2, 2026-12-24) |
| `pbixwriter` | new `pbi-pbix` (L2, beside `pbi-core`) + encoders in `pbi-vertipaq` | **Ported** (wave 2a, 2026-12-23; wave 2b, 2026-12-24): the package writer and loader-rule checker (`pbi-pbix`, with `package.rs` from `opc`): PBIT, a repacked PBIX (model edits written into its `DataModel`), a PBIX built with new data (`pbi_vertipaq::datamodel`, from BIcraft's `pbix` `fresh.rs` and `structural.rs`), thin PBIX; `convert.pbix` modes `repack`, `full` and `thin`. Desktop 2.161 opens the PBIT, the repacked samples and the full Acme Outfitters PBIX and computes the same values (ground truth GT-6). Open: the thin PBIX's Desktop check needs a published model |
| `xpress9` | `pbi-vertipaq` | **Ported** (wave 1, 2026-12-23): the encoder and `DataModel` writer (ADR-0031 lifts "no encoders"); our decoder kept. Byte-identical to Microsoft's C encoder on 30 vectors; re-encodes the committed samples to Desktop's bytes; fuzzed (`xpress9_encode`) |
| `xpress8`, `powerpivot`, `data` | `pbi-vertipaq`, `pbi-core` | Mostly our own code; port back their fixes |
| `abf`, `vertipaq`, `metadata` | `pbi-vertipaq` | **Writers ported** (wave 2b part 1, 2026-12-24): VertiPaq column encoders and `H$`/`R$`/`U$` system tables, the ABF writer and new-backup layout, the `metadata.sqlitedb` writer on `rusqlite` (BIcraft's own SQLite page writer not needed); the readers stay ours |
| `model` | `pbi-model` | Merge: missing TOM objects and properties as `Document` commands |
| `dax`, `daxlang`, DAX evaluation in `engine` | `pbi-dax` | Merge **only** functions or semantics we lack, each with a test in `tests/functions.rs`, a `FUNCTIONS.md` row and ground-truth cases. Our evaluator is the base. BIcraft's `dax` is a validator (type checker, signature catalog scored against Desktop verdicts) and `daxlang` its formula-bar text services; its evaluator is `engine/src/preview_eval*.rs` and `preview_viscalc.rs`. Of the 92 catalog names we lack, BIcraft evaluates about 30; the other 59 (mostly Excel financial functions) are signatures only, so we write them from Microsoft's documentation. **Done** (wave 7, 2026-12-23): 69 functions written from Microsoft's documentation and checked against Desktop 2.161, no BIcraft code copied; visual calculations, `INFO.VIEW.*` and calendar-based week functions stay open |
| `mlang`, M library in `data` (`src/m/lib/`) | `pbi-m` | **Ported** (wave 7, 2026-12-23): 102 of the 152 library functions we lacked outside data access, checked against Desktop's mashup engine (M7.3); `BinaryFormat.*`, the XML table shapes, the WKT structure, the `Uri.*` helpers and the text combiners from BIcraft, the rest from Microsoft's M documentation; the other 50 stay typed unsupported |
| `engine`, `scan`, `mem`, `parquet` | `pbi-engine` | **Partly ported** (wave 8, 2026-12-23): `scan`'s morsel-driven parallel scans (`crates/pbi-engine/src/scan.rs`) for per-key counts, column-filter masks and a typed `SUMX`/`AVERAGEX` kernel in `pbi-dax` (P18, 10M rows: 417 → 44–48 ms). Not ported, no measured gain yet: `engine`'s compressed storage and disk-spilled aggregations (`preview_eval_storage*.rs`, `preview_eval_aggs_disk.rs`) and `mem`'s process-wide memory limit (BIcraft claims 100M rows); port them only when new M17 scenarios show a gain. `engine` also holds BIcraft's DirectQuery (`preview_dq.rs`, Phase 3) and visual runtime (`bvis`, `chart_pack`, `spec_visual`: see `visuals` below) |
| `collation`, `locale` | `pbi-locale` | Merge missing cultures; keep std-only and clean-room tables. BIcraft's `locale` data is generated from CLDR 48 (Unicode-3.0): copying it needs a decision (ROADMAP open items) |
| `rdl` | `pbi-core` RDL reader | Merge (both are outlines) |
| `versions` | `pbi-pbir` and the writers | Merge: one table of the format versions writers emit, watched against Microsoft's published schemas |
| `rdata` | `pbi-connect-file` (Phase 3) | Read-only parser of R's XDR serialization: `.rda`/`.RData` workspaces and single-object `.rds` files, optionally gzipped; extracts data frames and skips other objects; never runs R. Also M `RData.FromBinary` |
| `access`, `sqlite`, `duckdb` | `pbi-connect-file` (Phase 3) | Local-file sources in pure Rust, no network: Access `.mdb`/`.accdb` (Jet 4 and ACE; refuses linked and encrypted databases), SQLite files, DuckDB files (own reader, no native driver) |
| `bpa` | `pbi-core` lint | **Ported** (wave 5, 2026-12-23): `pbi_core::lint::bpa` (the Dynamic LINQ interpreter, object model and regular-expression matcher, with depth, work and size limits added for untrusted rule files) runs Microsoft's 71 rules (`BPARules.json`, MIT, notice carried) and rule files in the same format; registry `model.analyze`, `dashcraft analyze`; `RULES.md` section "Best Practice Analyzer". The rules keep their own ids, apart from LINT001–LINT023 |
| `diff` | `pbi-model` / `pbi-ops` | **Ported** (wave 3, 2026-12-23): three-way **merge** by object of TMDL (`pbi-tmdl::merge`), TMSL and PBIR (`pbi-core::merge_file`), registry `merge.file`, `dashcraft merge` and the git merge driver `dashcraft merge-driver`; our semantic diff (M8) kept |
| `templates` + `assets/templates/` | `pbi-ops` templates + `reference/templates/` | **Ported** (wave 4, 2026-12-23): commands `template.list`/`template.apply`; the 13 templates are BIcraft's CLI output post-processed by `scripts/templates/port_bicraft.py` (English only, French dropped, BIcraft's names and own visuals removed), checked synthetic and embedded in `pbi-ops` |
| `visuals`, `render`, `layout-bb`, BIcraft's visuals in `engine` | `pbi-render` | **Ported** (wave 6a, 2026-12-23: the decomposition tree, the Gantt (`ganttChart` and Microsoft's MIT Gantt, drawn natively) and a key influencers frame; wave 6b, 2026-12-24: their own 14 visuals as DashCraft visual types `dashcraft…` in `pbi_render::visuals::extended`, 220 Format pane properties; BIcraft's `bicraft…` ids are not read). The formatting catalog of every Power BI visual type remains. Merge missing visual types (decomposition tree, key influencers, Gantt, and their 14 own visuals as built-ins under DashCraft names, never running `.pbiviz`), each with a render snapshot and a `docs/VISUALS.md` row. `visuals` is the formatting catalog of every visual type (feeds the Format pane, M19) |
| `view`, `parts` | `dashcraft-server` and the browser build (Phases 4–5) | `view` is a live viewer page on a loopback server pushing session snapshots; `parts` loads the browser app's optional parts (icons, template pictures, languages) on demand |
| `lucide` | `dashcraft-app` icons | Optional; ISC licence notice; we already vendor Fluent UI icons, so prefer those for Desktop look |
| `lsp` | `pbi-ops` language services, `dashcraft lsp` | Merge missing features |
| `mcp` | `pbi-ops` MCP server | Merge missing tools as registry commands |
| `tsbuild` | — | **Excluded** (rule 6): an in-process TypeScript and JavaScript compiler and bundler (strips types, resolves relative imports, bundles to one script) that builds custom-visual code; it runs nothing itself, but it exists only to build `.pbiviz` code |
| `scripts` | — | **Excluded** (rule 6) until a sandboxing ADR |

### Connectors (Phase 3)

`pbi-m` keeps no network code. M reaches sources only through injected resolver traits, like
`BlobResolver` today: a `pbi-m` `SourceResolver` trait for `Sql.Database`, `Web.Contents` and the rest. Connector crates implement those traits and are wired in by `pbi-session`.

**Crate structure**
- One new L1 crate `pbi-connect` holds the shared traits, type mapping, query folding and fake-server test kit.
- Each connector family is a new crate `pbi-connect-<family>` that depends on `pbi-connect`. Only these crates (plus `pbi-net`) may list database drivers, `ureq`/`rustls` and cloud SDKs.

**Behaviour**
- Every connector is off until the user adds the source.
- Credentials are prompted and stored in the keychain.
- Privacy levels apply (M16).

| BIcraft | DashCraft target |
|---|---|
| `http`, `sigv4`, `webdata` | new `pbi-net` (L1: HTTP client, retries, proxy, AWS SigV4) + `Web.Contents` / web data in `pbi-connect-web` |
| `auth`, `ldap` | new `pbi-auth` (L1: OAuth/OIDC with PKCE and device code, Entra ID, LDAP, keychain storage) |
| `env` | DashCraft's app and CLI settings (Phases 5–6), not the server: it reads `BICRAFT_*` variables, the OS settings, state and cache folders and a portable mode; its `env.apply`/`env.check` profiles and `sources rebase` become `pbi-ops` commands |
| `sqlserver`, `postgres`, `mysql`, `oracle`, `db2`, `hana`, `exasol`, `clickhouse`, `trino`, `hive`, `snowflake`, `databricks`, `bigquery`, `athena` | `pbi-connect-sql` (or one crate per driver when dependencies are heavy) |
| `kusto`, `resourcegraph`, `cosmosdb`, `azstorage` | `pbi-connect-azure` |
| `amazons3` | `pbi-connect-aws` |
| `salesforce`, `fhir`, `opensearch`, `deltasharing` | `pbi-connect-saas` (or per family) |
| `duckdb`, `sqlite`, `access`, `parquet` sources | `pbi-connect-file` (local, no network) |

For DirectQuery and query folding, BIcraft never compared results with Desktop. We record Desktop
ground truth for folded queries against a containerised source before claiming parity.

### Server, cloud and deployment (Phase 4)

| BIcraft | DashCraft target |
|---|---|
| server parts of `apps/bicraft-web`, `controller`, `xmla` (server side) | new `dashcraft-server` (L6): HTTP/JSON-RPC and MCP over the registry, sign-in through `pbi-auth`, workspaces, access levels, scheduled refresh, embedding tokens, an XMLA endpoint for Excel and tools |
| `controller` | new `dashcraft-operator` (L6) or a `dashcraft-server` subcommand: a Kubernetes controller that reconciles workspace resources and runs a gateway (sign-in, grants, wake, proxy) over a minimal Kubernetes API client, tested against an in-process fake |
| `deploy/docker`, `deploy/helm`, `deploy/manifests`, `deploy/grafana` | `deploy/` in this repository; images built by the release workflow; no secrets in charts |
| `xmla` (client side) | new `pbi-cloud` (L5): the XMLA endpoint client (TMSL over XMLA) for Power BI Premium/PPU and Fabric |
| — (BIcraft has none or little) | `pbi-cloud`: Power BI REST (publish/import, export, refresh, datasets, reports, workspaces), Fabric REST (item definitions as TMDL/PBIR, Git integration, deployment pipelines), OneLake (ADLS Gen2 API), SharePoint/OneDrive files via Microsoft Graph. Registry commands `cloud.*`, all `agent_safe: false` unless read-only |

Cloud rules:

- Sign-in uses Entra ID through `pbi-auth`. DashCraft's own tokens live in the OS keychain (service `dashcraft`).
- Never read the Azure CLI's or anyone else's token caches (rule 4).
- Tests use a local fake of each REST and XMLA surface, built from Microsoft's public API documentation.
- Live checks are manual, run by the owner against a test tenant, and record only pass or fail. Never record tenant names, IDs, URLs or data (rules 2 and 17).

### User interface (Phase 5)

| BIcraft | DashCraft target |
|---|---|
| `ui`, `apps/bicraft-desktop` | new `dashcraft-desktop` (L6, egui/eframe; binary renamed to `dashcraft-app` when Tauri is retired). Thin adapter over the registry; DashCraft's Desktop-style layout; DeckCraft-derived widget code only with its notice and restyled |
| `apps/bicraft-web` (client) | the same egui app built for `wasm32` and served by `dashcraft-server`, or opening local files in the browser |
| `apps/bicraft-cli` | `dashcraft-cli`: merge missing subcommands as registry adapters |
| translations | `pbi-locale`/app string tables; machine-translated strings are marked unreviewed and need a native-speaker review before release |

**Egui parity checklist** (the Tauri app is retired only when every box is ticked):

- [ ] Every app-only view and every `ops_execute` path of `app/src-tauri` exists in the egui app. `app/docs/desktop-ui-reference.md` is the checklist of Desktop elements.
- [ ] Report canvas: SVG scene graph rendered natively with identical output to `pbi-render`'s PNG (render snapshots), with interaction state (ADR-0006) and authoring.
- [ ] Formula bar with the language services (M7.5), IME input and right-to-left text.
- [ ] Accessibility (ADR-0015):
  - AccessKit names, roles, states and focus order on every control;
  - keyboard-only journeys;
  - contrast and reduced motion;
  - the ADR-0030 screen-reader journeys re-pointed at the egui app. They are paused for now
    ([ci.md](ci.md)) and are not required until they are re-enabled.
- [ ] Recovery, external changes and save conflicts (ADR-0013) behave the same.
- [ ] Perf: startup, open and render are no slower than the Tauri app (new `cargo xtask perf` scenarios).
- [ ] App gates in CI: clippy, tests, and a screenshot or snapshot test of the main views.

Then:
- remove `app/` (Svelte, Node, `tauri-specta` bindings, `ops.gen.ts`);
- move the UI-toolkit allowance in `xtask/src/layers.rs` to the egui crate;
- update the CI `app` job and AGENTS.md §2 and §7.

### Packaging (Phase 6)

Clean up packaging into one release workflow, keeping every artifact we ship today
([packaging.md](packaging.md#what-a-release-contains)).

**Installers**
- Without Tauri's bundler, build installers with a Rust packager (e.g. `cargo-packager`; decide in the wave, `cargo deny` clean).
- Keep the asset names stable:
  - MSI and NSIS EXE on Windows x64, and EXE on arm64;
  - DMG on macOS arm64 and x64;
  - AppImage, deb and rpm on Linux x64 and arm64;
  - the CLI archives, checksums, SBOM and licences.
- Keep file associations, the updater path and the signing hooks.
- Linux packages drop the WebKitGTK dependency.

**From BIcraft**
- Portable zip/tar archives of the desktop app.
- A portable mode: settings next to the binary when a marker file exists.
- Server container images (multi-arch) and Helm charts.

**Remove**
- Duplicated bundle configuration.
- Tauri-specific scripts.
- Anything no workflow uses.

`docs/packaging.md` and `docs/ci.md` are updated in the same wave.

## 5. Phases and order

Phases can overlap when they touch different crates (AGENTS.md §6).

| Phase | Content | Depends on |
|---|---|---|
| 0 | ADR-0031, this playbook | done |
| 1 | Inventory at the pinned SHA: fill the "Action" details and confirm † rows; a GAPS.md section "BIcraft parity" with one row per feature, scored 0–5 | 0; done (2026-12-23) |
| 2 | Formats and engines: PBIX writer and XPress9 encoder, diff/merge, templates, visuals, BPA rules, DAX/M gaps, engine scale | 1 |
| 3 | Connectors: `pbi-net`, `pbi-auth`, `pbi-connect` + families, resolver traits in `pbi-m`/`pbi-session`, privacy levels | 1 |
| 4 | Server and cloud: `dashcraft-server`, embedding, deploy assets; `pbi-cloud` for Fabric, Power BI service, OneLake, Graph | 2 (publish needs PBIX), 3 (auth, net) |
| 5 | egui app beside Tauri, then the browser build, then Tauri retired at parity | 1; benefits from 2–4 |
| 6 | Packaging cleanup | 5 (installers change when Tauri goes); server images with 4 |

Each phase is split into waves of one subsystem each. Each wave gets a ROADMAP item, a GAPS.md row
and a DEVLOG entry.

The playbook's phases line up with [DESKTOP-PLAN.md](DESKTOP-PLAN.md):
- Phase 2's PBIX writer is M27, now in scope.
- Phases 3 and 4 are M30, now in scope, plus the own server and Fabric. Connectors plug into the M16.1 data-source resolver.
- Engine scale is M17.
- Templates and visuals feed M18 to M20.

Where a DESKTOP-PLAN step and a BIcraft port cover the same feature, do it once and tick both.

## 6. Per-wave checklist

Copy into the PR description:

- [ ] BIcraft SHA pinned: `…`; files ported listed with their DashCraft paths
- [ ] Their `ATTRIBUTION.md` entries for these files read; transitive notices identified
- [ ] `THIRD_PARTY_NOTICES.md` entry added or updated (copyright line, SHA, paths, transitive material with their notices)
- [ ] Provenance header on every file with ported code
- [ ] No `bicraft` names, branding, icons, fonts or DeckCraft styling left
- [ ] Capability exposed as `pbi-ops` registry commands with tests through `Registry::execute`; `docs/COMMANDS.md` regenerated
- [ ] Their tests ported; our tests added (round-trip, expected values, snapshots); fixtures verified synthetic
- [ ] New parsers fuzzed; no `unwrap`/`expect`/panics on input; checked arithmetic
- [ ] Computed values: ground-truth cases added (recorded later on Windows if needed)
- [ ] Validation level (`fake`/`container`/`service`/`desktop`) recorded in `FORMATS.md` or `docs/GAPS.md`
- [ ] Network code only in allowed crates; off until the user starts it; no network in tests; credentials in the keychain
- [ ] No script execution
- [ ] `cargo xtask layers` passes (edges approved by the orchestrator), `cargo deny check` clean, licence inventory regenerated
- [ ] fmt, clippy `-D warnings`, tests; perf for engine work; app gates for UI work
- [ ] Docs, CHANGELOG `[Unreleased]`, DEVLOG (with the SHA), the §4 row marked ported
- [ ] Staged-file scan of AGENTS.md §8 clean
