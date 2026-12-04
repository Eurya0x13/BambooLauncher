#!/usr/bin/env bash
set -euo pipefail

# Build a test APK against the exact binaries that passed the worker regression.
worker=$(realpath "${1:?glibc-worker checkout}")
verified=$(realpath "${2:?tested embeddedload.apk}")
store=$(realpath "${3:?launcher validation keystore}")
mkdir -p "${4:?output directory}"
out=$(realpath "$4")
here=$(cd "$(dirname "$0")" && pwd)
sdk=${ANDROID_HOME:?Android SDK}
tools="$sdk/build-tools/36.0.0"
platform="$sdk/platforms/android-36/android.jar"
research="$worker/core/tests/same-thread/host-tp-arm64/research"
work=$(mktemp -d "$out/stage.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir "$work/classes" "$work/dex"
javac --release 8 -cp "$platform" -d "$work/classes" "$here/BambooRecovery.java" \
    "$research/dual-vm/RuntimeFiles.java" "$research/snappy/embedded/Runner.java"
jar cf "$work/test.jar" -C "$work/classes" .
"$tools/d8" --lib "$platform" --min-api 29 --output "$work/dex" "$work/test.jar"
"$tools/aapt2" link -I "$platform" --manifest "$here/AndroidManifest.xml" -o "$work/base.apk"
python3 - "$verified" "$work/base.apk" "$work/dex/classes.dex" <<'PY'
import sys
from zipfile import ZipFile, ZIP_DEFLATED
with ZipFile(sys.argv[1]) as source, ZipFile(sys.argv[2], "a", ZIP_DEFLATED) as dest:
    dest.write(sys.argv[3], "classes.dex")
    for name in source.namelist():
        if name.startswith(("assets/", "lib/arm64-v8a/")):
            dest.writestr(name, source.read(name))
PY
"$tools/zipalign" -f -P 16 4 "$work/base.apk" "$work/aligned.apk"
"$tools/apksigner" sign --ks "$store" --ks-pass env:BAMBOO_VALIDATION_STOREPASS \
    --out "$out/bamboo-recovery.apk" "$work/aligned.apk"
"$tools/apksigner" verify "$out/bamboo-recovery.apk"
