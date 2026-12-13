//! Automatic pitch controls for monophonic instrument clips.
use crate::{
    app::AurisApp,
    ui::{performance::PerformDial, widgets::disclosure},
};
use auris_i18n::Key;
use auris_session::prelude::*;
use gpui::{AnyElement, Context, IntoElement, prelude::*};

pub(crate) use super::performance_dials::{PitchDial, pitch_settings, with_pitch_settings};
impl AurisApp {
    pub(crate) fn pitch_detail_rows(
        &self,
        clip: ClipId,
        stack: &[NoteTransform],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.editing_a_singer_clip()
            || self.project().midi_clip(clip).is_some_and(|(id, _)| {
                self.project()
                    .tracks
                    .iter()
                    .any(|t| t.id == id && t.kind.is_drum())
            })
        {
            return Vec::new();
        }
        let family = self.clip_preset_family(clip);
        let offered = |dial: PitchDial| {
            crate::ui::performance::offers_dial(family, stack, PerformDial::Pitch(dial))
        };
        if !offered(PitchDial::Scoop) && !offered(PitchDial::OctaveAbove) {
            return Vec::new();
        }
        let mut rows = vec![
            disclosure(
                "perform-pitch-details",
                self.t(Key::PerformPitchSettings),
                self.performance_details[3],
                &self.theme,
                cx.listener(|this, _, _, cx| {
                    this.performance_details[3] = !this.performance_details[3];
                    cx.notify();
                }),
            )
            .min_w_0()
            .overflow_hidden()
            .into_any_element(),
        ];
        if self.performance_details[3] {
            for dial in super::performance_dials::PITCH_DIALS {
                if !offered(dial) {
                    continue;
                }
                rows.push(self.performance_slider(clip, PerformDial::Pitch(dial), stack, cx));
                if dial == PitchDial::VolumeSwell {
                    rows.extend(self.volume_contour_rows(clip, stack, cx));
                }
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{click, drag_to, paint, press, release, resize};
    use gpui::{TestAppContext, point, px, size};

    #[gpui::test]
    fn controller_and_octave_dials_edit_performance_and_undo_without_changing_source(
        cx: &mut TestAppContext,
    ) {
        let (app, cx, _, clip) = crate::harness::with_a_synth_clip(cx);
        app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.session
                .add_note(clip, Note::new(60, Ticks::ZERO, Ticks(3840)))
                .unwrap();
            this.open_clip_in_editor(clip);
            this.show_techniques(clip, &[crate::ui::techniques::Technique::Pitch]);
        });
        resize(&app, cx, size(px(1920.0), px(3000.0)));
        click("score-performed", cx);
        click("perform-pitch-details", cx);
        for (dial, selector) in [
            (PitchDial::Modulation, "perform-dial-28"),
            (PitchDial::VolumeSwell, "perform-dial-29"),
            (PitchDial::OctaveAbove, "perform-dial-30"),
            (PitchDial::OctaveBelow, "perform-dial-31"),
        ] {
            paint(&app, cx);
            let at = cx.debug_bounds(selector).unwrap().center();
            let end = point(at.x + px(60.0), at.y);
            press(cx, at);
            drag_to(cx, end);
            release(cx, end);
            paint(&app, cx);
            app.read_with(cx, |this, _| {
                let source = this.session.midi_clip(clip).unwrap();
                assert!(dial.fraction(&source.transforms) > 0.0);
                assert!(source.controllers.is_empty());
                assert_eq!(source.notes.len(), 1);
                if matches!(dial, PitchDial::OctaveAbove | PitchDial::OctaveBelow) {
                    assert_eq!(this.score_preview_notes().unwrap().len(), 2);
                } else {
                    let which = if dial == PitchDial::Modulation {
                        ClipCurve::MODULATION
                    } else {
                        ClipCurve::Controller(7)
                    };
                    assert!(source.has_generated_curve(which));
                }
            });
            app.update(cx, |this, _| this.undo());
            app.read_with(cx, |this, _| {
                assert_eq!(
                    dial.fraction(this.session.clip_transforms(clip).unwrap()),
                    0.0
                )
            });
        }
    }

    #[gpui::test]
    fn pitch_controls_refresh_the_read_only_curve_during_drag_and_undo(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = crate::harness::with_a_synth_clip(cx);
        app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.session
                .add_note(clip, Note::new(60, Ticks::ZERO, Ticks(1920)))
                .unwrap();
            this.open_clip_in_editor(clip);
            this.show_techniques(clip, &[crate::ui::techniques::Technique::Pitch]);
        });
        resize(&app, cx, size(px(1920.0), px(2200.0)));
        click("score-performed", cx);
        click("perform-pitch-details", cx);
        paint(&app, cx);
        let at = cx.debug_bounds("perform-dial-20").unwrap().center();
        let end = point(at.x + px(60.0), at.y);
        press(cx, at);
        drag_to(cx, end);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(this.score_preview_bend()[0].value < -0.1);
            assert!(this.session.midi_clip(clip).unwrap().bend.is_empty());
            assert_eq!(
                this.session.midi_clip(clip).unwrap().notes[0].length,
                Ticks(1920)
            );
        });
        release(cx, end);
        app.update(cx, |this, _| this.undo());
        paint(&app, cx);
        app.read_with(cx, |this, _| assert!(this.score_preview_bend().is_empty()));
        app.update(cx, |this, _| this.redo());
        paint(&app, cx);
        app.read_with(cx, |this, _| assert!(!this.score_preview_bend().is_empty()));
    }
}
