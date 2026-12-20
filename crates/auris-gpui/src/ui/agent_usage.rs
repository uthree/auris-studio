//! Context usage indicators for both chat panels.
#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{prelude::*, *};

pub(crate) fn ratio(input: u64, window: Option<u64>) -> Option<f32> {
    window
        .filter(|n| *n > 0)
        .map(|n| (input as f32 / n as f32).min(1.0))
}

pub(crate) fn counters(input: u64, output: u64) -> String {
    format!("↑ {input} ↓ {output}")
}

pub(crate) fn meter(ratio: f32, background: Hsla, fill: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .w_full()
        .min_w_0()
        .child(
            div()
                .id("agent-gauge-meter")
                .debug_selector(|| "agent-gauge-meter".to_string())
                .flex_1()
                .min_w_0()
                .h(px(5.0))
                .rounded_full()
                .bg(background)
                .child(div().w(relative(ratio)).h_full().rounded_full().bg(fill)),
        )
        .child(format!("{:>3.0}%", ratio * 100.0))
}
