/// A frequency as it is said: "440 Hz", "1.25 kHz". What is not one is a dash.
pub(crate) fn hertz_text(hz: f32) -> String {
    if !hz.is_finite() {
        return "–".into();
    }
    // Rounded first, so that nothing just short of a thousand is written "1000 Hz".
    let whole = hz.round();
    if whole >= 1_000.0 {
        let text = format!("{:.2}", hz / 1_000.0);
        let text = text.trim_end_matches('0').trim_end_matches('.');
        format!("{text} kHz")
    } else if hz >= 100.0 {
        format!("{whole:.0} Hz")
    } else {
        let text = format!("{hz:.1}");
        format!("{} Hz", text.trim_end_matches(".0"))
    }
}
