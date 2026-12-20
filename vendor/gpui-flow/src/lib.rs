pub mod controls;
pub mod edges;
pub mod graph;
mod interaction;
pub mod minimap;
mod rem_scope;
pub mod store;
#[cfg(target_os = "android")]
mod touch;
#[cfg(target_os = "android")]
pub use touch::TouchMenu;
pub mod types;

pub use controls::Controls;
pub use graph::FlowGraph;
pub use minimap::Minimap;
pub use store::FlowState;
pub use types::*;

fn focus(window: &mut gpui::Window, handle: &gpui::FocusHandle, _cx: &mut gpui::App) {
    #[cfg(target_os = "android")]
    window.focus(handle, _cx);
    #[cfg(not(target_os = "android"))]
    window.focus(handle);
}

fn secondary(modifiers: gpui::Modifiers, _cx: &gpui::App) -> bool {
    #[cfg(target_os = "android")]
    {
        modifiers.secondary(_cx)
    }
    #[cfg(not(target_os = "android"))]
    {
        modifiers.secondary()
    }
}

// Compatibility with released GPUI, whose Pixels converts through From.
#[cfg(not(target_os = "android"))]
trait PixelsExt {
    fn as_f32(self) -> f32;
}
#[cfg(not(target_os = "android"))]
impl PixelsExt for gpui::Pixels {
    fn as_f32(self) -> f32 {
        self.into()
    }
}
