use std::sync::{Mutex, mpsc};

use gpui_mobile::android::jni as mobile_jni;
use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    jni_sig, jni_str,
    objects::{JClass, JString, JValue},
    sys::jboolean,
};

use std::sync::atomic::{AtomicI32, Ordering};

// The native popup owns the text and send button while focused. Reserve its
// measured height in GPUI, including wrapped lines and command suggestions.
static COMPOSER_HEIGHT: AtomicI32 = AtomicI32::new(0);

pub(super) fn composer_height() -> i32 {
    COMPOSER_HEIGHT.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_composerHeight(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    height: jni::sys::jint,
) {
    COMPOSER_HEIGHT.store(height.max(0), Ordering::Relaxed);
}

type TextSender = mpsc::Sender<Option<String>>;
static PENDING: Mutex<Option<TextSender>> = Mutex::new(None);

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_finishTextInput<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    accepted: jboolean,
    text: JString<'local>,
) {
    COMPOSER_HEIGHT.store(0, Ordering::Relaxed);
    mobile_jni::set_live_input_overlay(false);
    env.with_env(|env| -> jni::errors::Result<()> {
        let text = text.try_to_string(env)?;
        if let Some(sender) = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = sender.send(accepted.then_some(text));
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

enum Entry {
    Text,
    Secret,
    Lyric { has_next: bool },
}

pub(super) fn request_text(
    title: &str,
    value: &str,
    multiline: bool,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(title, value, multiline, Entry::Text, None)
}

pub(super) fn request_secret(title: &str) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(title, "", false, Entry::Secret, None)
}

// Keep only the latest IME edit. Final values still travel through PENDING.
static SEARCH_PREVIEW: Mutex<Option<String>> = Mutex::new(None);

pub(super) fn take_search_preview() -> Option<String> {
    SEARCH_PREVIEW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_previewSearch<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    text: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let text = text.try_to_string(env)?;
        *SEARCH_PREVIEW
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(text);
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

pub(super) fn focus_search(
    hint: &str,
    current: &str,
    close: &str,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(hint, current, false, Entry::Text, Some((close, "[]")))
}

pub(super) fn focus_composer(
    hint: &str,
    current: &str,
    action: &str,
    commands: &str,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(hint, current, true, Entry::Text, Some((action, commands)))
}

// A follow-up dialog takes PENDING synchronously before the edit callback
// returns. Only release the held native window when the walk actually stops.
pub(super) struct LyricAdvance;

impl Drop for LyricAdvance {
    fn drop(&mut self) {
        if PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
        {
            return;
        }
        if mobile_jni::with_env(|env| {
            let activity = mobile_jni::activity(env)?;
            env.call_method(&activity, jni_str!("endLyricAdvance"), jni_sig!("()V"), &[])
                .map_err(|error| error.to_string())?;
            Ok(())
        })
        .is_err()
        {
            log::warn!("Could not close the Android lyric editor");
        }
    }
}

pub(super) fn request_lyric(
    title: &str,
    value: &str,
    has_next: bool,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(title, value, false, Entry::Lyric { has_next }, None)
}

fn request(
    title: &str,
    value: &str,
    multiline: bool,
    entry: Entry,
    composer_action: Option<(&str, &str)>,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    let (sender, receiver) = mpsc::channel();
    {
        let mut pending = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.is_some() {
            return Err("A text dialog is already open".into());
        }
        *pending = Some(sender);
    }
    let result = mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let request = |env: &mut jni::Env<'_>| -> jni::errors::Result<()> {
            let title = env.new_string(title)?;
            let value = env.new_string(value)?;
            if let Some((action, commands)) = composer_action {
                let search = !multiline;
                if search {
                    let _ = take_search_preview();
                }
                // Both search and the composer move focus to a native overlay.
                // Keep the underlying conversation rendering as the window resizes.
                mobile_jni::set_live_input_overlay(true);
                let commands = env.new_string(commands)?;
                let action = env.new_string(action)?;
                env.call_method(
                    &activity,
                    jni_str!("focusComposer"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V"),
                    &[
                        JValue::Object(&title),
                        JValue::Object(&value),
                        JValue::Object(&action),
                        JValue::Object(&commands),JValue::Bool(search),
                    ],
                )?;
                return Ok(());
            }
            env.call_method(
                &activity,
                jni_str!("requestTextInput"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;ZZZZ)V"),
                &[
                    JValue::Object(&title),
                    JValue::Object(&value),
                    JValue::Bool(multiline),
                    JValue::Bool(matches!(entry, Entry::Secret)),
                    JValue::Bool(matches!(entry, Entry::Lyric { .. })),
                    JValue::Bool(matches!(entry, Entry::Lyric { has_next: true })),
                ],
            )?;
            Ok(())
        };
        request(env).map_err(|error| error.to_string())
    });
    if let Err(error) = result {
        mobile_jni::set_live_input_overlay(false);
        PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        return Err(error);
    }
    Ok(receiver)
}
