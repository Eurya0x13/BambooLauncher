#!/usr/bin/env bash
# Copyright (c) 2026 eurya0x13
set -euo pipefail

here="$(cd -- "$(dirname -- "$0")" && pwd)"
cache=${1:?pass the MobileGL cache directory}
ndk=${2:?pass the Android NDK directory}
output=${3:?pass the APK native library directory}
source "$here/../runtime-release.sh"
timeline=${BAMBOO_ANDROID_FRAME_TIMELINE:-0}
case "$timeline" in
    0) suffix="" ;;
    1) suffix="-diagnostics" ;;
    *)
        echo "BAMBOO_ANDROID_FRAME_TIMELINE must be 0 or 1" >&2
        exit 2
        ;;
esac

if [[ -n ${BAMBOO_MGL_ARCHIVE:-}${BAMBOO_MGL_SHA256:-} ]]; then
    archive=${BAMBOO_MGL_ARCHIVE:-}
    hash=${BAMBOO_MGL_SHA256:-}
    if [[ ! -f $archive || ! $hash =~ ^[0-9a-f]{64}$ ]]; then
        echo "Expected BAMBOO_MGL_ARCHIVE and BAMBOO_MGL_SHA256 together" >&2
        exit 2
    fi
    printf '%s  %s\n' "$hash" "$archive" | sha256sum --check --strict
else
    if [[ $timeline == 1 ]]; then
        read -r tag digest < <(awk '$1 == "BambooMGL" {print $2, $4}' \
            "$here/../runtime-releases.sha256")
        if [[ -z $digest ]]; then
            echo "No BambooMGL Diagnostics pin. Set BAMBOO_MGL_ARCHIVE and BAMBOO_MGL_SHA256." >&2
            exit 2
        fi
        runtime_release BambooMGL "$tag" "$digest"
    else
        runtime_release BambooMGL "" ""
    fi
    archive="$cache/.releases/$release_hash/BambooMGL-android-arm64-v8a$suffix.tar.gz"
    runtime_asset "$archive" "$release_hash"
fi

stage=$(mktemp -d "$cache/.release.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
tar -xzf "$archive" -C "$stage"
(
    cd "$stage"
    sha256sum --check --strict SHA256SUMS
    grep -Exq '[0-9a-f]{64}  libMobileGL\.so' SHA256SUMS
    grep -Exq '[0-9a-f]{40}' REVISION
    grep -Fxq "https://github.com/Eurya0x13/BambooMGL/commit/$(cat REVISION)" SOURCE.txt
)

# Check dlsym targets before packaging. Only the diagnostic library may expose trace hooks.
"$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf" -Whl --dyn-syms \
    "$stage/libMobileGL.so" > "$stage/elf"
python3 - "$stage/elf" "$timeline" <<'PYELF'
import sys
from pathlib import Path

rows = [line.split() for line in Path(sys.argv[1]).read_text().splitlines() if line.strip()]
loads = [int(row[-1], 0) for row in rows if row[0] == "LOAD"]
exports = {row[7] for row in rows if len(row) >= 8 and
           row[3:6] == ["FUNC", "GLOBAL", "DEFAULT"] and row[6] != "UND"}
if ["Machine:", "AArch64"] not in rows or not loads or min(loads) < 16384:
    sys.exit("BambooMGL requires ARM64 with 16 KiB load alignment")
hooks = {"MobileGL_SetAndroidWindowSwapHook", "MobileGL_SetAndroidSwapIntervalObserver"}
trace = {"MobileGL_SetAndroidWindowSwapObserver", "MobileGL_SetAndroidFrameTraceSample"}
required = hooks | trace if sys.argv[2] == "1" else hooks
if required - exports:
    sys.exit(f"BambooMGL missing exports: {sorted(required - exports)}")
if sys.argv[2] == "0" and trace & exports:
    sys.exit("BambooMGL release must not include frame diagnostics")
PYELF

install -Dm644 -t "$output/mobilegl-notices" \
    "$stage"/{LICENSE,COPYING,COPYING.LESSER,README.md,SOURCE.txt,REVISION}
install -m644 "$stage/libMobileGL.so" "$output/libMobileGL.so"
