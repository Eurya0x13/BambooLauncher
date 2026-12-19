#!/usr/bin/env bash
set -euo pipefail
here="$(cd -- "$(dirname -- "$0")" && pwd)"
root="$(cd -- "$here/../../.." && pwd)"
cache="$(mkdir -p -- "$1" && cd -- "$1" && pwd)"
ndk="$2"
native="$3"
version=1.24.3
archive="$cache/openal-soft-$version.tar.gz"
source="$cache/openal-soft-$version"
digest=7e1fecdeb45e7f78722b776c5cf30bd33934b961d7fd2a11e0494e064cc631ce
url="https://codeload.github.com/kcat/openal-soft/tar.gz/refs/tags/$version"

verify() {
    printf '%s  %s\n' "${2:-$digest}" "$1" | sha256sum --check --status
}

if ! verify "$archive" 2>/dev/null; then
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 180 "$url" -o "$archive.part"
    verify "$archive.part"
    mv -- "$archive.part" "$archive"
fi

patch_file="$root/android/third_party/openal/capture-permission.patch"
oboe_patch="$root/android/third_party/openal/oboe-playback.patch"
limiter_patch="$root/android/third_party/openal/limiter-idle-bypass.patch"
# Re-extract pristine sources when the patch changes, including incremental builds.
patch_hash="$(cat "$patch_file" "$oboe_patch" "$limiter_patch" | sha256sum | cut -d' ' -f1)"
if [[ ! -f "$source/.bamboo-patch" || "$(<"$source/.bamboo-patch")" != "$patch_hash" ]]; then
    tar -xf "$archive" -C "$cache"
    patch -d "$source" -p1 --forward --batch < "$patch_file"
    patch -d "$source" -p1 --forward --batch < "$oboe_patch"
    patch -d "$source" -p1 --forward --batch < "$limiter_patch"
    printf '%s\n' "$patch_hash" > "$source/.bamboo-patch"
fi
oboe_version=1.11.2
oboe_archive="$cache/oboe-$oboe_version.tar.gz"
oboe_source="$cache/oboe-$oboe_version"
oboe_url="https://codeload.github.com/google/oboe/tar.gz/refs/tags/$oboe_version"
oboe_digest=fcd94c23221770dd720c458c0f49794c4adbb94568ccdf5aaa05a3bcb1e46bf6
if ! verify "$oboe_archive" "$oboe_digest" 2>/dev/null; then
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 180 "$oboe_url" -o "$oboe_archive.part"
    verify "$oboe_archive.part" "$oboe_digest"
    mv -- "$oboe_archive.part" "$oboe_archive"
fi
if [[ ! -f "$oboe_source/LICENSE" ]]; then tar -xf "$oboe_archive" -C "$cache"; fi
build="$cache/build-oboe"
cmake -S "$here" -B "$build" -G Ninja \
    -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-29 -DANDROID_STL=c++_static \
    -DCMAKE_BUILD_TYPE=Release -DOPENAL_SOURCE="$source" -DALSOFT_REQUIRE_OPENSL=ON \
    -DBAMBOO_OBOE_TEST_OPENSL="${4:-OFF}" \
    -DALSOFT_BACKEND_OBOE=ON -DALSOFT_REQUIRE_OBOE=ON -DOBOE_SOURCE="$oboe_source" \
    -DBUILD_SHARED_LIBS=OFF -DALSOFT_EXAMPLES=OFF -DALSOFT_UTILS=OFF -DALSOFT_INSTALL=OFF
cmake --build "$build" --target OpenAL --parallel "${BAMBOO_ANDROID_BUILD_JOBS:-4}"
mkdir -p -- "$native/openal-notices"
"$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip" --strip-unneeded \
    -o "$native/libopenal.so" "$build/openal/libopenal.so"
install -m 644 -t "$native/openal-notices" "$source/COPYING" "$source/BSD-3Clause" \
    "$source/LICENSE-pffft" "$patch_file" \
    "$root/android/game/openal/"{microphone.c,output_defaults.cpp}
install -m 644 "$source/fmt-11.1.1/LICENSE" "$native/openal-notices/FMT-LICENSE"
install -m 644 "$oboe_source/LICENSE" "$native/openal-notices/OBOE-LICENSE"
install -m 644 -t "$native/openal-notices" "$oboe_patch" "$limiter_patch" \
    "$root/android/game/openal/oboe_playback.h"
printf '%s\n' "$url" "$oboe_url" > "$native/openal-notices/SOURCE.txt"
