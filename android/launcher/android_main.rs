#![cfg(target_os = "android")]

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicI64, Ordering},
};

mod editor;
mod game;
mod lan_camera;

use android_activity::AndroidApp;
use anyhow::{Context as _, Result};
use bamboo_core::{android::HostHooks, i18n::Locale, tr};
use bamboo_ui::android::{Haptic, Host, Installer, Navigation, StartupAppearance};
use gpui_mobile::android::{jni as activity, window};
use jni::{
    objects::{JObject, JValue},
    sys::{JNIEnv, jboolean, jclass, jfloat, jint, jlong},
};

// Matches `UpdateInstaller` status codes in Java.
const UPDATE_STARTED: i32 = 1;
const UPDATE_NEEDS_PERMISSION: i32 = 2;
const UPDATE_INVALID: i32 = 3;

static LAUNCHER_SURFACE: AtomicI64 = AtomicI64::new(0);

fn with_activity<T>(
    call: impl FnOnce(&mut jni::Env<'_>, &JObject<'_>) -> jni::errors::Result<T>,
) -> Result<T, String> {
    activity::with_env(|env| {
        let activity = activity::activity(env)?;
        call(env, &activity).map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })
    })
}

fn call_activity_void(
    label: &str,
    call: impl FnOnce(&mut jni::Env<'_>, &JObject<'_>) -> jni::errors::Result<()>,
) {
    if let Err(error) = with_activity(call) {
        log::warn!("{label}: {error}");
    }
}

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
        HostHooks {
            start_game,
            processor_executable,
            publish_pack_export,
            room_command,
            open_layout_editor,
            scan_lan: lan_camera::start,
            share_profile: |json, name| {
                gpui_mobile::packages::share::share_text(json, Some(name))
                    .map_err(anyhow::Error::msg)
            },
        },
    );

    if let Some(path) = app.external_data_path().filter(|path| path.is_absolute()) {
        log::info!("Android game files: {}", path.display());
    }

    activity::init_platform(&app);
    let platform = activity::shared_platform().expect("Android GPUI platform");
    match editor::request() {
        Ok(Some((path, language))) => {
            bamboo_ui::android::run_editor(
                platform.into_rc(),
                path,
                language,
                bamboo_ui::android::EditorHost {
                    reduce_motion: system_reduce_motion(),
                    haptic: haptic_feedback,
                    finish: editor::finish,
                    transfer: editor::transfer,
                    set_masked_input_provider: activity::set_masked_input_provider,
                },
            );
            return;
        }
        Ok(None) => {}
        Err(error) => {
            log::error!("Invalid Android window request: {error}");
            return;
        }
    }

    bamboo_ui::android::bind_island_motion(set_island_visible);
    window::set_first_present_callback(bind_launcher_first_present);
    bamboo_ui::android::run(
        platform.into_rc(),
        Host {
            system_reduce_motion: system_reduce_motion(),
            publish_downloads,
            installer: Installer(can_update().then_some(install_update)),
            pin_shortcut,
            resolve_shortcut,
            native_appearance: set_native_appearance,
            navigation: Navigation {
                publish_back: set_can_handle_back,
                haptic: haptic_feedback,
            },
            set_masked_input_provider: activity::set_masked_input_provider,
            trim_atlas: window::trim_primary_atlas,
        },
    );
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LauncherActivity_nativeTrimMemory(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    bamboo_ui::android::trim_memory();
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LauncherActivity_nativeBack(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    bamboo_ui::android::back();
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LauncherActivity_nativeBackGesture(
    _env: *mut JNIEnv,
    _class: jclass,
    phase: jint,
    x: jfloat,
    y: jfloat,
    progress: jfloat,
    from_right: jboolean,
) {
    bamboo_ui::android::back_gesture(phase, x, y, progress, from_right);
}

fn haptic_feedback(kind: Haptic) {
    call_activity_void("Android haptic feedback", |env, activity| {
        env.call_method(
            activity,
            jni::jni_str!("bambooHapticFeedback"),
            jni::jni_sig!("(I)V"),
            &[JValue::Int(kind as i32)],
        )?;
        Ok(())
    });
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
    call_activity_void("Android island visibility", |env, activity| {
        env.call_method(
            activity,
            jni::jni_str!("bambooSetIslandVisible"),
            jni::jni_sig!("(Z)V"),
            &[JValue::Bool(visible.into())],
        )?;
        Ok(())
    });
}

fn set_can_handle_back(enabled: bool) {
    call_activity_void("Android back callback update", |env, activity| {
        env.call_method(
            activity,
            jni::jni_str!("bambooSetCanHandleBack"),
            jni::jni_sig!("(Z)V"),
            &[JValue::Bool(enabled.into())],
        )?;
        Ok(())
    });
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
    with_activity(|env, activity| {
        env.call_method(
            activity,
            jni::jni_str!("bambooCanUpdate"),
            jni::jni_sig!("()Z"),
            &[],
        )?
        .z()
    })
    .unwrap_or(false)
}

fn install_update(package: &bamboo_core::update::AndroidPackage) -> Result<(), String> {
    let result = with_activity(|env, activity| {
        let version = env.new_string(package.version())?;
        let digest = env.new_string(package.sha256())?;
        env.call_method(
            activity,
            jni::jni_str!("bambooInstallUpdate"),
            jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;)I"),
            &[JValue::Object(&version), JValue::Object(&digest)],
        )?
        .i()
    })?;

    match result {
        UPDATE_STARTED => Ok(()),
        UPDATE_NEEDS_PERMISSION => Err(tr!("请在系统设置中允许安装，返回后再次点击安装。").into()),
        UPDATE_INVALID => Err(tr!("安装包的版本、签名或校验值不匹配。").into()),
        _ => Err(tr!("无法启动系统安装，请检查可用空间后重试。").into()),
    }
}

fn pin_shortcut(key: &str, title: &str) -> Result<(), String> {
    let ok = with_activity(|env, activity| {
        let key = env.new_string(key)?;
        let title = env.new_string(title)?;
        env.call_method(
            activity,
            jni::jni_str!("bambooPin"),
            jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Z"),
            &[JValue::Object(&key), JValue::Object(&title)],
        )?
        .z()
    })?;

    if ok {
        Ok(())
    } else {
        Err(tr!("系统桌面未接受快捷方式请求。").into())
    }
}

fn resolve_shortcut(token: i64) -> String {
    with_activity(|env, activity| {
        let folder = env
            .call_method(
                activity,
                jni::jni_str!("bambooShortcutFolder"),
                jni::jni_sig!("(J)Ljava/lang/String;"),
                &[JValue::Long(token)],
            )?
            .l()?;
        Ok(activity::get_string(env, &folder))
    })
    .unwrap_or_default()
}

fn publish_downloads(active: i32, paused: i32) {
    call_activity_void("Download notification", |env, activity| {
        env.call_method(
            activity,
            jni::jni_str!("bambooDownloads"),
            jni::jni_sig!("(II)V"),
            &[JValue::Int(active), JValue::Int(paused)],
        )?;
        Ok(())
    });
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
    with_activity(|env, activity| {
        let operation = env.new_string(operation)?;
        let code = env.new_string(code)?;
        let player = env.new_string(player)?;
        let value = env
            .call_method(
                activity,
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
    })
    .map_err(anyhow::Error::msg)
}

fn publish_pack_export(path: &Path) -> Result<String> {
    let path = path.to_str().context(tr!("Android 导出路径无效"))?;
    let saved = with_activity(|env, activity| {
        let path = env.new_string(path)?;
        let saved = env
            .call_method(
                activity,
                jni::jni_str!("bambooPublishPackExport"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&path)],
            )?
            .l()?;

        Ok((!saved.is_null()).then(|| activity::get_string(env, &saved)))
    })
    .map_err(anyhow::Error::msg)?;
    saved.context(tr!("无法将文件保存到系统下载目录"))
}

fn processor_executable() -> Result<PathBuf> {
    with_activity(|env, activity| {
        let info = env
            .call_method(
                activity,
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
        call_activity_void(
            "Android launcher first frame notification",
            |env, activity| {
                env.call_method(
                    activity,
                    jni::jni_str!("bambooLauncherFramePresented"),
                    jni::jni_sig!("(J)V"),
                    &[JValue::Long(surface)],
                )?;
                Ok(())
            },
        );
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

fn set_native_appearance(startup: StartupAppearance) {
    call_activity_void("Android startup appearance", |env, activity| {
        let colors = env.new_int_array(startup.colors.len())?;
        colors.set_region(env, 0, &startup.colors)?;
        env.call_method(
            activity,
            jni::jni_str!("bambooSetStartupAppearance"),
            jni::jni_sig!("([IFFZ)V"),
            &[
                JValue::Object(&colors),
                JValue::Float(startup.page_padding_dp),
                JValue::Float(startup.track_height_dp),
                JValue::Bool(startup.reduce_motion.into()),
            ],
        )?;
        Ok(())
    });
}

fn open_layout_editor(controls_path: &Path, language: &str) -> Result<()> {
    let controls_str = controls_path.to_string_lossy();

    with_activity(|env, activity| {
        let controls = env.new_string(controls_str.as_ref())?;
        let language = env.new_string(language)?;
        env.call_method(
            activity,
            jni::jni_str!("bambooOpenLayoutEditor"),
            jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[JValue::Object(&controls), JValue::Object(&language)],
        )?;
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

    with_activity(|env, activity| {
        let path = env.new_string(path)?;
        let directory = env.new_string(directory)?;
        let ready = env.new_string(ready)?;
        let layout = env.new_string(&layout)?;
        let language = env.new_string(language)?;
        let controls_file = env.new_string(&controls_file)?;

        env.call_method(
            activity,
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
        )?;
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
extern "system" fn Java_com_eurya0x13_bamboo_launcher_BambooGpuiActivity_nativeDisplayCutout(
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
    ime_bottom: jint,
) {
    bamboo_ui::android::update_cutout(
        [left, top, right, bottom],
        [[left_start, left_end], [right_start, right_end]],
        [waterfall_left, waterfall_right],
        ime_bottom,
    );
}
