use std::sync::{Mutex, mpsc};

use gpui_mobile::android::jni as mobile_jni;
use jni::{EnvUnowned, jni_sig, jni_str, objects::JClass, sys::jboolean};

static PENDING: Mutex<Option<mpsc::Sender<bool>>> = Mutex::new(None);

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_finishMicrophonePermission<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    granted: jboolean,
) {
    if let Some(sender) = PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
    {
        let _ = sender.send(granted);
    }
}

pub(super) fn request() -> Result<mpsc::Receiver<bool>, String> {
    let (sender, receiver) = mpsc::channel();
    {
        let mut pending = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.is_some() {
            return Err(auris_i18n::Key::MobileWaitingMicrophone
                .get(crate::gpui_roll::ui_language())
                .into());
        }
        *pending = Some(sender);
    }
    let result = mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        env.call_method(
            &activity,
            jni_str!("requestMicrophonePermission"),
            jni_sig!("()V"),
            &[],
        )
        .map(|_| ())
        .map_err(|error| error.to_string())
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
