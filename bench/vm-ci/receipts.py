#!/usr/bin/env python3
"""Assemble a gate receipt from a trusted controller's collected run directories."""

import argparse
import hashlib
import json
from pathlib import Path

from gate import EXCLUSIONS, METRICS_BY_PLATFORM, capture_sources, environments_match, measurements, require


def load(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def rows(path):
    return [json.loads(line) for line in path.read_text(encoding="utf-8-sig").splitlines()]


def digest(path):
    hasher = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            hasher.update(chunk)
    return hasher.hexdigest()


def inventory(root):
    return [
        {"path": file.relative_to(root).as_posix(), "bytes": file.stat().st_size,
         "sha256": digest(file)}
        for file in sorted(root.rglob("*")) if file.is_file() and not file.is_symlink()
    ]


def run_receipt(folder, platform, excluded):
    require((folder / "complete.txt").is_file() and (folder / "cleanup.txt").is_file(),
            f"{folder}: missing completion or cleanup receipt")
    environment = load(folder / "environment.json")
    metadata = folder / "runner-environment.json"
    if metadata.is_file():
        require("vm" not in environment, f"{folder}: duplicate VM metadata")
        environment["vm"] = load(metadata)
    hashes = environment.pop("hashes")
    windows = platform == "windows"
    if windows:
        require((folder / "desktop-restored.txt").is_file(),
                f"{folder}: missing interactive desktop restoration")
        restoration = (folder / "desktop-restored.txt").read_text(
            encoding="utf-8-sig").splitlines()
        if "vm" in environment:
            require(restoration and restoration[0].split("\t")[::2] == ["session", "Default"]
                    and restoration[1:] == environment["display"],
                    f"{folder}: hosted console changed during measurement")
        else:
            require("Input desktop Default" in restoration and "Benchmark desktop present 0" in restoration,
                    f"{folder}: owner desktop restoration failed")
        app, *observers = (entry["Hash"].lower() for entry in hashes)
    else:
        app, *observers = hashes.values()
    require(observers, f"{folder}: missing observer identity")
    environment["observer_sha256"] = observers
    captures = rows(folder / "capture.jsonl")
    if platform == "linux":
        require(all(row.get("source_frame_ms") is not None for row in captures),
                f"{folder}: missing decoded source frames")
    editors = rows(folder / "editor.jsonl")
    if windows and editors and set(editors[0]) == {"idle_mb"}:
        editors = editors[1:]
    idle = []
    if "idle_mib" not in excluded:
        if windows:
            idle = load(folder / "idle.json")
        else:
            idle = [{"run": row["sample"], "mib": row["mb"], "processes": row["processes"]}
                    for row in rows(folder / "idle.jsonl")]
    return environment, app, {
        "idle_seconds": 180, "idle_sample_interval_seconds": 5,
        "content_check": True, "cleanup_verified": True, "after_close_delay_seconds": 3,
        "captures": captures, "idle": idle, "editors": editors,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=METRICS_BY_PLATFORM)
    parser.add_argument("tool")
    parser.add_argument("version")
    parser.add_argument("architecture")
    parser.add_argument("--package", required=True, type=Path)
    installed = parser.add_mutually_exclusive_group(required=True)
    installed.add_argument("--installed", type=Path)
    installed.add_argument("--installed-inventory", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("runs", type=Path, nargs="+")
    args = parser.parse_args()
    excluded = EXCLUSIONS.get(args.platform, {}).get(args.tool, set())
    reads = [run_receipt(folder, args.platform, excluded) for folder in args.runs]
    environment, executable, _ = reads[0]
    require(all(environments_match(environment, identity, args.platform) and app == executable
                for identity, app, _ in reads),
            "The repeated runs use different environments or executables")
    files = inventory(args.installed) if args.installed else load(args.installed_inventory)
    require(any(file["sha256"] == executable for file in files),
            "The installed inventory does not contain the measured executable")
    tool = {
        "version": args.version, "architecture": args.architecture, "executable_sha256": executable,
        "package": {"sha256": digest(args.package), "download_bytes": args.package.stat().st_size,
                    "installed_files": files},
        "runs": [run for _, _, run in reads],
    }
    metrics = measurements(tool, args.platform, args.tool)
    if args.platform == "windows":
        tool["capture_sources"] = capture_sources()
    with args.output.open("x", encoding="utf-8") as output:
        json.dump({"environment": environment, "run_environments": [env for env, _, _ in reads],
                   "tool": tool, "metrics": metrics}, output, indent=2)
        output.write("\n")


if __name__ == "__main__":
    main()
