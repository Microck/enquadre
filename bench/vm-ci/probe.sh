set -eu
export XDG_SESSION_TYPE=x11
openbox &
sleep 1
xrandr
glxinfo -B
mkdir -p ~/Pictures
case "$TOOL" in
  enquadre) set -- --app "$PWD"/enquadre-*/Enquadre --action shift+Tab,return ;;
  flameshot) set -- --app /usr/bin/flameshot --trigger-command 'flameshot gui' --action overlay ;;
  ksnip) set -- --app /usr/bin/ksnip --trigger-command 'ksnip -r' --action release ;;
  kde-spectacle) set -- --app /usr/bin/spectacle --trigger-command 'spectacle -r' --on-demand --action overlay ;;
  shutter) set -- --app /usr/bin/shutter --trigger-command 'shutter -s' --resident-arg=--min_at_startup --action preview:ctrl+e --confirm return --preview-title-suffix ' - Shutter' --editor-title-suffix ' - Shutter DrawingTool' ;;
esac
python3 bench/vm-ci/unix.py --harness /tmp/linux-latency --output trial --keys ctrl+shift+F9 --probe-only "$@"
