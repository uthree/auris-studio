use std::{path::PathBuf, time::Duration};

use ::jni::{jni_sig, jni_str, objects::JString};
use auris_session::SessionOptions;
use gpui_mobile::{
    android::jni,
    gpui::{Application, WindowOptions, prelude::*},
    packages::path_provider,
};

use crate::{editor::Result, gpui_roll::PianoRoll, projects::ProjectLibrary};

// The Android main thread cannot mutate GPUI state directly. The agent watcher
// drains this navigation request on its next poll, after processing worker events.
static OPEN_APPROVAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_showPendingAgentApproval(
    _env: ::jni::EnvUnowned<'_>,
    _class: ::jni::objects::JClass<'_>,
) {
    OPEN_APPROVAL.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn take_approval_navigation() -> bool {
    OPEN_APPROVAL.swap(false, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Copy)]
pub(crate) enum GenerationTap {
    Progress,
    Failure(i64),
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_showGenerationProgress(
    _env: ::jni::EnvUnowned<'_>,
    _class: ::jni::objects::JClass<'_>,
) {
    let _ = GENERATION_TAPS.0.try_send(GenerationTap::Progress);
}

// Completed turns no longer have an agent poller. Wake GPUI only on a tap.
static GENERATION_TAPS: std::sync::LazyLock<(
    async_channel::Sender<GenerationTap>,
    async_channel::Receiver<GenerationTap>,
)> = std::sync::LazyLock::new(|| async_channel::bounded(4));

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_showGenerationFailure(
    _env: ::jni::EnvUnowned<'_>,
    _class: ::jni::objects::JClass<'_>,
    token: i64,
) {
    let _ = GENERATION_TAPS.0.try_send(GenerationTap::Failure(token));
}

pub(crate) fn generation_taps() -> async_channel::Receiver<GenerationTap> {
    GENERATION_TAPS.1.clone()
}

/// One activity can host both an agent conversation and Workshop jobs.
#[derive(Default)]
pub(crate) struct Generation<const WORKSHOP: bool> {
    status: Option<(String, bool)>,
    failure: Option<(i64, String)>,
}

impl Generation<false> {
    pub(crate) fn update_agent(&mut self, status: Option<(String, bool)>) {
        self.publish(status);
    }
}

impl<const WORKSHOP: bool> Generation<WORKSHOP> {
    pub(crate) fn active(&self) -> bool {
        self.status.is_some()
    }

    pub(crate) fn update(&mut self, status: Option<String>) {
        self.publish(status.map(|text| (text, false)));
    }

    fn publish(&mut self, status: Option<(String, bool)>) {
        use ::jni::objects::{JObject, JValue};
        use auris_i18n::Key;
        if self.status == status {
            return;
        }
        let lang = crate::gpui_roll::ui_language();
        let result = jni::with_env(|env| {
            let activity = jni::activity(env)?;
            let channel = env
                .new_string(Key::MobileGeneration.get(lang))
                .map_err(|e| e.to_string())?;
            let message = match &status {
                Some((text, _)) => JObject::from(env.new_string(text).map_err(|e| e.to_string())?),
                None => JObject::null(),
            };
            let approval_channel = env
                .new_string(Key::AgentAwaitingApproval.get(lang))
                .map_err(|e| e.to_string())?;
            let approval = if matches!(&status, Some((_, true))) {
                JObject::from(
                    env.new_string(Key::MobileApprovalDetails.get(lang))
                        .map_err(|e| e.to_string())?,
                )
            } else {
                JObject::null()
            };
            env.call_method(
                &activity,
                jni_str!("setGeneration"),
                jni_sig!(
                    "(ZLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"
                ),
                &[
                    JValue::Bool(WORKSHOP.into()),
                    JValue::Object(&message),
                    JValue::Object(&channel),
                    JValue::Object(&approval),
                    JValue::Object(&approval_channel),
                ],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        });
        match result {
            Ok(()) => self.status = status,
            Err(error) => log::warn!("Generation status unavailable: {error}"),
        }
    }

    pub(crate) fn take_failure(&mut self, token: i64, current: &str) -> bool {
        self.failure
            .take_if(|(id, thread)| *id == token && thread == current)
            .is_some()
    }

    pub(crate) fn failed(&mut self, count: u64, error: Option<&str>, thread: Option<&str>) {
        // The notification carries no thread name, project location or error text.
        static NEXT: std::sync::LazyLock<std::sync::atomic::AtomicI64> =
            std::sync::LazyLock::new(|| {
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_micros() as i64;
                std::sync::atomic::AtomicI64::new(seed.max(1))
            });
        let token = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.failure = thread.map(|id| (token, id.to_owned()));
        use ::jni::objects::JValue;
        use auris_i18n::Key;

        let lang = crate::gpui_roll::ui_language();
        let title = if WORKSHOP {
            Key::MobileWorkshopGenerationFailed
        } else {
            Key::MobileAgentGenerationFailed
        };
        let details = crate::agent_errors::notification_failure(count, error, lang, WORKSHOP);
        let result = jni::with_env(|env| {
            let activity = jni::activity(env)?;
            let mut string = |value: &str| env.new_string(value).map_err(|e| e.to_string());
            let title = string(title.get(lang))?;
            let details = string(&details)?;
            let channel = string(Key::MobileGenerationFailureChannel.get(lang))?;
            env.call_method(
                &activity,
                jni_str!("notifyGenerationFailure"),
                jni_sig!("(ZJLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                &[
                    JValue::Bool(WORKSHOP.into()),
                    JValue::Long(token),
                    JValue::Object(&title),
                    JValue::Object(&details),
                    JValue::Object(&channel),
                ],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        });
        if let Err(error) = result {
            log::warn!("Generation failure notification unavailable: {error}");
        }
    }
}

impl<const WORKSHOP: bool> Drop for Generation<WORKSHOP> {
    fn drop(&mut self) {
        self.update(None);
    }
}

/// Keep user-authored text out of Android clipboard preview overlays.
pub(crate) fn copy_private_text(value: &str) -> std::result::Result<(), String> {
    use ::jni::objects::JValue;
    jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let text = env.new_string(value).map_err(|e| e.to_string())?;
        let copied = env
            .call_method(
                &activity,
                jni_str!("copyPrivateText"),
                jni_sig!("(Ljava/lang/String;)Z"),
                &[JValue::Object(&text)],
            )
            .and_then(|v| v.z())
            .map_err(|e| e.to_string())?;
        if !copied {
            return Err(auris_i18n::Key::MobileCopyTextFailed
                .get(crate::gpui_roll::ui_language())
                .into());
        }
        Ok(())
    })
}

/// Dispatch only a tapped Markdown action. Android owns URL confirmation and clipboard feedback.
pub(crate) fn markdown_action(value: &str, open: bool) {
    use crate::dialog_title::DialogTitle;
    use ::jni::objects::JValue;
    use auris_i18n::Key;
    let label = if open {
        Key::AgentOpenLink
    } else {
        Key::CopiedToClipboard
    };
    let result = jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let text = env.new_string(value).map_err(|e| e.to_string())?;
        let title = env
            .new_string(&DialogTitle::from(label).0)
            .map_err(|e| e.to_string())?;
        let failure = env
            .new_string(&DialogTitle::from(Key::AgentActionFailed).0)
            .map_err(|e| e.to_string())?;
        env.call_method(
            &activity,
            jni_str!("markdownAction"),
            jni_sig!("(Ljava/lang/String;ZLjava/lang/String;Ljava/lang/String;)V"),
            &[
                JValue::Object(&text),
                JValue::Bool(open.into()),
                JValue::Object(&title),
                JValue::Object(&failure),
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    });
    if result.is_err() {
        log::warn!("Android Markdown action unavailable");
    }
}

/// Present one read-only snapshot so selection handles can span multiple messages.
pub(crate) fn select_text(value: &str) -> std::result::Result<(), String> {
    use crate::dialog_title::DialogTitle;
    use ::jni::objects::JValue;
    use auris_i18n::Key;
    jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let mut string = |value: &str| env.new_string(value).map_err(|e| e.to_string());
        let text = string(value)?;
        let title = string(&DialogTitle::from(Key::AgentSelectText).0)?;
        let close = string(&DialogTitle::from(Key::Close).0)?;
        let failure = string(&DialogTitle::from(Key::AgentActionFailed).0)?;
        env.call_method(
            &activity,
            jni_str!("selectTranscript"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
            &[
                JValue::Object(&text),
                JValue::Object(&title),
                JValue::Object(&close),
                JValue::Object(&failure),
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        if let Some(root) = app.internal_data_path() {
            // Set the native environment before starting application workers or loading plugins.
            // On a translated ABI, Java's Os.setenv updates the VM's environment, which can
            // differ from the one read by packaged native libraries.
            let dictionary = root
                .join(auris_session::library::DICTIONARY_FOLDER)
                .join(auris_session::library::JAPANESE_DICTIONARY.sha256);
            unsafe {
                std::env::set_var("XDG_CONFIG_HOME", &root);
                std::env::set_var("XDG_DATA_HOME", root);
                std::env::set_var(auris_session::library::DICTIONARY_DIR_VAR, dictionary);
            }
        }
        // Keep only this process's own records, never the device-wide logcat stream.
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("gpui-android")
                .format(|out, record| {
                    let message = record.args().to_string();
                    // A periodic event-loop heartbeat would displace useful diagnostics.
                    if !(record.target() == "gpui_mobile::android::jni"
                        && message.starts_with("run_event_loop: heartbeat"))
                    {
                        crate::logbook::book().push(
                            record.level(),
                            record.target(),
                            auris_session::issue_report::bounded(&message, 1000),
                        );
                    }
                    write!(out, "{}: {}", record.target(), message)
                }),
        );
        use auris_session::diagnostics;
        jni::install_panic_hook();
        if let Some(root) = app.internal_data_path() {
            unsafe {
                std::env::set_var(diagnostics::LOG_DIR_VAR, root.join("logs"));
            }
            diagnostics::install_crash_reports(diagnostics::CrashContext {
                build: diagnostics::build_line("Auris Studio Android"),
                recent: Box::new(String::new),
                log: None,
            });
        }
    });
    jni::init_platform(&app);
    let platform = jni::shared_platform().expect("initialized Android platform");

    Application::with_platform(platform.into_rc()).run(move |cx| {
        let projects = (|| -> Result<ProjectLibrary> {
            // Resolve the OS-provided root before interpreting document-relative paths.
            // Android can expose this directory through an alias, which the voice loader
            // would otherwise reject along with links supplied by the document itself.
            let root = app
                .internal_data_path()
                .ok_or(
                    auris_i18n::Key::MobileStorageUnavailable.get(crate::gpui_roll::ui_language()),
                )?
                .canonicalize()?;
            let cache = path_provider::cache_directory()?;
            std::fs::create_dir_all(&cache)?;
            // The session's temporary workspace must live in the app sandbox.
            let _ = tempfile::env::override_temp_dir(&cache.canonicalize()?);
            let library_root = root.clone();
            auris_agent::workshop::configure_workshop_libraries(move |options| {
                ProjectLibrary::library_options(&library_root, options)
            });
            let mut options = ProjectLibrary::library_options(&root, SessionOptions::headless());
            let assets = app.asset_manager();
            let dictionary = root
                .join(auris_session::library::DICTIONARY_FOLDER)
                .join(auris_session::library::JAPANESE_DICTIONARY.sha256);
            options.shipped_dictionary = crate::dictionary::install(&dictionary, |name| {
                let file = assets.open(&std::ffi::CString::new(name).ok()?)?;
                let size = file.length();
                Some((file, size))
            })
            .unwrap_or_else(|error| {
                log::warn!("Could not install the Japanese dictionary: {error}");
                false
            });
            options.audio = true;
            options.audio_suspended = true;
            options.autosave = true;
            options.autosave_interval = Duration::from_secs(3);
            options.recovery_directory = Some(root.join("Recovery"));
            match native_library_directory() {
                Ok(directory) => {
                    auris_session::configure_probe_worker(directory.join("libauris_drum_probe.so"));
                    options.bundled_vst3_files =
                        bundled_vst3_files(&directory).unwrap_or_else(|error| {
                            log::warn!("could not list the packaged VST3 libraries: {error}");
                            Vec::new()
                        });
                }
                Err(error) => {
                    log::warn!("could not open the installed native library directory: {error}")
                }
            }
            Ok(ProjectLibrary::new(root, options))
        })();
        let (editor, projects) = match projects {
            Ok(projects) => (projects.startup(), Some(projects)),
            Err(error) => (Err(error), None),
        };
        if let Some(library) = &projects {
            let shelf = library.voices_directory();
            cx.background_executor()
                .spawn(async move {
                    if let Err(e) = auris_session::voice_setup::sync_core_library(&shelf, false) {
                        log::warn!("VOICEVOX CORE library migration failed: {e}");
                    }
                })
                .detach();
        }
        cx.open_window(WindowOptions::default(), |window, cx| {
            cx.new(|cx| PianoRoll::new(editor, projects, app.clone(), window, cx))
        })
        .expect("open Android piano roll");
    });
}

fn native_library_directory() -> Result<PathBuf> {
    let directory = jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let directory = env
            .call_method(
                &activity,
                jni_str!("bundledPluginDirectory"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .and_then(|value| value.l())
            .and_then(|value| JString::cast_local(env, value))
            .and_then(|directory| directory.try_to_string(env));
        directory.map_err(|error| error.to_string())
    })?;
    Ok(PathBuf::from(directory))
}

fn bundled_vst3_files(directory: &std::path::Path) -> Result<Vec<PathBuf>> {
    let mut plugins = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        if entry.file_type()?.is_file()
            && name
                .to_str()
                .is_some_and(|name| name.ends_with(".so") && name.starts_with("libauris_vst3_"))
        {
            plugins.push(entry.path());
        }
    }
    plugins.sort_unstable();
    Ok(plugins)
}

// Android can publish configuration before GPUI opens a window.
// 0 = Glass Dark, 1 = Glass Light, 2 = follow the device.
static THEME: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub(crate) fn theme_choice() -> i32 {
    THEME.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn set_language(
    choice: Option<auris_i18n::Language>,
) -> std::result::Result<(), String> {
    jni::with_env(|env| {
        let activity = jni::activity(env)?;
        let tag = env
            .new_string(choice.map_or("", |language| language.code()))
            .map_err(|e| e.to_string())?;
        env.call_method(
            &activity,
            jni_str!("setAurisLanguage"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[::jni::objects::JValue::Object(&tag)],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    })
}

pub(crate) fn set_theme(choice: i32) -> std::result::Result<(), String> {
    jni::with_env(|env| {
        let activity = jni::activity(env)?;
        env.call_method(
            &activity,
            jni_str!("setAurisTheme"),
            jni_sig!("(I)V"),
            &[::jni::objects::JValue::Int(choice)],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    })
}

static DARK_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub(crate) fn palette() -> crate::glass_palette::GlassPalette {
    crate::glass_palette::GlassPalette::new(DARK_MODE.load(std::sync::atomic::Ordering::Relaxed))
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_composerColors<'local>(
    mut env: ::jni::EnvUnowned<'local>,
    _class: ::jni::objects::JClass<'local>,
    dark: ::jni::sys::jboolean,
) -> ::jni::sys::jintArray {
    let p = crate::glass_palette::GlassPalette::new(dark);
    let colors = [
        p.background,
        p.text,
        p.muted,
        p.raised,
        p.accent,
        p.on_accent,
    ]
    .map(|color| (0xff000000 | color) as i32);
    env.with_env(|env| -> ::jni::errors::Result<_> {
        let array = env.new_int_array(colors.len())?;
        array.set_region(env, 0, &colors)?;
        Ok(array.into_raw())
    })
    .resolve::<::jni::errors::ThrowRuntimeExAndDefault>()
}

static BODY_SIZE: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(16.0f32.to_bits());
static TEXT_CHANGES: std::sync::LazyLock<(async_channel::Sender<()>, async_channel::Receiver<()>)> =
    std::sync::LazyLock::new(|| async_channel::bounded(1));

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_updateTextConfiguration<'local>(
    mut env: ::jni::EnvUnowned<'local>,
    _class: ::jni::objects::JClass<'local>,
    size: f32,
    tag: JString<'local>,
    follows_system: ::jni::sys::jboolean,
    dark: ::jni::sys::jboolean,
    theme: i32,
) {
    // Java publishes the Activity locale before NativeActivity starts GPUI and on resume.
    let language_changed = env
        .with_env(|env| -> ::jni::errors::Result<bool> {
            Ok(crate::gpui_roll::update_language(
                &tag.try_to_string(env)?,
                follows_system,
            ))
        })
        .resolve::<::jni::errors::ThrowRuntimeExAndDefault>();
    let size_changed = size.is_finite()
        && size > 0.
        && BODY_SIZE.swap(size.to_bits(), std::sync::atomic::Ordering::Relaxed) != size.to_bits();
    let appearance_changed = DARK_MODE.swap(dark, std::sync::atomic::Ordering::Relaxed) != dark;
    let choice_changed = THEME.swap(theme, std::sync::atomic::Ordering::Relaxed) != theme;
    if size_changed || language_changed || appearance_changed || choice_changed {
        let _ = TEXT_CHANGES.0.try_send(());
    }
}

pub(crate) fn body_size() -> f32 {
    f32::from_bits(BODY_SIZE.load(std::sync::atomic::Ordering::Relaxed))
}

pub(crate) fn text_changes() -> async_channel::Receiver<()> {
    TEXT_CHANGES.1.clone()
}

// Read the Activity locale directly, including changes received before GPUI redraws.
#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_planLabels<'local>(
    mut env: ::jni::EnvUnowned<'local>,
    _class: ::jni::objects::JClass<'local>,
    tag: JString<'local>,
) -> ::jni::sys::jstring {
    use auris_i18n::{Key, Language};
    env.with_env(|env| -> ::jni::errors::Result<_> {
        let lang = Language::from_locale(&tag.try_to_string(env)?).unwrap_or_default();
        let labels = serde_json::json!({
        "title": Key::ChatGptPlanTitle.get(lang),
        "message":Key::ChatGptUsage.get(lang),
        "manage": Key::ChatGptManageUsage.get(lang),
        "dismiss":Key::ChatGptPlanDismiss.get(lang),
        "failure":Key::ChatGptBrowserUnavailable.get(lang),
        });
        Ok(env.new_string(labels.to_string())?.into_raw())
    })
    .resolve::<::jni::errors::ThrowRuntimeExAndDefault>()
}

pub(crate) fn show_chatgpt_plan() -> std::result::Result<(), String> {
    jni::with_env(|env| {
        let activity = jni::activity(env)?;
        env.call_method(
            &activity,
            jni_str!("showChatGptPlan"),
            jni_sig!("(Z)V"),
            &[::jni::objects::JValue::Bool(false.into())],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}
