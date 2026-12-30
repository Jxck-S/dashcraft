# Report templates

Thirteen ready-made Power BI projects (PBIP: a TMDL semantic model and a PBIR report with its
theme and page backgrounds) on synthetic data. `template.list` lists them and `template.apply`
writes one into a folder (`crates/pbi-ops/src/commands/template.rs`); `crates/pbi-ops/build.rs`
embeds every project folder in the binary, so nothing here is read at run time. It skips Desktop's
`.pbi/` caches and fails the build on any other file type than `.gitignore`, `.json`, `.pbip`,
`.pbir`, `.pbism`, `.platform`, `.svg` and `.tmdl` (plus the `thumb.png` it leaves out).

## Provenance

- Ported from [BIcraft](https://github.com/digorpeptra/BIcraft) (MIT OR Apache-2.0, Copyright (c)
  2026 BIcraft contributors) at commit `688fe948a6b41111b88e6b553aa31bd065201773`, under
  [ADR-0031](../../docs/adr/0031-bicraft-port-and-platform-expansion.md) and
  [docs/PORTING-BICRAFT.md](../../docs/PORTING-BICRAFT.md); the notice is in
  [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md). BIcraft builds each template by
  replaying a command batch (`assets/templates/<id>/en.json`); the projects here are its output,
  post-processed by `scripts/templates/port_bicraft.py` (below).
- BIcraft's `SOURCE.txt` for each template says it is BIcraft's own work: synthetic data for a
  fictional organisation, with its model, measures, theme and pages; backgrounds and icons drawn
  in code; nothing from Power BI Desktop, its samples, themes or images, or anyone else's report.
  Every text box, table and value was reviewed before the port: invented names (products,
  suppliers such as `S-04 Bearings`, projects, agents, funds), no real organisation, person,
  place of a real company, URL or e-mail address.
- The data is entered in M (`Table.FromRows` of a deflated JSON blob, as Power BI Desktop's Enter
  data writes it), so every project refreshes offline, with no file or network access.

## Templates

| id | Name | Project | Category | Pages | Rows | Data to |
|---|---|---|---|---|---|---|
| `retail` | Retail executive | `Retail.pbip` | Sales and marketing | Overview, Stores | 6,356 | 2026-11-30 |
| `sales-pipeline` | Sales pipeline | `Pipeline.pbip` | Sales and marketing | Pipeline, Forecast | 5,081 | 2026-11-30 |
| `marketing-campaigns` | Marketing campaigns | `Campaigns.pbip` | Sales and marketing | Performance, Channel mix | 361 | 2026-11-30 |
| `finance-pnl` | Finance P&L | `Finance.pbip` | Finance | Profit and loss, Budget vs actual | 4,361 | 2026-11-30 |
| `saas-metrics` | SaaS metrics | `SaaS.pbip` | Finance | Recurring revenue, Cohorts | 9,099 | 2026-11-30 |
| `supply-chain` | Supply chain | `SupplyChain.pbip` | Operations | Operations, Suppliers | 4,159 | 2026-11-30 |
| `plant` | Plant performance | `Plant.pbip` | Operations | Line performance, Downtime and quality | 3,132 | 2026-11-27 |
| `energy` | Energy and utilities | `Energy.pbip` | Operations | Consumption, Cost and carbon | 6,999 | 2026-11-30 |
| `project-portfolio` | Project portfolio | `Portfolio.pbip` | Operations | Schedule, Budget and risks | 1,024 | 2026-11-30 |
| `support` | Customer support | `Support.pbip` | Operations | Service levels, Queue and team | 19,499 | 2026-11-29 |
| `people-analytics` | People analytics | `People.pbip` | People | Our people, Why people leave | 1,384 | 2026-11-30 |
| `care` | Hospital operations | `Hospital.pbip` | Public and non-profit | Emergency, Beds and flow | 18,010 | 2026-11-30 |
| `charity` | Donations and grants | `Charity.pbip` | Public and non-profit | Donations, Grants and funds | 24,254 | 2026-11-30 |

## Files

| Path | What |
|---|---|
| `<id>/` | The project (`.pbip`, `*.Report/`, `*.SemanticModel/`, `.gitignore`), written as is by `template.apply` |
| `<id>/thumb.png` | The first page rendered by DashCraft at 320×180 (not part of the project, not embedded) |
| `templates.json` | The manifest `template.list` returns (from BIcraft's `meta.json`, English) |
| `expected.json` | Rows per table and the number of measures, decoded from the entered data by `scripts/templates/port_bicraft.py` (independently of DashCraft); `crates/pbi-ops/tests/templates.rs` asserts them |

## What changed from BIcraft's output

- **All**: English only (the `fr-FR` culture and its translations are dropped); the themes lose
  BIcraft's name (file and `name`); the custom-visual packages and the `.gitignore` line of
  BIcraft's data cache are removed; the committed `.platform` logical ids are deterministic (UUIDv5
  of `dashcraft/templates/<id>/<Report|SemanticModel>`), and `template.apply` replaces them with
  fresh ones in every project it writes, as Desktop does for a new project; LF line endings.
- BIcraft's own visuals (not Power BI visuals) are replaced by built-in ones or dropped:
  - `care`: the arrivals heatmap becomes a matrix of `Slot[Day short]` × `Slot[Hour]` with a
    colour scale on `[Arrivals per hour]` (values hidden); its 15 day and hour label text boxes
    are removed and `Slot[Day short]` is sorted by `Slot[Day]`.
  - `project-portfolio`: the risk heatmap becomes a matrix of `Likelihood` × `Impact` with a
    colour scale on `[Open risks]`; its 11 label text boxes and nine 20-pixel progress bars are
    removed. The Gantt chart stays: `ganttChart` is Power BI Desktop's built-in Gantt (preview).
  - `support`: the two bullet charts become clustered bar charts of the median against the
    target with a dashed 100 % target line; their caption says so.
  - `marketing-campaigns`, `supply-chain`: the dumbbell charts become clustered bar charts with
    two series (first and last touch; promised and actual lead time).
  - `energy`: one bullet chart is dropped.
- `support`: two page backgrounds had invalid `stroke` attributes, which SVG ignores; they are
  removed (same drawing).

## Regenerate

From the repository root, with BIcraft cloned at the commit above into `target/tmp/bicraft`:

```sh
(cd target/tmp/bicraft && cargo build -p bicraft-cli --target-dir ../bicraft-target)
python3 scripts/templates/port_bicraft.py --bicraft target/tmp/bicraft \
  --generated target/tmp/templates-gen --bicraft-cli target/tmp/bicraft-target/debug/bicraft-cli
```

`--bicraft-cli` replays each `en.json` batch (`template.new`, then `file.save_as` to a PBIP) into
`--generated`; without it the script post-processes an existing `--generated` folder. The script
checks that no file name or content mentions BIcraft and that every visual is a Power BI
built-in, then writes `templates.json` and `expected.json`.

Thumbnails, rendered by DashCraft (deterministic PNG, bundled fonts only):

```sh
for d in reference/templates/*/; do
  cargo run -q -p dashcraft-cli -- render "$(ls "$d"*.pbip)" --page 1 --png "${d}thumb.png" \
    --scale 0.25 --now 2026-11-30T00:00:00Z --force
done
cargo test -p pbi-ops --test templates
```

## Known gaps

- The KPI tiles are text boxes with dynamic values (Power BI's "+ Value"), which DashCraft's
  renderer does not draw yet: their numbers are blank in DashCraft renders and the thumbnails.
- DashCraft draws no reference (constant) lines yet, and no glyph for the ▲ ▼ ■ ━ ╍ characters
  some labels use (missing from the bundled fonts).
- The data stops at each template's "data to" date; it is not shifted to the last complete month.
