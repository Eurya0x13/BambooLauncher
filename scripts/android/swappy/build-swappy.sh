#!/usr/bin/env bash
set -euo pipefail

here="$(cd -- "$(dirname -- "$0")/../../../android/third_party/swappy" && pwd)"
cache="$(realpath -m -- "${1:?pass the Swappy cache directory}")"
sdk="${2:?pass the Android SDK directory}"
ndk="${3:?pass the Android NDK directory}"
output="${4:?pass the APK native library directory}"
implementation="${6:-bamboo}"
case "$implementation" in
    bamboo) fence_deadline="${5:-1}" ;;
    upstream)
        if [[ "${5:-0}" != 0 ]]; then
            printf 'The upstream Swappy source does not support the Bamboo fence deadline\n' >&2
            exit 2
        fi
        fence_deadline=0
        ;;
    *) printf 'Unknown Swappy implementation: %s\n' "$implementation" >&2; exit 2 ;;
esac
case "$fence_deadline" in
    0|1) ;;
    *) printf 'Swappy fence deadline must be 0 or 1\n' >&2; exit 2 ;;
esac
notices="${7:-$cache/notices/$implementation}"
fence_trace=${BAMBOO_ANDROID_FENCE_TRACE:-0}
fence_status=${BAMBOO_ANDROID_FENCE_STATUS:-0}
if [[ "$fence_status" != 0 && ( "$fence_status" != 1 || "$implementation" != upstream \
    || "$fence_trace" != 0 || "${BAMBOO_ANDROID_FRAME_TIMELINE:-0}" != 1 ) ]]; then
    echo 'The fence status comparison requires the upstream frame-timeline QA build' \
        'without fence tracing.' >&2
    exit 2
fi
if [[ "$fence_trace" == 1 && ( "$implementation" != upstream \
    || "${BAMBOO_ANDROID_FRAME_TIMELINE:-0}" != 1 ) ]]; then
    echo 'Fence evidence requires the upstream Swappy frame-timeline validation build.' >&2
    exit 2
fi

commit=f81f888fe11e9540dd580edf5993232172ed3cbe
upstream=https://android.googlesource.com/platform/frameworks/opt/gamesdk

# Gitiles writes the download time into the archive's tar headers.
source_digest() {
    python3 - "$1" <<'PYTHON'
import hashlib
import json
import sys
import tarfile

digest = hashlib.sha256()
with tarfile.open(sys.argv[1], "r:gz") as archive:
    for entry in sorted(archive.getmembers(), key=lambda item: item.name):
        contents = ""
        if entry.isfile():
            contents = hashlib.sha256(archive.extractfile(entry).read()).hexdigest()
        metadata = [entry.name, entry.mode, entry.type.decode(), entry.linkname, contents]
        digest.update(json.dumps(metadata).encode())
        digest.update(b"\n")
print(digest.hexdigest())
PYTHON
}

fetch_source() {
    local path="$1" file="$cache/$2" digest="$3"
    if [[ -f "$file" && "$(source_digest "$file" 2>/dev/null)" == "$digest" ]]; then
        return
    fi
    curl -fsSL --retry 3 --retry-all-errors --connect-timeout 15 --max-time 120 \
        "$upstream/+archive/$commit/$path.tar.gz" -o "$file.part"
    if [[ "$(source_digest "$file.part")" != "$digest" ]]; then
        printf 'Unexpected source archive contents for %s\n' "$path" >&2
        exit 1
    fi
    mv -- "$file.part" "$file"
}

mkdir -p "$cache/notices"
fetch_source games-frame-pacing games-frame-pacing.tar.gz \
    cc2b6483618a18b6319ed74fba75c1d88476e214489d68ea338f51ead08098b9
fetch_source include include.tar.gz dd6b15040e9afc1230cd03911975c5b77b8fb0ee2e4598aa66deb1730a4a27fa
fetch_source src/common src-common.tar.gz \
    7aad1cf0a7ec66a2fca56b61e4c499b2979c8c261fe1d48efefbfdfbddd776e0

license="$upstream/+/$commit/LICENSE"
license_sha=00f7f4e6f379ec182639009fb3f5e84e683a0f0357c3ec67a89732a77ec15397
if ! printf '%s  %s\n' "$license_sha" "$cache/notices/LICENSE" | sha256sum --check --status; then
    curl -fsSL --retry 3 --retry-all-errors --connect-timeout 15 \
        --max-time 120 "$license?format=TEXT" | base64 -d \
        > "$cache/notices/LICENSE.part"
    printf '%s  %s\n' "$license_sha" "$cache/notices/LICENSE.part" | sha256sum --check --status
    mv -- "$cache/notices/LICENSE.part" "$cache/notices/LICENSE"
fi
staging="$(mktemp -d "$cache/build.XXXXXX")"
trap 'rm -rf -- "$staging"' EXIT
source="$staging/games-frame-pacing"
mkdir -p "$source" "$staging/include" "$staging/src/common" "$staging/classes"
tar -xf "$cache/games-frame-pacing.tar.gz" -C "$source"
tar -xf "$cache/include.tar.gz" -C "$staging/include"
tar -xf "$cache/src-common.tar.gz" -C "$staging/src/common"
GIT_CEILING_DIRECTORIES="$staging" git -C "$source" apply "$here/host-display-votes.patch"
GIT_CEILING_DIRECTORIES="$staging" git -C "$source" apply "$here/frame-counter.patch"
if [[ "$implementation" == bamboo ]]; then
    GIT_CEILING_DIRECTORIES="$staging" git -C "$source" apply "$here/fence-deadline.patch"
fi
if [[ "${BAMBOO_ANDROID_FRAME_TIMELINE:-0}" == 1 ]]; then
    GIT_CEILING_DIRECTORIES="$staging" git -C "$source" apply "$here/swappy-frame-observer.patch"
fi
if [[ "$fence_trace" == 1 ]]; then
    GIT_CEILING_DIRECTORIES="$staging" git -C "$source" apply "$here/fence-trace.patch"
fi
if [[ "$fence_status" == 1 ]]; then
    GIT_CEILING_DIRECTORIES="$staging" git -C "$source" apply "$here/fence-status.patch"
fi

android_jar="$sdk/platforms/android-34/android.jar"
tools="$sdk/build-tools/36.0.0"
# Source archives have already passed their pinned content checks. Include the
# build recipe, toolchain and every variant flag before reusing a stripped DSO.
variant="$implementation-$fence_deadline-${BAMBOO_ANDROID_FRAME_TIMELINE:-0}"
variant+="-$fence_trace-$fence_status"
key=$(
    {
        printf '%s\n' "$variant" "$sdk" "$ndk" "${CFLAGS:-}" "${CXXFLAGS:-}" "${LDFLAGS:-}"
        sha256sum "$0" "$here"/*.patch "$ndk/source.properties" "$android_jar" "$tools/lib/d8.jar"
        javac -version 2>&1
        cmake --version
    } | sha256sum | cut -d' ' -f1
)
artifact="$cache/libswappy-$key.so"
if [[ -f "$artifact" && -f "$artifact.sha256" ]] &&
    cp "$artifact" "$staging/libswappy.so" &&
    (cd "$staging" && sha256sum --check --status "$artifact.sha256"); then
    printf 'Reusing Swappy %s\n' "$variant"
else
    java_sources="$source/extras/src/main/java/com/google/androidgamesdk"
    dex_dir="$source/extras/out/intermediates/dex/release/mergeDexRelease"
    mkdir -p "$dex_dir"
    javac --release 8 -cp "$android_jar" -d "$staging/classes" "$java_sources"/*.java
    jar --create --file "$staging/extras.jar" -C "$staging/classes" .
    "$tools/d8" --min-api 26 --lib "$android_jar" --output "$dex_dir" "$staging/extras.jar"

    # The upstream Vulkan source uses a Clang VLA extension that NDK r30 warns about.
    cxx_flags="-Wno-error=vla -Wno-error=thread-safety"
    if [[ "$implementation" == bamboo ]]; then
        cxx_flags+=" -DBAMBOO_SWAPPY_FENCE_DEADLINE=$fence_deadline"
    fi
    # The pinned shim uses the same names for API 33 function-pointer aliases.
    # Keep the dlsym names and rename the declarations pulled in from the NDK.
    cat > "$staging/ndk-choreographer.h" <<'HEADER'
#define AChoreographer_postVsyncCallback Ndk_AChoreographer_postVsyncCallback
#define AChoreographerFrameCallbackData_getPreferredFrameTimelineIndex \
Ndk_getPreferredFrameTimelineIndex
#define AChoreographerFrameCallbackData_getFrameTimelineExpectedPresentationTimeNanos \
Ndk_getFrameTimelineExpectedPresentationTimeNanos
#define AChoreographerFrameCallbackData_getFrameTimelineDeadlineNanos \
Ndk_getFrameTimelineDeadlineNanos
#include <android/choreographer.h>
#undef AChoreographer_postVsyncCallback
#undef AChoreographerFrameCallbackData_getPreferredFrameTimelineIndex
#undef AChoreographerFrameCallbackData_getFrameTimelineExpectedPresentationTimeNanos
#undef AChoreographerFrameCallbackData_getFrameTimelineDeadlineNanos
HEADER
    cxx_flags+=" -include \"$staging/ndk-choreographer.h\""
    cmake -S "$source" -B "$staging/build" -G Ninja \
        -DCMAKE_TOOLCHAIN_FILE="$ndk/build/cmake/android.toolchain.cmake" \
        -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-26 -DANDROID_STL=c++_static \
        -DCMAKE_BUILD_TYPE=Release -DCMAKE_CXX_FLAGS="$cxx_flags"
    cmake --build "$staging/build" --parallel 6 --target swappy
    "$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip" --strip-unneeded \
        -o "$staging/libswappy.so" "$staging/build/libswappy.so"
    (cd "$staging" && sha256sum libswappy.so > libswappy.sha256)
    cp "$staging/libswappy.so" "$staging/cached.so"
    mv -f "$staging/cached.so" "$artifact"
    mv -f "$staging/libswappy.sha256" "$artifact.sha256"
fi
install -D -m 644 "$staging/libswappy.so" "$output/libswappy.so"
mkdir -p "$cache/include"
cp -a "$staging/include/." "$cache/include/"
install -D -m 644 "$cache/notices/LICENSE" "$notices/LICENSE"
{
    printf 'AGDK Frame Pacing source\n%s/+/%s\n%s\n' "$upstream" "$commit" "$license"
    install -m 644 "$here/host-display-votes.patch" "$notices/host-display-votes.patch"
    install -m 644 "$here/frame-counter.patch" "$notices/frame-counter.patch"
    printf 'display_votes=bamboo_host\n'
    printf 'implementation=%s\n' "$implementation"
    if [[ "$implementation" == bamboo ]]; then
        printf 'bamboo_fence_deadline=%s\n' "$fence_deadline"
        install -m 644 "$here/fence-deadline.patch" "$notices/fence-deadline.patch"
    fi
    if [[ "${BAMBOO_ANDROID_FRAME_TIMELINE:-0}" == 1 ]]; then
        printf 'bamboo_frame_observer=1\n'
        install -m 644 "$here/swappy-frame-observer.patch" "$notices/swappy-frame-observer.patch"
    fi
    if [[ "$fence_trace" == 1 ]]; then
        printf 'bamboo_fence_trace=1\n'
        install -m 644 "$here/fence-trace.patch" "$notices/fence-trace.patch"
    fi
    if [[ "$fence_status" == 1 ]]; then
        printf 'bamboo_fence_status=1\n'
        install -m 644 "$here/fence-status.patch" "$notices/fence-status.patch"
    fi
} > "$notices/SOURCE.txt"
