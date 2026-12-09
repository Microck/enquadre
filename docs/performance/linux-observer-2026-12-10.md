# Linux editor observer correction

## Measurement error

The editor-open contract ends at detection of the editor window. The previous
observer collected every eligible window, finished walking the desktop tree,
and only then recorded the detection time. Work inspecting unrelated windows
therefore inflated the result.

A passive XRecord diagnostic observed the editor being mapped 17 ms after Edit
and identified at 18-19 ms. The observer continued another 49 requests and
reported 32.4 ms. This diagnostic establishes the measurement error; it is not
a release qualification result.

The observer now records each window's time after its ownership, viewability,
size, and required title have been verified. Selection order and exclusion of
existing windows remain unchanged. The presentation-event wait retains its
full 250 ms budget after discovery. Trial counts, screenshot-content checks,
closure checks, exclusions, and strict comparison rules are unchanged.

`bench/linux-latency/editor-test.c` exercises real windows on an isolated Xvfb
server. It verifies ownership and title filtering, hidden and small-window
exclusion, front-to-back order, exclusion of existing windows, and recording
the observation before the trailing tree scan. It passed with 5.615 ms of
trailing scan work excluded.

## Comparison refresh

All four Linux competitors were remeasured on the same owned OSMates VM with
the corrected observer. No old editor timings were retained. Windows and macOS
baseline records are unchanged.

| Tool | First capture (ms) | Warm capture median (ms) | First editor (ms) | Warm editor median (ms) |
| --- | ---: | ---: | ---: | ---: |
| ksnip | 178.2 | 170.85 | 13.9 | 31.2 |
| Shutter | 799.7 | 790.05 | 57.8 | 47.0 |
| Flameshot | 210.1 | 202.2 | Excluded: edits in overlay | Excluded: edits in overlay |
| Spectacle | 745.5 | 684.35 | Excluded: edits in overlay | Excluded: edits in overlay |

Each accepted run retains 21 capture trials and 11 editor trials, plus the
existing 180-second settle and 12 idle samples where applicable. Normalized
samples, executable identities, and environment identity are stored in
`bench/vm-ci/baseline.json.gz`; `receipts.run_receipt` and `gate.measurements`
validated completion, cleanup, content, closure, counts, and exclusions.
Installed and downloaded sizes were reused because the executables and
packages did not change.

The first Spectacle attempt mistakenly used `spectacle -r`. Escape opened its
viewer, and the unchanged closure check rejected the run. The accepted rerun
uses the original command, recovered from the owned VM's service journal:
`spectacle --background --region`, with `--action overlay --on-demand`.
The failed attempt remains in the diagnostic archive; it was not treated as a
passing sample or used to relax closure checks.

The corrected first-editor target is **13.9 ms**, replacing 16.5 ms. The native
Enquadre comparison measured 20.6 ms and still failed. A later input-timestamp
candidate measured 17.7 ms in a full uninstrumented sequence and also failed.
Neither native comparison qualifies a release artifact.

## Identity and retained evidence

- Machine: `enquadre-linux`, Debian arm64, kernel `6.12.118+deb13-arm64`,
  `1920x1080` at `59.93 Hz`, virgl on Apple M5, Mesa `25.0.7-2+deb13u1`.
- Previous observer SHA-256:
  `b8b2d95aefb5f4f8d26ff94eb0784517400ffeb1414e448346030135838e1d02`.
- Corrected observer SHA-256, also pinned in `run-osmates.sh`:
  `b1cee29c330e359b848e4e7bd7e8515a649d49ba1fcf4300f9dc6f143d130317`.
- Task archive `observer-rebaseline-v2-evidence.tar.gz`:
  `17a32b88d76380237e66817464589366e8f4e4fb1e7436d69681573574b7677f`.
- Task archive `spectacle-correct-command.tar.gz`:
  `6f71eacad3315f99758cad25d941b3c7b3e687910d3208f0fdb774cc4b211316`.

The source files used to build the observer matched the archived source bytes.
Every accepted competitor executable hash matched its previous baseline
identity. The archives remain with the release task's evidence; the canonical
baseline contains the accepted normalized measurements.
