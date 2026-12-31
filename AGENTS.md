# enquadre

## Writing, copy, and product voice

Read these before writing or editing any user-facing text, marketing copy, documentation, changelog entries, packaging metadata, or in-app UI strings:

- [docs/TONE.md](docs/TONE.md): Required before drafting or editing copy on any surface (website, `README.md`, `website/`, `CHANGELOG.md`, `packaging/`, `src/` UI strings, or release notes). Defines the Sharp & Opinionated voice, per-surface register and casing rules (`README.md` lowercase vs. sentence case elsewhere), `enquadre` vs. `Enquadre` naming, benchmark claim guardrails, and banned patterns.
- [docs/COPY.md](docs/COPY.md): Required when building or updating the landing page, repository/package descriptions, launch blurbs, or benchmark numbers. Holds the verified published numbers from `enquadre.micr.dev/benchmarks/` and the canonical reusable copy bank; update it first whenever published benchmark tables change.

## Benchmarks

Competitor numbers are only comparable with enquadre's when both came from the same harness on the same machine. Re-measure a competitor only when one of these changes:

- the harness source (`bench/mac-latency`, `bench/linux-latency`, `bench/latency`);
- the machine or OS version;
- the competitor's version.

Otherwise reuse its stored results and re-measure only enquadre. Note in the run's `run-record.md` which harness version and machine each reused number came from.

Windows x64 runs on standard GitHub-hosted `windows-2025` VMs. Follow [Windows capture timing](docs/performance/windows-capture.md) to collect the three independent runs for each tool and refresh `bench/vm-ci/windows-x64-baseline.json.gz`. Only retry a CPU allocation rejected before measurement. Retain all measured results, including losses.

macOS and Linux run on separate GitHub-hosted ARM64 runners (`macos-26` and `ubuntu-24.04-arm`). Qualify competitors on the same runner image, CPU, display and observer as Enquadre. Heavy benchmarks skip draft PRs. Windows follows the Unix gate unless you dispatch `bench.yml` with `platforms=windows`.

## Releases and Windows code signing

- [docs/release-approval.md](docs/release-approval.md): Read before cutting a `v*` tag, testing release candidates against Windows Defender, approving or rejecting the `release` environment, or re-running failed release jobs.

Windows Authenticode signing uses SignPath Foundation OSS org `Enquadre [OSS]` (`3092d2fd-041d-4d02-9f73-5e5ccde3ae3c`), project `enquadre`, with the SignPath GitHub App installed on `Microck/enquadre` and CI user `CI builds` (`SIGNPATH_API_TOKEN`, Submitter-only). That org and certificate are exclusive to `Microck/enquadre`; keep other repositories and upstream/third-party binaries out of it, and run all jobs feeding SignPath on GitHub-hosted runners.

- **Lockstep artifact configs:** SignPath enforces `ProductName="Enquadre"`, `ProductVersion="${version}"`, and `FileVersion="${version}"` across two XML configurations: `windows-exe` (`x64/Enquadre.exe`, `arm64/Enquadre.exe`) and `windows-setup` (`enquadre-${version}-windows-{x64,arm64}-Setup.exe`). Update the matching SignPath XML whenever changing PE metadata in `build.rs` or `packaging/windows/installer.nsi`, or changing those archive paths in `.github/workflows/release.yml`.
- **Policies and approvals:** PRs and `main` run `test-signing` (auto-approved self-signed test cert). `v*` tags run `release-signing` (SignPath Foundation production cert), which requires manual approval in SignPath (by Microck) once for `windows-exe` and once for `windows-setup` (up to 1 hour each) before the GitHub `release` environment gate.
- **Pending production certificate:** `release-signing` remains `INVALID` (`CSR PENDING`) until SignPath reviews the test-signing setup and imports the production certificate. Update `website/content/docs/code-signing.mdx` and `website/app/(site)/install/page.tsx` to say Windows releases are signed only after a production-signed release ships, and keep the required "Code signing policy" links, SignPath attribution, roles, and privacy disclosures intact.
