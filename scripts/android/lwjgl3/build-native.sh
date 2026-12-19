#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "$0")" && pwd)"
cache="$(mkdir -p -- "$1" && cd -- "$1" && pwd -P)"
ndk="$2"
output="$(mkdir -p -- "$3" && cd -- "$3" && pwd -P)"
jobs="${BAMBOO_ANDROID_BUILD_JOBS:-4}"
toolchain="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
cc="$toolchain/aarch64-linux-android29-clang"
cd "$cache"
export GIT_CEILING_DIRECTORIES="$cache"

fetch_source() {
    local url="$1" archive="$2" digest="$3" directory="$4"
    if ! printf '%s  %s\n' "$digest" "$archive" | sha256sum --check --status 2>/dev/null; then
        curl -fsSL --retry 2 --connect-timeout 15 --max-time 180 "$url" -o "$archive.part"
        printf '%s  %s\n' "$digest" "$archive.part" | sha256sum --check --status
        mv -- "$archive.part" "$archive"
    fi
    if [[ ! -d "$directory" ]]; then
        local unpack
        unpack="$(mktemp -d "$cache/unpack.XXXXXX")"
        tar -xf "$archive" -C "$unpack" --strip-components=1
        mv -- "$unpack" "$directory"
    fi
}

fetch_source https://codeload.github.com/LWJGL/lwjgl3/tar.gz/refs/tags/3.4.3 lwjgl3-3.4.3.tar.gz \
    039b5c4b9ef1927d56f6e63909ef3cbfba130d9f0294af37440d831048d2e724 lwjgl3-3.4.3
fetch_source https://github.com/libffi/libffi/releases/download/v3.8.0/libffi-3.8.0.tar.gz \
    libffi-3.8.0.tar.gz \
    7da3e2d9a171eb0a038f592ecad3ff2bb2550f3496d87b3b29ad0cf4430c0db4 libffi-3.8.0
fetch_source https://download.savannah.gnu.org/releases/freetype/freetype-2.15.0.tar.xz \
    freetype-2.15.0.tar.xz \
    93cd47eb719c325107f2d3cf087d06299e944c3b48a40b55537302304dea1dd5 freetype-2.15.0
fetch_source https://github.com/jemalloc/jemalloc/releases/download/5.3.1/jemalloc-5.3.1.tar.bz2 \
    jemalloc-5.3.1.tar.bz2 \
    3826bc80232f22ed5c4662f3034f799ca316e819103bdc7bb99018a421706f92 jemalloc-5.3.1
fetch_source https://codeload.github.com/google/shaderc/tar.gz/refs/tags/v2026.3 \
    shaderc-2026.3.tar.gz \
    ee493ccf1b3038b4ef2fe024664c5eb2dc4bcc1f6b05b33e3909de0e19c81024 shaderc-2026.3
# Matches Shaderc's DEPS file. Its test dependencies are unnecessary for the Android package.
khronos_url=https://codeload.github.com/KhronosGroup
fetch_source "$khronos_url/glslang/tar.gz/168d452a4f460d24b588fed08477a81c44ee27a1" glslang.tar.gz \
    c167b2474af06cbab93abae8249efaf88fb79a09f30488e2a24d399e4258ce7a \
    shaderc-2026.3/third_party/glslang
fetch_source "$khronos_url/SPIRV-Headers/tar.gz/29981f65241605e08b0ede4cfeb999fe3b723c6a" \
    spirv-headers.tar.gz \
    232899f1ad4104fb5bc377b94596c7621575eee62ad9a9e8f929b63a7dd8a7ad \
    shaderc-2026.3/third_party/spirv-headers
fetch_source "$khronos_url/SPIRV-Tools/tar.gz/b707790a898e44038547df54580022fc1cf89c3d" \
    spirv-tools.tar.gz \
    05d8af89737bde57571c48dbd36714c9f520a69623e14de72c3be6b600e277d6 \
    shaderc-2026.3/third_party/spirv-tools
spvc=SPIRV-Cross-6c09849fe88c48eaed08413aa022aaa136a3a057
fetch_source "https://codeload.github.com/KhronosGroup/SPIRV-Cross/tar.gz/${spvc#SPIRV-Cross-}" \
    spirv-cross.tar.gz \
    b81b9956289950570953738e666a031ca32ff64e4fc925eba89f227c42109518 "$spvc"

mkdir -p libffi-build
if [[ ! -f libffi-build/Makefile ]]; then
    (
        cd libffi-build
        CC="$cc" AR="$toolchain/llvm-ar" RANLIB="$toolchain/llvm-ranlib" \
            ../libffi-3.8.0/configure --host=aarch64-linux-android \
            --disable-shared --enable-static --with-pic --disable-docs
    )
fi
make -C libffi-build -j"$jobs"

# Only expose je_* to LWJGL. Global C++ delete can intercept allocations from Shaderc.
mkdir -p jemalloc-c-build
if [[ ! -f jemalloc-c-build/Makefile ]]; then
    (
        cd jemalloc-c-build
        CC="$cc" CXX="$cc++" AR="$toolchain/llvm-ar" RANLIB="$toolchain/llvm-ranlib" \
            ../jemalloc-5.3.1/configure --host=aarch64-linux-android --disable-static \
            --disable-cxx --disable-initial-exec-tls --with-jemalloc-prefix=je_
    )
fi
make -C jemalloc-c-build -j"$jobs"

configure() {
    local source="$1" build="$2"
    shift 2
    cmake -S "$source" -B "$build" -G Ninja \
        -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
        -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-29 -DANDROID_STL=c++_shared \
        -DCMAKE_BUILD_TYPE=Release "$@"
}

configure "$script_dir" lwjgl-build -DLWJGL_SOURCE="$cache/lwjgl3-3.4.3" \
    -DLIBFFI_BUILD="$cache/libffi-build"
cmake --build lwjgl-build --parallel "$jobs"
configure freetype-2.15.0 freetype-build -DBUILD_SHARED_LIBS=ON \
    -DFT_DISABLE_BROTLI=ON -DFT_DISABLE_HARFBUZZ=ON \
    -DFT_DISABLE_PNG=ON -DFT_DISABLE_BZIP2=ON -DFT_DISABLE_ZLIB=ON
cmake --build freetype-build --parallel "$jobs"
# LWJGL's SPV.Functions resolves the full C API when a client first validates
# a shader (26.4). Pull those symbols from the static archive even when
# Shaderc has no direct references to their object files.
spv_binding=lwjgl3-3.4.3/modules/lwjgl/shaderc/src/generated/java/org/lwjgl/util/shaderc/SPV.java
spv_symbols=$(sed -n 's/.*apiGetFunctionAddress(SHADERC, "\(spv[A-Za-z0-9_]*\)").*/\1/p' \
    "$spv_binding" | LC_ALL=C sort -u)
[[ -n "$spv_symbols" ]] || { echo "No SPIRV-Tools entry points in $spv_binding" >&2; exit 1; }
spv_flags=$(printf '%s\n' "$spv_symbols" | sed 's/^/-Wl,--undefined=/' | paste -sd ' ' -)
configure shaderc-2026.3 shaderc-build -DSHADERC_SKIP_TESTS=ON -DSHADERC_SKIP_EXAMPLES=ON \
    -DCMAKE_SHARED_LINKER_FLAGS="$spv_flags" \
    -DSHADERC_SKIP_COPYRIGHT_CHECK=ON -DSHADERC_ENABLE_WGSL_OUTPUT=OFF \
    -DSPIRV_SKIP_TESTS=ON -DSPIRV_SKIP_EXECUTABLES=ON
cmake --build shaderc-build --target shaderc_shared --parallel "$jobs"
# SPIRV-Cross embeds CMake's configure time in gitversion.h. Use the
# pinned archive's source timestamp so no-op builds keep the same header.
SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(stat -c %Y "$spvc/CMakeLists.txt")}" \
configure "$spvc" spvc-build -DSPIRV_CROSS_SHARED=ON -DSPIRV_CROSS_STATIC=OFF \
    -DSPIRV_CROSS_CLI=OFF -DSPIRV_CROSS_ENABLE_TESTS=OFF
cmake --build spvc-build --target spirv-cross-c-shared --parallel "$jobs"

for module in lwjgl lwjgl_opengl lwjgl_vma; do
    "$toolchain/llvm-strip" --strip-unneeded -o "$output/lib$module.so" "lwjgl-build/lib$module.so"
done
"$toolchain/llvm-strip" --strip-unneeded -o "$output/libfreetype.so" freetype-build/libfreetype.so
"$toolchain/llvm-strip" --strip-unneeded \
    -o "$output/libjemalloc.so" jemalloc-c-build/lib/libjemalloc.so.2
symbols=$("$toolchain/llvm-nm" -D --defined-only "$output/libjemalloc.so")
if grep -Eq ' _Z(nw|na|dl|da)' <<<"$symbols" || ! grep -Eq ' je_malloc$' <<<"$symbols"; then
    echo "Expected private je_malloc without global C++ allocation operators" >&2
    exit 1
fi
"$toolchain/llvm-strip" --strip-unneeded \
    -o "$output/libshaderc.so" shaderc-build/libshaderc/libshaderc_shared.so
exports=$("$toolchain/llvm-nm" -D --defined-only "$output/libshaderc.so" \
    | awk '{print $NF}' | LC_ALL=C sort -u)
missing=$(LC_ALL=C comm -23 <(printf '%s\n' "$spv_symbols") <(printf '%s\n' "$exports"))
if [[ -n "$missing" ]]; then
    printf 'Missing LWJGL SPIRV-Tools exports:\n%s\n' "$missing" >&2
    exit 1
fi
"$toolchain/llvm-strip" --strip-unneeded \
    -o "$output/libspirv-cross.so" spvc-build/libspirv-cross-c-shared.so

notices="$output/lwjgl3-notices"
mkdir -p "$notices"
install -m 644 lwjgl3-3.4.3/LICENSE.md "$notices/LWJGL.md"
install -m 644 libffi-3.8.0/LICENSE "$notices/libffi.txt"
install -m 644 freetype-2.15.0/docs/FTL.TXT "$notices/FreeType.txt"
install -m 644 jemalloc-5.3.1/COPYING "$notices/jemalloc.txt"
install -m 644 shaderc-2026.3/LICENSE "$notices/Shaderc.txt"
install -m 644 shaderc-2026.3/third_party/glslang/LICENSE.txt "$notices/glslang.txt"
install -m 644 shaderc-2026.3/third_party/spirv-headers/LICENSE "$notices/SPIRV-Headers.txt"
install -m 644 shaderc-2026.3/third_party/spirv-tools/LICENSE "$notices/SPIRV-Tools.txt"
install -m 644 "$spvc/LICENSE" "$notices/SPIRV-Cross.txt"
