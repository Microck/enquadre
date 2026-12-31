"""Combine complete Blacksmith receipts without selecting or discarding measurements."""

import argparse
import gzip
import json
from pathlib import Path

from gate import (
    ROSTER,
    WINDOWS_RUNS,
    baseline_measurements,
    load_json,
    measurements,
    require,
    validate_windows_series,
)
from receipts import digest


def combine(folder, name, filename):
    paths = sorted(folder.glob(f"*/{filename}"))
    require(len(paths) == WINDOWS_RUNS, f"{name}: expected {WINDOWS_RUNS} receipts in {folder}")
    runs = []
    for path in paths:
        receipt = load_json(path)
        environment = receipt["environment"]
        tool = receipt["tool"]
        require(path.parent.name == environment["vm"]["runner"]["GITHUB_RUN_ID"],
                f"{path}: wrong Blacksmith job")
        require(receipt["run_environments"] == [environment] and len(tool["runs"]) == 1,
                f"{path}: expected one VM per receipt")
        tool["package"]["installed_files"].sort(key=lambda file: file["path"])
        run, = tool.pop("runs")
        if not runs:
            identity, reference = tool, environment
        require(tool == identity, f"{name}: version, executable or package changed between runs")
        runs.append({**run, "environment": environment})
    return {"tool": {**identity, "runs": runs}, "environment": reference}


def baseline(folder, runner):
    require({path.name for path in folder.iterdir() if path.is_dir()} == set(ROSTER["windows"]),
            "Use one directory per Windows competitor, with the exact roster names")
    build = load_json(runner / "observer-build.json")
    binary = runner / "harness/bin/capture-latency.exe"
    require(digest(binary) == build["binary_sha256"],
            "Runner observer differs from observer-build.json")
    receipts = {name: combine(folder / name, name, "receipt.json") for name in ROSTER["windows"]}
    tools = {name: receipt["tool"] for name, receipt in receipts.items()}
    # Snagit has its own licensed, interactive qualification job. The matrix
    # receipts carry executable hashes but no tool name, so verify their labels.
    pins = {pin["name"]: pin for pin in load_json(runner / "roster.json").values()}
    require(set(pins) == set(tools) - {"Snagit"}, "Runner competitor roster differs")
    for name, pin in pins.items():
        tool = tools[name]
        require(tool["version"] == pin["version"]
                and tool["executable_sha256"] == pin["executable_sha256"]
                and tool["package"]["sha256"] == pin["package"]["sha256"],
                f"{name}: receipts do not match the pinned competitor")
    require(len({tool["executable_sha256"] for tool in tools.values()}) == len(tools),
            "The same executable appears under multiple competitor names")
    environment = next(iter(receipts.values()))["environment"]
    require(environment["observer_sha256"][0] == build["binary_sha256"],
            "Baseline used a different capture observer")
    reference = {"environment": environment, "capture_sources": build["source_sha256"],
                 "qualified": True, "competitors": tools}
    baseline_measurements("windows", reference)
    return {"schema": 1, "platforms": {"windows": reference}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check-baseline", type=Path)
    mode.add_argument("--baseline", type=Path, help="Root containing <tool>/<run ID>/receipt.json")
    mode.add_argument("--candidate", type=Path, help="Root containing <run ID>/windows-candidate.json")
    parser.add_argument("--runner", type=Path, help="Blacksmith runner checkout used for the baseline")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.check_baseline:
        stored = load_json(args.check_baseline)
        require(stored["schema"] == 1, "Unsupported baseline schema")
        baseline_measurements("windows", stored["platforms"]["windows"])
        return
    if not args.output:
        parser.error("--output is required when combining receipts")
    if args.baseline:
        if not args.runner:
            parser.error("--runner is required when building the baseline")
        contents = json.dumps(baseline(args.baseline, args.runner), separators=(",", ":")).encode()
        args.output.write_bytes(gzip.compress(contents, mtime=0))
    else:
        receipt = combine(args.candidate, "enquadre", "windows-candidate.json")
        validate_windows_series(receipt["tool"], receipt["environment"], "enquadre")
        measurements(receipt["tool"], "windows", "enquadre")
        args.output.write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError) as error:
        raise SystemExit(f"Invalid Windows benchmark evidence: {error}") from error
