//! The drum sampler's pads, drawn in its plugin window.
//!
//! One row per drum lane: its name, the file it plays, and the settings that are a pad's rather
//! than the instrument's — level, tuning, whether it plays to its end, and which choke group it
//! is in. A lane with no file shows only the way to give it one.
//!
//! This is where a kit is built: **Add Pads…** and a drop on the list make a new pad of each audio
//! file, on the next key nothing uses, and a drop on one row replaces that pad's file. The rows follow the lanes rather
//! than the files, because the lanes are what the drum editor and generation already call the
//! kit; a pad on a key no lane names is listed after them so nothing that sounds is hidden.

use auris_i18n::Key;
use auris_session::prelude::*;
use auris_session::{DrumPad, DrumPadEdit};
use gpui::{AnyElement, Pixels, Point, div, prelude::*, px};

use crate::app::AurisApp;
use crate::theme::Theme;
use crate::ui::context_menu::{ContextMenu, MenuCommand};
use crate::ui::drop::{drum_pad_drops, drum_sample_drop};
use crate::ui::icons::Icon;
use crate::ui::widgets::{ButtonStyle, button, chain_button};

/// Height of one pad row.
const ROW_HEIGHT: Pixels = px(28.0);

/// The tallest the list grows before it scrolls.
const LIST_MAX_HEIGHT: Pixels = px(280.0);

use super::drum_pad_ui::*;

impl AurisApp {
    /// The drum sampler's pads: a row per lane, each with its file and its settings.
    pub(crate) fn drum_pad_section(
        &self,
        track: TrackId,
        theme: &Theme,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let lanes: Vec<u8> = self
            .session
            .drum_lanes(track)
            .unwrap_or_default()
            .iter()
            .map(|lane| lane.note)
            .collect();
        let pads = self.session.drum_pads(track);
        let keys = pad_keys(&lanes, &pads);
        let header = div()
            .h(ROW_HEIGHT)
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .px_2()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(self.t(Key::DrumSamplerPads)),
            )
            .child(button(
                "pw-pad-add",
                self.t(Key::DrumPadAdd).to_string(),
                ButtonStyle::Ghost,
                false,
                theme.accent_soft,
                theme,
                cx.listener(move |this, _, _, cx| this.load_drum_pads(track, cx)),
            ));
        let body = match keys.is_empty() {
            true => div()
                .px_2()
                .pb_2()
                .text_xs()
                .text_color(theme.text_muted)
                .child(self.t(Key::DrumSamplerNoLanes))
                .into_any_element(),
            false => div()
                .id("pw-drum-pads")
                .debug_selector(|| "pw-drum-pads".into())
                .w_full()
                .max_h(LIST_MAX_HEIGHT)
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(keys.into_iter().map(|note| {
                    let pad = pads.iter().find(|pad| pad.note == note);
                    self.drum_pad_row(track, note, pad, theme, cx)
                }))
                .into_any_element(),
        };
        let highlight = theme.accent_soft;
        div()
            .id("pw-drum-pad-list")
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            // Files let go anywhere on the list become new pads; a row takes a single file first.
            .on_drop(
                cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| {
                    let files = drum_pad_drops(paths.paths());
                    if !files.is_empty() {
                        this.read_drum_pads(track, files, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .drag_over::<gpui::ExternalPaths>(move |style, _, _, _| style.bg(highlight))
            .border_b_1()
            .border_color(theme.border)
            .child(header)
            .child(body)
            .into_any_element()
    }

    /// One lane's pad.
    fn drum_pad_row(
        &self,
        track: TrackId,
        note: u8,
        pad: Option<&DrumPad>,
        theme: &Theme,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let index = usize::from(note);
        let title = div()
            .w(px(120.0))
            .flex_shrink_0()
            .truncate()
            .text_xs()
            .text_color(theme.text)
            .child(self.drum_lane_title(track, note));
        let file = match pad {
            Some(pad) => {
                let name = match pad.loaded {
                    true => names_label(&pad.names),
                    false => format!(
                        "{} ({})",
                        names_label(&pad.names),
                        self.t(Key::SamplerSampleMissing)
                    ),
                };
                div()
                    .text_color(match pad.loaded {
                        true => theme.text,
                        false => theme.danger,
                    })
                    .child(name)
            }
            None => div()
                .text_color(theme.text_muted)
                .child(self.t(Key::DrumPadEmpty)),
        };
        let mut row = div()
            .id(("pw-drum-pad", index))
            .debug_selector(move || format!("pw-drum-pad-{note}"))
            .h(ROW_HEIGHT)
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            // One file on a row is that pad's new sound; anything else is left to the list.
            .on_drop(
                cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| {
                    if let Some(path) = drum_sample_drop(paths.paths()) {
                        this.read_drum_sample(track, note, path, false, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .child(title)
            .child(div().flex_1().min_w_0().truncate().text_xs().child(file));
        if let Some(pad) = pad.cloned() {
            let edit = |edit: DrumPadEdit| {
                cx.listener(move |this: &mut Self, _, _, cx| {
                    this.edit_drum_pad(track, note, edit);
                    cx.notify();
                })
            };
            for level in [true, false] {
                row = row.child(steps(&pad, level, |id, up, key, change| {
                    chain_button(
                        (id, index),
                        if up {
                            Icon::ChevronUp
                        } else {
                            Icon::ChevronDown
                        },
                        theme,
                        edit(change),
                    )
                    .tooltip(self.t(key))
                }));
            }
            row = row
                .child(
                    button(
                        ("pw-pad-one-shot", index),
                        self.t(Key::DrumPadOneShot).to_string(),
                        ButtonStyle::Ghost,
                        pad.one_shot,
                        theme.accent_soft,
                        theme,
                        edit(DrumPadEdit {
                            one_shot: Some(!pad.one_shot),
                            ..Default::default()
                        }),
                    )
                    .tooltip(self.tip(Key::DrumPadOneShotTip, "")),
                )
                .child(
                    button(
                        ("pw-pad-choke", index),
                        match pad.choke {
                            Some(group) => format!("{} {group}", self.t(Key::DrumPadChoke)),
                            None => format!("{} —", self.t(Key::DrumPadChoke)),
                        },
                        ButtonStyle::Ghost,
                        pad.choke.is_some(),
                        theme.accent_soft,
                        theme,
                        Self::opens_menu(cx, move |this, at| {
                            this.drum_pad_choke_menu(at, track, note)
                        }),
                    )
                    .tooltip(self.tip(Key::DrumPadChokeTip, "")),
                );
        }
        row = row.child(
            chain_button(
                ("pw-pad-load", index),
                Icon::Wave,
                theme,
                cx.listener(move |this, _, _, cx| {
                    this.load_drum_sample(track, note, false, cx);
                }),
            )
            .tooltip(self.t(Key::DrumPadReplace)),
        );
        if pad.is_some() {
            row = row.child(
                chain_button(
                    ("pw-pad-layer", index),
                    Icon::Plus,
                    theme,
                    cx.listener(move |this, _, _, cx| {
                        this.load_drum_sample(track, note, true, cx);
                    }),
                )
                .tooltip(self.t(Key::DrumPadLayer)),
            );
        }
        row.child(
            chain_button(
                ("pw-pad-remove", index),
                Icon::Cross,
                theme,
                cx.listener(move |this, _, _, cx| {
                    this.remove_drum_pad(track, note);
                    cx.notify();
                }),
            )
            .tooltip(self.t(Key::DrumPadRemove)),
        )
        .into_any_element()
    }

    /// The choke groups one pad can join, with a tick on the one it is in.
    pub(crate) fn drum_pad_choke_menu(
        &self,
        anchor: Point<Pixels>,
        track: TrackId,
        note: u8,
    ) -> ContextMenu {
        let current = self
            .session
            .drum_pads(track)
            .into_iter()
            .find(|pad| pad.note == note)
            .and_then(|pad| pad.choke);
        let mut menu = ContextMenu::new(anchor, self.t(Key::DrumPadChoke)).toggle(
            self.t(Key::DrumPadChokeNone),
            MenuCommand::SetDrumPadChoke {
                track,
                note,
                choke: None,
            },
            current.is_none(),
        );
        for group in 1..=OFFERED_CHOKE_GROUPS {
            menu = menu.toggle(
                format!("{} {group}", self.t(Key::DrumPadChoke)),
                MenuCommand::SetDrumPadChoke {
                    track,
                    note,
                    choke: Some(group),
                },
                current == Some(group),
            );
        }
        menu
    }

    /// Changes one pad, and says why when it cannot.
    pub(crate) fn edit_drum_pad(&mut self, track: TrackId, note: u8, edit: DrumPadEdit) {
        if let Err(error) = self.session.set_drum_pad(track, note, edit) {
            self.set_failed_status(self.failure(Key::CmdEditSampleMap, &error));
        }
    }
}
