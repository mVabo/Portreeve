#!/bin/sh
# Installs what is needed to build Portreeve on Debian or Ubuntu.
set -eu
sudo=""
[ "$(id -u)" = 0 ] || sudo=sudo
$sudo apt-get update
$sudo apt-get install -y build-essential clang cmake pkg-config \
    libasound2-dev libfontconfig-dev libwayland-dev libx11-xcb-dev \
    libxkbcommon-x11-dev libssl-dev libzstd-dev libvulkan-dev
