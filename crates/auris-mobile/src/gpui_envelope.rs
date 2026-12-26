//! Touch adapter for the same ADSR graph drawn in the desktop plugin window.
use super::{
    PianoRoll,
    envelope_ui::{Adsr, Handle, handle_at, moved, paint_envelope, read_envelope},
    graph_paint::unit_of,
    pointer_input::{Pointer, pointer_input},
};
use crate::gpui::{
    Bounds, Context, Div, Pixels, Point, Stateful, canvas, div, point, prelude::*, px, rgb, size,
};
use crate::gpui_roll::palette;
use auris_session::prelude::{ParamDescriptor, ParamId, ParamTarget};

#[derive(Clone, Copy)]
pub(super) struct Drag {
    handle: Handle,
    revision: u64,
    targets: [ParamTarget; 4],
    before: Adsr,
    preview: Adsr,
    origin: Point<Pixels>,
}

impl Drag {
    fn changes(self) -> Vec<(ParamTarget, f32)> {
        let values = |env: Adsr| [env.attack, env.decay, env.sustain, env.release];
        self.targets
            .into_iter()
            .zip(values(self.preview))
            .zip(values(self.before))
            .filter_map(|((target, next), old)| (old != next).then_some((target, next)))
            .collect()
    }
}

fn inset(area: Bounds<Pixels>) -> Bounds<Pixels> {
    // Leave room for Android's back gesture on either edge, including at zero attack.
    let side = px(32.).min(area.size.width * 0.2);
    Bounds {
        origin: area.origin + point(side, px(12.)),
        size: size(
            (area.size.width - side * 2.).max(px(1.)),
            (area.size.height - px(24.)).max(px(1.)),
        ),
    }
}

pub(super) fn graph(
    parameters: &[(ParamDescriptor, f32)],
    target: impl Fn(ParamId) -> ParamTarget,
    revision: u64,
    drag: Option<Drag>,
    cx: &Context<PianoRoll>,
) -> Option<Stateful<Div>> {
    let find = |key: &str| parameters.iter().find(|(d, _)| d.key == key);
    let env = read_envelope(|key| find(key).map(|(d, v)| (*v, d.max)))?;
    let axis = |key: &str| find(key).map(|(d, _)| target(d.id));
    let targets = [
        axis(Handle::Attack.key())?,
        axis(Handle::Decay.key())?,
        axis("sustain")?,
        axis(Handle::Release.key())?,
    ];
    let displayed = drag
        .filter(|d| d.targets == targets && d.revision == revision)
        .map_or(env, |d| d.preview);
    let graph = div()
        .id("adsr")
        .w_full()
        .h(px(112.))
        .flex_shrink_0()
        .bg(rgb(palette().sunken))
        .child(
            canvas(
                |_, _, _| {},
                move |area, _, window, _| {
                    paint_envelope(
                        window,
                        inset(area),
                        displayed,
                        rgb(palette().accent).into(),
                        5.,
                    )
                },
            )
            .size_full(),
        );
    Some(pointer_input(
        graph,
        cx,
        move |view, area, phase, pos, cx| {
            let bounds = inset(area);
            if matches!(phase, Pointer::Start) {
                let radius = (
                    18. / f32::from(bounds.size.width),
                    18. / f32::from(bounds.size.height),
                );
                view.envelope_drag =
                    handle_at(env, unit_of(bounds, pos), radius).map(|handle| Drag {
                        handle,
                        revision,
                        targets,
                        before: env,
                        preview: env,
                        origin: pos,
                    });
            } else if let Some(mut drag) = view.envelope_drag.take()
                && drag.targets == targets
                && drag.revision == revision
                && !matches!(phase, Pointer::Cancel)
            {
                let delta = pos - drag.origin;
                drag.preview = if delta.x.abs().max(delta.y.abs()) < px(2.) {
                    drag.before
                } else {
                    let (_, centre) = super::envelope_ui::handles(drag.before)
                        .into_iter()
                        .find(|(h, _)| *h == drag.handle)
                        .expect("each ADSR handle has a position");
                    moved(
                        drag.before,
                        drag.handle,
                        (
                            centre.0 + delta.x / bounds.size.width,
                            centre.1 - delta.y / bounds.size.height,
                        ),
                    )
                };
                if matches!(phase, Pointer::End) {
                    view.edit(
                        |editor| {
                            if editor.session().revision() != drag.revision {
                                return Err(auris_i18n::Key::MobileEnvelopeChanged
                                    .get(crate::gpui_roll::ui_language())
                                    .into());
                            }
                            editor.set_parameters(&drag.changes())
                        },
                        cx,
                    );
                } else {
                    view.envelope_drag = Some(drag);
                }
            }
            cx.notify();
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn envelope_keeps_both_edges_clear_and_fits_narrow_panels() {
        for width in [96., 340., 640.] {
            let bounds = inset(Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(width), px(112.)),
            });
            assert!(bounds.size.width >= px(width * 0.59));
            assert!((bounds.origin.x * 2. + bounds.size.width - px(width)).abs() < px(0.01));
            if width >= 340. {
                assert!(bounds.origin.x >= px(32.));
            }
        }
    }
}
