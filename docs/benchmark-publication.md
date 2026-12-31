# Publishing release benchmarks

Each release publishes `benchmark-results.json` beside its packages. The release workflow collects complete Unix and Windows gate artifacts from a successful `bench.yml` run, checks that their source trees match the release, and evaluates the raw receipts again with the canonical gate. Missing or failing evidence stops publication. A successful wrapper that skipped Windows measurement is not evidence.

`BENCHMARK_WAIVED_VERSION` in `release.yml` names the one version that may publish without evidence. It is set to 0.1.23, which ships without `benchmark-results.json` because the Linux and Windows benchmark runs are broken. Remove the waiver once they work.

The website workflow downloads this asset from the newest release that has one, verifies its GitHub asset digest and source tree, and generates the Enquadre rows, headline measurements and documentation tables from it. Download links and the update manifest always use the latest release. The manifest is pinned to the release ID read at the start of the build, so a newer release appearing during the build cannot mix versions.

## Competitor comparisons

Routine CI measures only enquadre. The release asset includes the stored competitor measurements, versions and comparison identity for each platform. That identity covers the machine, OS, display, observer hashes and competitor versions and executable hashes. The Windows identity also includes the capture protocol and run count.

Windows qualification requires three separate VMs per tool. Follow the [Windows capture protocol](performance/windows-capture.md) to refresh the baseline once when the observer, machine or OS changes. For a tool update, replace only that tool's measurements. The website marks historical Windows capture times as unverified and excludes them from speed claims.

The gate rejects mismatched environments, incomplete trials and any tie or loss against the best eligible competitor. A changed tool roster requires matching website metadata. The test packages share the release source tree, but signing and packaging happen separately and may change download sizes.

## Required configuration

All three platforms use standard GitHub-hosted runners. The Linux and Windows controllers use the built-in Actions token to request matching CPUs. Only a CPU mismatch before measurement can trigger another allocation. The measurement jobs have read access to source and build artifacts.

macOS runs on `macos-26`. MacBench and the app run as children of the runner so the observer can check screen recording and Accessibility before input. Linux runs Openbox on a 1920 × 1080 Xvfb display on `ubuntu-24.04-arm`. Each platform builds its observer from source and verifies the package and installed executable against the build metadata. The gate compares the runner image, CPU, OS, display, renderer where applicable and observer hash with the stored competitor run. A changed environment requires a new comparison for every tool on that platform.

Before tagging, let the complete qualification finish for the exact release tree. Windows qualification must pass its baseline CPU preflight and the actual gate. An allocated CPU mismatch is not a performance result; missing identity, network errors and measured failures are not reasons to retry for luck.

## Refreshing the Unix comparisons

Use one fresh runner per tool. Save the complete receipt from each run. Compare its environment with the candidate using `gate.environments_match` and validate the full roster with `gate.compare_platform` before replacing a platform in `bench/vm-ci/baseline.json.gz`. Keep the candidate out of the stored comparisons.

Linux editor timing starts at the final editing action and ends when the desktop shows the current capture inside the editor. The observer clears the source pattern behind the capture overlay and checks for all three color bands in order along the editor’s center line. Each band must cover at least 16 consecutive pixels. The window must own the visible frame at the middle band on two consecutive reads. Time stops at the second read. A missing match fails the trial. The first opening and the median of the next ten use this same test. Tools that edit in the capture overlay retain their existing timing exclusions. Window-only results cannot be compared with these measurements.

On Linux, check for four Neoverse-N2 processors before setup. Run `bash bench/vm-ci/setup-linux.sh` followed by `bash bench/vm-ci/linux-series.sh PACKAGE` for each of `flameshot`, `ksnip`, `kde-spectacle` and `shutter`. The package inventory includes dependencies added to the clean desktop. Shutter uses Debian 0.99.6-2 because Ubuntu 0.99.2 leaves its preview open after Escape. The harness disables automatic preview for captures and restores it for editing.

On macOS, build with `bash bench/mac-latency/build.sh`, verify the DMG against the stored package digest, then copy the app with `ditto`. Launch its executable directly and complete first-run prompts and one untimed selection before quitting. Use Shottr 1.10.0b with Command-Shift-2 and `release-resize`. For CleanShot X 5.0.4, use the privately supplied benchmark installer, assign Option-Shift-4 to Capture Area, dismiss the first screenshot tutorial and use `thumbnail`. Keep the installer and any credentials off the public repository. Ordinary candidate runs need neither.

```sh
python3 bench/vm-ci/unix.py --harness bench/mac-latency/MacBench.app --app "$app" \
  --output trial --keys "$keys" --action "$action"
python3 bench/vm-ci/receipts.py macos "$name" "$version" arm64 --package "$dmg" \
  --installed "$app" --output tool.json trial
```

## Verification and recovery

Run `python3 -m unittest discover -s bench/vm-ci -p 'test_*.py'` for publication and gate checks. For the website, run `python3 scripts/sync-benchmarks.py` from `website/`, then its typecheck, build and export verification scripts. `gh` must have read access to the release.

If publication cannot find evidence, inspect the failed gate or missing artifact and qualify the exact source tree before retrying. Do not copy numbers from another version. The collector can accept explicit `--unix-candidate` and `--windows-candidate` files for a verified recovery; it still checks source trees, versions, complete receipts and all gates.

Version 0.1.17 predates this release workflow. Its benchmark asset was generated from the independently verified Unix run 48648822483 and matching-CPU Windows run 48657766752 and uploaded after publication. GitHub's asset digest verifies that bootstrap asset; future releases include it in their signed checksum manifest.
