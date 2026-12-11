#!/usr/bin/env bash
set -euo pipefail

# These packages come from Ubuntu. Hosted runners also configure vendor feeds
# that do not need to be reachable for Bamboo's build.
apt_options=(-o Dir::Etc::sourcelist=/etc/apt/sources.list.d/ubuntu.sources
    -o Dir::Etc::sourceparts=- -o Acquire::Retries=3)
sudo apt-get "${apt_options[@]}" update
sudo apt-get "${apt_options[@]}" install -y "$@"
