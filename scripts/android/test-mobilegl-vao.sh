#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
cache=${BAMBOO_MOBILEGL_HOST_TEST_CACHE:-$root/target/mobilegl-host-test}
mkdir -p "$cache"
source=$(bash scripts/android/mobilegl/checkout-mobilegl.sh "$cache")
export GIT_LFS_SKIP_SMUDGE=1
spirv_headers="$source/3rdparty/glslang/External/spirv-tools/external"
if [[ ! -f "$spirv_headers/spirv-headers/CMakeLists.txt" ]]; then
    (cd "$source" && bash scripts/ci/checkout_submodules.sh library)
    (cd "$source/3rdparty/glslang" && python3 update_glslang_sources.py)
fi
bash scripts/android/mobilegl/prepare-mobilegl.sh "$source" 0
cmake -S "$source" -B "$cache/build" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release -DMOBILEGL_BACKEND=GLES -DMOBILEGL_BUILD_TEST=OFF \
    -DMOBILEGL_BUILD_BENCHMARK=OFF -DMOBILEGL_ENABLE_LTO=OFF
cmake --build "$cache/build" --parallel "${BAMBOO_MOBILEGL_TEST_JOBS:-2}" --target MobileGL
c++ -std=c++17 -O2 -Wall -Wextra -Werror test/android/native/cpp/mobilegl_vao_memo_test.cpp \
    -L "$cache/build" -Wl,-rpath,"$cache/build" -lMobileGL \
    -o "$cache/mobilegl-vao-test"
EGL_PLATFORM=surfaceless LIBGL_ALWAYS_SOFTWARE=1 "$cache/mobilegl-vao-test"
