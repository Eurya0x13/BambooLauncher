#!/usr/bin/env bash
set -euo pipefail

cache="$(cd -- "${1:?pass the directory of verified source archives}" && pwd)"
native="$(cd -- "${2:?pass the native library output directory}" && pwd)"
ndk="$(cd -- "${3:?pass the Android NDK directory}" && pwd)"
root="$(cd -- "$(dirname -- "$0")/../../.." && pwd)"
game_patch="$root/android/third_party/lwjgl2/managed-egl-context.patch"
revision=e78ea3398a73b372715235aa09d9912aca2f966e
source="$cache/SimpleFPEWrapper-$revision"
build="$source/build-android"
notices="$cache/notices/SimpleFPEWrapper"

exec 9>"$cache/sfpew-build.lock"
flock 9
if [[ ! -f "$source/.bamboo-source-ready" ]]; then
    tar -xf "$cache/SimpleFPEWrapper-$revision.tar.gz" -C "$cache"
    for dependency in glm-e8642318a099b9b6ff432bed8b8b90b4226a9edd \
        glslang-cb30230f3523311d68828ae3d45430c3c20baacf \
        SPIRV-Cross-6c09849fe88c48eaed08413aa022aaa136a3a057 \
        googletest-52eb8108c5bdec04579160ae17225d66034bd723; do
        tar -xf "$cache/$dependency.tar.gz" --strip-components=1 \
            -C "$source/3rdparty/${dependency%-*}"
    done
    # Codeload archives lack .git. Record the verified source revision in the renderer log.
    sed -i "s/set(SFPEW_GIT_COMMIT \"unknown\")/set(SFPEW_GIT_COMMIT \"${revision:0:12}\")/" \
        "$source/tools/generate_git_commit.cmake"
    touch "$source/.bamboo-source-ready"
fi
export GIT_CEILING_DIRECTORIES="$cache"
if git -C "$source" apply --reverse --check "$game_patch" 2>/dev/null; then
    if [[ "${BAMBOO_ANDROID_SFPEW_MANAGED_EGL:-}" != 1 ]]; then
        git -C "$source" apply --reverse "$game_patch"
    fi
elif [[ "${BAMBOO_ANDROID_SFPEW_MANAGED_EGL:-}" == 1 ]]; then
    git -C "$source" apply "$game_patch"
else
    git -C "$source" apply --check "$game_patch"
fi
cmake -S "$source" -B "$build" -G Ninja \
    "-DCMAKE_TOOLCHAIN_FILE=$ndk/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-26 -DCMAKE_BUILD_TYPE=Release
cmake --build "$build" --target SimpleFPEWrapper --parallel 6
"$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip" --strip-unneeded \
    -o "$native/libSimpleFPEWrapper.so" "$build/libSimpleFPEWrapper.so"

mkdir -p "$notices"
install -m 644 "$source/"{LICENSE,COPYING,COPYING.LESSER} "$notices/"
install -m 644 "$source/3rdparty/glm/copying.txt" "$notices/GLM-LICENSE.txt"
install -m 644 "$source/3rdparty/glslang/LICENSE.txt" "$notices/glslang-LICENSE.txt"
install -m 644 "$source/3rdparty/SPIRV-Cross/LICENSE" "$notices/SPIRV-Cross-LICENSE.txt"
printf 'https://github.com/MobileGL-Dev/SimpleFPEWrapper/commit/%s\n' \
    "$revision" > "$notices/SOURCE.txt"
