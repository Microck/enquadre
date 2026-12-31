#!/usr/bin/env bash
set -euo pipefail
sudo apt-get update -qq
sudo apt-get install -y --no-install-recommends xvfb openbox libx11-xcb-dev libxtst-dev \
  libxres-dev libxpresent-dev x11-xserver-utils x11-utils mesa-utils libgl1-mesa-dri \
  libxkbcommon-x11-0 libxcb-randr0 libpipewire-0.3-0 libxdo3 libvulkan1 mesa-vulkan-drivers \
  fonts-dejavu-core xauth dbus-x11
cc -O2 -o "$RUNNER_TEMP/linux-latency" bench/linux-latency/linux-latency.c \
  -lX11 -lX11-xcb -lxcb -lXext -lXtst -lXRes -lXpresent -lpthread
