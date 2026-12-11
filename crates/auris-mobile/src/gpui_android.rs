use std::time::Duration;

use auris_session::SessionOptions;
use gpui_mobile::{
    android::{init_logger, jni},
    gpui::{Application, WindowOptions, prelude::*},
    packages::path_provider,
};

use crate::{editor::Result, gpui_roll::PianoRoll, projects::ProjectLibrary};

#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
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

fn safe_area() -> (f32, f32, f32, f32) {
    let (top, bottom, left, right) = gpui_mobile::safe_area_insets();
    // Android can deliver the window insets after the first frame.
    (top.max(24.), bottom, left, right)
}
