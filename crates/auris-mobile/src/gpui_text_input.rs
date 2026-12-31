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
    CHORD_DIALOG.store(0, Ordering::Release);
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

static CHORD_DIALOG: AtomicI32 = AtomicI32::new(0);

pub(super) fn chord_dialog() -> i32 {
    CHORD_DIALOG.load(Ordering::Acquire)
}

pub(super) fn request_chord(
    value: &str,
    id: i32,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(
        &DialogTitle::from(Key::SetChordTitle).0,
        value,
        false,
        Entry::Chord(id),
        None,
    )
}

pub(super) fn update_chord(id: i32, name: &str) -> Result<(), String> {
    mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let value = env.new_string(name).map_err(|error| error.to_string())?;
        env.call_method(
            &activity,
            jni_str!("updateMidiChord"),
            jni_sig!("(ILjava/lang/String;)V"),
            &[JValue::Int(id), JValue::Object(&value)],
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    })
}

enum Entry {
    Chord(i32),
    Text,
    PlaybackTiming,
    MidiNote,
    Secret,
    Advancing { has_next: bool },
}

pub(super) use crate::dialog_title::DialogTitle;

pub(super) fn request_text(
    title: impl Into<DialogTitle>,
    value: &str,
    multiline: bool,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(&title.into().0, value, multiline, Entry::Text, None)
}

/// The timing dialog temporarily takes window focus while the transport keeps running.
pub(super) fn request_playback_timing(
    title: Key,
    value: &str,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(
        &DialogTitle::from(title).0,
        value,
        false,
        Entry::PlaybackTiming,
        None,
    )
}

pub(super) fn request_midi_note(
    title: Key,
    note: u8,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(
        &DialogTitle::from(title).0,
        &note.to_string(),
        false,
        Entry::MidiNote,
        None,
    )
}

pub(super) fn request_secret(title: Key) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(&DialogTitle::from(title).0, "", false, Entry::Secret, None)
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

// A draft only crosses JNI when the user explicitly requests a continuation.
static BRIEF_REQUEST: Mutex<Option<(i64, String)>> = Mutex::new(None);

pub(super) fn take_brief_request() -> Option<(i64, String)> {
    BRIEF_REQUEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_requestBriefSuggestion<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    id: i64,
    draft: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let draft = draft.try_to_string(env)?;
        *BRIEF_REQUEST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((id, draft));
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

pub(super) fn show_brief_result(id: i64, suffix: Option<&str>) {
    if mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let value = env
            .new_string(suffix.unwrap_or_default())
            .map_err(|e| e.to_string())?;
        env.call_method(
            &activity,
            jni_str!("showBriefSuggestion"),
            jni_sig!("(JLjava/lang/String;)V"),
            &[JValue::Long(id), JValue::Object(&value)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .is_err()
    {
        log::warn!("Could not display Workshop input suggestion");
    }
}

use auris_i18n::{Key, Language};

// The dialog can advance without replacing its EditText or dismissing the IME.
#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_nextFieldLabel<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    tag: JString<'local>,
) -> jni::sys::jstring {
    env.with_env(|env| -> jni::errors::Result<_> {
        let lang = Language::from_locale(&tag.try_to_string(env)?).unwrap_or_default();
        Ok(env.new_string(Key::MobileNext.get(lang))?.into_raw())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

// Keep translations tied to the original actions. A locale change must not
// replace the draft, reset the IME or reinterpret a queued send as a new turn.
fn composer_labels(
    hint: Key,
    action: Key,
    commands: &[(String, Key)],
    suggest: Option<Key>,
) -> String {
    let mut labels = serde_json::Map::new();
    for lang in Language::ALL {
        labels.insert(
            lang.code().to_owned(),
            serde_json::json!({
                "hint": hint.get(lang),
                "action": action.get(lang),
                "keepDraft": Key::MobileComposerKeepDraft.get(lang),
                "suggest": suggest.map_or("", |key| key.get(lang)),
                "confirm": Key::MobileBriefConfirm.get(lang),
                "cancelSuggestion": Key::MobileBriefCancel.get(lang),
                "retrySuggestion": Key::MobileBriefRetry.get(lang),
                "insertSuggestion": Key::MobileBriefInsert.get(lang),
                "descriptions": commands.iter().map(|(_, key)| key.get(lang)).collect::<Vec<_>>(),
            }),
        );
    }
    serde_json::json!({
        "labels": labels,
        "fallback": Language::default().code(),
        "commands": commands.iter().map(|(fill, _)| fill).collect::<Vec<_>>(),
    })
    .to_string()
}

pub(super) fn focus_search(
    hint: Key,
    current: &str,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(
        "",
        current,
        false,
        Entry::Text,
        Some(&composer_labels(hint, Key::Close, &[], None)),
    )
}

pub(super) fn focus_composer(
    hint: Key,
    current: &str,
    action: Key,
    commands: &[(String, Key)],
    suggest: Option<Key>,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    let _ = take_brief_request();
    request(
        "",
        current,
        true,
        Entry::Text,
        Some(&composer_labels(hint, action, commands, suggest)),
    )
}

// A follow-up dialog takes PENDING synchronously before the edit callback
// returns. Only release the held native window when the walk actually stops.
pub(super) struct FieldAdvance;

impl Drop for FieldAdvance {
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
            env.call_method(&activity, jni_str!("endFieldAdvance"), jni_sig!("()V"), &[])
                .map_err(|error| error.to_string())?;
            Ok(())
        })
        .is_err()
        {
            log::warn!("Could not close the Android field editor");
        }
    }
}

pub(super) fn request_advancing_field(
    title: DialogTitle,
    value: &str,
    has_next: bool,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    request(&title.0, value, false, Entry::Advancing { has_next }, None)
}

fn request(
    title: &str,
    value: &str,
    multiline: bool,
    entry: Entry,
    composer: Option<&str>,
) -> Result<mpsc::Receiver<Option<String>>, String> {
    let (sender, receiver) = mpsc::channel();
    {
        let mut pending = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.is_some() {
            return Err(auris_i18n::Key::MobileTextDialogOpen
                .get(crate::gpui_roll::ui_language())
                .into());
        }
        *pending = Some(sender);
    }
    let result = mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let request = |env: &mut jni::Env<'_>| -> jni::errors::Result<()> {
            let title = env.new_string(title)?;
            let value = env.new_string(value)?;
            if let Entry::Chord(id) = entry {
                CHORD_DIALOG.store(id, Ordering::Release);
                mobile_jni::set_live_input_overlay(true);
                env.call_method(
                    &activity,
                    jni_str!("requestMidiChord"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;I)V"),
                    &[
                        JValue::Object(&title),
                        JValue::Object(&value),
                        JValue::Int(id),
                    ],
                )?;
                return Ok(());
            }
            if matches!(entry, Entry::MidiNote) {
                let hint = env.new_string(&DialogTitle::from(Key::HintMidiNote).0)?;
                env.call_method(
                    &activity,
                    jni_str!("requestMidiNote"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                    &[
                        JValue::Object(&title),
                        JValue::Object(&value),
                        JValue::Object(&hint),
                    ],
                )?;
                return Ok(());
            }
            if let Some(labels) = composer {
                let labels = env.new_string(labels)?;
                let search = !multiline;
                if search {
                    let _ = take_search_preview();
                }
                // Both search and the composer move focus to a native overlay.
                // Keep the underlying conversation rendering as the window resizes.
                mobile_jni::set_live_input_overlay(true);
                env.call_method(
                    &activity,
                    jni_str!("focusComposer"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;Z)V"),
                    &[
                        JValue::Object(&value),
                        JValue::Object(&labels),
                        JValue::Bool(search),
                    ],
                )?;
                return Ok(());
            }
            if matches!(entry, Entry::PlaybackTiming) {
                // Only suppress the dialog's LostFocus. Activity pause and audio focus loss
                // still stop playback. finishTextInput and the error path clear the flag.
                mobile_jni::set_live_input_overlay(true);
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
                    JValue::Bool(matches!(entry, Entry::Advancing { .. })),
                    JValue::Bool(matches!(entry, Entry::Advancing { has_next: true })),
                ],
            )?;
            Ok(())
        };
        request(env).map_err(|error| error.to_string())
    });
    if let Err(error) = result {
        CHORD_DIALOG.store(0, Ordering::Release);
        mobile_jni::set_live_input_overlay(false);
        PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        return Err(error);
    }
    Ok(receiver)
}
