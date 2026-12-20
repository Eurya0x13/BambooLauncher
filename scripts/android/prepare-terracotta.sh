#!/usr/bin/env bash
set -euo pipefail

cache=$(realpath -m "${1:?asset directory}/terracotta")
dest=$(realpath -m "${2:?native library directory}/libterracotta.so")
ndk=${3:?Android NDK directory}
inputs=$(cd "$(dirname "$0")/../../android/third_party/terracotta" && pwd)
invite="$inputs/../../../crates/multiplayer/src/multiplayer/terracotta/invite.rs"
toolchain=nightly-2026-02-08
target=aarch64-linux-android
mkdir -p "$cache" "$(dirname "$dest")"
exec 9>"$cache/build.lock"
flock 9

# Include the NDK and the complete locked recipe in the native binary cache key.
key=$(cat "$0" "$inputs/android-no-tun.patch" "$inputs/room-invite.patch" \
    "$invite" "$inputs/Cargo.lock" "$ndk/source.properties" | sha256sum | cut -d' ' -f1)
library="$cache/libterracotta-$key.so"
if [[ -s "$library" ]] && (cd "$cache" && sha256sum \
    --check --status "$(basename "$library").sha256" 2>/dev/null); then
    install -m 644 "$library" "$dest"
    exit 0
fi

work=$(mktemp -d "$cache/build.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
fetch() {
    local url=$1 file=$2 digest=$3
    if ! printf '%s  %s\n' "$digest" "$cache/$file" | sha256sum --check --status 2>/dev/null; then
        curl -fLsS --retry 2 --connect-timeout 15 --max-time 240 "$url" -o "$work/download"
        printf '%s  %s\n' "$digest" "$work/download" | sha256sum --check --status
        mv "$work/download" "$cache/$file"
    fi
}
codeload_url=https://codeload.github.com/burningtnt
fetch "$codeload_url/Terracotta/tar.gz/70d542156377b316659b4ec2ac62341a43ddc4b2" \
    terracotta-source.tar.gz e56b23247a98f007d4b5244e72ca4aca86ee7f427d4c632a0a8b7ebdc45592a2
fetch "$codeload_url/EasyTier/tar.gz/66c82d0a99ae6733463e37eaa3b8c91f584c4689" \
    easytier-android.tar.gz 9143e0140987f684050c97955326b631713cda53bbd4908d99d53f6ff6f82545
protobuf_url=https://github.com/protocolbuffers/protobuf/releases/download
fetch "$protobuf_url/v31.1/protoc-31.1-linux-x86_64.zip" \
    protoc.zip 96553041f1a91ea0efee963cb16f462f5985b4d65365f3907414c360044d8065

mkdir "$work/room" "$work/et-android"
tar -xzf "$cache/terracotta-source.tar.gz" -C "$work/room" --strip-components=1
tar -xzf "$cache/easytier-android.tar.gz" -C "$work/et-android" --strip-components=1
unzip -q "$cache/protoc.zip" -d "$work/protobuf"
(cd "$work/room" && patch -p1 < "$inputs/android-no-tun.patch" \
    && patch -p1 < "$inputs/room-invite.patch")
install -m 644 "$invite" "$work/room/src/bamboo_invite.rs"
install -m 644 "$inputs/Cargo.lock" "$work/room/Cargo.lock"

if ! rustup run "$toolchain" rustc -V >/dev/null 2>&1; then
    rustup toolchain install "$toolchain" --profile minimal
fi
rustup target add "$target" --toolchain "$toolchain"
bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
export PATH="$bin:$PATH" ANDROID_NDK_ROOT="$ndk"
export PROTOC="$work/protobuf/bin/protoc" PROTOC_INCLUDE="$work/protobuf/include"
export CC_aarch64_linux_android="$bin/aarch64-linux-android29-clang"
export CXX_aarch64_linux_android="$bin/aarch64-linux-android29-clang++"
export BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android="--target=aarch64-linux-android29"
BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android+=" --sysroot=$bin/../sysroot"
export AR_aarch64_linux_android="$bin/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}" TERRACOTTA_VERSION=0.4.2
(cd "$work/room" && cargo +"$toolchain" build --locked --release --lib --target "$target")
install -m 644 "$CARGO_TARGET_DIR/$target/release/libterracotta.so" "$library"
(cd "$cache" && sha256sum "$(basename "$library")" >"$(basename "$library").sha256")
install -m 644 "$library" "$dest"
