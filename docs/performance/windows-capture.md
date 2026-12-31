# Windows capture timing

The Windows table measures how long the observer takes to confirm a frozen
capture on a 1920 × 1080 virtual desktop. It includes display sampling time.
It cannot establish when a physical monitor lit up or when a tool finished
copying pixels internally.

## What counts

1. The fixture draws a new numbered marker for each read. On the 64 Hz
   desktop the observer starts at most one read per 15.625 ms. A slow
   desktop read consumes that interval so it can sample again immediately.
   Before pressing the shortcut, the observer must see the fixture in front
   and at least two changes in the last 150 ms.
2. The clock starts immediately before the key-down events. An independent
   thread keeps drawing and reading the desktop while the keys are held.
3. The same capture window must cover both test points throughout a read.
   The observer reads the marker from the composed desktop even when the
   screen has stopped changing. It checks the marker against the frames
   drawn for this press. A blank window, stalled reader or old capture
   cannot supply this evidence.
4. The clock stops at the **second** consecutive read of the same marker
   under that window, after the fixture advances. The timestamp belongs
   to the completed read. A frame's original draw time and the last
   change on the uncovered desktop are never the stop time.
5. The same marker and window must persist for at least 300 ms after that
   read and through the end of the 2.5 s observation. A gap above 100 ms
   anywhere from the last pre-press read to the end of observation
   invalidates the press. The runner checks the window
   owner against the tested executable and verifies cancellation. The
   fixture must resume visible motion before another trial.

Each raw press records when the fixture began drawing the captured marker
(`source_frame_ms`), when the observer first read it under the capture
window (`first_read_ms`) and when the second read finished (`frozen`).
Only the draw time can precede key-down. The final read time
(`confirmed_ms`), sample count and largest gap document the stability check.

Before each tool runs, the observer tests itself three times. It saves a
visible marker, keeps the pattern moving for 200 ms, then shows the saved
marker in a separate window. A read before that window is shown fails
the self-test. A solid cover must also fail to produce a capture time.

## How to compare tools

Use the same observer binary and pinned machine configuration for all
12 tools. Each tool runs alone on three separate GitHub-hosted VMs. Each run
starts the resident tool, waits three minutes, samples memory every five
seconds for one minute, then records 21 presses. Keep every measurement.
Report the median of the three first presses and the median of the three
run medians for presses 2 through 21. Show the run range alongside the
median. A missing, repeated or incomparable run invalidates the comparison.
Never retry a completed measurement to get a better time.

The release JSON includes every press in order, the GitHub Actions run ID,
the first press and the repeat median for each VM. Memory and editor
metrics use the median of all eligible samples. Package sizes come from
the same installer and file inventory across the three runs.

The release gate requires enquadre to beat the best eligible competitor
in every metric. A tie or loss blocks release. Invalid evidence requires a
new measurement. A valid loss calls for an improvement to the app.

The previous Windows observer inferred a freeze from a pause in desktop
updates. Its results cannot be rescored under this protocol. Refresh the
whole Windows baseline when the observer changes. The macOS and Linux
observers have separate baselines.

Lightshot’s Inno Setup installer writes a new uninstall log on each VM.
The baseline records all three hashes for `unins000.dat` and counts its
full size. Its path and byte count must match on every VM. All other
installed files must also have identical hashes.

## Refresh the stored Windows baseline

Routine CI runs only enquadre. Refresh all competitors once after a change
to the observer, machine or OS. When one tool changes version, replace just
that tool's three receipts. Keep the existing receipts for the other tools.

Use standard `windows-2025` runners with four logical processors on an
AMD EPYC 7763. The Hyper-V display reports 1920 × 1080 at 64 Hz. The
workflow builds the observer from the locked Rust project and the editor
fixture from source. All machines must match the CPU, image, memory,
display, driver and observer hashes.

1. Dispatch `bench.yml` with a JSON array of IDs from
   [roster.json](../../bench/vm-ci/windows/roster.json). For example,
   `gh workflow run bench.yml -f 'competitors=["sharex22","ksnip"]'`.
   Each tool gets a fresh VM. If GitHub allocates a different CPU, the
   job stops before measurement. Request only the missing tools until
   each has three valid runs. Investigate any other failure first.
2. Save each artifact's `receipt.json` in a fresh directory under
   `<tool name>/<run ID>/`. Use the exact name from the roster.

   ```sh
   gh run download "$RUN_ID" -n baseline-sharex22 -D "$RECEIPTS/ShareX/$RUN_ID"
   ```

3. Assemble the 33 receipts outside the input directory. Check the
   resulting baseline before replacing the one in the repository.

   ```sh
   python3 bench/vm-ci/windows-series.py --runner bench/vm-ci/windows \
     --baseline "$RECEIPTS" --output windows.json.gz
   python3 bench/vm-ci/windows-series.py --check-baseline windows.json.gz
   cp windows.json.gz bench/vm-ci/windows-x64-baseline.json.gz
   ```

## Historical Snagit results

[Version 0.1.21](https://github.com/Microck/enquadre/releases/download/v0.1.21/benchmark-results.json)
includes Snagit 13.1.2 on Blacksmith's AMD EPYC 4565P. Its first press
took 121.2 ms and repeat presses took 104.5 ms with the old timer. Both
times are unverified. Idle memory was 120.7 MiB, editor open time was
175.5 ms, and memory with the editor open and after closing it was
213.3 and 213.2 MiB. The download was 106,232,264 bytes and the installed
files totaled 182,387,955 bytes. These figures remain historical because
the machine and timer changed. They do not set thresholds for GitHub VMs.
