use std::{
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
};

use gpui_mobile::android::jni as mobile_jni;
use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    jni_sig, jni_str,
    objects::{JClass, JString, JValue},
    sys::jboolean,
};

type TransferResult = Result<bool, String>;
type PendingTransfer = (PathBuf, mpsc::Sender<TransferResult>);
static PENDING: Mutex<Option<PendingTransfer>> = Mutex::new(None);

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_finishProjectFolder<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    directory: JString<'local>,
    accepted: jboolean,
    error: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let directory = PathBuf::from(directory.try_to_string(env)?);
        let error = error.try_to_string(env)?;
        let mut pending = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending
            .as_ref()
            .is_some_and(|(expected, _)| *expected == directory)
            && let Some((_, sender)) = pending.take()
        {
            let _ = sender.send(if error.is_empty() {
                Ok(accepted)
            } else {
                Err(error)
            });
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

pub(super) fn request(
    directory: &Path,
    export: bool,
) -> Result<mpsc::Receiver<TransferResult>, String> {
    let (sender, receiver) = mpsc::channel();
    {
        let mut pending = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.is_some() {
            return Err("A project folder picker is already open".into());
        }
        *pending = Some((directory.to_path_buf(), sender));
    }
    let result = mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let request = |env: &mut jni::Env<'_>| -> jni::errors::Result<()> {
            let directory = env.new_string(directory.to_string_lossy())?;
            env.call_method(
                &activity,
                jni_str!("requestProjectFolder"),
                jni_sig!("(Ljava/lang/String;Z)V"),
                &[JValue::Object(&directory), JValue::Bool(export)],
            )?;
            Ok(())
        };
        request(env).map_err(|error| error.to_string())
    });
    if let Err(error) = result {
        PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        return Err(error);
    }
    Ok(receiver)
}
