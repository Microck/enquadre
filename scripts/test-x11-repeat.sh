#!/usr/bin/env bash
# Run against a built Enquadre binary. Requires xvfb-run, xauth and xdotool.
set -euo pipefail
binary=$(realpath "${1:-target/debug/Enquadre}")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf 'folder %s\nnotifications off\ncheck-updates off\nmagnifier off\n' "$work" > "$work/settings.txt"

env -i PATH="$PATH" HOME="$work" XDG_RUNTIME_DIR="$work" XDG_SESSION_TYPE=x11 \
  ENQUADRE_SETTINGS_DIR="$work" ENQUADRE_TRACE=1 \
  xvfb-run -a -s '-screen 0 320x240x24 -nolisten tcp' bash -eu -s -- "$binary" <<'X11'
binary=$1
capture() {
  : > "$HOME/trace"
  timeout 10 "$binary" --capture --save 2>"$HOME/trace" &
  local pid=$!
  until grep -q x11-selector-ready "$HOME/trace"; do
    kill -0 "$pid" || { cat "$HOME/trace" >&2; exit 1; }
    sleep 0.01
  done
  xdotool "$@"
  wait "$pid" || { cat "$HOME/trace" >&2; exit 1; }
}

printf 'region other-monitor 56 48 64 56\n' >> "$HOME/settings.txt"
capture key r key Escape
test ! -e "$HOME"/*.png
capture mousemove 56 48 mousedown 1 mousemove 64 56 mouseup 1
capture key Escape
capture key r
shots=("$HOME"/*.png)
test "${#shots[@]}" -eq 2
cmp "${shots[@]}"
grep -q '^region .* 56 48 64 56$' "$HOME/settings.txt"
X11
