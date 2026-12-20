//! JNI entry point for the Android smoke-test app.

#![cfg(target_os = "android")]

use std::{path::Path, sync::Mutex};

use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    objects::{JClass, JObject, JString},
    refs::{Global, Reference},
    sys::jboolean,
};

#[path = "mobile_probe/check.rs"]
mod check;
#[path = "mobile_probe/singer.rs"]
mod singer;

static CONTEXT: Mutex<Option<Global<JObject<'static>>>> = Mutex::new(None);

/// Runs the probe on the Java worker thread with the app's cache and audio context.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_auris_probe_MainActivity_runProbe<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    application: JObject<'caller>,
    cache: JString<'caller>,
    play: jboolean,
    sing: jboolean,
) -> JString<'caller> {
    env.with_env(|env| {
        let cache = cache.to_string();
        let cache = Path::new(&cache);
        let mut context = CONTEXT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if context.is_none() {
            let _ = tempfile::env::override_temp_dir(cache);
            let application = env.new_global_ref(application)?;
            let vm = env.get_java_vm()?;
            // The process VM and its global application reference outlive every stream.
            unsafe {
                ndk_context::initialize_android_context(
                    vm.get_raw().cast(),
                    application.as_raw().cast(),
                );
            }
            *context = Some(application);
        }
        let result = if sing {
            singer::run(cache)
        } else {
            check::run(cache, play)
        };
        let report = match result {
            Ok(report) => report,
            Err(error) => format!("Probe failed: {error}"),
        };
        env.new_string(report)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}
