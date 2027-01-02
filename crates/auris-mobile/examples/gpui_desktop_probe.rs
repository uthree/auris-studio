//! Runs the Android experiment's piano-roll view on desktop GPUI.

#[cfg(any(target_os = "windows", target_os = "macos"))]
use ::gpui;

#[cfg(all(test, any(target_os = "windows", target_os = "macos")))]
#[path = "../src/agent_modes.rs"]
mod agent_modes;
#[cfg(all(test, any(target_os = "windows", target_os = "macos")))]
#[path = "../../auris-gpui/src/ui/agent_selection.rs"]
mod agent_selection;

#[cfg(any(target_os = "windows", target_os = "macos"))]
#[path = "../../auris-gpui/src/chord_style.rs"]
mod chord_style;
#[cfg(any(target_os = "windows", target_os = "macos"))]
#[path = "../src/editor.rs"]
#[allow(dead_code)]
mod editor;
#[cfg(any(target_os = "windows", target_os = "macos"))]
#[path = "../../auris-gpui/src/ui/effect_view/effect_picture.rs"]
mod effect_picture;
#[cfg(any(target_os = "windows", target_os = "macos"))]
#[path = "../../auris-gpui/src/glass_palette.rs"]
mod glass_palette;
#[cfg(any(target_os = "windows", target_os = "macos"))]
#[path = "../src/gpui_roll.rs"]
mod gpui_roll;

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn main() {
    use std::path::PathBuf;

    use auris_session::SessionOptions;
    use gpui::{AppContext, Application, Bounds, WindowBounds, WindowOptions, px, size};

    let mut args = std::env::args_os().skip(1).peekable();
    let verify = args.next_if(|arg| arg == "--verify").is_some();
    let root = args.next().map_or_else(
        || PathBuf::from("target/mobile-probe/shared-desktop"),
        PathBuf::from,
    );
    Application::new().run(move |cx| {
        let mut options =
            SessionOptions::headless().with_soundfont_library(root.join("soundfonts.json"));
        options.audio = true;
        options.audio_suspended = true;
        let editor = editor::Editor::open(&root, options);
        if verify {
            editor.as_ref().expect("open the probe sketch");
        }
        let bounds = Bounds::centered(None, size(px(520.), px(550.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| {
                window.set_window_title("Auris Shared Piano Roll");
                cx.new(|cx| gpui_roll::PianoRoll::new(editor, window, cx))
            },
        )
        .expect("open shared piano roll");
        if verify {
            // GPUI draws the root view before open_window returns.
            println!("GPUI opened and drew the shared piano roll.");
            cx.quit();
            return;
        }

        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn main() {
    eprintln!("This probe supports Windows and macOS.");
}
