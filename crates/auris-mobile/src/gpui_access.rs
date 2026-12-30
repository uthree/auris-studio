//! Mirror the visible GPUI controls to Android accessibility services.
use super::{PianoRoll, settings::Page};
use crate::gpui::{Context, Div, ScrollHandle, Stateful, Task, canvas, prelude::*, px};
use gpui_mobile::android::jni as mobile_jni;
use jni::{
    EnvUnowned, jni_sig, jni_str,
    objects::{JClass, JValue},
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        LazyLock,
        atomic::{AtomicI64, Ordering},
    },
};

static NEXT: AtomicI64 = AtomicI64::new(1);
static ACTION: LazyLock<(
    async_channel::Sender<(i64, i32, Option<f32>)>,
    async_channel::Receiver<(i64, i32, Option<f32>)>,
)> = LazyLock::new(async_channel::unbounded);

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_activateAccessibleControl(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    token: i64,
    action: i32,
) {
    let _ = ACTION.0.try_send((token, action, None));
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_adjustAccessibleControl(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    token: i64,
    action: i32,
    value: f32,
) {
    if action >= 0 && value.is_finite() {
        let _ = ACTION.0.try_send((token, action, Some(value)));
    }
}

#[derive(Default)]
pub(super) struct State {
    pub(super) rendered: bool,
    pub(super) agent_pane: crate::gpui_agent::SettingsPane,
    pub(super) bridge: Option<Bridge>,
    pub(super) settings_scroll: ScrollHandle,
}

// Recreate the bridge on layout changes so the wrapped toolbar cannot
// inherit the compact strip's horizontal offset or pending scroll events.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Vertical,
    Recovery(Option<super::recovery::RecoveryDialog>),
    Projects { wide: bool, deleted: bool },
    Recent,
    WrappedToolbar,
    CompactToolbar,
}

impl State {
    pub(super) fn frame(
        &mut self,
        page: Option<Page>,
        scroll: ScrollHandle,
        cx: &Context<PianoRoll>,
    ) -> Frame {
        self.surface(page, scroll, Layout::Vertical, cx)
    }

    // Changing the decision invalidates queued actions from the previous prompt.
    pub(super) fn recovery(
        &mut self,
        dialog: Option<super::recovery::RecoveryDialog>,
        cx: &Context<PianoRoll>,
    ) -> Frame {
        self.surface(None, Default::default(), Layout::Recovery(dialog), cx)
    }

    pub(super) fn projects(&mut self, wide: bool, deleted: bool, cx: &Context<PianoRoll>) -> Frame {
        self.surface(
            None,
            Default::default(),
            Layout::Projects { wide, deleted },
            cx,
        )
    }

    pub(super) fn recent(&mut self, scroll: ScrollHandle, cx: &Context<PianoRoll>) -> Frame {
        self.surface(None, scroll, Layout::Recent, cx)
    }

    pub(super) fn editor(&mut self, compact: bool, cx: &Context<PianoRoll>) -> Frame {
        self.surface(
            None,
            Default::default(),
            if compact {
                Layout::CompactToolbar
            } else {
                Layout::WrappedToolbar
            },
            cx,
        )
    }

    fn surface(
        &mut self,
        page: Option<Page>,
        scroll: ScrollHandle,
        layout: Layout,
        cx: &Context<PianoRoll>,
    ) -> Frame {
        self.rendered = true;
        if self
            .bridge
            .as_ref()
            .is_some_and(|old| old.page != page || old.layout != layout)
        {
            self.bridge.take();
        }
        let bridge = self
            .bridge
            .get_or_insert_with(|| Bridge::new(page, scroll, layout, cx));
        bridge.frame()
    }
}

type Handler = Rc<dyn Fn(&mut PianoRoll, &mut Context<PianoRoll>)>;
#[derive(Clone)]
enum Action {
    Press(Handler),
    Adjust {
        range: [f32; 4],
        run: Rc<dyn Fn(&mut PianoRoll, f32, &mut Context<PianoRoll>)>,
    },
}
type Actions = Rc<RefCell<std::collections::HashMap<usize, Action>>>;

pub(super) struct Bridge {
    layout: Layout,
    actions: Actions,
    page: Option<Page>,
    scroll: ScrollHandle,
    list: ScrollHandle,
    active_list: Rc<RefCell<ScrollHandle>>,
    tools: ScrollHandle,
    mixer: ScrollHandle,
    token: i64,
    _listener: Task<()>,
    last: Rc<RefCell<String>>,
}

impl Bridge {
    fn new(
        page: Option<Page>,
        scroll: ScrollHandle,
        layout: Layout,
        cx: &Context<PianoRoll>,
    ) -> Self {
        let token = NEXT.fetch_add(1, Ordering::Relaxed);
        let listener = cx.spawn(async move |view, cx| {
            while let Ok((source, action, value)) = ACTION.1.recv().await {
                if source != token {
                    continue;
                }
                if view
                    .update(cx, |view, cx| {
                        let Some(bridge) = &view.accessibility.bridge else {
                            return;
                        };
                        if bridge.token != token || view.settings_page != page {
                            return;
                        }
                        if matches!(action, -8..=-1) {
                            // Each scroll region owns a backward/forward pair.
                            let (scroll, horizontal) = match action {
                                -7 | -8 => (bridge.mixer.clone(), false),
                                -5 | -6 => (bridge.tools.clone(), true),
                                -3 | -4 => (bridge.active_list.borrow().clone(), false),
                                _ => (bridge.scroll.clone(), layout == Layout::CompactToolbar),
                            };
                            let mut offset = scroll.offset();
                            let step = if action % 2 != 0 { 0.8 } else { -0.8 };
                            let size = scroll.bounds().size;
                            if horizontal {
                                offset.x += size.width * step;
                            } else {
                                offset.y += size.height * step;
                            }
                            scroll.set_offset(offset);
                            cx.notify();
                        } else if page.is_some() || layout != Layout::Vertical {
                            let handler = bridge.actions.borrow().get(&(action as usize)).cloned();
                            if let Some(run) = handler {
                                // Wait for a fresh paint before accepting another form action.
                                bridge.actions.borrow_mut().clear();
                                match (run, value) {
                                    (Action::Press(run), None) => run(view, cx),
                                    (
                                        Action::Adjust {
                                            range: [min, max, ..],
                                            run,
                                        },
                                        Some(value),
                                    ) => run(view, value.clamp(min, max), cx),
                                    _ => {}
                                }
                                cx.notify();
                            } else if let Some(page) = page {
                                view.settings_access_action(page, action as usize, cx);
                            }
                        } else {
                            view.startup_access_action(action as usize, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            token,
            layout,
            page,
            scroll,
            list: Default::default(),
            active_list: Default::default(),
            tools: Default::default(),
            mixer: Default::default(),
            actions: Default::default(),
            _listener: listener,
            last: Default::default(),
        }
    }

    pub(super) fn frame(&self) -> Frame {
        Frame {
            region: 0,
            list: self.list.clone(),
            active_list: self.active_list.clone(),
            tools: self.tools.clone(),
            mixer: self.mixer.clone(),
            horizontal: self.layout == Layout::CompactToolbar,
            scroll: self.scroll.clone(),
            token: self.token,
            last: self.last.clone(),
            actions: self.actions.clone(),
            visible: Default::default(),
            nodes: Default::default(),
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = send(self.token, "");
    }
}

fn send(token: i64, data: &str) -> Result<(), String> {
    mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let data = env.new_string(data).map_err(|e| e.to_string())?;
        env.call_method(
            &activity,
            jni_str!("setAccessibleControls"),
            jni_sig!("(JLjava/lang/String;)V"),
            &[JValue::Long(token), JValue::Object(&data)],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    })
}

#[derive(Clone)]
pub(crate) struct Frame {
    region: u8,
    list: ScrollHandle,
    active_list: Rc<RefCell<ScrollHandle>>,
    tools: ScrollHandle,
    mixer: ScrollHandle,
    horizontal: bool,
    actions: Actions,
    visible: Actions,
    pub(crate) scroll: ScrollHandle,
    token: i64,
    last: Rc<RefCell<String>>,
    nodes: Rc<RefCell<Vec<serde_json::Value>>>,
}

// Message IDs stay stable as text changes. Buttons occupy lower ranges.
const TEXT_BASE: usize = 6 << 28;
const MESSAGE: usize = TEXT_BASE;
const PROGRESS: usize = TEXT_BASE + 1;
const CHECK: usize = TEXT_BASE + (1 << 24);

impl Frame {
    /// The timeline tool strip pans independently of the top-level tabs.
    pub(super) fn tools(&self) -> Self {
        Self {
            region: 2,
            scroll: self.tools.clone(),
            ..self.clone()
        }
    }

    /// The mixer and arrangement rows can both be visible in split view.
    pub(super) fn mixer(&self) -> Self {
        Self {
            region: 3,
            scroll: self.mixer.clone(),
            ..self.clone()
        }
    }

    /// List controls share the action registry but page independently of navigation.
    pub(crate) fn list_frame(&self) -> Self {
        self.scrolling(&self.list)
    }

    pub(crate) fn scrolling(&self, scroll: &ScrollHandle) -> Self {
        self.active_list.replace(scroll.clone());
        Self {
            region: 1,
            scroll: scroll.clone(),
            ..self.clone()
        }
    }

    /// Use the same localized attachment notice on screen and in the native tree.
    pub(crate) fn attachment_notice(frame: Option<&Self>, slot: usize, text: &'static str) -> Div {
        crate::gpui::div()
            .child(text)
            .when_some(frame, |row, frame| {
                frame.readable(row, 3 + slot, text.to_owned())
            })
    }

    /// Mirror a non-interactive row while retaining its selected state.
    pub(crate) fn read_only(
        &self,
        row: Stateful<Div>,
        slot: usize,
        label: String,
        selected: bool,
    ) -> Stateful<Div> {
        self.mark(row, TEXT_BASE + (1 << 26) + slot, label, selected)
    }

    pub(crate) fn message(&self, element: Stateful<Div>, label: String) -> Stateful<Div> {
        self.mark(element, MESSAGE, label, false)
    }

    pub(crate) fn check_result(&self, element: Stateful<Div>, label: String) -> Stateful<Div> {
        self.mark(element, CHECK, label, false)
    }

    pub(crate) fn status(&self, key: auris_i18n::Key) -> Stateful<Div> {
        let label = key.get(super::ui_language());
        self.mark(
            crate::gpui::div().id(("status", key as usize)).child(label),
            TEXT_BASE + 2 + key as usize,
            label.to_owned(),
            false,
        )
    }

    pub(super) fn progress(&self, label: String) -> Stateful<Div> {
        self.mark(
            crate::gpui::div().id("core-progress").child(label.clone()),
            PROGRESS,
            label,
            false,
        )
    }

    pub(super) fn mark(
        &self,
        button: Stateful<Div>,
        id: usize,
        label: String,
        selected: bool,
    ) -> Stateful<Div> {
        self.mark_action(button, id, label, selected, None)
    }

    fn mark_action(
        &self,
        button: Stateful<Div>,
        id: usize,
        label: String,
        selected: bool,
        handler: Option<Handler>,
    ) -> Stateful<Div> {
        button
            .relative()
            .child(self.marker(id, label, selected, handler.map(Action::Press)))
    }

    /// Expose visible text without adding a touch target or a live announcement.
    pub(crate) fn readable(&self, element: Div, index: usize, text: String) -> Div {
        let id = TEXT_BASE + (1 << 25) + index;
        element.relative().child(self.marker(id, text, false, None))
    }

    /// A non-clickable native SeekBar overlays the same bounds as the GPUI row.
    pub(super) fn slider(
        &self,
        element: Div,
        index: usize,
        text: String,
        range: [f32; 4],
        run: impl Fn(&mut PianoRoll, f32, &mut Context<PianoRoll>) + 'static,
    ) -> Div {
        let id = TEXT_BASE + (1 << 27) + index;
        element.relative().child(self.marker(
            id,
            text,
            false,
            Some(Action::Adjust {
                range,
                run: Rc::new(run),
            }),
        ))
    }

    fn marker(
        &self,
        id: usize,
        label: String,
        selected: bool,
        handler: Option<Action>,
    ) -> impl IntoElement + use<> {
        let region = self.region;
        // Each pane has its own Undo and Redo peers in split view.
        let id = if region == 3 && id < TEXT_BASE {
            id + (1 << 28)
        } else {
            id
        };
        let visible_actions = self.visible.clone();
        let nodes = self.nodes.clone();
        canvas(
            |_, _, _| (),
            move |area, (), window, _| {
                let visible = area.intersect(&window.content_mask().bounds);
                if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
                    return;
                }
                if let Some(run) = &handler {
                    visible_actions.borrow_mut().insert(id, run.clone());
                }
                let range = match &handler {
                    Some(Action::Adjust { range, .. }) => Some(*range),
                    _ => None,
                };
                let physical =
                    |n: crate::gpui::Pixels| (f32::from(n) * window.scale_factor()).round() as i32;
                nodes.borrow_mut().push(serde_json::json!([
                    id,
                    label,
                    physical(visible.origin.x),
                    physical(visible.origin.y),
                    physical(visible.size.width),
                    physical(visible.size.height),
                    selected,
                    id >= TEXT_BASE,
                    id == MESSAGE || id == CHECK,
                    region,
                    range
                ]));
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }

    pub(super) fn publish(&self) -> impl IntoElement + use<> {
        let actions = self.actions.clone();
        let visible = self.visible.clone();
        let scroll = self.scroll.clone();
        let horizontal = self.horizontal;
        let list = self.active_list.clone();
        let tools = self.tools.clone();
        let mixer = self.mixer.clone();
        let token = self.token;
        let last = self.last.clone();
        let nodes = self.nodes.clone();
        canvas(
            |_, _, _| (),
            move |_, (), _, _| {
                *actions.borrow_mut() = std::mem::take(&mut *visible.borrow_mut());
                let offset = scroll.offset();
                let limit = scroll.max_offset();
                let (position, end) = if horizontal {
                    (-offset.x, limit.x)
                } else {
                    (-offset.y, limit.y)
                };
                let list = list.borrow();
                let list_y = -list.offset().y;
                let tools_x = -tools.offset().x;
                let data = serde_json::json!([
                    position > px(1.),
                    position + px(1.) < end,
                    *nodes.borrow(),
                    list_y > px(1.),
                    list_y + px(1.) < list.max_offset().y,
                    tools_x > px(1.),
                    tools_x + px(1.) < tools.max_offset().x,
                    -mixer.offset().y > px(1.),
                    -mixer.offset().y + px(1.) < mixer.max_offset().y
                ])
                .to_string();
                if *last.borrow() != data {
                    match send(token, &data) {
                        Ok(()) => *last.borrow_mut() = data,
                        Err(error) => log::warn!("Could not publish accessible controls: {error}"),
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

/// Bind one action to both touch and the native peer when rendered in Settings.
pub(crate) fn control(
    frame: Option<&Frame>,
    button: Stateful<Div>,
    id: usize,
    label: String,
    selected: bool,
    cx: &Context<PianoRoll>,
    run: impl Fn(&mut PianoRoll, &mut Context<PianoRoll>) + 'static,
) -> Stateful<Div> {
    let run: Handler = Rc::new(run);
    let button = match frame {
        Some(frame) => frame.mark_action(button, id, label, selected, Some(run.clone())),
        None => button,
    };
    button.on_click(cx.listener(move |view, _, _, cx| run(view, cx)))
}
