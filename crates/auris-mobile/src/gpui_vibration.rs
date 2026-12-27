//! Resonant effect displays for the touch mixer.
use super::{
    PianoRoll, button,
    cabinet_ui::Drawing,
    palette,
    pointer_input::{Pointer, pointer_input},
    resonance_plot::{curve_points, number, span_of},
    resonant_shapes::*,
    ui_language,
};
use crate::{
    editor::Editor,
    gpui::{Context, Div, Hsla, div, prelude::*, px, rgb},
};
use auris_i18n::Key;
use auris_session::{
    RESONANCE_HIGH_HZ, RESONANCE_LOW_HZ, RESONANCE_POINTS, RESONANCE_STRINGS, ResonanceFrame,
    ResonanceKind, prelude::midi_name,
};

pub(crate) struct View {
    gain: f32,
    orbit: (f32, f32),
    last: Option<(f32, f32)>,
}
impl Default for View {
    fn default() -> Self {
        Self {
            gain: 24.,
            orbit: (-32., 34.),
            last: None,
        }
    }
}

pub(super) fn kind(id: &str) -> Option<ResonanceKind> {
    Some(match id {
        "auris.fx.body" => ResonanceKind::Body,
        "auris.fx.plate" => ResonanceKind::Plate,
        "auris.fx.spring" => ResonanceKind::Spring,
        "auris.fx.sympathetic" => ResonanceKind::Strings,
        _ => return None,
    })
}
fn t(key: Key) -> &'static str {
    key.get(ui_language())
}

pub(super) fn graph(
    kind: ResonanceKind,
    editor: &Editor,
    live: Option<&ResonanceFrame>,
    knob: impl Fn(&str) -> f32,
    cx: &Context<PianoRoll>,
) -> Div {
    let state = &editor.vibration;
    let mut resting = ResonanceFrame::default();
    let frame = live.filter(|f| f.kind == kind).unwrap_or_else(|| {
        match kind {
            ResonanceKind::Strings => resting_strings(
                &mut resting,
                editor.session().harmony_at_playhead().as_ref(),
                &knob,
            ),
            ResonanceKind::Spring => {
                resting_springs(&mut resting, editor.session().sample_rate(), &knob)
            }
            _ => {}
        }
        &resting
    });
    let gain = button(
        "resonance-gain",
        format!("{}: {:.0}×", t(Key::VisualizerDisplayGain), state.gain),
    )
    .on_click(cx.listener(|view, _, _, cx| {
        if let Ok(editor) = &mut view.editor {
            editor.vibration.gain = next_gain(editor.vibration.gain);
            cx.notify();
        }
    }));
    let root = div()
        .flex()
        .flex_none()
        .flex_col()
        .gap(px(5.))
        .child(div().flex().child(gain));
    if matches!(kind, ResonanceKind::Strings | ResonanceKind::Spring) {
        return lanes(root, frame, state.gain, kind == ResonanceKind::Spring);
    }
    let accent: Hsla = rgb(palette().accent).into();
    let plate = kind == ResonanceKind::Plate;
    let (aspect, columns, values) = if plate {
        (
            PLATE_ASPECT,
            RESONANCE_POINTS,
            plate_surface(frame, state.gain),
        )
    } else {
        let aspect = body_aspect(knob("body"));
        (
            aspect,
            PLATE.0,
            body_surface(&frame.modes, aspect, state.gain),
        )
    };
    let sheet = surface(
        state.orbit,
        aspect,
        columns,
        &values,
        plate.then_some(&frame.values),
    );
    let orbit = pointer_input(
        div().id("resonance-orbit").child(sheet.draw(210.)),
        cx,
        |view, _, phase, pos, cx| {
            let Ok(editor) = &mut view.editor else { return };
            let state = &mut editor.vibration;
            let p = (f32::from(pos.x), f32::from(pos.y));
            match phase {
                Pointer::Start => state.last = Some(p),
                Pointer::End | Pointer::Cancel => state.last = None,
                Pointer::Move => {
                    if let Some(last) = state.last {
                        state.last = Some(p);
                        state.orbit = super::vibration_orbit::drag(state.orbit, last, p);
                        cx.notify();
                    }
                }
            }
        },
    );
    let root = root.child(orbit);
    if plate {
        let decay = curve_points(&frame.curve, frame.curve_len);
        let top = decay.iter().map(|(_, y)| *y).fold(1., f32::max);
        root.child(t(Key::ResonancePlateCaption))
            .child(t(Key::ResonancePlateDecay))
            .child(
                Drawing::new((50f32.log10(), 16000f32.log10()), (0., top * 1.1))
                    .line(decay, accent)
                    .draw(96.),
            )
    } else {
        let x = (RESONANCE_LOW_HZ.log10(), RESONANCE_HIGH_HZ.log10());
        root.child(t(Key::ResonanceBodyCaption))
            .child(t(Key::ResonanceResponse))
            .child(
                Drawing::new(x, RESPONSE_RANGE)
                    .thin_line([(x.0, 0.), (x.1, 0.)], rgb(palette().muted).into())
                    .line(response_points(&frame.response), accent)
                    .draw(106.),
            )
    }
}

fn lanes(mut root: Div, frame: &ResonanceFrame, gain: f32, springs: bool) -> Div {
    let strings = &frame.strings[..frame.string_count.min(RESONANCE_STRINGS)];
    let loudest = strings.iter().map(|s| s.level).fold(0., f32::max);
    let accent: Hsla = rgb(palette().accent).into();
    let muted: Hsla = rgb(palette().muted).into();
    if !springs {
        let tuning = tuning_text(frame.root, frame.classes)
            .unwrap_or_else(|| t(Key::ResonanceNoTuning).to_owned());
        root = root.child(format!("{}: {tuning}", t(Key::ResonanceTunedTo)));
    }
    let (low, high) = strings.iter().fold((f32::MAX, f32::MIN), |(a, b), s| {
        (a.min(s.pitch), b.max(s.pitch))
    });
    let mut levels = Drawing::new(
        if strings.is_empty() {
            (36., 84.)
        } else {
            (low - 1., high + 1.)
        },
        (0., 1.),
    );
    for (i, s) in strings.iter().enumerate() {
        let label = if springs {
            format!("{} · {} ms", i + 1, number(s.pitch * 1000., 0))
        } else {
            midi_name(s.pitch.round().clamp(0., 127.) as i32)
        };
        let color = if s.level > 1e-4 {
            accent
        } else {
            muted.opacity(0.55)
        };
        let points = string_points(&s.points, gain)
            .into_iter()
            .enumerate()
            .map(|(i, y)| (i as f32, y));
        let lane = Drawing::new((0., (RESONANCE_POINTS - 1) as f32), (-1., 1.)).line(points, color);
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().text_color(color).child("●"))
            .child(
                div()
                    .min_w(px(if springs { 78. } else { 42. }))
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(lane.draw(if springs { 36. } else { 26. })),
            );
        if !springs {
            levels = levels.line([(s.pitch, 0.), (s.pitch, level_height(s.level))], accent);
            let level = if loudest > 0. {
                (s.level / loudest).clamp(0., 1.)
            } else {
                0.
            };
            row = row.child(
                div()
                    .flex()
                    .items_end()
                    .h(px(26.))
                    .w(px(4.))
                    .bg(rgb(palette().sunken))
                    .child(div().w_full().h(px(26. * level)).bg(accent)),
            );
        }
        root = root.child(row);
    }
    if springs {
        let delay = curve_points(&frame.curve, frame.curve_len);
        let (low, high) = span_of(&delay, 1.);
        root.child(t(Key::ResonanceSpringDelay)).child(
            Drawing::new((0., frame.values[0].max(1.)), (low.max(0.), high))
                .line(delay, accent)
                .draw(96.),
        )
    } else {
        root.child(t(Key::ResonanceStringLevels))
            .child(levels.draw(96.))
    }
}

fn surface(
    orbit: (f32, f32),
    aspect: f32,
    columns: usize,
    values: &[f32],
    marks: Option<&[f32; 8]>,
) -> Drawing {
    let rows = values.len() / columns;
    let (scale, project) = super::vibration_orbit::projection(orbit, aspect);
    let mut plot = Drawing::square(-scale, scale);
    let accent: Hsla = rgb(palette().accent).into();
    if rows >= 2 {
        let at = |i: usize, j: usize| {
            project(
                i as f32 / (columns - 1) as f32,
                j as f32 / (rows - 1) as f32,
                values[j * columns + i],
            )
        };
        for j in 0..rows {
            let row = |j| (0..columns).map(move |i| at(i, j));
            if j > 0 {
                plot = plot.between(row(j - 1), row(j), accent.opacity(0.18));
            }
            plot = plot.thin_line(row(j), accent.opacity(0.85));
        }
        for i in 0..columns {
            plot = plot.thin_line((0..rows).map(|j| at(i, j)), accent.opacity(0.45));
        }
    }
    if let Some(v) = marks {
        for i in [2, 4, 6] {
            plot = plot.spot(project(v[i], v[i + 1], 0.), rgb(palette().warning).into());
        }
    }
    plot
}
