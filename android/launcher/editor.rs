//! Only the non-exported editor Activity may open the editor process.
//! Never dispatch from arbitrary extras on the public launcher intent.
use super::*;
use jni::objects::JString;

pub(super) fn request() -> Result<Option<(PathBuf, String)>, String> {
    let class = with_activity(|env, activity| {
        let class = env.get_object_class(activity)?;
        let name = env
            .call_method(
                class,
                jni::jni_str!("getName"),
                jni::jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        Ok(activity::get_string(env, &name))
    })?;
    if class != "dev.bamboo.game.LayoutEditorActivity" {
        return Ok(None);
    }

    let (file, language) = with_activity(|env, activity| {
        let path = env
            .call_method(
                activity,
                jni::jni_str!("bambooEditorFile"),
                jni::jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let language = env
            .call_method(
                activity,
                jni::jni_str!("bambooEditorLanguage"),
                jni::jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        Ok((
            activity::get_string(env, &path),
            activity::get_string(env, &language),
        ))
    })?;
    let path = bamboo_core::android::touch_controls_path().ok_or("Missing controls directory")?;
    if path != Path::new(&file) {
        return Err("Unexpected touch profile location".into());
    }
    Ok(Some((path, language)))
}

pub(super) fn finish(saved: bool) {
    call_activity_void("Close controls editor", |env, activity| {
        env.call_method(
            activity,
            jni::jni_str!("bambooFinishEditor"),
            jni::jni_sig!("(Z)V"),
            &[JValue::Bool(saved.into())],
        )?;
        Ok(())
    });
}

pub(super) fn transfer(action: i32, json: &str) {
    call_activity_void("Transfer controls profile", |env, activity| {
        let json = env.new_string(json)?;
        env.call_method(
            activity,
            jni::jni_str!("bambooTransferProfile"),
            jni::jni_sig!("(ILjava/lang/String;)V"),
            &[JValue::Int(action), JValue::Object(&json)],
        )?;
        Ok(())
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_LayoutEditorActivity_nativeBack(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    bamboo_ui::android::editor_back();
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_bamboo_game_LayoutEditorActivity_nativeImport(
    _env: *mut JNIEnv,
    _class: jclass,
    json: JString<'_>,
) {
    bamboo_ui::android::editor_imported(json.to_string());
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LauncherActivity_nativeLayoutSaved(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    bamboo_ui::android::layout_saved();
}
