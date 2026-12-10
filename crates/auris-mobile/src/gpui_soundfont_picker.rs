use std::{
    path::{Component, Path, PathBuf},
    sync::{Mutex, mpsc},
};

use gpui_mobile::android::jni as mobile_jni;
use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    jni_sig, jni_str,
    objects::{JClass, JString, JValue},
};

pub(super) type PickResult = Result<Option<PathBuf>, String>;
type PendingPick = (PathBuf, mpsc::Sender<PickResult>);
static PENDING: Mutex<Option<PendingPick>> = Mutex::new(None);

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_finishSoundFontPick<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    directory: JString<'local>,
    name: JString<'local>,
    error: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let directory = PathBuf::from(directory.try_to_string(env)?);
        let name = name.try_to_string(env)?;
        let error = error.try_to_string(env)?;
        let mut pending = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending
            .as_ref()
            .is_none_or(|(expected, _)| *expected != directory)
        {
            return Ok(());
        }
        if let Some((directory, sender)) = pending.take() {
            let mut components = Path::new(&name).components();
            let basename = matches!(
                (components.next(), components.next()),
                (Some(Component::Normal(_)), None)
            );
            let result = if !error.is_empty() {
                Err(error)
            } else if name.is_empty() {
                Ok(None)
            } else if basename {
                Ok(Some(directory.join(name)))
            } else {
                Err("Android returned an invalid SoundFont filename".into())
            };
            let _ = sender.send(result);
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

pub(super) fn request(directory: &Path) -> Result<mpsc::Receiver<PickResult>, String> {
    let (sender, receiver) = mpsc::channel();
    {
        let mut pending = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.is_some() {
            return Err("A file picker is already open".into());
        }
        *pending = Some((directory.to_path_buf(), sender));
    }
    let result = mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let request = |env: &mut jni::Env<'_>| -> jni::errors::Result<()> {
            let directory = env.new_string(directory.to_string_lossy())?;
            env.call_method(
                &activity,
                jni_str!("requestSoundFont"),
                jni_sig!("(Ljava/lang/String;J)V"),
                &[
                    JValue::Object(&directory),
                    JValue::Long(auris_session::MAX_SOUNDFONT_FILE_BYTES as i64),
                ],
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
