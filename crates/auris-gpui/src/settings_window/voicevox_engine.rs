//! The VOICEVOX Engine rows of the singing settings: what answers, the executable Auris would
//! start, Start, Stop and Restart, and whether a song may start the Engine by itself.
//!
//! The work is [`VoicevoxSupervisor`]'s; this file only asks it, off the UI thread, and draws
//! the answer. What is drawn is decided by the free functions at the bottom, which the tests
//! below read without a window.

use std::time::Duration;

use super::*;
use auris_session::voicevox_engine::START_TIMEOUT;
use auris_session::{
    DEFAULT_VOICEVOX_URL, VoicevoxEngineError, VoicevoxEngineState, VoicevoxEngineStatus,
    VoicevoxPreferences, VoicevoxSupervisor,
};

/// How often the open settings window asks whether the Engine is still there.
const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// The Engine as this window last heard of it.
#[derive(Default)]
pub(super) struct EnginePanel {
    /// The preferences the application holds, as this window last set them.
    pub(super) preferences: VoicevoxPreferences,
    /// The last answer, or `None` before the first one.
    status: Option<VoicevoxEngineStatus>,
    /// A start, stop or restart is under way.
    busy: bool,
    /// What the last action said, and whether it failed.
    message: Option<(String, bool)>,
}

impl EnginePanel {
    /// A panel that has not heard from the supervisor yet.
    pub(super) fn new(preferences: VoicevoxPreferences) -> Self {
        Self {
            preferences,
            ..Self::default()
        }
    }
}

/// What a button asks the supervisor to do.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum EngineAction {
    Start,
    Stop,
    Restart,
}

/// Which of Start, Stop and Restart can be pressed.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct EngineControls {
    pub(super) start: bool,
    pub(super) stop: bool,
    pub(super) restart: bool,
}

impl SettingsWindow {
    /// Asks the supervisor what answers now, and keeps asking while the window is open.
    pub(super) fn watch_voicevox_engine(cx: &mut Context<Self>) {
        // The harness has no Engine to ask, and must not reach the one this machine runs.
        if cfg!(test) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let status = cx
                    .background_executor()
                    .spawn(async { VoicevoxSupervisor::global().status(DEFAULT_VOICEVOX_URL) })
                    .await;
                let updated = this.update(cx, |this, cx| {
                    if this.voicevox_engine.status.as_ref() != Some(&status) {
                        this.voicevox_engine.status = Some(status);
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
                cx.background_executor().timer(POLL_INTERVAL).await;
            }
        })
        .detach();
    }

    /// Runs one button's action off the UI thread and shows how it went.
    fn run_voicevox_engine(&mut self, action: EngineAction, cx: &mut Context<Self>) {
        if self.voicevox_engine.busy {
            return;
        }
        self.voicevox_engine.busy = true;
        self.voicevox_engine.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let supervisor = VoicevoxSupervisor::global();
                    let url = DEFAULT_VOICEVOX_URL;
                    match action {
                        EngineAction::Start => supervisor.start(url).map(drop),
                        EngineAction::Restart => supervisor.restart(url).map(drop),
                        EngineAction::Stop => supervisor.stop(url).map(drop),
                    }?;
                    if action != EngineAction::Stop {
                        supervisor.wait_until_ready(url, START_TIMEOUT)?;
                    }
                    Ok::<_, VoicevoxEngineError>(supervisor.status(url))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let panel = &mut this.voicevox_engine;
                panel.busy = false;
                match result {
                    Ok(status) => panel.status = Some(status),
                    Err(error) => {
                        panel.message = Some((
                            crate::i18n::voicevox_engine_error_text(&error, this.language),
                            true,
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Picks the Engine executable and remembers it.
    fn choose_voicevox_engine(&mut self, cx: &mut Context<Self>) {
        let language = self.language;
        cx.spawn(async move |this, cx| {
            let picked = rfd::AsyncFileDialog::new()
                .set_title(Key::DialogVoicevoxEngine.get(language))
                .pick_file()
                .await;
            let Some(picked) = picked else { return };
            let path = picked.path().to_path_buf();
            let _ = this.update(cx, |this, cx| {
                let mut preferences = this.voicevox_engine.preferences.clone();
                preferences.engine = Some(path);
                this.apply_voicevox_preferences(preferences, cx);
            });
        })
        .detach();
    }

    /// Hands the preferences to the application, which installs and saves them.
    pub(super) fn apply_voicevox_preferences(
        &mut self,
        preferences: VoicevoxPreferences,
        cx: &mut Context<Self>,
    ) {
        self.voicevox_engine.preferences = preferences.clone();
        // The executable shown follows at once; the state follows on the next poll.
        if let Some(status) = &mut self.voicevox_engine.status {
            status.executable = preferences.executable();
        }
        let _ = self
            .app
            .update(cx, |app, _| app.apply_voicevox_preferences(preferences));
        cx.notify();
    }

    /// The Engine's rows for the singing settings group.
    pub(super) fn render_voicevox_engine(&mut self, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let theme = self.theme.clone();
        let panel = &self.voicevox_engine;
        let status = panel.status.as_ref();
        let controls = engine_controls(status.map(|status| &status.state), panel.busy);
        let state = engine_state_text(status, panel.busy, self.language);
        let executable = executable_text(
            status.and_then(|status| status.executable.as_deref()),
            panel.preferences.engine.is_some(),
            self.language,
        );
        let action = |id: &'static str, label: Key, enabled: bool, action: EngineAction| {
            Button::new(id, self.t(label))
                .size(ControlSize::Small)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, _, cx| this.run_voicevox_engine(action, cx)))
        };
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(theme.atelier.spacing.sm)
            .child(action(
                "voicevox-engine-start",
                Key::VoicevoxEngineStart,
                controls.start,
                EngineAction::Start,
            ))
            .child(action(
                "voicevox-engine-stop",
                Key::VoicevoxEngineStop,
                controls.stop,
                EngineAction::Stop,
            ))
            .child(action(
                "voicevox-engine-restart",
                Key::VoicevoxEngineRestart,
                controls.restart,
                EngineAction::Restart,
            ));
        let path_row = div()
            .flex()
            .items_center()
            .gap(theme.atelier.spacing.sm)
            .min_w_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.atelier.typography.size_sm)
                    .text_color(
                        if status.is_some_and(|status| status.executable.is_some()) {
                            theme.text
                        } else {
                            theme.text_muted
                        },
                    )
                    .child(executable),
            )
            .child(
                Button::new("voicevox-engine-choose", self.t(Key::MenuChoose))
                    .size(ControlSize::Small)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_voicevox_engine(cx))),
            )
            .when(panel.preferences.engine.is_some(), |row| {
                row.child(
                    Button::new("voicevox-engine-clear", self.t(Key::MenuClear))
                        .ghost()
                        .size(ControlSize::Small)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let mut preferences = this.voicevox_engine.preferences.clone();
                            preferences.engine = None;
                            this.apply_voicevox_preferences(preferences, cx);
                        })),
                )
            });
        let mut engine = FormField::new(self.t(Key::VoiceSetupVoicevox))
            .description(self.t(Key::VoicevoxEngineNote))
            .note(state)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.atelier.spacing.sm)
                    .min_w_0()
                    .child(path_row)
                    .child(buttons),
            );
        if let Some((message, failed)) = &panel.message {
            engine = engine.child(
                div()
                    .text_size(theme.atelier.typography.size_sm)
                    .text_color(if *failed {
                        theme.danger
                    } else {
                        theme.text_muted
                    })
                    .child(message.clone()),
            );
        }
        let start_when_needed = FormField::new(self.t(Key::VoicevoxEngineStartWhenNeeded))
            .description(self.t(Key::VoicevoxEngineStartWhenNeededNote))
            .beside()
            .child(
                Switch::new(
                    "voicevox-engine-when-needed",
                    panel.preferences.start_when_needed,
                )
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    let mut preferences = this.voicevox_engine.preferences.clone();
                    preferences.start_when_needed = *on;
                    this.apply_voicevox_preferences(preferences, cx);
                })),
            );
        [
            engine.into_any_element(),
            start_when_needed.into_any_element(),
        ]
    }
}

/// Which buttons can be pressed in `state`.
///
/// Stop and Restart only for an Engine Auris started: one started elsewhere belongs to whoever
/// started it. Start only when nothing answers. Nothing while an action is under way or before
/// the first answer.
pub(super) fn engine_controls(state: Option<&VoicevoxEngineState>, busy: bool) -> EngineControls {
    let (start, managed) = match state {
        _ if busy => (false, false),
        None => (false, false),
        Some(VoicevoxEngineState::Stopped) => (true, false),
        Some(VoicevoxEngineState::Starting { .. }) => (false, true),
        Some(VoicevoxEngineState::Running { pid, .. }) => (false, pid.is_some()),
    };
    EngineControls {
        start,
        stop: managed,
        restart: managed,
    }
}

/// The line saying what answers.
pub(super) fn engine_state_text(
    status: Option<&VoicevoxEngineStatus>,
    busy: bool,
    language: Language,
) -> String {
    match status.map(|status| &status.state) {
        Some(VoicevoxEngineState::Starting { pid }) => {
            messages::voicevox_engine_loading(language, pid)
        }
        _ if busy => Key::VoicevoxEngineChecking.get(language).to_string(),
        None => Key::VoicevoxEngineChecking.get(language).to_string(),
        Some(VoicevoxEngineState::Stopped) => Key::VoicevoxEngineStopped.get(language).to_string(),
        Some(VoicevoxEngineState::Running {
            version,
            pid: Some(pid),
        }) => messages::voicevox_engine_running(language, version, pid),
        Some(VoicevoxEngineState::Running { version, pid: None }) => {
            messages::voicevox_engine_running_elsewhere(language, version)
        }
    }
}

/// The executable Auris would start, saying when it was found rather than chosen.
pub(super) fn executable_text(
    executable: Option<&std::path::Path>,
    chosen: bool,
    language: Language,
) -> String {
    match executable {
        Some(path) if chosen => path.display().to_string(),
        Some(path) => format!(
            "{} ({})",
            path.display(),
            Key::VoicevoxEngineDetected.get(language)
        ),
        None => Key::VoicevoxEngineNotFound.get(language).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn running(pid: Option<u32>) -> VoicevoxEngineState {
        VoicevoxEngineState::Running {
            version: "0.26.2".into(),
            pid,
        }
    }

    #[test]
    fn only_an_engine_auris_started_can_be_stopped_or_restarted() {
        let mine = engine_controls(Some(&running(Some(42))), false);
        assert_eq!(
            mine,
            EngineControls {
                start: false,
                stop: true,
                restart: true
            }
        );
        let theirs = engine_controls(Some(&running(None)), false);
        assert_eq!(
            theirs,
            EngineControls {
                start: false,
                stop: false,
                restart: false
            }
        );
        let loading = engine_controls(Some(&VoicevoxEngineState::Starting { pid: 7 }), false);
        assert!(loading.stop && loading.restart && !loading.start);
    }

    #[test]
    fn start_is_offered_only_when_nothing_answers_and_nothing_is_under_way() {
        assert!(engine_controls(Some(&VoicevoxEngineState::Stopped), false).start);
        let busy = engine_controls(Some(&VoicevoxEngineState::Stopped), true);
        assert!(!busy.start && !busy.stop && !busy.restart);
        let unknown = engine_controls(None, false);
        assert!(!unknown.start && !unknown.stop && !unknown.restart);
    }

    #[test]
    fn the_state_line_says_who_started_the_engine() {
        let status = |state| VoicevoxEngineStatus {
            state,
            executable: None,
        };
        let english = Language::English;
        assert!(
            engine_state_text(Some(&status(running(Some(42)))), false, english)
                .contains("started by Auris (PID 42)")
        );
        assert!(
            engine_state_text(Some(&status(running(None))), false, english)
                .contains("started outside Auris")
        );
        assert_eq!(
            engine_state_text(Some(&status(VoicevoxEngineState::Stopped)), false, english),
            Key::VoicevoxEngineStopped.get(english)
        );
        // A loading Engine keeps saying so while the button that started it waits.
        assert!(
            engine_state_text(
                Some(&status(VoicevoxEngineState::Starting { pid: 7 })),
                true,
                english
            )
            .contains("PID 7")
        );
    }

    #[test]
    fn a_found_executable_says_it_was_found() {
        let english = Language::English;
        let path = Path::new("/Applications/VOICEVOX.app/Contents/Resources/vv-engine/run");
        assert_eq!(
            executable_text(Some(path), true, english),
            path.display().to_string()
        );
        assert!(executable_text(Some(path), false, english).ends_with("(found automatically)"));
        assert_eq!(
            executable_text(None, false, english),
            Key::VoicevoxEngineNotFound.get(english)
        );
    }
}
