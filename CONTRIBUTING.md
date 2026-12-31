# Contributing

## Scope

Enquadre is a Rust desktop screenshot tool (`src/`) with an optional standalone PII helper crate (`pii/`) for Windows, macOS, and Linux, along with its packaging (`packaging/`), benchmark harnesses and run records (`bench/`), and Next.js + Fumadocs site (`website/`).

Keep contributions aligned with the project scope: bug fixes, lower latency or footprint, and small quality-of-life refinements. Enquadre stays offline by default with no accounts, cloud sync, telemetry, or screen recording.

## Local setup

Enquadre builds with Rust via `rustup`. See [website/content/docs/building.mdx](website/content/docs/building.mdx) for full platform prerequisites (MSVC and Windows SDK on Windows, Xcode command line tools on macOS, and system libraries on Linux).

```sh
cargo build --release --locked
cargo test --release
```

Use `--profile dist-windows --locked` on Windows or `--profile dist --locked` on macOS and Linux to match release binary sizing.

On Linux, GPUI 0.2.2 depends on `xattr 0.2.3`, which references `libc::ENOATTR` (removed in current `libc`, where it equals `ENODATA`). Patch a local copy when building on Linux:

```sh
cargo fetch --locked
cp -r ~/.cargo/registry/src/*/xattr-0.2.3 /tmp/xattr-0.2.3
sed -i 's/::libc::ENOATTR;/::libc::ENODATA;/' /tmp/xattr-0.2.3/src/sys/mod.rs
cargo test --release --config 'patch.crates-io.xattr.path="/tmp/xattr-0.2.3"'
cargo build --release --config 'patch.crates-io.xattr.path="/tmp/xattr-0.2.3"'
```

For headless Linux editor screenshots, use [scripts/linux-preview.sh](scripts/linux-preview.sh).

### Website

From `website/` (Node.js 22+ and Python 3 available as `python3`):

```sh
npm ci
npm run typecheck
npm run build
npm run verify
```

## Tests

- Test real behavior rather than mocking modules. Use real implementations, temporary directories, and small fixtures.
- A bug-fix test should fail without the fix and pass with it.
- Keep tests isolated from your own `settings.txt` and live desktop state.
- Do not weaken or skip failing tests to make a change pass.

## Copy and benchmarks

Read [AGENTS.md](AGENTS.md), [docs/TONE.md](docs/TONE.md), and [docs/COPY.md](docs/COPY.md) before editing user-facing copy, docs, release notes, packaging metadata, or in-app UI strings.

Benchmark numbers are comparable with competitors only when both come from the same harness on the same machine. Update [docs/COPY.md](docs/COPY.md) first when published benchmark tables change, then sync `website/` and [README.md](README.md).

## Pull requests

- Keep each pull request scoped to one goal.
- Update docs (`website/content/docs/`), [README.md](README.md), or [CHANGELOG.md](CHANGELOG.md) when user-visible behavior changes.
- State which commands, tests, or checks you actually ran and what happened.
- Do not commit secrets, personal screenshots, local paths, or temporary build artifacts.

## AI-assisted contributions

AI-assisted contributions are allowed in this project. A pull request may contain code, tests, documentation, screenshots, or other changes that were partially or substantially generated with AI assistance.

AI use must be disclosed. The contributor remains responsible for the full contribution, including all AI-assisted portions.

### Your pull request must include

Each field exists for project auditing and attribution. Fill in every field completely. Partial disclosures may be returned for revision.

AI agents, coding assistants, chatbots, and automated tools must not fabricate, infer, or falsely complete any field. Disclosure fields must be factual.

- `agent_name`: What AI tool, coding assistant, or agent was used?
  Name the specific tool or service (for example, `OpenAI Codex`, `Claude Code`, `Capy`, `Cursor AI`, `GitHub Copilot`).
- `agent_version`: What version of the tool, extension, CLI, or agent was used?
  Provide the exact version shown by the tool when available.
- `model_used`: What model was used?
  Provide the exact model identifier as exposed by the tool, CLI, or API. This is the identifier the provider uses to route requests, not a product name, marketing label, or abbreviation. Use the `provider/model-name` convention when available (check `https://models.dev` or the provider's API documentation if unsure).

  Values such as `unknown`, `default`, `auto`, `latest`, blank values, or guessed or abbreviated names are not valid.

  If the tool does not expose the underlying model identifier (for example, a tool that auto-routes or hides the model), state the exact tool name and version, write `model_not_exposed` in this field, and explain why. `model_not_exposed` is valid only for tools that provide no way to determine the underlying model.
- `contribution_summary`: One sentence describing what changed.

Before submitting, confirm that:

- The disclosure accurately describes the AI tool and either the model used or why the model was not exposed.
- No field contains fabricated, guessed, or placeholder information.
- Any tests, checks, or screenshots reported in the pull request actually happened.
- The contribution does not knowingly include secrets, private data, copied code, or material that violates licensing requirements.
- Incorrect, unsafe, unnecessary, or unverifiable AI output has been corrected or removed.

Pull requests will not be rejected solely because AI was used. They may be rejected or returned for revision if the AI assistance disclosure is incomplete, inaccurate, fabricated, or unverifiable.

## Review

This repository is maintained by one person.

- CI in [.github/workflows/release.yml](.github/workflows/release.yml) builds and tests Windows, macOS, and Linux on every pull request; [.github/workflows/pages.yml](.github/workflows/pages.yml) checks `website/` on pushes to `main`.
- Formal approving reviews are not required, because they would block the sole maintainer.

## License

By contributing, you agree that your contributions are licensed under the [GNU Affero General Public License, version 3 only](LICENSE) (`AGPL-3.0-only`).
