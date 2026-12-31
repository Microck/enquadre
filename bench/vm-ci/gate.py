#!/usr/bin/env python3
"""Evaluate complete VM receipts against a trusted, comparable competitor baseline."""

import argparse
import gzip
import hashlib
import json
import math
import re
import statistics
from pathlib import Path

ROSTER = {
    "windows": ("ShareX", "ShareX 21", "Greenshot", "Flameshot", "Lightshot", "XerahS",
                "Snipaste", "PixPin", "ksnip", "Snow Shot", "PicPick"),
    "macos": ("Shottr", "CleanShot X"),
    "linux": ("Flameshot", "ksnip", "Spectacle", "Shutter"),
}
PLATFORMS = tuple(ROSTER)
WINDOWS_RUNS = 3
CAPTURE_PROTOCOL = "marker-v1"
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


def environment_identity(environment, platform):
    """Exclude run-specific guest identifiers while retaining the measurement environment."""
    if platform in ("macos", "linux") and "vm" not in environment and isinstance(environment.get("os"), list):
        # GitHub assigns each runner a unique host name.
        system, _, release, version, machine = environment["os"]
        return {**environment, "os": [system, release, version, machine]}
    if "vm" not in environment:
        return environment
    vm = environment["vm"]
    require(platform == "windows" and vm["schema"] == 1
            and vm["provider"] == "github-hosted"
            and vm["runner_label"] == "windows-2025",
            "unsupported ephemeral VM provider contract")
    for section, fields in (("cpu", ("Name", "NumberOfLogicalProcessors")),
                            ("os", ("Caption", "Version", "BuildNumber")),
                            ("gpu", ("Name", "DriverVersion"))):
        require(all(environment[section].get(field) for field in fields),
                f"VM: incomplete {section} identity")
    require(environment["cpu"]["NumberOfLogicalProcessors"] == 4,
            "VM: runner CPU count differs")
    memory = environment["memory"]
    require(type(memory) is int and memory > 0, "VM: invalid usable RAM")
    # Windows reserves a few MiB at boot. Record the rounded 64-MiB RAM class,
    # then compare raw usable RAM within 64 KiB in environments_match below.
    quantum = 64 * 1024**2
    memory_class = ((memory + quantum // 2) // quantum) * quantum
    configured = vm["configured_memory_bytes"]
    require(configured is None or type(configured) is int and configured > 0,
            "VM: invalid configured RAM")
    require(isinstance(vm["image"], dict) and isinstance(vm["runner"], dict),
            "VM: missing image or runner metadata")
    require(environment["desktop"] and environment["observer_sha256"],
            "VM: missing desktop or observer identity")
    for observer in environment["observer_sha256"]:
        sha256(observer, "VM observer")
    # These are the audit's TSV columns. Preserve every topology column except
    # the adapter LUID, which identifies an adapter only within the current boot.
    columns = {"dpi": 4, "monitor": 7, "path": 12, "mode-matches": 2,
               "monitor-pin": 7, "adapter": 8, "dxgi": 8, "selected-output": 6}
    display = {}
    for line in environment["display"]:
        parts = line.split("\t")
        tag = parts[0]
        require(tag in columns and len(parts) == columns[tag] and tag not in display
                and all(parts), "VM: incomplete or ambiguous display topology")
        display[tag] = parts
    require(set(display) == set(columns) and display["mode-matches"][1] == "1",
            "VM: missing display topology")
    require(display["path"][4].split("/")[0] == display["path"][5].split("/")[0]
            and display["adapter"][1] == display["dxgi"][1] == display["selected-output"][2],
            "VM: inconsistent adapter links")
    for tag, indexes in (("path", (4, 5)), ("adapter", (1,)),
                         ("dxgi", (1,)), ("selected-output", (2,))):
        for index in indexes:
            luid, separator, identifier = display[tag][index].partition("/")
            require(re.fullmatch(r"[0-9a-fA-F]{8}:[0-9a-fA-F]{8}", luid),
                    "VM: invalid adapter LUID")
            display[tag][index] = "boot-local" + separator + identifier
    identity = dict(environment)
    identity.update(memory=memory_class, display=sorted(display.values()), vm={
        key: vm[key] for key in ("schema", "provider", "runner_label",
                                 "configured_memory_bytes", "image")
    })
    return identity


def environments_match(reference, measured, platform):
    left = environment_identity(reference, platform)
    right = environment_identity(measured, platform)
    return bool(left) and left == right and (
        "vm" not in reference or abs(reference["memory"] - measured["memory"]) <= 64 * 1024)


def samples(rows, count, label):
    require(isinstance(rows, list) and len(rows) == count,
            f"{label}: expected {count} trials")
    require(all(type(row["run"]) is int and row["run"] == index for index, row in enumerate(rows)),
            f"{label}: missing or duplicate trial IDs")
    return rows


def capture_sources():
    root = Path(__file__).resolve().parents[1] / "latency"
    sources = [root / "Cargo.toml", root / "Cargo.lock", *sorted((root / "src").rglob("*.rs"))]
    return {path.relative_to(root).as_posix(): hashlib.sha256(path.read_text(encoding="utf-8").encode()).hexdigest()
            for path in sources}


def generated_uninstall_log(name, file):
    return name == "Lightshot" and file["path"] == "unins000.dat"


def validate_windows_series(tool, environment, name):
    runs = tool["runs"]
    require(len(runs) == WINDOWS_RUNS,
            f"{name}: expected {WINDOWS_RUNS} independent Windows runs using {CAPTURE_PROTOCOL}. "
            "Remeasure with the current observer.")
    owners = {Path(file["path"]).name.casefold() for file in tool["package"]["installed_files"]
              if file.get("sha256") == tool["executable_sha256"]}
    expected_job = "qualify-enquadre" if name == "enquadre" else "benchmark"
    jobs, machines = set(), set()
    for run in runs:
        observed = run["environment"]
        require(environments_match(environment, observed, "windows"),
                f"{name}: repeated run machine, OS, display or harness differs")
        runner = observed["vm"]["runner"]
        job, machine = runner["GITHUB_RUN_ID"], runner["RUNNER_NAME"]
        require(runner["GITHUB_JOB"] == expected_job, f"{name}: wrong Windows qualification job")
        require(isinstance(job, str) and job.isdecimal() and machine
                and job not in jobs and machine not in machines,
                f"{name}: reused Windows job or VM")
        jobs.add(job)
        machines.add(machine)
        for row in run["captures"]:
            label = f"{name} run {job} press {row['run']}"
            require(row.get("protocol") == CAPTURE_PROTOCOL, f"{label}: obsolete capture observer")
            exe, _, window = row["top"].partition("/")
            require(window and exe.casefold() in owners, f"{label}: wrong capture window")
            frozen = positive(row["frozen"], label)
            first = positive(row["first_read_ms"], label)
            source = row["source_frame_ms"]
            confirmed = positive(row["confirmed_ms"], label)
            count = row["stable_samples"]
            gap = positive(row["max_gap_ms"], label)
            # Observer timestamps and gaps are rounded independently to 0.001 ms.
            require(type(source) in (float, int) and -150 <= source < first < frozen
                    and round(frozen - first - gap, 3) <= 0.001
                    and 2500 - gap - 0.001 <= confirmed <= 2500 and round(confirmed - frozen, 3) >= 300
                    and type(count) is int and count >= 5 and gap <= 100
                    and (count - 2) * (gap + 0.001) >= confirmed - frozen,
                    f"{label}: missing sustained capture evidence")


def windows_capture_metrics(presses):
    return {"first_ms": presses[0], "warm_ms": statistics.median(presses[1:])}


def windows_capture_runs(tool):
    results = []
    for run in tool["runs"]:
        presses = [row["frozen"] for row in run["captures"]]
        results.append({"run_id": run["environment"]["vm"]["runner"]["GITHUB_RUN_ID"],
                        **windows_capture_metrics(presses), "presses_ms": presses})
    return results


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
        if platform == "windows" and len(tool["runs"]) == WINDOWS_RUNS and generated_uninstall_log(name, file):
            hashes = file.get("run_hashes")
            require(isinstance(hashes, list) and len(hashes) == WINDOWS_RUNS,
                    "expected one uninstall log hash per VM")
            for digest in hashes:
                sha256(digest, file["path"])
        else:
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
        presses = [positive(row["frozen"], "frozen capture") for row in captures]
        if platform == "windows":
            # Give each VM one vote, regardless of how its 20 presses cluster.
            for metric, value in windows_capture_metrics(presses).items():
                values[metric].append(value)
        else:
            values["first_ms"].append(presses[0])
            values["warm_ms"].extend(presses[1:])
        if "idle_mib" not in excluded:
            for row in samples(run["idle"], 12, "idle memory"):
                require(row["processes"] > 0, "resident app absent during idle sample")
                values["idle_mib"].append(positive(row["mib"], "idle memory"))
        for row in samples(run["editors"], 11, "editor"):
            require(row["closed"] is True, "editor did not close")
            if "editor_ms" not in excluded:
                if platform == "linux":
                    require(row.get("how") == "pixels", "missing Linux editor pixel evidence")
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


def baseline_measurements(platform, reference):
    require(reference["qualified"] is True, f"{platform}: baseline is not qualified")
    missing = set(ROSTER[platform]) - set(reference["competitors"])
    extra = set(reference["competitors"]) - set(ROSTER[platform])
    require(not missing and not extra,
            f"{platform}: missing competitors {sorted(missing)}, unexpected competitors {sorted(extra)}")
    if platform == "windows":
        require(reference.get("capture_sources") == capture_sources(),
                "Windows capture observer changed. Refresh the stored competitor baseline "
                "as described in docs/performance/windows-capture.md.")
    competitors = {}
    for name, tool in reference["competitors"].items():
        if platform == "windows":
            validate_windows_series(tool, reference["environment"], name)
        competitors[name] = measurements(tool, platform, name)
    return competitors


def compare_platform(platform, reference, measured):
    require(environments_match(reference["environment"], measured["environment"], platform),
            f"{platform}: machine, OS, display or harness differs")
    competitors = baseline_measurements(platform, reference)
    if platform == "windows":
        validate_windows_series(measured["enquadre"], reference["environment"], "enquadre")
    actual = measurements(measured["enquadre"], platform, "enquadre")
    if platform == "windows":
        candidate_runs = windows_capture_runs(measured["enquadre"])
    rows = {}
    for metric in METRICS_BY_PLATFORM[platform]:
        eligible = [(values[metric], name) for name, values in competitors.items() if metric in values]
        require(eligible, f"{platform}/{metric}: no eligible competitor")
        threshold, leader = min(eligible)
        rows[metric] = {"candidate": actual[metric], "competitor": leader,
                        "threshold": threshold, "passed": actual[metric] < threshold}
        if platform == "windows" and metric in ("first_ms", "warm_ms"):
            competitor_runs = windows_capture_runs(reference["competitors"][leader])
            rows[metric]["candidate_runs"] = [run[metric] for run in candidate_runs]
            rows[metric]["competitor_runs"] = [run[metric] for run in competitor_runs]
    return rows


def evaluate(baseline, candidate, commit, platforms=PLATFORMS):
    require(re.fullmatch(r"[0-9a-f]{40}", commit), "expected a full source commit")
    require(candidate["commit"] == commit, "candidate belongs to another commit")
    require(baseline["schema"] == candidate["schema"] == 1, "unsupported receipt schema")
    expected = tuple(platforms)
    require(expected and set(expected) <= set(PLATFORMS), "unsupported platform list")
    require(set(candidate["platforms"]) == set(expected),
            "all three platforms are required" if expected == PLATFORMS else f"expected platforms {list(expected)}")
    report = {"commit": commit, "passed": True, "platforms": {}}
    for platform in expected:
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
