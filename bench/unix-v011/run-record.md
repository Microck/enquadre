# Additional 0.1.11 benchmarks

Measured on 4 December 2026. The release manifest matched both the Linux ARM64 tarball and the notarized macOS ARM64 DMG. The archive SHA-256 values were `257d22ce12bee5351e5f5c4201f4eca7b648f2462a7d47d12be1eda6630fb507` and `9c8913d856a40b97999a70395b3b1e64db3c8ff350664f03733648de2382d25a`, respectively. [Release manifest](https://github.com/Microck/enquadre/releases/download/v0.1.11/SHA256SUMS.txt)

## Linux editor

The Ubuntu 24.04.5 ARM64 `linux-bench` Lima guest on the M5 MacBook Pro ran Linux `6.8.0-151-generic` and Cinnamon on X11. The single display ran at 2632 × 1646 and 59.98 Hz. This suite used the published X11 editor harness (`24c9d70ea88afb221c2f2a40bc634028c847adf16b6dcfd69cc4e81bb644769b`) and [runner](../run-linux-2/run.sh) with disposable tool state. The display dimensions differed slightly from the earlier X11 run, so all five editor tools were run here. The VM returned to `Stopped` at the end of the Linux runs.

Each tool completed 11 trials including the first. Opening latency ends at an editor window detection for the separate editors. The start points differ per app. Report the first trial and the median of the next ten. Private-memory medians use all eleven trials, with the harness sampling three seconds after opening and three seconds after closing.

| Tool | Start of editor timing | First open | Warm open | Editing RAM | RAM after close |
| --- | --- | ---: | ---: | ---: | ---: |
| enquadre 0.1.11 | Edit command | 213.4 ms | 104.3 ms | 82.9 MiB | 7.9 MiB |
| ksnip 1.10.1 | Selection release | 47.8 ms | 30.65 ms | 138.1 MiB | 138.1 MiB |
| Shutter 0.99.2 | Annotate from the preview | 91.9 ms | 43.4 ms | 201.6 MiB | 201.6 MiB |
| Flameshot 15.0.0 | In capture overlay | | | 34.3 MiB | 25.9 MiB |
| Spectacle 23.08.5 | In capture overlay | | | 178.1 MiB | 0.0 MiB |

Flameshot's startup notification covered the fixture and Shutter's capture window did not appear during the first pass. Their independent retries used a 12-second startup wait and the correct session manager address. The Flameshot profile disabled its update check and desktop notifications. [Retry runner](x11-editor-retry.sh) · [Raw editor trials and package versions](x11/)

## Wayland capture

The same VM ran Sway 1.9 and wlroots 0.17.1 with the headless Pixman backend at 1920 × 1080 and 60 Hz. The runner disabled XWayland and used an isolated Wayland socket, D-Bus session and fixture. It ran after the initial X11 editor pass and before the independent X11 retries. Both capture and observation used the native screencopy path. [Output receipt](wayland/outputs.json) · [Compositor version](wayland/version.json)

The fixture's gray patch had to keep changing before the trial. The probe checked for the expected dimming of both patches and a stable animated patch for at least 180 ms. It recorded the end of the first matching `grim` read that survived confirmation. Escape closed each overlay and the underlying animation resumed. The first run followed a 180-second idle. All 21 trials completed.

| Metric | enquadre 0.1.11 |
| --- | ---: |
| First frozen frame observed | 115.0 ms |
| Warm median, trials 2 through 21 | 115.55 ms |
| Warm range | 113.9 to 118.2 ms |
| Warm median duration of the first matching probe | 17.5 ms |

The timer starts before launching `Enquadre --capture` and includes observation overhead. The first trial's last live probe began at 80.7 ms and the first confirmed frozen probe returned at 115.0 ms. This setup measures headless Sway only. [Runner](wayland/wayland-run.sh) · [Probe](wayland/wayland-probe.py) · [Raw trials](wayland/trials.jsonl)

## Windows download audit

The [signed English installer](https://download.techsmith.com/snagit/enu/1312/snagit.exe) for Snagit 13.1.2.7933 is 106,232,264 bytes. The download returned HTTP 200 and Windows verified TechSmith's Authenticode signature. The installer was inspected without execution. XerahS still has 9 of 11 completed editor trials. The owner deferred Windows desktop use for a fresh run. [Download receipt](snagit-download.json)

## macOS editor

The MacBook Pro M5 ran macOS 26.3 (25D125) on its built-in 3024 × 1964 Retina display. The official 0.1.11 app bundle passed strict code-signature verification. The owner had an Enquadre settings window open, so the benchmark used an isolated copy with a separate shortcut and settings directory. The Linux benchmark VM was stopped for this series.

The first probes showed that the editor started, but the original harness could not confirm the foreground window. The [measured variant](mac/window-harness.patch) stops the timer when WindowServer lists the new editor. It waits three seconds before sampling memory, hides the fixture, sends Escape to the editor PID, verifies that its window closed, and samples memory again after three seconds. The cue for Enquadre was pressing Space on its focused Edit button. The harness binary SHA-256 was `65fb83dae808393a16d76d9038795c8f9163fc88067418861cb0a8216da23417`.

| Tool | Start of editor timing | First open | Warm open | Editing RAM | RAM after close | Completed |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| enquadre 0.1.11 | Edit command | 152.7 ms | 140.65 ms | 72.5 MiB | 20.3 MiB | 11 of 11 |
| Shottr 1.10.0 | Selection release | 175.1 ms | 46.3 ms | 133.6 MiB | 93.5 MiB | 11 of 11 |
| CleanShot X 5.0.4 | Annotate from preview | 189.3 ms | 188.65 ms | 85.9 MiB | 83.2 MiB | 11 of 11 |

The warm result is the median of the ten opens after the first. Memory figures are the median physical footprint across all eleven samples. This measures window registration or transition to the editor state. The start action differs by tool. [Enquadre raw trials](mac/enquadre-editor.jsonl) · [Permission receipt](mac/permissions.jsonl)

The CleanShot series used the existing area shortcut and the synthetic preview's Annotate button. It identified the editor's Cocoa close control through Accessibility, verified the editor closed, sampled memory, and removed the synthetic preview before the next trial. Its harness binary SHA-256 was `f543cd5736f962d0f107e163ccda45154c429bc99096b2e8b1af825a0867e802`. [CleanShot raw trials](mac/cleanshot-editor.jsonl)

The Shottr series followed an untimed first-run choice to open the editor. Shottr reuses a window created before selection release. The harness detects when that window expands to the editor size, a transition verified with a screenshot of the synthetic fixture in the editor. The harness used the same Accessibility close procedure and verified the editor disappeared after every trial. Its binary SHA-256 was `73d4c8da56dd310d63b0e5c7b482dc3f0c3719e0209ca51d90559ffd42d6b70b`. [Shottr raw trials](mac/shottr-editor.jsonl) · [Competitor harness patch](mac/competitor-harness.patch)

Cleanup restored Shottr's preferences to the saved pre-setup values and stopped Shottr. CleanShot remained resident without an editor or preview, the owner's Enquadre settings window remained open, and the Linux VM remained stopped.
