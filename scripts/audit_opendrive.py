# /// script
# requires-python = ">=3.11"
# dependencies = ["xmlschema==4.3.2"]
# ///
"""Audit a local OpenDRIVE corpus using the scene CLI and the ASAM 1.9 XSD."""

import argparse
import json
import os
import subprocess
import sys
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path
from tempfile import TemporaryDirectory

import xmlschema
from opendrive_checks import missing_records, semantic_issues


def invoke(cli, *args):
    result = subprocess.run([cli, *args], check=False, text=True, capture_output=True)
    if result.returncode:
        if result.returncode == 2:
            raise ValueError(json.loads(result.stderr)["error"])
        raise RuntimeError(result.stderr or f"CLI exited with {result.returncode}")
    return json.loads(result.stdout)


def schema_issues(schema, path):
    try:
        return [f"{err.path}: {err.reason}" for err in schema.iter_errors(path)]
    except xmlschema.XMLResourceError as err:
        return [str(err)]


def inventory(path):
    """Compare paths, not values. A missing path can also mean normalization."""
    keys = Counter()
    stack = []
    for event, element in ET.iterparse(path, events=("start", "end")):
        if event == "end":
            stack.pop()
            element.clear()
            continue
        stack.append(element.tag)
        name = "/".join(stack)
        keys[name] += 1
        keys.update(f"{name}/@{attribute}" for attribute in element.attrib)
    return keys


def audit(cli, schema, source, temp):
    project = temp / "sample.movara.json"
    output = temp / "exchange.xodr"
    row = {"file": str(source), "stage": "import"}
    if source.suffix == ".xodr":
        row["input_xsd_errors"] = schema_issues(schema, source)
        row["input_semantic_issues"] = list(semantic_issues(source))
    try:
        if source.suffix == ".xodr":
            invoke(cli, project, "import", source)
        else:
            project = source
        row["stage"] = "compile"
        report = invoke(cli, project, "validate")
        row["source_only"] = report["source_only"]
        row["import_warnings"] = report["import_warnings"]
        row["counts"] = {
            k: report[k]
            for k in (
                "roads",
                "junctions",
                "driving_lanes",
                "sidewalks",
                "crosswalks",
                "cross_paths",
                "temporary_layers",
                "signal_controllers",
                "object_references",
                "road_structures",
                "surface_files",
                "object_repeats",
                "railroad_switches",
                "rail_stations",
            )
        }
        if report["temporary_layers"]:
            try:
                row["roadworks"] = invoke(cli, project, "validate-roadworks")
            except ValueError as exc:
                row["roadworks_error"] = str(exc)
        row["stage"] = "export_and_reimport"
        row["export_warnings"] = invoke(
            cli, project, "export-xodr", "--output", output
        )["warnings"]
        row["stage"] = "output_xsd"
        issues = schema_issues(schema, output)
        row["output_semantic_issues"] = list(semantic_issues(output))
        if source.suffix == ".xodr":
            before, after = inventory(source), inventory(output)
            row["output_semantic_issues"].extend(missing_records(before, after))
            row["paths_absent_from_export"] = {
                name: count for name, count in before.items() if name not in after
            }
        if issues:
            row["output_xsd_errors"] = issues
        else:
            row["stage"] = "passed"
    except ValueError as exc:
        row["error"] = str(exc)
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--schema", type=Path, required=True, help="OpenDRIVE_Core.xsd from ASAM 1.9"
    )
    parser.add_argument(
        "--cli", type=Path, default=Path(".cache/target/debug/movara-scene")
    )
    parser.add_argument(
        "paths",
        type=Path,
        nargs="+",
        help="XODR directories, XODR files or Movara projects",
    )
    parser.add_argument(
        "--strict-semantics",
        action="store_true",
        help="Also fail when independent checks find unresolved output issues",
    )
    args = parser.parse_args()
    samples = set()
    for path in args.paths:
        if "archive" in path.parts:
            continue
        if path.is_dir():
            for root, dirs, files in os.walk(path):
                dirs[:] = [name for name in dirs if name != "archive"]
                samples.update(
                    Path(root) / name for name in files if name.endswith(".xodr")
                )
        elif path.is_file() and path.name.endswith((".xodr", ".movara.json")):
            samples.add(path)
        else:
            parser.error(f"Unknown input {path}")
    if not samples:
        parser.error("No OpenDRIVE files found")
    schema = xmlschema.XMLSchema11(args.schema)
    rows = []
    cache = Path(".cache")
    cache.mkdir(exist_ok=True)
    for source in sorted(samples):
        with TemporaryDirectory(dir=cache) as temp:
            row = audit(args.cli.resolve(), schema, source, Path(temp))
        rows.append(row)
        print(f"{row['stage']:22} {source.name}", file=sys.stderr)
    summary = dict(Counter(row["stage"] for row in rows))
    errors = sum("roadworks_error" in row for row in rows)
    counts = {
        side: sum(len(r.get(f"{side}_semantic_issues", [])) for r in rows)
        for side in ("input", "output")
    }
    json.dump(
        {
            "stages": summary,
            "roadworks_errors": errors,
            "semantic_issues": counts,
            "samples": rows,
        },
        sys.stdout,
        indent=2,
        ensure_ascii=False,
    )
    print()
    return int(
        summary.get("passed", 0) != len(rows)
        or errors != 0
        or (args.strict_semantics and counts["output"] > 0)
    )


if __name__ == "__main__":
    sys.exit(main())
