#!/usr/bin/env bash
set -euo pipefail
export XDG_SESSION_TYPE=x11
openbox &
mkdir -p "$HOME/Pictures"
wait_for_property() {
  for _ in {1..50}; do
    if xprop -root "$1" | grep -q '0x'; then return 0; fi
    sleep .1
  done
  echo "Openbox did not publish $1" >&2
  exit 1
}
wait_for_property _NET_SUPPORTING_WM_CHECK
# Shutter enumerates desktop windows at startup and requires a nonempty list.
xmessage -iconic -buttons OK -title Desktop "Benchmark desktop" &
wait_for_property _NET_CLIENT_LIST_STACKING
exec "$@"
