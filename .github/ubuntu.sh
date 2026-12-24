#!/usr/bin/env bash
# What a bare Ubuntu 22.04 needs to build, test and start the app. To run the
# checks of ci.yml on another Linux:
#   podman run --rm -it -v "$PWD:/app:z" -w /app ubuntu:22.04
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get -qq update
apt-get -qq install -y --no-install-recommends \
    build-essential ca-certificates cmake curl file git xz-utils \
    fontconfig fonts-dejavu-core imagemagick libasound2-dev libegl1 libgl1 libgl1-mesa-dri \
    libx11-xcb1 libxcursor1 libxi6 libxkbcommon-x11-0 libxrandr2 mesa-vulkan-drivers \
    pkg-config x11-utils xauth xvfb >/dev/null
curl -fsSL https://sh.rustup.rs | sh -s -- -y -q --profile minimal -c clippy --default-toolchain "$RUST"
