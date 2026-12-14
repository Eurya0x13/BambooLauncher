---
name: bamboo-launcher-android
description: Build and validate BambooLauncher on Android. Use for the ARM64 launcher APK, Java and JNI, the GPUI host, C and C++ game integration, Surface lifecycle, Android regression tests, and game frame-pacing evidence.
---

# BambooLauncher Android

## Locate the platform boundary

- The [launcher manifest](../../../android/AndroidManifest.xml) starts `LauncherActivity` in the launcher process and `GameActivity` in `:game`. Launcher Java is under [the application package](../../../android/java/com/eurya0x13/bamboo/launcher/). Game Java and agent sources live under [the dev.bamboo packages](../../../android/java/dev/bamboo/).
- The [Rust launcher entry point](../../../android/launcher/android_main.rs) connects JNI, the shared GPUI UI, and core initialization. Keep shared launcher behavior in its owning module.
- The game host uses [C host code](../../../android/game/host/), [presentation code](../../../android/game/present/) and [the Swappy adapter](../../../android/game/swappy/). Upstream C/C++ integrations, patches, and notices are maintained in [third-party inputs](../../../android/third_party/). Preserve existing native source ownership and test layout when changing an integration.
- Android build and test commands belong in [scripts/android](../../../scripts/android/). Test implementations belong in [test/android](../../../test/android/) by language. Follow the affected JNI call from its Java declaration to the native implementation and verify its signature, ownership and thread context.

## Build the ARM64 validation APK

Use the repository's SDK, NDK, JDK and Rust target requirements. Prepare a validation directory with the pinned `gpui-mobile/` checkout and `apk/validation.jks`. Preserve the signing material and pinned inputs during a clean build. Use a fresh output directory when comparing builds. [Android build documentation](../../../android/docs/README.md) - [Build script](../../../scripts/android/build-validation.sh)

```sh
cargo build-platform android PATH_TO_VALIDATION
```

Use the default fast profile for everyday development and UI checks. For performance measurements use `cargo build-platform android --profile release PATH_TO_VALIDATION`. Keep the unstripped launcher library in the corresponding target profile directory.

The script applies the GPUI keyboard patch when needed and generates `launcher/Cargo.toml` in the validation directory. It builds the Rust `cdylib` for `aarch64-linux-android`, then assembles Java, native libraries and packaged assets. The default artifact is `apk/BambooLauncher-android-arm64-validation.apk`. Optional variants can change the filename or payload. Use the path printed by the script. Verify the signature with `apksigner verify`, and use the APK contents or `aapt2 dump badging` to check package and ABI after packaging changes.

## Validate the affected layer

```sh
bash scripts/android/check-pacing.sh
```

- The default command runs host C, C++, Java and Python regressions. Use the dedicated probe and an explicit ADB serial for device frame-pacing checks. The device command expects the matching probe APK to be installed. [Regression entry point](../../../scripts/android/check-pacing.sh) - [Probe builder](../../../scripts/android/build-probe.sh) - [Frame-pacing documentation](../../../android/docs/frame-pacing.md)
- For a launcher, JNI, or Surface change, exercise the affected lifecycle on a device when in scope. Check launch, background and foreground transitions, and Surface loss or recreation where applicable. Report host checks, APK verification and device results independently. [Game host documentation](../../../android/docs/game-host.md)
- For game presentation comparisons, keep the device, game, world, viewpoint, resolution, refresh mode, frame cap and VSync fixed. Check the packaged baseline and the observed backend. Attribute samples to the actual game render thread and current game layer. Report render loop, queueing and display presentation with their own timestamps and sample windows. [Capture script](../../../scripts/android/android_frame_capture.py) - [Report script](../../../scripts/android/android_frame_report.py)

Use the [UI skill](../bamboo-launcher-ui/SKILL.md) for launcher layout and controls and the [UI performance skill](../bamboo-launcher-ui-performance/SKILL.md) for latency in the launcher process.
