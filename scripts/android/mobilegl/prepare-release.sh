#!/usr/bin/env bash
set -euo pipefail

here="$(cd -- "$(dirname -- "$0")" && pwd)"
cache=${1:?pass the MobileGL cache directory}
ndk=${2:?pass the Android NDK directory}
output=${3:?pass the APK native library directory}
source "$here/../runtime-release.sh"
runtime_release BambooMGL "" ""
archive="$cache/.releases/$release_hash/BambooMGL-android-arm64-v8a.tar.gz"
runtime_asset "$archive" "$release_hash"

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

# The launcher registers these two hooks via dlsym. A missing export otherwise
# silently disables native swap feedback even when the library loads.
"$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf" -Whl --dyn-syms \
    "$stage/libMobileGL.so" > "$stage/elf"
python3 - "$stage/elf" <<'PYELF'
import sys
from pathlib import Path

rows = [line.split() for line in Path(sys.argv[1]).read_text().splitlines() if line.strip()]
loads = [int(row[-1], 0) for row in rows if row[0] == "LOAD"]
exports = {row[7] for row in rows if len(row) >= 8 and
           row[3:6] == ["FUNC", "GLOBAL", "DEFAULT"] and row[6] != "UND"}
if ["Machine:", "AArch64"] not in rows or not loads or min(loads) < 16384:
    sys.exit("BambooMGL requires ARM64 with 16 KiB load alignment")
for symbol in ("MobileGL_SetAndroidWindowSwapHook", "MobileGL_SetAndroidSwapIntervalObserver"):
    if symbol not in exports:
        sys.exit(f"BambooMGL missing native swap export: {symbol}")
PYELF

install -Dm644 -t "$output/mobilegl-notices" \
    "$stage"/{LICENSE,COPYING,COPYING.LESSER,README.md,SOURCE.txt,REVISION}
install -m644 "$stage/libMobileGL.so" "$output/libMobileGL.so"
