#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
# shellcheck source=scripts/android/toolchain.sh
source "$here/../toolchain.sh"
project="$here/../../../android/third_party/zink/kopper"
cache=${1:?pass a Kopper cache directory}
ndk=${2:?pass the Android NDK directory}
dest=${3:?pass the native output directory}
bin="$ndk/toolchains/llvm/prebuilt/$BAMBOO_ANDROID_HOST_TAG/bin"
url=https://github.com/LXK-98/zalith-voxy/releases/download/prebuilt-libs
url+=/kopper-zink-arm64-v8a.tar.gz
digest=039574196b7c2c6ffa2b8accbe540b11358c0f12c84155a30f0c2ebe4402a65f

# Local validation only. The upstream notice does not cover all bundled dependencies.
archive=${BAMBOO_KOPPER_ARCHIVE:-}
if [[ ! -f "$archive" ]]; then
    printf 'Set BAMBOO_KOPPER_ARCHIVE to a local copy of %s for validation.\n' "$url" >&2
    exit 1
fi

mkdir -p -- "$cache"
work=$(mktemp -d "$cache/kopper.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
export TMPDIR="$work"
cp -- "$archive" "$work/kopper.tar.gz"
if ! bamboo_verify_sha256 "$digest" "$work/kopper.tar.gz"; then
    printf 'Kopper archive SHA-256 mismatch: %s\n' "$archive" >&2
    exit 1
fi

# Keep both original SONAMEs and the relative RUNPATH. Skip the upstream 4 KiB shims.
for lib in libEGL_mesa.so libgallium_dri.so; do
    tar -xOzf "$work/kopper.tar.gz" "./$lib" > "$work/$lib"
done

for name in cutils hardware; do
    "$bin/aarch64-linux-android29-clang" -std=c11 -Wall -Wextra -Werror -O2 -fPIC -shared \
        "-Wl,--no-undefined,-soname,lib$name.so,-z,max-page-size=16384" \
        "$project/$name.c" -o "$work/lib$name.so"
done

"$bin/aarch64-linux-android29-clang" -std=c11 -Wall -Wextra -Werror -O2 -fPIC -shared \
    -Wl,--no-undefined,-soname,libEGL_bamboo_zink.so,-z,max-page-size=16384,-rpath,\$ORIGIN \
    "$project/egl.c" "$project/loader.c" -L"$work" -Wl,--no-as-needed -lEGL_mesa -ldl \
    -o "$work/libEGL_bamboo_zink.so"

for lib in "$work"/*.so; do
    if ! "$bin/llvm-readelf" -lW "$lib" | awk '
        $1 == "LOAD" { count++ }
        $1 == "LOAD" && $NF != "0x4000" { bad = 1 }
        END { exit (!count || bad) }
    '; then
        printf 'Expected 16 KiB LOAD alignment: %s\n' "$lib" >&2
        exit 1
    fi
done

{
    printf 'Mesa Kopper Zink 25.0.7 (Android arm64-v8a), local validation only.\n'
    printf 'Source package: %s\nSHA-256: %s\n' "$url" "$digest"
    printf 'Mesa fork: https://gitlab.freedesktop.org/Swung0x48/mesa/-/tree/25.0-kopper-android\n'
    printf 'Patch: https://github.com/LXK-98/zalith-voxy/blob/v0.1.0/patches/%s\n' \
        mesa-fork-25.0-my-patches.diff
    printf 'Included unchanged: libEGL_mesa.so and libgallium_dri.so\n'
    printf 'Patch copyright (c) 2026 zalith-voxy contributors (MIT)\n\n'
    tar -xOzf "$work/kopper.tar.gz" ./LICENSE-Mesa.txt
} > "$work/ZINK-NOTICE"

mkdir -p -- "$dest/vulkan-notices"
install -C -m 644 "$work"/*.so "$dest/"
install -C -m 644 "$work/ZINK-NOTICE" "$dest/vulkan-notices/"
