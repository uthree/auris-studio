use std::{path::PathBuf, time::Duration};

use ::jni::{jni_sig, jni_str, objects::JString};
use auris_session::SessionOptions;
use gpui_mobile::{
    android::{init_logger, jni},
    gpui::{Application, WindowOptions, prelude::*},
    packages::path_provider,
};

use crate::{editor::Result, gpui_roll::PianoRoll, projects::ProjectLibrary};

#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
    if let Some(root) = app.internal_data_path() {
        // Set the native environment before starting application workers or loading plugins.
        // On a translated ABI, Java's Os.setenv updates the VM's environment, which can
        // differ from the one read by packaged native libraries.
        unsafe { std::env::set_var("XDG_DATA_HOME", root) };
    }
    init_logger();
    jni::install_panic_hook();
    jni::init_platform(&app);
    let platform = jni::shared_platform().expect("initialized Android platform");

    Application::with_platform(platform.into_rc()).run(move |cx| {
        let projects = (|| -> Result<ProjectLibrary> {
            // Resolve the OS-provided root before interpreting document-relative paths.
            // Android can expose this directory through an alias, which the voice loader
            // would otherwise reject along with links supplied by the document itself.
            let root = app
                .internal_data_path()
                .ok_or("App storage is unavailable")?
                .canonicalize()?;
            let cache = path_provider::cache_directory()?;
            std::fs::create_dir_all(&cache)?;
            // The session's temporary workspace must live in the app sandbox.
            let _ = tempfile::env::override_temp_dir(&cache.canonicalize()?);
            let mut options =
                SessionOptions::headless().with_soundfont_library(root.join("soundfonts.json"));
            options.audio = true;
            options.audio_suspended = true;
            options.autosave = true;
            options.autosave_interval = Duration::from_secs(3);
            options.recovery_directory = Some(root.join("Recovery"));
            let plugins = bundled_plugin_files().unwrap_or_else(|error| {
                log::warn!("could not list the packaged plugin libraries: {error}");
                Vec::new()
            });
            (options.bundled_clap_files, options.bundled_vst3_files) =
                plugins.into_iter().partition(|path| {
                    path.file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with("libauris_clap_"))
                });
            Ok(ProjectLibrary::new(root, options))
        })();
        let (editor, projects) = match projects {
            Ok(projects) => (projects.startup(), Some(projects)),
            Err(error) => (Err(error), None),
        };
        cx.open_window(WindowOptions::default(), |window, cx| {
            cx.new(|cx| PianoRoll::new(editor, projects, safe_area, window, cx))
        })
        .expect("open Android piano roll");
    });
}

fn bundled_plugin_files() -> Result<Vec<PathBuf>> {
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
    let mut plugins = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        if entry.file_type()?.is_file()
            && name.to_str().is_some_and(|name| {
                name.ends_with(".so")
                    && (name.starts_with("libauris_clap_") || name.starts_with("libauris_vst3_"))
            })
        {
            plugins.push(entry.path());
        }
    }
    plugins.sort_unstable();
    Ok(plugins)
}

fn safe_area() -> (f32, f32, f32, f32) {
    let (top, bottom, left, right) = gpui_mobile::safe_area_insets();
    // Android can deliver the window insets after the first frame.
    (top.max(24.), bottom, left, right)
}
