# mochi-compose

Copyright 2026 mochi-compose contributors. Licensed under the [Apache License 2.0](LICENSE).

BambooLauncher adapts parts of [mochi-compose at 8cecc3d1](https://github.com/feice11/mochi-compose/tree/8cecc3d1d8931e72ac27ff14cb18a84611a9352c)
to Rust and GPUI. Upstream Kotlin sources live under
`mochi-compose/src/commonMain/kotlin/ui/feice/mochi/`,
`mochi-ios/src/commonMain/kotlin/ui/feice/mochi/ios/` and
`mochi-m3/src/commonMain/kotlin/ui/feice/mochi/m3/`.

| Upstream reference | Changes in BambooLauncher |
| --- | --- |
| MochiHaptics, MochiHaptics.android | Launcher profiles, per-control tick intervals, gesture feedback and Android View mappings. Game controls keep their own settings. |
| MochiMotionTokens, MochiSpringState, MochiAnimateHeight | Shared response and damping presets, interrupted velocity and separate normalized and pixel thresholds |
| ButtonCore, MochiPressRhythm | A stationary press sleeps until the next input. Focused Enter and Space presses use the same surface as pointer presses, with GPUI handling activation |
| MochiSuggestionField | Local filtering, keyboard highlight, IME handling and a bounded scrolling list for saved servers |
| MochiIndexBar | Year and alphabet indexing, sampled labels, direct scrubbing and a spring preview bubble |
| MochiLightbox, MochiLightboxDefaults | Cached-image preview, shared thumbnail bounds, double-tap zoom, pan, drag dismissal and the solid fallback scrim |
| MochiPrivacy, MochiPrivacyDefaults | Redacted side wipe with an opaque mask and a separate accessible label for hidden content |
| MochiHoldButton | Continuous confirmation, cancellable pointer and keyboard holds, and two explicit activations for assistive technology |
| MochiToast, ToastTimeout, MochiNotification | Top banner gestures, queue identity, hold timing and interruptible motion adapted to a GPUI view |
| MochiLogView, MochiListSliderRow | Selectable variable-height log records and full-width slider rows with trailing values |
| MochiLoadingButton, MochiActivityIndicator | Delayed indicator, minimum display time, measured states and a rotating spoke indicator |
| MochiTaskProgressCard, MochiMarqueeText, MochiWavyProgress | Stage-local counters, a persistent retiring wave during stage changes, an indeterminate sweep and a single scrolling pass for long titles |
| MochiGauge, MochiLinearGauge, MochiProgressRing | Arc ticks, linear fill and counter transitions use GPUI paths and the shared app motion settings |
| MochiSectorChart, MochiBarChart, MochiLineChart, ChartModel, ChartCartesian, ChartSelection, MochiChartDefaults | Native GPUI chart geometry and selection gestures, accessible data points and theme colors |
| ChartPage in the example app | Adapted sample data for the gallery and a responsive storage legend shared by the gallery, settings and instance tools |
| ButtonCore, MochiButtonDefaults, MochiPressRhythm | Separate springs for expansion and pointer following. Joined launch actions use the hero parameters and two fixed targets |
| MochiIconButton, MochiButtonGroup | Toolbar icons follow the standard button spring. Lobby actions stay connected on a shared tonal surface with a divider and two focus targets |
| M3Switch, MochiElastic | Concentric floating-point paths, elastic drag and fling, interruptible springs and vector approximations of blur and the optional check |
| M3Checkbox | Independent box scale, path drawing, check-to-dash transition and exit timing |
| MochiChip | Neutral reset chips, accent selections, press expansion and animated check space in shared filters |
| MochiSearchBar, MochiMotionTokens | Opaque search fill, independent clear and cancel transitions, stable editor identity |
| MochiSegmentedControl, TabBarState | Track-wide gestures, independent edge springs and a six-frame selection acknowledgement window |
| PageControlGeometry, MochiPageControl, MochiHaptics | Instance page dots, sliding window, tap and hold-to-scrub gestures, Android selection ticks and direct page changes |
| MochiSidebar, MochiNavigationRail, MochiTabBar | `navigation/sidebar.rs` adapts docked row spacing, tile geometry and selected-only label lift, drift and fade. GPUI buttons keep fixed targets. Only the moving indicator responds to presses on main destinations. Shortcuts and footer tools retain separate contact feedback. `navigation/follow.rs` and `navigation/bar.rs` move one vertical indicator across measured slots. `navigation/rail.rs` adapts RailInteraction.kt and TabDragTracker for vertical drag selection, overscroll and press scaling. Only the four page routes participate. When scrolling is needed, dragging from another row scrolls the list. |
| MochiTabRow, SegmentedPage | Measured underline and text interpolation, overflow scrolling and horizontal page gestures. BambooLauncher adds direct label scrubbing and keeps a single live page |
| MochiIconDropdown, MochiDropdownDefaults, DropdownMorph, MenuEngine | Shared icon menu colors, anchored cover motion and press-slide selection |
| MenuList, DropdownOverlay, MochiMetaball | Shared action and selection rows, fixed targets and compressible highlights. The picker uses a GPUI contour and gradient for the joined surface |
| ThemeTab, DemoWidgets, MochiListPickerRow | Settings type scale, grouped rows, picker capsule and animated label |
| MochiListExtras, MochiMotionTokens, MochiMotion | Rebuilt disclosure content, vector chevrons, and timed opacity for notifications |
| MochiWavyProgress, M3WavyProgress and defaults | Canvas path for determinate downloads including paused and reduced motion states |
| MochiMorphIndicator, M3LoadingIndicator and defaults | Seven sampled radial profiles in the existing loader with GPUI rendering |
| NothingColors, NothingLook | Neutral surfaces, bamboo or custom accent, separate contrast for solid fills and selected text |
| M3Look, M3ControlStyle | Solid top-bar fade and Material control geometry and gestures |
| MochiTextStyles, DemoFonts, MochiLargeTitle, MochiTitleBar | Bundled Noto Serif SC subsets for headings. Titles keep their size during scrolling |
| MochiListRow, MochiListSection | Grouped surfaces, leading symbols, shared dividers and cancellable highlights |
| M3Slider, MochiAxisBlur | Separate display position and stepped values, commit on release, approximate horizontal blur with layered GPUI quads |
| MochiTabPageTransition, MochiMotionTokens | Gallery comparison of the page spring, scale and fade using captured panes |
| MochiFlyInText, FlyTexture.desktop | Gallery text uses a projected 6 × 5 mesh per glyph, a moving focal point and velocity-dependent blur |
| MochiDialog | Interruptible entry and dismissal, retained focus during exit, and measured height with stable reflow using GPUI layout and opacity |

Implementation is in `crates/gpui-effects/src`, `crates/design/src`, `crates/ui-settings/src`, `crates/ui-widgets/src`
and `ui/assets/design/tokens.toml`. The launcher uses GPUI for layout, rendering, menus and
input handling. It does not link a Compose runtime.
