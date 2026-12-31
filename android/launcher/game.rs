//! JNI for the separate, non-focusable GPUI surface in the game process.
use super::*;
use bamboo_ui::android::game;
use gpui_mobile::android::host;
use jni::objects::{JFloatArray, JString};
use jni::{EnvUnowned, errors::ThrowRuntimeExAndDefault};
use ndk::native_window::NativeWindow;
use std::sync::Once;

static PANEL_SURFACE: AtomicI64 = AtomicI64::new(0);

fn bind_panel_present() -> window::FirstPresentCallback {
    // The host binds this token while creating the swapchain, not at callback time.
    let generation = PANEL_SURFACE.load(Ordering::Acquire);
    Box::new(move || {
        call_activity_void("GPUI game panel first frame", |env, activity| {
            env.call_method(
                activity,
                jni::jni_str!("bambooGameFramePresented"),
                jni::jni_sig!("(J)V"),
                &[JValue::Long(generation)],
            )?;
            Ok(())
        });
    })
}

fn send(session: i64, action: &str, value: i32, text: &str) {
    call_activity_void("Game settings", |env, activity| {
        let action = env.new_string(action)?;
        let text = env.new_string(text)?;
        env.call_method(
            activity,
            jni::jni_str!("bambooGameAction"),
            jni::jni_sig!("(JLjava/lang/String;ILjava/lang/String;)V"),
            &[
                JValue::Long(session),
                JValue::Object(&action),
                JValue::Int(value),
                JValue::Object(&text),
            ],
        )?;
        Ok(())
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_GamePanel_nativeOpen(
    mut env: EnvUnowned<'_>,
    _: jclass,
    owner: JObject<'_>,
    private_dir: JString<'_>,
    session: jlong,
    options: JString<'_>,
) -> jboolean {
    env.with_env(|env| -> Result<_, jni::errors::Error> {
        if let Err(error) = activity::set_host_activity(env, &owner) {
            log::error!("Cannot bind game activity: {error}");
            return Ok(false);
        }
        static START: Once = Once::new();
        START.call_once(|| {
            android_logger::init_once(
                android_logger::Config::default()
                    .with_max_level(log::LevelFilter::Info)
                    .with_tag("BambooPanel"),
            );
            activity::install_panic_hook();
            bamboo_core::android::init_host_files(PathBuf::from(private_dir.to_string()));
            window::set_first_present_callback(bind_panel_present);
            host::enable_overlay();
            host::start_with_assets(game::LauncherAssets, |cx| {
                if let Some(platform) = activity::shared_platform() {
                    game::launch(
                        cx,
                        platform.into_rc(),
                        send,
                        haptic_feedback,
                        activity::set_masked_input_provider,
                    );
                }
            });
        });
        Ok(game::open(session, &options.to_string()))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
    .into()
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_GamePanel_nativeSurface(
    env: *mut JNIEnv,
    _: jclass,
    surface: jni::sys::jobject,
    density: jfloat,
    generation: jlong,
) -> jboolean {
    // The Java callback owns a live Surface for this call. NDK takes its own reference.
    let Some(window) = (unsafe { NativeWindow::from_surface(env.cast(), surface.cast()) }) else {
        return false.into();
    };
    PANEL_SURFACE.store(generation, Ordering::Release);
    host::surface_created(window, density);
    host::resumed();
    true.into()
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_GamePanel_nativeDetach(_: *mut JNIEnv, _: jclass) {
    host::paused();
    host::surface_destroyed();
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_GamePanel_nativeStartup(
    _: *mut JNIEnv,
    _: jclass,
    session: jlong,
    snapshot: JString<'_>,
) {
    game::startup_progress(session, &snapshot.to_string());
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_GamePanel_nativeInput(
    _: *mut JNIEnv,
    _: jclass,
    session: jlong,
    action: jint,
) {
    game::input(session, action);
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_GamePanel_nativeTouch(
    mut env: EnvUnowned<'_>,
    _: jclass,
    action: jint,
    index: jint,
    time_ns: jlong,
    count: jint,
    data: JFloatArray<'_>,
) {
    env.with_env(|env| -> Result<_, jni::errors::Error> {
        let mut points = [host::Pointer {
            id: 0,
            x: 0.,
            y: 0.,
        }; 32];
        let mut values = [0.; 96];
        if !(1..=32).contains(&count) {
            return Ok(());
        }
        let points = &mut points[..count as usize];
        data.get_region(env, 0, &mut values[..points.len() * 3])?;
        for (point, sample) in points.iter_mut().zip(values.chunks_exact(3)) {
            point.id = sample[0] as i32;
            point.x = sample[1];
            point.y = sample[2];
        }
        if action == -1 {
            // Android 13 can reject one pointer without cancelling the entire stream.
            if let Some(pointer) = points.get(index as usize) {
                host::motion_event_at(3, 0, std::slice::from_ref(pointer), time_ns);
            }
        } else {
            host::motion_event_at(action as u32, index as usize, points, time_ns);
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_GamePanel_nativeKey(
    _: *mut JNIEnv,
    _: jclass,
    key: jint,
    action: jint,
    meta: jint,
) {
    host::key(key, action, meta);
}

/// The physical control rectangles and joystick positions come from native hit testing.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_GamePanel_nativeDisplay(
    mut env: EnvUnowned<'_>,
    _: jclass,
    session: jlong,
    epoch: jint,
    data: JFloatArray<'_>,
) {
    const STRIDE: usize = game::DISPLAY_STRIDE;
    const LIMIT: usize = (bamboo_core::touch_controls::MAX_WIDGETS + 2) * STRIDE;
    env.with_env(|env| -> Result<_, jni::errors::Error> {
        let len = data.len(env)?;
        if len > LIMIT || !len.is_multiple_of(STRIDE) {
            return Ok(());
        }
        let mut samples = [0.; LIMIT];
        if len != 0 {
            data.get_region(env, 0, &mut samples[..len])?;
        }
        game::display(session, epoch, &samples[..len]);
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Validate the fixed slots supplied by GameInputKeys.Settings. The separate
/// rendering probe has no launcher library and uses the platform defaults.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_GameWindow_validInputSlots(
    mut env: EnvUnowned<'_>,
    _: jclass,
    values: jni::objects::JIntArray<'_>,
) -> jlong {
    env.with_env(|env| -> Result<_, jni::errors::Error> {
        let len = values.len(env)?;
        let mut slots = [0; 64];
        if len > slots.len() {
            return Ok(0);
        }
        values.get_region(env, 0, &mut slots[..len])?;
        Ok(game::valid_input_slots(&slots[..len]) as jlong)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_FrameRateHud_nativeSample(
    _: *mut JNIEnv,
    _: jclass,
    session: jlong,
    mask: jint,
    rates: jlong,
    cpu: jint,
    rss: jlong,
    temperature: jint,
) {
    game::publish_hud(session, mask, rates, cpu, rss, temperature);
}
