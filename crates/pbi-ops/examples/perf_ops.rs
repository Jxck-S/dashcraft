//! Performance scenarios of editing and saving, run through `Registry::execute` like the app,
//! `serve` and MCP (see `perf/budgets.toml` and `docs/perf.md`; run them with `cargo xtask perf`):
//!
//! - P09 `edit-measure-requery`: change `Total Sales` of the Acme Outfitters example (refreshed
//!   offline from its CSVs), then re-render the Executive Summary page on the canvas.
//! - P10 `save-pbip-acme`: one measure edit, then `doc.save` into a copy of the example under
//!   `target/tmp/`.
//! - P11 `refresh-acme-end-to-end`: open the example, refresh it from its CSVs and render the
//!   first page of the first report.
//! - P13 `tooltip-page-render`: hover the segments of the Store Performance stacked chart in
//!   turn; `canvas.tooltipPage` queries and renders the Store Tooltip page for each.
//! - P23 `relationship-validate-1m`: `model.relationship.validate` of a relationship whose one
//!   side is a synthetic 1 000 000-row table (the duplicate-key scan of M10.6).
//! - P24 `format-property-rerender`: `report.visual.setProperty` of a chart's title color on the
//!   Executive Summary page (the Format pane's edit), then re-render the page on the canvas.
//! - P25 `calc-column-1m`: `model.column.create` of a calculated column on the synthetic
//!   1 000 000-row table of P23 (M10 acceptance 6), evaluated over every row before it returns.

#[path = "../../../perf/harness.rs"]
mod harness;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use harness::{Args, Outcome, ms_since, sample};
use pbi_ops::{CallerKind, Ctx, Registry, Workspace};
use serde_json::{Value, json};

const ACME: &str = "examples/acme-outfitters";
const TOTAL_SALES: &str = "SUM(Orders[Line Amount])";
/// Same values (BLANK stays BLANK), different text: every edit commits a new revision.
const TOTAL_SALES_EDITED: &str = "SUM(Orders[Line Amount]) * 1.0";

fn main() -> ExitCode {
    harness::main(
        env!("CARGO_MANIFEST_DIR"),
        &[
            ("P09", edit_measure_requery),
            ("P10", save_pbip_acme),
            ("P11", refresh_acme_end_to_end),
            ("P13", tooltip_page_render),
            ("P23", relationship_validate_1m),
            ("P24", format_property_rerender),
            ("P25", calc_column_1m),
        ],
    )
}

/// One workspace driven through the registry with a CLI caller.
struct Ops {
    rt: tokio::runtime::Runtime,
    registry: Registry,
    ws: Workspace,
    ctx: Ctx,
}

impl Ops {
    fn new() -> Result<Self, String> {
        Ok(Self {
            rt: tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?,
            registry: Registry::default_catalog(),
            ws: Workspace::new(),
            ctx: Ctx::new(CallerKind::Cli),
        })
    }

    fn run(&self, id: &str, params: Value) -> Result<Value, String> {
        self.rt
            .block_on(self.registry.execute(&self.ws, id, params, &self.ctx))
            .map_err(|e| format!("{id}: {e}"))
    }

    fn open(&self, pbip: &Path, blob_map: Option<&Path>) -> Result<String, String> {
        let out = self.run(
            "doc.open",
            json!({ "path": pbip, "blobMap": blob_map, "autoRefresh": false }),
        )?;
        out["docId"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "doc.open: no docId".to_owned())
    }

    /// Refreshes every table; returns how many there are.
    fn refresh(&self, doc: &str) -> Result<usize, String> {
        let out = self.run("data.refresh", json!({ "docId": doc }))?;
        if out["ok"] != true {
            return Err(format!("data.refresh failed: {}", out["summary"]));
        }
        Ok(out["tables"].as_array().map_or(0, Vec::len))
    }

    /// Sets `Total Sales` to the edited text (even `i`) or back; `Err` unless the edit
    /// committed.
    fn edit_total_sales(&self, doc: &str, i: usize) -> Result<(), String> {
        let expression = if i.is_multiple_of(2) {
            TOTAL_SALES_EDITED
        } else {
            TOTAL_SALES
        };
        let out = self.run(
            "model.measure.update",
            json!({
                "docId": doc,
                "table": "Orders",
                "measure": "Total Sales",
                "expression": expression,
            }),
        )?;
        if out["changed"] != true {
            return Err("model.measure.update did not change the measure".to_owned());
        }
        Ok(())
    }

    /// Renders a page on the canvas; returns the SVG size in bytes.
    fn canvas(&self, doc: &str, report: Option<&str>, page: Option<&str>) -> Result<usize, String> {
        let out = self.run(
            "canvas.render",
            json!({ "docId": doc, "report": report, "page": page }),
        )?;
        out["svg"]
            .as_str()
            .map(str::len)
            .ok_or_else(|| "canvas.render: no svg".to_owned())
    }
}

/// The example's `.pbip` and `blob-map.json`, or a skip when they are missing.
fn acme(args: &Args) -> Result<(PathBuf, PathBuf), Outcome> {
    let dir = args.reference.join(ACME);
    let (pbip, blob_map) = (dir.join("AcmeOutfitters.pbip"), dir.join("blob-map.json"));
    for path in [&pbip, &blob_map] {
        if !path.exists() {
            return Err(Outcome::missing(path));
        }
    }
    Ok((pbip, blob_map))
}

fn edit_measure_requery(args: &Args) -> Result<Outcome, String> {
    let (pbip, blob_map) = match acme(args) {
        Ok(paths) => paths,
        Err(skip) => return Ok(skip),
    };
    let ops = Ops::new()?;
    let doc = ops.open(&pbip, Some(&blob_map))?;
    ops.refresh(&doc)?;
    let (report, page) = (Some("Overview"), Some("Executive Summary"));
    let svg_bytes = ops.canvas(&doc, report, page)?;
    let (mut edit_ms, mut render_ms) = (Vec::new(), Vec::new());
    let samples = sample(args.warmup, args.iterations, |i| {
        let t = Instant::now();
        ops.edit_total_sales(&doc, i)?;
        let edited = ms_since(t);
        let t = Instant::now();
        ops.canvas(&doc, report, page)?;
        if i >= args.warmup {
            edit_ms.push(edited);
            render_ms.push(ms_since(t));
        }
        Ok(())
    })?;
    Ok(Outcome::ok(samples)
        .with("svg_bytes", svg_bytes)
        .with("edit_median_ms", median(&mut edit_ms))
        .with("render_median_ms", median(&mut render_ms)))
}

fn format_property_rerender(args: &Args) -> Result<Outcome, String> {
    let (pbip, blob_map) = match acme(args) {
        Ok(paths) => paths,
        Err(skip) => return Ok(skip),
    };
    let ops = Ops::new()?;
    let doc = ops.open(&pbip, Some(&blob_map))?;
    ops.refresh(&doc)?;
    let (report, page) = ("Overview", "Executive Summary");
    let visuals = ops.run(
        "report.visuals",
        json!({ "docId": doc, "report": report, "page": page }),
    )?;
    let visual = visuals["visuals"]
        .as_array()
        .and_then(|vs| {
            vs.iter()
                .find(|v| v["visualType"] == "clusteredColumnChart")
                .or_else(|| vs.iter().find(|v| v["visualType"] != "group"))
        })
        .and_then(|v| v["name"].as_str())
        .ok_or("report.visuals: no visual on Executive Summary")?
        .to_owned();
    let svg_bytes = ops.canvas(&doc, Some(report), Some(page))?;
    let (mut edit_ms, mut render_ms) = (Vec::new(), Vec::new());
    let samples = sample(args.warmup, args.iterations, |i| {
        let color = if i.is_multiple_of(2) {
            "#D10A7E"
        } else {
            "#1A2B3C"
        };
        let t = Instant::now();
        ops.run(
            "report.visual.setProperty",
            json!({
                "docId": doc,
                "report": report,
                "page": page,
                "visual": visual,
                "object": "title",
                "property": "fontColor",
                "value": color,
            }),
        )?;
        let edited = ms_since(t);
        let t = Instant::now();
        ops.canvas(&doc, Some(report), Some(page))?;
        if i >= args.warmup {
            edit_ms.push(edited);
            render_ms.push(ms_since(t));
        }
        Ok(())
    })?;
    Ok(Outcome::ok(samples)
        .with("svg_bytes", svg_bytes)
        .with("edit_median_ms", median(&mut edit_ms))
        .with("render_median_ms", median(&mut render_ms)))
}

fn save_pbip_acme(args: &Args) -> Result<Outcome, String> {
    let (pbip, _) = match acme(args) {
        Ok(paths) => paths,
        Err(skip) => return Ok(skip),
    };
    let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let tmp = tempfile::Builder::new()
        .prefix("perf-p10-")
        .tempdir_in(&scratch)
        .map_err(|e| e.to_string())?;
    let source = pbip.parent().ok_or("no example folder")?;
    copy_dir(source, tmp.path())?;
    let ops = Ops::new()?;
    let doc = ops.open(&tmp.path().join("AcmeOutfitters.pbip"), None)?;
    let (mut save_ms, mut written) = (Vec::new(), 0);
    let samples = sample(args.warmup, args.iterations, |i| {
        ops.edit_total_sales(&doc, i)?;
        let t = Instant::now();
        let out = ops.run("doc.save", json!({ "docId": doc }))?;
        let saved = ms_since(t);
        written = out["written"].as_array().map_or(0, Vec::len);
        if written == 0 {
            return Err("doc.save wrote nothing".to_owned());
        }
        if i >= args.warmup {
            save_ms.push(saved);
        }
        Ok(())
    })?;
    Ok(Outcome::ok(samples)
        .with("files_written", written)
        .with("save_median_ms", median(&mut save_ms)))
}

fn refresh_acme_end_to_end(args: &Args) -> Result<Outcome, String> {
    let (pbip, blob_map) = match acme(args) {
        Ok(paths) => paths,
        Err(skip) => return Ok(skip),
    };
    let ops = Ops::new()?;
    let (mut open_ms, mut refresh_ms, mut render_ms) = (0.0, 0.0, 0.0);
    let mut tables = 0;
    let samples = sample(args.warmup, args.iterations, |_| {
        let t = Instant::now();
        let doc = ops.open(&pbip, Some(&blob_map))?;
        open_ms = ms_since(t);
        let t = Instant::now();
        tables = ops.refresh(&doc)?;
        refresh_ms = ms_since(t);
        let t = Instant::now();
        ops.canvas(&doc, None, Some("1"))?;
        render_ms = ms_since(t);
        ops.run("doc.close", json!({ "docId": doc }))?;
        Ok(())
    })?;
    Ok(Outcome::ok(samples)
        .with("tables", tables)
        .with("last_open_ms", open_ms)
        .with("last_refresh_ms", refresh_ms)
        .with("last_render_ms", render_ms))
}

fn tooltip_page_render(args: &Args) -> Result<Outcome, String> {
    let (pbip, blob_map) = match acme(args) {
        Ok(paths) => paths,
        Err(skip) => return Ok(skip),
    };
    let ops = Ops::new()?;
    let doc = ops.open(&pbip, Some(&blob_map))?;
    ops.refresh(&doc)?;
    let at = json!({ "docId": doc, "report": "Stores", "page": "Store Performance" });
    let page = ops.run("canvas.render", at.clone())?;
    let chart = page["visuals"]
        .as_array()
        .and_then(|v| v.iter().find(|v| v["visualType"] == "stackedColumnChart"))
        .and_then(|v| v["name"].as_str())
        .ok_or("no stacked column chart on Store Performance")?
        .to_owned();
    let prefix = format!("{chart}|dataPoint|");
    let hits: Vec<String> = page["hitRegions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| h["id"].as_str())
        .filter(|id| id.starts_with(&prefix))
        .map(str::to_owned)
        .collect();
    if hits.is_empty() {
        return Err("the stacked chart has no data points".to_owned());
    }
    let mut svg_bytes = 0;
    let samples = sample(args.warmup, args.iterations, |i| {
        let mut params = at.clone();
        params["hitId"] = json!(hits[i % hits.len()]);
        let out = ops.run("canvas.tooltipPage", params)?;
        svg_bytes = out["tooltip"]["svg"]
            .as_str()
            .map(str::len)
            .ok_or("canvas.tooltipPage: no tooltip page")?;
        Ok(())
    })?;
    Ok(Outcome::ok(samples)
        .with("points", hits.len())
        .with("svg_bytes", svg_bytes))
}

/// Rows of the synthetic table of P23.
const P23_ROWS: usize = 1_000_000;

/// A standalone TMSL model: `Facts` with `P23_ROWS` rows (`Value` 1…n and `Group`, ten rows
/// per value) and `Keys` with 1 000 rows, both calculated tables, no relationships.
fn p23_model() -> String {
    let column = |name: &str, kind: &str, extra: Value| {
        let mut c = json!({ "name": name, "dataType": "int64", "summarizeBy": "none" });
        if let (Some(c), Some(extra)) = (c.as_object_mut(), extra.as_object()) {
            c.insert("type".to_owned(), json!(kind));
            c.extend(extra.clone());
        }
        c
    };
    let table = |name: &str, rows: usize, columns: Vec<Value>| {
        json!({
            "name": name,
            "columns": columns,
            "partitions": [{
                "name": name,
                "mode": "import",
                "source": { "type": "calculated", "expression": format!("GENERATESERIES(1, {rows}, 1)") }
            }]
        })
    };
    json!({
        "name": "Validate1M",
        "compatibilityLevel": 1601,
        "model": {
            "culture": "en-US",
            "tables": [
                table("Facts", P23_ROWS, vec![
                    column("Value", "calculatedTableColumn", json!({ "sourceColumn": "[Value]" })),
                    column("Group", "calculated", json!({ "expression": "INT(Facts[Value] / 10)" })),
                ]),
                table("Keys", 1_000, vec![
                    column("Value", "calculatedTableColumn", json!({ "sourceColumn": "[Value]" })),
                ]),
            ]
        }
    })
    .to_string()
}

fn relationship_validate_1m(args: &Args) -> Result<Outcome, String> {
    let (_tmp, ops, doc) = p23_document()?;
    // Even: Facts[Value] is unique (valid, no issue); odd: Facts[Group] repeats (REL003 refuses
    // the edit).
    let validate = |i: usize| -> Result<(), String> {
        let unique = i.is_multiple_of(2);
        let one = if unique { "Value" } else { "Group" };
        let out = ops.run(
            "model.relationship.validate",
            json!({
                "docId": doc,
                "edit": {
                    "type": "create",
                    "from": { "table": "Keys", "column": "Value" },
                    "to": { "table": "Facts", "column": one },
                },
            }),
        )?;
        let codes = |key: &str| -> Vec<String> {
            out[key]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|issue| issue["code"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        let expected = if unique {
            out["valid"] == true && codes("errors").is_empty()
        } else {
            out["valid"] == false && codes("errors") == ["REL003"]
        };
        if !expected || !codes("warnings").is_empty() {
            return Err(format!("unexpected result for Facts[{one}]: {out}"));
        }
        Ok(())
    };
    let t = Instant::now();
    validate(0)?;
    let first_ms = ms_since(t);
    let samples = sample(args.warmup, args.iterations, validate)?;
    Ok(Outcome::ok(samples)
        .with("rows", P23_ROWS)
        .with("first_ms", first_ms))
}

/// The P23 model written under `target/tmp/` (removed when the directory guard drops), opened
/// and refreshed; `Facts` checked to hold `P23_ROWS` rows.
fn p23_document() -> Result<(tempfile::TempDir, Ops, String), String> {
    let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let tmp = tempfile::Builder::new()
        .prefix("perf-p23-")
        .tempdir_in(&scratch)
        .map_err(|e| e.to_string())?;
    let bim = tmp.path().join("model.bim");
    std::fs::write(&bim, p23_model()).map_err(|e| format!("{}: {e}", bim.display()))?;
    let ops = Ops::new()?;
    let doc = ops.open(&bim, None)?;
    ops.refresh(&doc)?;
    let rows = ops.run(
        "dax.query",
        json!({ "docId": doc, "query": "EVALUATE ROW(\"n\", COUNTROWS(Facts))" }),
    )?;
    if rows["tables"][0]["rows"][0][0] != json!(P23_ROWS) {
        return Err(format!(
            "Facts has {} rows",
            rows["tables"][0]["rows"][0][0]
        ));
    }
    Ok((tmp, ops, doc))
}

/// The calculated column P25 adds: arithmetic over two columns of the row, as a typical
/// derived column.
const P25_EXPRESSION: &str = "Facts[Value] * 2 + Facts[Group]";

fn calc_column_1m(args: &Args) -> Result<Outcome, String> {
    let (_tmp, ops, doc) = p23_document()?;
    // Adds the column and returns the time it took (the command returns once every row is
    // evaluated and the document published), then undoes it, untimed, so the next call adds it
    // again.
    let add = || -> Result<f64, String> {
        let t = Instant::now();
        let out = ops.run(
            "model.column.create",
            json!({
                "docId": doc,
                "table": "Facts",
                "name": "Derived",
                "expression": P25_EXPRESSION,
            }),
        )?;
        let elapsed = ms_since(t);
        let ok = out["recalculated"]
            .as_array()
            .is_some_and(|r| !r.is_empty() && r.iter().all(|c| c["status"]["state"] == "ok"));
        if out["changed"] != true || !ok {
            return Err(format!("model.column.create: {out}"));
        }
        ops.run("doc.undo", json!({ "docId": doc }))?;
        Ok(elapsed)
    };
    let first_ms = add()?;
    for _ in 0..args.warmup {
        add()?;
    }
    let samples = (0..args.iterations)
        .map(|_| add())
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Outcome::ok(samples)
        .with("rows", P23_ROWS)
        .with("first_ms", first_ms))
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
}
