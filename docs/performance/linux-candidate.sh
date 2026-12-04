#!/bin/bash
set -euo pipefail
base=$(cd "$(dirname "$0")" && pwd)
phase=${1:?phase required}
out="$base/$phase"
mkdir "$out"
export DISPLAY=:0 XDG_SESSION_TYPE=x11
export XAUTHORITY="$HOME/.Xauthority"
export ENQUADRE_SETTINGS_DIR="$out/settings"
export XDG_CONFIG_HOME="$out/config" XDG_DATA_HOME="$out/data" XDG_CACHE_HOME="$out/cache"
export GSETTINGS_BACKEND=memory
mkdir -p "$ENQUADRE_SETTINGS_DIR" "$out/pictures"
printf 'onboarded on
check-updates off
folder %s
' "$out/pictures" >"$ENQUADRE_SETTINGS_DIR/settings.txt"
for tool in Enquadre flameshot ksnip shutter spectacle; do
    if pgrep -u "$UID" -x "$tool" >/dev/null; then echo "$tool already running" >&2; exit 1; fi
done
exec >"$out/progress.log" 2>&1
xrandr --current >"$out/display.txt"
uname -a >"$out/system.txt"
sha256sum "$base/Enquadre" "$base/linux-latency" >"$out/hashes.txt"
previous_focus=$(xdotool getactivewindow 2>/dev/null || true)
read -r pointer_x pointer_y < <(xdotool getmouselocation --shell | awk -F= '/^X=/{x=$2}/^Y=/{print x,$2}')
resident=
cleanup() {
    if [[ -n "$resident" ]]; then kill "$resident" 2>/dev/null || true; wait "$resident" || true; fi
    if [[ -n "$previous_focus" ]]; then xdotool windowactivate "$previous_focus" || true; fi
    xdotool mousemove "$pointer_x" "$pointer_y"
}
trap cleanup EXIT
trap 'exit 1' INT TERM
"$base/Enquadre" >"$out/enquadre.log" 2>&1 & resident=$!
sleep 3
if [[ "$phase" == diagnostic* ]]; then
    "$base/linux-latency" editor --procs Enquadre --keys ctrl+shift+F9 --action shift+Tab,return --runs 3 --out "$out/editor.jsonl"
else
    sleep 180
    "$base/linux-latency" mem --procs Enquadre --out "$out/idle.jsonl"
    "$base/linux-latency" pattern --procs Enquadre --keys ctrl+shift+F9 --runs 21 --gap 2500 --window 2500 --out "$out/capture.jsonl"
    jq -es 'length == 21 and all(.frozen != null and .source_frame_ms != null and .closed == "escape")' "$out/capture.jsonl" >/dev/null
    # Cinnamon must finish removing the prior fullscreen fixture before X11 reuses its IDs.
    sleep 1
    "$base/linux-latency" editor --procs Enquadre --keys ctrl+shift+F9 --action shift+Tab,return --runs 11 --out "$out/editor.jsonl"
    jq -es 'length == 11 and all(.closed)' "$out/editor.jsonl" >/dev/null
fi
date -Is >"$out/DONE"
