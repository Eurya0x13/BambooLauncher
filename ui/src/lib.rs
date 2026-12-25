#[macro_use]
extern crate bamboo_core;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
use bamboo_design::android_insets;
use bamboo_design::{design_system, i18n};
mod desktop;

#[cfg(not(target_os = "android"))]
pub use bamboo_ui_lua::run as run_lua_ui;

pub(crate) use bamboo_core::minecraft;

#[cfg(not(target_os = "android"))]
pub fn run_desktop() {
    use gpui_kit::{
        AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, application, init,
        open_window, px, size,
    };

    use design_system::tokens::DESKTOP_MIN_CLIENT;
    use design_system::{Appearance, register_fonts};
    use desktop::{AppShell, LauncherAssets};

    application().with_assets(LauncherAssets).run(|cx| {
        init(cx);
        register_fonts(cx);
        Appearance::Dark.apply(cx);
        let initial_size = size(
            DESKTOP_MIN_CLIENT.width,
            px(680.).max(DESKTOP_MIN_CLIENT.height),
        );
        let bounds = Bounds::centered(None, initial_size, cx);
        open_window(
            WindowOptions {
                #[cfg(target_os = "linux")]
                app_id: Some("com.eurya0x13.BambooLauncher".into()),
                titlebar: Some(TitlebarOptions {
                    title: Some("Bamboo Launcher".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(DESKTOP_MIN_CLIENT),
                ..Default::default()
            },
            cx,
            |window, cx| {
                cx.new(|cx| {
                    let view = AppShell::new(window, cx);
                    #[cfg(any(windows, target_os = "linux"))]
                    view.start_tray(window, cx);
                    view.schedule_desktop_request(window, cx);
                    view
                })
            },
        )
        .expect("failed to open window");
        cx.activate(true);
    });
}
