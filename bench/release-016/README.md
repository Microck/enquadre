# Benchmarks for the code in enquadre 0.1.16

The 7 December 2026 measurements use the following source snapshots and packages. The version in the measured binaries was 0.1.15. The public 0.1.16 binaries are built separately by the release workflow.

| Platform | Setup | Source snapshot | Download bytes | Installed bytes |
| --- | --- | --- | ---: | ---: |
| Windows | Snapdragon X Elite Lenovo Yoga, Windows 11 Pro | `2a274fa26f4b86bc7af92d434a81a56767dea7a4` | 1796875 | 4034369 |
| macOS | OSMates macOS Arm64 guest, Darwin 27.2 | `501177ea5f7c1f15174d50f80f9f986ec5f3137c` | 2045860 | 4059263 |
| Linux | OSMates Debian 13 Arm64 guest, X11 at 1920 × 1080 | `501177ea5f7c1f15174d50f80f9f986ec5f3137c` | 3483972 | 9555869 |

The source difference between the benchmark snapshots was confined to the Windows editor. Windows used a pinned 2944 × 1840 display. The macOS package was ad-hoc signed. Linux package bytes use the tested Arm64 tarball and the corresponding installed payload.

Enquadre completed 21 captures, 12 idle samples and 11 editor trials per platform. The Windows capture and memory measurements retain the original Yoga protocols. All eight standalone Windows editors were rerun with the same composed-frame observer, which verifies that the editor shows the captured fixture and its controls. Tools that edit in the capture overlay have no standalone editor-open times. The recorded competitor results use the corresponding harness on the same setup.

The [results](results.json) include the complete comparison rows, benchmark artifact and observer hashes, and both Windows editor timing summaries. Linux first-editor time is reported separately from the eight shared measures.
