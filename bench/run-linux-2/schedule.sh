#!/usr/bin/env bash
# Start the run in the Mint VM (Lima, on the Mac) as a transient user service, after staging the two bench directories.
# ENQUADRE_BENCH_BINARY picks the enquadre build to measure.
set -euo pipefail
base=$(cd "$(dirname "$0")" && pwd)
[[ ! -e "$base/results/progress.log" ]]
. "$HOME/bench-linux/env.sh"
[[ -n ${DISPLAY:-} ]]
export XDG_SESSION_TYPE=x11
xdpyinfo >/dev/null
for command in jq xdotool dbus-run-session; do command -v "$command" >/dev/null; done
# Existing X11 dependencies came with the earlier run. Unpack the extra
# development headers privately if the machine only has the runtime libraries.
include=()
if ! pkg-config --exists xres xpresent x11-xcb xcb; then
    mkdir -p "$base/packages"
    (
        cd "$base/packages"
        apt-get download libxrandr-dev libxfixes-dev libxrender-dev libxres-dev libxpresent-dev libx11-xcb-dev libxcb1-dev
        for archive in *.deb; do dpkg-deb -x "$archive" root; done
    )
    include=(-I"$base/packages/root/usr/include")
fi
cc -O2 "${include[@]}" "$base/../linux-latency/linux-latency.c" -o "$base/linux-latency" -lX11 -l:libX11-xcb.so.1 -l:libxcb.so.1 -lXext -lXtst -l:libXRes.so.1 -l:libXpresent.so.1 -lpthread
unit=enquadre-bench-linux-2-20261130
test -x "$HOME/bench-linux/native-x11/native-bin/Enquadre"
systemd-run --user --collect --unit="$unit" \
    --setenv=DISPLAY="$DISPLAY" --setenv=ENQUADRE_BENCH_BINARY="${ENQUADRE_BENCH_BINARY:-$HOME/bench-linux/native-x11/native-bin/Enquadre}" --setenv=XDG_SESSION_TYPE=x11 --setenv=XAUTHORITY="${XAUTHORITY:-$HOME/.Xauthority}" \
    "$base/run.sh"
systemctl --user status --no-pager "$unit.service" | head -5
