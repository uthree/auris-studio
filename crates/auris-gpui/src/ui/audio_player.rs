//! Shared controls for finite audio previews. The callback owns the playback clock.

use super::widgets::{ButtonState, ButtonStyle, button_with_content};
use crate::app::AurisApp;
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*};

#[path = "preview_player.rs"]
mod preview_player;
pub(crate) use preview_player::PlayerState;
use preview_player::time_label;

#[derive(Clone, Copy)]
pub(crate) enum PlayerTarget {
    Workshop(usize),
    Attachment,
    InlineAttachment(usize),
    /// A recording a tool answered with: the conversation row's view key, and the clip.
    ToolAudio(usize, usize),
}

#[path = "preview_timeline.rs"]
mod preview_timeline;

fn audition_track_colors(
    timeline: &auris_session::AuditionTimeline,
    theme: &crate::theme::Theme,
) -> Vec<gpui::Hsla> {
    preview_timeline::track_colors(
        timeline,
        |color| theme.track_color(color),
        |slot| theme.atelier.categorical(slot),
    )
}

impl AurisApp {
    fn player(&self, target: PlayerTarget) -> Option<&PlayerState> {
        match target {
            PlayerTarget::Workshop(index) => self.song_workshop.as_ref().map(|s| &s.players[index]),
            PlayerTarget::Attachment => self.attachment_preview.as_ref().map(|s| &s.player),
            PlayerTarget::InlineAttachment(index) => {
                self.inline_attachments.get(index).map(|s| &s.player)
            }
            PlayerTarget::ToolAudio(key, clip) => self
                .agent_chat
                .tool_players
                .get(&(key, clip))
                .map(|p| &p.player),
        }
    }

    fn player_mut(&mut self, target: PlayerTarget) -> Option<&mut PlayerState> {
        match target {
            PlayerTarget::Workshop(index) => {
                self.song_workshop.as_mut().map(|s| &mut s.players[index])
            }
            PlayerTarget::Attachment => self.attachment_preview.as_mut().map(|s| &mut s.player),
            PlayerTarget::InlineAttachment(index) => self
                .inline_attachments
                .get_mut(index)
                .map(|s| &mut s.player),
            PlayerTarget::ToolAudio(key, clip) => self
                .agent_chat
                .tool_players
                .get_mut(&(key, clip))
                .map(|p| &mut p.player),
        }
    }

    fn adjust_player(&mut self, target: PlayerTarget, volume: bool, fraction: f32, duration: f64) {
        if let Some(player) = self.player_mut(target) {
            if volume {
                player.set_volume(fraction);
            } else {
                player.seek(f64::from(fraction) * duration);
            }
        }
    }

    pub(crate) fn render_audio_player(
        &self,
        target: PlayerTarget,
        duration: f64,
        enabled: bool,
        loading: bool,
        instance: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(player) = self.player(target) else {
            return div().into_any_element();
        };
        let theme = &self.theme;
        let prefix = instance.unwrap_or_else(|| match target {
            PlayerTarget::Workshop(i) => format!("song-preview-{i}"),
            PlayerTarget::Attachment => "attachment-player".into(),
            PlayerTarget::InlineAttachment(index) => format!("inline-attachment-player-{index}"),
            PlayerTarget::ToolAudio(key, clip) => format!("agent-tool-audio-{key}-{clip}"),
        });
        let playing = player.playing();
        let timeline = match target {
            PlayerTarget::Workshop(index) => self
                .song_workshop
                .as_ref()
                .and_then(|s| s.audition_timeline(index)),
            _ => None,
        };
        // Draft auditions can update while the captured buffer keeps playing.
        let display = player.display(duration, timeline.as_ref().map(|t| t.duration_seconds));
        let duration = display.duration;
        let position = display.position;
        let native_id = match target {
            PlayerTarget::Workshop(_)
            | PlayerTarget::Attachment
            | PlayerTarget::InlineAttachment(_)
            | PlayerTarget::ToolAudio(..) => prefix.clone(),
        };
        let mut native_player = atelier::AudioPlayer::new(
            SharedString::from(native_id),
            display.fraction(),
            display.elapsed,
            display.total,
        )
        .playing(playing)
        .volume(display.volume)
        .muted(display.muted)
        .loading(loading)
        .disabled(!enabled);
        if duration > 0.0 {
            native_player = native_player.seek_step((5.0 / duration) as f32);
        }
        if let Some(timeline) = timeline.as_ref() {
            native_player = native_player.peaks(timeline.peaks.clone());
        }
        let native_player = native_player
            .on_play(cx.listener(move |this, _, _, cx| {
                if !this.player(target).is_some_and(PlayerState::toggle_pause) {
                    match target {
                        PlayerTarget::Workshop(index) => this.preview_song_candidate(index, cx),
                        PlayerTarget::Attachment => this.play_attachment_preview(cx),
                        PlayerTarget::InlineAttachment(index) => {
                            this.play_inline_attachment(index, cx)
                        }
                        PlayerTarget::ToolAudio(key, clip) => this.play_tool_audio(key, clip, cx),
                    }
                }
                if let PlayerTarget::Workshop(_) = target
                    && let Some(workshop) = &mut this.song_workshop
                {
                    workshop.sync_idle_auditions();
                }
                cx.notify();
            }))
            .on_seek(cx.listener(move |this, value, _, cx| {
                this.adjust_player(target, false, *value, duration);
                cx.notify();
            }))
            .on_volume(cx.listener(move |this, value, _, cx| {
                this.adjust_player(target, true, *value, duration);
                cx.notify();
            }))
            .on_mute(cx.listener(move |this, _, _, cx| {
                if let Some(player) = this.player_mut(target) {
                    player.toggle_mute();
                }
                cx.notify();
            }));
        div()
            .id(SharedString::from(prefix.clone()))
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_md()
            .bg(theme.surface_raised)
            .when_some(timeline, |player, timeline| {
                player
                    .child(self.player_timeline(&prefix, target, &timeline, position, enabled, cx))
            })
            .child(native_player)
            .into_any_element()
    }

    fn player_timeline(
        &self,
        prefix: &str,
        target: PlayerTarget,
        timeline: &std::sync::Arc<auris_session::AuditionTimeline>,
        position: f64,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = &self.theme;
        let sections =
            preview_timeline::sections(timeline, position, |index, label, start, end, current| {
                let detail = format!("{} · {}–{}", label, time_label(start), time_label(end));
                button_with_content(
                    SharedString::from(format!("{prefix}-section-{index}")),
                    div().min_w_0().truncate().child(label),
                    ButtonStyle::Ghost,
                    ButtonState::available(current, enabled),
                    theme.selection,
                    theme,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(player) = this.player_mut(target) {
                            player.seek(start);
                        }
                        cx.notify();
                    }),
                )
                .w_full()
                .min_w_0()
                .rounded_sm()
                .px_0()
                .tooltip(crate::ui::tooltip::text_tip(detail))
            });
        let overlay_id = format!("{prefix}-seek-notes");
        let notes = preview_timeline::notes(
            timeline,
            position,
            audition_track_colors(timeline, theme),
            theme.atelier.colors.playhead,
            theme.surface_sunken,
        )
        .map(|notes| notes.debug_selector(move || overlay_id.clone()));
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .when(!timeline.sections.is_empty(), |view| view.child(sections))
            .children(notes)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn shared_instrument_colors_remain_distinguishable_in_the_overlay() {
        let theme = crate::theme::Theme::default();
        let color = auris_session::prelude::Color::INSTRUMENT.0;
        let timeline = auris_session::AuditionTimeline {
            tracks: (0..10)
                .map(|id| auris_session::AuditionTrack {
                    id,
                    name: format!("Track {id}"),
                    color,
                    notes: vec![],
                })
                .collect(),
            ..Default::default()
        };
        let colors = super::audition_track_colors(&timeline, &theme);
        assert_eq!(colors[0], theme.track_color(color));
        assert_eq!(colors.len(), 10);
        for (index, color) in colors.iter().enumerate() {
            assert!(!colors[..index].contains(color));
        }
        assert!(timeline.tracks.iter().all(|track| track.color == color));
    }
}
