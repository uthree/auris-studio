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
    async_channel::Sender<(i64, i32)>,
    async_channel::Receiver<(i64, i32)>,
)> = LazyLock::new(async_channel::unbounded);

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_activateAccessibleControl(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    token: i64,
    action: i32,
) {
    let _ = ACTION.0.try_send((token, action));
}

#[derive(Default)]
pub(super) struct State {
    pub(super) rendered: bool,
    pub(super) bridge: Option<Bridge>,
    pub(super) settings_scroll: ScrollHandle,
}

impl State {
    pub(super) fn frame(
        &mut self,
        page: Option<Page>,
        scroll: ScrollHandle,
        cx: &Context<PianoRoll>,
    ) -> Frame {
        self.rendered = true;
        if self.bridge.as_ref().is_some_and(|old| old.page != page) {
            self.bridge.take();
        }
        let bridge = self
            .bridge
            .get_or_insert_with(|| Bridge::new(page, scroll, cx));
        bridge.frame()
    }
}

pub(super) struct Bridge {
    page: Option<Page>,
    scroll: ScrollHandle,
    token: i64,
    _listener: Task<()>,
    last: Rc<RefCell<String>>,
}

impl Bridge {
    fn new(page: Option<Page>, scroll: ScrollHandle, cx: &Context<PianoRoll>) -> Self {
        let token = NEXT.fetch_add(1, Ordering::Relaxed);
        let listener = cx.spawn(async move |view, cx| {
            while let Ok((source, action)) = ACTION.1.recv().await {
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
                        if matches!(action, -1 | -2) {
                            let scroll = &bridge.scroll;
                            let mut offset = scroll.offset();
                            let page = scroll.bounds().size.height * 0.8;
                            offset.y += if action == -1 { page } else { -page };
                            scroll.set_offset(offset);
                            cx.notify();
                        } else if let Some(page) = page {
                            view.settings_access_action(page, action as usize, cx);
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
            page,
            scroll,
            _listener: listener,
            last: Default::default(),
        }
    }

    pub(super) fn frame(&self) -> Frame {
        Frame {
            scroll: self.scroll.clone(),
            token: self.token,
            last: self.last.clone(),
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

pub(super) struct Frame {
    pub(super) scroll: ScrollHandle,
    token: i64,
    last: Rc<RefCell<String>>,
    nodes: Rc<RefCell<Vec<serde_json::Value>>>,
}

impl Frame {
    pub(super) fn mark(
        &self,
        button: Stateful<Div>,
        id: usize,
        label: String,
        selected: bool,
    ) -> Stateful<Div> {
        let nodes = self.nodes.clone();
        button.relative().child(
            canvas(
                |_, _, _| (),
                move |area, (), window, _| {
                    let visible = area.intersect(&window.content_mask().bounds);
                    if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
                        return;
                    }
                    let physical = |n: crate::gpui::Pixels| {
                        (f32::from(n) * window.scale_factor()).round() as i32
                    };
                    nodes.borrow_mut().push(serde_json::json!([
                        id,
                        label,
                        physical(visible.origin.x),
                        physical(visible.origin.y),
                        physical(visible.size.width),
                        physical(visible.size.height),
                        selected
                    ]));
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }

    pub(super) fn publish(&self) -> impl IntoElement + use<> {
        let scroll = self.scroll.clone();
        let token = self.token;
        let last = self.last.clone();
        let nodes = self.nodes.clone();
        canvas(
            |_, _, _| (),
            move |_, (), _, _| {
                let y = -scroll.offset().y;
                let data = serde_json::json!([
                    y > px(1.),
                    y + px(1.) < scroll.max_offset().y,
                    *nodes.borrow()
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
