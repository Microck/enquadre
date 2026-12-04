#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
base=$PWD
out=$base/x11-retries
export DISPLAY=:0 XDG_SESSION_TYPE=x11 XAUTHORITY="$HOME/.Xauthority"
manager=$(pgrep -xo cinnamon)
export SESSION_MANAGER
SESSION_MANAGER=$(tr '\0' '\n' < "/proc/$manager/environ" | sed -n 's/^SESSION_MANAGER=//p')
tool=${1:?tool}
export HOME="$out/$tool/home" XDG_CONFIG_HOME="$out/$tool/config" XDG_CACHE_HOME="$out/$tool/cache"
export XDG_DATA_HOME="$out/$tool/data" XDG_RUNTIME_DIR="$out/$tool/runtime" GSETTINGS_BACKEND=memory
mkdir -p "$HOME/Pictures" "$XDG_CONFIG_HOME"
mkdir -m 700 "$XDG_RUNTIME_DIR"
cd "$out/$tool"
previous=$(xdotool getactivewindow || :)
read -r pointer_x pointer_y < <(xdotool getmouselocation --shell | awk -F= '/^X=/{x=$2}/^Y=/{print x,$2}')
resident=
cleanup() {
    if [[ -n "$resident" ]]; then kill "$resident" 2>/dev/null || :; wait "$resident" || :; fi
    if [[ -n "$previous" ]]; then xdotool windowactivate "$previous" || :; fi
    xdotool mousemove "$pointer_x" "$pointer_y" || :
}
trap cleanup EXIT
trap 'exit 1' INT TERM
if [[ "$tool" == flameshot ]]; then
    mkdir "$XDG_CONFIG_HOME/flameshot"
    printf '[General]\ncheckForUpdates=false\nshowDesktopNotification=false\n' > "$XDG_CONFIG_HOME/flameshot/flameshot.ini"
    flameshot > tool.log 2>&1 & resident=$!
    action=(--run 'flameshot gui' --action overlay)
else
    shutter --min_at_startup > tool.log 2>&1 & resident=$!
    action=(--run 'shutter -s' --action preview:ctrl+e --confirm return --preview-title-suffix ' - Shutter' --editor-title-suffix ' - Shutter DrawingTool')
fi
sleep 12
"$base/x11/linux-latency" editor --procs "$tool" "${action[@]}" --runs 11 --out "$tool-editor.jsonl" > progress.log 2>&1
