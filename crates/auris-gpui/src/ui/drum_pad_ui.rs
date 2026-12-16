//! Drum pad ordering, labels and level and pitch controls.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::Key;
use auris_session::{DrumPad, DrumPadEdit, PAD_MAX_GAIN_DB, PAD_MIN_GAIN_DB, PAD_TUNE_RANGE};
use gpui::{Div, div, prelude::*, px};

/// The choke groups the window offers; the agent reaches all sixteen.
pub(super) const OFFERED_CHOKE_GROUPS: u8 = 8;

/// The keys the window lists, in order: every lane's, then any pad's that no lane names.
pub(super) fn pad_keys(lanes: &[u8], pads: &[DrumPad]) -> Vec<u8> {
    let mut keys: Vec<u8> = lanes.to_vec();
    for pad in pads {
        if !keys.contains(&pad.note) {
            keys.push(pad.note);
        }
    }
    keys
}

/// A pad's level moved by `delta` decibels, kept inside the range a pad takes.
pub(super) fn nudged_gain(gain: f32, delta: f32) -> f32 {
    (gain + delta).clamp(PAD_MIN_GAIN_DB, PAD_MAX_GAIN_DB)
}

/// A pad's tuning moved by `delta` semitones, kept inside the range a pad takes.
pub(super) fn nudged_tune(tune: f32, delta: f32) -> f32 {
    (tune + delta).clamp(-PAD_TUNE_RANGE, PAD_TUNE_RANGE)
}

/// A level as the row prints it.
pub(super) fn gain_label(gain: f32) -> String {
    match gain.abs() < 0.05 {
        true => "0 dB".into(),
        false => format!("{gain:+.0} dB"),
    }
}

/// A tuning as the row prints it: semitones, and cents when there are any.
pub(super) fn tune_label(tune: f32) -> String {
    let cents = (tune * 100.0).round() as i32;
    match (cents % 100, cents / 100) {
        (0, 0) => "±0".into(),
        (0, semitones) => format!("{semitones:+}"),
        _ => format!("{:+.2}", tune),
    }
}

/// What the files on a pad are called, as one line.
pub(super) fn names_label(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [first, rest @ ..] => format!("{first} +{}", rest.len()),
    }
}

pub(super) fn steps<B: IntoElement>(
    pad: &DrumPad,
    level: bool,
    mut button: impl FnMut(&'static str, bool, Key, DrumPadEdit) -> B,
) -> Div {
    let (down, up, label, width, key) = if level {
        (
            "pw-pad-gain-down",
            "pw-pad-gain-up",
            gain_label(pad.gain_db),
            48.,
            Key::DrumPadLevel,
        )
    } else {
        (
            "pw-pad-tune-down",
            "pw-pad-tune-up",
            tune_label(pad.tune),
            40.,
            Key::DrumPadTune,
        )
    };
    let edit = |delta| {
        if level {
            DrumPadEdit {
                gain_db: Some(nudged_gain(pad.gain_db, delta)),
                ..Default::default()
            }
        } else {
            DrumPadEdit {
                tune: Some(nudged_tune(pad.tune, delta)),
                ..Default::default()
            }
        }
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .child(button(down, false, key, edit(-1.)))
        .child(div().w(px(width)).text_xs().text_center().child(label))
        .child(button(up, true, key, edit(1.)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(note: u8) -> DrumPad {
        DrumPad {
            note,
            names: vec!["Hit".into()],
            loaded: true,
            gain_db: 0.0,
            tune: 0.0,
            one_shot: true,
            choke: None,
        }
    }

    #[test]
    fn the_rows_follow_the_lanes_and_keep_a_pad_no_lane_names() {
        assert_eq!(pad_keys(&[38, 36], &[pad(36), pad(50)]), vec![38, 36, 50]);
        assert_eq!(pad_keys(&[], &[]), Vec::<u8>::new());
    }

    #[test]
    fn a_step_stops_at_the_range_the_session_accepts() {
        assert_eq!(nudged_gain(PAD_MAX_GAIN_DB, 1.0), PAD_MAX_GAIN_DB);
        assert_eq!(nudged_gain(PAD_MIN_GAIN_DB, -1.0), PAD_MIN_GAIN_DB);
        assert_eq!(nudged_gain(-3.0, 1.0), -2.0);
        assert_eq!(nudged_tune(PAD_TUNE_RANGE, 1.0), PAD_TUNE_RANGE);
        assert_eq!(nudged_tune(0.0, -1.0), -1.0);
    }

    #[test]
    fn levels_and_tunings_print_the_way_a_player_reads_them() {
        assert_eq!(gain_label(0.0), "0 dB");
        assert_eq!(gain_label(-6.0), "-6 dB");
        assert_eq!(gain_label(3.0), "+3 dB");
        assert_eq!(tune_label(0.0), "±0");
        assert_eq!(tune_label(-2.0), "-2");
        assert_eq!(tune_label(0.25), "+0.25");
        assert_eq!(names_label(&["A".into(), "B".into()]), "A +1");
    }
}
