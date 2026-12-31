#!/usr/bin/env bash
set -euo pipefail
sudo apt-get update -qq
sudo apt-get install -y --no-install-recommends xvfb openbox libx11-xcb-dev libxtst-dev \
  libxres-dev x11-xserver-utils x11-utils mesa-utils libgl1-mesa-dri \
  libxkbcommon-x11-0 libxcb-randr0 libpipewire-0.3-0 libxdo3 libvulkan1 mesa-vulkan-drivers \
  fonts-dejavu-core xauth dbus-x11
libs=(-lX11 -lX11-xcb -lxcb -lXext -lXtst -lXRes -lpthread)
cc -O2 -o "$RUNNER_TEMP/editor-test" bench/linux-latency/editor-test.c "${libs[@]}"
xvfb-run -a "$RUNNER_TEMP/editor-test"
cc -O2 -o "$RUNNER_TEMP/linux-latency" bench/linux-latency/linux-latency.c "${libs[@]}"
