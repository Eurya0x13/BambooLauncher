#!/usr/bin/env bash
# Copyright (c) 2026 eurya0x13
set -euo pipefail

profile=
release_tag=
if [[ "${1:-}" == --profile ]]; then
    profile="${2:-}"
    case "$profile" in
        fast|release) shift 2 ;;
        *) echo 'Expected --profile fast or --profile release' >&2; exit 2 ;;
    esac
fi
if [[ "${1:-}" == --release ]]; then
    release_tag="${2:?pass a release tag}"
    shift 2
fi

script_dir="$(cd -- "$(dirname -- "$0")" && pwd)"
project_dir="$(cd -- "$script_dir/../.." && pwd)"
source "$script_dir/build-timing.sh"
source "$script_dir/build-cache.sh"
android_dir="$project_dir/android"
launcher_sources="$android_dir/launcher"
java_sources="$android_dir/java"
probe_dir="$(cd -- "${1:?pass the prepared Android validation directory}" && pwd)"
glibc_worker_source="${2:-}"
sdk_dir="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Android/Sdk}}"
ndk_dir="${ANDROID_NDK_HOME:-$sdk_dir/ndk/30.0.16138531}"
ndk_bin="$ndk_dir/toolchains/llvm/prebuilt/linux-x86_64/bin"
build_tools="$sdk_dir/build-tools/36.0.0"
android_jar="$sdk_dir/platforms/android-34/android.jar"
mobile="$probe_dir/gpui-mobile"
java_host="$mobile/example/android/gradle/app/src/main/java/dev/gpui/mobile"
apk_dir="$probe_dir/apk"
frame_baseline="${BAMBOO_ANDROID_FRAME_BASELINE:-}"
frame_timeline="${BAMBOO_ANDROID_FRAME_TIMELINE:-0}"
fence_trace="${BAMBOO_ANDROID_FENCE_TRACE:-0}"
case "$fence_trace" in
    0) ;;
    1) if [[ "$frame_baseline" != swappy-upstream || "$frame_timeline" != 1 ]]; then
           echo 'Fence observations require swappy-upstream and frame timeline enabled.' >&2
           exit 2
       fi ;;
    *) echo 'BAMBOO_ANDROID_FENCE_TRACE must be 0 or 1' >&2; exit 2 ;;
esac
fence_status=${BAMBOO_ANDROID_FENCE_STATUS:-0}
case "$fence_status" in
    0) ;;
    1) if [[ "$frame_baseline" != swappy-upstream \
        || "$frame_timeline" != 1 || "$fence_trace" != 0 ]]; then
           echo 'Fence status requires an upstream frame-timeline build without fence tracing.' >&2
           exit 2
       fi ;;
    *) echo 'BAMBOO_ANDROID_FENCE_STATUS must be 0 or 1' >&2; exit 2 ;;
esac
performance_tuner="${BAMBOO_ANDROID_PERFORMANCE_TUNER:-0}"
case "$frame_baseline" in
    ''|system-egl|swappy-upstream|swappy-bamboo) ;;
    *) printf 'Unknown Android frame baseline: %s\n' "$frame_baseline" >&2; exit 2 ;;
esac
variant_flags="$frame_timeline$fence_trace$fence_status$performance_tuner"
variant_flags+="${BAMBOO_ANDROID_FILAMENT_PACING:-0}"
if [[ -n "$release_tag$frame_baseline${BAMBOO_ANDROID_SWAPPY:-}" ||
      "$variant_flags" != 00000 ]]; then
    if [[ "$profile" == fast ]]; then
        echo 'Publishing and performance probes require the release profile.' >&2
        exit 2
    fi
    profile=release
fi
profile=${profile:-fast}
cargo_profile=(--profile fast)
if [[ "$profile" == release ]]; then
    cargo_profile=(--release)
    export CARGO_PROFILE_RELEASE_DEBUG=2 CARGO_PROFILE_RELEASE_STRIP=none
fi
# Cargo run exports metadata for the wrapper itself. ring tracks these
# variables, so forwarding them invalidates an otherwise identical manual build.
unset CARGO_MANIFEST_DIR CARGO_MANIFEST_PATH CARGO_CRATE_NAME CARGO_BIN_NAME "${!CARGO_PKG_@}"
unset BAMBOO_FAST_CACHE
exec {validation_lock}>"$probe_dir/build.lock"
flock "$validation_lock"
staging="$(mktemp -d "$apk_dir/build.XXXXXX")"
trap 'rm -rf -- "$staging"' EXIT
manifest="$android_dir/AndroidManifest.xml"
if [[ -n "$release_tag" ]]; then
    publish_flags="$glibc_worker_source$frame_baseline${BAMBOO_VULKAN_PROBE_DRIVER_DIR:-}"
    publish_flags+="${BAMBOO_ANDROID_SWAPPY:-}"
    publish_flags+="${BAMBOO_MGL_ARCHIVE:-}${BAMBOO_MGL_SHA256:-}"
    if [[ -n "$publish_flags" || "$variant_flags" != 00000 ]]; then
        echo 'Cannot publish a probe variant.' >&2
        exit 2
    fi
    manifest="$staging/AndroidManifest.xml"
    python3 "$script_dir/release_manifest.py" "$release_tag" "$manifest"
    signing_key="${BAMBOO_ANDROID_KEYSTORE:?missing release keystore}"
    signing_alias="${BAMBOO_ANDROID_KEY_ALIAS:?missing release alias}"
    if [[ ! -f "$signing_key" || "$signing_key" -ef "$apk_dir/validation.jks" ]]; then
        echo 'A dedicated release keystore is required.' >&2
        exit 2
    fi
    # Do not pass signing passwords to Cargo or third-party build scripts.
    store_pass="${BAMBOO_ANDROID_STORE_PASSWORD:?missing keystore password}"
    key_pass="${BAMBOO_ANDROID_KEY_PASSWORD:?missing key password}"
    unset BAMBOO_ANDROID_STORE_PASSWORD BAMBOO_ANDROID_KEY_PASSWORD
fi
gpui_patches="$android_dir/third_party/gpui-mobile"
apply_mobile_patches() (
    cd -- "$1"
    local name patch upgrade="$gpui_patches/gpui-mobile-gpui-0.3.14.patch"
    local -a flags
    for name in gpui-0.3.12 inline-ime first-present document-tree looper-wake gpui-0.3.14 \
            system-back touch; do
        patch="$gpui_patches/gpui-mobile-$name.patch"
        flags=()
        if [[ "$name" == gpui-0.3.12 ]] &&
            git apply --unidiff-zero --reverse --check "$upgrade" 2>/dev/null; then
            continue
        fi
        if [[ "$patch" == "$upgrade" ]]; then
            flags=(--unidiff-zero)
        fi
        if ! git apply "${flags[@]}" --reverse --check "$patch" 2>/dev/null; then
            git apply "${flags[@]}" "$patch"
        fi
    done
)

# Only migrate files identical to the previous validation checkout. Never reset local edits.
migrate_mobile_input() (
    cd -- "$mobile"
    local revision=7548ebc4b24f00494af9976af8852c7163ded9ce
    local old=eb1c9b99ee8672210a4fd82680c349481de10a27cb957ec06113db8aebf5a2fb
    local clean="$staging/mobile-input" path
    local java=example/android/gradle/app/src/main/java/dev/gpui/mobile
    local -a files=("$java/GpuiInputActivity.java" src/android/{jni,text_input,window}.rs)
    if [[ "$(git rev-parse HEAD)" != "$revision" ||
            "$(sha256sum "${files[@]}" | sha256sum)" != "$old  -" ]]; then
        echo "Unrecognized GPUI input changes in $mobile. Preserving local files." >&2
        exit 1
    fi
    mkdir "$clean"
    git archive "$revision" Cargo.toml src/android "$java" | tar -x -C "$clean"
    GIT_CEILING_DIRECTORIES="$staging" apply_mobile_patches "$clean"
    for path in "${files[@]}"; do
        mv -- "$clean/$path" "$path"
    done
)

ime_patch="$gpui_patches/gpui-mobile-inline-ime.patch"
if ! git -C "$mobile" apply --reverse --check "$ime_patch" 2>/dev/null &&
    ! git -C "$mobile" apply --check "$ime_patch" 2>/dev/null; then
    migrate_mobile_input
fi
python3 -B "$project_dir/scripts/build-platform/prepare.py"
apply_mobile_patches "$mobile"

launcher="$probe_dir/launcher"
mkdir -p -- "$launcher"
python3 - "$launcher_sources/launcher.Cargo.toml" "$launcher/Cargo.toml" "$project_dir" <<'PY'
import json
from pathlib import Path
import sys
from tempfile import NamedTemporaryFile

template, destination = map(Path, sys.argv[1:3])
project = json.dumps(sys.argv[3], ensure_ascii=False)[1:-1]
content = template.read_text(encoding="utf-8").replace("@PROJECT_ROOT@", project)
if not destination.is_file() or destination.read_text(encoding="utf-8") != content:
    with NamedTemporaryFile("w", encoding="utf-8", dir=destination.parent, delete=False) as output:
        output.write(content)
    Path(output.name).replace(destination)
PY

target=aarch64-linux-android
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$project_dir/target}"
export CC_aarch64_linux_android="$ndk_bin/aarch64-linux-android29-clang"
export CXX_aarch64_linux_android="$ndk_bin/aarch64-linux-android29-clang++"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export AR_aarch64_linux_android="$ndk_bin/llvm-ar"
mkdir -p "$staging/classes" "$staging/lib/arm64-v8a"
game_assets="$probe_dir/game-assets"
if [[ "$profile" == fast ]]; then
    export BAMBOO_FAST_CACHE="$probe_dir/fast-cache"
    mkdir -p "$BAMBOO_FAST_CACHE"
    tool_start=$EPOCHREALTIME
    # Tool identities shared by the background producers. Hash executables
    # and SDK metadata once, even for an in-place toolchain update.
    python3 "$script_dir/build_cache.py" tools "$ndk_dir/source.properties" "$ndk_dir/build/cmake" \
        "$ndk_bin/"{aarch64-linux-android29-clang,clang,ld.lld,llvm-strip} \
        "$(command -v java)" "$(command -v jar)" \
        "$(dirname "$(readlink -f "$(command -v javac)")")/../release" > "$BAMBOO_FAST_CACHE/tools"
    stage_end toolchain "$tool_start"
fi
BAMBOO_TOOLS="${BAMBOO_FAST_CACHE:-$staging}/tools"
read -r rust_jobs native_jobs room_jobs < <(python3 "$script_dir/build_cache.py" jobs)
export BAMBOO_ANDROID_BUILD_JOBS=${BAMBOO_ANDROID_BUILD_JOBS:-$native_jobs}
if [[ ${BAMBOO_BUILD_TIMING:-0} == 1 ]]; then
    printf 'parallelism: launcher=%s native/branch=%s room=%s\n' \
        "${CARGO_BUILD_JOBS:-$rust_jobs}" "$BAMBOO_ANDROID_BUILD_JOBS" \
        "${CARGO_BUILD_JOBS:-$room_jobs}"
fi
# Independent build steps. Join every writer before packaging or cleanup,
# including when the foreground Java build fails.
background=()
trap 'wait; rm -rf -- "$staging"' EXIT
# Keep the nightly LTO build out of the parallel compiler group. Its
# verified library cache makes this a short check during local iteration.
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$room_jobs}" \
CARGO_PROFILE_RELEASE_DEBUG=2 CARGO_PROFILE_RELEASE_STRIP=none \
timed prepare-terracotta bash "$script_dir/prepare-terracotta.sh" \
    "$game_assets" "$staging/lib/arm64-v8a" "$ndk_dir"
cargo_command=(cargo)
if [[ ${BAMBOO_BUILD_TIMING:-0} == 1 ]]; then
    cargo_profile+=(--timings)
    cargo_command=(python3 "$script_dir/build_timing.py" cargo)
fi
timed cargo "${cargo_command[@]}" build --manifest-path "$launcher/Cargo.toml" --lib \
    --target "$target" "${cargo_profile[@]}" -j "${CARGO_BUILD_JOBS:-$rust_jobs}" &
background+=("$!")
(
    timed build-probe bash "$script_dir/build-probe.sh" \
        "$game_assets" launcher "$staging/lib/arm64-v8a"
) &
background+=("$!")
(
    timed prepare-runtimes bash "$script_dir/prepare-runtimes.sh" "$game_assets/runtimes"
    build_agent() {
        timed build-terrain bash "$script_dir/build-terrain.sh" \
            "$game_assets" "$products/bamboo-terrain.jar"
    }
    cached_stage agent build_agent "$BAMBOO_TOOLS" "$script_dir/build-terrain.sh" \
        "$project_dir/scripts/core/build-minecraft-agent.py" "$project_dir/core/java" \
        "$java_sources/dev/bamboo/"{agent,input,startup,terrain}
    stage_files "$products" "$staging"
) &
background+=("$!")
# The bundled Android Java 25 libjvm links against the NDK C++ runtime.
ndk_cxx="$ndk_bin/../sysroot/usr/lib/$target/libc++_shared.so"
strip_cxx_runtime() {
    timed llvm-strip.cxx "$ndk_bin/llvm-strip" --strip-unneeded \
        -o "$products/libc++_shared.so" "$ndk_cxx"
    chmod 644 "$products/libc++_shared.so"
}
cached_stage cxx_runtime strip_cxx_runtime "$BAMBOO_TOOLS" "$ndk_cxx"
ln -s "$products/libc++_shared.so" "$staging/lib/arm64-v8a/libc++_shared.so"
build_processor() {
    timed java_processor "$CC_aarch64_linux_android" -O2 -fPIE -pie "-Wl,-rpath,\$ORIGIN" \
        "$android_dir/game/host/java_processor.c" "$android_dir/game/host/jvm.c" \
        -landroid -llog -ldl -o "$products/libbamboo_java_processor.so"
    "$ndk_bin/llvm-strip" --strip-unneeded "$products/libbamboo_java_processor.so"
}
cached_stage processor build_processor "$BAMBOO_TOOLS" \
    "$android_dir/game/host/"{host.h,java_processor.c,jvm.c}
stage_files "$products" "$staging/lib/arm64-v8a"
probe=0
if [[ -n "$glibc_worker_source" ]]; then
    probe=1
fi
build_bridge() {
    timed glibc-worker bash "$script_dir/glibc-worker/prepare.sh" \
        "$glibc_worker_source" "$game_assets" "$products" "$ndk_dir" "$probe"
    timed llvm-strip.bridge "$ndk_bin/llvm-strip" --strip-unneeded \
        "$products/lib/arm64-v8a/"*.so
    rm -rf "$products"/{borrowed,glibc-worker-native-classes,glibc-worker-native-host}
}
if [[ -n ${BAMBOO_FAST_CACHE:-} \
    && -z "$glibc_worker_source${BAMBOO_GLIBC_WORKER_SOURCE:-}${BAMBOO_ANDROID_JNI_SDK:-}" ]]; then
    source "$script_dir/runtime-release.sh"
    runtime_release glibc-worker "${BAMBOO_GLIBC_WORKER_RELEASE:-}" \
        "${BAMBOO_GLIBC_WORKER_SHA256:-}"
    printf '%s\n' "$release_url" "$release_hash" > "$BAMBOO_FAST_CACHE/sdk"
    cached_stage bridge build_bridge "$BAMBOO_TOOLS" \
        "$BAMBOO_FAST_CACHE/sdk" "$script_dir/glibc-worker" \
        "$script_dir/runtime-release.sh" "$android_dir/game/glibc-worker" "$project_dir/LICENSE" \
        "$java_sources/dev/bamboo/game/"{GlibcWorker,GuestModImages}.java
    stage_files "$products/lib/arm64-v8a" "$staging/lib/arm64-v8a"
    ln -s "$products/"{glibc-licenses,glibc-worker-native.jar} "$staging/"
else
    bridge_stage="$staging/bridge"
    timed glibc-worker bash "$script_dir/glibc-worker/prepare.sh" \
        "$glibc_worker_source" "$game_assets" "$bridge_stage" "$ndk_dir" "$probe"
    timed llvm-strip.bridge "$ndk_bin/llvm-strip" --strip-unneeded \
        "$bridge_stage/lib/arm64-v8a/"*.so
    stage_files "$bridge_stage/lib/arm64-v8a" "$staging/lib/arm64-v8a"
    ln -s "$bridge_stage/"{glibc-licenses,glibc-worker-native.jar} "$staging/"
    if [[ -f "$bridge_stage/glibc-worker-probe.jar" ]]; then
        ln -s "$bridge_stage/glibc-worker-probe.jar" "$staging/"
    fi
fi
build_resources() {
    timed aapt2.compile "$build_tools/aapt2" compile \
        --dir "$android_dir/res" -o "$products/resources.zip"
    timed aapt2.link "$build_tools/aapt2" link -I "$android_jar" --manifest "$manifest" \
        --java "$products/generated" "$products/resources.zip" -o "$products/unsigned.apk"
}
cached_stage resources build_resources \
    "$android_dir/res" "$manifest" "$build_tools/aapt2" "$android_jar"
# Packaging appends entries. Never mutate the cached aapt2 output.
cp "$products/unsigned.apk" "$staging/"
room_package=com/eurya0x13/bamboo/launcher
resources="$products"
java_inputs=(
    "$java_sources/$room_package/DownloadLifecycle.java"
    "$java_sources/$room_package/UpdatePolicy.java" \
        "$java_sources/$room_package/UpdateInstaller.java"
    "$java_sources/$room_package/DownloadService.java"
    "$java_sources/$room_package/RoomService.java" "$java_sources/$room_package/RoomConnection.java"
    "$java_sources/$room_package/IslandMotion.java"
    "$java_sources/com/eurya0x13/bamboo/launcher/LauncherActivity.java"
    "$java_sources/dev/bamboo/game/GameActivity.java"
    "$java_sources/dev/bamboo/game/GamePerformanceManager.java"
    "$java_sources/dev/bamboo/game/CapturePermission.java"
    "$java_sources/dev/bamboo/game/OpenALOutput.java"
    "$java_sources/dev/bamboo/game/StartupPanel.java"
    "$java_sources/dev/bamboo/game/GameTextInput.java"
    "$java_sources/dev/bamboo/game/GameInputControls.java"
    "$java_sources/dev/bamboo/game/GameEditConnection.java"
    "$java_sources/dev/bamboo/game/ExternalInput.java"
    "$java_sources/dev/bamboo/game/GameInputKeys.java"
    "$java_sources/dev/bamboo/game/ControlProfile.java"
    "$java_sources/dev/bamboo/game/ControlOverlayView.java"
    "$java_sources/dev/bamboo/game/Motion.java"
    "$java_sources/dev/bamboo/game/ControlSurface.java"
    "$java_sources/dev/bamboo/game/GameSettingsPanel.java"
    "$java_sources/dev/bamboo/game/ControlEditorPanel.java"
    "$java_sources/dev/bamboo/game/LayoutEditorActivity.java"
    "$java_sources/dev/bamboo/game/FrameRateHud.java"
    "$java_host/GpuiInputActivity.java" "$java_host/GpuiPathPicker.java" \
        "$java_host/GpuiClipboard.java"
)
build_dex() {
    timed aidl "$build_tools/aidl" --lang=java "-I$java_sources" \
        "-o$staging/generated" "$java_sources/$room_package/ITerracottaRoom.aidl"
    timed javac javac --release 8 -cp "$android_jar" -d "$staging/classes" \
        "$resources/generated/$room_package/R.java" \
        "$staging/generated/$room_package/ITerracottaRoom.java" \
        "${java_inputs[@]}"
    mapfile -d '' classes < <(find "$staging/classes" -name '*.class' -print0)
    timed d8 "$build_tools/d8" --min-api 29 \
        --lib "$android_jar" --output "$products" "${classes[@]}"
}
cached_stage dex build_dex "$BAMBOO_TOOLS" "$build_tools/"{aidl,d8,lib/d8.jar} "$android_jar" \
    "$resources/generated/$room_package/R.java" \
    "$java_sources/$room_package/"*.aidl "${java_inputs[@]}"
stage_files "$products" "$staging"
for pid in "${background[@]}"; do
    wait "$pid"
done
lwjgl_start=$EPOCHREALTIME
# The probe supplies the verified Mojang JAR and ASM inputs.
source "$script_dir/lwjgl2/cache.sh"
legacy="$android_dir/third_party/lwjgl2"
stock="$game_assets/lwjgl2/lwjgl-2.9.4-nightly-20150209.jar"
inputs=$(sha256sum "$script_dir/lwjgl2/prepare.sh" "$stock" "$game_assets/asm-9.6.jar" \
    "$legacy/java/org/lwjgl/opengl/"*.java "$legacy/zig-gl-entries.txt" \
    "$android_dir/game/lwjgl2/compat/BambooLegacyCapabilities.java" \
    "$java_sources/tools/"{PatchDesktopDisplayMode,PatchLegacyGlCapabilities}.java)
if lwjgl_cache_lookup "$game_assets/lwjgl2/cache" java "$inputs"; then
    install -D -m 644 "$entry/bamboo-lwjgl2.jar" "$staging/lwjgl2/bamboo-lwjgl2.jar"
else
    bash "$script_dir/lwjgl2/prepare.sh" "$stock" "$staging/lwjgl2" "$game_assets/asm-9.6.jar"
    lwjgl_cache_store "$staging/lwjgl2/bamboo-lwjgl2.jar"
fi
bash "$script_dir/lwjgl2/build-hardware-agent.sh" \
    "$game_assets" "$staging/lwjgl2/bamboo-lwjgl2-hardware.jar" \
    "$game_assets/lwjgl2/cache"
stage_end lwjgl2 "$lwjgl_start"
native_lib="lib/arm64-v8a/libbamboo_launcher.so"
launcher_lib="$CARGO_TARGET_DIR/$target/$profile/libbamboo_launcher.so"
strip_launcher() {
    timed llvm-strip "$ndk_bin/llvm-strip" --strip-unneeded \
        -o "$products/libbamboo_launcher.so" "$launcher_lib"
    chmod 644 "$products/libbamboo_launcher.so"
}
cached_stage launcher strip_launcher "$BAMBOO_TOOLS" "$launcher_lib"
ln -s "$products/libbamboo_launcher.so" "$staging/$native_lib"
timed llvm-strip.natives python3 - "$ndk_bin/llvm-strip" "$staging/lib/arm64-v8a" <<'PY'
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import struct
import subprocess
import sys

strip_bin, native_dir = sys.argv[1], Path(sys.argv[2])


def needs_strip(path):
    with path.open("rb") as f:
        hdr = f.read(64)
        if len(hdr) < 64 or hdr[:4] != b"\x7fELF" or hdr[4] != 2 or hdr[5] != 1:
            return False

        shoff = struct.unpack_from("<Q", hdr, 40)[0]
        shentsize, shnum, shstrndx = struct.unpack_from("<HHH", hdr, 58)
        if not shoff or not shnum or shstrndx >= shnum:
            return False

        f.seek(shoff + shstrndx * shentsize)
        shstr_hdr = f.read(shentsize)
        str_off, str_sz = struct.unpack_from("<QQ", shstr_hdr, 24)
        f.seek(str_off)
        shstrtab = f.read(str_sz)
        f.seek(shoff)
        for _ in range(shnum):
            sh = f.read(shentsize)
            sh_name, sh_type = struct.unpack_from("<II", sh, 0)
            if sh_type == 2:  # SHT_SYMTAB
                return True

            end = shstrtab.find(b"\x00", sh_name)
            name = shstrtab[sh_name:end] if end != -1 else shstrtab[sh_name:]
            if name.startswith(b".debug"):
                return True

    return False


def strip_one(lib):
    tmp = native_dir / f".strip-{lib.name}"
    subprocess.run([strip_bin, "--strip-unneeded", "-o", str(tmp), str(lib)], check=True)
    os.chmod(tmp, 0o644)
    os.replace(tmp, lib)


targets = [lib for lib in sorted(native_dir.glob("*.so")) if needs_strip(lib)]
if targets:
    with ThreadPoolExecutor(max_workers=min(8, len(targets))) as pool:
        list(pool.map(strip_one, targets))
PY
output="$apk_dir/BambooLauncher-android-arm64-validation.apk"
if [[ -n "$release_tag" ]]; then
    output="$apk_dir/BambooLauncher-$release_tag-android-arm64.apk"
fi
if [[ -n "$glibc_worker_source" ]]; then
    output="$apk_dir/BambooLauncher-android-arm64-glibc-worker-validation.apk"
fi
if [[ -n "$frame_baseline" ]]; then
    output="${output%.apk}-$frame_baseline.apk"
elif [[ "${BAMBOO_ANDROID_SWAPPY:-0}" == 1 ]]; then
    output="${output%.apk}-swappy.apk"
fi
if [[ "$frame_timeline" == 1 ]]; then
    output="${output%.apk}-frame-timeline.apk"
fi
if [[ "${BAMBOO_ANDROID_FILAMENT_PACING:-0}" == 1 ]]; then
    output="${output%.apk}-filament-qa.apk"
fi
if [[ "$fence_trace" == 1 ]]; then
    output="${output%.apk}-fence-trace.apk"
fi
if [[ "$fence_status" == 1 ]]; then
    output="${output%.apk}-fence-status.apk"
fi
if [[ "$performance_tuner" == 1 ]]; then
    output="${output%.apk}-apt.apk"
fi
if [[ -n "${BAMBOO_VULKAN_PROBE_DRIVER_DIR:-}" ]]; then
    # shellcheck source=scripts/android/sdl3/vulkan-driver.sh
    source "$script_dir/sdl3/vulkan-driver.sh"
    vulkan_driver_package "$BAMBOO_VULKAN_PROBE_DRIVER_DIR"
    output="${output%.apk}-$driver_kind.apk"
fi
cached=
if [[ "$profile" == fast ]]; then
    cached="$output"
fi
timed package python3 "$script_dir/package-apk.py" "$staging" "$project_dir" "$game_assets" \
    "$frame_baseline" "$frame_timeline" "$profile" "$build_tools" "$cached"
if [[ -f "$staging/reuse-apk" ]] \
    && timed apksigner.verify "$build_tools/apksigner" verify "$output"; then
    echo "Reusing verified APK"
else
    if [[ -f "$staging/reuse-apk" ]]; then
        # A failed signature must never leave the previous APK as a successful build.
        timed package python3 "$script_dir/package-apk.py" \
            "$staging" "$project_dir" "$game_assets" \
            "$frame_baseline" "$frame_timeline" "$profile" "$build_tools" ""
    fi
    if [[ "$profile" == fast ]] && timed zipalign "$build_tools/zipalign" \
        -c -P 16 4 "$staging/unsigned.apk"; then
        mv -- "$staging/unsigned.apk" "$staging/aligned.apk"
    else
        timed zipalign "$build_tools/zipalign" \
            -P 16 -f 4 "$staging/unsigned.apk" "$staging/aligned.apk"
    fi
    if [[ -n "$release_tag" ]]; then
        BAMBOO_ANDROID_STORE_PASSWORD="$store_pass" BAMBOO_ANDROID_KEY_PASSWORD="$key_pass" \
            timed apksigner.sign "$build_tools/apksigner" sign \
            --v4-signing-enabled false --ks "$signing_key" \
            --ks-key-alias "$signing_alias" --ks-pass env:BAMBOO_ANDROID_STORE_PASSWORD \
            --key-pass env:BAMBOO_ANDROID_KEY_PASSWORD \
            --out "$staging/signed.apk" "$staging/aligned.apk"
    else
        validation_schemes=()
        if [[ "$profile" == fast ]]; then
            validation_schemes=(--v1-signing-enabled false \
                --v2-signing-enabled true --v3-signing-enabled false)
        fi
        timed apksigner.sign "$build_tools/apksigner" sign \
            --v4-signing-enabled false "${validation_schemes[@]}" \
            --ks "$apk_dir/validation.jks" \
            --ks-pass pass:android --out "$staging/signed.apk" "$staging/aligned.apk"
    fi
    timed apksigner.verify "$build_tools/apksigner" verify "$staging/signed.apk"
    mv -- "$staging/signed.apk" "$output"
    if [[ -f "$staging/apk-key" ]]; then
        python3 "$script_dir/build_cache.py" digest "$output" >> "$staging/apk-key"
        mv -- "$staging/apk-key" "$output.sha256"
    fi
fi
"$build_tools/aapt2" dump badging "$output" | rg \
    '^(package:|minSdkVersion:|sdkVersion:|targetSdkVersion:|launchable-activity:|native-code:)'
printf '%s\n' "$output"
