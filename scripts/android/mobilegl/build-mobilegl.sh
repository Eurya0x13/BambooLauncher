#!/usr/bin/env bash
# Copyright (c) 2026 eurya0x13
set -euo pipefail

here="$(cd -- "$(dirname -- "$0")" && pwd)"
cache="${1:?pass the MobileGL cache directory}"
ndk="${2:?pass the Android NDK directory}"
output="${3:?pass the APK native library directory}"
mkdir -p "$cache" "$output"
exec {lock}>"$cache/mobilegl.lock"
flock "$lock"
rm -f "$output/libMobileGLServer.so"
exec bash "$here/prepare-release.sh" "$cache" "$ndk" "$output"
