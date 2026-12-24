#!/usr/bin/env python3
"""Port BIcraft's built-in report templates to DashCraft (reference/templates).

BIcraft (https://github.com/digorpeptra/BIcraft, MIT OR Apache-2.0) builds each template by
replaying its command batch (`assets/templates/<id>/en.json`). This script:

1. optionally runs BIcraft's own CLI to replay each batch and save it as a PBIP project
   (`--bicraft-cli`), then
2. copies each project into `reference/templates/<id>/` and post-processes it: English only
   (the fr-FR culture is dropped), BIcraft names removed (theme names, the custom-visual
   packages, the `.gitignore` line of its data cache), BIcraft-only visuals replaced by Power BI
   built-in visuals or dropped, deterministic `.platform` logical ids, and
3. writes `reference/templates/templates.json` from each template's `meta.json`, and
   `reference/templates/expected.json` (rows per table, decoded here from the entered data, and
   the number of measures) for the tests.

Usage (from the repository root; BIcraft cloned at the pinned commit):

    python3 scripts/templates/port_bicraft.py --bicraft <clone> --generated target/tmp/templates-gen \
        [--bicraft-cli <clone-target>/debug/bicraft-cli]

The thumbnails are rendered afterwards with DashCraft (see reference/templates/README.md).
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import re
import shutil
import subprocess
import sys
import uuid
import zlib
from pathlib import Path

BICRAFT_SHA = "688fe948a6b41111b88e6b553aa31bd065201773"

IDS = [
    "retail",
    "sales-pipeline",
    "marketing-campaigns",
    "finance-pnl",
    "saas-metrics",
    "supply-chain",
    "plant",
    "energy",
    "project-portfolio",
    "support",
    "people-analytics",
    "care",
    "charity",
]

CATEGORIES = {
    "sales": "Sales and marketing",
    "finance": "Finance",
    "operations": "Operations",
    "people": "People",
    "public": "Public and non-profit",
}

# Power BI built-in visual types the ported reports may use (`ganttChart` is Desktop's built-in
# Gantt chart, in preview).
BUILT_IN = {
    "textbox", "pageNavigator", "lineChart", "clusteredBarChart", "barChart", "columnChart",
    "clusteredColumnChart", "tableEx", "pivotTable", "slicer", "scatterChart", "funnel",
    "hundredPercentStackedBarChart", "hundredPercentStackedColumnChart", "areaChart",
    "lineClusteredColumnComboChart", "lineStackedColumnComboChart", "image", "ganttChart",
}

LOGICAL_ID_NAMESPACE = uuid.UUID("3d1f4c52-7a0e-5b8e-9c1d-2f6a8e4b7c90")


# --- PBIR helpers ---------------------------------------------------------------------------


def literal(value: str) -> dict:
    return {"expr": {"Literal": {"Value": value}}}


def solid(hex_color: str) -> dict:
    return {"solid": {"color": literal(f"'{hex_color}'")}}


def column(entity: str, prop: str) -> dict:
    return {"Column": {"Expression": {"SourceRef": {"Entity": entity}}, "Property": prop}}


def measure(entity: str, prop: str) -> dict:
    return {"Measure": {"Expression": {"SourceRef": {"Entity": entity}}, "Property": prop}}


def query_ref(field: dict) -> str:
    inner = field.get("Column") or field["Measure"]
    return f"{inner['Expression']['SourceRef']['Entity']}.{inner['Property']}"


def projection(field: dict, display: str | None = None) -> dict:
    inner = field.get("Column") or field["Measure"]
    out = {"field": field, "queryRef": query_ref(field), "nativeQueryRef": inner["Property"]}
    if display:
        out["displayName"] = display
    return out


def gradient(field: dict, low: str, high: str) -> dict:
    def stop(c: str) -> dict:
        return {"color": {"Literal": {"Value": f"'{c}'"}}}

    return {
        "solid": {
            "color": {
                "expr": {
                    "FillRule": {
                        "Input": field,
                        "FillRule": {
                            "linearGradient2": {
                                "min": stop(low),
                                "max": stop(high),
                                "nullColoringStrategy": {
                                    "strategy": {"Literal": {"Value": "'asZero'"}}
                                },
                            }
                        },
                    }
                }
            }
        }
    }


def container_objects(original: dict) -> dict:
    vco = dict(original["visual"].get("visualContainerObjects", {}))
    vco["title"] = [{"properties": {"show": literal("false")}}]
    return vco


def heat_matrix(original, position, rows, cols, value, low, high, hide_values) -> dict:
    sel = {"data": [{"dataViewWildcard": {"matchingOption": 1}}], "metadata": query_ref(value)}
    cell = {"backColor": gradient(value, low, high)}
    if hide_values:
        cell["fontColor"] = gradient(value, low, high)
    font = {"fontSize": literal("8D")}
    return {
        "$schema": original["$schema"],
        "name": original["name"],
        "position": position,
        "visual": {
            "visualType": "pivotTable",
            "query": {
                "queryState": {
                    "Rows": {"projections": [projection(rows)]},
                    "Columns": {"projections": [projection(cols)]},
                    "Values": {"projections": [projection(value)]},
                }
            },
            "objects": {
                "values": [{"properties": font}, {"properties": cell, "selector": sel}],
                "columnHeaders": [{"properties": font}],
                "rowHeaders": [{"properties": font}],
                "subTotals": [
                    {
                        "properties": {
                            "rowSubtotals": literal("false"),
                            "columnSubtotals": literal("false"),
                        }
                    }
                ],
            },
            "visualContainerObjects": container_objects(original),
            "drillFilterOtherVisuals": True,
        },
    }


def bar_chart(original, category, series, *, legend, reference_line=None) -> dict:
    """`series`: (field, display name, colour) per bar series."""
    query = {
        "queryState": {
            "Category": {"projections": [projection(category)]},
            "Y": {"projections": [projection(f, d) for f, d, _ in series]},
        }
    }
    sort = original["visual"].get("query", {}).get("sortDefinition")
    if sort:
        query["sortDefinition"] = sort
    objects = {
        "labels": [{"properties": {"show": literal("true"), "fontSize": literal("8D")}}],
        "legend": [
            {
                "properties": {
                    "show": literal("true" if legend else "false"),
                    "position": literal("'TopRight'"),
                }
            }
        ],
        "valueAxis": [
            {"properties": {"show": literal("false"), "gridlineShow": literal("false")}}
        ],
        "dataPoint": [
            {"properties": {"fill": solid(c)}, "selector": {"metadata": query_ref(f)}}
            for f, _, c in series
        ],
    }
    if reference_line is not None:
        value, colour = reference_line
        objects["y1AxisReferenceLine"] = [
            {
                "properties": {
                    "show": literal("true"),
                    "value": literal(value),
                    "lineColor": solid(colour),
                    "style": literal("'dashed'"),
                },
                "selector": {"id": "1"},
            }
        ]
    return {
        "$schema": original["$schema"],
        "name": original["name"],
        "position": original["position"],
        "visual": {
            "visualType": "clusteredBarChart",
            "query": query,
            "objects": objects,
            "visualContainerObjects": container_objects(original),
            "drillFilterOtherVisuals": True,
        },
    }


def set_text(visual: dict, old: str, new: str) -> None:
    for para in visual["visual"]["objects"]["general"][0]["properties"]["paragraphs"]:
        for run in para["textRuns"]:
            if run.get("value") == old:
                run["value"] = new
                return
    raise SystemExit(f"text run {old!r} not found in {visual['name']}")


# --- Per-template visual changes -------------------------------------------------------------


class Report:
    def __init__(self, root: Path):
        self.root = root
        self.visuals: dict[str, Path] = {}
        for path in root.glob("definition/pages/*/visuals/*/visual.json"):
            self.visuals[path.parent.name] = path

    def find(self, prefix: str) -> str:
        names = [n for n in self.visuals if n.startswith(prefix)]
        if len(names) != 1:
            raise SystemExit(f"{self.root}: visual {prefix} matches {names}")
        return names[0]

    def load(self, prefix: str) -> dict:
        return json.loads(self.visuals[self.find(prefix)].read_text(encoding="utf-8"))

    def save(self, visual: dict) -> None:
        write_json(self.visuals[visual["name"]], visual)

    def drop(self, prefix: str) -> None:
        name = self.find(prefix)
        shutil.rmtree(self.visuals.pop(name).parent)

    def of_type(self, visual_type: str) -> list[str]:
        out = []
        for name, path in self.visuals.items():
            v = json.loads(path.read_text(encoding="utf-8"))
            if v.get("visual", {}).get("visualType") == visual_type:
                out.append(name)
        return sorted(out)


def port_care(report: Report, model: Path) -> list[str]:
    heat = report.load("62506135")
    p = heat["position"]
    position = {**p, "x": 336, "y": 84, "width": 920, "height": 260}
    report.save(
        heat_matrix(
            heat,
            position,
            column("Slot", "Day short"),
            column("Slot", "Hour"),
            measure("Visit", "Arrivals per hour"),
            "#EEF4F8",
            "#1F5682",
            hide_values=True,
        )
    )
    # The day and hour labels drawn around the custom heatmap: the matrix has its own headers.
    for prefix in [
        "b96187d9", "b2860e3d", "42838e7a", "4f2bdd22", "974c37b2", "90e2c05a", "7ec2a7e8",
        "6b02f643", "701caa5d", "c3d546d1", "82cd0a65", "91492e1e", "fc231e85", "4a3ea9bb",
        "f29d9e84",
    ]:
        report.drop(prefix)
    # Weekdays in calendar order on the matrix rows.
    slot = model / "definition" / "tables" / "Slot.tmdl"
    text = slot.read_text(encoding="utf-8")
    anchor = "\t\tsourceColumn: Day short\n"
    if anchor not in text:
        raise SystemExit("care: Slot[Day short] not found")
    write_text(slot, text.replace(anchor, anchor + "\t\tsortByColumn: Day\n"))
    return [
        "Arrivals heatmap (BIcraft spec visual) → matrix (pivotTable) of Slot[Day short] × "
        "Slot[Hour] with a colour scale on [Arrivals per hour]; its 15 day and hour label "
        "text boxes removed; Slot[Day short] sorted by Slot[Day]",
    ]


def port_portfolio(report: Report, model: Path) -> list[str]:
    heat = report.load("c6c13a0c")
    position = {**heat["position"], "x": 446, "y": 506, "width": 390, "height": 166}
    matrix = heat_matrix(
        heat,
        position,
        column("Likelihood", "Likelihood"),
        column("Impact", "Impact"),
        measure("Project", "Open risks"),
        "#F1F0EA",
        "#8EA3C8",
        hide_values=False,
    )
    report.save(matrix)
    for prefix in [
        "9f1e4ac2", "f94ccf1b", "408b2a6a", "8ee8e91c", "585554cd", "b40e510c", "dafe9d30",
        "bea13d98", "f7ecdbc5", "f69f6635", "0975e50e",
    ]:
        report.drop(prefix)
    spec = [n for n in report.of_type("bicraftSpecVisual7F3A9C2E5B1D4E6F8A0C2B4D")]
    for name in spec:
        report.drop(name)
    return [
        "Risk heatmap (BIcraft spec visual) → matrix (pivotTable) of Likelihood × Impact with a "
        "colour scale on [Open risks]; its 11 axis label text boxes removed",
        f"{len(spec)} progress bars under the KPI tiles (BIcraft spec visuals, 20 px high) removed",
        "Gantt chart (`ganttChart`, Desktop's built-in Gantt in preview) kept",
    ]


def port_energy(report: Report, model: Path) -> list[str]:
    report.drop("a87a3394")
    return ["Peak-against-contract bullet (BIcraft bullet, 30 px high) under its KPI tile removed"]


def port_support(report: Report, model: Path) -> list[str]:
    for prefix, value in [("2cb07726", "Reply vs target"), ("432f2f98", "Resolution vs target")]:
        bullet = report.load(prefix)
        report.save(
            bar_chart(
                bullet,
                column("Priority", "Priority"),
                [(measure("Channel", value), None, "#4C3FB0")],
                legend=False,
                reference_line=("1D", "#1B1A2E"),
            )
        )
    note = report.load("b60a5d70")
    set_text(note, "Track: the target · bar: the median", "Bar: the median · dashed line: the target")
    report.save(note)
    return [
        "First-reply and resolution bullets (BIcraft bullet) → clustered bar charts of the median "
        "as a share of its target with a dashed reference line at 100 %; their caption reworded",
    ]


def port_dumbbell(report: Report, prefix, category, entity, start, end, colours) -> None:
    dumbbell = report.load(prefix)
    report.save(
        bar_chart(
            dumbbell,
            column(*category),
            [
                (measure(entity, start[0]), start[1], colours[0]),
                (measure(entity, end[0]), end[1], colours[1]),
            ],
            legend=True,
        )
    )


def port_marketing(report: Report, model: Path) -> list[str]:
    port_dumbbell(
        report,
        "e6ee8bb3",
        ("Channel", "Channel"),
        "Performance",
        ("First touch YTD k", "First touch"),
        ("Last touch YTD k", "Last touch"),
        ("#6E64A8", "#17142B"),
    )
    return ["First- vs last-touch dumbbell (BIcraft dumbbell) → clustered bar chart, two series"]


def port_supply(report: Report, model: Path) -> list[str]:
    port_dumbbell(
        report,
        "f6a22b7c",
        ("Supplier", "Supplier"),
        "PO line",
        ("Promised lead r", "Promised"),
        ("Actual lead r", "Actual"),
        ("#A7B1BC", "#0B7366"),
    )
    return ["Promised vs actual lead time dumbbell (BIcraft dumbbell) → clustered bar chart, two series"]


PORTS = {
    "care": port_care,
    "project-portfolio": port_portfolio,
    "energy": port_energy,
    "support": port_support,
    "marketing-campaigns": port_marketing,
    "supply-chain": port_supply,
}


# --- Generic clean-up ------------------------------------------------------------------------


def write_json(path: Path, value) -> None:
    path.write_bytes((json.dumps(value, indent=2, ensure_ascii=False) + "\n").encode("utf-8"))


def write_text(path: Path, text: str) -> None:
    path.write_bytes(text.encode("utf-8"))


def generate(cli: Path, bicraft: Path, generated: Path) -> None:
    for tid in IDS:
        meta = json.loads((bicraft / "assets/templates" / tid / "meta.json").read_text("utf-8"))
        out = generated / tid
        if out.exists():
            shutil.rmtree(out)
        out.mkdir(parents=True)
        new = {"id": tid, "lang": "en", "as_of": meta["as_of"]}
        # `file.save_as` names the project after the PBIP file.
        name = PBIP_NAMES[tid]
        save = {"path": (out / f"{name}.pbip").resolve().as_posix()}
        subprocess.run(
            [str(cli), "run", "--cmd", f"template.new={json.dumps(new)}", "--cmd",
             f"file.save_as={json.dumps(save)}"],
            check=True,
        )


PBIP_NAMES = {
    "retail": "Retail",
    "sales-pipeline": "Pipeline",
    "marketing-campaigns": "Campaigns",
    "finance-pnl": "Finance",
    "saas-metrics": "SaaS",
    "supply-chain": "SupplyChain",
    "plant": "Plant",
    "energy": "Energy",
    "project-portfolio": "Portfolio",
    "support": "Support",
    "people-analytics": "People",
    "care": "Hospital",
    "charity": "Charity",
}


def logical_id(tid: str, kind: str) -> str:
    return str(uuid.uuid5(LOGICAL_ID_NAMESPACE, f"dashcraft/templates/{tid}/{kind}"))


def port_one(tid: str, src: Path, dst: Path) -> dict:
    name = PBIP_NAMES[tid]
    thumb = dst / "thumb.png"
    thumb_bytes = thumb.read_bytes() if thumb.exists() else None
    if dst.exists():
        shutil.rmtree(dst)
    shutil.copytree(src, dst, ignore=shutil.ignore_patterns("CustomVisuals", ".pbi", "*.png"))
    if thumb_bytes is not None:
        thumb.write_bytes(thumb_bytes)
    report_dir = dst / f"{name}.Report"
    model_dir = dst / f"{name}.SemanticModel"
    changes: list[str] = []

    gitignore = dst / ".gitignore"
    lines = [l for l in gitignore.read_text("utf-8").splitlines() if "bicraft" not in l.lower()]
    write_text(gitignore, "\n".join(lines) + "\n")

    # English only.
    cultures = model_dir / "definition" / "cultures"
    dropped = sorted(p.stem for p in cultures.glob("*.tmdl")) if cultures.exists() else []
    if cultures.exists():
        shutil.rmtree(cultures)
    model_tmdl = model_dir / "definition" / "model.tmdl"
    text = model_tmdl.read_text("utf-8")
    text = re.sub(r"\nref cultureInfo [^\n]*\n", "\n", text).rstrip("\n") + "\n"
    write_text(model_tmdl, text)
    if dropped:
        changes.append(f"translations dropped ({', '.join(dropped)}); English only")

    for kind, folder in (("Report", report_dir), ("SemanticModel", model_dir)):
        platform = folder / ".platform"
        value = json.loads(platform.read_text("utf-8"))
        value["config"]["logicalId"] = logical_id(tid, kind)
        write_json(platform, value)

    # Theme and resource packages.
    report_json = report_dir / "definition" / "report.json"
    report = json.loads(report_json.read_text("utf-8"))
    resources = report_dir / "StaticResources" / "RegisteredResources"
    renames: dict[str, str] = {}
    for theme in resources.glob("BIcraft*.json"):
        new_name = theme.name[len("BIcraft"):]
        value = json.loads(theme.read_text("utf-8"))
        value["name"] = re.sub(r"^BIcraft\s*", "", value["name"])
        write_json(resources / new_name, value)
        theme.unlink()
        renames[theme.name] = new_name
    custom = report["themeCollection"].get("customTheme")
    if custom and custom["name"] in renames:
        custom["name"] = renames[custom["name"]]
    packages = []
    for package in report.get("resourcePackages", []):
        if package.get("type") == "CustomVisual":
            changes.append(f"custom-visual package {package['name']} removed")
            continue
        for item in package.get("items", []):
            for key in ("name", "path"):
                item[key] = renames.get(item[key], item[key])
        packages.append(package)
    report["resourcePackages"] = packages

    # Visual replacements.
    rep = Report(report_dir)
    if tid in PORTS:
        changes.extend(PORTS[tid](rep, model_dir))

    # Images nobody references.
    used = ""
    for path in report_dir.glob("definition/**/*.json"):
        if path != report_json:
            used += path.read_text("utf-8")
    for package in packages:
        kept = []
        for item in package.get("items", []):
            if item.get("type") == "Image" and item["name"] not in used:
                (resources / item["path"]).unlink()
                changes.append(f"unused image {item['name']} removed")
                continue
            kept.append(item)
        package["items"] = kept
    write_json(report_json, report)

    # LF line endings, as git checks them out (.gitattributes).
    for path in dst.rglob("*"):
        if path.is_file() and path.suffix != ".png":
            data = path.read_bytes()
            if b"\r\n" in data:
                path.write_bytes(data.replace(b"\r\n", b"\n"))
    # Some generated backgrounds carry an invalid `stroke` (a shadow spec); SVG ignores it, so
    # dropping it draws the same and keeps the files valid.
    for path in sorted(resources.glob("*.svg")):
        text = path.read_text("utf-8")
        fixed, count = re.subn(r' stroke="\(\([^"]*\)\)" stroke-width="[^"]*"', "", text)
        if count:
            write_text(path, fixed)
            changes.append(f"{path.name}: {count} invalid stroke attributes removed")
    check(tid, dst)
    return {"changes": changes}


def check(tid: str, root: Path) -> None:
    for path in root.rglob("*"):
        if path.is_dir():
            continue
        if "bicraft" in path.name.lower():
            raise SystemExit(f"{path}: BIcraft in a file name")
        data = path.read_bytes()
        if b"bicraft" in data.lower():
            raise SystemExit(f"{path}: still mentions BIcraft")
        if path.name == "visual.json":
            v = json.loads(data)
            t = v.get("visual", {}).get("visualType")
            if t not in BUILT_IN:
                raise SystemExit(f"{path}: visual type {t} is not a Power BI built-in")
    for res in (root / f"{PBIP_NAMES[tid]}.Report" / "StaticResources").rglob("*"):
        if res.is_file() and res.suffix not in (".json", ".svg"):
            raise SystemExit(f"{res}: unexpected resource")


def expected(root: Path, tid: str) -> dict:
    """Rows per table (decoded here from the entered data, independently of DashCraft) and the
    number of measures, for the tests."""
    tables: dict[str, int] = {}
    measures = 0
    model = root / tid / f"{PBIP_NAMES[tid]}.SemanticModel" / "definition" / "tables"
    for path in sorted(model.glob("*.tmdl")):
        text = path.read_text("utf-8")
        head = re.match(r"table (?:'((?:[^']|'')*)'|(\S+))", text)
        if head is None:
            raise SystemExit(f"{path}: no table header")
        name = head.group(1).replace("''", "'") if head.group(1) is not None else head.group(2)
        blobs = re.findall(r'Binary\.FromText\("([A-Za-z0-9+/=]*)", BinaryEncoding\.Base64\)', text)
        if len(blobs) != 1:
            raise SystemExit(f"{path}: expected one entered-data blob, found {len(blobs)}")
        rows = json.loads(zlib.decompress(base64.b64decode(blobs[0]), -15))
        tables[name] = len(rows)
        measures += len(re.findall(r"^\tmeasure ", text, flags=re.M))
    return {"tables": tables, "measures": measures}


def manifest(bicraft: Path, out: Path) -> list[dict]:
    entries = []
    for tid in IDS:
        meta = json.loads((bicraft / "assets/templates" / tid / "meta.json").read_text("utf-8"))
        entries.append(
            {
                "id": tid,
                "category": meta["category"],
                "categoryName": CATEGORIES[meta["category"]],
                "name": meta["name"]["en"],
                "description": meta["description"]["en"],
                "pages": meta["pages"]["en"],
                "asOf": meta["as_of"],
                "pbip": f"{PBIP_NAMES[tid]}.pbip",
            }
        )
    return entries


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--bicraft", type=Path, required=True, help="BIcraft clone")
    parser.add_argument("--generated", type=Path, required=True, help="BIcraft's PBIP output")
    parser.add_argument("--bicraft-cli", type=Path, help="replay the batches with this CLI first")
    parser.add_argument(
        "--out", type=Path, default=Path(__file__).resolve().parents[2] / "reference" / "templates"
    )
    args = parser.parse_args()

    head = subprocess.run(
        ["git", "-C", str(args.bicraft), "rev-parse", "HEAD"], capture_output=True, text=True
    ).stdout.strip()
    if head != BICRAFT_SHA:
        print(f"warning: BIcraft is at {head or '?'}, the port is pinned to {BICRAFT_SHA}")
    if args.bicraft_cli:
        generate(args.bicraft_cli, args.bicraft, args.generated)

    report = {}
    for tid in IDS:
        src = args.generated / tid
        if not src.is_dir():
            raise SystemExit(f"{src} missing: run with --bicraft-cli first")
        report[tid] = port_one(tid, src, args.out / tid)
        for change in report[tid]["changes"]:
            print(f"{tid}: {change}")
    entries = manifest(args.bicraft, args.out)
    write_json(
        args.out / "templates.json",
        {"source": {"project": "BIcraft", "commit": BICRAFT_SHA}, "templates": entries},
    )
    write_json(args.out / "expected.json", {tid: expected(args.out, tid) for tid in IDS})
    total = sum(
        p.stat().st_size for tid in IDS for p in (args.out / tid).rglob("*") if p.is_file()
    )
    print(f"{len(IDS)} templates, {total} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
