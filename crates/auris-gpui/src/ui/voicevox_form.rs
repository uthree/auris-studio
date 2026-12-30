//! Shared VOICEVOX form fields and conversion from unfinished text to a connection.
use auris_i18n::{Key, Language, messages};
use auris_session::{VoicevoxCatalog, VoicevoxSetup, VoicevoxStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Name,
    Url,
    Style,
    Query,
    Decode,
    SampleRate,
    FrameRate,
}

impl Field {
    pub(crate) const ADVANCED: [Self; 5] = [
        Self::Style,
        Self::Query,
        Self::Decode,
        Self::SampleRate,
        Self::FrameRate,
    ];
    pub(crate) fn label(self) -> Key {
        match self {
            Self::Name => Key::VoiceSetupName,
            Self::Url => Key::VoiceSetupUrl,
            Self::Style => Key::VoiceSetupStyleName,
            Self::Query => Key::VoiceSetupQueryStyle,
            Self::Decode => Key::VoiceSetupDecodeStyle,
            Self::SampleRate => Key::VoiceSetupSampleRate,
            Self::FrameRate => Key::VoiceSetupFrameRate,
        }
    }
}

pub(crate) fn parse<'a>(
    language: Language,
    read: impl Fn(Field) -> &'a str,
) -> Result<VoicevoxSetup, String> {
    let invalid =
        |field: Field| messages::voice_setup_invalid_field(language, field.label().get(language));
    let number = |field| {
        read(field)
            .trim()
            .parse::<u32>()
            .map_err(|_| invalid(field))
    };
    Ok(VoicevoxSetup {
        name: read(Field::Name).trim().into(),
        url: read(Field::Url).trim().into(),
        style_name: read(Field::Style).trim().into(),
        query_style_id: number(Field::Query)?,
        decode_style_id: number(Field::Decode)?,
        sample_rate: number(Field::SampleRate)?,
        frame_rate: read(Field::FrameRate)
            .trim()
            .parse()
            .map_err(|_| invalid(Field::FrameRate))?,
    })
}

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{div, prelude::*, px};

/// Resolve a typed ID only within the current role's catalog.
pub(crate) fn selected_style<'a>(
    styles: &'a [VoicevoxStyle],
    input: &str,
) -> Option<&'a VoicevoxStyle> {
    let id = input.trim().parse::<u32>().ok()?;
    styles.iter().find(|style| style.id == id)
}

/// Keep a sole teacher under Advanced unless a saved ID needs repair.
pub(crate) fn query_in_basic(styles: &[VoicevoxStyle], input: &str) -> bool {
    !styles.is_empty() && (styles.len() > 1 || selected_style(styles, input).is_none())
}

/// A settings page can own scrolling so accessibility can reach every row.
/// Other hosts supply a height for an independently scrolling list.
pub(crate) fn style_list<E: IntoElement>(
    id: &'static str,
    styles: &[VoicevoxStyle],
    input: &str,
    height: Option<f32>,
    row: impl Fn(usize, &VoicevoxStyle, bool) -> E,
) -> gpui::Stateful<gpui::Div> {
    let selected = selected_style(styles, input).map(|style| style.id);
    let list = div().id(id);
    match height {
        Some(height) => list.max_h(px(height)).overflow_y_scroll(),
        None => list.flex_shrink_0(),
    }
    .flex()
    .flex_col()
    .children(
        styles
            .iter()
            .enumerate()
            .map(|(i, style)| row(i, style, selected == Some(style.id))),
    )
}

/// Keep a custom connection name when changing the singing style.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn suggested_name(
    name: &str,
    catalog: Option<&VoicevoxCatalog>,
    previous_id: &str,
    selected: &VoicevoxStyle,
) -> Option<String> {
    let previous = catalog.and_then(|c| selected_style(&c.decode, previous_id));
    (name == VoicevoxSetup::default().name || previous.is_some_and(|s| s.singer == name))
        .then(|| selected.singer.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn teacher_visibility_depends_on_choice_and_saved_id() {
        let teacher = VoicevoxStyle {
            id: 6000,
            singer: "Teacher".into(),
            name: "Normal".into(),
        };
        assert!(!query_in_basic(&[], "6000"));
        let single = std::slice::from_ref(&teacher);
        assert!(!query_in_basic(single, " 6000 "));
        assert!(query_in_basic(single, "7000"));
        assert!(query_in_basic(single, ""));
        assert!(query_in_basic(
            &[
                teacher.clone(),
                VoicevoxStyle {
                    id: 7000,
                    ..teacher
                }
            ],
            "6000"
        ));
    }

    #[test]
    fn selection_matches_trimmed_ids_in_the_active_role_only() {
        let styles = [VoicevoxStyle {
            id: 3000,
            singer: "Lead".into(),
            name: "Soft".into(),
        }];
        assert_eq!(selected_style(&styles, " 3000 "), Some(&styles[0]));
        for input in ["", "30", "3000x", "6000"] {
            assert!(selected_style(&styles, input).is_none());
        }
    }

    #[test]
    fn manual_connection_round_trips_offline_and_rejects_partial_ids() {
        let input = |f| match f {
            Field::Name => " Custom ",
            Field::Url => "http://127.0.0.1:1",
            Field::Style => "Lead / soft",
            Field::Query => " 72 ",
            Field::Decode => "82",
            Field::SampleRate => "24000",
            Field::FrameRate => "93.75",
        };
        let lang = Language::Japanese;
        for bad in [
            Field::Query,
            Field::Decode,
            Field::SampleRate,
            Field::FrameRate,
        ] {
            let error = parse(lang, |f| if f == bad { "-" } else { input(f) }).unwrap_err();
            assert!(error.contains(bad.label().get(lang)));
        }
        let setup = parse(lang, input).unwrap();
        let shelf = tempfile::tempdir().unwrap();
        let file = auris_session::write_voicevox_connection_in(&setup, shelf.path()).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(saved["styles"][0]["query_style_id"], 72);
        assert_eq!(saved["styles"][0]["decode_style_id"], 82);
        assert_eq!(saved["styles"][0]["name"], "Lead / soft");
        assert_eq!(setup.name, "Custom");
    }
}
