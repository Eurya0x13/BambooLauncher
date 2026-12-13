#!/usr/bin/env bash
set -euo pipefail

scripts=$(cd -- "$(dirname -- "$0")" && pwd)
root=$(cd -- "$scripts/../../.." && pwd)
source_dir=${1:-${BAMBOO_GLIBC_WORKER_SOURCE:-"$root/../glibc-worker"}}
cache=$(cd -- "${2:?pass the game assets cache}" && pwd)
mkdir -p "${3:?pass the APK staging directory}"
stage=$(cd -- "$3" && pwd)
ndk=$(cd -- "${4:?pass the Android NDK directory}" && pwd)
probe=${5:-0}
if [[ ${6:-arm64-v8a} != arm64-v8a || ! $probe =~ ^[01]$ ]]; then
    echo 'Expected ARM64 Android and a probe flag of 0 or 1' >&2
    exit 2
fi
integration="$root/android/game/glibc-worker"
java="$root/android/java/dev/bamboo/game"
exec {cache_lock}>"$cache/glibc-worker.lock"
flock "$cache_lock"

sdk=${BAMBOO_ANDROID_JNI_SDK:-"$source_dir/android-jni/build/arm64-v8a/borrowed"}
if [[ -n ${BAMBOO_GLIBC_WORKER_RELEASE:-} ]]; then
    name=glibc-worker-android-arm64-v8a.tar.gz
    url="https://github.com/Eurya0x13/glibc-worker/releases/download/$BAMBOO_GLIBC_WORKER_RELEASE/$name"
    hash=${BAMBOO_GLIBC_WORKER_SHA256:?missing ARM64 SDK archive digest}
    [[ $hash =~ ^[a-f0-9]{64}$ ]] || exit 2
    archive="$cache/$hash-$name"
    if ! printf '%s  %s\n' "$hash" "$archive" | sha256sum --check --status 2>/dev/null; then
        curl -fsSL --retry 2 "$url" -o "$archive.part"
        printf '%s  %s\n' "$hash" "$archive.part" | sha256sum --check --status
        mv -- "$archive.part" "$archive"
    fi
    tar -C "$stage" -xzf "$archive" borrowed
    sdk="$stage/borrowed"
elif [[ -z ${BAMBOO_ANDROID_JNI_SDK:-} && ! -d "$sdk" ]]; then
    source_dir=$(cd -- "$source_dir" && pwd)
    # Clean checkouts build all GNU images with the same carrier provider.
    export ANDROID_NDK_HOME="$ndk" GW_ABI=arm64-v8a
    bash "$source_dir/core/scripts/build-glibc.sh"
    domain=$(python3 "$source_dir/core/scripts/build-domain-runtime.py" --abi "$GW_ABI")
    provider=$(mktemp -d "$cache/.glibc-worker-provider.XXXXXX")
    trap 'rm -rf -- "$provider"' EXIT
    python3 "$source_dir/core/scripts/build-borrowed-runtime.py" \
        --abi "$GW_ABI" --carrier-compat --sdk-runtime "$domain" "$provider"
    sdk="$stage/android-jni"
    GW_DOMAIN_RUNTIME="$domain" GW_BORROWED_PROVIDER="$provider" GW_PACKAGE_LIBSTDCXX=1 \
        GW_RUNTIME_OUT="$sdk" bash "$source_dir/scripts/build-runtime.sh" --module android-jni
fi
sdk=$(cd -- "$sdk" && pwd)
(cd "$sdk" && sha256sum --check --status SHA256SUMS)
native="$stage/lib/arm64-v8a"
classes="$stage/glibc-worker-native-classes"
resources="$classes/bamboo-glibc"
mkdir -p "$native" "$resources" "$stage/glibc-licenses"
python3 "$scripts/stage-sdk.py" "$sdk" "$native" "$resources"
python3 "$scripts/prepare-images.py" "$cache" "$native" "$resources/guest-images.tsv"
install -m 644 "$root"/android/third_party/glibc-worker/*.txt "$sdk/licenses/"* "$stage/glibc-licenses/"
# Both projects ship the same GPLv3 license text. A standalone SDK may
# contain only the licenses of its bundled third-party libraries.
license="$root/LICENSE"
if [[ -f "$source_dir/LICENSE" ]]; then license="$source_dir/LICENSE"; fi
install -m 644 "$license" "$stage/glibc-licenses/glibc-worker-LICENSE"

javac --release 8 -cp "$sdk/glibc-bridge-helpers.jar" -d "$classes" "$java/GlibcWorker.java"
unzip -oq "$sdk/glibc-bridge-helpers.jar" 'dev/glibc/worker/*' -d "$classes"
jar --create --date=2000-01-01T00:00:00Z --file "$stage/glibc-worker-native.jar" -C "$classes" .

host_build="$stage/glibc-worker-native-host"
cmake -S "$integration" -B "$host_build" \
    -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-29 -DCMAKE_BUILD_TYPE=Release \
    -DBAMBOO_GLIBC_PROBE="$probe" -DBAMBOO_ANDROID_JNI_SDK="$sdk"
cmake --build "$host_build"
install -m 755 "$host_build/libbamboo_glibc.so" "$native/"
if [[ "$probe" != 1 ]]; then
    exit 0
fi

install -m 755 "$host_build/libbamboo_glibc_host.so" "$native/"
probe_classes="$stage/glibc-worker-probe-classes"
mkdir -p "$probe_classes"
javac --release 8 -cp "$stage/glibc-worker-native.jar:$cache/lz4-java-1.8.0.jar" -d "$probe_classes" \
    "$root/test/android/java/GlibcWorkerProbe.java"
printf 'Class-Path: glibc-worker-native.jar lz4-java-1.8.0.jar\n' > "$stage/probe-manifest"
jar --create --date=2000-01-01T00:00:00Z --file "$stage/glibc-worker-probe.jar" \
    --manifest "$stage/probe-manifest" -C "$probe_classes" .
