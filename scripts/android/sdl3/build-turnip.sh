#!/usr/bin/env bash
# Called by build-vulkan-probe-driver.sh after verifying the Mesa source archive.
set -euo pipefail

archive=$1
ndk=$2
package=$3
work="${archive%.tar.xz}"
src="$work/source"
build="$work/build"
bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
if [[ ! -f "$src/.extracted" ]]; then
    mkdir -p "$src"
    tar -xJf "$archive" -C "$src" --strip-components=1
    touch "$src/.extracted"
fi

# Build an app-private KGSL HAL. Keep NDK imports compatible with Android 10.
# Mesa's platform setting controls the KHR extension list: synchronization2
# requires 31, dynamic_rendering 33 and Zink requires maintenance5 (35).
cat > "$work/android.ini.new" <<INI
[binaries]
c = '$bin/aarch64-linux-android29-clang'
cpp = '$bin/aarch64-linux-android29-clang++'
ar = '$bin/llvm-ar'
strip = '$bin/llvm-strip'
pkg-config = ['env', 'PKG_CONFIG_LIBDIR=/nonexistent', 'pkg-config']

[built-in options]
c_link_args = ['-static-libstdc++']
cpp_link_args = ['-static-libstdc++']

[host_machine]
system = 'android'
cpu_family = 'aarch64'
cpu = 'armv8'
endian = 'little'
INI
install -C -m 644 "$work/android.ini.new" "$work/android.ini"
rm "$work/android.ini.new"

source "$(dirname -- "$0")/mesa-setup.sh"
mesa_setup \
    -Dbuildtype=release -Dplatforms=android -Dplatform-sdk-version=35 \
    -Dandroid-stub=true -Dandroid-libbacktrace=disabled \
    -Dgallium-drivers= -Dvulkan-drivers=freedreno -Dfreedreno-kmds=kgsl \
    -Dllvm=disabled -Dzstd=disabled -Dgles1=disabled -Dgles2=disabled \
    -Dopengl=false -Degl=disabled -Dglx=disabled -Dgbm=disabled
target=src/freedreno/vulkan/libvulkan_freedreno.so
ninja -C "$build" -j "${BAMBOO_ANDROID_BUILD_JOBS:-4}" "$target"
"$bin/llvm-strip" --strip-unneeded -o "$package/libvulkan_turnip.so" "$build/$target"
{
    cat "$src/docs/license.rst"
    printf '\nTurnip and Freedreno contributors\n'
    grep -hriE '^[ /*]*copyright .*([12][0-9]{3})' \
        --include='*.cc' --include='*.c' --include='*.h' \
        "$src/src/freedreno" "$src/src/vulkan/runtime" | sed -E 's|^[ /*]+||' | LC_ALL=C sort -u
    cat "$src/licenses/MIT" "$src/licenses/Apache-2.0"
} > "$package/TURNIP-NOTICE"
