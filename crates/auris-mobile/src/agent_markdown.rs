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

#[derive(Default)]
struct Answer {
    text: String,
    runs: Vec<(Range<usize>, Style)>,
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

fn parse(source: &str) -> Answer {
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
                style.code = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                style.code = false;
                out.line();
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
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                style.link = true;
                links.push((out.text.len(), dest_url));
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some((start, url)) = links.pop()
                    && !url.is_empty()
                    && &out.text[start..] != url.as_ref()
                {
                    out.push(&format!(" ({url})"), style);
                }
                style.link = !links.is_empty();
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

#[cfg(target_os = "android")]
pub(crate) fn render(source: &str) -> crate::gpui::StyledText {
    use crate::gpui::{
        FontStyle, FontWeight, HighlightStyle, StrikethroughStyle, StyledText, px, rgb,
    };
    let Answer { text, runs } = parse(source);
    StyledText::new(text).with_highlights(runs.into_iter().map(|(range, s)| {
        (
            range,
            HighlightStyle {
                font_weight: (s.bold > 0 || s.heading).then_some(FontWeight::BOLD),
                font_style: (s.italic > 0).then_some(FontStyle::Italic),
                strikethrough: (s.strike > 0).then_some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                }),
                background_color: s.code.then(|| rgb(0x151b25).into()),
                color: (s.link || s.heading || s.code).then(|| rgb(0x97e2de).into()),
                ..Default::default()
            },
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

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
            "3. Chord (https://example.org)\n4. 次\n**raw**"
        );
        assert!(answer.runs.last().unwrap().1.code);
    }
}
