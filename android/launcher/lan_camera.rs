use super::{JValue, Result, jboolean, jclass, jint, jlong, tr, with_activity};
use bamboo_core::{android::LanScanReply, minecraft::lan};
use jni::{EnvUnowned, errors::ThrowRuntimeExAndDefault, objects::JByteArray};
use std::sync::{
    Mutex,
    atomic::{AtomicI64, Ordering},
};

static NEXT: AtomicI64 = AtomicI64::new(1);
static SCAN: Mutex<Option<(i64, LanScanReply)>> = Mutex::new(None);

pub(super) fn start(reply: LanScanReply) -> Result<()> {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let previous = SCAN.lock().unwrap().replace((id, reply));
    if let Some((_, reply)) = previous {
        reply(Ok(None));
    }

    let result = with_activity(|env, activity| {
        let title = env.new_string(tr!("扫描配对二维码"))?;
        let cancel = env.new_string(tr!("取消"))?;
        env.call_method(
            activity,
            jni::jni_str!("bambooScanLan"),
            jni::jni_sig!("(JLjava/lang/String;Ljava/lang/String;)V"),
            &[
                JValue::Long(id),
                JValue::Object(&title),
                JValue::Object(&cancel),
            ],
        )?;
        Ok(())
    });
    if result.is_err() {
        finish(id, Ok(None));
    }
    result.map_err(anyhow::Error::msg)
}

fn finish(id: i64, result: Result<Option<String>>) {
    // Permission and camera callbacks can arrive after a new scan has started.
    let reply = SCAN.lock().unwrap().take_if(|(token, _)| *token == id);
    if let Some((_, reply)) = reply {
        reply(result);
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LanCamera_nativeFrame(
    mut env: EnvUnowned<'_>,
    _: jclass,
    id: jlong,
    pixels: JByteArray<'_>,
    width: jint,
    height: jint,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<bool> {
        if !SCAN
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|(token, _)| *token == id)
        {
            return Ok(true);
        }
        if !(1..=1280 * 720).contains(&env.get_array_length(&pixels)?) {
            return Ok(false);
        }

        let pixels = env.convert_byte_array(&pixels)?;
        let Some(code) = lan::invitation_from_luma(width as u32, height as u32, pixels) else {
            return Ok(false);
        };
        finish(id, Ok(Some(code)));
        Ok(true)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
    .into()
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_eurya0x13_bamboo_launcher_LanCamera_nativeEnd(
    _: EnvUnowned<'_>,
    _: jclass,
    id: jlong,
    reason: jint,
) {
    let result = match reason {
        0 => Ok(None),
        1 => Err(anyhow::anyhow!(tr!(
            "未获相机权限。可以选择图片或粘贴配对码。"
        ))),
        _ => Err(anyhow::anyhow!(tr!(
            "相机不可用。可以选择图片或粘贴配对码。"
        ))),
    };
    finish(id, result);
}
