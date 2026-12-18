#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "$0")" && pwd)"
root="$(cd -- "$script_dir/../../.." && pwd)"
cache="$(mkdir -p -- "$1" && cd -- "$1" && pwd)"
ndk="$2"
glfw="$3"
vulkan="${4:-OFF}"
vulkan_game="${5:-OFF}"
version=3.4.14
archive="$cache/SDL-$version.tar.gz"
source="$cache/SDL-release-$version"
url="https://codeload.github.com/libsdl-org/SDL/tar.gz/refs/tags/release-$version"
digest=9d57b178fb297e121ef2605275937b7afaa7cd24d99ce1f95953e69e7a2535d6
verify() {
    printf '%s  %s\n' "$digest" "$1" | sha256sum --check --status
}
if ! verify "$archive" 2>/dev/null; then
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 180 "$url" -o "$archive.part"
    verify "$archive.part"
    mv -- "$archive.part" "$archive"
fi
if [[ ! -f "$source/LICENSE.txt" ]]; then
    tar -xf "$archive" -C "$cache"
fi
for sdl_patch in "$script_dir/native-activity.patch" \
    "$root/android/third_party/sdl3/native-activity-focus.patch" \
    "$root/android/third_party/sdl3/adpf-wait.patch"; do
    if ! patch -d "$source" -p1 --reverse \
        --forward --dry-run --batch < "$sdl_patch" >/dev/null 2>&1; then
        patch -d "$source" -p1 --forward --batch < "$sdl_patch"
    fi
done

# The probe unpacks GLFW into a fresh directory on every run. A stable
# include path keeps SDL's command line and debug information incremental.
mkdir -p "$cache/glfw/GLFW"
install -C -m 644 -t "$cache/glfw/GLFW" "$glfw"/GLFW/*.h
cmake -S "$script_dir" -B "$cache/build" -G Ninja \
    -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-29 -DCMAKE_BUILD_TYPE=Release \
    -DSDL_SOURCE="$source" -DGLFW_INCLUDE="$cache/glfw" \
    -DBAMBOO_SDL_DRIVER="$root/android/game/sdl3/video.c" -DBAMBOO_VULKAN_GAME="$vulkan_game" \
    -DSDL_STATIC=ON -DSDL_SHARED=OFF -DSDL_TEST_LIBRARY=OFF -DSDL_TESTS=OFF \
    -DSDL_AUDIO=OFF -DSDL_JOYSTICK=OFF -DSDL_HAPTIC=OFF -DSDL_SENSOR=OFF \
    -DSDL_CAMERA=OFF -DSDL_HIDAPI=OFF -DSDL_VULKAN="$vulkan" -DSDL_GPU=OFF -DSDL_RENDER=OFF \
    -DSDL_INSTALL=OFF
cmake --build "$cache/build" --target SDL3-static --parallel "${BAMBOO_ANDROID_BUILD_JOBS:-4}"
mkdir -p "$cache/include"
ln -sfn -- "$source/include/SDL3" "$cache/include/SDL3"
install -m 644 -t "$cache" "$cache/build/sdl/libSDL3.a" "$source/LICENSE.txt"
