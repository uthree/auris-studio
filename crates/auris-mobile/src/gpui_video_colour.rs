use super::{Color, Context, Div, Key, PianoRoll, VideoColourSlot, button, choices, step_row};
use crate::gpui::{ElementId, Stateful, div, prelude::*, px, rgb};
use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;

#[derive(Clone, Copy)]
pub(super) struct ColourPicker {
    slot: VideoColourSlot,
    hue: f32,
    saturation: f32,
    brightness: f32,
}

impl ColourPicker {
    pub(super) fn shown(self, style: &super::NoteRollStyle) -> bool {
        self.slot.shown(style)
    }

    fn new(slot: VideoColourSlot, color: Color) -> Self {
        let (r, g, b) = color.rgb();
        let (r, g, b) = (f32::from(r), f32::from(g), f32::from(b));
        let high = r.max(g).max(b);
        let span = high - r.min(g).min(b);
        let hue = if span == 0.0 {
            0.0
        } else if high == r {
            (g - b) / span
        } else if high == g {
            (b - r) / span + 2.0
        } else {
            (r - g) / span + 4.0
        };
        Self {
            slot,
            hue: hue.rem_euclid(6.0) * 60.0,
            saturation: if high > 0.0 { span / high } else { 0.0 },
            brightness: high / 255.0,
        }
    }

    fn color(self) -> Color {
        let hue = self.hue / 60.0;
        let chroma = self.saturation * self.brightness;
        let middle = chroma * (1.0 - (hue.rem_euclid(2.0) - 1.0).abs());
        let minimum = self.brightness - chroma;
        let (r, g, b) = match hue as u32 {
            0 => (chroma, middle, 0.0),
            1 => (middle, chroma, 0.0),
            2 => (0.0, chroma, middle),
            3 => (0.0, middle, chroma),
            4 => (middle, 0.0, chroma),
            _ => (chroma, 0.0, middle),
        };
        let byte = |component: f32| ((component + minimum) * 255.0).round() as u32;
        Color((byte(r) << 16) | (byte(g) << 8) | byte(b))
    }
}

impl PianoRoll {
    fn set_video_colour(&mut self, slot: VideoColourSlot, color: Color, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.video_export.dialog else {
            return;
        };
        dialog.error = None;
        if dialog.picker.is_some_and(|picker| picker.slot == slot) {
            dialog.picker = Some(ColourPicker::new(slot, color));
        }
        slot.set(&mut self.video_export.style, color);
        self.video_export.redraw();
        cx.notify();
    }

    pub(super) fn video_swatch(
        &self,
        slot: VideoColourSlot,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let dialog = self.video_export.dialog.as_ref()?;
        let color = slot.get(&self.video_export.style)?;
        let open = dialog.picker.is_some_and(|picker| picker.slot == slot);
        Some(
            swatch(
                ElementId::Name(format!("video-swatch-{}", slot.id()).into()),
                color,
                open,
            )
            .on_click(cx.listener(move |view, _, _, cx| view.toggle_colour(slot, cx))),
        )
    }

    pub(super) fn toggle_colour(&mut self, slot: VideoColourSlot, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.video_export.dialog {
            dialog.picker = if dialog.picker.is_some_and(|picker| picker.slot == slot) {
                None
            } else {
                slot.get(&self.video_export.style)
                    .map(|color| ColourPicker::new(slot, color))
            };
            dialog.error = None;
        }
        cx.notify();
    }

    pub(super) fn video_presets(
        &self,
        id: &'static str,
        slot: VideoColourSlot,
        colors: &[Color],
        cx: &Context<Self>,
    ) -> Div {
        let selected = slot.get(&self.video_export.style);
        choices().children(colors.iter().copied().enumerate().map(|(i, color)| {
            swatch((id, i).into(), color, selected == Some(color))
                .on_click(cx.listener(move |view, _, _, cx| view.set_video_colour(slot, color, cx)))
        }))
    }

    pub(super) fn render_colour_picker(
        &self,
        slot: VideoColourSlot,
        presets: &[Color],
        cx: &Context<Self>,
    ) -> Option<Div> {
        let picker = self.video_export.dialog.as_ref()?.picker?;
        if picker.slot != slot || !slot.shown(&self.video_export.style) {
            return None;
        }
        let color = slot.get(&self.video_export.style)?;
        let code = format!("#{:06X}", color.0 & 0x00ff_ffff);
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .p(px(8.))
                .rounded_md()
                .border_1()
                .border_color(rgb(palette().raised))
                .child(button("video-colour-code", code).on_click(
                    cx.listener(move |view, _, _, cx| view.edit_video_colour_code(slot, cx)),
                ))
                .child(step_row(
                    "video-picker-hue",
                    Key::VideoHue,
                    format!("{:.0}°", picker.hue),
                    |view, direction, cx| {
                        view.step_video_colour(
                            |picker| picker.hue = (picker.hue + 5.0 * direction).rem_euclid(360.0),
                            cx,
                        )
                    },
                    cx,
                ))
                .child(step_row(
                    "video-picker-saturation",
                    Key::VideoSaturation,
                    format!("{:.0}%", picker.saturation * 100.0),
                    |view, direction, cx| {
                        view.step_video_colour(
                            |picker| {
                                picker.saturation =
                                    (picker.saturation + 0.05 * direction).clamp(0.0, 1.0)
                            },
                            cx,
                        )
                    },
                    cx,
                ))
                .child(step_row(
                    "video-picker-brightness",
                    Key::VideoBrightness,
                    format!("{:.0}%", picker.brightness * 100.0),
                    |view, direction, cx| {
                        view.step_video_colour(
                            |picker| {
                                picker.brightness =
                                    (picker.brightness + 0.05 * direction).clamp(0.0, 1.0)
                            },
                            cx,
                        )
                    },
                    cx,
                ))
                .when(!presets.is_empty(), |panel| {
                    panel.child(self.video_presets("video-colour-preset", slot, presets, cx))
                }),
        )
    }

    fn step_video_colour(
        &mut self,
        change: impl FnOnce(&mut ColourPicker),
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.video_export.dialog else {
            return;
        };
        let Some(picker) = &mut dialog.picker else {
            return;
        };
        change(picker);
        picker
            .slot
            .set(&mut self.video_export.style, picker.color());
        dialog.error = None;
        self.video_export.redraw();
        cx.notify();
    }

    fn edit_video_colour_code(&mut self, slot: VideoColourSlot, cx: &mut Context<Self>) {
        let Some(color) = slot.get(&self.video_export.style) else {
            return;
        };
        let initial = format!("#{:06X}", color.0 & 0x00ff_ffff);
        self.request_text(
            Key::VideoCustomColour.get(ui_language()),
            &initial,
            move |view, value, cx| {
                let Some(dialog) = &mut view.video_export.dialog else {
                    return;
                };
                if !dialog.picker.is_some_and(|picker| picker.slot == slot) {
                    return;
                }
                let value = value.trim();
                let digits = value.strip_prefix('#').unwrap_or(value);
                if let Ok(rgb) = u32::from_str_radix(digits, 16)
                    && digits.len() == 6
                    && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
                {
                    view.set_video_colour(slot, Color(rgb), cx);
                } else {
                    dialog.error = Some(Key::ThemeAccentInvalid.get(ui_language()).to_owned());
                    cx.notify();
                }
            },
            cx,
        );
    }
}

fn swatch(id: ElementId, color: Color, selected: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .w(px(42.))
        .h(px(42.))
        .p(px(4.))
        .rounded_md()
        .border_2()
        .border_color(rgb(if selected {
            palette().text
        } else {
            palette().raised
        }))
        .child(div().size_full().rounded_sm().bg(rgb(color.0)))
}
