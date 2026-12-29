# mochi-compose

Copyright 2026 mochi-compose contributors. Licensed under the [Apache License 2.0](LICENSE).

BambooLauncher adapts parts of [mochi-compose at 8cecc3d1](https://github.com/feice11/mochi-compose/tree/8cecc3d1d8931e72ac27ff14cb18a84611a9352c)
to Rust and GPUI. Upstream Kotlin sources live under
`mochi-compose/src/commonMain/kotlin/ui/feice/mochi/`,
`mochi-ios/src/commonMain/kotlin/ui/feice/mochi/ios/` and
`mochi-m3/src/commonMain/kotlin/ui/feice/mochi/m3/`.

| Upstream reference | Changes in BambooLauncher |
| --- | --- |
| ButtonCore, MochiButtonDefaults, MochiPressRhythm | Separate springs for expansion and pointer following. Joined launch actions use the hero parameters and two fixed targets |
| MochiIconButton, MochiButtonGroup | Toolbar icons follow the standard button spring. Lobby actions stay connected on a shared tonal surface with a divider and two focus targets |
| M3Switch, MochiElastic | Concentric floating-point paths, elastic drag and fling, interruptible springs and vector approximations of blur and the optional check |
| M3Checkbox | Independent box scale, path drawing, check-to-dash transition and exit timing |
| MochiChip | Neutral reset chips, accent selections, press expansion and animated check space in shared filters |
| MochiSearchBar, MochiMotionTokens | Opaque search fill, independent clear and cancel transitions, stable editor identity |
| MochiSegmentedControl, TabBarState | Track-wide gestures, independent edge springs and a six-frame selection acknowledgement window |
| PageControlGeometry, MochiPageControl | Numeric page selection and direction changes on a single live page |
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
| MochiDialog | Centered entry and dismissal for hosts that retain the closing form, using layout and opacity instead of a layer transform |

Implementation is in `crates/gpui-effects/src`, `crates/design/src`, `crates/ui-settings/src`, `crates/ui-widgets/src`
and `ui/assets/design/tokens.toml`. The launcher uses GPUI for layout, rendering, menus and
input handling. It does not link a Compose runtime.
