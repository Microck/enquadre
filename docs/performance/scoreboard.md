# macOS and Linux candidate scoreboard

Measured on 4 December 2026. This unreleased candidate leads all nine comparative metrics on each platform. Final Wayland verification and cleanup are complete. The measurements below precede the 0.1.12 release integration; public tables use the 0.1.12 release label, and the benchmark documentation identifies these measured development builds explicitly.

| Metric | macOS candidate | Best comparable competitor | Linux X11 candidate | Best comparable competitor |
| --- | ---: | --- | ---: | --- |
| First frozen capture | 65.4 ms | Shottr 113.1 ms | 87.0 ms | ksnip 167.7 ms |
| Warm frozen capture | 37.2 ms | Shottr 53.3 ms | 60.25 ms | ksnip 137.4 ms |
| Idle private memory | 13.3 MiB | CleanShot 54.0 MiB | 6.5 MiB | Flameshot 25.9 MiB |
| Download bytes | 1,997,152 | Shottr 2,587,276 | 3,684,540 | Shutter 15,074,568 |
| Installed regular-file bytes | 3,943,968 | Shottr 7,266,713 | 11,361,629 | Flameshot 64,901,727 |
| First editor opening | 42.4 ms | Shottr 173.7 ms | 14.4 ms | ksnip 47.8 ms |
| Warm editor opening | 39.95 ms | Shottr 42.2 ms | 29.35 ms | ksnip 30.65 ms |
| Private memory while editing | 79.1 MiB | CleanShot 86.5 MiB | 18.3 MiB | Flameshot 34.3 MiB |
| Private memory after closing | 19.8 MiB | CleanShot 84.0 MiB | 10.5 MiB | Flameshot 25.9 MiB |

## Candidate identity

The same source snapshot produced each platform build. The Linux timing build is ARM64; Linux package sizes use amd64, as the published table does. macOS sizes use the ad-hoc-signed test bundle and DMG, not a published notarized release.

- Source: [source-file hashes](../../bench/unix-performance/configure-source-hashes.txt) and [archive/artifact hashes](../../bench/unix-performance/configure-artifact-hashes.txt).
- macOS executable: `9747e4ac0d65f378dfda77669a5b5b32cad47d45cf39b63b87281138981cc974`.
- Linux ARM64 executable: `91f4e5c5dad0ddcb4f60361bd19bf480c526d7779512395bf41fcd417223916a`.
- Linux amd64 executable: `c7d872cc445d31030d9bd9c0dd4ef965101d7be4873e09414f0f335f27847a43`.
- Linux tar.xz: `647543ef76793da9cfc6bce3e8e709d861e14911ffd3360c7fd664eb06a07275`.
- macOS DMG: `28df12da8c456a422a75cf5f82df07cd7e809408a328d31e1b3854c5dd62871a`.

## Measurement and reuse rules

Warm capture is the median of trials 2 through 21. Warm editor opening is the median of trials 2 through 11, averaging the middle pair. Memory uses all 12 idle or 11 editor samples. Every accepted capture passed its content check and closed; every accepted editor closed. All samples, including outliers, remain in the receipts. No retries were pooled or selected to replace a slower result for this candidate.

Mac: M5 MacBook Pro, macOS 26.3, built-in Retina display. Both Lima VMs stayed stopped throughout timing. Capture uses the unchanged original harness (`5117ee446f1fdb6dac47c2be97c852b469926a85eb46825ec5bbafae3c872ec7`). Editor measurements use the corrected visible-window observer (`1542d0d932fdc5dbe1e447d1d338f4ce13875d9b69a4e834708151f8eb0e7998`), also used for the retained Shottr and CleanShot comparisons. The fixture is hidden before measuring editing memory.

Linux: the same six-vCPU ARM64 Lima `linux-bench` VM, Ubuntu 24.04.5, kernel 6.8.0-151, Cinnamon X11. The original harness is unchanged (`24c9d70ea88afb221c2f2a40bc634028c847adf16b6dcfd69cc4e81bb644769b`). Capture and idle were remeasured at the historical capture baseline's 2624x1644 dimensions. Editor trials used 2632x1646, matching the editor comparator run. The temporary capture mode ran at 59.98 Hz and was removed after restoring 2632x1646. Historical receipts do not contain a complete modeline, so exact historical blanking timings cannot be verified. No physical Mac display settings changed.

The full Linux runner includes a one-second untimed pause between capture-harness exit and editor-harness launch so Cinnamon can remove the prior fixture. It changes no timed interval, sample count, idle period, threshold or harness code. Capture-only verification uses the original 180-second idle, 12 memory samples and 21 captures.

Competitors were reused under the repository rules: same machine, OS, harness and tool versions. Capture sources are [Linux audit](../../bench/run-linux-2/vm-018-audit/run-record.md) and the existing Mac capture receipts. Editor sources are the [Linux 0.1.11 suite](../../bench/unix-v011/run-record.md) and the corrected Mac `visible` series. Exact package comparisons come from [size-record.md](../../bench/size-record.md). The Linux package table uses stock Ubuntu dependencies, not the separate Mint table.

Spectacle's exited-process after-close value is excluded from the resident comparison at the owner's request. Its other measurements remain eligible. The resident shortcut and clipboard process remain alive after editing. These results establish a lead in these measured tables, not on every Linux desktop or machine.

## Receipts and correctness

- [macOS full series](../../bench/unix-performance/mac/mac-editor-enquadre-full-11-configure-full-1).
- [Linux editor full series](../../bench/unix-performance/linux/full-configure-1).
- [Linux capture at historical dimensions](../../bench/unix-performance/linux/capture-historical-1).
- [Linux native move/resize/picker/export proof](../../bench/unix-performance/linux/workflow-configure-move-resize).
- [Release integration record](release-record.md). Older diagnostic candidates and full task archives remain in the local performance workspace.
- [Corrected Mac editor observer](editor-observer.swift), used for the candidate and retained competitor series.

Verification includes 80 passing application tests, four passing software-raster tests, the frozen-pixmap crop test under Xvfb, hidden-before-handoff behavior, native capture/Edit/Copy, resizing, color-picker rendering, correct exported dimensions and pixels, and resident clipboard survival. The CPU/GPU reference comparison preserved exported pixels exactly; editor and picker screenshots differed by at most 2 and 3 channel levels respectively.

Wayland has no comparable competitor set. The final binary passed its native editor workflow and all 21 content-checked captures in headless Sway at 1920x1080@60. First frozen observation was 115.6 ms and the warm median was 116.35 ms; the warm probe itself took 17.6 ms median. These are observation intervals including probe overhead, not exact application latency or a ranked win. [Raw Wayland receipts](../../bench/unix-performance/linux/wayland-configure-final-1).

Cleanup verified no task-owned native processes, staging directories or launch agent remained. Both Lima VMs are stopped. The task Raft workspace was destroyed. The owner's installed Enquadre PID9138 and CleanShot PID77036 remained intact. The original VM mode was restored and its temporary mode removed. Full task evidence archives were copied locally and verified against remote SHA-256 values before removal. No spending, commits, pushes, releases, publication or Windows desktop use occurred.

[Machine-readable final scoreboard](../../bench/unix-performance/final-scoreboard.json).
