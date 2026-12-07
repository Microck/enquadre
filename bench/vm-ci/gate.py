#!/usr/bin/env python3
"""Evaluate complete VM receipts against a trusted, comparable competitor baseline."""

import argparse
import gzip
import json
import math
import re
import statistics
from pathlib import Path

ROSTER = {
    "windows": ("ShareX", "ShareX 21", "Greenshot", "Flameshot", "Lightshot", "XerahS",
                "Snipaste", "PixPin", "ksnip", "Snow Shot", "PicPick", "Snagit"),
    "macos": ("Shottr", "CleanShot X"),
    "linux": ("Flameshot", "ksnip", "Spectacle", "Shutter"),
}
PLATFORMS = tuple(ROSTER)
EXCLUSIONS = {
    "windows": {name: {"editor_ms"} for name in
                ("Flameshot", "Lightshot", "Snipaste", "PixPin", "Snow Shot")},
    "linux": {"Flameshot": {"editor_ms", "first_editor_ms"},
              "Spectacle": {"idle_mib", "editor_ms", "first_editor_ms", "after_close_mib"}},
}
METRICS = (
    "first_ms", "warm_ms", "idle_mib", "editor_ms", "editing_mib",
    "after_close_mib", "download_bytes", "installed_bytes",
)
METRICS_BY_PLATFORM = {
    "windows": METRICS,
    "macos": (*METRICS, "first_editor_ms"),
    "linux": (*METRICS, "first_editor_ms"),
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def positive(value, label):
    require(type(value) in (int, float) and math.isfinite(value) and value > 0,
            f"{label}: expected a finite positive measurement")
    return value


def sha256(value, label):
    require(isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value),
            f"{label}: missing SHA-256")


def samples(rows, count, label):
    require(isinstance(rows, list) and len(rows) == count,
            f"{label}: expected {count} trials")
    require([row["run"] for row in rows] == list(range(count)),
            f"{label}: missing or duplicate trial IDs")
    return rows


def measurements(tool, platform, name):
    """Derive values from every recorded run, never from supplied summary medians."""
    metrics = METRICS_BY_PLATFORM[platform]
    excluded = EXCLUSIONS.get(platform, {}).get(name, set())
    allowed_closures = {"escape"}
    if platform == "windows" and name in {"Snipaste", "PixPin"}:
        allowed_closures.add("confirmed")
    if platform == "windows" and name == "Flameshot":
        allowed_closures.add("posted-escape")
    require(tool["version"] and tool["architecture"], "missing tool identity")
    sha256(tool["executable_sha256"], "executable")
    package = tool["package"]
    sha256(package["sha256"], "package")
    values = {metric: [] for metric in metrics}
    values["download_bytes"] = [positive(package["download_bytes"], "download bytes")]
    files = package["installed_files"]
    require(files and len({f["path"] for f in files}) == len(files),
            "missing or duplicate installed file inventory")
    for file in files:
        sha256(file["sha256"], file["path"])
        require(type(file["bytes"]) is int and file["bytes"] >= 0,
                "invalid installed file size")
    values["installed_bytes"] = [positive(sum(f["bytes"] for f in files), "installed bytes")]
    require(tool["runs"], "no benchmark runs")
    for run in tool["runs"]:
        require(run["idle_seconds"] >= 180 and run["idle_sample_interval_seconds"] == 5,
                "resident idle protocol differs")
        require(run["content_check"] is True and run["cleanup_verified"] is True,
                "content check or cleanup failed")
        require(run["after_close_delay_seconds"] == 3, "after-close delay differs")
        captures = samples(run["captures"], 21, "capture")
        for row in captures:
            require(row["closed"] in allowed_closures, "capture did not close normally")
            latency = positive(row["frozen"], "frozen capture")
            values["first_ms" if row["run"] == 0 else "warm_ms"].append(latency)
        if "idle_mib" not in excluded:
            for row in samples(run["idle"], 12, "idle memory"):
                require(row["processes"] > 0, "resident app absent during idle sample")
                values["idle_mib"].append(positive(row["mib"], "idle memory"))
        for row in samples(run["editors"], 11, "editor"):
            require(row["closed"] is True, "editor did not close")
            if "editor_ms" not in excluded:
                latency = positive(row["ms"], "editor opening")
                if row["run"]:
                    values["editor_ms"].append(latency)
                elif "first_editor_ms" in values:
                    values["first_editor_ms"].append(latency)
            for metric, field in (("editing_mib", "editor_mb"), ("after_close_mib", "after_mb")):
                if metric not in excluded:
                    values[metric].append(positive(row[field], metric))
    return {metric: statistics.median(items) for metric, items in values.items()
            if metric not in excluded}


def compare_platform(platform, reference, measured):
    require(reference["environment"] and reference["environment"] == measured["environment"],
            f"{platform}: machine, OS, display or harness differs")
    require(reference["qualified"] is True, f"{platform}: baseline is not qualified")
    missing = set(ROSTER[platform]) - set(reference["competitors"])
    extra = set(reference["competitors"]) - set(ROSTER[platform])
    require(not missing and not extra,
            f"{platform}: missing competitors {sorted(missing)}, unexpected competitors {sorted(extra)}")
    metrics = METRICS_BY_PLATFORM[platform]
    actual = measurements(measured["enquadre"], platform, "enquadre")
    competitors = {
        name: measurements(tool, platform, name)
        for name, tool in reference["competitors"].items()
    }
    rows = {}
    for metric in metrics:
        eligible = [(values[metric], name) for name, values in competitors.items() if metric in values]
        require(eligible, f"{platform}/{metric}: no eligible competitor")
        threshold, leader = min(eligible)
        rows[metric] = {"candidate": actual[metric], "competitor": leader,
                        "threshold": threshold, "passed": actual[metric] < threshold}
    return rows


def evaluate(baseline, candidate, commit):
    require(re.fullmatch(r"[0-9a-f]{40}", commit), "expected a full source commit")
    require(candidate["commit"] == commit, "candidate belongs to another commit")
    require(baseline["schema"] == candidate["schema"] == 1, "unsupported receipt schema")
    require(set(candidate["platforms"]) == set(PLATFORMS), "all three platforms are required")
    report = {"commit": commit, "passed": True, "platforms": {}}
    for platform in PLATFORMS:
        reference = baseline["platforms"][platform]
        measured = candidate["platforms"][platform]
        require(measured["artifact_commit"] == commit, f"{platform}: wrong artifact source")
        rows = compare_platform(platform, reference, measured)
        report["passed"] &= all(row["passed"] for row in rows.values())
        report["platforms"][platform] = rows
    return report


def load_json(path):
    if path.suffix == ".gz":
        with gzip.open(path, "rt", encoding="utf-8") as stream:
            return json.load(stream)
    return json.loads(path.read_text(encoding="utf-8"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    try:
        report = evaluate(load_json(args.baseline),
                          load_json(args.candidate), args.commit)
    except (ValueError, KeyError, TypeError, OSError) as error:
        report = {"commit": args.commit, "passed": False, "error": str(error)}
    rendered = json.dumps(report, indent=2)
    args.output.write_text(rendered + "\n")
    print(rendered)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
