# Windows capture timing

The Windows table measures how long the observer takes to confirm a frozen
capture on a 1920 × 1080 virtual desktop. It includes display sampling time.
It cannot establish when a physical monitor lit up or when a tool finished
copying pixels internally.

## What counts

1. The fixture draws a new numbered marker each refresh. Before pressing
   the shortcut, the observer must see the fixture in front and at least
   two changes in the last 150 ms.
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
13 tools. Each tool runs alone on three separate Blacksmith VMs. Each run
starts the resident tool, waits three minutes, samples memory every five
seconds for one minute, then records 21 presses. Keep every measurement.
Report the median of the three first presses and the median of the three
run medians for presses 2 through 21. Show the run range alongside the
median. A missing, repeated or incomparable run invalidates the comparison.
Never retry a completed measurement to get a better time.

The release JSON includes every press in order, the Blacksmith run ID,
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

## Refresh the stored Windows baseline

Routine CI runs only enquadre. Refresh all competitors once after a change
to the observer, machine or OS. When one tool changes version, replace just
that tool's three receipts. Keep the existing receipts for the other tools.

1. Build the Windows observer from `bench/latency` with its lockfile. In
   the Blacksmith runner checkout, update `harness/bin/capture-latency.exe`
   and `observer-build.json` together. Verify the self-test, a delayed
   screenshot, a blank cover and the short `latency-probe.yml` workflow
   before qualification. Diagnostic runs never count toward a score.
2. On the pinned runner, collect three independent `competitors.yml` runs
   of the 11 pinned packages and three `snagit-voxl.yml` runs of the
   licensed Snagit installation. Each matrix job has its own VM. Keep
   every complete run. Match the CPU, OS image, display and observer
   hashes across the set. Save the original receipts before they expire.
3. Use a fresh directory with one subdirectory per tool, using the exact
   names from `roster.json` plus `Snagit`. For each run, save the
   artifact's `receipt.json` under `<tool>/<run ID>/`. For example,
   from the enquadre root, with `RUNNER` pointing to the runner checkout
   and `RECEIPTS` to the receipt directory, download one ShareX run with

   ```sh
   gh run download "$RUN_ID" -R micr-dev/enquadre-blacksmith-probe \
     -n baseline-sharex22 -D "$RECEIPTS/ShareX/$RUN_ID"
   ```

4. Build and check the replacement before changing the stored file.

   ```sh
   python3 bench/vm-ci/windows-series.py --runner "$RUNNER" \
     --baseline "$RECEIPTS" --output "$RECEIPTS/windows.json.gz"
   python3 bench/vm-ci/windows-series.py --check-baseline "$RECEIPTS/windows.json.gz"
   cp "$RECEIPTS/windows.json.gz" bench/vm-ci/blacksmith-x64-baseline.json.gz
   ```

The builder checks the runner's binary and source hashes, pinned package
identities and all 36 receipts. The gate checks the saved source hashes
against the checkout before spending a Windows runner minute. Never mix
the old pause-based results with marker readings.
