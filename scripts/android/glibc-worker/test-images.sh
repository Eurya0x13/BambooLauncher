#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "$0")/../../.." && pwd)
sdk=${1:-${BAMBOO_ANDROID_JNI_SDK:?pass a borrowed SDK directory}}
helpers="$sdk/glibc-bridge-helpers.jar"
sources=("$root/android/java/dev/bamboo/game/GuestModImages.java")
if [[ $sdk == --packaged ]]; then
    helpers=${2:?pass the glibc-worker-native.jar extracted from the APK}
    sources=()
fi
test -f "$helpers" || { echo "Missing guest helpers: $helpers" >&2; exit 1; }
mkdir -p "$root/target"
stage=$(mktemp -d "$root/target/guest-mod-images.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
javac --release 8 -cp "$helpers" -d "$stage" \
    "${sources[@]}" \
    "$root/test/android/java/GuestModImagesTest.java"
java -cp "$stage:$helpers" dev.bamboo.game.GuestModImagesTest "$stage"

# Optional integration mode uses the staged helper and actual inputs, never a mock SDK.
if [[ $# == 3 ]]; then
    export BAMBOO_ANDROID_JNI_SDK="$(cd "$sdk" && pwd)"
    export BAMBOO_GUEST_HELPER="$(realpath "$2")"
    export BAMBOO_TEST_VOICE_JAR="$(realpath "$3")"
    export BAMBOO_GUEST_TEST_DIR="$stage/private"
    export BAMBOO_DEBIAN_FIXTURES="$root/target/debian-arm64"
    export TMPDIR="$stage" CARGO_TARGET_DIR="$root/target"
    export BAMBOO_CODEC_FIXTURES="$root/target/android-validation/game-assets"
    bash "$root/scripts/android/glibc-worker/test-codecs.sh" "$BAMBOO_CODEC_FIXTURES"
    cd "$root"
    cargo build-platform prepare
    cargo test --profile fast -p bamboo-launch --lib minecraft::launch::guest -- --include-ignored
fi
