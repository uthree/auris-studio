//! Automatic pitch controls for monophonic instrument clips.
use crate::{
    app::AurisApp,
    ui::{performance::PerformDial, widgets::disclosure},
};
use auris_i18n::Key;
use auris_session::prelude::*;
use gpui::{AnyElement, Context, IntoElement, prelude::*};

pub(crate) use super::performance_dials::PitchDial;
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
        if !offered(PitchDial::Scoop) {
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
    fn brightness_dial_edits_performance_and_undoes_without_changing_source(
        cx: &mut TestAppContext,
    ) {
        let (app, cx, _, clip) = crate::harness::with_a_synth_clip(cx);
        let slot = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.session
                .add_note(clip, Note::new(60, Ticks::ZERO, Ticks(3840)))
                .unwrap();
            this.open_clip_in_editor(clip);
            this.add_performance_slot(clip, PerformanceKind::Pitch);
            this.session.clip_performance_slots(clip).unwrap()[0].id
        });
        resize(&app, cx, size(px(1920.0), px(3000.0)));
        click("score-performed", cx);
        paint(&app, cx);
        assert_eq!(slot, PerformanceSlotId(1));
        let at = cx.debug_bounds("perf-slot-1-param-9").unwrap().center();
        let end = point(at.x + px(60.0), at.y);
        press(cx, at);
        drag_to(cx, end);
        release(cx, end);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            let source = this.session.midi_clip(clip).unwrap();
            assert!(PitchDial::Brightness.fraction(&source.active_transforms()) > 0.0);
            assert!(source.controllers.is_empty());
            assert_eq!(source.notes.len(), 1);
            assert!(source.has_generated_curve(ClipCurve::BRIGHTNESS));
        });
        app.update(cx, |this, _| this.undo());
        app.read_with(cx, |this, _| {
            assert_eq!(
                PitchDial::Brightness.fraction(&this.session.clip_transforms(clip).unwrap()),
                0.0
            )
        });
    }

    #[gpui::test]
    fn pitch_controls_refresh_the_read_only_curve_during_drag_and_undo(cx: &mut TestAppContext) {
        let (app, cx, _, clip) = crate::harness::with_a_synth_clip(cx);
        let slot = app.update(cx, |this, _| {
            this.panels = crate::dock::PanelLayout::default();
            this.session
                .add_note(clip, Note::new(60, Ticks::ZERO, Ticks(1920)))
                .unwrap();
            this.open_clip_in_editor(clip);
            this.add_performance_slot(clip, PerformanceKind::Pitch);
            let slot = this.session.clip_performance_slots(clip).unwrap()[0].id;
            // Start from zero vibrato so undo returns to an empty generated bend curve.
            let _ = this
                .session
                .set_performance_param(clip, slot, ParamId(2), 0.0);
            slot
        });
        resize(&app, cx, size(px(1920.0), px(2200.0)));
        click("score-performed", cx);
        paint(&app, cx);
        assert_eq!(slot, PerformanceSlotId(1));
        let at = cx.debug_bounds("perf-slot-1-param-0").unwrap().center();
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
