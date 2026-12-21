//! Touch placement and single-undo comment dragging on either timeline.
use super::{
    PianoRoll, button, pointer_input::Pointer, signal_flow::mixer_note_ui::pin_tag, ui_language,
};
use crate::gpui::{Bounds, Context, Div, Pixels, Point, Stateful, prelude::*, px, relative, rgb};
use crate::gpui_roll::palette;
use auris_i18n::Key;
use auris_session::prelude::*;

#[derive(Default)]
pub(super) struct Pins {
    pub(super) active: bool,
    drag: Option<Drag>,
}

#[derive(Clone, Copy)]
struct Drag {
    host: CommentHost,
    id: Option<CommentId>,
    revision: u64,
    origin: Point<Pixels>,
    offset: Ticks,
    at: Ticks,
    pitch: Option<u8>,
    moved: bool,
}

// The tag and its hit area must agree, including on narrow views where text is clipped.
fn tag_width(text: &str) -> f32 {
    (14. + 8.
        * text
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(16)
            .count() as f32)
        .clamp(36., 125.)
}

impl Pins {
    pub(super) fn cancel(&mut self) {
        self.drag = None;
    }
    pub(super) fn tags(
        &self,
        session: &Session,
        host: CommentHost,
        start: Ticks,
        length: Ticks,
        pitches: &[u8],
    ) -> Vec<Div> {
        if !self.active {
            return vec![];
        }
        session
            .comments(host)
            .iter()
            .filter_map(|note| {
                let preview = self
                    .drag
                    .filter(|d| d.host == host && d.id == Some(note.id) && d.moved);
                let (at, pitch) = preview.map_or((note.at, note.pitch), |d| (d.at, d.pitch));
                if at < start || at > start + length {
                    return None;
                }
                let top = match pitch {
                    None => 0.,
                    Some(p) => pitches.iter().position(|v| *v == p)? as f32 / pitches.len() as f32,
                };
                let left = (at - start).raw() as f32 / length.raw().max(1) as f32;
                Some(
                    pin_tag(
                        &note.text,
                        rgb(if preview.is_some() {
                            palette().accent
                        } else {
                            palette().warning
                        })
                        .into(),
                        rgb(palette().surface).into(),
                        rgb(palette().text).into(),
                    )
                    .left(relative(left.min(0.985)))
                    .top(relative(top))
                    .h(px(20.))
                    .w(px(tag_width(&note.text)))
                    .rounded(px(3.)),
                )
            })
            .collect()
    }
}

impl PianoRoll {
    pub(super) fn pin_toggle(&self, cx: &Context<Self>) -> Stateful<Div> {
        let label = Key::MenuComment.get(ui_language());
        button(
            "pin-mode",
            if self.pins.active {
                format!("{label} ×")
            } else {
                Key::MenuAddCommentHere.get(ui_language()).to_owned()
            },
        )
        .bg(rgb(if self.pins.active {
            palette().selected
        } else {
            palette().raised
        }))
        .on_click(cx.listener(|view, _, _, cx| {
            view.pins = Pins {
                active: !view.pins.active,
                drag: None,
            };
            view.close_pin_menus();
            cx.notify();
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn pin_pointer(
        &mut self,
        host: CommentHost,
        phase: Pointer,
        pos: Point<Pixels>,
        area: Bounds<Pixels>,
        tick: Ticks,
        start: Ticks,
        span: Ticks,
        pitch: Option<u8>,
        snap: impl Fn(Ticks) -> Ticks,
        cx: &mut Context<Self>,
    ) {
        let Ok(editor) = &self.editor else { return };
        let session = editor.session();
        match phase {
            Pointer::Cancel => self.pins.drag = None,
            Pointer::Start => {
                let hit = session
                    .comments(host)
                    .iter()
                    .filter_map(|note| {
                        if note.at < start || note.at > start + span {
                            return None;
                        }
                        if note
                            .pitch
                            .map_or(pos.y - area.origin.y > px(23.), |p| Some(p) != pitch)
                        {
                            return None;
                        }
                        let dx = (tick - note.at).raw() as f32 * f32::from(area.size.width)
                            / span.raw().max(1) as f32;
                        (-6.0..=tag_width(&note.text))
                            .contains(&dx)
                            .then_some((dx.abs(), note))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, n)| n);
                self.pins.drag = Some(Drag {
                    host,
                    id: hit.map(|n| n.id),
                    revision: session.revision(),
                    origin: pos,
                    offset: hit.map_or(Ticks::ZERO, |n| tick - n.at),
                    at: hit.map_or_else(|| snap(tick), |n| n.at),
                    pitch: hit.map_or(pitch, |n| n.pitch),
                    moved: false,
                });
            }
            Pointer::Move | Pointer::End => {
                let Some(mut drag) = self.pins.drag.take() else {
                    return;
                };
                if drag.revision != session.revision()
                    || (host != drag.host && matches!(drag.host, CommentHost::Clip(_)))
                {
                    cx.notify();
                    return;
                }
                drag.moved |= (pos.x - drag.origin.x)
                    .abs()
                    .max((pos.y - drag.origin.y).abs())
                    > px(5.);
                if drag.moved {
                    drag.at = snap(tick - drag.offset);
                    if drag.pitch.is_some() {
                        drag.pitch = pitch;
                    }
                }
                if matches!(phase, Pointer::Move) {
                    self.pins.drag = Some(drag);
                } else if let Some(id) = drag.id.filter(|_| drag.moved) {
                    self.edit(
                        |editor| {
                            editor
                                .mixer_session()
                                .move_comment(drag.host, id, drag.at, drag.pitch)?;
                            Ok(())
                        },
                        cx,
                    );
                } else {
                    self.prompt_pin(drag.host, drag.id, drag.at, drag.pitch, cx);
                }
            }
        }
        cx.notify();
    }
}
