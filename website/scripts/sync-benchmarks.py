#!/usr/bin/env python3
"""Load the latest release's qualified benchmark asset before building the site."""

import hashlib
import json
import os
import subprocess
from pathlib import Path


def api(path, binary=False):
    args = ["gh", "api", path]
    if binary:
        args += ["-H", "Accept: application/octet-stream"]
    return subprocess.check_output(args)


def main():
    repo = os.environ.get("GITHUB_REPOSITORY", "Microck/enquadre")
    release = json.loads(api(f"repos/{repo}/releases/latest"))
    assets = {asset["name"]: asset for asset in release["assets"]}
    def download(name):
        return api(f"repos/{repo}/releases/assets/{assets[name]['id']}", binary=True)
    raw = download("benchmark-results.json")
    if f"sha256:{hashlib.sha256(raw).hexdigest()}" != assets["benchmark-results.json"]["digest"]:
        raise ValueError("Benchmark asset checksum differs")
    result = json.loads(raw)
    commit = json.loads(api(f"repos/{repo}/commits/{release['tag_name']}"))
    if (result["schema"] != 1 or f"v{result['version']}" != release["tag_name"]
            or result["source_tree"] != commit["commit"]["tree"]["sha"]
            or set(result["platforms"]) != {"windows", "macos", "linux"}):
        raise ValueError("Benchmark evidence does not identify this release")
    Path("lib/site/benchmark-results.json").write_bytes(raw)
    if os.environ.get("GITHUB_ENV"):
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as stream:
            stream.write(f"BENCHMARK_RELEASE_ID={release['id']}\n")
    print(f"Loaded qualified benchmarks for {release['tag_name']}")


if __name__ == "__main__":
    main()
