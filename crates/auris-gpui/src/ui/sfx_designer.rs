//! Desktop controls for generating and mutating a sound-effect patch.

use auris_i18n::{Key, messages};
use auris_session::prelude::TrackId;
use gpui::{AnyElement, prelude::*};

use super::sfx_designer_ui::{SfxAction, designer_row};
use crate::app::AurisApp;
use crate::ui::widgets::{ButtonStyle, button};

impl AurisApp {
    pub(crate) fn sfx_designer(&self, track: TrackId, cx: &mut gpui::Context<Self>) -> AnyElement {
        let theme = &self.theme;
        designer_row(self.language(), |(index, action)| {
            let tip = match action {
                SfxAction::Generate(..) => Key::SfxGenerateTip,
                SfxAction::Mutate => Key::SfxMutateTip,
            };
            button(
                ("sfx-action", index),
                self.t(action.label()).to_string(),
                ButtonStyle::Ghost,
                false,
                theme.accent_soft,
                theme,
                cx.listener(move |this, _, _, cx| {
                    let (seed, design) = action.design();
                    match this.session.design_sfx(track, &design) {
                        Ok(_) => this.set_status(messages::sfx_designed(this.language(), seed)),
                        Err(error) => this.set_failed_status(messages::failed(
                            this.language(),
                            this.t(Key::CmdDesignSfx),
                            &error,
                        )),
                    }
                    cx.notify();
                }),
            )
            .tooltip(self.tip(tip, ""))
        })
    }
}
