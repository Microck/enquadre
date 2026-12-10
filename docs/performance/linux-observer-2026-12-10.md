# Linux editor observer correction

## Measurement error

The editor-open contract ends at detection of the editor window. Sequential observer queries added unrelated desktop work to that measurement.
The visibility check also needed to distinguish mapped windows from windows
the compositor actually shows.

The first correction recorded each accepted window immediately instead of
waiting for the remaining tree scan. A passive XRecord trace had shown the
editor mapped at 17 ms and identified at 18-19 ms, followed by 49 unrelated
requests before the observer reported 32.4 ms.

A second trace showed another source of delay: sequential attribute queries
made each scan take much longer than its nominal 1 ms polling interval. The
observer checked an unmapped editor at 13 ms, the window manager mapped it at
19 ms, and the next check reached it at 31 ms. An isolated real-window test
confirmed the effect: 1,024 unrelated windows added 22.1-22.9 ms of detection
lag after the target was already mapped.

The observer now submits each tree level's attribute and geometry requests as
a batch on Xlib's existing XCB connection. It still examines replies in the
original front-to-back order. Owned candidates receive a fresh visibility and
size check before acceptance. Ownership, title, size, existing-window
exclusions, error policy and timestamp placement remain unchanged. Xlib keeps
ownership of the event queue.

A mapped window with `_NET_WM_STATE_HIDDEN` remains invisible. The observer
now excludes it from both discovery and the initial visible-window set, so
revealing that same window can be detected. The closure predicate is unchanged.

The presentation-event wait retains its full 250 ms budget after discovery.
Trial counts, screenshot-content checks, closure checks, exclusions and strict
comparison rules are unchanged. This corrects measurement delay; it does not
make the application faster.

## Verification

`bench/linux-latency/editor-test.c` exercises real windows on an isolated Xvfb
server. It verifies ownership and title filtering, hidden and small-window
exclusion, front-to-back order, exclusion of existing windows, and recording
the observation before the trailing tree scan. Additional checks cover managed
frames, InputOnly windows, owned child widgets, area filtering, toolbar resize
and hidden-window mapping. A mapped-HIDDEN window is rejected until its hidden
state clears, then accepted using the same window ID.

The final observer passed these checks. In the same isolated scan-lag fixture,
1,024 unrelated windows added 1.1-2.8 ms instead of 22.1-22.9 ms. These are
diagnostic observations, not release qualification.

## Comparison refresh

All four Linux competitors and the native Enquadre candidate completed one
full sequence on the same owned OSMates VM with the final observer. Every
stage exited successfully; no attempt was substituted. All competitor
executables and runner scripts matched their recorded identities.

| Tool | First capture (ms) | Warm capture median (ms) | First editor (ms) | Warm editor median (ms) |
| --- | ---: | ---: | ---: | ---: |
| ksnip | 179.3 | 164.9 | 7.7 | 28.3 |
| Shutter | 792.5 | 778.5 | 65.0 | 30.05 |
| Flameshot | 194.9 | 194.8 | Excluded: edits in overlay | Excluded: edits in overlay |
| Spectacle | 659.2 | 644.1 | Excluded: edits in overlay | Excluded: edits in overlay |

Each accepted run retains 21 capture trials and 11 editor trials, plus the
existing 180-second settle and 12 idle samples where applicable. Normalized
samples, executable identities and environment identity are stored in
`bench/vm-ci/baseline.json.gz`. Completion and cleanup receipts, workflow
proofs, source and binary identities, counts, content, closure and exclusions
were validated before assembly. Windows and macOS baseline records are
unchanged. Package sizes and installed inventories were retained because the
packages and executables did not change.

Spectacle retains `--background --region` with `--action overlay --on-demand`.
Shutter retains its existing measurement profile: automatic presentation of
the main window is disabled for capture trials and restored for editor trials
and cleanup. Neither profile changed in this refresh.

The first-editor target is now **7.7 ms**, replacing 13.9 ms from the previous
observer. The native candidate in this full comparison measured 6.2 ms first
and 6.95 ms warm. These development measurements do not qualify a packaged
release or replace the published figures in `docs/COPY.md` or the website.

## Separate editor preparation

The capture and editor remain separate windows. Initial X11 iconic and hidden
state lets the window manager prepare the editor without showing it or taking
focus. Reveal removes the temporary taskbar/pager exclusions and uses the real
input timestamp to activate the editor.

A subsequent image check caught a stale blank scene during the compositor's
reveal animation. The application now paints the screenshot on the existing
Prepare message, before Show reveals it. An immediate Show still waits for
that real work. No timer or benchmark-specific path is involved.

The follow-up native build passed 66 paired image cases across 100% and 125%
scale, six EOF cancellations, eight standalone Edit cases, two capture
cancellations, window movement, all eight resize edges, maximize/restore,
minimize/restore, minimum size, close, annotation and external clipboard checks.
The paired screen probe observed first screenshot pixels at 29-36 ms medians,
versus 51-67 ms for the previous implementation. These pixel observations are
independent diagnostics, not the editor-window gate or full-frame completion.
The unchanged observer measured three normal editor opens at 6.8, 7.3 and
5.4 ms. Final packaged qualification remains required.

## Identity and retained evidence

- Machine: `enquadre-linux`, Debian arm64, kernel `6.12.118+deb13-arm64`,
  `1920x1080` at `59.93 Hz`, virgl on Apple M5, Mesa `25.0.7-2+deb13u1`.
- Previous observer SHA-256:
  `b1cee29c330e359b848e4e7bd7e8515a649d49ba1fcf4300f9dc6f143d130317`.
- Final observer SHA-256, pinned in `run-osmates.sh`:
  `af32f8170e6dd9efc0565b3a7752d99f00246389d90ea5a4326af6d2baa79a41`.
- Native Enquadre executable SHA-256:
  `203576cd262a9a67bad7fb136a96e8a1e332fc2287db9ecb3d015b3e47ac45a5`.
- Full refresh archive `hidden-editor-refresh-evidence.tar.gz`:
  `5fc6f42615d107a88b5b70537bb219ffdabb10bfa2c95d054cf5faca94d307a0`.

The complete refresh archive includes the exact observer source, binary and
passing native Xvfb semantic checks used before the run. The earlier batching
and scan-lag evidence remains in the task's prior archives.

The follow-up paint-before-reveal candidate has executable SHA-256
`1f1972c892096fd5a8618237ac45e1872d9185da5c1ff8d4dae803c060240fe3`.
Its paired image and protocol evidence is retained in
`hidden-editor-staged-v2-evidence.tar.gz` (SHA-256
`bded958794242147273315bf0569a9781b6ed7227c1f95c5a58dfbb52604f010`).
The normal timing/hidden proof and window-control/clipboard proof are retained
in the corresponding `hidden-editor-staged-v2-timing-evidence` and
`hidden-editor-staged-v2-controls-evidence` archives. Earlier failed experiments
remain separate and were not substituted into the baseline.

After the simplification review restored the shared diagnostic reporting, the
final native build passed the protocol, standalone/focus, window-control,
clipboard, hidden-window and three-open checks again. Its executable SHA-256
is `23fa33cc0edbac7e77d4b940baa080d677b5f2f0a92d74cb31d42b967849f868`.
The final source and proof are retained in `hidden-editor-staged-v3-evidence.tar.gz`
(SHA-256 `d309d9adc3cd805b33947ddcc241118af4643247f64a1eff53bd07b4ba97702b`).
