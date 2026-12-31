#!/usr/bin/env bash
# Run once per competitor on a fresh runner after setup-linux.sh.
set -euo pipefail
package=$1
packages=("$package")
case "$package" in
  flameshot)
    name=Flameshot
    args=(--app /usr/bin/flameshot --trigger-command 'flameshot gui' --action overlay)
    ;;
  ksnip)
    name=ksnip
    args=(--app /usr/bin/ksnip --trigger-command 'ksnip -r' --action release)
    ;;
  kde-spectacle)
    name=Spectacle
    packages+=(qml-module-org-kde-kirigami2 qml-module-qtquick-layouts
      qml-module-qtquick-controls2 qml-module-qtquick-shapes)
    args=(--app /usr/bin/spectacle --trigger-command 'spectacle --background --region'
      --on-demand --action overlay)
    ;;
  shutter)
    name=Shutter
    packages=(./debs/shutter.deb desktop-file-utils)
    args=(--app /usr/bin/shutter --trigger-command 'shutter -s' --resident-arg=--min_at_startup
      --action preview:ctrl+e --confirm return --preview-title-suffix ' - Shutter'
      --editor-title-suffix ' - Shutter DrawingTool')
    ;;
  *) exit 2 ;;
esac

cd "$RUNNER_TEMP"
mkdir -p debs/partial
if [[ $package == shutter ]]; then
  curl -fsSL https://deb.debian.org/debian/pool/main/s/shutter/shutter_0.99.6-2_all.deb -o debs/shutter.deb
  echo "938fa3db814a217669ade35b863ef84ad0830ed3ff2b5522e304f306e5c0f742  debs/shutter.deb" | sha256sum -c
fi
# Count every dependency added to the same clean desktop, including recommendations.
sudo apt-get -o Dir::Cache::archives="$PWD/debs" -y --download-only install "${packages[@]}"
cat debs/*.deb > download
for deb in debs/*.deb; do dpkg-deb -x "$deb" installed; done
sudo apt-get -y install ./debs/*.deb
if [[ $package == shutter ]]; then sudo update-desktop-database; fi
version=$(dpkg-query -W -f='${Version}' "$package")
cd "$GITHUB_WORKSPACE"
xvfb-run -s '-screen 0 1920x1080x24' dbus-run-session -- bash bench/vm-ci/linux-desktop.sh \
  python3 bench/vm-ci/unix.py --harness "$RUNNER_TEMP/linux-latency" --output trial --keys run "${args[@]}"
python3 bench/vm-ci/receipts.py linux "$name" "$version" arm64 --package "$RUNNER_TEMP/download" \
  --installed "$RUNNER_TEMP/installed" --output "$package.json" trial
