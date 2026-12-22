#!/usr/bin/env bash
# Copyright (c) 2026 eurya0x13
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "$0")" && pwd)"
project_dir="$(cd -- "$script_dir/../.." && pwd)"
source "$script_dir/build-timing.sh"
source "$script_dir/build-cache.sh"
android_dir="$project_dir/android"
game_dir="$android_dir/game"
third_party="$android_dir/third_party"
java_dir="$android_dir/java"
host_dir="$game_dir/host"
present_dir="$game_dir/present"
frame_context_dir="$game_dir/probe/frame-context"
tuner_dir="$game_dir/performance-tuner"
output="$(mkdir -p -- "${1:-$project_dir/target/android-game-qa}" \
    && cd -- "${1:-$project_dir/target/android-game-qa}" && pwd)"
sdk="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Android/Sdk}}"
ndk="${ANDROID_NDK_HOME:-$sdk/ndk/30.0.16138531}"
tools="$sdk/build-tools/36.0.0"
variant="${2:-surface}"
launch_source="$game_dir/probe/launch.c"
probe_flags=()
probe_sources=()
manifest_args=()
render_libraries=()
legacy_objects=()
lwjgl_sources=()
swappy_sources=()
frame_schedule_sources=()
performance_tuner_sources=()
vulkan_sources=()
swappy=0
swappy_implementation=bamboo
hooked_mobilegl=0
deadline_pacing=0
draw_pacing=0
frame_baseline="${BAMBOO_ANDROID_FRAME_BASELINE:-}"
frame_timeline="${BAMBOO_ANDROID_FRAME_TIMELINE:-0}"
launcher_filament=0
performance_tuner="${BAMBOO_ANDROID_PERFORMANCE_TUNER:-0}"
native_probe=0
sdl_vulkan=OFF
vulkan_game=OFF
vulkan_driver_dir="${BAMBOO_VULKAN_PROBE_DRIVER_DIR:-}"
vulkan_driver_dirs=()
case "$variant" in
    pacing)
        native_probe=1
        vanilla=0; apk_name=bamboo-pacing-probe.apk
        probe_fps="${BAMBOO_PACING_PROBE_FPS:-30}"
        case "$probe_fps" in
            30) ;;
            60|90|120) apk_name="bamboo-pacing-$probe_fps-probe.apk" ;;
            *) echo "Choose 30, 60, 90, or 120 FPS for the pacing probe" >&2; exit 2 ;;
        esac
        probe_flags=(-DBAMBOO_PACING_PROBE_FPS="$probe_fps")
        launch_source="$game_dir/probe/pacing_surface.c"; swappy=1; hooked_mobilegl=1
        render_libraries=(-lEGL -lGLESv2)
        ;;
    frame-replay|ball-game)
        native_probe=1
        vanilla=0; apk_name=bamboo-frame-replay.apk
        probe_flags=(-DBAMBOO_ANDROID_FRAME_REPLAY=1)
        launch_source="$game_dir/probe/frame_replay.c"
        render_libraries=(-lEGL -lGLESv2)
        deadline_pacing=1; hooked_mobilegl=1
        manifest_args=(--rename-manifest-package com.eurya0x13.bamboo.launcher.ballreplay)
        if [[ "$variant" == ball-game ]]; then
            apk_name=bamboo-ball-game.apk
            probe_flags+=(-DBAMBOO_ANDROID_BALL_GAME=1 -DBAMBOO_ANDROID_FILAMENT_PACING=1)
            probe_sources=("$game_dir/probe/ball_scene.c" "$game_dir/probe/filament_pacing.c")
            manifest_args=(--rename-manifest-package com.eurya0x13.bamboo.launcher.ballgame)
            if [[ "$frame_timeline" == 1 ]]; then
                apk_name=bamboo-ball-game-timeline.apk
                manifest_args=(--rename-manifest-package \
                    com.eurya0x13.bamboo.launcher.ballgame.traceqa)
            fi
        fi
        ;;
    embedded-session)
        native_probe=1
        vanilla=0; apk_name=bamboo-embedded-session.apk
        launch_source="$game_dir/probe/embedded-session.c"
        probe_flags+=(-DBAMBOO_ANDROID_EMBEDDED_SESSION=1)
        manifest_args=(--rename-manifest-package com.eurya0x13.bamboo.launcher.embeddedsession)
        ;;
    surface) vanilla=0; apk_name=bamboo-native-probe.apk ;;
    sdl3)
        native_probe=1
        vanilla=0; apk_name=bamboo-sdl3-probe.apk
        hooked_mobilegl=1
        launch_source="$project_dir/test/android/native/c/sdl3_surface_probe.c"
        render_libraries=(-lEGL -lGLESv2)
        manifest_args=(--rename-manifest-package com.eurya0x13.bamboo.launcher.sdlprobe)
        ;;
    sdl3-vulkan)
        native_probe=1
        vanilla=0; apk_name=bamboo-sdl3-vulkan-probe.apk
        sdl_vulkan=ON
        launch_source="$project_dir/test/android/native/c/sdl3_vulkan_probe.c"
        manifest_args=(--rename-manifest-package com.eurya0x13.bamboo.launcher.vulkanprobe)
        if [[ -n "$vulkan_driver_dir" ]]; then
            probe_flags+=(-DBAMBOO_VULKAN_PROBE_CUSTOM_DRIVER=1)
            apk_name=bamboo-sdl3-vulkan-driver-probe.apk
        fi
        if [[ "${BAMBOO_VULKAN_PROBE_TEST_FEATURES:-0}" == 1 ]]; then
            probe_flags+=(-DBAMBOO_VULKAN_PROBE_TEST_FEATURES=1)
            apk_name="${apk_name%.apk}-features.apk"
            manifest_args=(--rename-manifest-package \
                com.eurya0x13.bamboo.launcher.vulkanfeatureprobe)
        fi
        ;;
    vanilla) vanilla=1; apk_name=bamboo-vanilla-1.21.4-qa.apk ;;
    launcher)
        vanilla=1; launch_source="$host_dir/launch.c"
        probe_sources+=("$host_dir/zink.c")
        render_libraries=(-lEGL -lGLESv2)
        launcher_filament="${BAMBOO_ANDROID_FILAMENT_PACING:-0}"
        if [[ -z "$vulkan_driver_dir" ]]; then
            turnip_cache="${BAMBOO_ANDROID_TURNIP_CACHE:-$output/turnip}"
            vulkan_driver_dirs=("$turnip_cache/package-turnip" "$turnip_cache/package")
        fi
        sdl_vulkan=ON
        vulkan_game=ON
        probe_flags+=(-DBAMBOO_ANDROID_VULKAN_GAME=1)
        if [[ "${BAMBOO_ANDROID_SWAPPY:-}" == 1 ]]; then
            swappy=1
        fi
        ;;
    *) printf 'Usage: %s [output-directory] [surface|sdl3|sdl3-vulkan|pacing|' "$0" >&2
       printf 'frame-replay|ball-game|vanilla|launcher|embedded-session] [native-output]\n' >&2
       exit 2 ;;
esac
# shellcheck source=scripts/android/sdl3/vulkan-driver.sh
source "$script_dir/sdl3/vulkan-driver.sh"
if [[ "$sdl_vulkan" == ON && -n "$vulkan_driver_dir" ]]; then
    vulkan_driver_dirs=("$vulkan_driver_dir")
    if [[ "$variant" == sdl3-vulkan ]]; then
        vulkan_driver_package "$vulkan_driver_dir"
        probe_flags+=("-DBAMBOO_VULKAN_EXPECTED_DRIVER=$driver_id"
            "-DBAMBOO_VULKAN_PROBE_LOADER=\"$driver_loader\"")
    fi
fi
if [[ "$vulkan_game" == ON ]]; then
    vulkan_sources=("$present_dir/vulkan_rates.c")
fi
if [[ "$frame_timeline" != 0 && "$frame_timeline" != 1 ]]; then
    printf 'BAMBOO_ANDROID_FRAME_TIMELINE must be 0 or 1\n' >&2
    exit 2
fi
if [[ "$launcher_filament" != 0 && "$launcher_filament" != 1 ]]; then
    printf 'BAMBOO_ANDROID_FILAMENT_PACING must be 0 or 1\n' >&2
    exit 2
fi
if [[ "$frame_timeline" == 1 && -z "$frame_baseline" \
    && "$launcher_filament" != 1 && "$variant" != ball-game ]]; then
    printf 'Frame timeline requires an explicit Android frame baseline,' >&2
    printf ' a Filament launcher QA build or the ball game\n' >&2
    exit 2
fi
case "$performance_tuner" in
    0) ;;
    1)
        if [[ "$variant" != launcher ]]; then
            printf 'Performance Tuner requires the launcher variant\n' >&2
            exit 2
        fi
        ;;
    *) printf 'BAMBOO_ANDROID_PERFORMANCE_TUNER must be 0 or 1\n' >&2; exit 2 ;;
esac
if [[ -n "$frame_baseline" ]]; then
    if [[ "$variant" != launcher && "$variant" != pacing ]]; then
        printf 'BAMBOO_ANDROID_FRAME_BASELINE requires the launcher variant\n' >&2
        exit 2
    fi
    hooked_mobilegl=1
    case "$frame_baseline" in
        system-egl) swappy=0 ;;
        swappy-upstream) swappy=1; swappy_implementation=upstream ;;
        swappy-bamboo) swappy=1; swappy_implementation=bamboo ;;
        *) printf 'Unknown Android frame baseline: %s\n' "$frame_baseline" >&2; exit 2 ;;
    esac
elif [[ "$variant" == launcher ]]; then
    if [[ "$swappy" != 1 ]]; then
        deadline_pacing=1
        if [[ "${BAMBOO_ANDROID_SWAPPY:-1}" == 1 && "$launcher_filament" == 0 ]]; then
            swappy=1
        fi
    fi
    hooked_mobilegl=1
elif [[ "$swappy" == 1 ]]; then
    hooked_mobilegl=1
fi
if [[ "$launcher_filament" == 1 ]]; then
    if [[ "$deadline_pacing" != 1 ]]; then
        printf 'Filament launcher QA requires Bamboo deadline pacing.' >&2
        printf ' Omit Swappy and alternate baseline flags.\n' >&2
        exit 2
    fi
    probe_flags+=(-DBAMBOO_ANDROID_FILAMENT_PACING=1)
    probe_sources+=("$game_dir/probe/filament_pacing.c")
fi
if [[ "$deadline_pacing" == 1 || "$frame_timeline" == 1 ]]; then
    frame_schedule_sources=("$present_dir/frame_schedule.c" "$present_dir/display_timeline.c")
fi
if [[ "$variant" == launcher && "$deadline_pacing" == 1 && "$launcher_filament" == 0 ]]; then
    draw_pacing=1
fi
if [[ "$draw_pacing" == 1 || ( "$variant" == ball-game && "$frame_timeline" == 1 ) ]]; then
    frame_schedule_sources+=("$present_dir/draw_pacing.c")
fi
if [[ "$variant" == frame-replay || "$variant" == ball-game ]]; then
    frame_schedule_sources+=("$game_dir/probe/replay_begin_frame.c")
fi
verify() {
    printf '%s  %s\n' "$2" "$1" | sha256sum --check --status
}

fetch() {
    local url="$1" file="$2" digest="$3"
    if ! verify "$file" "$digest" 2>/dev/null; then
        curl -fsSL --retry 3 --retry-all-errors \
            --connect-timeout 15 --max-time 180 "$url" -o "$file.part"
        verify "$file.part" "$digest"
        mv -- "$file.part" "$file"
    fi
}

native_start=$EPOCHREALTIME
if [[ "$variant" == launcher && -n ${BAMBOO_FAST_CACHE:-} \
    && -z "$vulkan_driver_dir${BAMBOO_ANDROID_TURNIP_CACHE:-}" ]]; then
    native_inputs=("$BAMBOO_FAST_CACHE/tools" "$ndk/source.properties")
else
    unset BAMBOO_FAST_CACHE
    native_inputs=()
fi
mkdir -p "$output/lwjgl" "$output/classes"
if [[ "$native_probe" == 0 && "$variant" != launcher ]]; then
    fetch https://github.com/AngelAuraMC/Amethyst-Android/releases/download/1.1.7/Amethyst.apk \
        "$output/Amethyst-1.1.7.apk" \
        6b5579e93f50a62f4d96279683bb447325e5a4de9015deae787eee56c248211f
fi
fetch https://codeload.github.com/glfw/glfw/tar.gz/refs/tags/3.4 \
    "$output/glfw-3.4.tar.gz" c038d34200234d071fae9345bc455e4a8f2f544ab60150765d7704e08f3dac01

staging="$(mktemp -d "$output/build.XXXXXX")"
trap 'wait; rm -rf -- "$staging"' EXIT
mkdir -p "$staging/lib/arm64-v8a"
native="$staging/lib/arm64-v8a"
driver_pid=
if [[ "$variant" == launcher && -z "$vulkan_driver_dir" ]]; then
    (
        build_drivers() {
            timed probe.vulkan bash "$script_dir/sdl3/build-vulkan-probe-driver.sh" \
                "$turnip_cache" turnip
            timed probe.vulkan bash "$script_dir/sdl3/build-vulkan-probe-driver.sh" \
                "$turnip_cache" panvk
            vulkan_driver_config turnip
            timed probe.zink bash "$script_dir/sdl3/build-zink.sh" \
                "$turnip_cache/${archive_name%.tar.xz}" "$ndk" "$products"
            for driver_dir in "${vulkan_driver_dirs[@]}"; do
                stage_vulkan_driver "$driver_dir" "$products"
            done
        }
        # Include the checkout in the very first key, even on an empty cache.
        if [[ -n ${BAMBOO_FAST_CACHE:-} \
            && ! -f "$turnip_cache/libadrenotools/lib/linkernsbypass/LICENSE" ]]; then
            bash "$script_dir/sdl3/build-vulkan-probe-driver.sh" "$turnip_cache" turnip \
                --prepare-sources
        fi
        cached_stage drivers build_drivers "${native_inputs[@]}" "$script_dir/sdl3" \
            "$third_party/zink" "$game_dir/sdl3/vulkan_loader.c" \
            "$project_dir/test/android/native/c/zink_wsi_test.c" \
            "$turnip_cache/libadrenotools"
        stage_files "$products" "$native"
    ) &
    driver_pid=$!
fi
if [[ "$variant" == sdl3-vulkan && "${BAMBOO_VULKAN_PROBE_TEST_FEATURES:-0}" == 1 ]]; then
    for stage in vert frag; do
        "$ndk/shader-tools/linux-x86_64/glslc" --target-env=vulkan1.2 -O -mfmt=c \
            "$project_dir/test/android/native/shaders/sdl3_vulkan_probe.$stage" \
            -o "$staging/vulkan_probe_$stage.inc"
    done
fi
bindings=()
if [[ "$variant" == launcher ]]; then
    lwjgl_343="$output/lwjgl3-343"
    build_audio() {
        timed probe.openal bash "$script_dir/openal/build.sh" "$output/openal" "$ndk" "$products"
    }
    cached_stage openal build_audio "${native_inputs[@]}" \
        "$script_dir/openal" "$third_party/openal" "$game_dir/openal"
    stage_files "$products" "$native"

    build_bindings() {
        mkdir -p "$products/lib"
        fetch https://github.com/AngelAuraMC/Amethyst-Android/releases/download/1.1.7/Amethyst.apk \
            "$output/Amethyst-1.1.7.apk" \
            6b5579e93f50a62f4d96279683bb447325e5a4de9015deae787eee56c248211f
        timed probe.lwjgl3 bash "$script_dir/lwjgl3/build-native.sh" \
            "$lwjgl_343" "$ndk" "$lwjgl_343/native"
        bindings=(--built "$lwjgl_343/native")
        cp -R -- "$lwjgl_343/native/lwjgl3-notices" "$products/lib/"
        mkdir -p "$output/jna" "$products/lib/jna-notices"
        fetch https://codeload.github.com/java-native-access/jna/tar.gz/refs/tags/3.4.0 \
            "$output/jna/jna-3.4.0.tar.gz" \
            6dce5268fb8f2b5814bec9d27239161d892c68e2c812e094a785f27f9bd9c25f
        bash "$script_dir/jna/build-legacy-dispatch.sh" "$output/jna/jna-3.4.0.tar.gz" \
            "$ndk" "$lwjgl_343/libffi-build" "$products/lib"
        # Use the upstream Android binaries for the newer ABIs.
        while read -r version packaged digest; do
            aar="$output/jna/jna-$version.aar"
            bash "$script_dir/fetch-maven.sh" "net/java/dev/jna/jna/$version/jna-$version.aar" \
                "$aar" "$digest"
            unzip -p "$aar" jni/arm64-v8a/libjnidispatch.so > "$products/lib/$packaged"
        done <<'JNA_NATIVE'
4.4.0 libbamboo_jnidispatch_5_1.so 63d01d07a0c43fedbd2da7fede418c00bae613a85966c7ab30aa892db8664c4d
5.13.0 libbamboo_jnidispatch_6_1.so 3a03daf5a7212201c3a9b44f734dfc9babb3addcb5cbfa639f9f535e887925c0
5.17.0 libjnidispatch.so 4dbeffffa665d97ad5aa7eee297531d3c841a86716ab7f774fd6956422b3cf38
JNA_NATIVE
        unzip -p "$output/jna/jna-5.17.0.aar" classes.jar > "$staging/jna-notices.jar"
        unzip -p "$staging/jna-notices.jar" META-INF/LICENSE > "$products/lib/jna-notices/LICENSE"
        python3 "$script_dir/prepare-lwjgl-natives.py" launcher "$output/Amethyst-1.1.7.apk" \
            "$third_party/lwjgl/arm64-v8a" "$products/lib" "$products/lwjgl-natives.inc" \
            "${bindings[@]}" > "$products/legacy-name"
    }
    cached_stage bindings build_bindings \
        "${native_inputs[@]}" "$script_dir/lwjgl3" "$script_dir/jna" \
        "$script_dir/lwjgl2/cache.sh" "$script_dir/fetch-maven.sh" \
        "$script_dir/prepare-lwjgl-natives.py" \
        "$third_party/lwjgl" "$third_party/jna"
    stage_files "$products/lib" "$native"
    cp "$products/lwjgl-natives.inc" "$staging/"
    legacy_lwjgl_name=$(<"$products/legacy-name")
elif [[ "$native_probe" == 0 ]]; then
    python3 "$script_dir/prepare-lwjgl-natives.py" "$variant" "$output/Amethyst-1.1.7.apk" \
        "$third_party/lwjgl/arm64-v8a" "$native" "$staging/lwjgl-natives.inc"
fi
if [[ "$native_probe" == 0 ]]; then
    lwjgl_sources=("$host_dir/lwjgl_native.c")
fi
stage_end probe.native "$native_start"
glfw_start=$EPOCHREALTIME
glue="$ndk/sources/android/native_app_glue"
unpack_glfw() {
    tar -xf "$output/glfw-3.4.tar.gz" -C "$products"
    GIT_CEILING_DIRECTORIES="$products" git \
        -C "$products/glfw-3.4" apply "$third_party/glfw/glfw-android.patch"
}
cached_stage glfw unpack_glfw "$output/glfw-3.4.tar.gz" "$third_party/glfw/glfw-android.patch"
glfw="$staging/glfw-3.4"
ln -s "$products/glfw-3.4" "$glfw"
stage_end probe.glfw "$glfw_start"
glfw_sources=(context init input monitor platform vulkan window egl_context osmesa_context
    null_init null_monitor null_window null_joystick posix_time posix_module posix_thread)
glfw_sources=("${glfw_sources[@]/#/$glfw/src/}")
glfw_sources=("${glfw_sources[@]/%/.c}")

if [[ "$variant" == launcher || "$variant" == sdl3 || "$variant" == sdl3-vulkan ]]; then
    probe_flags+=(-DBAMBOO_ANDROID_SDL3=1)
    sdl="$output/sdl3"
    build_sdl() {
        timed probe.sdl3 bash "$script_dir/sdl3/build.sh" \
            "$sdl" "$ndk" "$glfw/include" "$sdl_vulkan" "$vulkan_game"
        cp -Lr "$sdl/include" "$sdl/libSDL3.a" "$sdl/LICENSE.txt" "$products/"
    }
    cached_stage sdl build_sdl "${native_inputs[@]}" \
        "$script_dir/sdl3" "$third_party/sdl3" "$host_dir/adpf.h" \
        "$third_party/glfw" "$game_dir/sdl3/video.c" "$host_dir/host.h" "$present_dir/frame_rates.h"
    if [[ -n ${BAMBOO_FAST_CACHE:-} ]]; then sdl="$products"; fi
    # Export SDL's C API for lwjgl-sdl without running SDLActivity's Java bootstrap.
    render_libraries+=(-I "$sdl/include" "-Wl,--version-script=$script_dir/sdl3/exports.map"
        "-Wl,--whole-archive" "$sdl/libSDL3.a" "-Wl,--no-whole-archive")
    install -Dm 644 "$sdl/LICENSE.txt" "$native/sdl3-notices/LICENSE.txt"
fi

if [[ "$swappy" == 1 ]]; then
    agdk="$output/swappy"
    build_swappy() {
        timed probe.swappy bash "$script_dir/swappy/build-swappy.sh" \
            "$agdk" "$sdk" "$ndk" "$products" \
            "" "$swappy_implementation" "$products/notices"
        cp -R "$agdk/include" "$products/"
    }
    cached_stage swappy build_swappy "${native_inputs[@]}" \
        "$script_dir/swappy" "$third_party/swappy"
    ln -s "$products/libswappy.so" "$native/"
    ln -s "$products/notices" "$staging/swappy-notices"
    if [[ -n ${BAMBOO_FAST_CACHE:-} ]]; then agdk="$products"; fi
    swappy_sources=("$game_dir/swappy/presentation.c")
    render_libraries+=(-I "$agdk/include" -L "$native" -lswappy)
fi
if [[ "$performance_tuner" == 1 ]]; then
    tuner_cache="$output/performance-tuner"
    bash "$script_dir/performance-tuner/prepare.sh" \
        "$tuner_cache" "$native" "$staging/performance-tuner"
    performance_tuner_sources=("$tuner_dir/performance_tuner.c")
    render_libraries=(-I "$tuner_cache/include" "${render_libraries[@]}" -L "$native" -ltuningfork)
fi

clang="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android29-clang"
legacy_gl=0
host_builder=("$clang")
if [[ "$variant" == launcher ]]; then
    legacy_gl=1
    legacy_objects=("$staging/legacy-gl.o")
    mkdir -p "$output/game-host"
    host_builder=(python3 "$script_dir/build-game-host.py" "$output/game-host" "$staging"
        "$game_dir/lwjgl2/compat" "$ndk" "$clang")
fi
timed probe.host "${host_builder[@]}" \
    -std=c11 -D_GNU_SOURCE '-D_GLFW_GLESV2_LIBRARY="libGLESv2.so"' \
    -DBAMBOO_VANILLA_QA="$vanilla" -DBAMBOO_ANDROID_LEGACY_GL="$legacy_gl" "${probe_flags[@]}" \
    -DBAMBOO_ANDROID_SWAPPY="$swappy" \
    -DBAMBOO_ANDROID_DEADLINE_PACING="$deadline_pacing" \
    -DBAMBOO_ANDROID_DRAW_PACING="$draw_pacing" \
    -DBAMBOO_ANDROID_FRAME_TIMELINE="$frame_timeline" \
    -DBAMBOO_ANDROID_PERFORMANCE_TUNER="$performance_tuner" \
    "-DBAMBOO_ANDROID_FRAME_BASELINE=\"$frame_baseline\"" \
    '-D_GLFW_OPENGL_LIBRARY=bamboo_glfw_egl_library()' -O3 -flto=thin \
    -ffunction-sections -fdata-sections \
    -Wall -Wextra -Wno-unused-parameter \
    "-ffile-prefix-map=$glfw=glfw-3.4" \
    -fPIC -shared -I "$glue" -I "$glfw/src" -I "$glfw/include" \
    -I "$staging" -I "$host_dir" -I "$present_dir" -I "$frame_context_dir" -I "$tuner_dir" \
    "$host_dir/activity.c" "$host_dir/adpf.c" \
    "$host_dir/renderer.c" "$host_dir/display.c" "$host_dir/jvm.c" "$host_dir/window.c" \
    "$host_dir/thread_sched.c" "$host_dir/jvm_tuning.c" \
    "$host_dir/startup.c" "$host_dir/runtime_diagnostics.c" "$launch_source" "${probe_sources[@]}" \
    "${lwjgl_sources[@]}" \
    "$present_dir/controller.c" "$present_dir/fps_pacer.c" "$present_dir/presenter.c" \
    "$present_dir/present_timing.c" "$present_dir/frame_rates.c" "${frame_schedule_sources[@]}" \
    "$frame_context_dir/frame_timeline.c" "$host_dir/touch.c" "$host_dir/input_dispatch.c" \
    "$host_dir/event_wait.c" \
    "$glue/android_native_app_glue.c" \
    "${swappy_sources[@]}" "${performance_tuner_sources[@]}" "${vulkan_sources[@]}" \
    "${glfw_sources[@]}" -Wl,--gc-sections,--no-undefined,-soname,libbamboo_game.so \
    -landroid -llog -ldl -lm -lEGL \
    "${legacy_objects[@]}" "${render_libraries[@]}" -o "$native/libbamboo_game.so"
"$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip" \
    --strip-unneeded "$native/libbamboo_game.so"
if [[ "$variant" == surface ]]; then
    bash "$script_dir/fetch-maven.sh" org/lwjgl/lwjgl/3.4.1/lwjgl-3.4.1.jar \
        "$output/lwjgl/lwjgl-3.4.1.jar" \
        9b1c3a3a078c2377219ecb8a2662730b3dece07c10592cf1d12f957286037b69
    bash "$script_dir/fetch-maven.sh" org/lwjgl/lwjgl-glfw/3.4.1/lwjgl-glfw-3.4.1.jar \
        "$output/lwjgl/lwjgl-glfw-3.4.1.jar" \
        c2d93964f0a8b2a846708c7fb1b0a095e7d79dce8ea4c543969ffef508027190
    classpath="$output/lwjgl/lwjgl-3.4.1.jar:$output/lwjgl/lwjgl-glfw-3.4.1.jar"
    javac --release 17 -cp "$classpath" \
        -d "$output/classes" "$project_dir/test/android/java/SurfaceProbe.java"
    jar --create --file "$output/probe.jar" -C "$output/classes" .
fi

mg="$output/mobilegl-qa"
mkdir -p "$mg"
mg="$(cd -- "$mg" && pwd -P)"
mkdir -p "$native/mobilegl-notices"
if [[ "$variant" == embedded-session ]]; then
    mkdir -p "$staging/session-classes"
    javac --release 17 -d "$staging/session-classes" \
        "$project_dir/test/android/java/EmbeddedSession.java"
    jar --create --file "$output/embedded-session.jar" -C "$staging/session-classes" .
elif [[ "$variant" != sdl3-vulkan && "$hooked_mobilegl" == 1 ]]; then
    build_mobilegl() {
        timed probe.mobilegl bash "$script_dir/mobilegl/build-mobilegl.sh" "$mg" "$ndk" "$products"
    }
    if [[ -n ${BAMBOO_MGL_ARCHIVE:-}${BAMBOO_MGL_SHA256:-} ]]; then
        # A local candidate must be verified on every invocation.
        products="$staging/products-mobilegl"
        build_mobilegl
    else
        cached_stage "mobilegl-$frame_timeline" build_mobilegl "${native_inputs[@]}" \
            "$script_dir/mobilegl" "$script_dir/runtime-release.sh" \
            "$script_dir/runtime-releases.sha256"
    fi
    rmdir "$native/mobilegl-notices"
    stage_files "$products" "$native"
elif [[ "$variant" != sdl3-vulkan ]]; then
    release=v26.11-alpha.1
    apk="$mg/MobileGL-plugin-$release.apk"
    source="$mg/MobileGL-$release.tar.gz"
    # The release asset matches run 44864389283's release artifact by SHA-256.
    plugin_url="https://github.com/MobileGL-Dev/MobileGL/releases/download/$release"
    fetch "$plugin_url/MobileGL-plugin-$release.apk" \
        "$apk" 9ac56df165fd651c84a393744b7f744e5444c95440f6055538eb82e024b892cc
    fetch "https://codeload.github.com/MobileGL-Dev/MobileGL/tar.gz/refs/tags/$release" \
        "$source" 02337a30681f398beaca76970c341bb0cd9f31a6cb0a763f8b1f9463e8e51da7
    for library in MobileGL MobileGLServer; do
        unzip -p "$apk" "lib/arm64-v8a/lib$library.so" > "$native/lib$library.so"
    done
    for notice in LICENSE COPYING COPYING.LESSER README.md; do
        tar -xOf "$source" "MobileGL-${release#v}/$notice" > "$native/mobilegl-notices/$notice"
    done
    printf '%s\n' \
        https://github.com/MobileGL-Dev/MobileGL/commit/9df3600f878b2059012b4057bcb560daba816f06 \
        https://github.com/MobileGL-Dev/MobileGL/actions/runs/44864389283/artifacts/14693160770 \
        "https://github.com/MobileGL-Dev/MobileGL/releases/tag/$release" \
        > "$native/mobilegl-notices/SOURCE.txt"
fi
if [[ -n ${driver_pid:-} ]]; then
    wait "$driver_pid"
    vulkan_driver_dirs=()
fi
for driver_dir in "${vulkan_driver_dirs[@]}"; do
    stage_vulkan_driver "$driver_dir" "$native"
done

if [[ "$variant" == launcher ]]; then
    legacy_start=$EPOCHREALTIME
    lwjgl2="$output/lwjgl2"
    mkdir -p "$lwjgl2"
    fetch https://codeload.github.com/LWJGL/lwjgl/tar.gz/e4b098c5e20b9f4465e3a5efc34cc40684df259d \
        "$lwjgl2/upstream.tar.gz" 96d10e45502e54357b12b1f604c6345c67fb24680442fa6e22a469467d3d7eb2
    stock="$lwjgl2/lwjgl-2.9.4-nightly-20150209.jar"
    lwjgl_url=https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl/2.9.4-nightly-20150209
    fetch "$lwjgl_url/lwjgl-2.9.4-nightly-20150209.jar" \
        "$stock" 833e721817f70d1445eec13d8ce5a86e12af70efac5014356302e2bbc68b3fe2
    source "$script_dir/lwjgl2/cache.sh"
    # GLFW is unpacked into a random staging directory. Hash relative paths.
    inputs=$(
        set -e
        sha256sum "$script_dir/lwjgl2/build-native.sh" "$lwjgl2/upstream.tar.gz" "$stock" \
            "$third_party/lwjgl2/native-only-generator.patch" "$game_dir/lwjgl2/window_jni.c" \
            "$host_dir/host.h" "$ndk/source.properties"
        # Shared linking depends on the SONAME and exported ABI, not code
        # addresses or function lengths. Keep object/TLS sizes and versions.
        LC_ALL=C readelf -Wd "$native/libbamboo_game.so" | grep SONAME
        LC_ALL=C readelf -W --dyn-syms "$native/libbamboo_game.so" |
            awk '$7 != "UND" && $1 ~ /^[0-9]+:$/ {
                print $4, $5, $6, $8, ($4 == "FUNC" ? "-" : $3)}' |
            LC_ALL=C sort
        if [[ -n ${BAMBOO_FAST_CACHE:-} ]]; then cat "$BAMBOO_FAST_CACHE/tools"; fi
        (cd "$glfw/include" && sha256sum GLFW/*.h)
        "$clang" --version
    )
    if lwjgl_cache_lookup "$lwjgl2/cache" native "$inputs" "$legacy_lwjgl_name" "$clang"; then
        install -m 644 "$entry/$legacy_lwjgl_name" "$entry/LWJGL2-LICENSE.txt" "$native/"
    else
        bash "$script_dir/lwjgl2/build-native.sh" \
            "$lwjgl2/upstream.tar.gz" "$stock" "$glfw/include" \
            "$clang" "$native" "$legacy_lwjgl_name"
        lwjgl_cache_store "$native/$legacy_lwjgl_name" "$native/LWJGL2-LICENSE.txt"
    fi
    install -m 644 "$native/LWJGL2-LICENSE.txt" "$lwjgl2/LWJGL2-LICENSE.txt"
    asm="$output/asm-9.6.jar"
    fetch https://libraries.minecraft.net/org/ow2/asm/asm/9.6/asm-9.6.jar \
        "$asm" 3c6fac2424db3d4a853b669f4e3d1d9c3c552235e19a319673f887083c2303a1
    while read -r version digest; do
        oshi="$output/oshi-core-$version.jar"
        oshi_url="https://libraries.minecraft.net/com/github/oshi/oshi-core/$version"
        fetch "$oshi_url/oshi-core-$version.jar" "$oshi" "$digest"
        inputs=$(sha256sum "$oshi" "$asm" "$java_dir/tools/PatchOshi.java" \
            "$java_dir/dev/bamboo/game/AndroidHardware.java" "$third_party/oshi/OSHI-LICENSE")
        if lwjgl_cache_lookup "$lwjgl2/cache" "oshi-$version" "$inputs"; then
            install -C -m 644 "$entry/oshi-android-$version.jar" "$output/"
            continue
        fi
        if [[ ! -d "$staging/hardware-tools" ]]; then
            mkdir -p "$staging/hardware-tools"
            javac --release 17 -cp "$asm" \
                -d "$staging/hardware-tools" "$java_dir/tools/PatchOshi.java"
        fi
        classes="$staging/oshi-$version"
        mkdir -p "$classes/META-INF"
        javac --release 8 -cp "$oshi" -d "$classes" "$java_dir/dev/bamboo/game/AndroidHardware.java"
        java -cp "$asm:$staging/hardware-tools" PatchOshi "$oshi" "$classes"
        install -m 644 "$third_party/oshi/OSHI-LICENSE" "$classes/META-INF/OSHI-LICENSE"
        jar --create --date=2000-01-01T00:00:00Z \
            --file "$staging/oshi-android-$version.jar" -C "$classes" .
        lwjgl_cache_store "$staging/oshi-android-$version.jar"
        mv -- "$staging/oshi-android-$version.jar" "$output/"
    done <<'OSHI_OVERLAYS'
6.4.5 7e634fb57b8763b7803d5f9caaed46d19c3bdbe81ddd8a93e61528c700cdc09e
6.6.5 ec2afad57aca1d362c3b313c258aa9f66b517a28c60162a70d5fab3ae1659288
OSHI_OVERLAYS
    stage_end probe.lwjgl2 "$legacy_start"
    mkdir -p "${3:?pass the launcher native output directory}"
    for lib in "$native"/*.so; do
        if [[ -n ${BAMBOO_FAST_CACHE:-} && -L "$lib" ]]; then
            ln -s "$(readlink -f "$lib")" "$3/${lib##*/}"
        else
            install -m 644 "$lib" "$3/"
        fi
    done
    install -D -m 644 -t "$3/mobilegl-notices" "$native/mobilegl-notices/"*
    install -D -m 644 -t "$3/lwjgl3-notices" "$native/lwjgl3-notices/"*
    install -D -m 644 -t "$3/openal-notices" "$native/openal-notices/"*
    install -D -m 644 -t "$3/jna-notices" "$native/jna-notices/"*
    install -D -m 644 -t "$3/sdl3-notices" "$native/sdl3-notices/"*
    if [[ "$vulkan_game" == ON ]]; then
        install -D -m 644 -t "$3/vulkan-notices" "$native/vulkan-notices/"*
    fi
    if [[ "$swappy" == 1 ]]; then
        install -D -m 644 -t "$3/swappy-notices" "$staging/swappy-notices"/*
    fi
    if [[ "$launcher_filament" == 1 ]]; then
        install -D -m 644 "$third_party/filament/FILAMENT-LICENSE" "$3/filament-notices/LICENSE"
        install -D -m 644 "$third_party/filament/FILAMENT-NOTICE" "$3/filament-notices/NOTICE"
    fi
    if [[ "$performance_tuner" == 1 ]]; then
        cp -R -- "$staging/performance-tuner" "$3/"
    fi
    exit 0
fi

android_jar="$sdk/platforms/android-34/android.jar"
mkdir -p "$staging/classes"
manifest="$game_dir/probe/AndroidManifest.xml"
filament_notices=()
if [[ "$variant" == ball-game ]]; then
    sed 's/android:label="Bamboo Game Runtime"/android:label="Bamboo 3D Ball"/' \
        "$manifest" > "$staging/AndroidManifest.xml"
    manifest="$staging/AndroidManifest.xml"
    filament_notices=("$third_party/filament/FILAMENT-LICENSE" \
        "$third_party/filament/FILAMENT-NOTICE")
elif [[ "$variant" == embedded-session ]]; then
    sed -e '/android:process=":game"/d' \
        -e '/android:allowNativeHeapPointerTagging="false"/d' \
        -e 's/android:label="Bamboo Game Runtime"/android:label="Bamboo Embedded Session Test"/' \
        "$manifest" > "$staging/AndroidManifest.xml"
    manifest="$staging/AndroidManifest.xml"
fi
"$tools/aapt2" compile --dir "$android_dir/res" -o "$staging/resources.zip"
"$tools/aapt2" link -I "$android_jar" --manifest "$manifest" "${manifest_args[@]}" \
    --custom-package com.eurya0x13.bamboo.launcher --java "$staging/generated" \
    "$staging/resources.zip" -o "$staging/unsigned.apk"
javac --release 8 -cp "$android_jar" -d "$staging/classes" \
    "$staging/generated/com/eurya0x13/bamboo/launcher/R.java" \
    "$java_dir/dev/bamboo/game/GameActivity.java" "$java_dir/dev/bamboo/game/StartupPanel.java" \
    "$java_dir/dev/bamboo/game/GamePerformanceManager.java" \
    "$java_dir/dev/bamboo/game/CapturePermission.java" \
    "$java_dir/dev/bamboo/game/OpenALOutput.java" \
    "$java_dir/dev/bamboo/game/GameTextInput.java" \
    "$java_dir/dev/bamboo/game/GameInputControls.java" \
    "$java_dir/dev/bamboo/game/GameEditConnection.java" \
    "$java_dir/dev/bamboo/game/ExternalInput.java" \
    "$java_dir/dev/bamboo/game/GameInputKeys.java" \
    "$java_dir/dev/bamboo/game/ControlProfile.java" \
    "$java_dir/dev/bamboo/game/ControlOverlayView.java" \
    "$java_dir/dev/bamboo/game/Motion.java" \
    "$java_dir/dev/bamboo/game/ControlSurface.java" \
    "$java_dir/dev/bamboo/game/GameSettingsPanel.java" \
    "$java_dir/dev/bamboo/game/ControlEditorPanel.java" \
    "$java_dir/dev/bamboo/game/LayoutEditorActivity.java" \
    "$java_dir/dev/bamboo/game/FrameRateHud.java"
mapfile -d '' classes < <(find "$staging/classes" -name '*.class' -print0)
"$tools/d8" --min-api 29 --lib "$android_jar" --output "$staging" "${classes[@]}"
python3 - "$staging" "$native/mobilegl-notices" "${filament_notices[@]}" <<'PY'
from pathlib import Path
import sys
from zipfile import ZIP_STORED, ZipFile

staging, notices, *filament_notices = map(Path, sys.argv[1:])
with ZipFile(staging / "unsigned.apk", "a", ZIP_STORED) as apk:
    apk.write(staging / "classes.dex", "classes.dex")
    for library in (staging / "lib/arm64-v8a").glob("*.so"):
        apk.write(library, library.relative_to(staging))
    swappy = staging / "swappy-notices"
    if swappy.is_dir():
        for notice in swappy.iterdir():
            apk.write(notice, "assets/licenses/swappy/" + notice.name)
    sdl_license = staging / "lib/arm64-v8a/sdl3-notices/LICENSE.txt"
    if sdl_license.is_file():
        apk.write(sdl_license, "assets/licenses/sdl3/LICENSE.txt")
    for notice in sorted(notices.iterdir()):
        if notice.is_file():
            apk.write(notice, "assets/licenses/mobilegl/" + notice.name)
    for notice in sorted((staging / "lib/arm64-v8a/vulkan-notices").glob("*")):
        apk.write(notice, "assets/licenses/vulkan/" + notice.name)
    for notice in filament_notices:
        apk.write(notice, "assets/licenses/filament/" + notice.name.removeprefix("FILAMENT-"))
PY

key="$output/probe.jks"
if [[ ! -f "$key" ]]; then
    keytool -genkeypair -keystore "$key" -storepass android -keypass android -alias bamboo-probe \
        -keyalg RSA -keysize 2048 -validity 3650 -dname 'CN=Bamboo Game Validation'
fi
"$tools/zipalign" -P 16 -f 4 "$staging/unsigned.apk" "$staging/aligned.apk"
"$tools/apksigner" sign --v4-signing-enabled false --ks "$key" --ks-pass pass:android \
    --out "$staging/probe.apk" "$staging/aligned.apk"
"$tools/apksigner" verify "$staging/probe.apk"
mv -- "$staging/probe.apk" "$output/$apk_name"
printf '%s\n' "$output/$apk_name"
