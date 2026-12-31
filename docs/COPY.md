# Approved copy bank

Canonical public copy for enquadre, written to [TONE.md](TONE.md). Use this file when reworking the landing page, updating package manifests, or publishing release and launch blurbs. When new benchmark runs are published to `https://enquadre.micr.dev/benchmarks/`, update the numbers here first and sync downstream surfaces.

## Changelog timing comparisons

Compare consecutive stable releases only when both publish qualified benchmark results with the same platform comparison ID. Report a drop of at least 5 ms and 10% in capture or editor time. Include increases that meet both thresholds on the same platform. These are measurements from the release runs, not guarantees. Link both results so readers can check the hardware and test conditions.

## Verified numbers (published on `/benchmarks/`)

These copy examples describe the qualified 0.1.17 build. The website reads release benchmark data automatically; refresh these static examples before reusing them for a later release. Each table covers one benchmark setup. First press follows three minutes idle. The enquadre rows identify the release containing the measured code. [Qualified 0.1.17 results and environments](https://github.com/Microck/enquadre/releases/download/v0.1.17/benchmark-results.json).

**Windows** (AMD EPYC 4565P x64, Windows Server 2025, 1920 x 1080)

| Metric | enquadre | Rank | Next tool |
| --- | --- | --- | --- |
| Shortcut to frozen capture | 47.2 ms | #1 of 13 | Snipaste, 60.7 ms |
| First press | 52.9 ms | #1 of 13 | Snow Shot, 81.0 ms |
| Memory at idle | 1.4 MiB | #1 of 13 | Lightshot, 3.0 MiB |
| Warm editor open | 34.6 ms | #1 of 8 | ksnip, 45.4 ms |
| Memory while editing | 10.3 MiB | #1 of 13 | Lightshot, 11.3 MiB |
| Memory after closing the editor | 1.6 MiB | #1 of 13 | Lightshot, 3.4 MiB |
| Download | 1.96 MB | #1 of 13 | Lightshot, 2.79 MB |
| Installed size | 3.97 MiB | #1 of 13 | Lightshot, 4.05 MiB |

**macOS** (macOS Arm64 VM, Darwin 27.2)

| Metric | enquadre | Rank | Next tool |
| --- | --- | --- | --- |
| Shortcut to frozen capture | 40.8 ms | #1 of 3 | CleanShot X, 68.6 ms |
| First press | 57.4 ms | #1 of 3 | CleanShot X, 87.4 ms |
| Memory at idle | 15.9 MiB | #1 of 3 | Shottr, 62.8 MiB |
| Warm editor open | 56.2 ms | #1 of 3 | Shottr, 89.9 ms |
| Memory while editing | 56.4 MiB | #1 of 3 | Shottr, 73.0 MiB |
| Memory after closing the editor | 16.9 MiB | #1 of 3 | Shottr, 71.3 MiB |
| Download | 2.16 MB | #1 of 3 | Shottr, 2.59 MB |
| Installed size | 4.26 MB | #1 of 3 | Shottr, 7.27 MB |

**Linux** (Debian 13 Arm64 VM, X11)

| Metric | enquadre | Rank | Next tool |
| --- | --- | --- | --- |
| Shortcut to frozen capture | 44.4 ms | #1 of 5 | ksnip, 164.9 ms |
| First press | 55.0 ms | #1 of 5 | ksnip, 179.3 ms |
| Memory at idle | 6.2 MiB | #1 of 4 | Flameshot, 31.5 MiB |
| Warm editor open | 5.9 ms | #1 of 3 | ksnip, 28.3 ms |
| Memory while editing | 16.3 MiB | #1 of 5 | Flameshot, 39.4 MiB |
| Memory after closing the editor | 7.3 MiB | #1 of 4 | Flameshot, 31.5 MiB |
| Download | 3.82 MB | #1 of 5 | ksnip, 16.0 MB |
| Installed size | 10.80 MB | #1 of 5 | ksnip, 72.9 MB |

The separate Linux first-editor result is 5.5 ms. ksnip measured 7.7 ms with the same corrected observer.

## One-liners and metadata

### GitHub repository description

> Fast, offline screenshot tool for Windows, macOS, and Linux. Opens in 47.2 ms and idles at 1.4 MiB on Windows, with zero bloat.

### HTML metadata

- **Homepage `<title>`:** `enquadre: fast, bloat-free screenshot tool for Windows, macOS, and Linux`
- **Homepage `<meta name="description">`:** `Enquadre is a free, offline screenshot tool for Windows, macOS, and Linux. It opens in 47.2 ms, idles at 1.4 MiB on Windows, and stays simple without cloud suites or bloat.`
- **Homepage `og:description`:** `Capture, annotate, and copy screenshots without a 500 MB suite. Enquadre opens in 47.2 ms, idles at 1.4 MiB on Windows, and runs natively on macOS and Linux.`
- **Benchmarks `<title>`:** `Benchmarks: enquadre vs. 12 screenshot tools`
- **Benchmarks `<meta name="description">`:** `Shortcut-to-capture latency, idle memory, editor memory, and download size for enquadre and 12 other screenshot tools measured on the same machine.`

### Packaging descriptions

- **`Cargo.toml` `description`:** `Fast, offline screenshot tool for Windows, macOS, and Linux: capture, annotate, copy without bloat`
- **Homebrew cask `desc` / Scoop `description`:** `Fast, offline screenshot tool without bloat: capture, annotate, copy`
- **Linux `.desktop` `Comment` and `metainfo.xml` `<summary>`:** `Capture, annotate, and copy screenshots without bloat`
- **Linux `metainfo.xml` `<description>`:**
  > Enquadre is a fast, offline screenshot tool that lives in your tray without turning into a bloated desktop suite. Press a shortcut, drag a region or click a window, then copy it, save it, or open a separate editor window for arrows, text, manual and automatic PII redaction, numbered steps, OCR, and background frames. Updates stay focused on bug fixes and small quality-of-life improvements.

## Landing page copy kit

Prose and subheadlines below use natural, complete sentences and avoid staccato fragments so they drop cleanly into the reworked landing page.

### Hero

**Primary (recommended):**
- **H1:** The fastest screenshot tool, without the bloat
- **Subheadline:** Enquadre opens in 47.2 ms and idles at 1.4 MiB on Windows, with native offline builds for macOS and Linux that stay focused on screenshots instead of turning into a 500 MB suite.
- **Primary CTA:** Download enquadre
- **Secondary CTA:** See the benchmarks

**Alternate A (shorter display headline):**
- **H1:** A screenshot tool that refuses to bloat
- **Subheadline:** Enquadre ranked #1 on capture latency (47.2 ms), idle memory (1.4 MiB), and installer size (1.96 MB) across 13 Windows tools, and ships native builds for macOS and Linux.

**Alternate B (number-first headline):**
- **H1:** 47.2 ms to capture, 1.4 MiB in your tray
- **Subheadline:** Enquadre measured 47.2 ms to capture and 1.4 MiB at idle on Windows, and ships native offline builds for macOS and Linux that stay fast and simple instead of growing into a desktop suite.

### Benchmarks section

- **Heading:** Fastest to the capture screen, lightest in the tray
- **Lead:** Enquadre and 12 other Windows screenshot tools each ran alone on the same PC with default settings, measuring frame-accurate capture latency, idle RAM, and install footprint.
- **Race button:** Race them
- **Footer link:** Read the full benchmark table and methodology

*Template to swap in once macOS and Linux tables are live on `/benchmarks/`:*
> Measured across Windows, macOS, and Linux on default settings, enquadre beats the tools you already know on capture latency and idle memory without pulling a heavy runtime into RAM.

### Anti-bloat and architecture section

- **Heading:** Why it idles at 1.4 MiB
- **Body:** Most screenshot tools start simple and slowly absorb screen recorders, cloud drives, accounts, and background services that sit in RAM all day. Enquadre keeps the tray in plain native code with no UI framework loaded, which is how it idles at 1.4 MiB on Windows. The editor runs in a separate process and releases the screenshot when you close it.
- **Offline note:** Everything stays on your machine with no account and no telemetry. Direct installs check enquadre.micr.dev automatically once a day and install signed updates in place only when you choose to update, while package-manager installs skip update checks completely. If you want uploads, plug in your own after-capture command.

### Scope and updates promise section

- **Heading:** A screenshot tool should stay simple
- **Body:** Enquadre is not chasing a bloated feature roadmap. Updates exist to fix bugs, shave milliseconds or megabytes, and smooth out small quality-of-life details that make daily captures better. You should understand the whole app in thirty seconds and trust that the next release will not bury it under gimmicks.

### Core workflow blocks

- **Capture:** Press your shortcut to drag a region or click a window, with automatic snapping to windows and panes, a pixel magnifier, and arrow-key nudging. Use quick copy or quick save to skip the action bar completely, or set a short delay to capture open menus.
- **Annotate:** Open captures in a fast editor window for arrows, text, rectangles, highlights, redaction, crop, numbered steps, spotlight, image layers, and background frames. Every drawing stays editable until you copy or save.
- **Copy text (OCR):** Press Ctrl+Shift+C to pull text straight out of a capture using system OCR (built-in Windows OCR or macOS Vision, or Tesseract on Linux when installed), or download offline PaddleOCR on demand if you want stronger multi-language recognition.
- **Auto-redact PII:** Press Ctrl+Shift+R or click Auto PII in the Redact bar to cover sensitive data locally with solid black boxes. Basic scan needs no PII download (using built-in Windows/macOS OCR or tesseract-ocr on Linux) for emails, phones, payment cards, IBANs, Spanish IDs, US SSNs, IP addresses, API keys, URI credentials, and bearer tokens. An optional 12.7 MB local download adds the pinned newmean-ai/pii-small model and short-lived enquadre-pii helper for person names, street addresses, account handles, dates of birth, QR codes, and 1D barcodes with zero idle memory, and PNG/WebP exports zero hidden RGB under transparent pixels.
- **After capture:** Point enquadre at any shell command with `{file}` as the image path to upload captures or run a local workflow. If the command prints a URL, enquadre puts that link on your clipboard automatically.

### Closing download section and footer

- **Closing H2:** Download enquadre
- **Closing lead:** Enquadre is free, offline, and open source under AGPLv3, with native builds for Windows, macOS, and Linux.
- **Primary CTA:** Download latest release
- **Footer tagline:** Enquadre captures screenshots offline on Windows, macOS, and Linux without the bloat.

## Short launch and directory blurbs

### Directory blurb (AlternativeTo, Awesome lists, package indices)

> Enquadre is a free, open-source screenshot tool for Windows, macOS, and Linux built in Rust. In side-by-side Windows benchmarks across 13 tools, it is the fastest to open its capture screen (47.2 ms), the lightest at idle (1.4 MiB RAM), and the smallest installer (1.96 MB). It runs offline with region and window capture, annotations, local PII auto-redaction, system or offline PaddleOCR text copy, and an optional after-capture shell hook, with updates focused strictly on bug fixes and small quality-of-life refinements.

### Launch thread opener (Show HN / Reddit)

- **Title:** Show HN: Enquadre, an offline screenshot tool (47.2 ms capture, 1.4 MiB idle on Windows)
- **Opener:** I built enquadre because screenshot tools keep growing into 500 MB suites with accounts, cloud storage, and background processes eating memory all day. The tray stays in plain native code with no UI framework loaded, and the GPUI editor runs in a separate process. On a Windows benchmark against 12 other tools (methodology and raw runs at enquadre.micr.dev/benchmarks/), it opens in 47.2 ms and idles at 1.4 MiB, and native builds run on macOS and Linux too. Updates stay limited to bug fixes, performance work, and small quality-of-life polish so it stays a simple screenshot tool.

## Release note voice examples

Match the crisp, concrete style in [CHANGELOG.md](../CHANGELOG.md):

- **Latency / performance:** `On macOS, the tray now prepares the capture screen at launch, cutting first-press capture time from about 103 ms to 65-75 ms on an M5 Mac.`
- **Small QoL:** `Press Ctrl+C (or Cmd+C on macOS) directly on the capture screen to copy the selection even when Save or Edit has focus.`
- **Bug fix:** `Fixed a crash in the settings window when toggling switches rapidly on debug builds.`

## Unix 0.1.12 measurements, 4 December 2026

The measured development build leads all nine comparative metrics on both macOS and Linux X11. These figures identify the tested candidate, not the later signed 0.1.12 release artifacts. Exact executable hashes, package bytes, display modes and complete raw series are in [the scoreboard](performance/scoreboard.md).

| Metric | macOS 0.1.12 | Next tool | Linux X11 0.1.12 | Next tool |
| --- | ---: | --- | ---: | --- |
| First editor | 42.4 ms | Shottr 173.7 ms | 14.4 ms | ksnip 47.8 ms |
| Warm editor | 39.95 ms | Shottr 42.2 ms | 29.35 ms | ksnip 30.65 ms |
| Editing memory | 79.1 MiB | CleanShot 86.5 MiB | 18.3 MiB | Flameshot 34.3 MiB |
| After-close memory | 19.8 MiB | CleanShot 84.0 MiB | 10.5 MiB | Flameshot 25.9 MiB |

Warm editor time is the median of ten opens after the first. Mac editing memory uses the corrected observer that hides the fixture before sampling. Spectacle exits on close, so its zero after-close value is excluded from resident-memory ranking and shown as a dash; other Spectacle metrics remain eligible. Wayland completed 21 content-checked captures and the native editor workflow. Its first/warm frozen observations were 115.6/116.35 ms, including probe overhead; there is no comparable competitor ranking.
