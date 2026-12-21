//! Condensed values for the live approval card. Never change the approved command.
use auris_i18n::{Key, Language};
use serde_json::Value;

/// Describe the same edit on desktop and mobile without exposing revision tokens.
pub(super) fn details(command: &Value, language: Language) -> Option<String> {
    let t = |key: Key| key.get(language);
    let op = &command["operation"];
    let clip = || command["clip"].as_u64();
    Some(match command["action"].as_str()? {
        "automation" => format!(
            "{} · {} · {}",
            t(Key::HistoryAutomation),
            arrangement(&command["target"])?,
            arrangement(op)?
        ),
        "edit_timeline" => format!("{} · {}", t(Key::MobileTiming), arrangement(op)?),
        "edit_clip" => format!(
            "{} · #{} · {}",
            t(Key::MenuArrangement),
            clip()?,
            arrangement(op)?
        ),
        "edit_clip_curve" => format!(
            "{} · #{} · {} · {}",
            t(Key::MobileLanes),
            clip()?,
            arrangement(&command["curve"])?,
            arrangement(op)?
        ),
        "edit_glissando" => format!(
            "{} · #{} · {}",
            t(Key::MenuGlissando),
            clip()?,
            arrangement(op)?
        ),
        "mixer_graph" => format!("{} · {}", t(Key::Mixer), mixer(op)?),
        "edit_recipe" => {
            let clips = command["clips"]
                .as_array()?
                .iter()
                .map(Value::as_u64)
                .collect::<Option<Vec<_>>>()?;
            let voice = command["drum_voice"]
                .as_str()
                .map_or_else(String::new, |v| format!("{v:?} · "));
            format!(
                "{} · {clips:?} · {voice}{}",
                t(Key::InspectorClip),
                arrangement(op)?
            )
        }
        "accompaniment" => {
            let ids = |field: &str| {
                command[field]
                    .as_array()?
                    .iter()
                    .map(Value::as_u64)
                    .collect::<Option<Vec<_>>>()
            };
            format!(
                "{}\n{} · {:?}\n{} · {:?}\n{}",
                t(Key::MenuAccompany),
                t(Key::AgentProtectedClips),
                ids("protected_clips")?,
                t(Key::AgentForegroundClips),
                ids("foreground_clips")?,
                accompaniment(op)?
            )
        }
        _ => return None,
    })
}

/// Spell out every target, including the middle of a long set of backing parts.
fn accompaniment(operation: &Value) -> Option<String> {
    match operation["kind"].as_str()? {
        "generate" => operation["parts"]
            .as_array()?
            .iter()
            .map(|part| {
                Some(format!(
                    "{} → #{} · {} · bar {} (+{}) · seed {}",
                    part["part"].as_str()?,
                    part["track"].as_u64()?,
                    part["name"].as_str()?,
                    part["start_bar"].as_u64()?,
                    part["bars"].as_u64()?,
                    part["seed"].as_u64()?
                ))
            })
            .collect::<Option<Vec<_>>>()
            .map(|parts| parts.join(" / ")),
        "regenerate" => Some(format!(
            "regenerate {}{}",
            operation["clips"],
            if operation["harmony"].is_null() {
                String::new()
            } else {
                format!(" · harmony {}", operation["harmony"])
            }
        )),
        _ => None,
    }
}

fn mixer(operation: &Value) -> Option<String> {
    let fields = operation.as_object()?;
    let mut parts = vec![operation["action"].as_str()?.to_owned()];
    for (key, value) in fields {
        // An empty output list disconnects a strip. A null sidechain source
        // clears the key input. Neither should disappear as an omitted field.
        if key != "action" && (!value.is_null() || key == "source") {
            parts.push(format!("{key}={value}"));
        }
    }
    Some(parts.join(" · "))
}

/// Keep explicit clears visible, and summarize long point lists without
/// changing the complete arguments available in the details view.
fn arrangement(operation: &Value) -> Option<String> {
    let kind = operation["kind"].as_str()?;
    let mut parts = vec![kind.to_owned()];
    for (key, value) in operation.as_object()? {
        if key == "kind" || (value.is_null() && kind != "set_style") {
            continue;
        }
        if let Some(items) = value.as_array()
            && items.len() > 4
        {
            parts.push(format!(
                "{key}[{}]={} … {}",
                items.len(),
                items.first()?,
                items.last()?
            ));
        } else {
            parts.push(format!("{key}={value}"));
        }
    }
    Some(parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backing_approval_includes_each_target_and_harmony_change() {
        let parts: Vec<_> = (1..=5)
            .map(|track| {
                serde_json::json!({
                    "part":"bass","track":track,"name":"Low","start_bar":2,"bars":4,"seed":37
                })
            })
            .collect();
        let summary = accompaniment(&serde_json::json!({"kind":"generate","parts":parts})).unwrap();
        for track in 1..=5 {
            assert!(summary.contains(&format!("bass → #{track} · Low · bar 2 (+4) · seed 37")));
        }
        let redo =
            serde_json::json!({"kind":"regenerate","clips":[3,5],"harmony":{"key":"C major"}});
        assert_eq!(
            accompaniment(&redo).unwrap(),
            r#"regenerate [3,5] · harmony {"key":"C major"}"#
        );
    }
    use serde_json::json;

    #[test]
    fn edit_cards_keep_targets_and_clears_in_both_languages() {
        for lang in [Language::English, Language::Japanese] {
            let card = |command: Value| details(&command, lang).unwrap();
            let curve = card(
                json!({"action":"edit_clip_curve","clip":37,"curve":{"kind":"controller","cc":64},"operation":{"kind":"replace","points":[]},"expected_revision":"private"}),
            );
            assert!(
                curve.contains("#37")
                    && curve.contains("cc=64")
                    && curve.contains("points=[]")
                    && !curve.contains("private")
            );
            let backing = card(
                json!({"action":"accompaniment","protected_clips":[2,3],"foreground_clips":[3],"operation":{"kind":"regenerate","clips":[9]}}),
            );
            assert!(
                backing.contains(Key::AgentProtectedClips.get(lang)) && backing.contains("[2, 3]")
            );
            assert!(
                backing.contains(Key::AgentForegroundClips.get(lang)) && backing.contains("[3]")
            );
            let recipe = card(
                json!({"action":"edit_recipe","clips":[3,5],"drum_voice":"Kick","operation":{"kind":"regenerate"}}),
            );
            assert!(recipe.contains("[3, 5]") && recipe.contains("Kick"));
        }
    }

    #[test]
    fn arrangement_approval_preserves_clears_and_bounds_long_paths() {
        let style = arrangement(&json!({"kind":"set_style","genre":null,"usage":null})).unwrap();
        assert!(style.contains("genre=null") && style.contains("usage=null"));
        let replace = arrangement(&json!({"kind":"replace","points":[]})).unwrap();
        assert!(replace.contains("points=[]"));
        let path = json!({"kind":"write","path":[1,2,3,4,5],"velocity":null});
        assert_eq!(arrangement(&path).unwrap(), "write · path[5]=1 … 5");
        assert_eq!(path["path"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn destructive_mixer_arguments_are_visible() {
        let clear =
            mixer(&json!({"action":"set_sidechain","effect":"effect:3","source":null})).unwrap();
        assert!(clear.contains("source=null"));
        let disconnect =
            mixer(&json!({"action":"set_outputs","source":"track:1","targets":[]})).unwrap();
        assert!(disconnect.contains("targets=[]"));
        let strip = mixer(&json!({"action":"set_strip","mute":false,"pan":null})).unwrap();
        assert_eq!(strip, "set_strip · mute=false");
    }
}
