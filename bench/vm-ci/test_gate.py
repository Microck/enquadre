import copy
from pathlib import Path
import unittest

from gate import PLATFORMS, ROSTER, evaluate, load_json, measurements

COMMIT = "a" * 40


def tool(value):
    return {
        "version": "test-fixture", "architecture": "arm64", "executable_sha256": "b" * 64,
        "package": {"sha256": "c" * 64, "download_bytes": value,
                    "installed_files": [{"path": "app", "bytes": value, "sha256": "b" * 64}]},
        "runs": [{
            "idle_seconds": 180, "idle_sample_interval_seconds": 5,
            "after_close_delay_seconds": 3, "content_check": True, "cleanup_verified": True,
            "captures": [{"run": i, "frozen": value, "closed": "escape"} for i in range(21)],
            "idle": [{"run": i, "mib": value, "processes": 1} for i in range(12)],
            "editors": [{"run": i, "ms": value, "editor_mb": value,
                         "after_mb": value, "closed": True} for i in range(11)],
        }],
    }


def evidence():
    baseline = {"schema": 1, "platforms": {}}
    candidate = {"schema": 1, "commit": COMMIT, "platforms": {}}
    for platform in PLATFORMS:
        baseline["platforms"][platform] = {
            "environment": {"fixture": platform}, "qualified": True,
            "competitors": {name: tool(20) for name in ROSTER[platform]},
        }
        candidate["platforms"][platform] = {
            "environment": {"fixture": platform}, "artifact_commit": COMMIT, "enquadre": tool(10),
        }
    return baseline, candidate


class GateTests(unittest.TestCase):
    def test_complete_comparable_run_leads_all_26_cells(self):
        report = evaluate(*evidence(), COMMIT)
        self.assertTrue(report["passed"])
        self.assertEqual(sum(len(rows) for rows in report["platforms"].values()), 26)

    def test_a_tie_or_loss_in_any_metric_fails(self):
        for platform in PLATFORMS:
            baseline, candidate = evidence()
            candidate["platforms"][platform]["enquadre"] = tool(20)
            report = evaluate(baseline, candidate, COMMIT)
            self.assertFalse(report["passed"])
            self.assertTrue(all(not row["passed"] for row in report["platforms"][platform].values()))

    def test_incomplete_or_incomparable_evidence_is_rejected(self):
        mutations = (
            lambda b, c: c["platforms"].pop("linux"),
            lambda b, c: c.update(commit="d" * 40),
            lambda b, c: c["platforms"]["windows"].update(artifact_commit="d" * 40),
            lambda b, c: c["platforms"]["linux"].update(environment={"different": True}),
            lambda b, c: b["platforms"]["macos"].update(qualified=False),
            lambda b, c: b["platforms"]["windows"]["competitors"].pop("XerahS"),
            lambda b, c: c["platforms"]["windows"]["enquadre"]["runs"][0]["captures"].pop(),
            lambda b, c: c["platforms"]["macos"]["enquadre"]["runs"][0]["editors"].pop(),
            lambda b, c: c["platforms"]["linux"]["enquadre"]["runs"][0].update(content_check=False),
            lambda b, c: c["platforms"]["linux"]["enquadre"]["runs"][0].update(cleanup_verified=False),
        )
        for mutation in mutations:
            baseline, candidate = evidence()
            mutation(baseline, candidate)
            with self.assertRaises((ValueError, KeyError)):
                evaluate(baseline, candidate, COMMIT)

    def test_nonfinite_and_zero_memory_cannot_claim_a_win(self):
        for value in (float("nan"), float("inf"), 0, -1, True):
            baseline, candidate = evidence()
            candidate["platforms"]["windows"]["enquadre"]["runs"][0]["idle"][0]["mib"] = value
            with self.assertRaises(ValueError):
                evaluate(baseline, candidate, COMMIT)

    def test_repeats_are_included_and_failed_repeat_is_not_discarded(self):
        baseline, candidate = evidence()
        app = candidate["platforms"]["linux"]["enquadre"]
        app["runs"].append(copy.deepcopy(tool(40)["runs"][0]))
        report = evaluate(baseline, candidate, COMMIT)
        self.assertFalse(report["passed"])
        self.assertEqual(report["platforms"]["linux"]["warm_ms"]["candidate"], 25)
        app["runs"][1]["captures"][1]["frozen"] = None
        with self.assertRaises(ValueError):
            evaluate(baseline, candidate, COMMIT)

    def test_windows_accepts_native_cancellation_confirmation_for_recorded_tools(self):
        baseline, candidate = evidence()
        windows = baseline["platforms"]["windows"]["competitors"]
        for name in ("Snipaste", "PixPin"):
            windows[name]["runs"][0]["captures"][0]["closed"] = "confirmed"
        windows["Flameshot"]["runs"][0]["captures"][0]["closed"] = "posted-escape"
        self.assertTrue(evaluate(baseline, candidate, COMMIT)["passed"])
        windows["Snipaste"]["runs"][0]["captures"][0]["closed"] = "posted-escape"
        with self.assertRaisesRegex(ValueError, "did not close normally"):
            evaluate(baseline, candidate, COMMIT)
        windows["Snipaste"]["runs"][0]["captures"][0]["closed"] = "confirmed"
        windows["ShareX"]["runs"][0]["captures"][0]["closed"] = "confirmed"
        with self.assertRaisesRegex(ValueError, "did not close normally"):
            evaluate(baseline, candidate, COMMIT)

    def test_overlay_and_on_demand_exclusions_do_not_remove_other_cells(self):
        baseline, candidate = evidence()
        reference = baseline["platforms"]["linux"]
        spectacle = reference["competitors"]["Spectacle"] = tool(1)
        spectacle["runs"][0].pop("idle")
        report = evaluate(baseline, candidate, COMMIT)
        self.assertTrue(report["platforms"]["linux"]["after_close_mib"]["passed"])
        self.assertFalse(report["platforms"]["linux"]["warm_ms"]["passed"])
        reference["competitors"]["ksnip"]["runs"][0].pop("idle")
        with self.assertRaises(KeyError):
            evaluate(baseline, candidate, COMMIT)


    def test_committed_baseline_covers_full_roster_and_validates(self):
        baseline_path = Path(__file__).with_name("baseline.json.gz")
        baseline = load_json(baseline_path)
        self.assertEqual(baseline["schema"], 1)
        self.assertEqual(set(baseline["platforms"]), set(PLATFORMS))
        for platform in PLATFORMS:
            ref = baseline["platforms"][platform]
            self.assertTrue(ref["qualified"])
            self.assertEqual(set(ref["competitors"]), set(ROSTER[platform]))
            for name, entry in ref["competitors"].items():
                derived = measurements(entry, platform, name)
                self.assertTrue(derived)


if __name__ == "__main__":
    unittest.main()
