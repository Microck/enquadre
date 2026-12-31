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
exec "$@"
