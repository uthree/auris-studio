use std::sync::atomic::{AtomicI64, Ordering};

use gpui_mobile::android::jni as mobile_jni;
use jni::{
    EnvUnowned, jni_sig, jni_str,
    objects::{JClass, JValue},
    sys::{jint, jlong},
};

static NEXT_REQUEST: AtomicI64 = AtomicI64::new(1);
static LAST_LOST: AtomicI64 = AtomicI64::new(0);

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_outputFocusChanged<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    request: jlong,
    change: jint,
) {
    // Java serializes changes and filters out callbacks from superseded requests.
    let reason = match change {
        0 => "released",
        1 => "gain",
        -3 => "duck_requested",
        loss => {
            LAST_LOST.fetch_max(request, Ordering::Relaxed);
            if loss == -2 { "transient" } else { "loss" }
        }
    };
    if change >= 0 || change == -3 {
        auris_session::set_android_output_ducked(change == -3);
    }
    log::info!("Android audio focus (request={request}, reason={reason})");
}

pub(super) struct OutputFocus(jlong);

impl OutputFocus {
    pub(super) fn acquire() -> Result<Self, String> {
        let id = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
        let granted = mobile_jni::with_env(|env| {
            let activity = mobile_jni::activity(env)?;
            env.call_method(
                &activity,
                jni_str!("acquireOutputFocus"),
                jni_sig!("(J)Z"),
                &[JValue::Long(id)],
            )
            .and_then(|result| result.z())
            .map_err(|error| error.to_string())
        })?;
        if granted {
            Ok(Self(id))
        } else {
            Err(auris_i18n::Key::MobileFocusDenied
                .get(crate::gpui_roll::ui_language())
                .into())
        }
    }

    pub(super) fn transport_running(&self, running: bool) {
        if let Err(error) = mobile_jni::with_env(|env| {
            let activity = mobile_jni::activity(env)?;
            env.call_method(
                &activity,
                jni_str!("setTransportRunning"),
                jni_sig!("(JZ)V"),
                &[JValue::Long(self.0), JValue::Bool(running)],
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
        }) {
            log::warn!("Could not update the playback screen policy: {error}");
        }
    }

    pub(super) fn lost(&self) -> bool {
        LAST_LOST.load(Ordering::Relaxed) >= self.0
    }
}

impl Drop for OutputFocus {
    fn drop(&mut self) {
        let _ = mobile_jni::with_env(|env| {
            let activity = mobile_jni::activity(env)?;
            env.call_method(
                &activity,
                jni_str!("abandonOutputFocus"),
                jni_sig!("(J)V"),
                &[JValue::Long(self.0)],
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
        });
    }
}

/// Query Android audio policy off the UI and audio threads.
pub(super) fn music_output_route() -> i64 {
    mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        env.call_method(
            &activity,
            jni_str!("musicOutputRoute"),
            jni_sig!("()J"),
            &[],
        )
        .and_then(|value| value.j())
        .map_err(|error| error.to_string())
    })
    .unwrap_or_default()
}
