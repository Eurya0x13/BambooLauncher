#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "$0")" && pwd)"
archive="${1:?pass the JNA 3.4.0 source archive}"
ndk="${2:?pass the Android NDK directory}"
ffi="${3:?pass the Android libffi build directory}"
native="${4:?pass the native output directory}"
toolchain="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
library=libbamboo_jnidispatch_3_4.so
patch_file="$script_dir/../../../android/third_party/jna/javac-jni-headers-3.4.0.patch"
source "$script_dir/../lwjgl2/cache.sh"
inputs=$(sha256sum "$archive" "$patch_file" "$ndk/source.properties" \
    "$ffi/include/"*.h "$ffi/.libs/libffi.a")
if lwjgl_cache_lookup "$(dirname "$archive")/cache" jna-3.4.0 "$inputs" "$ndk"; then
    install -m 644 "$entry/$library" "$native/"
    install -D -m 644 "$entry/LICENSE-3.4.0" "$native/jna-notices/LICENSE-3.4.0"
    exit 0
fi

work="$(mktemp -d "$native/jna-build.XXXXXX")"
trap 'rm -rf -- "$work"' EXIT

# Keep the original JNI implementation. The 3.4.0 libffi predates AArch64.
tar -xf "$archive" -C "$work" --strip-components=1 --wildcards \
    'jna-3.4.0/src/com/sun/jna/*' 'jna-3.4.0/LICENSE' \
    'jna-3.4.0/native/dispatch.c' 'jna-3.4.0/native/dispatch.h' \
    'jna-3.4.0/native/callback.c' 'jna-3.4.0/native/protect.h'
# javac -h needs the native constants marked in classes without native methods.
patch -d "$work" -p1 --batch --fuzz=0 \
    < "$patch_file"
mapfile -d '' sources < <(find "$work/src" -type f -name '*.java' -print0)
javac --release 8 -h "$work/headers" -d "$work/classes" "${sources[@]}"

# Version and API checksum from the upstream native Makefile.
"$toolchain/aarch64-linux-android29-clang" -shared -O2 -fPIC \
    -DNO_JAWT -D_REENTRANT '-DJNA_JNI_VERSION="3.4.0"' \
    '-DCHECKSUM="4c69bcf40b30785215211b5a5dad211e"' \
    -I"$work/headers" -I"$ffi/include" \
    "$work/native/dispatch.c" "$work/native/callback.c" "$ffi/.libs/libffi.a" \
    -Wl,-soname,"$library",--exclude-libs,ALL,--no-undefined -ldl -o "$work/$library"
"$toolchain/llvm-strip" --strip-unneeded -o "$native/$library" "$work/$library"
install -D -m 644 "$work/LICENSE" "$native/jna-notices/LICENSE-3.4.0"
lwjgl_cache_store "$native/$library" "$native/jna-notices/LICENSE-3.4.0"
