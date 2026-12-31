#!/usr/bin/env bash
set -euo pipefail

here="$(cd -- "$(dirname -- "$0")" && pwd)"
root="$(cd -- "$here/../../.." && pwd)"
cache="$(mkdir -p -- "${1:?pass a Vulkan driver build directory}" && cd -- "$1" && pwd)"
source "$root/scripts/android/toolchain.sh"
ndk=$BAMBOO_ANDROID_NDK
# shellcheck source=scripts/android/sdl3/vulkan-driver.sh
source "$here/vulkan-driver.sh"
driver=${2:-panvk}
vulkan_driver_config "$driver"
source="$cache/libadrenotools"
commit=8fae8ce254dfc1344527e05301e43f37dea2df80

if [[ ! -d "$source/.git" ]]; then
    git init --quiet "$source"
    git -C "$source" fetch --depth 1 \
        --no-tags https://github.com/bylaws/libadrenotools.git "$commit"
    git -C "$source" checkout --quiet --detach FETCH_HEAD
fi
if [[ "$(git -C "$source" rev-parse HEAD)" != "$commit" ]]; then
    echo "Unexpected libadrenotools revision in $source" >&2
    exit 1
fi
git -C "$source" submodule update --init --recursive --depth 1

if [[ ${3:-} == --prepare-sources ]]; then
    exit 0
fi

archive="$cache/$archive_name"
bamboo_fetch_verified "$driver_url" "$driver_sha256" "$archive"

build="$cache/build"
cmake -S "$source" -B "$build" -G Ninja \
    -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-29 -DANDROID_STL=c++_static \
    -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=ON
cmake --build "$build" --target adrenotools main_hook --parallel "${BAMBOO_ANDROID_BUILD_JOBS:-4}"

package="$cache/package"
if [[ "$driver" != panvk ]]; then package+="-$driver"; fi
mkdir -p -- "$package"
install -m 644 "$build/libadrenotools.so" "$package/"
install -m 644 "$build/src/hook/"lib{main_hook,hook_impl}.so "$package/"
install -m 644 "$source/LICENSE" "$package/ADRENOTOOLS-LICENSE"
install -m 644 "$source/lib/linkernsbypass/LICENSE" "$package/LINKERNSBYPASS-LICENSE"
unpack_vulkan_driver "$driver" "$archive" "$package"

clang="$BAMBOO_ANDROID_NDK_BIN/aarch64-linux-android29-clang"
"$clang" -Wall -Wextra -O2 -shared -fPIC -I "$source/include" \
    "-DBAMBOO_VULKAN_DRIVER_LIBRARY=\"$driver_library\"" \
    "$root/android/game/sdl3/vulkan_loader.c" \
    "-Wl,--no-undefined,-soname,$driver_loader" -L "$package" -ladrenotools -llog -ldl \
    -o "$package/$driver_loader"
printf '%s\n' "$package"
