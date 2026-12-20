//! Converts the first two native contacts into GPUI pinch events.

use gpui::{Modifiers, PinchEvent, Pixels, PlatformInput, Point, TouchEvent, TouchPhase};

thread_local! {
    static SPAN: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0., 0.)) };
}

/// Absolute horizontal and vertical contact separation in logical pixels
/// during synchronous Android pinch dispatch.
pub fn pinch_span() -> (f32, f32) {
    SPAN.with(|span| span.get())
}

#[derive(Default)]
pub(super) struct AndroidPinch {
    contacts: Vec<TouchEvent>,
    pinch: Option<PinchEvent>,
    suppress_taps: bool,
}

impl AndroidPinch {
    pub(super) fn relay(&mut self, event: TouchEvent, mut emit: impl FnMut(PlatformInput)) {
        let slot = self.contacts.iter().position(|touch| touch.id == event.id);
        match event.phase {
            TouchPhase::Started => {
                if slot.is_some() {
                    return;
                }
                if self.contacts.len() == 1 && !self.suppress_taps {
                    let first = &self.contacts[0];
                    emit(PlatformInput::Touch(TouchEvent {
                        phase: TouchPhase::Cancelled,
                        ..first.clone()
                    }));
                    let begin =
                        pinch_event(first.position, event.position, TouchPhase::Started, 0.);
                    self.pinch = Some(begin.clone());
                    self.suppress_taps = true;
                    emit(PlatformInput::Pinch(begin));
                }
                self.contacts.push(event.clone());
                if !self.suppress_taps {
                    emit(PlatformInput::Touch(event));
                }
            }
            TouchPhase::Moved => {
                let Some(slot) = slot else { return };
                if self.pinch.is_some() && slot < 2 {
                    let previous = distance(self.contacts[0].position, self.contacts[1].position);
                    self.contacts[slot] = event;
                    let a = self.contacts[0].position;
                    let b = self.contacts[1].position;
                    let update =
                        pinch_event(a, b, TouchPhase::Moved, distance(a, b) / previous - 1.);
                    self.pinch = Some(update.clone());
                    emit(PlatformInput::Pinch(update));
                } else if !self.suppress_taps {
                    self.contacts[slot] = event.clone();
                    emit(PlatformInput::Touch(event));
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let Some(slot) = slot else { return };
                if slot < 2 {
                    if let Some(mut pinch) = self.pinch.take() {
                        pinch.phase = event.phase;
                        pinch.delta = 0.;
                        emit(PlatformInput::Pinch(pinch));
                    }
                }
                if !self.suppress_taps {
                    emit(PlatformInput::Touch(event.clone()));
                }
                self.contacts.remove(slot);
                if self.contacts.is_empty() {
                    self.suppress_taps = false;
                }
            }
        }
    }
}

fn distance(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    ((b - a).magnitude() as f32).max(1.)
}

fn pinch_event(a: Point<Pixels>, b: Point<Pixels>, phase: TouchPhase, delta: f32) -> PinchEvent {
    SPAN.with(|span| span.set((f32::from(a.x - b.x).abs(), f32::from(a.y - b.y).abs())));
    PinchEvent {
        position: a + (b - a) * 0.5,
        delta,
        phase,
        modifiers: Modifiers::default(),
    }
}
