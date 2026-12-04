# Windows 0.1.11 qualification

The 4 December 2026 run measured commit 3c26d42e3e9eebed90aef2e1b2a4f48db0b21995, Windows x64 executable SHA-256 fbc71dcaca543783b273d7a028b866e1a6fc1d14a39e5dc760992241783a7870. The [Actions build](https://github.com/Microck/enquadre/actions/runs/47239930490) predates the version bump, so the raw receipts show 0.1.10. All eight measurements describe that build.

The Ryzen 5 5600X ran Windows 10 Pro 22H2 with a GeForce GTX 1660 Super and a pinned 1920 × 1080 AOC 24G2W1G8 at 239.964 Hz. Two other displays were attached. The harness used Ctrl+Print Screen under isolated settings.

## Capture

[All 21 captures](main-pattern.json) completed. The first took 89.2 ms, the lower warm median was 59.3 ms, and the 12 idle memory samples gave 1.2 MiB. The [self-test](calibration-selftest.jsonl) recorded 21/21 at 6.7 ms and the [warm hotkey floor](calibration-floor.jsonl) recorded 20/20 at 8.5 ms.

Competitor capture and idle results come from the [30 November run on the same PC](../run-4/run-record.md). This run uses the unchanged capture source and lockfile at 00ad441d, rebuilt with Rust 1.92.0 for Windows x64. The rebuilt harness SHA-256 is 523eae896d097f092332307770a312e5bf4beb817a7c00cd5c97bc9b3f2bac2f. The original driver SHA-256 is 86ac728d065e6df54f8820d3f1735320d57adac46b842b3455adaa3261e1b266.

## Editor and package

[All 11 editor trials](main-editor.json) completed. The warm lower middle was 24.3 ms, the warm midpoint was 24.8 ms, private memory while editing was 28.6 MiB, and private memory after close was 2.1 MiB. This run uses the exact release-clock harness from the [published editor runs on the same PC](../windows-v019/run-record.md), SHA-256 0019b0156bc0f81de5263f6ae94c2dcc82c30bcce8884bb69d15362e7e72040d, and the same driver, SHA-256 b8ac1d330014e0a79b13c829f4356c9c8ecea0737e697e3752ae8524b9d2d24d. Overlay-only editing and memory comparisons reuse the published [overlay measurements](../windows-editor-overlay.json).

The [package record](package-sizes.json) shows 1,869,564 bytes downloaded and 4,205,889 bytes installed, including the NSIS uninstaller. The portable and installer payloads contained the same measured executable.
