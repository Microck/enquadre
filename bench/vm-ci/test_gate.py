import copy
import gzip
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from gate import (
    CAPTURE_PROTOCOL,
    PLATFORMS,
    ROSTER,
    WINDOWS_RUNS,
    baseline_measurements,
    capture_sources,
    environments_match,
    evaluate,
    load_json,
    measurements,
)
from receipts import run_receipt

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
            "editors": [{"run": i, "ms": value, "how": "pixels", "editor_mb": value,
                         "after_mb": value, "closed": True} for i in range(11)],
        }],
    }


def windows_tool(value, name="enquadre"):
    entry = tool(value)
    entry["architecture"] = "x64"
    for row in entry["runs"][0]["captures"]:
        row.update(protocol=CAPTURE_PROTOCOL, source_frame_ms=-10, first_read_ms=value / 2, top="app/Window",
                   confirmed_ms=2495, stable_samples=150, max_gap_ms=20)
    entry["runs"] = [copy.deepcopy(entry["runs"][0]) for _ in range(WINDOWS_RUNS)]
    for index, run in enumerate(entry["runs"]):
        run["environment"] = vm_environment()
        job = "qualify-enquadre" if name == "enquadre" else "benchmark"
        run["environment"]["vm"]["runner"].update(RUNNER_NAME=f"{name}-boot-{index}",
                                                  GITHUB_RUN_ID=str(111 + index), GITHUB_JOB=job)
    return entry


def evidence():
    baseline = {"schema": 1, "platforms": {}}
    candidate = {"schema": 1, "commit": COMMIT, "platforms": {}}
    for platform in PLATFORMS:
        environment = vm_environment() if platform == "windows" else {"fixture": platform}
        baseline["platforms"][platform] = {
            "environment": environment, "qualified": True,
            "competitors": {name: windows_tool(20, name) if platform == "windows" else tool(20)
                            for name in ROSTER[platform]},
        }
        if platform == "windows":
            baseline["platforms"][platform]["capture_sources"] = capture_sources()
        candidate["platforms"][platform] = {
            "environment": copy.deepcopy(environment), "artifact_commit": COMMIT,
            "enquadre": windows_tool(10) if platform == "windows" else tool(10),
        }
    return baseline, candidate


def vm_environment():
    output = r"\\.\DISPLAY2"
    return {
        "cpu": {"Name": "AMD EPYC 4565P", "NumberOfLogicalProcessors": 4},
        "os": {"Caption": "Windows Server 2025", "Version": "10.0.26100", "BuildNumber": "26100"},
        "memory": 15028236288,
        "gpu": {"Name": "Virtual Display Driver", "DriverVersion": "11.30.4.434"},
        "desktop": "Default console", "observer_sha256": ["d" * 64],
        "display": [
            f"dpi\t{output}\t96\t96",
            f"monitor\t{output}\t1\t0,0,1920,1080\t1920x1080\t0\t60",
            f"path\t{output}\tVDD by MTT\tmonitor-device-path\t00000000:0005a756/0\t00000000:0005a756/256\t0,0\t1920x1080\t1\t60/1\t1920x1080\t60/1",
            "mode-matches\t1",
            f"monitor-pin\t{output}\tmonitor-device-path\t1\t9436\t1337\t0",
            "adapter\t00000000:00004b7b\t1414\t008c\t00000000\t0\t2\tMicrosoft Basic Render Driver",
            f"dxgi\t00000000:00004b7b\t0\t{output}\t1\t0,0,1920,1080\t1\tMicrosoft Basic Render Driver",
            f"selected-output\t{output}\t00000000:00004b7b\t0\t0,0,1920,1080\t1",
        ],
        "vm": {"schema": 1, "provider": "github-hosted",
               "runner_label": "windows-2025",
               "configured_memory_bytes": 14 * 1024**3,
               "image": {"ImageVersion": "20261208", "os_revision": 3037},
               "runner": {"RUNNER_NAME": "boot-one", "GITHUB_RUN_ID": "123"}},
    }


class PublicationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        import importlib.util
        spec = importlib.util.spec_from_file_location("publish_results", Path(__file__).with_name("publish-results.py"))
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        cls.publisher = module

    def test_reviewed_dispatch_binds_to_exact_successful_job(self):
        run = {"event": "workflow_dispatch", "head_branch": "main", "head_sha": "b" * 40}
        commit = {"sha": COMMIT, "parents": [{"sha": "c" * 40}]}
        bound = self.publisher.bound_to_run
        self.assertTrue(bound(run, commit, {f"reviewed-pr-{COMMIT}"}))
        self.assertFalse(bound(run, commit, {"reviewed-pr-" + "c" * 40}))
        self.assertFalse(bound({**run, "head_branch": "other"}, commit, {f"reviewed-pr-{COMMIT}"}))
        commit["parents"] = [{"sha": run["head_sha"]}]
        self.assertFalse(bound(run, commit, set()))
        self.assertTrue(bound({**run, "event": "pull_request"}, commit, set()))

    def test_windows_series_from_job_receipts_to_release(self):
        baseline, candidate = evidence()
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            runner = root / "runner"
            runner.mkdir()
            observer = hashlib.sha256(b"fixture observer").hexdigest()
            rivals = root / "competitors"
            receipts = root / "candidate"
            roster = {}
            tools = {**baseline["platforms"]["windows"]["competitors"],
                     "enquadre": candidate["platforms"]["windows"]["enquadre"]}
            for name, tool in tools.items():
                digest = hashlib.sha256(name.encode()).hexdigest()
                tool["executable_sha256"] = tool["package"]["installed_files"][0]["sha256"] = digest
                if name != "enquadre":
                    roster[name] = {"name": name, "version": tool["version"],
                                    "executable_sha256": digest, "package": {"sha256": tool["package"]["sha256"]}}
                for index, run in enumerate(tool["runs"]):
                    environment = run.pop("environment")
                    environment["observer_sha256"] = [observer]
                    job = environment["vm"]["runner"]["GITHUB_RUN_ID"]
                    if name == "enquadre":
                        run["captures"][0]["frozen"] = [17, 7, 9][index]
                        path = receipts / job / "windows-candidate.json"
                    else:
                        path = rivals / name / job / "receipt.json"
                    if name == "Lightshot":
                        tool["package"]["installed_files"][1:] = [
                            {"path": "unins000.dat", "bytes": 12, "sha256": str(index) * 64}
                        ]
                    path.parent.mkdir(parents=True)
                    path.write_text(json.dumps({"environment": environment, "run_environments": [environment],
                                                "tool": {**tool, "runs": [run], "capture_sources": capture_sources()}, "metrics": {"first_ms": 999}}))
            (runner / "roster.json").write_text(json.dumps(roster))
            stored = root / "windows-x64-baseline.json.gz"
            series = [sys.executable, Path(__file__).with_name("windows-series.py")]
            subprocess.run([*series, "--baseline", rivals, "--runner", runner, "--output", stored], check=True)
            subprocess.run([*series, "--check-baseline", stored], check=True)
            lightshot = load_json(stored)["platforms"]["windows"]["competitors"]["Lightshot"]
            self.assertEqual(lightshot["package"]["installed_files"][1]["run_hashes"],
                             [str(i) * 64 for i in range(3)])
            self.assertEqual(measurements(lightshot, "windows", "Lightshot")["installed_bytes"], 32)
            combine = [*series, "--candidate", receipts, "--output", receipts / "windows-candidate.json"]
            subprocess.run(combine, check=True)
            summary = root / "summary.md"
            report = root / "report.json"
            combined = root / "candidate.json"
            command = [sys.executable, Path(__file__).with_name("summarize.py"), "--baseline", stored,
                       "--receipts-dir", receipts, "--platforms", "windows", "--commit", COMMIT,
                       "--candidate-out", combined, "--report-out", report]
            env = dict(os.environ, GITHUB_STEP_SUMMARY=str(summary))
            subprocess.run(command, env=env, check=True, capture_output=True)
            self.assertIn("Enquadre [17, 7, 9]", summary.read_text())
            self.assertEqual(load_json(report)["platforms"]["windows"]["first_ms"]["candidate"], 9)
            with gzip.open(root / "baseline.json.gz", "wt") as stream:
                json.dump(baseline, stream)
            candidate["platforms"].pop("windows")
            release = self.publisher.assemble(candidate, load_json(combined), root, COMMIT, "d" * 40, "test-fixture")
            runs = release["platforms"]["windows"]["capture_runs"]
            self.assertEqual(set(runs), {"enquadre", *ROSTER["windows"]})
            self.assertEqual(runs["enquadre"][0]["presses_ms"], [17] + [10] * 20)
            self.assertEqual([run["run_id"] for run in runs["Greenshot"]], ["111", "112", "113"])

            # A complete, losing measurement remains in the report and blocks release.
            for path in receipts.glob("*/windows-candidate.json"):
                receipt = load_json(path)
                receipt["tool"]["runs"][0]["captures"][0]["frozen"] = 25
                path.write_text(json.dumps(receipt))
            subprocess.run(combine, check=True)
            self.assertEqual(subprocess.run(command, env=env, check=False, capture_output=True).returncode, 1)
            self.assertIn("| LOSS |", summary.read_text())
            self.assertEqual(load_json(report)["platforms"]["windows"]["first_ms"]["candidate"], 25)
            receipt["tool"]["package"]["sha256"] = "e" * 64
            path.write_text(json.dumps(receipt))
            failed = subprocess.run(combine, check=False, capture_output=True, text=True)
            self.assertNotEqual(failed.returncode, 0)
            self.assertIn("package changed", failed.stderr)

    def test_publication_requires_complete_matching_passing_evidence(self):
        module = self.publisher
        baseline, candidate = evidence()
        unix = {**candidate, "platforms": {p: candidate["platforms"][p] for p in ("macos", "linux")}}
        windows = {**candidate, "platforms": {"windows": candidate["platforms"]["windows"]}}
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("baseline.json.gz", "windows-x64-baseline.json.gz"):
                with gzip.open(root / name, "wt") as stream:
                    json.dump(baseline, stream)
            result = module.assemble(unix, windows, root, COMMIT, "d" * 40, "test-fixture")
            windows_results = result["platforms"]["windows"]
            self.assertEqual(windows_results["capture_protocol"], CAPTURE_PROTOCOL)
            self.assertEqual(set(windows_results["capture_runs"]), {"enquadre", *ROSTER["windows"]})
            self.assertEqual(windows_results["capture_runs"]["enquadre"][2],
                             {"run_id": "113", "first_ms": 10, "warm_ms": 10, "presses_ms": [10] * 21})
            self.assertEqual(result["platforms"]["linux"]["metrics"]["first_editor_ms"], 10)
            self.assertEqual(result["platforms"]["linux"]["competitors"]["ksnip"]["first_editor_ms"], 20)
            with self.assertRaisesRegex(ValueError, "version differs"):
                module.assemble(unix, windows, root, COMMIT, "d" * 40, "wrong")
            missing = {**windows, "platforms": {}}
            with self.assertRaises((ValueError, KeyError)):
                module.assemble(unix, missing, root, COMMIT, "d" * 40, "test-fixture")
            windows["platforms"]["windows"]["artifact_commit"] = "e" * 40
            with self.assertRaisesRegex(ValueError, "wrong artifact source"):
                module.assemble(unix, windows, root, COMMIT, "d" * 40, "test-fixture")
            windows["platforms"]["windows"]["artifact_commit"] = COMMIT
            windows["platforms"]["windows"]["environment"] = {"fixture": "different"}
            with self.assertRaisesRegex(ValueError, "machine, OS"):
                module.assemble(unix, windows, root, COMMIT, "d" * 40, "test-fixture")
            windows["platforms"]["windows"]["environment"] = vm_environment()
            windows["platforms"]["windows"]["enquadre"] = windows_tool(30)
            with self.assertRaisesRegex(ValueError, "gate failed"):
                module.assemble(unix, windows, root, COMMIT, "d" * 40, "test-fixture")


class EnvironmentTests(unittest.TestCase):
    def test_unix_host_identity_ignores_only_runner_name(self):
        baseline = load_json(Path(__file__).with_name("baseline.json.gz"))
        for platform in ("macos", "linux"):
            reference = baseline["platforms"][platform]["environment"]
            measured = copy.deepcopy(reference)
            measured["os"][1] = f"bench-{platform}-20261212-120000-123"
            self.assertTrue(environments_match(reference, measured, platform))
            self.assertEqual(measured["os"][1], f"bench-{platform}-20261212-120000-123")
            for key in ("cpu", "processors", "image", "version"):
                host = {**reference["host"], key: "different"}
                self.assertFalse(environments_match(reference, {**measured, "host": host}, platform))
            for key in ("display", "observer_sha256", "renderer" if platform == "linux" else "display_bounds"):
                self.assertFalse(environments_match(reference, {**measured, key: "different"}, platform))
            measured["os"][2] += "-different"
            self.assertFalse(environments_match(reference, measured, platform))

    def test_ephemeral_contract_is_used_by_the_rank_gate(self):
        baseline, candidate = evidence()
        reference = vm_environment()
        measured = copy.deepcopy(reference)
        measured["memory"] -= 24576
        baseline["platforms"]["windows"]["environment"] = reference
        candidate["platforms"]["windows"]["environment"] = measured
        self.assertTrue(evaluate(baseline, candidate, COMMIT)["passed"])
        candidate["platforms"]["windows"]["enquadre"] = windows_tool(20)
        self.assertFalse(evaluate(baseline, candidate, COMMIT)["passed"])
        measured["gpu"]["DriverVersion"] = "different"
        with self.assertRaisesRegex(ValueError, "machine, OS, display or harness differs"):
            evaluate(baseline, candidate, COMMIT)

    def test_ephemeral_boot_ids_runner_metadata_and_24_kib_jitter_match(self):
        reference = vm_environment()
        measured = copy.deepcopy(reference)
        measured["memory"] -= 24576
        measured["display"] = [row.replace("0005a756", "0006b123").replace("00004b7b", "00005000")
                               for row in measured["display"]]
        measured["vm"]["runner"] = {"RUNNER_NAME": "boot-two", "GITHUB_RUN_ID": "456"}
        self.assertNotEqual(reference, measured)
        self.assertTrue(environments_match(reference, measured, "windows"))
        self.assertTrue(environments_match(measured, reference, "windows"))

    def test_cpu_os_driver_image_and_ram_changes_fail(self):
        mutations = (
            lambda e: e["cpu"].update(Name="another CPU"),
            lambda e: e["cpu"].update(NumberOfLogicalProcessors=8),
            lambda e: e["os"].update(BuildNumber="26200"),
            lambda e: e["gpu"].update(Name="another driver"),
            lambda e: e["gpu"].update(DriverVersion="12.0"),
            lambda e: e.update(memory=e["memory"] + 128 * 1024),
            lambda e: e.update(memory=e["memory"] + 1024**3),
            lambda e: e["vm"].update(configured_memory_bytes=16 * 1024**3),
            lambda e: e["vm"]["image"].update(ImageVersion="20261209"),
            lambda e: e.update(observer_sha256=["e" * 64]),
            lambda e: e.update(desktop="another desktop"),
        )
        for mutate in mutations:
            with self.subTest(mutation=mutate):
                reference = vm_environment()
                measured = copy.deepcopy(reference)
                mutate(measured)
                try:
                    self.assertFalse(environments_match(reference, measured, "windows"))
                except ValueError:
                    pass

    def test_every_stable_display_column_is_checked(self):
        reference = vm_environment()
        boot_columns = {"path": {4, 5}, "adapter": {1}, "dxgi": {1}, "selected-output": {2}}
        for row_index, row in enumerate(reference["display"]):
            fields = row.split("\t")
            for column in range(1, len(fields)):
                with self.subTest(tag=fields[0], column=column):
                    measured = copy.deepcopy(reference)
                    changed = fields.copy()
                    changed[column] += "-changed"
                    if column in boot_columns.get(fields[0], set()):
                        if fields[0] != "path":
                            continue
                        changed[column] = fields[column].split("/")[0] + "/999"
                    measured["display"][row_index] = "\t".join(changed)
                    try:
                        self.assertFalse(environments_match(reference, measured, "windows"))
                    except ValueError:
                        pass

    def test_incomplete_or_unsupported_vm_contract_is_rejected(self):
        mutations = (
            lambda e: e["vm"].update(provider="unknown"),
            lambda e: e["vm"].update(schema=2),
            lambda e: e["vm"].update(runner_label="windows-2022"),
            lambda e: e["vm"].pop("image"),
            lambda e: e["display"].pop(),
            lambda e: e["display"].append(e["display"][0]),
            lambda e: e["gpu"].pop("DriverVersion"),
            lambda e: e["cpu"].pop("Name"),
            lambda e: e.update(observer_sha256=["bad"]),
            lambda e: e.update(memory=True),
        )
        for mutate in mutations:
            measured = vm_environment()
            mutate(measured)
            with self.assertRaises((ValueError, KeyError)):
                environments_match(vm_environment(), measured, "windows")
        with self.assertRaises(ValueError):
            environments_match(vm_environment(), vm_environment(), "linux")

    def test_physical_hosts_remain_exact_including_boot_ids_and_small_ram_changes(self):
        for platform in PLATFORMS:
            reference = vm_environment()
            reference.pop("vm")
            self.assertTrue(environments_match(reference, copy.deepcopy(reference), platform))
            measured = copy.deepcopy(reference)
            measured["memory"] -= 24576
            self.assertFalse(environments_match(reference, measured, platform))
            measured = copy.deepcopy(reference)
            measured["display"][5] = measured["display"][5].replace("00004b7b", "00005000")
            self.assertFalse(environments_match(reference, measured, platform))
        measured = copy.deepcopy(reference)
        measured["vm"] = vm_environment()["vm"]
        self.assertFalse(environments_match(reference, measured, "windows"))

    def test_repeated_receipt_cli_retains_raw_environment_and_metadata(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            package = root / "package.zip"
            package.write_bytes(b"fixture package")
            inventory = root / "inventory.json"
            inventory.write_text(json.dumps(tool(20)["package"]["installed_files"]))
            environments = []
            for index in range(2):
                folder = root / f"run-{index}"
                folder.mkdir()
                environment = vm_environment()
                environment["memory"] -= index * 24576
                environment["vm"]["runner"]["GITHUB_RUN_ID"] = str(index)
                (folder / "runner-environment.json").write_text(json.dumps(environment.pop("vm")))
                environment.pop("observer_sha256")
                environment["hashes"] = [{"Hash": "b" * 64}, {"Hash": "d" * 64}]
                (folder / "environment.json").write_text(json.dumps(environment))
                for marker in ("complete.txt", "cleanup.txt"):
                    (folder / marker).touch()
                (folder / "desktop-restored.txt").write_text("\n".join(["session\t2\tDefault", *environment["display"]]))
                run = tool(20)["runs"][0]
                for filename, rows in (("capture.jsonl", run["captures"]), ("editor.jsonl", run["editors"])):
                    (folder / filename).write_text("".join(json.dumps(row) + "\n" for row in rows))
                (folder / "idle.json").write_text(json.dumps(run["idle"]))
                environments.append(run_receipt(folder, "windows", set())[0])
            receipt = root / "receipt.json"
            command = [sys.executable, str(Path(__file__).with_name("receipts.py")),
                       "windows", "enquadre", "test", "x64", "--package", str(package),
                       "--installed-inventory", str(inventory), "--output", str(receipt),
                       str(root / "run-0"), str(root / "run-1")]
            subprocess.run(command, check=True, capture_output=True, text=True)
            assembled = load_json(receipt)
            self.assertEqual(assembled["environment"], environments[0])
            self.assertEqual(assembled["run_environments"], environments)
            self.assertEqual(len(assembled["tool"]["runs"]), 2)
            self.assertNotEqual(environments[0]["memory"], environments[1]["memory"])
            environment["memory"] -= 1024**3
            (folder / "environment.json").write_text(json.dumps(environment))
            command[command.index("--output") + 1] = str(root / "invalid.json")
            rejected = subprocess.run(command, capture_output=True, text=True)
            self.assertNotEqual(rejected.returncode, 0)
            self.assertIn("different environments or executables", rejected.stderr)
            self.assertFalse((root / "invalid.json").exists())


class GateTests(unittest.TestCase):
    def test_linux_rejects_window_only_timing(self):
        for index in (0, 1):
            entry = tool(10)
            entry["runs"][0]["editors"][index]["how"] = "window"
            with self.assertRaisesRegex(ValueError, "pixel evidence"):
                measurements(entry, "linux", "enquadre")

    def test_complete_comparable_run_leads_all_26_cells(self):
        report = evaluate(*evidence(), COMMIT)
        self.assertTrue(report["passed"])
        self.assertEqual(sum(len(rows) for rows in report["platforms"].values()), 26)

    def test_a_tie_or_loss_in_any_metric_fails(self):
        for platform in PLATFORMS:
            baseline, candidate = evidence()
            candidate["platforms"][platform]["enquadre"] = windows_tool(20) if platform == "windows" else tool(20)
            report = evaluate(baseline, candidate, COMMIT)
            self.assertFalse(report["passed"])
            self.assertTrue(all(not row["passed"] for row in report["platforms"][platform].values()))

    def test_incomplete_or_incomparable_evidence_is_rejected(self):
        mutations = (
            lambda b, c: b["platforms"]["windows"]["capture_sources"].update({"src/main.rs": "d" * 64}),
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

    def test_windows_takes_a_median_per_vm_then_across_vms(self):
        baseline, candidate = evidence()
        runs = candidate["platforms"]["windows"]["enquadre"]["runs"]
        for run, first, warm in zip(runs, [11.3, 39.9, 21], [7, 42, 25]):
            run["captures"][0]["frozen"] = first
            run["captures"][0]["first_read_ms"] = first - 5
            for index, row in enumerate(run["captures"][1:]):
                row["frozen"] = 1 if index < 9 else warm
                row["first_read_ms"] = row["frozen"] - 0.5
        rows = evaluate(baseline, candidate, COMMIT)["platforms"]["windows"]
        self.assertEqual(rows["first_ms"]["candidate"], 21)
        self.assertEqual(rows["warm_ms"]["candidate_runs"], [7, 42, 25])
        self.assertEqual(rows["warm_ms"]["candidate"], 25)
        self.assertFalse(rows["warm_ms"]["passed"])

    def test_windows_evidence_rules_apply_equally_to_app_and_competitors(self):
        mutations = (
            lambda runs: runs.pop(),
            lambda runs: runs.append(copy.deepcopy(runs[0])),
            lambda runs: runs[2]["environment"]["vm"]["runner"].update(GITHUB_RUN_ID="111"),
            lambda runs: runs[1]["environment"]["vm"]["runner"].update(
                RUNNER_NAME=runs[0]["environment"]["vm"]["runner"]["RUNNER_NAME"]),
            lambda runs: runs[2]["environment"]["vm"]["runner"].update(GITHUB_JOB="latency-probe"),
            lambda runs: runs[1]["environment"].update(observer_sha256=["f" * 64]),
            lambda runs: runs[1]["captures"][12].pop("protocol"),
            lambda runs: runs[0]["captures"][3].update(top="wrong.exe/Window"),
            lambda runs: runs[0]["captures"][0].update(first_read_ms=0),
            lambda runs: runs[1]["captures"][0].update(first_read_ms=30),
            lambda runs: runs[1]["captures"][3].update(frozen=2201, confirmed_ms=2499),
            lambda runs: runs[2]["captures"][20].update(max_gap_ms=120),
            lambda runs: runs[2]["captures"][20].update(source_frame_ms=-180),
            lambda runs: runs[2]["captures"][20].update(source_frame_ms=21),
            lambda runs: runs[0]["captures"][0].update(stable_samples=3),
            lambda runs: runs[0]["captures"][0].update(confirmed_ms=2000),
        )
        for subject in ("enquadre", "Snipaste"):
            for mutate in mutations:
                with self.subTest(subject=subject, mutation=mutate):
                    baseline, candidate = evidence()
                    app = (candidate["platforms"]["windows"]["enquadre"] if subject == "enquadre"
                           else baseline["platforms"]["windows"]["competitors"][subject])
                    mutate(app["runs"])
                    with self.assertRaises((ValueError, KeyError)):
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

    def test_windows_confirmation_requires_a_full_300_ms_after_the_second_read(self):
        baseline, candidate = evidence()
        press = candidate["platforms"]["windows"]["enquadre"]["runs"][0]["captures"][1]
        press.update(first_read_ms=2185, frozen=2195, confirmed_ms=2495)
        self.assertTrue(evaluate(baseline, candidate, COMMIT)["passed"])
        press["frozen"] = 2195.001
        with self.assertRaisesRegex(ValueError, "missing sustained capture evidence"):
            evaluate(baseline, candidate, COMMIT)

    def test_windows_independent_timestamp_rounding_allows_one_microsecond(self):
        baseline, candidate = evidence()
        press = candidate["platforms"]["windows"]["enquadre"]["runs"][0]["captures"][1]
        press.update(first_read_ms=28.500, frozen=45.017, max_gap_ms=16.516, stable_samples=151)
        self.assertTrue(evaluate(baseline, candidate, COMMIT)["platforms"]["windows"]["warm_ms"]["passed"])
        press["max_gap_ms"] = 16.515
        with self.assertRaisesRegex(ValueError, "missing sustained capture evidence"):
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
            self.assertEqual(set(ref["competitors"]), set(ROSTER[platform]) | ({"Snagit"} if platform == "windows" else set()))
            for name, entry in ref["competitors"].items():
                derived = measurements(entry, platform, name)
                self.assertTrue(derived)

    def test_committed_windows_x64_baseline_covers_full_windows_roster(self):
        baseline_path = Path(__file__).with_name("windows-x64-baseline.json.gz")
        baseline = load_json(baseline_path)
        self.assertEqual(baseline["schema"], 1)
        self.assertEqual(set(baseline["platforms"]), {"windows"})
        ref = baseline["platforms"]["windows"]
        self.assertTrue(ref["qualified"])
        self.assertEqual(ref["environment"]["vm"]["runner_label"], "windows-2025")
        self.assertEqual(set(ref["competitors"]), set(ROSTER["windows"]))
        baseline_measurements("windows", ref)


if __name__ == "__main__":
    unittest.main()
