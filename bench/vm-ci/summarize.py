#!/usr/bin/env python3
"""Assemble candidate.json from platform receipts, run gate.py, and write a Markdown summary."""

import argparse
import json
import os
from pathlib import Path

from gate import PLATFORMS, evaluate, load_json


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--receipts-dir", type=Path, required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--candidate-out", type=Path, required=True)
    parser.add_argument("--report-out", type=Path, required=True)
    parser.add_argument("--platforms", nargs="+", default=list(PLATFORMS))
    args = parser.parse_args()

    platforms = {}
    missing = []
    for platform in args.platforms:
        path = args.receipts_dir / f"{platform}-candidate.json"
        if not path.is_file():
            missing.append(platform)
            continue
        receipt = json.loads(path.read_text(encoding="utf-8"))
        platforms[platform] = {
            "artifact_commit": args.commit,
            "environment": receipt["environment"],
            "enquadre": receipt["tool"],
        }

    candidate = {"schema": 1, "commit": args.commit, "platforms": platforms}
    args.candidate_out.write_text(json.dumps(candidate, indent=2) + "\n", encoding="utf-8")

    try:
        if missing:
            raise ValueError(f"Missing platform candidate receipt(s): {', '.join(missing)}")
        report = evaluate(load_json(args.baseline), candidate, args.commit, platforms=args.platforms)
    except (ValueError, KeyError, TypeError, OSError) as error:
        report = {"commit": args.commit, "passed": False, "error": str(error)}

    rendered = json.dumps(report, indent=2)
    args.report_out.write_text(rendered + "\n", encoding="utf-8")
    print(rendered)

    lines = [
        f"## Benchmark gate (`{args.commit[:12]}`): {'PASS' if report.get('passed') else 'FAIL'}",
        "",
    ]
    if "error" in report:
        lines.append(f"**Invalid benchmark evidence** `{report['error']}`")
    else:
        total = sum(len(rows) for rows in report["platforms"].values())
        passed = sum(1 for rows in report["platforms"].values() for row in rows.values() if row["passed"])
        lines.append(f"**Score:** {passed}/{total} enforced cells passed.")
        lines.append("")
        for platform, rows in report["platforms"].items():
            lines.append(f"### {platform}")
            lines.append("| Metric | Candidate | Threshold | Competitor | Status |")
            lines.append("| --- | ---: | ---: | --- | --- |")
            for metric, row in rows.items():
                status = "WIN" if row["passed"] else "TIE" if row["candidate"] == row["threshold"] else "LOSS"
                lines.append(f"| `{metric}` | {row['candidate']} | {row['threshold']} | {row['competitor']} | {status} |")
            lines.append("")
            for metric, row in rows.items():
                if "candidate_runs" in row:
                    lines.append(f"- `{metric}` per VM in ms. Enquadre {row['candidate_runs']}, "
                                 f"{row['competitor']} {row['competitor_runs']}")

    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary_path:
        with open(summary_path, "a", encoding="utf-8") as fh:
            fh.write("\n".join(lines) + "\n")

    return 0 if report.get("passed") else 1


if __name__ == "__main__":
    raise SystemExit(main())
