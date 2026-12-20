//! Shared message roles for chat and the song workshop.
#[cfg(target_os = "android")]
use crate::gpui;
#[cfg(not(target_os = "android"))]
use atelier::agent::{AssistantMessage, UserMessage};
#[cfg(target_os = "android")]
use gpui::prelude::*;
use gpui::{AnyElement, ElementId, IntoElement, SharedString};

/// Preserve literal user input. Desktop selection spans the surrounding conversation,
/// while the touch panel supplies its own clipboard actions.
pub(crate) fn user_message(
    // atelier: allow — both conversations delegate their person message to UserMessage.
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
) -> AnyElement {
    #[cfg(not(target_os = "android"))]
    {
        UserMessage::new(text.into()).id(id).into_any_element()
    }
    #[cfg(target_os = "android")]
    {
        gpui::div().id(id).child(text.into()).into_any_element()
    }
}

/// Use Atelier's selectable Markdown on desktop and styled text on mobile GPUI.
pub(crate) fn assistant_message(
    // atelier: allow — both conversations delegate their answers to AssistantMessage.
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    streaming: bool,
) -> AnyElement {
    #[cfg(target_os = "android")]
    {
        // Mobile GPUI does not implement Atelier's desktop selection scope.
        let _ = streaming;
        gpui::div()
            .id(id)
            .child(crate::agent_markdown::render(&text.into()))
            .into_any_element()
    }
    #[cfg(not(target_os = "android"))]
    AssistantMessage::new(text.into())
        .id(id)
        .anonymous()
        .streaming(streaming)
        .into_any_element()
}

/// Draws a workshop message through the same shared agent transcript primitives.
///
/// The agent's side is Markdown, as the editor's transcript draws it; the person's side is
/// shown as typed.
pub(crate) fn workshop_message(
    id: impl Into<ElementId>,
    user: bool,
    text: impl Into<SharedString>,
) -> AnyElement {
    if user {
        user_message(id, text)
    } else {
        assistant_message(id, text, false)
    }
}
