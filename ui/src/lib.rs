#[macro_use]
extern crate bamboo_core;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(all(test, not(target_os = "android")))]
#[path = "android/game/hud.rs"]
mod game_hud;
#[cfg(all(test, not(target_os = "android")))]
#[path = "android/game/startup.rs"]
mod game_startup;
#[cfg(target_os = "android")]
use bamboo_design::android_insets;
use bamboo_design::{design_system, i18n};
mod control_binding;
mod controls_editor;
mod desktop;
#[cfg(any(target_os = "android", test))]
mod game_input;
#[cfg(any(target_os = "android", test))]
mod game_log;

#[cfg(not(target_os = "android"))]
pub use bamboo_ui_lua::run as run_lua_ui;

pub(crate) use bamboo_core::minecraft;

#[cfg(not(target_os = "android"))]
pub fn run_desktop() {
    use gpui_kit::{
        AppContext as _, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, init,
        open_window,
    };

    use design_system::tokens::{DESKTOP_INITIAL_CLIENT, PHONE_VIEWPORT};
    use design_system::{Appearance, register_fonts};
    use desktop::{AppShell, LauncherAssets};

    let platform = gpui_kit::platform::current_platform(false);
    let fonts = platform.text_system();
    let application = Application::with_platform(platform);
    application.with_assets(LauncherAssets).run(move |cx| {
        bamboo_gpui_effects::install(cx, fonts);
        init(cx);
        register_fonts(cx);
        Appearance::Dark.apply(cx);
        let bounds = Bounds::centered(None, DESKTOP_INITIAL_CLIENT, cx);
        let opening = open_window(
            WindowOptions {
                #[cfg(target_os = "linux")]
                app_id: Some("com.eurya0x13.BambooLauncher".into()),
                titlebar: Some(TitlebarOptions {
                    title: Some("Bamboo Launcher".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(PHONE_VIEWPORT),
                ..Default::default()
            },
            cx,
            |window, cx| {
                #[cfg(target_os = "linux")]
                if let Err(error) = desktop::x11::set_scaled_minimum(window, PHONE_VIEWPORT) {
                    log::warn!("Could not update the X11 minimum window size: {error}");
                }

                let shell = cx.new(|cx| {
                    let view = AppShell::new(window, cx);
                    #[cfg(any(windows, target_os = "linux"))]
                    view.start_tray(window, cx);
                    view.schedule_desktop_request(window, cx);
                    view
                });
                AppShell::mount(shell, cx)
            },
        );
        cx.spawn(async move |cx| {
            opening.await.expect("failed to open window");
            cx.update(|cx| cx.activate(true));
        })
        .detach();
    });
}
