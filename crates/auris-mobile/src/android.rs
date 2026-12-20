use std::{cell::RefCell, path::Path, sync::Mutex};

use auris_session::SessionOptions;
use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    objects::{JClass, JObject, JString},
    refs::{Global, Reference},
};

use crate::editor::{Editor, Result};

static CONTEXT: Mutex<Option<Global<JObject<'static>>>> = Mutex::new(None);

thread_local! {
    // The Java executor owns the session and all its commands on one thread.
    static EDITOR: RefCell<Option<Editor>> = const { RefCell::new(None) };
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_StudioActivity_openEditor<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    application: JObject<'caller>,
    cache: JString<'caller>,
    files: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| {
        let mut context = CONTEXT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if context.is_none() {
            let _ = tempfile::env::override_temp_dir(Path::new(&cache.to_string()));
            let application = env.new_global_ref(application)?;
            let vm = env.get_java_vm()?;
            // Both the VM and the stored global reference outlive the audio streams.
            unsafe {
                ndk_context::initialize_android_context(
                    vm.get_raw().cast(),
                    application.as_raw().cast(),
                );
            }
            *context = Some(application);
        }
        drop(context);
        let mut options = SessionOptions::headless();
        options.audio = true;
        options.audio_suspended = true;
        let response = EDITOR.with_borrow_mut(|slot| {
            match Editor::open(Path::new(&files.to_string()), options) {
                Ok(mut editor) => {
                    let snapshot = editor.snapshot();
                    *slot = Some(editor);
                    snapshot
                }
                Err(error) => serde_json::json!({"error": error.to_string()}),
            }
        });
        env.new_string(response.to_string())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_StudioActivity_edit<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    action: JString<'caller>,
    step: i32,
    pitch: i32,
    text: JString<'caller>,
) -> JString<'caller> {
    env.with_env(|env| {
        let action = action.to_string();
        let text = text.to_string();
        let response = EDITOR.with_borrow_mut(|slot| {
            let Some(editor) = slot.as_mut() else {
                return serde_json::json!({"error": "The sketch is unavailable"});
            };
            let result = match action.as_str() {
                "close" => {
                    let result = editor.suspend();
                    *slot = None;
                    return match result {
                        Ok(()) => serde_json::json!({}),
                        Err(error) => serde_json::json!({"error": error.to_string()}),
                    };
                }
                "toggle" => editor.toggle(step, pitch),
                "add_bar" => editor.add_bar(),
                "add_track" => editor.add_track(step != 0),
                "remove_track" => editor.remove_track(),
                "select" => editor.select(step),
                "instrument" => editor.set_instrument(&text),
                "volume" => editor.set_volume(step),
                "pan" => editor.set_pan(step),
                "mute" => editor.set_mute(step != 0),
                "solo" => editor.set_solo(step != 0),
                "add_effect" => editor.add_effect(&text),
                "remove_effect" => editor.remove_effect(&text),
                "effect_on" => editor.set_effect_enabled(&text, step != 0),
                "tempo" => editor.set_tempo(step),
                "undo" => {
                    editor.undo();
                    Ok(())
                }
                "redo" => {
                    editor.redo();
                    Ok(())
                }
                "play" => editor.play(),
                "stop" => editor.stop(),
                "suspend" => editor.suspend(),
                "save" => editor.save(),
                "state" | "instruments" | "effects" => Ok(()),
                "project" | "wave" => export(editor, &action, &text),
                _ => Err("Unknown edit command".into()),
            };
            let mut snapshot = editor.snapshot();
            if action == "instruments" {
                snapshot["instruments"] = serde_json::json!(editor.instruments());
            }
            if action == "effects" {
                snapshot["choices"] =
                    serde_json::json!(editor.effects(auris_i18n::Language::English));
            }
            if let Err(error) = result {
                snapshot["error"] = serde_json::Value::String(error.to_string());
            }
            snapshot
        });
        env.new_string(response.to_string())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

fn export(editor: &mut Editor, action: &str, path: &str) -> Result<()> {
    let path = Path::new(path);
    if action == "project" {
        editor.export_project(path)
    } else {
        editor.export_wave(path)
    }
}
