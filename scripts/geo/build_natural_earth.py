#!/usr/bin/env python3
"""Distill public-domain Natural Earth GeoJSON files into compact TSV assets.

Sources (https://github.com/nvkelso/natural-earth-vector, Public Domain):
  - ne_110m_admin_0_countries.geojson
  - ne_110m_admin_1_states_provinces.geojson
  - ne_10m_populated_places_simple.geojson
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
from typing import Iterable


def sanitize(text: object) -> str:
    return " ".join(str(text or "").replace("\t", " ").replace("|", " ").split())


def quantize_ring(ring: Iterable[list[float]]) -> str:
    pts: list[tuple[int, int]] = []
    for coord in ring:
        if len(coord) < 2:
            continue
        x = max(-18000, min(18000, round(float(coord[0]) * 100.0)))
        y = max(-9000, min(9000, round(float(coord[1]) * 100.0)))
        if not pts or pts[-1] != (x, y):
            pts.append((x, y))
    if len(pts) > 1 and pts[0] == pts[-1]:
        pts.pop()
    if len(pts) < 3:
        return ""
    return ";".join(f"{x},{y}" for x, y in pts)


def extract_rings(geom: dict) -> list[str]:
    gtype = geom.get("type")
    coords = geom.get("coordinates") or []
    if gtype == "Polygon":
        polys = [coords]
    elif gtype == "MultiPolygon":
        polys = coords
    else:
        return []
    rings: list[str] = []
    for poly in polys:
        for ring in poly:
            q = quantize_ring(ring)
            if q:
                rings.append(q)
    return rings


def poly_label_point(geom: dict) -> tuple[int, int]:
    rings = extract_rings(geom)
    if not rings:
        return (0, 0)
    xs, ys = [], []
    for part in rings[0].split(";"):
        sx, sy = part.split(",")
        xs.append(int(sx))
        ys.append(int(sy))
    return ((min(xs) + max(xs)) // 2, (min(ys) + max(ys)) // 2)


EXTRA_COUNTRY_ALIASES: dict[str, list[str]] = {
    "ZAF": ["South African Republic"],
    "BIH": ["Bosnia"],
    "CZE": ["Czech Republic"],
    "USA": ["United States", "U.S.", "U.S.A."],
    "GBR": ["UK", "U.K.", "Great Britain"],
    "RUS": ["Russian Federation"],
    "KOR": ["Korea", "Republic of Korea"],
    "PRK": ["North Korea", "DPRK"],
    "ARE": ["UAE", "U.A.E."],
    "TUR": ["Türkiye", "Turkiye"],
    "VNM": ["Vietnam"],
    "COD": ["DR Congo", "DRC", "Congo-Kinshasa"],
    "COG": ["Republic of the Congo", "Congo-Brazzaville"],
    "CIV": ["Ivory Coast", "Cote d'Ivoire"],
    "MKD": ["Macedonia", "FYROM"],
    "SWZ": ["Swaziland"],
    "MMR": ["Burma"],
    "LAO": ["Laos"],
    "SYR": ["Syria"],
    "IRN": ["Iran"],
    "BOL": ["Bolivia"],
    "VEN": ["Venezuela"],
    "TZA": ["Tanzania"],
    "BRN": ["Brunei"],
    "MDA": ["Moldova"],
}


def build_countries(src: Path, dst: Path) -> tuple[int, int]:
    data = json.loads(src.read_text(encoding="utf-8"))
    entries = []
    reserved: set[str] = set()
    for ft in data["features"]:
        pr = ft["properties"]
        rings = extract_rings(ft["geometry"])
        if not rings:
            continue
        name = sanitize(pr.get("NAME") or pr.get("ADMIN"))
        iso2 = sanitize(pr.get("ISO_A2_EH") or pr.get("ISO_A2"))
        iso3 = sanitize(pr.get("ISO_A3_EH") or pr.get("ISO_A3") or pr.get("ADM0_A3"))
        if iso2 == "-99":
            iso2 = ""
        if iso3 == "-99":
            iso3 = ""
        lx = pr.get("LABEL_X")
        ly = pr.get("LABEL_Y")
        if isinstance(lx, (int, float)) and isinstance(ly, (int, float)):
            cx, cy = round(lx * 100.0), round(ly * 100.0)
        else:
            cx, cy = poly_label_point(ft["geometry"])
        for primary in (name, iso2, iso3):
            if primary:
                reserved.add(primary.lower())
        entries.append((pr, iso2, iso3, name, cx, cy, rings))

    lines: list[str] = []
    for pr, iso2, iso3, name, cx, cy, rings in entries:
        aliases: list[str] = []
        # Exclude SOVEREIGNT/POSTAL so territories and single-letter codes cannot collide
        # with canonical country names or ISO-2 codes.
        for key in ("NAME_LONG", "ADMIN", "BRK_NAME", "ABBREV"):
            val = sanitize(pr.get(key))
            vl = val.lower()
            if len(val) > 1 and val != "-99" and vl not in reserved:
                reserved.add(vl)
                aliases.append(val)
        for extra in EXTRA_COUNTRY_ALIASES.get(iso3, []):
            el = extra.lower()
            if el not in reserved:
                reserved.add(el)
                aliases.append(extra)

        lines.append(
            "\t".join(
                [
                    iso2,
                    iso3,
                    name,
                    str(cx),
                    str(cy),
                    "|".join(aliases),
                    "|".join(rings),
                ]
            )
        )
    text = "\n".join(lines) + "\n"
    dst.write_text(text, encoding="utf-8")
    return (len(lines), len(text.encode("utf-8")))


def build_states(src: Path, dst: Path) -> tuple[int, int]:
    data = json.loads(src.read_text(encoding="utf-8"))
    lines: list[str] = []
    for ft in data["features"]:
        pr = ft["properties"]
        rings = extract_rings(ft["geometry"])
        if not rings:
            continue
        postal = sanitize(pr.get("postal"))
        iso = sanitize(pr.get("iso_3166_2"))
        name = sanitize(pr.get("name"))
        lx = pr.get("longitude")
        ly = pr.get("latitude")
        if isinstance(lx, (int, float)) and isinstance(ly, (int, float)):
            cx, cy = round(lx * 100.0), round(ly * 100.0)
        else:
            cx, cy = poly_label_point(ft["geometry"])
        lines.append("\t".join([postal, iso, name, str(cx), str(cy), "|".join(rings)]))
    text = "\n".join(lines) + "\n"
    dst.write_text(text, encoding="utf-8")
    return (len(lines), len(text.encode("utf-8")))


def build_places(src: Path, dst: Path) -> tuple[int, int]:
    data = json.loads(src.read_text(encoding="utf-8"))
    rows: list[tuple[int, int, str, str, str, str, str, int, int]] = []
    for ft in data["features"]:
        pr = ft["properties"]
        name = sanitize(pr.get("name"))
        ascii_name = sanitize(pr.get("nameascii"))
        if not name and not ascii_name:
            continue
        adm1 = sanitize(pr.get("adm1name"))
        country = sanitize(pr.get("adm0name"))
        iso2 = sanitize(pr.get("iso_a2"))
        if iso2 == "-99":
            iso2 = ""
        lat = pr.get("latitude")
        lon = pr.get("longitude")
        if not isinstance(lat, (int, float)) or not isinstance(lon, (int, float)):
            continue
        rank = int(pr.get("scalerank") if pr.get("scalerank") is not None else 99)
        pop = int(pr.get("pop_max") if pr.get("pop_max") is not None else 0)
        rows.append(
            (
                rank,
                -pop,
                name or ascii_name,
                "" if ascii_name == name else ascii_name,
                adm1,
                country,
                iso2,
                round(lon * 100.0),
                round(lat * 100.0),
            )
        )
    rows.sort()
    lines: list[str] = []
    seen_keys: set[tuple[str, str, str]] = set()
    for _, _, name, ascii_name, adm1, country, iso2, x, y in rows:
        key = (name.lower(), adm1.lower(), iso2.lower())
        if key in seen_keys:
            continue
        seen_keys.add(key)
        lines.append("\t".join([name, ascii_name, adm1, country, iso2, str(x), str(y)]))
    text = "\n".join(lines) + "\n"
    dst.write_text(text, encoding="utf-8")
    return (len(lines), len(text.encode("utf-8")))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--src", type=Path, required=True, help="Directory with Natural Earth GeoJSON files")
    parser.add_argument("--dst", type=Path, required=True, help="Output asset directory")
    args = parser.parse_args()
    args.dst.mkdir(parents=True, exist_ok=True)
    c_n, c_b = build_countries(args.src / "countries.geojson", args.dst / "countries.tsv")
    s_n, s_b = build_states(args.src / "states.geojson", args.dst / "us_states.tsv")
    p_n, p_b = build_places(args.src / "places10.geojson", args.dst / "places.tsv")
    print(f"countries: {c_n} ({c_b / 1024:.1f} KiB)")
    print(f"us_states: {s_n} ({s_b / 1024:.1f} KiB)")
    print(f"places:    {p_n} ({p_b / 1024:.1f} KiB)")
    print(f"total:     {(c_b + s_b + p_b) / 1024:.1f} KiB")


if __name__ == "__main__":
    main()
