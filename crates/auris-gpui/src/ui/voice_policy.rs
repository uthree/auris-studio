//! Shared, read-only VOICEVOX policy viewer. Remote text is never interpreted as markup.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::{Key, Language};
use auris_session::VoicevoxStyle;
use gpui::{Context, Div, div, prelude::*, px};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Policy {
    request: Option<Arc<VoicevoxStyle>>,
    text: Option<Result<String, ()>>,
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
                .spawn(async move { selected.fetch_policy(&url).map_err(|_| ()) })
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
            Some(Ok(text)) => text.as_str(),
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
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .child(div().child(text.to_owned())),
                ),
        )
    }
}
