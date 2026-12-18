#!/usr/bin/env bash
set -euo pipefail

here="$(cd -- "$(dirname -- "$0")" && pwd)"
cache="${1:?pass the MobileGL cache directory}"
ndk="${2:?pass the Android NDK directory}"
output="${3:?pass the APK native library directory}"
mkdir -p "$cache" "$output"
exec {lock}>"$cache/mobilegl.lock"
flock "$lock"
rm -f "$output/libMobileGLServer.so"
case "${BAMBOO_ANDROID_FRAME_TIMELINE:-0}" in
    0) exec bash "$here/prepare-release.sh" "$cache" "$ndk" "$output" ;;
    1) ;; # Only the timeline probe requires the instrumented source build.
    *) echo "BAMBOO_ANDROID_FRAME_TIMELINE must be 0 or 1" >&2; exit 2 ;;
esac

source="$(bash "$here/checkout-mobilegl.sh" "$cache")"
commit="$(git -C "$source" rev-parse HEAD)"
build="$cache/build-${commit:0:12}-arm64-api29-gles-monolith"

export GIT_LFS_SKIP_SMUDGE=1
spirv_headers="$source/3rdparty/glslang/External/spirv-tools/external"
if [[ ! -f "$spirv_headers/spirv-headers/CMakeLists.txt" ]]; then
    (cd "$source" && bash scripts/ci/checkout_submodules.sh library)
    (cd "$source/3rdparty/glslang" && python3 update_glslang_sources.py)
fi

bash "$here/prepare-mobilegl.sh" "$source" 1 "$output/mobilegl-notices"

# SPIRV-Cross embeds CMake's timestamp in the renderer binary.
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git -C "$source" show -s --format=%ct "$commit")}"
export TZ=UTC
cmake -S "$source" -B "$build" -G Ninja \
    -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-29 -DANDROID_STL=c++_static \
    -DMOBILEGL_BACKEND=GLES \
    -DCMAKE_BUILD_TYPE=Release -DMOBILEGL_BUILD_TEST=OFF -DMOBILEGL_BUILD_BENCHMARK=OFF \
    -DMOBILEGL_ENABLE_LTO=ON -DCMAKE_SHARED_LINKER_FLAGS=-Wl,--thinlto-jobs=4
cmake --build "$build" --parallel 6 --target MobileGL

install -m 644 "$build/libMobileGL.so" "$output/libMobileGL.so"
"$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip" \
    --strip-unneeded "$output/libMobileGL.so"

notices="$output/mobilegl-notices"
mkdir -p "$notices"
for notice in LICENSE COPYING COPYING.LESSER README.md; do
    git -C "$source" show "$commit:$notice" > "$notices/$notice"
done
repository="$(git -C "$source" remote get-url origin)"
printf '%s\n' "${repository%.git}/commit/$commit" > "$notices/SOURCE.txt"
printf '%s\n' "$commit" > "$notices/REVISION"
