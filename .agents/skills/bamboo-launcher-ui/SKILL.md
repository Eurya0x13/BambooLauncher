---
name: bamboo-launcher-ui
description: Implement or review BambooLauncher UI in Rust and GPUI. Use for design tokens, shared controls, launcher pages, instance and resource workflows, account UI, accessibility, and Android landscape layout.
---

# BambooLauncher UI

Use the repository's design system as the implementation reference. Start at the desktop or Android UI entry point, then follow the shared routes in `ui/src/desktop/` and the controls in `crates/design/src/design_system/`. Verify GPUI Kit APIs against the dependency resolution for the selected platform. [Design system](../../../ui/docs/DESIGN_SYSTEM.md) - [Desktop entry point](../../../ui/src/main.rs) - [Android UI entry point](../../../ui/src/android.rs)

Implement and verify page changes directly in Rust and GPUI through the normal launcher routes. Use the live GPUI route as the baseline for existing layouts. Historical HTML previews document earlier decisions. Preserve separately labeled design proposals and release checks.

## Find the relevant design contract

| Task | Start here |
| --- | --- |
| Theme, typography, spacing, or shared controls | Design system sections 1, 3, 4, and 10. The UI build and theme checker read the same [token file](../../../ui/assets/design/tokens.toml). |
| New page, navigation, or shell layout | Design system sections 4, 5, and 7. Use the existing `AppShell`, `PageScaffold`, and dialog patterns. |
| Create an instance, choose a version or loader, or install content | [Instance wizard](../../../ui/docs/DESIGN_SYSTEM.md#三步新建实例) and [Download progress](../../../ui/docs/DESIGN_SYSTEM.md#安装与下载进度). Follow the route from the wizard or resource page through task progress and into instance details. |
| Instance detail, settings, icons, logs, or installed content | [Instance details](../../../ui/docs/DESIGN_SYSTEM.md#独立实例详情). Keep the five tabs and fixed action bar. Launch history belongs on the last `日志` tab, with checks and available logs grouped by attempt. The icon picker serves both the wizard and instance settings. Check the draft preview before saving and the home, list, and detail icons after saving. |
| Resource categories, search, and filters | Follow the resource page rules below. Check all six categories, target selection, and the return route from instance management. |
| Accounts | [Account management](../../../ui/docs/DESIGN_SYSTEM.md#账户管理) and [Add account](../../../ui/docs/DESIGN_SYSTEM.md#添加账户). The dialog starts with an account type. Verify offline-account actions and the current Microsoft and external-account status messages. |
| Desktop layout | Design system sections 5 and 9. Check the navigation, workspace and resource details at the 1280 × 480 logical-pixel client minimum and in a wider window. |
| Android top bar | Follow the shared top-bar rules below. |
| Focus, input, accessibility, or platform behavior | Design system sections 4 and 6. For Android, check landscape and short-height resource layouts, safe insets, touch, and the native keyboard editor on the affected host. |
| Appearance settings | Use the [appearance contract](../../../ui/docs/DESIGN_SYSTEM.md#外观). Verify wallpaper across the host window, including the [instance footer](../../../ui/docs/DESIGN_SYSTEM.md#桌面布局) on Home and instance details. Check its removal in alternate layouts and recovery to Bamboo from the host top bar. |
| Component changes | Exercise the affected controls on their normal pages in light and dark mode. |

## Android top bar

- Use the shared `AppShell` across pages. Register page navigation with `PageScaffold::place_back` and `Button::back`, or `subpage` for nested views. Keep the logo and Bamboo Launcher name in the global top bar on every page. Render “← Parent › Current page” inside the page heading on desktop and Android. The arrow and parent share a single unframed button. Use `Button::topbar_icon` for icon actions. [AppShell](../../../ui/src/desktop/app_shell.rs) - [PageScaffold](../../../crates/design/src/page_scaffold.rs) - [Button](../../../crates/design/src/design_system/button.rs)
- Use the shared tokens for the 38 dp bar, 12 dp base side padding, and 28 dp visible button height. Icon buttons center a 28 dp outline in each adjoining 40 dp touch slot. Check the 12 dp gap between outlines and the 18 dp clearance at the right edge when no extra inset applies. [Top-bar contract](../../../ui/docs/DESIGN_SYSTEM.md#顶栏尺寸与安全区) - [Design tokens](../../../ui/assets/design/tokens.toml)
- Use the Android inset adapter to check each side cutout against the top-bar content band. Apply the side safe inset if the cutout overlaps the band or the platform reports an inset without valid bounds. Keep waterfall insets and the top safe inset. Use the full safe insets for the sidebar and page body. Verify the bar with a side-centered cutout and a cutout that overlaps the bar. [Android inset adapter](../../../crates/design/src/android_insets.rs)

## Resource page

- Keep the title on the left and the six category buttons in one strip on the right. Use the category-specific primary fields in the design contract. The primary fields and the source, game version, category, and sort filters wrap independently in their existing order. [Resource toolbar](../../../ui/docs/DESIGN_SYSTEM.md#资源工具栏) - [GPUI resource page](../../../ui/src/desktop/resources.rs)
- On Android, show the filter toggle when the safe viewport is shorter than 420 dp or the workspace cannot fit the secondary filters in one row. The primary fields stay visible. Reset clears active filters and preserves the source, resource type, target instance, and expanded state. [Android compact layout](../../../ui/docs/DESIGN_SYSTEM.md#短屏资源页)
- Keep pagination above the results and the install action at the foot of the separate resource detail pane. On compact Android, the category strip scrolls horizontally when needed.
- Let the global wallpaper show through the detail pane and fixed install area when visible. Use the theme surface under solid backgrounds. Scrollbars use transparent tracks and visible thumbs. Verify both scenarios in light and dark mode. [Resource toolbar](../../../ui/docs/DESIGN_SYSTEM.md#资源工具栏) - [Appearance](../../../ui/docs/DESIGN_SYSTEM.md#外观)
- Use the shared workspace surface for standalone cards, list headers, filter fields and standard action footers. This includes the three instance overview cards, the creation wizard, launch checks, logs and download panels. With visible wallpaper, paint each neutral fill once at the shared opacity. Nested fields and closed menus inherit the panel fill. Tint selected rows within the panel. Use solid surfaces when wallpaper is absent, invisible or still loading. Keep text, icons, focus indicators and menu popups opaque. Desktop navigation uses a 4 px gap between 36 px buttons. The current sidebar route keeps its accent edge while the pointer moves. Check the control against light and dark wallpaper details. [Appearance](../../../ui/docs/DESIGN_SYSTEM.md#外观)

## Implement and verify

1. Reuse semantic tokens and existing controls. Add the smallest shared interface when several callers need the same behavior. Keep GPUI Kit control and theme mapping within the design system.
2. Build pages on the shared shell. Use stable IDs from domain keys, localized accessible names, visible focus, and explicit loading, empty, and error states. Derive task feedback from the current job state. Separate inline metadata with ` - ` in every locale.
   Use `labeled_checkbox` for standalone options with visible text. The mark and label share focus and activation, with an `s1` gap. Keep the checkbox-only control for reserved selection columns.
3. Run `python3 scripts/ui/check_theme.py` after editing color roles or contrast pairs. Inspect the rendered themes, control states, and affected viewports as part of the UI check. [Theme checker](../../../scripts/ui/check_theme.py)
4. Exercise the affected workflow from its normal entry point. Include keyboard focus and restoration, short and wide windows, and localization when the change affects these paths. Record the fixtures, platform, and results. [Workflow checks](../../../ui/docs/DESIGN_SYSTEM.md#定稿流程验收)

For startup, scrolling, rendering, and asset-loading regressions, use the [UI performance skill](../bamboo-launcher-ui-performance/SKILL.md). For APK assembly, JNI, platform lifecycle, and device validation, use the [Android skill](../bamboo-launcher-android/SKILL.md).
