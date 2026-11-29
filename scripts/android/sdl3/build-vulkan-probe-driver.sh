#!/usr/bin/env bash
set -euo pipefail

here="$(cd -- "$(dirname -- "$0")" && pwd)"
root="$(cd -- "$here/../../.." && pwd)"
cache="$(mkdir -p -- "${1:?pass a Vulkan driver build directory}" && cd -- "$1" && pwd)"
sdk="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Android/Sdk}}"
ndk="${ANDROID_NDK_HOME:-$sdk/ndk/30.0.16138531}"
source="$cache/libadrenotools"
commit=8fae8ce254dfc1344527e05301e43f37dea2df80

if [[ ! -d "$source/.git" ]]; then
    git init --quiet "$source"
    git -C "$source" fetch --depth 1 --no-tags https://github.com/bylaws/libadrenotools.git "$commit"
    git -C "$source" checkout --quiet --detach FETCH_HEAD
fi
if [[ "$(git -C "$source" rev-parse HEAD)" != "$commit" ]]; then
    echo "Unexpected libadrenotools revision in $source" >&2
    exit 1
fi
git -C "$source" submodule update --init --recursive --depth 1

archive="$cache/jmvk.zip"
digest=7e97db4d79d81ec9461d1e0676b62a865561cb56e21c151693aa25ffbe749f1c
if ! printf '%s  %s\n' "$digest" "$archive" | sha256sum --check --status 2>/dev/null; then
    url=https://github.com/JimVulkan/mali-panvk/releases/download/v1.6.0/mali-panvk-27.0.0-devel-r10.zip
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 120 "$url" -o "$archive.part"
    printf '%s  %s\n' "$digest" "$archive.part" | sha256sum --check --status
    mv -- "$archive.part" "$archive"
fi

build="$cache/build"
cmake -S "$source" -B "$build" -G Ninja \
    -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-29 -DANDROID_STL=c++_static \
    -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=ON
cmake --build "$build" --target adrenotools main_hook --parallel "${BAMBOO_ANDROID_BUILD_JOBS:-4}"

package="$cache/package"
mkdir -p -- "$package"
install -m 644 "$build/libadrenotools.so" "$package/"
install -m 644 "$build/src/hook/"lib{main_hook,hook_impl}.so "$package/"
install -m 644 "$source/LICENSE" "$package/ADRENOTOOLS-LICENSE"
install -m 644 "$source/lib/linkernsbypass/LICENSE" "$package/LINKERNSBYPASS-LICENSE"
unzip -p "$archive" libvulkan_panfrost.so > "$package/libvulkan_panfrost.so"
unzip -p "$archive" NOTICE.txt > "$package/PANVK-NOTICE"

clang="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android29-clang"
"$clang" -Wall -Wextra -O2 -shared -fPIC -I "$source/include" \
    "$root/test/android/native/c/sdl3_vulkan_probe_loader.c" \
    -Wl,--no-undefined,-soname,libbamboo_vulkan_probe_loader.so -L "$package" -ladrenotools -llog -ldl \
    -o "$package/libbamboo_vulkan_probe_loader.so"
printf '%s\n' "$package"
