use std::{path::Path, sync::LazyLock};

use async_channel::{Receiver, Sender};
use gpui_mobile::android::jni as mobile_jni;
use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    jni_sig, jni_str,
    objects::{JClass, JString, JValue},
    strings::JNIStr,
};

static VIEWED: LazyLock<(Sender<String>, Receiver<String>)> =
    LazyLock::new(async_channel::unbounded);

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_receiveViewedProject<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    uri: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let _ = VIEWED.0.try_send(uri.try_to_string(env)?);
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

pub(super) fn viewed_files() -> Receiver<String> {
    VIEWED.1.clone()
}

pub(super) fn stage_viewed(uri: &str, destination: &Path) -> Result<(), String> {
    transfer(
        jni_str!("stageViewedProject"),
        uri,
        &destination.to_string_lossy(),
    )
}

pub(super) fn pack(folder: &Path, destination: &Path) -> Result<(), String> {
    transfer(
        jni_str!("packProject"),
        &folder.to_string_lossy(),
        &destination.to_string_lossy(),
    )
}

pub(super) fn unpack(source: &Path, folder: &Path) -> Result<(), String> {
    transfer(
        jni_str!("unpackProject"),
        &source.to_string_lossy(),
        &folder.to_string_lossy(),
    )
}

pub(super) fn share(path: &Path, mime_type: &str) -> Result<(), String> {
    transfer(
        jni_str!("showFileShare"),
        &path.to_string_lossy(),
        mime_type,
    )
}

fn transfer(method: &JNIStr, first: &str, second: &str) -> Result<(), String> {
    let status = mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let call = |env: &mut jni::Env<'_>| -> jni::errors::Result<String> {
            let first = env.new_string(first)?;
            let second = env.new_string(second)?;
            let returned = env
                .call_method(
                    &activity,
                    method,
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                    &[JValue::Object(&first), JValue::Object(&second)],
                )?
                .l()?;
            JString::cast_local(env, returned)?.try_to_string(env)
        };
        call(env).map_err(|error| error.to_string())
    })?;
    if status.is_empty() {
        Ok(())
    } else {
        Err(crate::document_result::picker_error(
            status,
            crate::gpui_roll::ui_language(),
        ))
    }
}
