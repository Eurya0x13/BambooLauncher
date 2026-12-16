#!/usr/bin/env bash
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
    1) if [[ "$frame_baseline" != swappy-upstream || "$frame_timeline" != 1 || "$fence_trace" != 0 ]]; then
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
if [[ -n "$release_tag$frame_baseline${BAMBOO_ANDROID_SWAPPY:-}" ||
      "$frame_timeline$fence_trace$fence_status$performance_tuner${BAMBOO_ANDROID_FILAMENT_PACING:-0}" != 00000 ]]; then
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
fi
staging="$(mktemp -d "$apk_dir/build.XXXXXX")"
trap 'rm -rf -- "$staging"' EXIT
manifest="$android_dir/AndroidManifest.xml"
if [[ -n "$release_tag" ]]; then
    if [[ -n "$glibc_worker_source$frame_baseline${BAMBOO_VULKAN_PROBE_DRIVER_DIR:-}${BAMBOO_ANDROID_SWAPPY:-}" ||
          "$frame_timeline$fence_trace$fence_status$performance_tuner${BAMBOO_ANDROID_FILAMENT_PACING:-0}" != 00000 ]]; then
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
gpui_version_patch="$android_dir/third_party/gpui-mobile/gpui-mobile-gpui-0.3.12.patch"
gpui_upgrade_patch="$android_dir/third_party/gpui-mobile/gpui-mobile-gpui-0.3.14.patch"
keyboard_patch="$android_dir/third_party/gpui-mobile/gpui-mobile-keyboard-editor.patch"
hint_patch="$android_dir/third_party/gpui-mobile/gpui-mobile-editor-hint.patch"
first_present_patch="$android_dir/third_party/gpui-mobile/gpui-mobile-first-present.patch"
document_tree_patch="$android_dir/third_party/gpui-mobile/gpui-mobile-document-tree.patch"
looper_wake_patch="$android_dir/third_party/gpui-mobile/gpui-mobile-looper-wake.patch"
if ! git -C "$mobile" apply --unidiff-zero --reverse --check "$gpui_upgrade_patch" 2>/dev/null && \
   ! git -C "$mobile" apply --reverse --check "$gpui_version_patch" 2>/dev/null; then
    git -C "$mobile" apply "$gpui_version_patch"
fi
if ! git -C "$mobile" apply --reverse --check "$hint_patch" 2>/dev/null; then
    if ! git -C "$mobile" apply --reverse --check "$keyboard_patch" 2>/dev/null; then
        git -C "$mobile" apply "$keyboard_patch"
    fi
    git -C "$mobile" apply "$hint_patch"
fi
if ! git -C "$mobile" apply --reverse --check "$first_present_patch" 2>/dev/null; then
    git -C "$mobile" apply "$first_present_patch"
fi
if ! git -C "$mobile" apply --reverse --check "$document_tree_patch" 2>/dev/null; then
    git -C "$mobile" apply "$document_tree_patch"
fi
if ! git -C "$mobile" apply --reverse --check "$looper_wake_patch" 2>/dev/null; then
    git -C "$mobile" apply "$looper_wake_patch"
fi
if ! git -C "$mobile" apply --unidiff-zero --reverse --check "$gpui_upgrade_patch" 2>/dev/null; then
    git -C "$mobile" apply --unidiff-zero "$gpui_upgrade_patch"
fi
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
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export AR_aarch64_linux_android="$ndk_bin/llvm-ar"
CARGO_PROFILE_RELEASE_DEBUG=2 CARGO_PROFILE_RELEASE_STRIP=none \
cargo build --manifest-path "$launcher/Cargo.toml" --lib \
    --target "$target" "${cargo_profile[@]}" -j "${CARGO_BUILD_JOBS:-4}"

mkdir -p "$staging/classes" "$staging/lib/arm64-v8a"
game_assets="$probe_dir/game-assets"
bash "$script_dir/prepare-terracotta.sh" "$game_assets" "$staging/lib/arm64-v8a" "$ndk_dir"
bash "$script_dir/prepare-runtimes.sh" "$game_assets/runtimes"
bash "$script_dir/build-probe.sh" "$game_assets" launcher "$staging/lib/arm64-v8a"
bash "$script_dir/build-terrain.sh" "$game_assets" "$staging/bamboo-terrain.jar"
# The bundled Android Java 25 libjvm links against the NDK C++ runtime.
install -m 644 "$ndk_bin/../sysroot/usr/lib/$target/libc++_shared.so" "$staging/lib/arm64-v8a/"
"$CC_aarch64_linux_android" -O2 -fPIE -pie "-Wl,-rpath,\$ORIGIN" \
    "$android_dir/game/host/java_processor.c" "$android_dir/game/host/jvm.c" \
    -landroid -llog -ldl -o "$staging/lib/arm64-v8a/libbamboo_java_processor.so"
bash "$script_dir/lwjgl2/prepare.sh" \
    "$game_assets/lwjgl2/lwjgl-2.9.4-nightly-20150209.jar" "$staging/lwjgl2" "$game_assets/asm-9.6.jar"
bash "$script_dir/lwjgl2/build-hardware-agent.sh" "$game_assets" "$staging/lwjgl2/bamboo-lwjgl2-hardware.jar"
probe=0
if [[ -n "$glibc_worker_source" ]]; then
    probe=1
fi
bash "$script_dir/glibc-worker/prepare.sh" "$glibc_worker_source" "$game_assets" "$staging" "$ndk_dir" "$probe"
"$build_tools/aapt2" compile --dir "$android_dir/res" -o "$staging/resources.zip"
"$build_tools/aapt2" link -I "$android_jar" --manifest "$manifest" \
    --java "$staging/generated" "$staging/resources.zip" -o "$staging/unsigned.apk"
room_package=com/eurya0x13/bamboo/launcher
"$build_tools/aidl" --lang=java "-I$java_sources" "-o$staging/generated" "$java_sources/$room_package/ITerracottaRoom.aidl"
javac --release 8 -cp "$android_jar" -d "$staging/classes" \
    "$staging/generated/com/eurya0x13/bamboo/launcher/R.java" \
    "$staging/generated/$room_package/ITerracottaRoom.java" \
    "$java_sources/$room_package/DownloadLifecycle.java" \
    "$java_sources/$room_package/UpdatePolicy.java" "$java_sources/$room_package/UpdateInstaller.java" \
    "$java_sources/$room_package/DownloadService.java" \
    "$java_sources/$room_package/RoomService.java" "$java_sources/$room_package/RoomConnection.java" \
    "$java_sources/com/eurya0x13/bamboo/launcher/LauncherActivity.java" \
    "$java_sources/com/eurya0x13/bamboo/launcher/KeyboardEditor.java" \
    "$java_sources/dev/bamboo/game/GameActivity.java" \
    "$java_sources/dev/bamboo/game/GamePerformanceManager.java" \
    "$java_sources/dev/bamboo/game/CapturePermission.java" \
    "$java_sources/dev/bamboo/game/OpenALOutput.java" \
    "$java_sources/dev/bamboo/game/StartupPanel.java" \
    "$java_sources/dev/bamboo/game/GameTextInput.java" \
    "$java_sources/dev/bamboo/game/GameInputBar.java" \
    "$java_sources/dev/bamboo/game/GameEditConnection.java" \
    "$java_sources/dev/bamboo/game/ExternalInput.java" \
    "$java_sources/dev/bamboo/game/GameInputKeys.java" \
    "$java_sources/dev/bamboo/game/ControlProfile.java" \
    "$java_sources/dev/bamboo/game/ControlOverlayView.java" \
    "$java_sources/dev/bamboo/game/ControlSurface.java" \
    "$java_sources/dev/bamboo/game/GameSettingsPanel.java" \
    "$java_sources/dev/bamboo/game/ControlEditorPanel.java" \
    "$java_sources/dev/bamboo/game/LayoutEditorActivity.java" \
    "$java_sources/dev/bamboo/game/FrameRateHud.java" \
    "$java_host/GpuiInputActivity.java" "$java_host/GpuiPathPicker.java" "$java_host/GpuiClipboard.java"
mapfile -d '' classes < <(find "$staging/classes" -name '*.class' -print0)
"$build_tools/d8" --min-api 29 --lib "$android_jar" --output "$staging" "${classes[@]}"
native_lib="lib/arm64-v8a/libbamboo_launcher.so"
install -m 644 "$CARGO_TARGET_DIR/$target/$profile/libbamboo_launcher.so" "$staging/$native_lib"
"$ndk_bin/llvm-strip" --strip-unneeded "$staging/$native_lib"
python3 - "$staging" "$project_dir" "$native_lib" "$game_assets" "$frame_baseline" "$frame_timeline" <<'PYZIP'
from hashlib import sha256
import json
from pathlib import Path
import sys
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile

staging, project = map(Path, sys.argv[1:3])
third_party = project / "android/third_party"
native_lib = sys.argv[3]
baseline = sys.argv[5]
frame_timeline = sys.argv[6] == "1"
with ZipFile(staging / "unsigned.apk", "a", compression=ZIP_DEFLATED) as archive:
    native = staging / "lib/arm64-v8a"
    for name in ("classes.dex", native_lib):
        archive.write(staging / name, name)
    for library in sorted(native.glob("*.so")):
        name = str(library.relative_to(staging))
        if name != native_lib:
            archive.write(library, name, ZIP_STORED)
    game_assets = Path(sys.argv[4])
    runtimes = game_assets / "runtimes"
    catalog = runtimes / "runtimes.sha256"
    for line in catalog.read_text().splitlines():
        _, name = line.split("  ", 1)
        archive.write(runtimes / name, "assets/runtimes/" + name, ZIP_STORED)
    archive.write(catalog, "assets/runtimes/" + catalog.name)
    for version in ("6.4.5", "6.6.5"):
        name = f"oshi-android-{version}.jar"
        archive.write(game_assets / name, f"assets/game/{name}")
    archive.write(staging / "bamboo-terrain.jar", "assets/game/bamboo-terrain.jar")
    archive.write(staging / "bamboo-neoforge-bootstrap.jar", "assets/game/bamboo-neoforge-bootstrap.jar")
    archive.write(staging / "bamboo-startup.jar", "assets/game/bamboo-startup.jar")
    archive.write(project / "core/java/third_party/asm/ASM-LICENSE", "assets/licenses/terrain/ASM-LICENSE")
    legacy = staging / "lwjgl2/bamboo-lwjgl2.jar"
    archive.write(legacy, "assets/game/lwjgl2/" + legacy.name)
    archive.write(staging / "lwjgl2/bamboo-lwjgl2-hardware.jar", "assets/game/lwjgl2/bamboo-lwjgl2-hardware.jar")
    archive.write(game_assets / "lwjgl2/LWJGL2-LICENSE.txt", "assets/licenses/lwjgl2/LWJGL2-LICENSE.txt")
    for dependency in ("lwjgl3", "jna", "sdl3", "openal"):
        for notice in sorted((native / (dependency + "-notices")).iterdir()):
            archive.write(notice, f"assets/licenses/{dependency}/{notice.name}")
    for notice in sorted((native / "vulkan-notices").glob("*")):
        archive.write(notice, f"assets/licenses/vulkan/{notice.name}")
    if (native / "libMobileGL.so").is_file():
        notices = native / "mobilegl-notices"
        for notice in sorted(notices.rglob("*")):
            if notice.is_file():
                archive.write(notice, "assets/licenses/mobilegl/" + notice.relative_to(notices).as_posix())
    if (native / "libswappy.so").is_file():
        for notice in sorted((native / "swappy-notices").iterdir()):
            archive.write(notice, "assets/licenses/swappy/" + notice.name)
    filament_notices = native / "filament-notices"
    if filament_notices.is_dir():
        for name in ("LICENSE", "NOTICE"):
            archive.write(filament_notices / name, "assets/licenses/filament/" + name)
    tuner_assets = native / "performance-tuner"
    if tuner_assets.is_dir():
        for asset in sorted(tuner_assets.rglob("*")):
            if asset.is_file():
                archive.write(asset, "assets/" + asset.relative_to(tuner_assets).as_posix())
    if baseline:
        metadata = {"schema_version": 1, "baseline": baseline, "native_sha256": {}}
        if (native / "swappy-notices/fence-status.patch").is_file():
            metadata["qa_fence_status"] = True
        if (native / "swappy-notices/fence-trace.patch").is_file():
            metadata["fence_trace"] = True
        if tuner_assets.is_dir():
            metadata["performance_tuner"] = True
        if frame_timeline:
            metadata["frame_timeline"] = True
        for library in sorted(native.glob("*.so")):
            metadata["native_sha256"][library.name] = sha256(library.read_bytes()).hexdigest()
        archive.writestr("assets/game/frame-baseline.json", json.dumps(metadata, indent=2) + "\n")
    for name in ("LICENSE", "NOTICE", "android-no-tun.patch", "Cargo.lock"):
        archive.write(third_party / "terracotta" / name, "assets/licenses/terracotta/" + name)
    archive.write(project / "scripts/android/prepare-terracotta.sh",
                  "assets/licenses/terracotta/prepare-terracotta.sh")
    for license_file in (third_party / "lwjgl").glob("*LICENSE*"):
        archive.write(license_file, "assets/licenses/" + license_file.name)
    bridge = staging / "glibc-worker-native.jar"
    archive.write(bridge, "assets/game/" + bridge.name)
    for license_file in sorted((staging / "glibc-licenses").iterdir()):
        archive.write(license_file, "assets/licenses/glibc-worker/" + license_file.name)
    if (staging / "glibc-worker-probe.jar").is_file():
        for name in ("glibc-worker-native.jar", "glibc-worker-probe.jar"):
            archive.write(staging / name, "assets/tests/glibc/" + name)
        archive.write(game_assets / "lz4-java-1.8.0.jar", "assets/tests/glibc/lz4-java-1.8.0.jar")
    for font in ("GoogleSans-Regular.ttf", "GoogleSans-SemiBold.ttf"):
        archive.write(project / "ui/assets/fonts/google-sans" / font, "assets/" + font)
PYZIP

"$build_tools/zipalign" -P 16 -f 4 "$staging/unsigned.apk" "$staging/aligned.apk"
if [[ -n "$release_tag" ]]; then
    BAMBOO_ANDROID_STORE_PASSWORD="$store_pass" BAMBOO_ANDROID_KEY_PASSWORD="$key_pass" \
        "$build_tools/apksigner" sign --v4-signing-enabled false --ks "$signing_key" \
        --ks-key-alias "$signing_alias" --ks-pass env:BAMBOO_ANDROID_STORE_PASSWORD \
        --key-pass env:BAMBOO_ANDROID_KEY_PASSWORD --out "$staging/signed.apk" "$staging/aligned.apk"
    output="$apk_dir/BambooLauncher-$release_tag-android-arm64.apk"
else
    "$build_tools/apksigner" sign --v4-signing-enabled false --ks "$apk_dir/validation.jks" \
        --ks-pass pass:android --out "$staging/signed.apk" "$staging/aligned.apk"
    output="$apk_dir/BambooLauncher-android-arm64-validation.apk"
fi
"$build_tools/apksigner" verify "$staging/signed.apk"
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
mv -- "$staging/signed.apk" "$output"
"$build_tools/aapt2" dump badging "$output" | rg '^(package:|minSdkVersion:|sdkVersion:|targetSdkVersion:|launchable-activity:|native-code:)'
printf '%s\n' "$output"
