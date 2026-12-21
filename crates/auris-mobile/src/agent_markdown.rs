//! Lay out Atelier's CommonMark dialect as non-overlapping mobile GPUI text runs.
//! Keep the original string for clipboard actions and never fetch embedded resources.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
struct Style {
    bold: usize,
    italic: usize,
    strike: usize,
    code: bool,
    heading: bool,
    link: bool,
}

#[derive(Debug, PartialEq)]
enum Action {
    Copy(String),
    Open(String),
}

fn web_url(raw: &str) -> Option<String> {
    let url = url::Url::parse(raw).ok()?;
    (matches!(url.scheme(), "https" | "http")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}

#[derive(Default)]
struct Answer {
    text: String,
    runs: Vec<(Range<usize>, Style)>,
    actions: Vec<(Range<usize>, Action)>,
}

impl Answer {
    fn push(&mut self, text: &str, style: Style) {
        let start = self.text.len();
        self.text.push_str(text);
        if !text.is_empty() && style != Style::default() {
            self.runs.push((start..self.text.len(), style));
        }
    }

    fn line(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }
}

fn parse(source: &str, copy_label: &str) -> Answer {
    let mut code_start = 0;
    let mut out = Answer::default();
    let mut style = Style::default();
    let mut lists = Vec::new();
    let mut links = Vec::new();
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(Tag::Strong) => style.bold += 1,
            Event::End(TagEnd::Strong) => style.bold -= 1,
            Event::Start(Tag::Emphasis) => style.italic += 1,
            Event::End(TagEnd::Emphasis) => style.italic -= 1,
            Event::Start(Tag::Strikethrough) => style.strike += 1,
            Event::End(TagEnd::Strikethrough) => style.strike -= 1,
            Event::Start(Tag::Heading { .. } | Tag::TableHead) => {
                out.line();
                style.heading = true;
            }
            Event::End(TagEnd::Heading(_) | TagEnd::TableHead) => {
                style.heading = false;
                out.line();
            }
            Event::Start(Tag::CodeBlock(_)) => {
                out.line();
                code_start = out.text.len();
                style.code = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                style.code = false;
                let body = out.text[code_start..].trim_end_matches('\n').to_owned();
                out.line();
                if !body.is_empty() && !copy_label.is_empty() {
                    let start = out.text.len();
                    out.push(
                        copy_label,
                        Style {
                            link: true,
                            bold: 1,
                            ..Style::default()
                        },
                    );
                    out.actions
                        .push((start..out.text.len(), Action::Copy(body)));
                    out.line();
                }
            }
            Event::Start(Tag::List(start)) => lists.push(start),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                out.line();
            }
            Event::Start(Tag::Item) => {
                out.line();
                out.text
                    .push_str(&"  ".repeat(lists.len().saturating_sub(1).min(8)));
                if let Some(Some(n)) = lists.last_mut() {
                    out.text.push_str(&format!("{n}. "));
                    *n = n.saturating_add(1);
                } else {
                    out.text.push_str("• ");
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                out.line();
                out.text.push_str("│ ");
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                style.link = true;
                links.push((out.text.len(), dest_url, true));
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                links.push((out.text.len(), dest_url, false));
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some((start, url, is_link)) = links.pop() {
                    if !url.is_empty() && &out.text[start..] != url.as_ref() {
                        out.push(&format!(" ({url})"), style);
                    }
                    if is_link && let Some(destination) = web_url(&url) {
                        out.actions
                            .push((start..out.text.len(), Action::Open(destination)));
                    }
                }
                style.link = links.iter().any(|(_, _, is_link)| *is_link);
            }
            Event::Start(Tag::TableCell) if !out.text.is_empty() && !out.text.ends_with('\n') => {
                out.text.push_str("  │  ")
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::TableRow) => out.line(),
            Event::HardBreak | Event::SoftBreak => out.text.push('\n'),
            Event::TaskListMarker(done) => out.text.push_str(if done { "☑ " } else { "☐ " }),
            Event::Rule => {
                out.line();
                out.text.push_str("────────\n");
            }
            Event::Code(code) => out.push(
                &code,
                Style {
                    code: true,
                    ..style
                },
            ),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                out.push(&text, style)
            }
            Event::Start(Tag::FootnoteDefinition(label)) => {
                out.line();
                out.push(&format!("[{label}] "), style);
            }
            Event::FootnoteReference(label) => out.push(&format!("[{label}]"), style),
            _ => {}
        }
    }
    if out.text.ends_with('\n') && out.runs.last().is_none_or(|(r, _)| r.end < out.text.len()) {
        out.text.pop();
    }
    out
}

/// Match the visible answer without adding interactive controls to selected text.
pub(crate) fn plain(source: &str) -> String {
    parse(source, "").text
}

#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
pub(crate) fn render(source: &str) -> crate::gpui::InteractiveText {
    use crate::gpui::InteractiveText;
    use auris_i18n::Key;
    let language = crate::gpui_roll::ui_language();
    use crate::gpui::{
        FontStyle, FontWeight, HighlightStyle, StrikethroughStyle, StyledText, px, rgb,
    };
    let Answer {
        text,
        runs,
        actions,
    } = parse(source, Key::AgentCopyCode.get(language));
    let styled = StyledText::new(text).with_highlights(runs.into_iter().map(|(range, s)| {
        (
            range,
            HighlightStyle {
                font_weight: (s.bold > 0 || s.heading).then_some(FontWeight::BOLD),
                font_style: (s.italic > 0).then_some(FontStyle::Italic),
                strikethrough: (s.strike > 0).then_some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                }),
                background_color: s
                    .code
                    .then(|| rgb(crate::gpui_roll::palette().background).into()),
                color: (s.link || s.heading || s.code)
                    .then(|| rgb(crate::gpui_roll::palette().accent_text).into()),
                ..Default::default()
            },
        )
    }));
    let (ranges, actions): (Vec<_>, Vec<_>) = actions.into_iter().unzip();
    InteractiveText::new("markdown-body", styled).on_click(ranges, move |index, _, _| {
        let Some(action) = actions.get(index) else {
            return;
        };
        match action {
            Action::Copy(code) => crate::gpui_android::markdown_action(code, false),
            Action::Open(destination) => crate::gpui_android::markdown_action(destination, true),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Answer {
        super::parse(source, "Copy code")
    }

    #[test]
    fn selection_excludes_controls_but_keeps_code_and_literal_stars() {
        assert_eq!(plain("**音**\n\n```txt\n**C**\n```\n次"), "音\n**C**\n次");
    }

    #[test]
    fn only_explicit_web_links_trigger_navigation() {
        let answer = parse(
            "[曲](https://example.org/a) ![image](https://example.org/img) [local](file:///a) [bad](javascript:alert) [user](https://name@example.org/)",
        );
        assert_eq!(answer.actions.len(), 1);
        let (range, action) = &answer.actions[0];
        assert_eq!(&answer.text[range.clone()], "曲 (https://example.org/a)");
        assert_eq!(action, &Action::Open("https://example.org/a".into()));
    }

    #[test]
    fn code_actions_copy_only_their_own_block() {
        let answer = parse("前文\n\n```rs\n  let a = 1;\n```\n\n`inline`\n\n~~~\n日本語");
        assert_eq!(answer.actions.len(), 2);
        for ((range, action), body) in answer.actions.iter().zip(["  let a = 1;", "日本語"]) {
            assert_eq!(&answer.text[range.clone()], "Copy code");
            assert_eq!(action, &Action::Copy(body.into()));
        }
    }

    #[test]
    fn japanese_nested_runs_are_disjoint_and_use_byte_offsets() {
        let answer = parse("# 和音\n\n**C *から* G** と `Am`");
        assert_eq!(answer.text, "和音\nC から G と Am");
        let mut end = 0;
        for (range, _) in &answer.runs {
            assert!(range.start >= end && answer.text.get(range.clone()).is_some());
            end = range.end;
        }
        assert!(
            answer
                .runs
                .iter()
                .any(|(r, s)| s.bold > 0 && s.italic > 0 && &answer.text[r.clone()] == "から")
        );
    }

    #[test]
    fn tables_and_tasks_keep_their_context_and_link_targets_are_visible() {
        let answer =
            parse("|Part|Key|\n|---|---|\n|A|C|\n\n- [x] [AC](C)\n- [ ] <https://example.org>");
        assert_eq!(
            answer.text,
            "Part  │  Key\nA  │  C\n• ☑ AC (C)\n• ☐ https://example.org"
        );
    }

    #[test]
    fn list_links_and_streaming_code_preserve_content() {
        let answer = parse("3. [Chord](https://example.org)\n4. 次\n\n```txt\n**raw**");
        assert_eq!(
            answer.text,
            "3. Chord (https://example.org)\n4. 次\n**raw**\nCopy code"
        );
        assert!(
            answer
                .runs
                .iter()
                .any(|(r, s)| s.code && &answer.text[r.clone()] == "**raw**")
        );
    }
}
