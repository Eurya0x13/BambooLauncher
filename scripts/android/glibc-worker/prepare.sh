#!/usr/bin/env bash
set -euo pipefail

source_dir=$1
probe=${5:-0}
abi=${6:-arm64-v8a}
case "$abi" in
    arm64-v8a)
        lz4_arch=aarch64
        image_hash=25f2e16f54b0232d281fc882ba88c3fb6a4d4ae80c9df35d3c3e19457be8b7cc
        ;;
    x86_64)
        lz4_arch=amd64
        image_hash=9008c9b9ae43485c1b6a2c87e3109b1b6ec99684f5f6b3b935026dc001fed77f
        ;;
    *) printf 'Unsupported glibc-worker ABI: %s\n' "$abi" >&2; exit 2 ;;
esac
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
exec {cache_lock}>"$cache/glibc-worker.lock"
flock "$cache_lock"
if [[ -z "$source_dir" ]]; then
    source_dir="$cache/glibc-worker-$revision"
    if [[ ! -d "$source_dir" ]]; then
        checkout=$(mktemp -d "$cache/.glibc-worker-src.XXXXXX")
        trap 'rm -rf -- "$checkout"' EXIT
        git -C "$checkout" init -q
        git -C "$checkout" fetch -q --depth 1 https://github.com/Eurya0x13/glibc-worker.git "$revision"
        git -C "$checkout" checkout -q --detach FETCH_HEAD
        mv "$checkout" "$source_dir"
        trap - EXIT
    fi
fi
source_dir=$(cd -- "$source_dir" && pwd)
if [[ $(git -C "$source_dir" rev-parse HEAD) != "$revision" ]] ||
   ! git -C "$source_dir" diff --quiet HEAD; then
    printf 'glibc-worker checkout must match the pinned SDK revision %s\n' "$revision" >&2
    exit 1
fi

sdk="$cache/glibc-worker-sdk-$revision"
if [[ "$abi" != arm64-v8a ]]; then
    sdk+="-$abi"
fi
if [[ "$probe" != 1 ]]; then
    sdk+="-borrowed"
fi
host_build="$stage/glibc-worker-native-host"
mkdir -p "$host_build"
python3 "$scripts/verify-profile.py" "$cache/runtimes" --abi "$abi" --header "$host_build/bamboo-jvm-profiles.h"
projects=(core bionic-dlopen android-jni jvm-jni)
if [[ ! -f "$sdk/source-commit.txt" || $(< "$sdk/source-commit.txt") != "$revision" ||
      ! -f "$sdk/build-profile.txt" || $(< "$sdk/build-profile.txt") != unconfigured ]] ||
   ! (cd "$sdk" && sha256sum --check --status SHA256SUMS installed-SHA256SUMS); then
    provider=
    package_cxx=0
    if [[ "$probe" != 1 ]]; then
        package_cxx=1
        # The domain source is derived from the matched glibc build, which is
        # absent on a clean CI runner. The SDK build below reuses that build.
        GW_ABI="$abi" bash "$source_dir/core/scripts/build-glibc.sh"
        domain=$(python3 "$source_dir/core/scripts/build-domain-runtime.py" --abi "$abi")
        provider=$(mktemp -d "$cache/.glibc-worker-provider-$revision-$abi.XXXXXX")
        trap 'rm -rf -- "$provider"' EXIT
        provider_options=(--abi "$abi" --carrier-compat)
        if [[ "$abi" == arm64-v8a ]]; then
            provider_options+=(--sdk-runtime)
        fi
        python3 "$source_dir/core/scripts/build-borrowed-runtime.py" \
            "${provider_options[@]}" "$domain" "$provider"
        export GW_DOMAIN_RUNTIME="$domain"
    fi
    ANDROID_NDK_HOME="$ndk" GW_ABI="$abi" GW_RUNTIME_OUT="$sdk" GW_PACKAGE_LIBSTDCXX="$package_cxx" \
        GW_BORROWED_PROVIDER="$provider" GW_JRE_ADAPTER_HEADER='' \
        bash "$source_dir/scripts/build-runtime.sh" --module jvm-jni
    for project in "${projects[@]}"; do
        mkdir -p "$sdk/cmake/$project"
        cp -a "$source_dir/$project/build/$abi/install/." "$sdk/cmake/$project/"
    done
    (cd "$sdk" && find cmake -type f -print0 | sort -z | xargs -0 sha256sum > installed-SHA256SUMS)
    printf '%s\n' "$revision" > "$sdk/source-commit.txt"
    printf '%s\n' unconfigured > "$sdk/build-profile.txt"
fi
prefixes=$(printf '%s;' "${projects[@]/#/$sdk/cmake/}")

native="$stage/lib/$abi"
classes="$stage/glibc-worker-native-classes"
resources="$classes/bamboo-glibc"
mkdir -p "$native" "$resources" "$stage/glibc-licenses"
library_prefix=libguest_
if [[ "$probe" == 1 ]]; then
    library_prefix=libguest_same_thread_
fi
catalog="$resources/glibc-libs.tsv"
while IFS=$'\t' read -r soname image digest; do
    if [[ -z "$soname" || ! "$image" =~ ^libguest_[a-z0-9_]+\.so$ || ! "$digest" =~ ^[0-9a-f]{64}$ ]]; then
        printf 'Invalid GNU SDK library catalog row for %s\n' "$soname" >&2
        exit 1
    fi
    packaged="$library_prefix${image#libguest_}"
    install -m 644 "$sdk/$image" "$native/$packaged"
    printf '%s\t%s\t%s\n' "$soname" "$packaged" "$digest"
done < "$sdk/glibc-libs.tsv" > "$catalog"
if [[ "$probe" != 1 ]]; then
    if ! grep -Fq $'libstdc++.so.6\tlibguest_stdcpp.so\t' "$catalog"; then
        printf 'The GNU SDK is missing its C++ runtime\n' >&2
        exit 1
    fi
    for image in libguest_service.so libguest_dispatch.so; do
        install -m 644 "$sdk/$image" "$native/"
    done
    python3 "$scripts/prepare-images.py" "$abi" "$cache" "$native" "$resources/guest-images.tsv"
    install -m 644 "$root"/android/third_party/glibc-worker/*.txt "$stage/glibc-licenses/"
fi
install -m 644 "$sdk/licenses/"* "$stage/glibc-licenses/"
install -m 644 "$source_dir/LICENSE" "$stage/glibc-licenses/glibc-worker-LICENSE"

install -m 644 "$integration/jvm-profile.toml" "$resources/jvm-profile.toml"
printf '%s\n' "$revision" > "$resources/source-commit.txt"
javac --release 8 -cp "$sdk/glibc-bridge-helpers.jar" -d "$classes" "$java/GlibcWorker.java"
unzip -oq "$sdk/glibc-bridge-helpers.jar" 'dev/glibc/worker/*' -d "$classes"
jar --create --file "$stage/glibc-worker-native.jar" -C "$classes" .

cmake -S "$integration" -B "$host_build" \
    -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI="$abi" -DANDROID_PLATFORM=android-29 -DCMAKE_BUILD_TYPE=Release \
    -DBAMBOO_GLIBC_PROBE="$probe" \
    -DCMAKE_FIND_ROOT_PATH_MODE_PACKAGE=BOTH "-DCMAKE_PREFIX_PATH=${prefixes%;}"
cmake --build "$host_build"
if [[ "$probe" != 1 ]]; then
    install -m 755 "$host_build/libbamboo_glibc.so" "$native/"
    exit 0
fi
install -m 755 "$host_build/libbamboo_glibc_host.so" "$native/"
install -m 644 "$sdk/libguest_service.so" "$native/libguest_same_thread_service.so"
# The standalone JVM probe loads the published JAR using its own class path.
probe_classes="$stage/glibc-worker-probe-classes"
mkdir -p "$probe_classes"
lz4="$cache/lz4-java-1.8.0.jar"
lz4_sha=d74a3334fb35195009b338a951f918203d6bbca3d1d359033dc33edd1cadc9ef
if ! printf '%s  %s\n' "$lz4_sha" "$lz4" | sha256sum --check --status 2>/dev/null; then
    curl -fsSL --retry 2 --connect-timeout 15 --max-time 90 \
        https://libraries.minecraft.net/org/lz4/lz4-java/1.8.0/lz4-java-1.8.0.jar -o "$lz4.part"
    printf '%s  %s\n' "$lz4_sha" "$lz4.part" | sha256sum --check --status
    mv -- "$lz4.part" "$lz4"
fi
image=libbamboo_guest_lz4.so
unzip -p "$lz4" "net/jpountz/util/linux/$lz4_arch/liblz4-java.so" > "$native/$image"
printf '%s  %s\n' "$image_hash" "$native/$image" | sha256sum --check --status
printf '%s\t%s\t%s\n' "$image_hash" "$(stat -c %s "$native/$image")" "$image" \
    > "$probe_classes/guest-images.tsv"
install -m 644 "$root/android/third_party/glibc-worker/lz4-LICENSE.txt" "$stage/glibc-licenses/lz4-LICENSE.txt"
javac --release 8 -cp "$stage/glibc-worker-native.jar:$lz4" -d "$probe_classes" \
    "$root/test/android/java/GlibcWorkerProbe.java"
printf 'Class-Path: glibc-worker-native.jar lz4-java-1.8.0.jar\n' > "$stage/probe-manifest"
jar --create --file "$stage/glibc-worker-probe.jar" --manifest "$stage/probe-manifest" -C "$probe_classes" .
