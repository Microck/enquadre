set -euo pipefail
cd /home/microck.guest/enquadre-perf-20261204
export DISPLAY=:0 XAUTHORITY="$HOME/.Xauthority"
mode=enquadre-capture-2624x1644
xrandr --verbose > capture-historical-display-before.txt
restore() {
    xrandr --output Virtual-1 --mode 2632x1646
    xrandr --delmode Virtual-1 "$mode"
    xrandr --rmmode "$mode"
    xrandr --verbose > capture-historical-display-restored.txt
}
xrandr --newmode "$mode" 367.96 2624 2832 3112 3600 1644 1647 1657 1704 -hsync +vsync
trap restore EXIT
xrandr --addmode Virtual-1 "$mode"
xrandr --output Virtual-1 --mode "$mode"
xrandr --verbose > capture-historical-display-active.txt
xdpyinfo | grep -q 'dimensions:.*2624x1644 pixels'
python3 linux-capture-workflow.py capture-workflow-historical-size
bash capture-candidate.sh capture-historical-1
