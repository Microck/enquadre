set -eu
binary=$1
if [[ $DESKTOP == composite ]]; then
  xcompmgr -a &
  sleep 1
fi
xsetroot -solid '#32ba75'

export ENQUADRE_SETTINGS_DIR="$RUNNER_TEMP/controls"
mkdir "$ENQUADRE_SETTINGS_DIR"
printf 'onboarded on\nnotifications off\ncheck-updates off\nsound off\n' > "$ENQUADRE_SETTINGS_DIR/settings.txt"
ENQUADRE_TRACE=1 "$binary" --capture 2>trace &
parent=$!
wait_for() {
  for _ in {1..100}; do
    if grep -q "$1" trace; then return; fi
    sleep .1
  done
  cat trace
  exit 1
}
wait_for x11-selector-ready
xdotool mousemove 100 100 mousedown 1 mousemove 500 400 mouseup 1
wait_for editor-capture-prepared
xdotool key ctrl+e
wait_for editor-window-open
id=$(xdotool search --onlyvisible --sync --name '^Enquadre$' | head -1)
geometry() {
  sleep .5
  eval "$(xdotool getwindowgeometry --shell "$id")"
  echo "position $X $Y size $WIDTH $HEIGHT"
}
geometry
xprop -id "$id" _MOTIF_WM_HINTS _NET_WM_STATE
xprop -id "$id" _MOTIF_WM_HINTS | grep -q '0x2, 0x0, 0x0'
import -window "$id" editor.png
convert editor.png -format '%[pixel:p{540,350}]' info:
convert editor.png -format '%[pixel:p{540,350}]' info: | grep -E '50,186,117|#32BA75'
drag() {
  xdotool mousemove --window "$id" "$1" "$2" mousedown 1 sleep .2 mousemove_relative 45 30 sleep .2 mouseup 1
}
x=$X; y=$Y
drag 300 24
geometry
(( X > x && Y > y ))
width=$WIDTH; height=$HEIGHT
drag "$((WIDTH-2))" "$((HEIGHT-2))"
geometry
(( WIDTH > width && HEIGHT > height ))
button() {
  xdotool mousemove --window "$id" "$((WIDTH-$1))" 24 click 1
  sleep .3
}
button 69
geometry
(( WIDTH == 1920 && HEIGHT == 1080 ))
button 69
geometry
(( WIDTH < 1920 && HEIGHT < 1080 ))
button 115
xprop -id "$id" _NET_WM_STATE | grep _NET_WM_STATE_HIDDEN
xdotool windowactivate --sync "$id"
geometry
button 23
if xdotool search --onlyvisible --name '^Enquadre$'; then exit 1; fi
wait "$parent"
echo 'Verified X11 move, resize, maximize, restore, minimize and close'
