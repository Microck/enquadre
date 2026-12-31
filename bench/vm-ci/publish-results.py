#!/usr/bin/env python3
"""Publish website measurements only from complete, qualified release evidence."""

import argparse
import hashlib
import json
import subprocess
import tempfile
from functools import cache
from pathlib import Path

from gate import (
    CAPTURE_PROTOCOL,
    WINDOWS_RUNS,
    environment_identity,
    evaluate,
    load_json,
    measurements,
    windows_capture_runs,
)


def gh(*args):
    return subprocess.check_output(["gh", *args], text=True)


@cache
def source_commit(repo, commit):
    return json.loads(gh("api", f"repos/{repo}/git/commits/{commit}"))


def source_tree(repo, commit):
    return source_commit(repo, commit)["tree"]["sha"]


def assemble(unix, windows, root, release_commit, tree, version):
    platforms = {}
    for candidate, filename, names in (
        (unix, "baseline.json.gz", ("macos", "linux")),
        (windows, "blacksmith-x64-baseline.json.gz", ("windows",)),
    ):
        baseline = load_json(root / filename)
        report = evaluate(baseline, candidate, candidate["commit"], platforms=names)
        if not report["passed"]:
            raise ValueError("Release benchmark gate failed")
        for name in names:
            measured = candidate["platforms"][name]
            if measured["enquadre"]["version"] != version:
                raise ValueError(f"{name}: benchmark version differs from release")
            platforms[name] = {
                "source_commit": candidate["commit"],
                "environment": measured["environment"],
                "metrics": measurements(measured["enquadre"], name, "enquadre"),
            }
            reference = baseline["platforms"][name]
            identity = {"environment": environment_identity(reference["environment"], name),
                        "tools": {tool: [receipt["version"], receipt["executable_sha256"]]
                                  for tool, receipt in reference["competitors"].items()}}
            if name == "windows":
                identity.update(protocol=CAPTURE_PROTOCOL, runs=WINDOWS_RUNS)
                tools = {"enquadre": measured["enquadre"], **reference["competitors"]}
                platforms[name]["capture_protocol"] = CAPTURE_PROTOCOL
                platforms[name]["capture_runs"] = {
                    tool: windows_capture_runs(receipt) for tool, receipt in tools.items()
                }
            platforms[name]["competitor_versions"] = {tool: receipt["version"] for tool, receipt in reference["competitors"].items()}
            platforms[name]["comparison_id"] = hashlib.sha256(json.dumps(identity, sort_keys=True).encode()).hexdigest()
            platforms[name]["competitors"] = {
                tool: measurements(receipt, name, tool)
                for tool, receipt in reference["competitors"].items()
            }
    return {"schema": 1, "version": version, "release_commit": release_commit,
            "source_tree": tree, "platforms": platforms}


def bound_to_run(run, commit, successful_jobs):
    if run["event"] == "workflow_dispatch" and any(name.startswith("reviewed-pr-") for name in successful_jobs):
        return run["head_branch"] == "main" and f"reviewed-pr-{commit['sha']}" in successful_jobs
    if commit["sha"] == run["head_sha"]:
        return True
    return run["event"] == "pull_request" and any(p["sha"] == run["head_sha"] for p in commit["parents"])


def collect(repo, tree, directory):
    # A PR merge commit and its final merge can have different SHAs but identical trees.
    runs = json.loads(gh("api", f"repos/{repo}/actions/workflows/bench.yml/runs?status=success&per_page=100"))["workflow_runs"]
    for run in runs:
        if run["head_repository"]["full_name"].lower() != repo.lower():
            continue
        artifacts = json.loads(gh("api", f"repos/{repo}/actions/runs/{run['id']}/artifacts"))["artifacts"]
        names = {item["name"] for item in artifacts if not item["expired"]}
        required = {"bench-gate-report", "bench-gate-report-windows-x64"}
        if not required <= names:
            continue
        jobs = json.loads(gh("api", f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=100"))["jobs"]
        successful_jobs = {job["name"] for job in jobs if job["conclusion"] == "success"}
        if not {"gate", "bench-windows-x64"} <= successful_jobs:
            continue
        target = directory / str(run["id"])
        for name in required:
            gh("run", "download", str(run["id"]), "-R", repo, "-n", name, "-D", str(target))
        unix = load_json(target / "candidate.json")
        windows = load_json(target / "candidate-x64.json")
        matched = True
        for candidate, report_file in ((unix, "gate-report.json"), (windows, "gate-report-x64.json")):
            commit = source_commit(repo, candidate["commit"])
            report = load_json(target / report_file)
            matched &= (bound_to_run(run, commit, successful_jobs) and commit["tree"]["sha"] == tree
                        and report["commit"] == candidate["commit"] and report["passed"] is True)
        if matched:
            return unix, windows
    raise ValueError("No complete Windows/macOS/Linux qualification for this release tree")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", default="Microck/enquadre")
    parser.add_argument("--release-commit", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--unix-candidate", type=Path)
    parser.add_argument("--windows-candidate", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    tree = source_tree(args.repo, args.release_commit)
    if bool(args.unix_candidate) != bool(args.windows_candidate):
        parser.error("Both candidate files are required together")
    with tempfile.TemporaryDirectory() as temporary:
        if args.unix_candidate:
            unix, windows = load_json(args.unix_candidate), load_json(args.windows_candidate)
        else:
            unix, windows = collect(args.repo, tree, Path(temporary))
        for candidate in (unix, windows):
            if source_tree(args.repo, candidate["commit"]) != tree:
                raise ValueError("Qualification source tree differs from release")
        result = assemble(unix, windows, Path(__file__).parent,
                          args.release_commit, tree, args.version)
        args.output.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
