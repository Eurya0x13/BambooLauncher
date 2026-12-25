#![cfg(target_os = "android")]

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicI64, Ordering},
};

use android_activity::AndroidApp;
use anyhow::{Context as _, Result};
use bamboo_core::{i18n::Locale, tr};
use bamboo_ui::android::StartupAppearance;
use gpui_kit::Application;
use gpui_mobile::android::{jni as activity, window};
use jni::{
    objects::JValue,
    sys::{JNIEnv, jclass, jfloat, jint, jlong},
};

static LAUNCHER_SURFACE: AtomicI64 = AtomicI64::new(0);

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("BambooLauncher"),
    );
    activity::install_panic_hook();
    bamboo_core::android::init(
        &app,
        start_game,
        processor_executable,
        publish_pack_export,
        room_command,
        open_layout_editor,
        |json, name| {
            gpui_mobile::packages::share::share_text(json, Some(name)).map_err(anyhow::Error::msg)
        },
    );

    if let Some(path) = app.external_data_path().filter(|path| path.is_absolute()) {
        log::info!("Android game files: {}", path.display());
    }

    bamboo_ui::android::bind_island_motion(set_island_visible);
    window::set_touch_observer(bamboo_ui::android::observe_touch);
    window::set_first_present_callback(bind_launcher_first_present);
    activity::init_platform(&app);
    let platform = activity::shared_platform().expect("Android GPUI platform");
    bamboo_ui::android::run(
        Application::with_platform(platform.into_rc()),
        system_reduce_motion(),
        publish_downloads,
        bamboo_ui::android::Installer(can_update().then_some(install_update)),
        pin_shortcut,
        resolve_shortcut,
        set_native_appearance,
        bamboo_ui::android::Navigation {
            publish_back: set_can_handle_back,
            long_press: long_press_feedback,
        },
        activity::set_native_editor_hint_provider,
    );
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LauncherActivity_nativeBack(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    bamboo_ui::android::back();
}

fn long_press_feedback() {
    if let Err(error) = activity::with_env(|env| {
        let activity = activity::activity(env)?;
        env.call_method(
            &activity,
            jni::jni_str!("bambooLongPressFeedback"),
            jni::jni_sig!("()V"),
            &[],
        )
        .map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })?;
        Ok(())
    }) {
        log::warn!("Android long press feedback: {error}");
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_IslandMotion_nativePose(
    _env: *mut JNIEnv,
    _class: jclass,
    rotation: jint,
    w: jfloat,
    x: jfloat,
    y: jfloat,
    z: jfloat,
) {
    bamboo_ui::android::island_pose(rotation, [w, x, y, z]);
}

fn set_island_visible(visible: bool) {
    if let Err(error) = activity::with_env(|env| {
        let activity = activity::activity(env)?;
        env.call_method(
            &activity,
            jni::jni_str!("bambooSetIslandVisible"),
            jni::jni_sig!("(Z)V"),
            &[JValue::Bool(visible.into())],
        )
        .map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })?;
        Ok(())
    }) {
        log::warn!("Android island visibility: {error}");
    }
}

fn set_can_handle_back(enabled: bool) {
    if let Err(error) = activity::with_env(|env| {
        let activity = activity::activity(env)?;
        env.call_method(
            &activity,
            jni::jni_str!("bambooSetCanHandleBack"),
            jni::jni_sig!("(Z)V"),
            &[JValue::Bool(enabled.into())],
        )
        .map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })?;
        Ok(())
    }) {
        log::warn!("Android back callback update: {error}");
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LauncherActivity_nativeShortcut(
    _env: *mut JNIEnv,
    _class: jclass,
    token: jlong,
) {
    bamboo_ui::android::shortcut(token);
}

fn can_update() -> bool {
    activity::with_env(|env| {
        let object = activity::activity(env)?;

        env.call_method(
            &object,
            jni::jni_str!("bambooCanUpdate"),
            jni::jni_sig!("()Z"),
            &[],
        )
        .and_then(|v| v.z())
        .map_err(|e| {
            let _ = env.exception_clear();
            e.to_string()
        })
    })
    .unwrap_or(false)
}

fn install_update(package: &bamboo_core::update::AndroidPackage) -> Result<(), String> {
    activity::with_env(|env| {
        let object = activity::activity(env)?;
        let version = env
            .new_string(package.version())
            .map_err(|e| e.to_string())?;
        let digest = env
            .new_string(package.sha256())
            .map_err(|e| e.to_string())?;
        let result = env
            .call_method(
                &object,
                jni::jni_str!("bambooInstallUpdate"),
                jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;)I"),
                &[JValue::Object(&version), JValue::Object(&digest)],
            )
            .and_then(|v| v.i())
            .map_err(|e| {
                let _ = env.exception_clear();
                e.to_string()
            })?;

        match result {
            1 => Ok(()),
            2 => Err(tr!("请在系统设置中允许安装，返回后再次点击安装。").into()),
            3 => Err(tr!("安装包的版本、签名或校验值不匹配。").into()),
            _ => Err(tr!("无法启动系统安装，请检查可用空间后重试。").into()),
        }
    })
}

fn pin_shortcut(key: &str, title: &str) -> Result<(), String> {
    activity::with_env(|env| {
        let object = activity::activity(env)?;
        let key = env.new_string(key).map_err(|e| e.to_string())?;
        let title = env.new_string(title).map_err(|e| e.to_string())?;
        let ok = env
            .call_method(
                &object,
                jni::jni_str!("bambooPin"),
                jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Z"),
                &[JValue::Object(&key), JValue::Object(&title)],
            )
            .and_then(|v| v.z())
            .map_err(|e| {
                let _ = env.exception_clear();
                e.to_string()
            })?;

        if ok {
            Ok(())
        } else {
            Err(tr!("系统桌面未接受快捷方式请求。").into())
        }
    })
}

fn resolve_shortcut(token: i64) -> String {
    activity::with_env(|env| {
        let object = activity::activity(env)?;
        let folder = env
            .call_method(
                &object,
                jni::jni_str!("bambooShortcutFolder"),
                jni::jni_sig!("(J)Ljava/lang/String;"),
                &[JValue::Long(token)],
            )
            .and_then(|v| v.l())
            .map_err(|e| {
                let _ = env.exception_clear();
                e.to_string()
            })?;
        Ok(activity::get_string(env, &folder))
    })
    .unwrap_or_default()
}

fn publish_downloads(active: i32, paused: i32) {
    if let Err(error) = activity::with_env(|env| {
        let object = activity::activity(env)?;
        env.call_method(
            &object,
            jni::jni_str!("bambooDownloads"),
            jni::jni_sig!("(II)V"),
            &[JValue::Int(active), JValue::Int(paused)],
        )
        .map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })?;
        Ok(())
    }) {
        log::warn!("Download notification: {error}");
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_DownloadService_nativeAction(
    _env: *mut JNIEnv,
    _class: jclass,
    action: jint,
) {
    bamboo_ui::android::download_action(action);
}

fn system_reduce_motion() -> bool {
    activity::with_env(|env| {
        env.call_static_method(
            jni::jni_str!("android/animation/ValueAnimator"),
            jni::jni_str!("areAnimatorsEnabled"),
            jni::jni_sig!("()Z"),
            &[],
        )
        .and_then(|value| value.z())
        .map(|enabled| !enabled)
        .map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })
    })
    .unwrap_or(false)
}

fn room_command(operation: &str, code: &str, player: &str) -> Result<String> {
    activity::with_env(|env| {
        let activity = activity::activity(env)?;
        let result = (|| -> jni::errors::Result<String> {
            let operation = env.new_string(operation)?;
            let code = env.new_string(code)?;
            let player = env.new_string(player)?;
            let value = env
                .call_method(
                    &activity,
                    jni::jni_str!("bambooRoomCommand"),
                    jni::jni_sig!(
                        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"
                    ),
                    &[
                        JValue::Object(&operation),
                        JValue::Object(&code),
                        JValue::Object(&player),
                    ],
                )?
                .l()?;

            Ok(activity::get_string(env, &value))
        })();

        result.map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })
    })
    .map_err(anyhow::Error::msg)
}

fn publish_pack_export(path: &Path) -> Result<String> {
    let path = path.to_str().context(tr!("Android 导出路径无效"))?;
    let saved = activity::with_env(|env| {
        let activity = activity::activity(env)?;
        let path = env.new_string(path).map_err(|error| error.to_string())?;
        let result = env
            .call_method(
                &activity,
                jni::jni_str!("bambooPublishPackExport"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&path)],
            )
            .and_then(|value| value.l());

        match result {
            Ok(saved) if !saved.is_null() => Ok(Some(activity::get_string(env, &saved))),
            Ok(_) => Ok(None),
            Err(error) => {
                let _ = env.exception_clear();
                Err(error.to_string())
            }
        }
    })
    .map_err(anyhow::Error::msg)?;
    saved.context(tr!("无法将文件保存到系统下载目录"))
}

fn processor_executable() -> Result<PathBuf> {
    activity::with_env(|env| {
        let activity = activity::activity(env)?;
        let result = (|| -> jni::errors::Result<String> {
            let info = env
                .call_method(
                    &activity,
                    jni::jni_str!("getApplicationInfo"),
                    jni::jni_sig!("()Landroid/content/pm/ApplicationInfo;"),
                    &[],
                )?
                .l()?;
            let directory = env
                .get_field(
                    &info,
                    jni::jni_str!("nativeLibraryDir"),
                    jni::jni_sig!("Ljava/lang/String;"),
                )?
                .l()?;
            Ok(activity::get_string(env, &directory))
        })();

        result.map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })
    })
    .map_err(anyhow::Error::msg)
    .and_then(|path| {
        let executable = PathBuf::from(path).join("libbamboo_java_processor.so");
        anyhow::ensure!(
            executable.is_absolute() && executable.is_file(),
            tr!("APK 缺少 Java 安装处理器入口")
        );
        Ok(executable)
    })
}

fn bind_launcher_first_present() -> window::FirstPresentCallback {
    let surface = LAUNCHER_SURFACE.load(Ordering::Acquire);

    Box::new(move || {
        if let Err(error) = activity::with_env(|env| {
            let activity = activity::activity(env)?;
            env.call_method(
                &activity,
                jni::jni_str!("bambooLauncherFramePresented"),
                jni::jni_sig!("(J)V"),
                &[JValue::Long(surface)],
            )
            .map_err(|error| {
                let _ = env.exception_clear();
                error.to_string()
            })?;
            Ok(())
        }) {
            log::warn!("Android launcher first frame notification: {error}");
        }
    })
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LauncherActivity_nativeLauncherSurfaceCreated(
    _env: *mut JNIEnv,
    _class: jclass,
    surface: jlong,
) {
    LAUNCHER_SURFACE.store(surface, Ordering::Release);
}

fn set_native_appearance(editor: [i32; 4], startup: StartupAppearance) {
    activity::set_native_editor_colors(editor);

    if let Err(error) = activity::with_env(|env| {
        let activity = activity::activity(env)?;
        let colors = env
            .new_int_array(startup.colors.len())
            .map_err(|error| error.to_string())?;
        colors
            .set_region(env, 0, &startup.colors)
            .map_err(|error| error.to_string())?;
        env.call_method(
            &activity,
            jni::jni_str!("bambooSetStartupAppearance"),
            jni::jni_sig!("([IFFZ)V"),
            &[
                JValue::Object(&colors),
                JValue::Float(startup.page_padding_dp),
                JValue::Float(startup.track_height_dp),
                JValue::Bool(startup.reduce_motion.into()),
            ],
        )
        .map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })?;

        Ok(())
    }) {
        log::warn!("Android startup appearance: {error}");
    }
}

fn open_layout_editor(controls_path: &Path, language: &str) -> Result<()> {
    let controls_str = controls_path.to_string_lossy();

    activity::with_env(|env| {
        let activity = activity::activity(env)?;
        let controls = env
            .new_string(controls_str.as_ref())
            .map_err(|error| error.to_string())?;
        let language = env
            .new_string(language)
            .map_err(|error| error.to_string())?;

        env.call_method(
            &activity,
            jni::jni_str!("bambooOpenLayoutEditor"),
            jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[JValue::Object(&controls), JValue::Object(&language)],
        )
        .map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })?;

        Ok(())
    })
    .map_err(anyhow::Error::msg)
}

fn start_game(
    id: i64,
    path: &str,
    ready: &str,
    directory: &str,
    options: &bamboo_core::minecraft::settings::GameOptions,
) -> Result<()> {
    let language = match Locale::current() {
        Locale::Chinese => "zh-CN",
        Locale::English => "en-US",
    };
    let controls_path = bamboo_core::android::touch_controls_path();
    let layout = bamboo_core::touch_controls::layout_for_instance(
        controls_path.as_deref(),
        language,
        options.touch_profile.as_deref(),
    )?;
    let controls_file = controls_path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    activity::with_env(|env| {
        let activity = activity::activity(env)?;
        let path = env.new_string(path).map_err(|error| error.to_string())?;
        let directory = env.new_string(directory).map_err(|e| e.to_string())?;
        let ready = env.new_string(ready).map_err(|error| error.to_string())?;
        let layout = env.new_string(&layout).map_err(|error| error.to_string())?;
        let language = env
            .new_string(language)
            .map_err(|error| error.to_string())?;
        let controls_file = env
            .new_string(&controls_file)
            .map_err(|error| error.to_string())?;

        env.call_method(
            &activity,
            jni::jni_str!("bambooStartGame"),
            jni::jni_sig!(
                "(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/\
                    String;Ljava/lang/String;Ljava/lang/String;IZ)V"
            ),
            &[
                JValue::Long(id),
                JValue::Object(&path),
                JValue::Object(&ready),
                JValue::Object(&language),
                JValue::Object(&layout),
                JValue::Object(&controls_file),
                JValue::Object(&directory),
                JValue::Int(options.render_percent.unwrap_or(100).into()),
                JValue::Bool(options.touch_profile.is_some()),
            ],
        )
        .map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })?;

        Ok(())
    })
    .map_err(anyhow::Error::msg)
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LauncherActivity_nativeGameResult(
    _env: *mut JNIEnv,
    _class: jclass,
    id: jlong,
    code: jint,
) {
    bamboo_core::android::game_result(id, code);
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LauncherActivity_nativeDisplayCutout(
    _env: *mut JNIEnv,
    _class: jclass,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
    left_start: jint,
    left_end: jint,
    right_start: jint,
    right_end: jint,
    waterfall_left: jint,
    waterfall_right: jint,
) {
    bamboo_ui::android::update_cutout(
        [left, top, right, bottom],
        [[left_start, left_end], [right_start, right_end]],
        [waterfall_left, waterfall_right],
    );
}
