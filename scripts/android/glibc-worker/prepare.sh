#!/usr/bin/env bash
set -euo pipefail

source_dir=$(cd -- "${1:?pass the glibc-worker checkout}" && pwd)
cache=$(cd -- "${2:?pass the game assets cache}" && pwd)
mkdir -p "${3:?pass the APK staging directory}"
stage=$(cd -- "$3" && pwd)
ndk=$(cd -- "${4:?pass the Android NDK directory}" && pwd)
scripts=$(cd -- "$(dirname -- "$0")" && pwd)
root=$(cd -- "$scripts/../../.." && pwd)
integration="$root/android/game/glibc-worker"
java="$root/android/java/dev/bamboo/game"
revision=$(python3 -c 'from pathlib import Path; import sys, tomllib; print(tomllib.loads(Path(sys.argv[1]).read_text())["sdk_revision"])' \
    "$integration/jvm-profile.toml")
if [[ $(git -C "$source_dir" rev-parse HEAD) != "$revision" ]] ||
   ! git -C "$source_dir" diff --quiet HEAD; then
    printf 'glibc-worker checkout must match the pinned SDK revision %s\n' "$revision" >&2
    exit 1
fi

sdk="$cache/glibc-worker-native-sdk"
host_build="$stage/glibc-worker-native-host"
mkdir -p "$host_build"
python3 "$scripts/verify-profile.py" "$cache/runtimes" --header "$host_build/bamboo-jvm-profiles.h"
projects=(core bionic-dlopen android-jni jvm-jni)
if [[ ! -f "$sdk/source-commit.txt" || $(< "$sdk/source-commit.txt") != "$revision" ||
      ! -f "$sdk/build-profile.txt" || $(< "$sdk/build-profile.txt") != unconfigured ]] ||
   ! (cd "$sdk" && sha256sum --check --status SHA256SUMS installed-SHA256SUMS); then
    ANDROID_NDK_HOME="$ndk" GW_ABI=arm64-v8a GW_RUNTIME_OUT="$sdk" GW_PACKAGE_LIBSTDCXX=0 \
        GW_JRE_ADAPTER_HEADER= \
        bash "$source_dir/scripts/build-runtime.sh" --module jvm-jni
    for project in "${projects[@]}"; do
        mkdir -p "$sdk/cmake/$project"
        cp -a "$source_dir/$project/build/arm64-v8a/install/." "$sdk/cmake/$project/"
    done
    (cd "$sdk" && find cmake -type f -print0 | sort -z | xargs -0 sha256sum > installed-SHA256SUMS)
    printf '%s\n' "$revision" > "$sdk/source-commit.txt"
    printf '%s\n' unconfigured > "$sdk/build-profile.txt"
fi
prefixes=$(printf '%s;' "${projects[@]/#/$sdk/cmake/}")

native="$stage/lib/arm64-v8a"
classes="$stage/glibc-worker-native-classes"
resources="$classes/bamboo-glibc"
mkdir -p "$native" "$resources" "$stage/glibc-licenses"
for library in guest_loader guest_service guest_libc guest_math guest_pthread guest_dl guest_rt guest_unwind; do
    install -m 644 "$sdk/lib$library.so" "$native/lib$library.so"
done
install -m 644 "$sdk/glibc-libs.tsv" "$resources/glibc-libs.tsv"
install -m 644 "$sdk/licenses/"* "$stage/glibc-licenses/"
install -m 644 "$source_dir/LICENSE" "$stage/glibc-licenses/glibc-worker-LICENSE"

lz4="$cache/lz4-java-1.8.0.jar"
lz4_sha=d74a3334fb35195009b338a951f918203d6bbca3d1d359033dc33edd1cadc9ef
if ! printf '%s  %s\n' "$lz4_sha" "$lz4" | sha256sum --check --status 2>/dev/null; then
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 90 \
        https://libraries.minecraft.net/org/lz4/lz4-java/1.8.0/lz4-java-1.8.0.jar -o "$lz4.part"
    printf '%s  %s\n' "$lz4_sha" "$lz4.part" | sha256sum --check --status
    mv -- "$lz4.part" "$lz4"
fi
image=libbamboo_guest_lz4.so
unzip -p "$lz4" net/jpountz/util/linux/aarch64/liblz4-java.so > "$native/$image"
image_hash=25f2e16f54b0232d281fc882ba88c3fb6a4d4ae80c9df35d3c3e19457be8b7cc
printf '%s  %s\n' "$image_hash" "$native/$image" | sha256sum --check --status
printf '%s\t%s\t%s\n' "$image_hash" "$(stat -c %s "$native/$image")" "$image" \
    > "$resources/guest-images.tsv"
install -m 644 "$root/android/third_party/glibc-worker/lz4-LICENSE.txt" "$stage/glibc-licenses/lz4-LICENSE.txt"
install -m 644 "$integration/jvm-profile.toml" "$resources/jvm-profile.toml"
printf '%s\n' "$revision" > "$resources/source-commit.txt"

cmake -S "$integration" -B "$host_build" \
    -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-29 -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_FIND_ROOT_PATH_MODE_PACKAGE=BOTH "-DCMAKE_PREFIX_PATH=${prefixes%;}"
cmake --build "$host_build"
install -m 755 "$host_build/libbamboo_glibc_host.so" "$native/"

javac --release 8 -cp "$sdk/glibc-bridge-helpers.jar:$lz4" -d "$classes" \
    "$java/GlibcWorker.java" "$java/GlibcWorkerProbe.java"
unzip -oq "$sdk/glibc-bridge-helpers.jar" 'dev/glibc/worker/*' -d "$classes"
unzip -oq "$lz4" 'net/jpountz/lz4/*.class' 'net/jpountz/util/*.class' \
    'net/jpountz/xxhash/*.class' net/jpountz/util/linux/aarch64/liblz4-java.so -d "$classes"
jar --create --file "$stage/glibc-worker-native.jar" -C "$classes" .
