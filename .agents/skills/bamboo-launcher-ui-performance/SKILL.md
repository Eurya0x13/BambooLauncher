---
name: bamboo-launcher-ui-performance
description: Measure and investigate BambooLauncher GPUI latency and resource use. Use for launcher startup, slow page transitions, list or scroll jank, text and image work, UI memory growth, and performance comparisons on desktop or Android.
---

# BambooLauncher UI Performance

Measure the launcher process and the affected GPUI route. Android Minecraft runs in the separate `:game` process. Use the Android skill's frame-pacing workflow for game swap, SurfaceFlinger presentation, or Minecraft FPS. [Android manifest](../../../android/AndroidManifest.xml) - [Android skill](../bamboo-launcher-android/SKILL.md)

## Trace the affected path

| Symptom | Starting point | Evidence |
| --- | --- | --- |
| Slow startup or route entry | [Desktop startup](../../../ui/src/lib.rs), [Android UI startup](../../../ui/src/android.rs), and [AppShell](../../../ui/src/desktop/app_shell.rs) | Report first visible shell and first usable content separately. Attribute time to startup setup, layout, or asynchronous data as observed. |
| Slow version or loader list | [Instance creation](../../../crates/ui-create/src/lib.rs) | Check the range handed to each `uniform_list` row builder and work done before that callback, including filtering and format or allocation work. |
| Slow resource query or scrolling | [Resource browser](../../../ui/src/desktop/resources.rs) | Time request, result delivery, and first rendered result separately. Hold response size, filters, selected item, and scroll input fixed. |
| Images or covers | [Launcher asset loader](../../../crates/ui-assets/src/lib.rs) and [Home](../../../crates/ui-home/src/lib.rs) | Attribute network fetch, local read, decode, and rendered image use separately where observable. Profile cold and warm caches as distinct cases. |
| Layout or interactive control | [PageScaffold](../../../crates/design/src/page_scaffold.rs) and [design system](../../../crates/design/src/design_system/) | Use Settings → Appearance → Component Preview to isolate a control, then repeat the normal page workflow with the same input. |

## Compare builds

1. Choose a repeatable action and observable start and end points. Record commit, build profile, platform, viewport, scale, theme, locale, fixture contents and cache state. Use release builds with equivalent profiling settings. Build the desktop binary with `cargo build-platform desktop --release --locked`.
2. For resource browsing, the local CurseForge preview provides controlled API responses and a temporary launcher data directory. Run `python3 scripts/ui/curseforge_preview.py --binary /path/to/bamboo-launcher` for each build. Use the same representative results and inputs. Time game or loader downloads separately if the action reaches network-backed content. [Preview script](../../../scripts/ui/curseforge_preview.py)
3. Collect multiple paired runs and alternate the order. Keep warm-up, interaction sequence, tracing settings, and device or host conditions matched. Check the rendered or persisted result in both builds. Record sample counts, median and tail latency, jank or frame counts when available, and any missing measurements.
4. Use a CPU profile or a targeted span to distinguish input dispatch, UI-thread work, background work, and rendering when the measurements support that attribution. For memory growth, compare equivalent checkpoints after repeating the same interaction and record process memory and allocation evidence separately. Preserve raw captures and the workload description beside the summary.
5. Recheck the normal entry point and affected loading, focus, and error paths after a change. Use the theme check and host regressions for correctness checks. Collect frame measurements from the running launcher. [UI skill](../bamboo-launcher-ui/SKILL.md)
