#!/usr/bin/env bash
# Use the verified Mesa archive and NDK cross file prepared for Turnip.
set -euo pipefail
here="$(cd -- "$(dirname -- "$0")" && pwd)"
project="$here/../../../android/third_party/zink"
work="$1"
ndk="$2"
dest="$3"
src="$work/zink-source"
build="$work/zink-build"
bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
# Keep upstream Turnip pristine. Reapply changes to fresh sources when the
# adapter changes, without touching unrelated sources in an incremental build.
if [[ ! -f "$src/.extracted" ]]; then
    mkdir -p "$src"
    cp -a "$work/source/." "$src/"
fi
if ! cmp -s "$project/android-wsi.patch" "$src/.bamboo-wsi"; then
    while read -r file; do
        cp "$work/source/$file" "$src/$file"
    done < <(sed -n 's|^--- a/||p' "$project/android-wsi.patch")
    patch -d "$src" --batch --fuzz=0 -p1 < "$project/android-wsi.patch"
    cp "$project/android-wsi.patch" "$src/.bamboo-wsi"
fi
install -C -m 644 "$project/platform_bamboo.c" "$src/src/egl/drivers/dri2/"
install -C -m 644 "$project/bamboo_wsi.h" "$src/src/gallium/drivers/zink/"
# Exercise the presentation decision on the host with the same Vulkan headers.
"${CC_FOR_BUILD:-cc}" -std=c11 -Wall -Wextra -Werror -I "$src/include" -I "$project" \
    "$here/../../../test/android/native/c/zink_wsi_test.c" -o "$work/zink_wsi_test"
"$work/zink_wsi_test"
# Selecting KGSL here enables Mesa's fd-less DRI configuration. Ninja builds
# only the EGL and Gallium targets. Both GPU families use this same binary.
meson setup --reconfigure "$build" "$src" --cross-file "$work/android.ini" --wrap-mode=nofallback \
    -Dbuildtype=release -Dplatforms=android -Dplatform-sdk-version=33 \
    -Dandroid-stub=true -Dandroid-libbacktrace=disabled \
    -Dgallium-drivers=zink -Dvulkan-drivers=freedreno -Dfreedreno-kmds=kgsl \
    -Dllvm=disabled -Dzstd=disabled -Dgles1=disabled -Dgles2=disabled \
    -Dopengl=true -Degl=enabled -Dglx=disabled -Dgbm=disabled -Degl-lib-suffix=_bamboo_zink
ninja -C "$build" -j "${BAMBOO_ANDROID_BUILD_JOBS:-4}" src/egl/libEGL_bamboo_zink.so
for lib in src/egl/libEGL_bamboo_zink.so src/gallium/targets/dri/libgallium_dri.so; do
    "$bin/llvm-strip" --strip-unneeded -o "$dest/${lib##*/}" "$build/$lib"
done
mkdir -p "$dest/vulkan-notices"
{
    printf 'Mesa Zink and EGL, %s (Bamboo Android WSI adapter)\n' "${work##*/}"
    cat "$src/docs/license.rst" "$src/licenses/MIT" "$src/licenses/Apache-2.0"
    grep -hriE '^[ /*]*copyright .*([12][0-9]{3})' --include='*.cc' --include='*.c' --include='*.h' \
        "$src/src/gallium" "$src/src/mesa" "$src/src/egl" "$src/src/compiler" "$src/src/util" \
        | sed -E 's|^[ /*]+||' | LC_ALL=C sort -u
} > "$dest/vulkan-notices/ZINK-NOTICE"
