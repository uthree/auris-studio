//! Shared, read-only voice terms and credits. Remote text is never interpreted as markup.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::{Key, Language};
use auris_session::VoicevoxStyle;
use gpui::{Context, Div, div, prelude::*, px};
use std::sync::Arc;

/// A notice stays plain text. Only explicit web destinations get separate actions.
/// Never load inline images or resolve relative paths from an imported bank.
pub(crate) struct Notice {
    pub(crate) text: String,
    links: Vec<String>,
}

impl Notice {
    #[cfg(target_os = "android")]
    pub(crate) fn plain(text: String) -> Self {
        Self {
            text,
            links: Vec::new(),
        }
    }

    pub(crate) fn new(text: String) -> Self {
        // Limit UI work for large third-party documents. The entire source remains readable.
        const MAX_LINKS: usize = 12;
        const MAX_URL_BYTES: usize = 2048;
        let mut links = Vec::new();
        for token in
            text.split(|c: char| c.is_whitespace() || "<>\"'「」『』【】（）、。".contains(c))
        {
            if token.starts_with("![") {
                continue;
            }
            let raw = token.trim_start_matches(['(', '[', '`', '*']);
            // Markdown labels and Japanese headings often precede the URL without a space.
            let raw = raw
                .split_once("](")
                .or_else(|| raw.split_once('：'))
                .map_or(raw, |(_, url)| url);
            let raw = raw.trim_end_matches(['.', ',', ';', '!', '`', '*']);
            let raw = if raw.ends_with(')') && raw.matches(')').count() > raw.matches('(').count() {
                &raw[..raw.len() - 1]
            } else {
                raw
            };
            if raw.len() > MAX_URL_BYTES
                || raw.contains('\\')
                || raw.chars().any(char::is_control)
                || !raw
                    .get(..8)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
            {
                continue;
            }
            let authority = raw[8..].split(['/', '?', '#']).next().unwrap_or_default();
            if authority.is_empty() || authority.contains('@') {
                continue;
            }
            let Ok(url) = url::Url::parse(raw) else {
                continue;
            };
            if !url.has_host() || !url.username().is_empty() || url.password().is_some() {
                continue;
            }
            let target = String::from(url);
            if target.len() <= MAX_URL_BYTES && !links.contains(&target) {
                links.push(target);
                if links.len() == MAX_LINKS {
                    break;
                }
            }
        }
        Self { text, links }
    }

    pub(crate) fn actions(&self, lang: Language) -> impl Iterator<Item = impl IntoElement> + '_ {
        self.links.iter().enumerate().map(move |(index, target)| {
            let url = target.clone();
            let link = div().id(("voice-notice-link", index));
            #[cfg(all(test, not(target_os = "android")))]
            let link = link.debug_selector(move || format!("voice-notice-link-{index}"));
            link.cursor_pointer()
                .flex()
                .flex_shrink_0()
                .items_center()
                .min_h(px(if cfg!(target_os = "android") {
                    48.
                } else {
                    28.
                }))
                .child(div().flex_1().min_w_0().truncate().child(format!(
                    "↗ {}  {}",
                    Key::AgentOpenLink.get(lang),
                    target
                )))
                .on_click(move |_, window, cx| confirm_link(&url, lang, window, cx))
        })
    }
}

#[cfg(target_os = "android")]
fn confirm_link(url: &str, _: Language, _: &mut gpui::Window, _: &mut gpui::App) {
    crate::gpui_android::markdown_action(url, true);
}

#[cfg(not(target_os = "android"))]
fn confirm_link(url: &str, lang: Language, window: &mut gpui::Window, cx: &mut gpui::App) {
    let label = Key::AgentOpenLink.get(lang);
    let answer = window.prompt(
        gpui::PromptLevel::Warning,
        label,
        Some(url),
        &[
            gpui::PromptButton::cancel(Key::Cancel.get(lang)),
            gpui::PromptButton::new(label),
        ],
        cx,
    );
    let url = url.to_owned();
    cx.spawn(async move |cx| {
        if matches!(answer.await, Ok(1)) {
            let _ = cx.update(|cx| cx.open_url(&url));
        }
    })
    .detach();
}

#[derive(Default)]
pub(crate) struct Policy {
    request: Option<Arc<VoicevoxStyle>>,
    text: Option<Result<Notice, ()>>,
    source: String,
}

impl Policy {
    pub(crate) fn request<T: 'static>(
        url: String,
        style: VoicevoxStyle,
        current: fn(&mut T) -> Option<&mut Self>,
        view: &mut T,
        cx: &mut Context<T>,
    ) {
        let Some(panel) = current(view) else {
            return;
        };
        let style = Arc::new(style);
        panel.request = Some(style.clone());
        panel.source = url.clone();
        panel.text = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let selected = style.clone();
            let result = cx
                .background_executor()
                .spawn(async move { selected.fetch_policy(&url).map(Notice::new).map_err(|_| ()) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Some(panel) = current(view)
                    && panel
                        .request
                        .as_ref()
                        .is_some_and(|r| Arc::ptr_eq(r, &style))
                {
                    panel.text = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn visible_style(&self, url: &str) -> Option<&VoicevoxStyle> {
        self.request.as_deref().filter(|_| self.source == url)
    }

    pub(crate) fn render(&self, url: &str, lang: Language) -> Option<Div> {
        let style = self.visible_style(url)?;
        let local = url.trim().trim_end_matches('/') == "voicevox://local";
        let text = match &self.text {
            Some(Err(())) if local => Key::VoiceCorePolicyUnavailable.get(lang),
            Some(Ok(notice)) => notice.text.as_str(),
            Some(Err(())) => Key::VoicePolicyUnavailable.get(lang),
            None => Key::VoiceSetupChecking.get(lang),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap_1()
                .text_sm()
                .child(style.label())
                .child(
                    if local {
                        Key::VoiceCorePolicySource
                    } else {
                        Key::VoicePolicySource
                    }
                    .get(lang),
                )
                .child(
                    div()
                        .id(("voice-policy", style.id as usize))
                        .flex()
                        .flex_col()
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .children(
                            self.text
                                .iter()
                                .filter_map(|result| result.as_ref().ok())
                                .flat_map(|notice| notice.actions(lang)),
                        )
                        .child(div().flex_shrink_0().child(text.to_owned())),
                ),
        )
    }
}

/// A folder chosen in the setup UI. An outstanding read belongs to one
/// expansion of this folder, even if the same folder is selected again.
pub(crate) struct BankDocuments {
    folder: std::path::PathBuf,
    request: Option<Arc<()>>,
    notice: Option<Notice>,
}

impl BankDocuments {
    pub(crate) fn new(folder: std::path::PathBuf) -> Self {
        Self {
            folder,
            request: None,
            notice: None,
        }
    }

    #[cfg(not(target_os = "android"))]
    pub(crate) fn matches(&self, path: &std::path::Path) -> bool {
        self.folder == path
    }

    fn complete(&mut self, request: &Arc<()>, notice: Notice) {
        if self
            .request
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, request))
        {
            self.notice = Some(notice);
        }
    }

    pub(crate) fn panel<T: 'static>(
        &self,
        lang: Language,
        current: fn(&mut T) -> Option<&mut Self>,
        cx: &Context<T>,
    ) -> Div {
        let open = self.request.is_some();
        let toggle = div().id("bank-documents");
        #[cfg(all(test, not(target_os = "android")))]
        let toggle = toggle.debug_selector(|| "bank-documents".into());
        let toggle = toggle
            .cursor_pointer()
            .flex()
            .items_center()
            .min_h(px(if cfg!(target_os = "android") {
                48.
            } else {
                28.
            }))
            .child(format!(
                "{} {}",
                if open { "[-]" } else { "[+]" },
                Key::SingerDocuments.get(lang)
            ))
            .on_click(cx.listener(move |view, _, _, cx| {
                let Some(bank) = current(view) else {
                    return;
                };
                bank.notice = None;
                if bank.request.take().is_some() {
                    cx.notify();
                    return;
                }
                let request = Arc::new(());
                bank.request = Some(request.clone());
                let folder = bank.folder.clone();
                cx.notify();
                cx.spawn(async move |view, cx| {
                    let notice = cx
                        .background_executor()
                        .spawn(async move {
                            let docs = auris_session::voice_folder_notices(&folder);
                            let text = if docs.is_empty() {
                                Key::MobileZipMissing.get(lang).to_owned()
                            } else {
                                docs.into_iter()
                                    .map(|(path, text)| {
                                        format!(
                                            "{}\n\n{}",
                                            path.display(),
                                            text.unwrap_or_else(|| Key::MobileZipUnreadable
                                                .get(lang)
                                                .into())
                                                .trim_end_matches(['\r', '\n'])
                                        )
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n\n")
                            };
                            Notice::new(text)
                        })
                        .await;
                    let _ = view.update(cx, |view, cx| {
                        if let Some(bank) = current(view) {
                            bank.complete(&request, notice);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }));
        let panel = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_w_0()
            .child(toggle);
        if !open {
            return panel;
        }
        let Some(notice) = &self.notice else {
            return panel.child(Key::VoiceSetupChecking.get(lang));
        };
        panel.child(
            div()
                .id("bank-document-text")
                .flex()
                .flex_col()
                .min_w_0()
                .max_h(px(240.))
                .overflow_y_scroll()
                .children(notice.actions(lang))
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_normal()
                        .child(notice.text.clone()),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_preserve_source_and_offer_only_distinct_web_destinations() {
        let source = "利用規約：https://example.org/terms。\n[voice](https://example.org/v_(2))\n<https://EXAMPLE.org/terms>\nfile:///tmp javascript:alert(1) https://user:pw@example.org/ https:// bad https:///bad https://@bad ![img](https://example.org/art) http://example.org/";
        let notice = Notice::new(source.into());
        assert_eq!(notice.text, source);
        assert_eq!(
            notice.links,
            ["https://example.org/terms", "https://example.org/v_(2)"]
        );
    }

    #[test]
    fn notice_actions_are_bounded_even_for_large_banks() {
        let source = format!("https://example.org/{}\n", "x".repeat(2048))
            + &(0..30)
                .map(|i| format!("https://example.org/{i}\n"))
                .collect::<String>();
        let notice = Notice::new(source);
        assert_eq!(notice.links.len(), 12);
        assert_eq!(notice.links[0], "https://example.org/0");
    }

    #[cfg(not(target_os = "android"))]
    #[gpui::test]
    fn external_terms_require_explicit_confirmation(cx: &mut gpui::TestAppContext) {
        struct Viewer(Policy);
        impl gpui::Render for Viewer {
            fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
                self.0
                    .render("voicevox://local", Language::Japanese)
                    .unwrap()
            }
        }
        let url = "https://example.org/terms";
        let lang = Language::Japanese;
        let policy = Policy {
            request: Some(Arc::new(VoicevoxStyle {
                id: 1,
                singer: "Singer".into(),
                name: "Style".into(),
            })),
            text: Some(Ok(Notice::new(format!("規約：{url}")))),
            source: "voicevox://local".into(),
        };
        assert!(policy.render("https://other.invalid", lang).is_none());
        let (_, cx) = cx.add_window_view(|_, _| Viewer(policy));
        cx.run_until_parked();
        for answer in [Key::Cancel, Key::AgentOpenLink] {
            crate::harness::click("voice-notice-link-0", cx);
            assert_eq!(cx.pending_prompt().unwrap().1, url);
            assert!(cx.opened_url().is_none());
            cx.simulate_prompt_answer(answer.get(lang));
            cx.run_until_parked();
        }
        assert_eq!(cx.opened_url().as_deref(), Some(url));
    }
    #[test]
    fn old_voice_documents_cannot_replace_a_reopened_folder() {
        let mut bank = BankDocuments::new("bank".into());
        let old = Arc::new(());
        let new = Arc::new(());
        bank.request = Some(new.clone());
        bank.complete(&new, Notice::new("current".into()));
        bank.complete(&old, Notice::new("stale".into()));
        assert_eq!(bank.notice.unwrap().text, "current");
    }

    #[cfg(not(target_os = "android"))]
    #[gpui::test]
    fn voice_documents_read_only_on_open_and_refresh_when_reopened(cx: &mut gpui::TestAppContext) {
        struct Viewer(BankDocuments);
        impl gpui::Render for Viewer {
            fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.0.panel(Language::Japanese, |v| Some(&mut v.0), cx)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let (viewer, cx) =
            cx.add_window_view(|_, _| Viewer(BankDocuments::new(dir.path().to_owned())));
        cx.run_until_parked();
        for contents in ["first", "second"] {
            std::fs::write(dir.path().join("LICENSE.txt"), contents).unwrap();
            crate::harness::click("bank-documents", cx);
            cx.run_until_parked();
            viewer.read_with(cx, |v, _| {
                assert_eq!(
                    v.0.notice.as_ref().unwrap().text,
                    format!("LICENSE.txt\n\n{contents}")
                )
            });
            crate::harness::click("bank-documents", cx);
            cx.run_until_parked();
            viewer.read_with(cx, |v, _| assert!(v.0.notice.is_none()));
        }
    }
}
