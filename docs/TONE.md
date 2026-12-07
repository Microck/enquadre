# Tone and voice guide

Voice, register, casing, and claim rules for enquadre across public copy, documentation, release notes, packaging metadata, and in-app UI. For ready-to-use strings and page copy, see [COPY.md](COPY.md).

## Positioning and moats

Every public surface builds on three concrete facts:

1. **Measured speed and low footprint.** Enquadre wins on the numbers that matter every time you press the shortcut, backed by repeatable runs on [enquadre.micr.dev/benchmarks/](https://enquadre.micr.dev/benchmarks/). The tray is native code with no UI framework loaded, and the editor runs separately and releases the screenshot on close.
2. **Zero bloat.** Offline by default, no account, no cloud drive, no telemetry, no background suite sitting in RAM. If you want uploads, you wire your own after-capture command.
3. **Intentional simplicity.** Enquadre is meant to feel finished. Updates fix bugs, reduce latency or footprint, and add small quality-of-life refinements. A screenshot tool should stay obvious instead of turning into a screen recorder, cloud platform, or AI suite.

## Voice: Sharp and Opinionated

Enquadre speaks with a clear engineering point of view. It is direct about what bloated screenshot software gets wrong, backs its own claims with measurements, and never raises its voice.

- **Own the stance.** Do not apologize for being small or call enquadre "just a small screenshot tool." Staying fast, lean, and focused is the entire design goal.
- **Critique the category, not people.** Call out 500 MB installers, 200 MB idle RAM, mandatory accounts, and cloud nagware plainly. Never insult other maintainers or trash competing projects by name. Name other tools only beside published benchmark numbers.
- **Stay composed and adult.** No profanity, no juvenile snark, no exclamation marks, and no defensive rants. Confident restraint hits harder than anger.
- **Lead with numbers and mechanisms.** Give the measured capture time or idle memory from [COPY.md](COPY.md) and explain the mechanism, such as the editor releasing its screenshot on close.
- **Frame scope limits as a promise.** Saying what enquadre will never add reassures users that the tool will still feel this fast a year from now. Never make the tight scope sound like abandonment or hostility toward feedback.

## Register by surface

Sharp opinion belongs on public positioning surfaces. Inside the app and reference docs, stay calm and neutral.

| Surface | Register | Casing | Rules |
| --- | --- | --- | --- |
| Landing page and launch posts | Sharpest opinion, clear hook | Sentence case | Lead with the three moats and verified benchmark wins. Write natural, complete sentences. |
| `README.md` | Sharp opening, terse technical reference | All-lowercase prose | Put the anti-bloat stance, benchmark numbers, and update scope near the top. Keep install, shortcuts, and build sections strictly factual. |
| `CHANGELOG.md` and GitHub releases | Concrete user impact | Sentence case | State what changed for the user and any measured speed or size gain. Omit internal chores. |
| Docs (`website/content/docs/`) | Plain reference | Sentence case | Explain how to install, capture, annotate, and configure. Zero sales copy or anti-bloat speeches. |
| In-app UI (`src/`) | Calm, minimal, respectful | Sentence case | Short labels, plain errors with a next step, zero snark, zero nagging. Match existing strings like "This is the only time enquadre will ask." |
| Packaging (Cargo, Homebrew, Scoop, Linux metadata) | Compact, offline-honest | Sentence case | Name what it does and its lean footprint. Never say "share screenshots" or imply built-in uploads. |

## Casing and brand naming

### README vs. everywhere else

- **`README.md` uses all-lowercase prose** for headings, paragraphs, and bullet text (`## why`, `## scope`, `press a shortcut...`). Keep exact case only for technical tokens, commands, shortcuts, filenames, and proper third-party names where lowercasing harms accuracy: `PaddleOCR`, `AppImage`, `Flatpak`, `SHA256SUMS.txt`, `LICENSE`, `Ctrl+PrtSc`, `Cmd+Shift+1`, `Ctrl+Shift+F9`, `X11`, `Enquadre --capture`, and OS paths (`%LOCALAPPDATA%\Enquadre`, `~/Library/Application Support/Enquadre`, `~/.config/Enquadre`).
- **Website, docs, changelog, packaging, and in-app UI use standard sentence case.** Do not use Title Case On Every Word in headings, buttons, or table headers ("Download enquadre", "Memory at idle", "Icon-only buttons").

### Product name: `enquadre` vs. `Enquadre`

- Write **`enquadre`** (lowercase) in the wordmark, page `<title>` tags, `README.md` prose, URLs, and mid-sentence references in marketing copy.
- Write **`Enquadre`** (capitalized) at the start of a sentence on sentence-case surfaces ("Enquadre runs offline.") and when naming the executable, macOS bundle, CLI command, or OS window title (`Enquadre.exe`, `Enquadre.app`, `Enquadre --capture`, `Enquadre settings`).
- Do not switch between `enquadre` and `Enquadre` inside the same sentence or UI panel.

## Benchmark and claim guardrails

Benchmark claims are only persuasive if a skeptical reader can click `/benchmarks/` and verify every word.

1. **Claim only what `/benchmarks/` publishes.** Never write "#1 on everything" or "fastest on every platform" while `/benchmarks/` has unmeasured platforms or columns where another tool ranks higher.
2. **Scope every figure to its measured platform and version.** A Windows idle-memory figure belongs to the Windows run.
3. **Cite the exact winning columns.** Use the platform, release, metric, rank and comparison from the verified numbers in [COPY.md](COPY.md).
4. **Keep Windows editor-open claims tied to the measured build.** The 0.1.9 result was a tie with ksnip. Use the current values and ranking in [COPY.md](COPY.md) for later measurements.
5. **Update copy in one order.** When publishing new benchmark tables, update the verified numbers in [COPY.md](COPY.md) first, then sync the website and `README.md`.

## Writing mechanics and banned patterns

- **No em dashes or en dashes.** Never use em dashes (U+2014) or en dashes (U+2013). Use periods, commas, colons, or parentheses instead.
- **No staccato fragments on landing pages or marketing surfaces.** Write natural, complete sentences. Never stack clipped fragments like "Fast. Light. Simple." or "No bloat. No accounts. No cloud."
- **No negative parallelisms.** Avoid "It's not just X, it's Y", "Not a suite, a tool", and "More than a screenshot app." State the point directly.
- **No empty hype or AI tells.** Replace vague praise with numbers, mechanisms, or silence:

| Avoid | Write instead |
| --- | --- |
| blazing-fast, lightning-fast, instant | measured shortcut-to-capture time for the platform |
| ultra-lightweight, featherweight, tiny | measured idle memory or installer size for the platform |
| a small screenshot tool | fast, offline, zero-bloat screenshot tool |
| seamless, effortless, intuitive experience | concrete flow ("press a shortcut, drag, copy") |
| crafted, obsessively, zero-compromise, modern, reimagined | cut the word |
| delve, crucial, pivotal, leverage, utilize, showcase, landscape, testament, elevate, streamline | plain words (`use`, `show`, `important`) or cut |
| share screenshots | copy or save screenshots |

- **Prefer active voice and plain words.** Replace "opens quickly" with the measured time to show the frozen capture. If a sentence could sit unchanged on another screenshot tool's site, rewrite it with a concrete fact or cut it.
- **Keep in-app UI copy minimal.** Delete captions that restate labels, cut "please" in routine prompts, cut "successfully" ("Copied", not "Successfully copied"), and never add hints defending fixed bugs. Every error states what failed and what to do next.

## Before and after

| Surface | Before | After | Why |
| --- | --- | --- | --- |
| Landing hero H1 | Screenshot tool ready before you are | The fastest screenshot tool, without the bloat | Drops the missing article and states both lead moats immediately. |
| Landing hero lead | Free and offline, on Windows, macOS and Linux. | Use the current Windows capture and idle-memory sentence from the [landing page copy kit](COPY.md#hero). | Replaces generic table-stakes copy with verified numbers and a clear point of view in complete prose. |
| README tagline | a small screenshot tool for windows, macos and linux. | a fast, offline screenshot tool for windows, macos and linux that refuses to turn into a bloated suite. | Replaces modest phrasing with an intentional stance while keeping README lowercase. |
| Scope statement | *(absent)* | A screenshot tool does not need a roadmap full of gimmicks. Updates fix bugs, cut latency, and add small quality-of-life refinements while keeping the app simple. | Makes the third moat explicit without sounding hostile or abandoned. |
| Linux desktop summary | Capture, mark up and share screenshots | Capture, annotate, and copy screenshots without bloat | Removes "share", which contradicts the offline-only promise. |
| Overclaimed pitch | #1 on everything across Windows, macOS, and Linux. Fast. Tiny. No bloat. | Use the platform-specific measurements in the [directory blurb](COPY.md#directory-blurb-alternativeto-awesome-lists-package-indices). | Removes unverifiable blanket claims and staccato fragments. |

## Review checklist

Check every public copy change against these before merging:

1. Are there zero em dashes, zero en dashes, and zero staccato marketing fragments?
2. Does every speed, RAM, or size figure match a published row on `enquadre.micr.dev/benchmarks/` and name the measured platform?
3. Are all three moats (measured speed/weight, zero bloat, bug-fix and small-QoL scope) accurately reflected without hype or profanity?
4. Does casing match the surface (all-lowercase prose in `README.md`, sentence case everywhere else, consistent `enquadre` / `Enquadre` usage)?
5. Are docs and in-app UI strings kept calm, neutral, and free of marketing speeches?
6. Did every banned AI/marketing buzzword get replaced with a concrete number, mechanism, or deletion?
