//! Parse the entire model reply, allowing one optional Markdown JSON fence.

pub(crate) fn body(text: &str) -> &str {
    let text = text.trim().trim_start_matches('\u{feff}').trim_start();
    let Some(inner) = text
        .strip_prefix("```")
        .and_then(|body| body.strip_suffix("```"))
    else {
        return text;
    };
    let inner = inner.trim();
    if let Some((tag, rest)) = inner.split_at_checked(4)
        && tag.eq_ignore_ascii_case("json")
    {
        return rest.trim_start();
    }
    inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_reply_accepts_only_a_single_complete_document() {
        for reply in [
            "{}",
            "\u{feff} {}",
            "```json{}```",
            "``` JSON \r\n{}\r\n```",
            "```\n{}\n```",
        ] {
            assert_eq!(body(reply), "{}");
        }
        for reply in [
            "preface {}",
            "```js\n{}```",
            "```json\n{}",
            "```{}``` after",
            "```{}```\n```{}```",
            "{} {}",
            "```abc\u{3042}```",
        ] {
            assert!(serde_json::from_str::<serde_json::Value>(body(reply)).is_err());
        }
    }
}
