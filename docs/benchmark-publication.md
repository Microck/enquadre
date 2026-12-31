# Publishing release benchmarks

Each release publishes `benchmark-results.json` beside its packages. The release workflow collects complete Unix and Windows gate artifacts from a successful `bench.yml` run, checks that their source trees match the release, and evaluates the raw receipts again with the canonical gate. Missing or failing evidence stops publication. A successful wrapper that skipped Windows measurement is not evidence.

`BENCHMARK_WAIVED_VERSION` in `release.yml` names the one version that may publish without evidence. It is set to 0.1.23, which ships without `benchmark-results.json` because the Linux and Windows benchmark runs are broken. Remove the waiver once they work.

The website workflow downloads this asset from the newest release that has one, verifies its GitHub asset digest and source tree, and generates the Enquadre rows, headline measurements and documentation tables from it. Download links and the update manifest always use the latest release. The manifest is pinned to the release ID read at the start of the build, so a newer release appearing during the build cannot mix versions.

## Competitor comparisons

Routine CI measures only enquadre. The release asset includes the stored competitor measurements, versions and comparison identity for each platform. That identity covers the machine, OS, display, observer hashes and competitor versions and executable hashes. The Windows identity also includes the capture protocol and run count.

Windows qualification requires three separate VMs per tool. Follow the [Windows capture protocol](performance/windows-capture.md) to refresh the baseline once when the observer, machine or OS changes. For a tool update, replace only that tool's measurements. The website marks historical Windows capture times as unverified and excludes them from speed claims.

The gate rejects mismatched environments, incomplete trials and any tie or loss against the best eligible competitor. A changed tool roster requires matching website metadata. The test packages share the release source tree, but signing and packaging happen separately and may change download sizes.

## Required configuration

`Microck/enquadre` needs `BLACKSMITH_DISPATCH_TOKEN` to dispatch and read the private Windows qualification in `micr-dev/enquadre-blacksmith-probe`. Use a fine-grained token restricted to that repository with Actions read/write and Contents read. Store it as a repository Actions secret, never in source.

Before tagging, let the complete qualification finish for the exact release tree. Windows qualification must pass its baseline CPU preflight and the actual gate. An allocated CPU mismatch is not a performance result; missing identity, network errors and measured failures are not reasons to retry for luck.

## Verification and recovery

Run `python3 -m unittest discover -s bench/vm-ci -p 'test_*.py'` for publication and gate checks. For the website, run `python3 scripts/sync-benchmarks.py` from `website/`, then its typecheck, build and export verification scripts. `gh` must have read access to the release.

If publication cannot find evidence, inspect the failed gate or missing artifact and qualify the exact source tree before retrying. Do not copy numbers from another version. The collector can accept explicit `--unix-candidate` and `--windows-candidate` files for a verified recovery; it still checks source trees, versions, complete receipts and all gates.

Version 0.1.17 predates this release workflow. Its benchmark asset was generated from the independently verified Unix run 48648822483 and matching-CPU Windows run 48657766752 and uploaded after publication. GitHub's asset digest verifies that bootstrap asset; future releases include it in their signed checksum manifest.
