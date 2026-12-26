//! Register for committed Back gestures only while a surface can be dismissed.
use super::{Context, Panel, PianoRoll, Task, Window, recovery::RecoveryDialog};
use gpui_mobile::android::jni as mobile_jni;
use jni::{
    EnvUnowned, jni_sig, jni_str,
    objects::{JClass, JValue},
};
use std::sync::{
    LazyLock,
    atomic::{AtomicI64, Ordering},
};

static NEXT: AtomicI64 = AtomicI64::new(1);
static BACK: LazyLock<(async_channel::Sender<i64>, async_channel::Receiver<i64>)> =
    LazyLock::new(async_channel::unbounded);

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_commitBack(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    token: i64,
) {
    let _ = BACK.0.try_send(token);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Settings(super::settings::Page),
    Singer(super::singer::BackTarget),
    Agent(crate::gpui_agent::BackTarget),
    TrackInput,
    Tuning,
    Progression,
    Take,
    Issue,
    Crash,
    Recovery,
    RecoveryRead,
    Audio,
    Video,
    Processor,
    Projects,
    ResumeEditor,
    About,
    License,
    GraphMenu,
    Choice,
    Preview,
    Workshop,
    CurveMenu,
    Events,
    Curve,
    Panel(Panel),
}

pub(super) struct Navigation {
    _listener: Task<()>,
    target: Option<Action>,
    token: i64,
}

impl Navigation {
    pub(super) fn new(window: &Window, cx: &Context<PianoRoll>) -> Self {
        let listener = cx.spawn_in(window, async move |view, cx| {
            while let Ok(token) = BACK.1.recv().await {
                if view
                    .update_in(cx, |view, window, cx| {
                        // A queued gesture must never dismiss the next screen.
                        if token == view.back.token
                            && let Some(action) = view.back.target
                            && view.back_action() == Some(action)
                        {
                            view.dismiss(action, window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            _listener: listener,
            target: None,
            token: 0,
        }
    }
}

impl PianoRoll {
    pub(super) fn sync_back(&mut self) {
        let target = self.back_action();
        if target == self.back.target {
            return;
        }
        let token = if target.is_some() {
            NEXT.fetch_add(1, Ordering::Relaxed)
        } else {
            0
        };
        match mobile_jni::with_env(|env| {
            let activity = mobile_jni::activity(env)?;
            env.call_method(
                &activity,
                jni_str!("setBackTarget"),
                jni_sig!("(J)V"),
                &[JValue::Long(token)],
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
        }) {
            Ok(()) => {
                self.back.target = target;
                self.back.token = token;
            }
            Err(error) => log::warn!("Could not update Android Back handling: {error}"),
        }
    }

    fn back_action(&self) -> Option<Action> {
        if self.reference_take.is_some() {
            return Some(Action::Take);
        }
        if self.document_transfer.is_some() {
            return self.recovery.reading().then_some(Action::RecoveryRead);
        }
        if self.issue.is_some() {
            return Some(Action::Issue);
        }
        if self.crash.is_some() {
            return Some(Action::Crash);
        }
        if !matches!(self.recovery.dialog, RecoveryDialog::Hidden) {
            return Some(Action::Recovery);
        }
        if self.audio_export.dialog_open() {
            return Some(Action::Audio);
        }
        if self.video_export.dialog_open() {
            return Some(Action::Video);
        }
        if self.clip_processor.is_some() {
            return Some(Action::Processor);
        }
        if let Some(page) = self.settings_page {
            return Some(Action::Settings(page));
        }
        if let Some(about) = &self.project_browser.about {
            return Some(if about.document.is_some() {
                Action::License
            } else {
                Action::About
            });
        }
        if self.startup_open {
            if self.agent_preview_open() {
                return Some(Action::Preview);
            }
            if self.workshop.open {
                return Some(Action::Workshop);
            }
            if self.project_browser.open {
                return Some(Action::Projects);
            }
            return self.startup_from_editor.then_some(Action::ResumeEditor);
        }
        if self.project_browser.recent.is_some() {
            return Some(Action::Projects);
        }
        if self.editor.is_err() {
            return None;
        }
        if self.project_browser.open {
            return Some(Action::Projects);
        }
        Some(match self.panel {
            Panel::Roll if self.curve_lane.menu => Action::CurveMenu,
            Panel::Roll if self.event_list.open => Action::Events,
            Panel::Roll if self.curve_lane.shown.is_some() => Action::Curve,
            Panel::Roll => return None,
            Panel::Agent if self.agent_preview_open() => Action::Preview,
            Panel::Agent if self.workshop.open => Action::Workshop,
            Panel::Agent => self
                .agent
                .back_target()
                .map(Action::Agent)
                .unwrap_or(Action::Panel(Panel::Roll)),
            Panel::SignalFlow
                if self
                    .signal_flow
                    .as_ref()
                    .is_some_and(|flow| flow.menu_open()) =>
            {
                Action::GraphMenu
            }
            _ if self.parameter_choice.is_some() => Action::Choice,
            Panel::Tracks if self.arrangement.input_picker.is_some() => Action::TrackInput,
            Panel::Sound => self
                .singer_back_target()
                .map(Action::Singer)
                .unwrap_or(Action::Panel(Panel::Roll)),
            Panel::EffectSidechain => Action::Panel(Panel::EffectParameters),
            Panel::EffectCatalog | Panel::EffectParameters => {
                Action::Panel(self.graph_mixer_back(Panel::Effects))
            }
            Panel::Effects | Panel::SignalFlow | Panel::Routing => {
                Action::Panel(self.graph_mixer_back(Panel::Mixer))
            }
            Panel::Layer => Action::Panel(Panel::Tracks),
            Panel::TrackColor => Action::Panel(self.graph_mixer_back(Panel::Tracks)),
            Panel::TimbreMap | Panel::SoundFonts => Action::Panel(Panel::Sound),
            Panel::AudioClip => Action::Panel(
                self.arrangement
                    .audio_clip_back
                    .unwrap_or(Panel::Arrangement),
            ),
            Panel::Harmony if self.arrangement.tuning_open => Action::Tuning,
            Panel::Harmony if self.arrangement.progression_at.is_some() => Action::Progression,
            Panel::Automation | Panel::Harmony => Action::Panel(Panel::Arrangement),
            _ => Action::Panel(Panel::Roll),
        })
    }

    fn dismiss(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Settings(page) => self.leave_settings(page, cx),
            Action::Take => return self.stop_reference_take(true, cx),
            Action::Issue => return self.leave_issue(cx),
            Action::Crash => {
                self.crash = None;
                self.reviewing_crash = false;
            }
            Action::RecoveryRead => self.recovery.cancel_read(),
            Action::Recovery => {
                self.recovery.dialog = RecoveryDialog::Hidden;
                self.message = None;
            }
            Action::Audio => self.audio_export.cancel(),
            Action::Video => self.video_export.close_dialog(),
            Action::Processor => self.clip_processor = None,
            Action::About | Action::License => return self.leave_about(cx),
            Action::Projects if self.project_browser.recent.is_some() => {
                return self.leave_recent(cx);
            }
            Action::Projects if self.project_browser.workspace.is_some() => {
                return self.workspace_back(cx);
            }
            Action::Projects => return self.close_projects(cx),
            Action::ResumeEditor => return self.resume_editor(cx),
            Action::GraphMenu => {
                if let Some(flow) = &mut self.signal_flow {
                    flow.close_menu();
                }
            }
            Action::Choice => return self.close_parameter_choice(window, cx),
            Action::Preview => self.close_agent_file_preview(),
            Action::Singer(target) => self.dismiss_singer(target),
            Action::Agent(target) => self.agent.dismiss_target(target),
            Action::Workshop => self.back_from_workshop(),
            Action::CurveMenu => self.curve_lane.menu = false,
            Action::Events => self.event_list.open = false,
            Action::Curve => self.curve_lane = Default::default(),
            Action::TrackInput => self.arrangement.input_picker = None,
            Action::Tuning => self.arrangement.tuning_open = false,
            Action::Progression => self.arrangement.progression_at = None,
            Action::Panel(panel) => return self.show_panel(panel, cx),
        }
        cx.notify();
    }
}
