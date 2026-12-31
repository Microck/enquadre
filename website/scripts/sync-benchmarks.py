#!/usr/bin/env python3
"""Build the changelog and current benchmark table from qualified release assets."""

import hashlib
import json
import os
import subprocess
from decimal import Decimal
from pathlib import Path

PLATFORMS = {"windows": "Windows", "macos": "macOS", "linux": "Linux"}
TIMINGS = {
    "first_ms": "the first capture after three minutes of inactivity",
    "warm_ms": "repeat captures",
    "first_editor_ms": "the first editor launch",
    "editor_ms": "repeat editor launches",
}


def api(path, *args):
    return subprocess.check_output(["gh", "api", path, *args])


def benchmarks(repo, release):
    asset = next((a for a in release["assets"] if a["name"] == "benchmark-results.json"), None)
    if not asset:
        return None
    raw = api(f"repos/{repo}/releases/assets/{asset['id']}", "-H", "Accept: application/octet-stream")
    tag = release["tag_name"]
    if f"sha256:{hashlib.sha256(raw).hexdigest()}" != asset["digest"]:
        raise ValueError(f"{tag}: benchmark asset checksum differs")
    result = json.loads(raw, parse_float=Decimal)
    commit = json.loads(api(f"repos/{repo}/commits/{tag}"))
    if (result["schema"] != 1 or f"v{result['version']}" != tag
            or result["source_tree"] != commit["commit"]["tree"]["sha"]
            or set(result["platforms"]) != PLATFORMS.keys()):
        raise ValueError(f"{tag}: benchmark evidence does not identify this release")
    # Releases arrive oldest first, so the newest measured release is the one left on disk.
    Path("lib/site/benchmark-results.json").write_bytes(raw)
    return result


def timing_notes(previous, current):
    notes = []
    for key, name in PLATFORMS.items():
        before, after = previous["platforms"][key], current["platforms"][key]
        if before["comparison_id"] != after["comparison_id"]:
            continue
        changes = []
        improved = False
        for metric, label in TIMINGS.items():
            if (key == "windows" and metric in ("first_ms", "warm_ms")
                    and any(run.get("capture_protocol") != "marker-v1" for run in (before, after))):
                continue
            old, new = before["metrics"].get(metric), after["metrics"].get(metric)
            if old is None or new is None or abs(old - new) < max(5, old * Decimal("0.1")):
                continue
            improved |= new < old
            direction = "down" if new < old else "up"
            subject = label.capitalize() if changes else f"In the {name} benchmark, {label}"
            changes.append(f"{subject} took {float(new):.1f} ms, {direction} from {float(old):.1f} ms.")
        if improved:
            notes.append(" ".join(changes))
    return notes


def main():
    repo = os.environ.get("GITHUB_REPOSITORY", "Microck/enquadre")
    latest = json.loads(api(f"repos/{repo}/releases/latest"))
    pages = json.loads(api(f"repos/{repo}/releases?per_page=100", "--paginate", "--slurp"))
    releases = [r for page in pages for r in page if not r["draft"] and not r["prerelease"]]
    history = {}
    previous = None
    measured = False
    for release in sorted(releases, key=lambda r: r["published_at"]):
        tag = release["tag_name"]
        current = benchmarks(repo, release)
        notes = timing_notes(previous, current) if previous and current else []
        history[tag] = {"publishedAt": release["published_at"], "timings": notes}
        if notes:
            history[tag]["previous"] = "v" + previous["version"]
        measured = measured or current is not None
        # Timing notes compare consecutive releases only, so a waived release resets the baseline.
        previous = current

    if latest["tag_name"] not in history:
        raise ValueError("Latest release missing from published history")
    if not measured:
        raise ValueError("No release has qualified benchmarks")
    # Downloads follow the latest release, even when its benchmarks were waived.
    Path("lib/site/latest-release.json").write_text(
        json.dumps({"version": latest["tag_name"].removeprefix("v")}, indent=2) + "\n")
    Path("lib/site/release-history.json").write_text(json.dumps(history, indent=2) + "\n")
    if os.environ.get("GITHUB_ENV"):
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as stream:
            stream.write(f"BENCHMARK_RELEASE_ID={latest['id']}\n")


if __name__ == "__main__":
    main()
