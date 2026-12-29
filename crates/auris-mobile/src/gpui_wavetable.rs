//! Touch controls for the shared Prism wavetable editor.
use super::*;
use crate::gpui_roll::prism_wave::Preview;
use auris_session::{
    SYNTH_OSC_COUNT,
    prism::{CustomWaveTableData, FRAMES},
};

pub(super) fn panel(
    editor: &Editor,
    parameters: &[(ParamDescriptor, f32)],
    osc: usize,
    frame: usize,
    cx: &Context<PianoRoll>,
) -> Div {
    let track = editor.track();
    let revision = editor.session().revision();
    let key = format!("osc{}_table", osc + 1);
    let factory = parameters
        .iter()
        .find(|(p, _)| p.key == key)
        .map_or(0, |(_, v)| v.round() as usize);
    let patch = editor.session().prism_patch(track);
    let custom = patch.custom_tables[osc].as_ref();
    let wave = Preview::new(factory, frame, custom);
    let amplitudes = wave.amplitudes;
    let lang = ui_language();
    let stroke: crate::gpui::Hsla = rgb(palette().accent).into();
    let fill = crate::gpui::Hsla { a: 0.16, ..stroke };
    let row = || {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(5.))
            .flex_none()
    };
    let controls = row();
    #[cfg(target_os = "android")]
    let controls = controls.child(
        button("prism-wt-import", Key::PrismImportWav.get(lang))
            .min_h(px(44.))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.report_project_operation(cx, |v, cx| {
                    v.start_wave_import(track, revision, osc, cx)
                });
            })),
    );
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(7.))
        .child(row().children((0..SYNTH_OSC_COUNT).map(|i| {
            button(
                ("prism-wt-osc", i),
                format!("{} {}", Key::PrismOscillator.get(lang), i + 1),
            )
            .min_h(px(44.))
            .when(i == osc, |b| b.bg(rgb(palette().selected)))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.prism_osc = i;
                cx.notify();
            }))
        })))
        .child(custom.map_or_else(
            || Key::PrismFactoryActive.get(lang).to_owned(),
            |c| format!("{}: {}", Key::PrismCustomActive.get(lang), c.name),
        ))
        .child(
            controls
                .when(custom.is_none(), |row| {
                    row.child(
                        button("prism-wt-from-factory", Key::PrismEditFromFactory.get(lang))
                            .min_h(px(44.))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.edit(
                                    |e| {
                                        e.prism_session(track, revision)?.replace_prism_wavetable(
                                            track,
                                            osc,
                                            Some(CustomWaveTableData::from_factory(factory)),
                                        )?;
                                        Ok(())
                                    },
                                    cx,
                                );
                            })),
                    )
                })
                .when(custom.is_some(), |d| {
                    d.child(
                        button("prism-wt-clear", Key::PrismClearCustom.get(lang))
                            .min_h(px(44.))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.edit(
                                    |e| {
                                        e.prism_session(track, revision)?
                                            .clear_prism_wavetable(track, osc)?;
                                        Ok(())
                                    },
                                    cx,
                                );
                            })),
                    )
                }),
        )
        .child(super::history_controls(cx))
        .child(Key::PrismFrame.get(lang))
        .child(row().children((0..FRAMES).map(|f| {
            button(("prism-wt-frame", f), (f + 1).to_string())
                .min_h(px(44.))
                .min_w(px(44.))
                .when(frame == f, |b| b.bg(rgb(palette().selected)))
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.prism_frame = f;
                    cx.notify();
                }))
        })))
        .child(
            div()
                .w_full()
                .h(px(105.))
                .flex_none()
                .bg(rgb(palette().surface))
                .rounded_md()
                .child(wave.canvas(stroke, fill)),
        )
        .child(Key::PrismHarmonicsTitle.get(lang))
        .child(
            row().children(amplitudes.into_iter().enumerate().map(|(h, amp)| {
                div()
                    .id(("prism-wt-harm", h))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .w(px(44.))
                    .h(px(94.))
                    .gap(px(3.))
                    .child(
                        div()
                            .w_full()
                            .flex_1()
                            .flex()
                            .items_end()
                            .bg(rgb(palette().raised))
                            .rounded_sm()
                            .child(
                                div()
                                    .w_full()
                                    .h(relative(amp.max(0.04)))
                                    .rounded_sm()
                                    .bg(rgb(if amp > 0.01 {
                                        palette().accent
                                    } else {
                                        palette().border
                                    })),
                            ),
                    )
                    .child((h + 1).to_string())
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.edit(
                            |e| {
                                e.prism_session(track, revision)?
                                    .step_prism_harmonic(track, osc, factory, frame, h)?;
                                Ok(())
                            },
                            cx,
                        );
                    }))
            })),
        )
}
