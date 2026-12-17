#!/usr/bin/env bash
# Avoid unrelated third-party repositories on hosted runners. Keep normal APT
# configuration on older Ubuntu images without the standard deb822 file.
set -euo pipefail
options=()
if [[ -s /etc/apt/sources.list.d/ubuntu.sources ]]; then
  options=(-o Dir::Etc::sourcelist=/etc/apt/sources.list.d/ubuntu.sources -o Dir::Etc::sourceparts=-)
fi
sudo apt-get "${options[@]}" update --error-on=any
sudo apt-get "${options[@]}" install -y "$@"
