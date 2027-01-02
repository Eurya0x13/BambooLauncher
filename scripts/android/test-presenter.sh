#!/usr/bin/env bash
# Copyright (c) 2026 eurya0x13
set -euo pipefail

root="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
game="$root/android/game"
tests="$root/test/android"
c_tests="$tests/native/c"
cpp_tests="$tests/native/cpp"
source "$root/scripts/android/mobilegl/revision.sh"
scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT
cache="${BAMBOO_PACING_TEST_CACHE:-$root/target/pacing-checks}/mobilegl"
mkdir -p "$cache"
archive="$cache/source-$MOBILEGL_COMMIT.tar.gz"
archive_root="${MOBILEGL_REPOSITORY##*/}-$MOBILEGL_COMMIT"
if ! printf '%s  %s\n' "$MOBILEGL_ARCHIVE_SHA256" "$archive" \
    | sha256sum --check --status 2>/dev/null; then
    curl -fsSL --retry 3 --retry-all-errors \
        "https://codeload.github.com/$MOBILEGL_REPOSITORY/tar.gz/$MOBILEGL_COMMIT" \
        -o "$scratch/source.tar.gz"
    printf '%s  %s\n' "$MOBILEGL_ARCHIVE_SHA256" "$scratch/source.tar.gz" \
        | sha256sum --check --status
    mv "$scratch/source.tar.gz" "$archive"
fi
tar -xzf "$archive" -C "$scratch" --strip-components=4 \
    "$archive_root/MobileGL/MG_Backend/DirectGLES/DrawTextureReads.h" \
    "$archive_root/MobileGL/MG_Util/Texture/PackedTextureUpload.h" \
    "$archive_root/MobileGL/MG_Util/Texture/TextureUploadBoxes.h"
mobilegl_gles="$scratch"
cc_flags=(-std=c11 -O2 -Wall -Wextra -Werror -I "$game")
"${CC:-cc}" "${cc_flags[@]}" "$c_tests/render_scale_test.c" -o "$scratch/render_scale_test"
"$scratch/render_scale_test"
"${CC:-cc}" "${cc_flags[@]}" -DBAMBOO_ANDROID_VULKAN_GAME=1 "$game/host/renderer.c" \
    "$c_tests/zink_route_test.c" -o "$scratch/zink_route_test"
"$scratch/zink_route_test"
"${CC:-cc}" "${cc_flags[@]}" -c "$game/host/renderer.c" -o "$scratch/renderer.o"
rates_source="$game/present/frame_rates.c"
"${CC:-cc}" "${cc_flags[@]}" -D_GNU_SOURCE -pthread \
    "$game/host/thread_sched.c" "$game/host/jvm_tuning.c" "$c_tests/thread_sched_test.c" \
    -o "$scratch/thread_sched_test"
"$scratch/thread_sched_test"
if [[ $(uname -s) == Linux ]]; then bash "$root/scripts/android/test-game-trim.sh"; fi
"${CC:-cc}" "${cc_flags[@]}" -D_GNU_SOURCE -pthread \
    "$game/host/thread_sched.c" "$c_tests/thread_sched_lifecycle_test.c" \
    -Wl,--wrap=openat,--wrap=getpriority,--wrap=setpriority,--wrap=sched_setaffinity \
    -Wl,--wrap=pthread_condattr_setclock,--wrap=pthread_cond_timedwait \
    -o "$scratch/thread_sched_lifecycle_test"
"$scratch/thread_sched_lifecycle_test"
"$scratch/thread_sched_lifecycle_test" fallback
"${CC:-cc}" "${cc_flags[@]}" -D_GNU_SOURCE -pthread \
    "$c_tests/thread_sched_builder_test.c" \
    -Wl,--wrap=openat,--wrap=clock_gettime,--wrap=getpriority,--wrap=setpriority \
    -Wl,--wrap=sched_getaffinity,--wrap=sched_setaffinity \
    -o "$scratch/thread_sched_builder_test"
"$scratch/thread_sched_builder_test"
"${CC:-cc}" "${cc_flags[@]}" -D_GNU_SOURCE -pthread -I "$tests/native/support" \
    -Dclock_gettime=test_clock_gettime -Ddlopen=test_dlopen -Ddlsym=test_dlsym \
    "$game/host/adpf.c" "$c_tests/adpf_test.c" \
    -o "$scratch/adpf_test"
"$scratch/adpf_test"
"$scratch/adpf_test" modern
"$scratch/adpf_test" graphics
"$scratch/adpf_test" graphics-retry
"$scratch/adpf_test" partial
"$scratch/adpf_test" legacy
"$scratch/adpf_test" nohal
"${CC:-cc}" "${cc_flags[@]}" -D_POSIX_C_SOURCE=200809L -pthread \
    "$game/host/event_wait.c" "$c_tests/event_wait_test.c" -o "$scratch/event_wait_test"
"${CC:-cc}" "${cc_flags[@]}" "$c_tests/surface_lifecycle_test.c" \
    -o "$scratch/surface_lifecycle_test"
"${CC:-cc}" "${cc_flags[@]}" "$game/present/present_timing.c" "$c_tests/present_timing_test.c" \
    -o "$scratch/present_timing_test"
"${CC:-cc}" "${cc_flags[@]}" "$game/present/present_timing.c" "$game/present/frame_schedule.c" \
    "$c_tests/frame_schedule_test.c" -o "$scratch/frame_schedule_test"
"${CC:-cc}" "${cc_flags[@]}" -rdynamic -DBAMBOO_ANDROID_SWAPPY=1 -I "$tests/native/support" \
    -I "$game/probe/frame-context" -I "$game/performance-tuner" \
    "$scratch/renderer.o" "$game/present/controller.c" "$game/present/fps_pacer.c" \
    "$game/present/presenter.c" "$game/present/present_timing.c" \
    "$c_tests/presenter_test.c" "$rates_source" -ldl -lEGL -pthread \
    -o "$scratch/presenter_test"
"${CC:-cc}" "${cc_flags[@]}" -rdynamic \
    -DBAMBOO_ANDROID_DEADLINE_PACING=1 -I "$tests/native/support" \
    -I "$game/probe/frame-context" -I "$game/performance-tuner" \
    "$scratch/renderer.o" "$game/present/controller.c" "$game/present/fps_pacer.c" \
    "$game/present/presenter.c" "$game/present/present_timing.c" \
    "$game/present/frame_schedule.c" "$c_tests/presenter_test.c" "$rates_source" \
    -ldl -lEGL -pthread \
    -o "$scratch/deadline_presenter_test"
"${CC:-cc}" "${cc_flags[@]}" -rdynamic \
    -DBAMBOO_ANDROID_SWAPPY=1 -DBAMBOO_ANDROID_DEADLINE_PACING=1 \
    -DBAMBOO_ANDROID_DRAW_PACING=1 \
    -I "$tests/native/support" -I "$game/probe/frame-context" -I "$game/performance-tuner" \
    "$scratch/renderer.o" "$game/present/controller.c" "$game/present/fps_pacer.c" \
    "$game/present/presenter.c" "$game/present/present_timing.c" \
    "$game/present/frame_schedule.c" "$game/present/draw_pacing.c" \
    "$c_tests/presenter_test.c" "$rates_source" \
    -ldl -lEGL -pthread -o "$scratch/launcher_presenter_test"
"${CC:-cc}" "${cc_flags[@]}" -pthread "$rates_source" "$c_tests/frame_rates_test.c" \
    -Wl,--wrap=clock_gettime,--wrap=pthread_cond_wait,--wrap=pthread_cond_signal \
    -o "$scratch/frame_rates_test"
tar -xzf "$archive" -C "$scratch" --strip-components=3 \
    "$archive_root/MobileGL/MG_Backend/AndroidWindowSwap.h"
"${CC:-cc}" "${cc_flags[@]}" -DBAMBOO_ANDROID_SWAPPY=0 -I "$tests/native/support" \
    -I "$game/probe/frame-context" -I "$game/performance-tuner" -c "$game/present/presenter.c" \
    -o "$scratch/system_presenter.o"
"${CC:-cc}" "${cc_flags[@]}" -pthread -c "$rates_source" -o "$scratch/frame_rates.o"
"${CXX:-c++}" -std=c++17 -O2 -Wall -Wextra -Werror -pthread \
    -I "$game" -I "$scratch" \
    "$cpp_tests/mobilegl_swap_result_test.cpp" \
    "$scratch/renderer.o" "$scratch/system_presenter.o" "$scratch/frame_rates.o" -lEGL -ldl \
    -o "$scratch/mobilegl_swap_result_test"
"$scratch/mobilegl_swap_result_test"
"${CXX:-c++}" -std=c++20 -O2 -Wall -Wextra -Werror \
    -I "$mobilegl_gles" "$cpp_tests/mobilegl_packed_upload_test.cpp" \
    -o "$scratch/mobilegl_packed_upload_test"
"$scratch/mobilegl_packed_upload_test"
"${CXX:-c++}" -std=c++20 -O2 -Wall -Wextra -Werror \
    -I "$mobilegl_gles" "$cpp_tests/mobilegl_sampled_texture_upload_test.cpp" \
    -o "$scratch/mobilegl_sampled_texture_upload_test"
"$scratch/mobilegl_sampled_texture_upload_test"
"${CC:-cc}" "${cc_flags[@]}" "$game/host/touch.c" "$c_tests/touch_test.c" -o "$scratch/touch_test"
"$scratch/touch_test"
"${CC:-cc}" "${cc_flags[@]}" -I "$tests/native/support" "$game/host/input_dispatch.c" \
    "$game/host/touch.c" "$c_tests/input_dispatch_test.c" -o "$scratch/input_dispatch_test"
"$scratch/input_dispatch_test"
"$scratch/event_wait_test"
"$scratch/surface_lifecycle_test"
"$scratch/present_timing_test"
"$scratch/frame_schedule_test"
"$scratch/presenter_test"
"$scratch/deadline_presenter_test"
"$scratch/launcher_presenter_test"
"$scratch/frame_rates_test"
javac --release 17 -d "$scratch" "$root/android/java/dev/bamboo/terrain/FrameLimiter.java" \
    "$tests/java/FrameLimiterTest.java"
java -cp "$scratch" dev.bamboo.terrain.FrameLimiterTest
printf 'GLFW event wait, presentation timing and backend tests passed\n'
javac --release 8 -d "$scratch" "$root/android/java/dev/bamboo/game/GamePerformanceManager.java" \
    "$tests/java/GamePerformanceManagerTest.java" \
    "$root/android/java/dev/bamboo/game/GyroLook.java" "$tests/java/GyroLookTest.java"
java -ea -cp "$scratch" dev.bamboo.game.GamePerformanceManagerTest
java -ea -cp "$scratch" dev.bamboo.game.GyroLookTest
javac --release 8 -d "$scratch" "$root/android/java/dev/bamboo/game/PanelKeyboard.java" \
    "$tests/java/PanelKeyboardTest.java"
java -ea -cp "$scratch" dev.bamboo.game.PanelKeyboardTest

source "$root/scripts/android/toolchain.sh"
# Key codes are compile-time constants. Only javac needs the SDK stubs.
platform="$BAMBOO_ANDROID_JAR"
if [[ -f "$platform" ]]; then
    javac --release 8 -cp "$platform" \
        -d "$scratch" "$root/android/java/dev/bamboo/game/GameInputKeys.java" \
        "$tests/java/GameInputKeysTest.java"
    java -ea -cp "$scratch" dev.bamboo.game.GameInputKeysTest
    javac --release 8 -cp "$platform" -d "$scratch" \
        "$root/android/java/com/eurya0x13/bamboo/launcher/LanCamera.java" \
        "$tests/java/LanCameraTest.java"
    java -ea -cp "$scratch:$platform" com.eurya0x13.bamboo.launcher.LanCameraTest
fi
javac --release 8 -d "$scratch" \
    "$root/android/java/com/eurya0x13/bamboo/launcher/DownloadLifecycle.java" \
    "$tests/java/DownloadLifecycleTest.java"
java -ea -cp "$scratch" com.eurya0x13.bamboo.launcher.DownloadLifecycleTest
javac --release 8 -d "$scratch" \
    "$root/android/java/com/eurya0x13/bamboo/launcher/UpdatePolicy.java" \
    "$tests/java/UpdatePolicyTest.java"
java -ea -cp "$scratch" com.eurya0x13.bamboo.launcher.UpdatePolicyTest

"${CC:-cc}" "${cc_flags[@]}" "$game/present/fps_pacer.c" "$game/present/frame_schedule.c" \
    "$game/present/present_timing.c" "$c_tests/fps_pacer_test.c" -o "$scratch/fps_pacer_test"
"$scratch/fps_pacer_test"
vk_headers="$BAMBOO_ANDROID_NDK_PREBUILT/sysroot/usr/include"
if [[ -f "$vk_headers/vulkan/vulkan_core.h" ]]; then
    mkdir "$scratch/vk"
    ln -s "$vk_headers/vulkan" "$vk_headers/vk_video" "$scratch/vk/"
    cc_flags+=(-I "$scratch/vk")
fi
if "${CC:-cc}" "${cc_flags[@]}" -E -include vulkan/vulkan_core.h -x c /dev/null &>/dev/null; then
    "${CC:-cc}" "${cc_flags[@]}" -pthread "$c_tests/kopper_loader_test.c" -ldl \
        -o "$scratch/kopper_loader_test"
    "$scratch/kopper_loader_test"
    "${CC:-cc}" "${cc_flags[@]}" -DBAMBOO_ANDROID_DEADLINE_PACING=1 \
        "$game/present/vulkan_rates.c" "$game/present/frame_schedule.c" \
        "$game/present/present_timing.c" \
        "$c_tests/vulkan_rates_test.c" -o "$scratch/vulkan_rates_test"
    "$scratch/vulkan_rates_test"
else
    echo "Skipping Vulkan cadence test (no Vulkan headers)"
fi
deps="${BAMBOO_PACING_TEST_CACHE:-$root/target/pacing-checks}/agent"
bash "$root/scripts/core/prepare-agent-deps.sh" "$deps"
classpath="$scratch:$deps/asm-9.11.1.jar:$deps/asm-tree-9.11.1.jar"
javac --release 17 -cp "$classpath" \
    -d "$scratch" "$root/android/java/dev/bamboo/agent/FrameLimitHook.java" \
    "$tests/java/FrameLimitHookTest.java"
java -ea -Xverify:all -cp "$classpath" dev.bamboo.terrain.FrameLimitHookTest "$@"
