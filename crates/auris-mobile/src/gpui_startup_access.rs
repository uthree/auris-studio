//! Mirror the visible GPUI chooser controls to Android accessibility services.
use super::{Choice, PianoRoll};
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
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_activateChooser(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    token: i64,
    action: i32,
) {
    let _ = ACTION.0.try_send((token, action));
}

pub(in crate::gpui_roll) struct Bridge {
    token: i64,
    _listener: Task<()>,
    last: Rc<RefCell<String>>,
}

impl Bridge {
    pub(super) fn new(cx: &Context<PianoRoll>) -> Self {
        let token = NEXT.fetch_add(1, Ordering::Relaxed);
        let listener = cx.spawn(async move |view, cx| {
            while let Ok((source, action)) = ACTION.1.recv().await {
                if source != token {
                    continue;
                }
                if view
                    .update(cx, |view, cx| {
                        if view.startup_keys.access.as_ref().map(|a| a.token) != Some(token) {
                            return;
                        }
                        if matches!(action, -1 | -2) {
                            let scroll = &view.startup_keys.scroll;
                            let mut offset = scroll.offset();
                            let page = scroll.bounds().size.height * 0.8;
                            offset.y += if action == -1 { page } else { -page };
                            scroll.set_offset(offset);
                            cx.notify();
                        } else if let Some(choice) = super::ORDER.get(action as usize) {
                            view.activate_startup(*choice, cx);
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
            _listener: listener,
            last: Default::default(),
        }
    }

    pub(super) fn frame(&self) -> Frame {
        Frame {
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
            jni_str!("setChooserNodes"),
            jni_sig!("(JLjava/lang/String;)V"),
            &[JValue::Long(token), JValue::Object(&data)],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    })
}

pub(super) struct Frame {
    token: i64,
    last: Rc<RefCell<String>>,
    nodes: Rc<RefCell<Vec<serde_json::Value>>>,
}

impl Frame {
    pub(super) fn mark(
        &self,
        button: Stateful<Div>,
        choice: Choice,
        label: String,
    ) -> Stateful<Div> {
        let nodes = self.nodes.clone();
        let id = super::ORDER.iter().position(|c| *c == choice).unwrap();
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
                        physical(visible.size.height)
                    ]));
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }

    pub(super) fn publish(self, scroll: ScrollHandle) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |_, (), _, _| {
                let y = -scroll.offset().y;
                let data = serde_json::json!([
                    y > px(1.),
                    y + px(1.) < scroll.max_offset().y,
                    *self.nodes.borrow()
                ])
                .to_string();
                if *self.last.borrow() != data {
                    match send(self.token, &data) {
                        Ok(()) => *self.last.borrow_mut() = data,
                        Err(error) => log::warn!("Could not publish chooser actions: {error}"),
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}
