#!/usr/bin/env bash
set -euo pipefail
export XDG_SESSION_TYPE=x11
openbox &
mkdir -p "$HOME/Pictures"
for i in {1..50}; do
  if xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 'window id'; then break; fi
  sleep .1
done
xprop -root _NET_SUPPORTING_WM_CHECK | grep 'window id'
# Shutter enumerates desktop windows at startup and requires a nonempty list.
xmessage -iconic -buttons OK -title Desktop "Benchmark desktop" &
for i in {1..50}; do
  if xprop -root _NET_CLIENT_LIST_STACKING | grep -q "0x"; then break; fi
  sleep .1
done
xprop -root _NET_CLIENT_LIST_STACKING | grep "0x"
(sleep 20; for _ in {1..13}; do scrot "trial/screen-$SECONDS.png"; xwininfo -root -tree | grep -i shutter | head -8; sleep 1; done) &
exec "$@"
