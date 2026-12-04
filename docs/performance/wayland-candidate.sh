#!/bin/bash
set -euo pipefail
base=$(cd "$(dirname "$0")" && pwd)
phase=${1:?result name required}
harness=${2:?existing Wayland harness directory required}
out="$base/$phase"
mkdir -m 700 "$out" "$out/runtime" "$out/settings" "$out/home"
unset DISPLAY XAUTHORITY SWAYSOCK WAYLAND_DISPLAY
export XDG_RUNTIME_DIR="$out/runtime" XDG_SESSION_TYPE=wayland GDK_BACKEND=wayland
export HOME="$out/home" ENQUADRE_SETTINGS_DIR="$out/settings"
export PATH="$harness/sway-root/usr/bin:$PATH"
export LD_LIBRARY_PATH="$harness/sway-root/usr/lib/aarch64-linux-gnu"
printf 'onboarded on\ncheck-updates off\n' > "$ENQUADRE_SETTINGS_DIR/settings.txt"
cat > "$out/sway.conf" <<'SWAY'
output HEADLESS-1 mode 1920x1080@60Hz
seat seat0 fallback true
xwayland disable
SWAY
sha256sum "$base/Enquadre" "$harness/wayland-probe.py" > "$out/hashes.txt"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 sway --config "$out/sway.conf" > "$out/sway.log" 2>&1 &
compositor=$!
fixture=
cleanup() {
    if [[ -n "$fixture" ]]; then kill "$fixture" 2>/dev/null || true; wait "$fixture" || true; fi
    kill "$compositor" 2>/dev/null || true
    wait "$compositor" || true
}
trap cleanup EXIT
trap 'exit 1' INT TERM
for ((attempt=0; attempt<100; attempt++)); do
    sockets=("$XDG_RUNTIME_DIR"/sway-ipc.*.sock)
    displays=("$XDG_RUNTIME_DIR"/wayland-*)
    if [[ -S "${sockets[0]}" && -S "${displays[0]}" ]]; then break; fi
    kill -0 "$compositor"
    sleep .05
done
export SWAYSOCK="${sockets[0]}" WAYLAND_DISPLAY="${displays[0]##*/}"
swaymsg -rt get_version > "$out/version.json"
swaymsg -rt get_outputs > "$out/outputs.json"
jq -e 'length == 1 and (.[0] | .active and .name == "HEADLESS-1" and .current_mode.width == 1920 and .current_mode.height == 1080 and .current_mode.refresh == 60000 and .scale == 1 and .rect.x == 0 and .rect.y == 0)' "$out/outputs.json" >/dev/null
/usr/bin/python3 "$base/wayland-editor.py" "$base/Enquadre" "$out/editor"
/usr/bin/python3 "$harness/wayland-probe.py" fixture > "$out/fixture.log" 2>&1 &
fixture=$!
/usr/bin/python3 "$harness/wayland-probe.py" "$base/Enquadre" 21 180 > "$out/trials.jsonl" 2> "$out/probe.log"
jq -es 'length == 21 and all(.closed)' "$out/trials.jsonl" >/dev/null
date -Is > "$out/DONE"
