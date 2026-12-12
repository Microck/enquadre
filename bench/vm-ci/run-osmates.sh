#!/usr/bin/env bash
set -euo pipefail

# Serial OSMates CI runner for macOS then Linux on the shared MacBook host.
# Enforces single-VM execution, exact observer & artifact SHA-256 verification,
# and guaranteed guest shutdown + cleanup on both success and failure.

MAC_ARTIFACT_DIR="$1"
LINUX_ARTIFACT_DIR="$2"
OUTPUT_DIR="$3"
EXPECTED_COMMIT="$4"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
OSMATES="${OSMATES:-$HOME/.local/bin/osmates}"
MAC_OBSERVER_SHA="034a02068a70926836efe184e049fdbe2834605b4877dbac3195cd80ad200018"
LINUX_OBSERVER_SHA="af32f8170e6dd9efc0565b3a7752d99f00246389d90ea5a4326af6d2baa79a41"

mkdir -p "$OUTPUT_DIR"
RUN_ID="$(date -u +%Y%m%d-%H%M%S)-$$"
MAC_VM="bench-macos-$RUN_ID"
LINUX_VM="bench-linux-$RUN_ID"
TIMINGS_FILE="$OUTPUT_DIR/unix-timings.json"

ts() { date -u +%Y-%m-%dT%H:%M:%SZ; }

assert_no_running_vms() {
  local list
  list="$("$OSMATES" vm list)"
  if printf '%s\n' "$list" | grep -Eq 'running|starting'; then
    echo "Refusing to start benchmark while another OSMates VM is active:" >&2
    printf '%s\n' "$list" >&2
    exit 1
  fi
}

# The sandbox has no host shares or clipboard and is deleted on stop.
# Tie it to this shell so cancellation also stops the guest.
clone_guest() {
  "$OSMATES" vm clone "$1" "$2" --preset agent-sandbox --egress blocked --owner-pid "$$"
}

# The guest agent can answer before the signed-in desktop helper is ready.
wait_for_desktop() {
  python3 - "$OSMATES" "$1" <<'PY'
import subprocess, sys, time
command = [sys.argv[1], "vm", "exec", sys.argv[2], "--user", "microck", "--desktop", "--timeout", "5", "--", "/usr/bin/true"]
last_error = "No desktop response"
for _ in range(30):
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=5)
        if result.returncode == 0:
            sys.exit(0)
        last_error = result.stderr.strip()
    except subprocess.TimeoutExpired:
        last_error = "Desktop readiness request timed out"
    time.sleep(2)
raise SystemExit(f"Desktop session for {sys.argv[2]} did not become ready: {last_error}")
PY
}

STAGE_START="$(ts)"
MAC_START=""
MAC_END=""
MAC_CLEANUP_END=""
LINUX_START=""
LINUX_END=""
LINUX_CLEANUP_END=""

write_timings() {
  python3 - "$TIMINGS_FILE" "$STAGE_START" "$MAC_START" "$MAC_END" "$MAC_CLEANUP_END" "$LINUX_START" "$LINUX_END" "$LINUX_CLEANUP_END" <<'PY'
import json, sys
keys = ["stage_start", "macos_start", "macos_end", "macos_cleanup_end", "linux_start", "linux_end", "linux_cleanup_end"]
data = {k: (v or None) for k, v in zip(keys, sys.argv[2:])}
open(sys.argv[1], "w").write(json.dumps(data, indent=2) + "\n")
PY
}

# Validate build metadata before booting any VM
read -r MAC_VER MAC_PKG_FILE MAC_PKG_SHA MAC_EXE_SHA < <(python3 - "$MAC_ARTIFACT_DIR/metadata.json" "$EXPECTED_COMMIT" <<'PY'
import json, sys
m = json.load(open(sys.argv[1]))
assert m["commit"] == sys.argv[2], f"macOS commit mismatch: {m['commit']} != {sys.argv[2]}"
print(m["version"], m["package_file"], m["package_sha256"].lower(), m["exe_sha256"].lower())
PY
)
read -r LINUX_VER LINUX_PKG_FILE LINUX_PKG_SHA LINUX_EXE_SHA < <(python3 - "$LINUX_ARTIFACT_DIR/metadata.json" "$EXPECTED_COMMIT" <<'PY'
import json, sys
m = json.load(open(sys.argv[1]))
assert m["commit"] == sys.argv[2], f"Linux commit mismatch: {m['commit']} != {sys.argv[2]}"
print(m["version"], m["package_file"], m["package_sha256"].lower(), m["exe_sha256"].lower())
PY
)

MAC_DMG="$MAC_ARTIFACT_DIR/$MAC_PKG_FILE"
LINUX_TAR="$LINUX_ARTIFACT_DIR/$LINUX_PKG_FILE"
[[ "$(shasum -a 256 "$MAC_DMG" | awk '{print $1}')" == "$MAC_PKG_SHA" ]] || { echo "macOS DMG SHA-256 mismatch" >&2; exit 1; }
[[ "$(shasum -a 256 "$LINUX_TAR" | awk '{print $1}')" == "$LINUX_PKG_SHA" ]] || { echo "Linux tarball SHA-256 mismatch" >&2; exit 1; }

# ---------------------------------------------------------------------------
# Phase 1: macOS (enquadre-macos)
# ---------------------------------------------------------------------------
assert_no_running_vms
MAC_START="$(ts)"
MAC_STAGE="/Users/microck/enquadre-ci-$RUN_ID"
MAC_OUT="$OUTPUT_DIR/macos-run"
mkdir -p "$MAC_OUT"

cleanup_mac() {
  trap - EXIT
  local copy_ok=1
  "$OSMATES" vm copy "$MAC_VM:$MAC_STAGE/trial" "$MAC_OUT/trial" || copy_ok=0
  "$OSMATES" vm copy "$MAC_VM:$MAC_STAGE/installed-inventory.json" "$MAC_OUT/installed-inventory.json" || copy_ok=0
  "$OSMATES" vm stop "$MAC_VM"
  MAC_CLEANUP_END="$(ts)"
  write_timings
  [[ $copy_ok == 1 ]]
}
clone_guest enquadre-macos "$MAC_VM"
trap cleanup_mac EXIT

"$OSMATES" vm start "$MAC_VM"
wait_for_desktop "$MAC_VM"

"$OSMATES" vm exec "$MAC_VM" --user microck -- mkdir -p "$MAC_STAGE"
"$OSMATES" vm copy "$MAC_DMG" "$MAC_VM:$MAC_STAGE/$MAC_PKG_FILE" --owner microck
"$OSMATES" vm copy "$SCRIPT_DIR/unix.py" "$MAC_VM:$MAC_STAGE/unix.py" --owner microck

cat > "$MAC_OUT/measure-macos.sh" <<'EOF'
#!/bin/bash
set -euo pipefail
stage="$1"
pkg="$2"
expected_pkg_sha="$3"
expected_exe_sha="$4"
expected_obs_sha="$5"
cd "$stage"
mkdir mount
mounted=0
cleanup() {
  if [[ $mounted == 1 ]]; then hdiutil detach "$PWD/mount" || true; fi
}
trap cleanup EXIT
printf '%s  %s\n' "$expected_pkg_sha" "$pkg" | shasum -a 256 -c
hdiutil attach -nobrowse -readonly -mountpoint "$PWD/mount" "$pkg"
mounted=1
ditto "$PWD/mount/Enquadre.app" "$PWD/Enquadre.app"
hdiutil detach "$PWD/mount"
mounted=0
codesign --verify --deep --strict "$PWD/Enquadre.app"
printf '%s  %s\n' "$expected_exe_sha" "$PWD/Enquadre.app/Contents/MacOS/Enquadre" | shasum -a 256 -c
xattr -dr com.apple.quarantine "$PWD/Enquadre.app" 2>/dev/null || true
obs="/Users/microck/enquadre-bench/preview-v6/MacBench.app"
obs_bin="$obs/Contents/MacOS/$(/usr/local/bin/python3 -c "import plistlib; print(plistlib.loads(open('$obs/Contents/Info.plist','rb').read())['CFBundleExecutable'])")"
printf '%s  %s\n' "$expected_obs_sha" "$obs_bin" | shasum -a 256 -c
/usr/local/bin/python3 - "$PWD/Enquadre.app" "$PWD/installed-inventory.json" <<'PY'
import hashlib, json, sys
from pathlib import Path
root = Path(sys.argv[1])
files = [
    {"path": p.relative_to(root).as_posix(), "bytes": p.stat().st_size,
     "sha256": hashlib.sha256(p.read_bytes()).hexdigest()}
    for p in sorted(root.rglob("*")) if p.is_file() and not p.is_symlink()
]
Path(sys.argv[2]).write_text(json.dumps(files, indent=2) + "\n")
PY
/usr/local/bin/python3 "$stage/unix.py" \
  --app "$PWD/Enquadre.app" \
  --harness "$obs" \
  --output "$PWD/trial" \
  --keys cmd+shift+1 \
  --action shift+tab,return
EOF
"$OSMATES" vm copy "$MAC_OUT/measure-macos.sh" "$MAC_VM:$MAC_STAGE/measure-macos.sh" --owner microck
"$OSMATES" vm exec "$MAC_VM" --desktop --timeout 720 -- /bin/bash "$MAC_STAGE/measure-macos.sh" \
  "$MAC_STAGE" "$MAC_PKG_FILE" "$MAC_PKG_SHA" "$MAC_EXE_SHA" "$MAC_OBSERVER_SHA"

MAC_END="$(ts)"
cleanup_mac
assert_no_running_vms

python3 "$SCRIPT_DIR/receipts.py" macos enquadre "$MAC_VER" arm64 \
  --package "$MAC_DMG" \
  --installed-inventory "$MAC_OUT/installed-inventory.json" \
  --output "$OUTPUT_DIR/macos-candidate.json" \
  "$MAC_OUT/trial"

# ---------------------------------------------------------------------------
# Phase 2: Linux (enquadre-linux)
# ---------------------------------------------------------------------------
assert_no_running_vms
LINUX_START="$(ts)"
LINUX_STAGE="/home/microck/enquadre-ci-$RUN_ID"
LINUX_OUT="$OUTPUT_DIR/linux-run"
mkdir -p "$LINUX_OUT"

cleanup_linux() {
  trap - EXIT
  local copy_ok=1
  "$OSMATES" vm copy "$LINUX_VM:$LINUX_STAGE/trial" "$LINUX_OUT/trial" || copy_ok=0
  "$OSMATES" vm copy "$LINUX_VM:$LINUX_STAGE/installed-inventory.json" "$LINUX_OUT/installed-inventory.json" || copy_ok=0
  "$OSMATES" vm stop "$LINUX_VM"
  LINUX_CLEANUP_END="$(ts)"
  write_timings
  [[ $copy_ok == 1 ]]
}
clone_guest enquadre-linux "$LINUX_VM"
trap cleanup_linux EXIT

"$OSMATES" vm start "$LINUX_VM"
wait_for_desktop "$LINUX_VM"

"$OSMATES" vm exec "$LINUX_VM" --user microck -- mkdir -p "$LINUX_STAGE"
"$OSMATES" vm copy "$LINUX_TAR" "$LINUX_VM:$LINUX_STAGE/$LINUX_PKG_FILE" --owner microck
"$OSMATES" vm copy "$SCRIPT_DIR/unix.py" "$LINUX_VM:$LINUX_STAGE/unix.py" --owner microck

cat > "$LINUX_OUT/measure-linux.sh" <<'EOF'
#!/bin/bash
set -euo pipefail
stage="$1"
pkg="$2"
expected_pkg_sha="$3"
expected_exe_sha="$4"
expected_obs_sha="$5"
cd "$stage"
mkdir -p app
printf '%s  %s\n' "$expected_pkg_sha" "$pkg" | sha256sum -c -
tar -xf "$pkg" -C app
app="$(find "$PWD/app" -maxdepth 2 -type f -name Enquadre | head -n 1)"
test -n "$app"
printf '%s  %s\n' "$expected_exe_sha" "$app" | sha256sum -c -
harness="/home/microck/enquadre-bench/linux-latency"
printf '%s  %s\n' "$expected_obs_sha" "$harness" | sha256sum -c -
python3 - "$PWD/app" "$PWD/installed-inventory.json" <<'PY'
import hashlib, json, sys
from pathlib import Path
root = Path(sys.argv[1])
files = [
    {"path": p.relative_to(root).as_posix(), "bytes": p.stat().st_size,
     "sha256": hashlib.sha256(p.read_bytes()).hexdigest()}
    for p in sorted(root.rglob("*")) if p.is_file() and not p.is_symlink()
]
Path(sys.argv[2]).write_text(json.dumps(files, indent=2) + "\n")
PY
python3 "$stage/unix.py" \
  --app "$app" \
  --harness "$harness" \
  --output "$PWD/trial" \
  --keys ctrl+shift+F9 \
  --action shift+Tab,return
EOF
"$OSMATES" vm copy "$LINUX_OUT/measure-linux.sh" "$LINUX_VM:$LINUX_STAGE/measure-linux.sh" --owner microck
"$OSMATES" vm exec "$LINUX_VM" --desktop --timeout 720 -- \
  systemd-run --user --wait --pipe --collect /bin/bash "$LINUX_STAGE/measure-linux.sh" \
  "$LINUX_STAGE" "$LINUX_PKG_FILE" "$LINUX_PKG_SHA" "$LINUX_EXE_SHA" "$LINUX_OBSERVER_SHA"

LINUX_END="$(ts)"
cleanup_linux
assert_no_running_vms

python3 "$SCRIPT_DIR/receipts.py" linux enquadre "$LINUX_VER" arm64 \
  --package "$LINUX_TAR" \
  --installed-inventory "$LINUX_OUT/installed-inventory.json" \
  --output "$OUTPUT_DIR/linux-candidate.json" \
  "$LINUX_OUT/trial"

write_timings
echo "macOS and Linux candidate receipts written cleanly."
