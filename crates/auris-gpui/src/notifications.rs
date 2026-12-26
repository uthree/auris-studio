//! OS-native desktop notifications for long-running background tasks.
//!
//! Notifications are only sent when the user has enabled desktop notifications in settings and
//! the project window is not currently focused. Delivery happens on a short-lived worker thread
//! so OS IPC never stalls the UI thread, and under `cfg(test)` delivery is suppressed so automated
//! tests never pop real OS banners.

/// A desktop notification ready to be delivered to the operating system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DesktopNotification {
    /// Short heading describing what finished.
    pub(crate) title: String,
    /// Detail line (file path, summary, or error message).
    pub(crate) body: String,
}

/// Dispatches an OS desktop notification asynchronously.
///
/// Failures are logged at debug level and never surfaced to the user: a notification is a
/// convenience signal, not a fatal operation.
pub(crate) fn send(notification: DesktopNotification) {
    if cfg!(test) {
        return;
    }
    let title = notification.title.trim().to_owned();
    let body = notification.body.trim().to_owned();
    if title.is_empty() && body.is_empty() {
        return;
    }
    let spawn = std::thread::Builder::new()
        .name("auris-notify".into())
        .spawn(move || {
            if let Err(error) = send_blocking(&title, &body) {
                log::debug!("could not send desktop notification: {error}");
            }
        });
    if let Err(error) = spawn {
        log::debug!("could not spawn notification worker: {error}");
    }
}

/// Escapes text for inclusion in a Windows Toast XML `<text>` element and strips disallowed XML
/// control characters.
#[cfg(any(target_os = "windows", test))]
fn xml_escape(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\t' | '\n' | '\r' => escaped.push(' '),
            c if c.is_control() => {}
            c => escaped.push(c),
        }
    }
    escaped
}

/// Builds the WinRT Toast XML payload for `title` and `body`.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn build_toast_xml(title: &str, body: &str) -> String {
    let title = xml_escape(title);
    let body = xml_escape(body);
    if body.is_empty() {
        format!(
            r#"<toast><visual><binding template="ToastGeneric"><text>{title}</text></binding></visual></toast>"#
        )
    } else {
        format!(
            r#"<toast><visual><binding template="ToastGeneric"><text>{title}</text><text>{body}</text></binding></visual></toast>"#
        )
    }
}

#[cfg(target_os = "windows")]
fn send_blocking(title: &str, body: &str) -> Result<(), String> {
    use std::sync::Once;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::Win32::Foundation::S_OK;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::core::{HSTRING, PCWSTR};

    const AUMID: &str = "io.github.uthree.AurisStudio";
    const APP_NAME: &str = "Auris Studio";

    static REGISTER_AUMID: Once = Once::new();
    REGISTER_AUMID.call_once(|| {
        let subkey: Vec<u16> = format!("Software\\Classes\\AppUserModelId\\{AUMID}\0")
            .encode_utf16()
            .collect();
        let value_name: Vec<u16> = "DisplayName\0".encode_utf16().collect();
        let display_name: Vec<u16> = format!("{APP_NAME}\0").encode_utf16().collect();
        let bytes = unsafe {
            std::slice::from_raw_parts(
                display_name.as_ptr().cast::<u8>(),
                display_name.len() * std::mem::size_of::<u16>(),
            )
        };
        let mut key = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                Some(0),
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut key,
                None,
            )
        };
        if status.is_ok() {
            let _ = unsafe {
                RegSetValueExW(
                    key,
                    PCWSTR(value_name.as_ptr()),
                    Some(0),
                    REG_SZ,
                    Some(bytes),
                )
            };
            let _ = unsafe { RegCloseKey(key) };
        }
    });

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let _com = ComGuard(hr == S_OK);

    let xml = build_toast_xml(title, body);
    let doc = XmlDocument::new().map_err(|e| format!("XmlDocument::new failed: {e}"))?;
    doc.LoadXml(&HSTRING::from(xml))
        .map_err(|e| format!("XmlDocument::LoadXml failed: {e}"))?;
    let toast = ToastNotification::CreateToastNotification(&doc)
        .map_err(|e| format!("CreateToastNotification failed: {e}"))?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))
        .map_err(|e| format!("CreateToastNotifierWithId failed: {e}"))?;
    notifier
        .Show(&toast)
        .map_err(|e| format!("ToastNotifier::Show failed: {e}"))
}

#[cfg(target_os = "macos")]
fn send_blocking(title: &str, body: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};

    // Pass title and body via `argv` so quotes, backslashes, and non-ASCII characters never
    // require AppleScript string escaping.
    let status = Command::new("osascript")
        .args([
            "-e",
            "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run",
            "--",
            title,
            body,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("could not run osascript: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("osascript exited with {status}"))
    }
}

#[cfg(target_os = "linux")]
fn send_blocking(title: &str, body: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};

    let status = Command::new("notify-send")
        .args(["--app-name=Auris Studio", "--", title, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("could not run notify-send: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("notify-send exited with {status}"))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn send_blocking(_title: &str, _body: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_xml_escapes_special_characters_and_control_bytes() {
        let xml = build_toast_xml("Export <Mix> & \"Stems\"", "Saved 'song'\nOK\x07");
        assert!(xml.contains("&lt;Mix&gt; &amp; &quot;Stems&quot;"), "{xml}");
        assert!(xml.contains("Saved &apos;song&apos; OK"), "{xml}");
        assert!(!xml.contains('\x07'));
    }

    #[test]
    fn toast_xml_omits_second_line_when_body_is_empty() {
        let xml = build_toast_xml("Done", "");
        assert_eq!(xml.matches("<text>").count(), 1, "{xml}");
    }

    #[gpui::test]
    fn notifications_respect_focus_and_setting_toggle(cx: &mut gpui::TestAppContext) {
        let (app, cx) = crate::harness::open(cx);

        // Focused window suppresses notifications even when the setting is enabled.
        app.update(cx, |this, cx| {
            assert!(this.settings.desktop_notifications);
            this.force_window_unfocused_for_test = Some(false);
            this.notify_background_task("Export Finished", "Saved song.wav", cx);
            assert!(this.sent_notifications.is_empty());
        });

        // Unfocused window delivers notifications when enabled.
        app.update(cx, |this, cx| {
            this.force_window_unfocused_for_test = Some(true);
            this.notify_background_task("Export Finished", "Saved song.wav", cx);
            assert_eq!(
                this.sent_notifications,
                vec![DesktopNotification {
                    title: "Export Finished".to_owned(),
                    body: "Saved song.wav".to_owned(),
                }]
            );
        });

        // Disabling desktop notifications suppresses delivery even while unfocused.
        app.update(cx, |this, cx| {
            this.sent_notifications.clear();
            this.apply_desktop_notifications(false);
            assert!(!this.settings.desktop_notifications);
            this.notify_background_task("Video Export Finished", "Saved song.mp4", cx);
            assert!(this.sent_notifications.is_empty());
        });
    }

    #[gpui::test]
    fn track_conversion_notifies_only_when_window_is_unfocused(cx: &mut gpui::TestAppContext) {
        use auris_session::prelude::{Note, Ticks};

        let (app, cx) = crate::harness::open(cx);
        let track = app.update(cx, |this, cx| {
            this.force_window_unfocused_for_test = Some(true);
            let track = this
                .session
                .add_default_instrument_track("Lead")
                .expect("track");
            let clip = this
                .session
                .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks::QUARTER)
                .expect("clip");
            this.session
                .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
                .expect("note");
            this.convert_track_to_audio(track, cx);
            track
        });
        cx.run_until_parked();
        app.read_with(cx, |this, _| {
            assert_eq!(this.sent_notifications.len(), 1);
            let _ = track;
        });
    }

    #[gpui::test]
    fn settings_window_switch_toggles_desktop_notifications(cx: &mut gpui::TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| this.open_settings(cx));
        let settings_handle = app
            .read_with(cx, |this, _| this.settings_window)
            .expect("settings window opened");
        settings_handle
            .update(cx, |view, _, cx| {
                view.apply_desktop_notifications_for_test(false, cx);
            })
            .expect("settings window updated");
        app.read_with(cx, |this, _| {
            assert!(!this.settings.desktop_notifications);
        });
    }
}
