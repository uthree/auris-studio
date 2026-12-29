//! The application view: view state, and the gpui plumbing around a [`Session`].
//!
//! Everything that edits the document lives in `auris-session`. What is left here is what a
//! desktop UI genuinely owns: what is selected, where the timeline is scrolled, which panel is
//! showing, and what the pointer is currently dragging.
//!
//! Auris Studio is a single gpui view rather than a tree of entities. Every panel needs the
//! session and the selection, and gpui entities do not share mutable state, so the panels are
//! `impl AurisApp` blocks in the [`crate::ui`] modules — one owner of the truth, each panel
//! still in its own file.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use auris_i18n::{Key, Language, messages};
use auris_session::prelude::*;
use auris_session::{RecoverySnapshot, Session, SessionOptions, WindowPlacement};
use gpui::{
    App, AppContext, Bounds, Context, FocusHandle, Focusable, Pixels, Point, Task, Window,
    WindowBounds, WindowHandle, WindowOptions, point, px, size,
};

use crate::actions;
use crate::appearance::Appearance;
use crate::dock::{Dock, Panel, PanelLayout};
use crate::gestures::PointerGestures;
use crate::keymap::{InputSettings, Keymap};
use crate::settings_window::{SettingsTab, SettingsWindow};
use crate::theme::{Metrics, Theme};
use crate::ui::AUDITION_VELOCITY;
use crate::ui::context_menu::ContextMenu;
use crate::ui::menu_bar::OpenMenu;
use crate::ui::piano_roll::RollTool;
use crate::ui::prompt::Prompt;
use crate::ui::score_layer::{ScoreLayer, ScorePreview};
use crate::ui::timeline::{PitchView, TimeSurface, TimelineView};
use crate::voice_setup_window::VoiceSetupWindow;

#[path = "chord_audition.rs"]
mod chord_audition;
use chord_audition::CHORD_VELOCITY;
pub use chord_audition::{Audition, audition_for};

/// The key context the window names, given what is claiming the keyboard.
///
/// Free-standing so the precedence can be tested: the window itself needs a session and a live
/// gpui window to exist, and the rule that a sheet beats the typing keyboard is worth more than
/// the two lines it takes to state.
///
/// Built by parsing, which is what naming a context as a string always did.
/// [`gpui::KeyContext::new_with_defaults`] would add an `os` entry that was never on the root
/// before, and a context this close to every binding in the application is the wrong place to
/// change what matches as a side effect of adding a state.
fn window_context(claimed: bool, playing: bool) -> gpui::KeyContext {
    let names = if claimed {
        actions::context::PROMPT.to_string()
    } else if playing {
        format!("{} {}", actions::KEY_CONTEXT, actions::context::TYPING)
    } else {
        actions::KEY_CONTEXT.to_string()
    };
    gpui::KeyContext::try_from(names.as_str()).expect("the context names are identifiers")
}

/// How often the window redraws itself while nothing is happening to it.
///
/// A named constant rather than a number in the loop, because the input meter's fall is worked
/// out from it: a peak-hold has to know how long ago it last looked.
const REPAINT_INTERVAL: Duration = Duration::from_millis(33);

/// A peak meter's reading after `elapsed`, given the loudest sample heard in that time.
///
/// A rise is instant and a fall is not. `Session::input_peak` hands over the peak of one tick and
/// then forgets it, so a bar drawn straight from it would drop to nothing in any tick that caught
/// no audio block — a held note flickering at thirty hertz. Falling at the rate the engine's own
/// meters fall is what makes the input read like the meters beside it rather than like a
/// different instrument.
fn fallen_peak(held: f32, peak: f32, elapsed: Duration) -> f32 {
    let db = MeterBank::FALL_DB_PER_SECOND * elapsed.as_secs_f32();
    peak.max(held * 10f32.powf(-db / 20.0))
}

/// What the window should do about the open project's file on disk, asked on a slow tick.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExternalChange {
    /// The file is as this window left it, and no offer stands.
    Nothing,
    /// Another writer's version is on disk and nothing here would be lost: take it.
    Reload,
    /// Another writer's version is on disk and this window holds unsaved work: put the
    /// choice on screen and change nothing.
    Offer,
    /// The file is ours again — a manual save took it back — while an offer still stands.
    Withdraw,
}

/// The whole external-change policy, as a function a test can hold.
///
/// The window obeys the answer in [`AurisApp::watch_disk`]; `offered` is whether the status
/// bar's Reload button is already up. The one asymmetry worth stating: a *clean* window
/// follows the disk silently, because nothing of the person's is at stake — the same call
/// the agent panel's reload policy makes.
pub(crate) fn external_change_action(modified: bool, dirty: bool, offered: bool) -> ExternalChange {
    match (modified, dirty, offered) {
        (false, _, true) => ExternalChange::Withdraw,
        (false, _, false) => ExternalChange::Nothing,
        (true, false, _) => ExternalChange::Reload,
        (true, true, false) => ExternalChange::Offer,
        (true, true, true) => ExternalChange::Nothing,
    }
}

/// A surface a selection rectangle can be swept across.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BandSurface {
    /// The piano roll's note grid.
    Roll,
    /// The arrangement's clip lanes.
    Lanes,
}

/// A panel the keyboard can be in.
///
/// What a key does depends on where focus is: `t` puts the next tool in the roll's hand and does
/// nothing at all from the mixer. The variants are in tab order, which is the order they are
/// declared in — the arrangement second because it is the middle of the window whatever the panels
/// around it are doing. Tab cannot follow a panel across the window, since the order is fixed when
/// the handles are made and a panel's dock is not.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Pane {
    /// The sound library.
    Library,
    /// The track lanes and the ruler above them, in the middle of the window.
    Arrangement,
    /// The piano roll.
    PianoRoll,
    /// The mixer.
    Mixer,
    /// The inspector.
    Inspector,
    /// The log.
    Log,
    /// The agent conversation.
    Agent,
    /// The song's versions and undone edits.
    History,
}

impl Pane {
    /// Every pane, in tab order.
    pub const ALL: [Pane; 8] = [
        Pane::Library,
        Pane::Arrangement,
        Pane::PianoRoll,
        Pane::Mixer,
        Pane::Inspector,
        Pane::Log,
        Pane::Agent,
        Pane::History,
    ];

    /// Where this pane sits in the tab order.
    ///
    /// Handed to gpui, which walks its tab stops in this order and skips the ones that were not
    /// painted — so a hidden library drops out of the cycle without anything here saying so.
    ///
    /// From one rather than zero: the window's own handle is registered too, at zero, and two
    /// stops sharing an index leaves the order between them down to which was painted first.
    pub fn tab_index(self) -> isize {
        Self::ALL.iter().position(|pane| *pane == self).unwrap_or(0) as isize + 1
    }
}

/// A focus handle for each pane.
///
/// One per pane rather than one for the window, which is what lets a binding be scoped: gpui
/// dispatches an action from whatever holds focus up through its ancestors, so a pane's key
/// context is only on that path while the pane holds focus.
pub struct PaneFocus {
    library: FocusHandle,
    arrangement: FocusHandle,
    piano_roll: FocusHandle,
    mixer: FocusHandle,
    inspector: FocusHandle,
    log: FocusHandle,
    agent: FocusHandle,
    history: FocusHandle,
}

impl PaneFocus {
    /// Makes a handle for every pane, in the order Tab walks them.
    ///
    /// The tab order goes on the *handle* and not on the element. `div().tab_index(n)` looks like
    /// the way to say this and is silently ignored for a handle the application owns: gpui copies
    /// those settings onto a handle it made itself, and skips the whole block when the element is
    /// tracking one that was handed to it. The tab stop map reads the handle, so every panel came
    /// out `tab_stop: false` and Tab walked a cycle with nothing in it.
    pub fn new(cx: &mut App) -> Self {
        let stop =
            |cx: &mut App, pane: Pane| cx.focus_handle().tab_index(pane.tab_index()).tab_stop(true);
        Self {
            library: stop(cx, Pane::Library),
            arrangement: stop(cx, Pane::Arrangement),
            piano_roll: stop(cx, Pane::PianoRoll),
            mixer: stop(cx, Pane::Mixer),
            inspector: stop(cx, Pane::Inspector),
            log: stop(cx, Pane::Log),
            agent: stop(cx, Pane::Agent),
            history: stop(cx, Pane::History),
        }
    }

    /// The handle for one pane.
    pub fn handle(&self, pane: Pane) -> &FocusHandle {
        match pane {
            Pane::Library => &self.library,
            Pane::Arrangement => &self.arrangement,
            Pane::PianoRoll => &self.piano_roll,
            Pane::Mixer => &self.mixer,
            Pane::Inspector => &self.inspector,
            Pane::Log => &self.log,
            Pane::Agent => &self.agent,
            Pane::History => &self.history,
        }
    }
}

/// Stable keyboard focus targets for prompts and export overlays.
pub(crate) struct ModalFocus {
    prompt_cancel: FocusHandle,
    prompt_deny: FocusHandle,
    prompt_confirm: FocusHandle,
    export_options: Vec<FocusHandle>,
    export_cancel: FocusHandle,
    export_confirm: FocusHandle,
}

impl ModalFocus {
    pub(crate) const EXPORT_OPTION_COUNT: usize = 24;

    fn new(cx: &mut App) -> Self {
        let stop = |cx: &mut App| cx.focus_handle().tab_stop(true);
        Self {
            prompt_cancel: stop(cx),
            prompt_deny: stop(cx),
            prompt_confirm: stop(cx),
            export_options: (0..Self::EXPORT_OPTION_COUNT).map(|_| stop(cx)).collect(),
            export_cancel: stop(cx),
            export_confirm: stop(cx),
        }
    }

    pub(crate) fn prompt_cancel(&self) -> &FocusHandle {
        &self.prompt_cancel
    }

    pub(crate) fn prompt_deny(&self) -> &FocusHandle {
        &self.prompt_deny
    }

    pub(crate) fn prompt_confirm(&self) -> &FocusHandle {
        &self.prompt_confirm
    }

    pub(crate) fn export_option(&self, index: usize) -> &FocusHandle {
        &self.export_options[index]
    }

    pub(crate) fn export_cancel(&self) -> &FocusHandle {
        &self.export_cancel
    }

    pub(crate) fn export_confirm(&self) -> &FocusHandle {
        &self.export_confirm
    }

    pub(crate) fn prompt_contains_focused(&self, window: &Window) -> bool {
        self.prompt_cancel.is_focused(window)
            || self.prompt_deny.is_focused(window)
            || self.prompt_confirm.is_focused(window)
    }

    pub(crate) fn export_contains_focused(&self, window: &Window) -> bool {
        self.export_options
            .iter()
            .any(|focus| focus.is_focused(window))
            || self.export_cancel.is_focused(window)
            || self.export_confirm.is_focused(window)
    }

    fn contains_focused(&self, window: &Window, _cx: &App) -> bool {
        self.prompt_contains_focused(window) || self.export_contains_focused(window)
    }
}

/// Which end of an audio clip a fade belongs to.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FadeEdge {
    /// The fade-in, growing from the clip's left edge.
    In,
    /// The fade-out, growing back from the clip's right edge.
    Out,
}

/// Which end of a clip a resize drag has hold of.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ClipEdge {
    /// The left edge: trims the front, leaving the end where it is.
    Start,
    /// The right edge: sets the length.
    End,
}

pub use crate::ui::roll_singing::OrnamentHandle;

/// Something the user is currently dragging.
#[derive(Clone, Debug)]
pub enum Drag {
    /// Scrubbing the playhead along the ruler.
    Playhead,
    /// Scrubbing the playhead along the piano roll's ruler, which measures from the roll's edge
    /// rather than the arrangement's.
    RollPlayhead,
    /// Sweeping out a loop region; `anchor` is where the drag began.
    LoopRegion {
        /// Tick the drag started at.
        anchor: Ticks,
    },
    /// Moving one or more clips along the timeline, and between tracks.
    ClipMove {
        /// Clip under the pointer, whose snapped position drives the others.
        clip: ClipId,
        /// Distance from that clip's start to the point that was grabbed, so it does not jump
        /// under the pointer.
        grab_offset: Ticks,
        /// Starting position of every selected clip, so the whole selection moves together.
        origins: Vec<(ClipId, Ticks)>,
        /// Lane each selected clip started on, so the selection keeps its shape as it crosses
        /// tracks: every clip moves by the same number of lanes rather than collapsing onto the
        /// one under the pointer.
        origin_lanes: Vec<(ClipId, TrackId)>,
        /// Track the grabbed clip started on, resolved to a live lane while dragging.
        grab_track: TrackId,
        /// Where the button went down, until the pointer has travelled far enough to mean it.
        ///
        /// A clip's start is snapped to the grid as it moves, so a clip that is *not* on the grid
        /// — after a split at the playhead, say — jumped onto it the instant a click wobbled by a
        /// pixel. Cleared once the gesture is past [`crate::gestures::DRAG_THRESHOLD`], so coming
        /// back towards the starting point still moves the clip rather than freezing it.
        pressed_at: Option<Point<Pixels>>,
    },
    /// Carrying a track header up or down the list.
    ///
    /// The list is reordered as the pointer moves rather than on the drop, so what follows the
    /// pointer is the arrangement itself instead of a line predicting where it will end up. The
    /// whole gesture is one transaction, which is what makes that affordable: a reorder is a
    /// structural edit, and rebuilding the render graph on every pointer move would mean
    /// instantiating every plugin in the project a hundred times across one drag.
    TrackReorder {
        /// Track in hand. Its *index* moves during the gesture, so the id is what is held.
        track: TrackId,
        /// Where the button went down, until the pointer has travelled far enough to mean it.
        ///
        /// Without it a click on a header to select a track would reorder the list whenever the
        /// pointer wobbled across a neighbour's midpoint. Cleared once the gesture is past
        /// [`crate::gestures::DRAG_THRESHOLD`].
        pressed_at: Option<Point<Pixels>>,
    },
    /// Carrying an effect up or down its chain.
    ///
    /// The chain is reordered as the pointer moves, for [`Drag::TrackReorder`]'s reason and with
    /// its cost: one transaction around the whole gesture, so the graph is rebuilt once at the
    /// drop rather than on every pointer move.
    ///
    /// No `pressed_at` guard, unlike the drags measured in pixels. This one is driven by the row
    /// the pointer has entered rather than by a coordinate, so nothing happens at all until the
    /// pointer leaves the row it started on — the row boundary is the threshold.
    EffectReorder {
        /// Whose chain, with `None` for the master's.
        track: Option<TrackId>,
        /// The slot in hand. Its *position* moves during the gesture, so the id is what is held.
        slot: EffectSlotId,
        /// Whether a click without reordering toggles inline expansion in the inspector.
        toggle_on_click: bool,
        /// Set once the slot has moved to a different position during this drag.
        moved: bool,
    },
    /// Dragging one of a clip's edges.
    ClipResize {
        /// Clip being resized.
        clip: ClipId,
        /// Which edge is in hand. The end moves the clip's length; the start trims its front and
        /// leaves the end where it is.
        edge: ClipEdge,
    },
    /// Dragging the far end of a clip's repeats.
    ///
    /// Separate from [`Drag::ClipResize`] because it changes a different thing: the resize edge
    /// says what the clip *is*, and this one says how many times it is heard. Dragged back over
    /// the clip's own end it stops the repeats, which is the same gesture run the other way
    /// rather than a second thing to know about.
    ClipLoop {
        /// Clip whose repeats are being stretched.
        clip: ClipId,
    },
    /// Shaping an audio clip's fade by its handle.
    ClipFade {
        /// Clip whose fade is being drawn.
        clip: ClipId,
        /// Which end of the clip the fade belongs to.
        edge: FadeEdge,
        /// Where the button went down, until the movement is intentional.
        pressed_at: Option<Point<Pixels>>,
    },
    /// Dragging a point along an automation lane.
    AutomationPoint {
        /// The parameter whose lane is being shaped.
        target: ParamTarget,
        /// Where the point currently is. It moves as the drag does, because the next pointer
        /// move has to find the point where it now is rather than where it started.
        at: Ticks,
    },
    /// Moving one or more notes in the piano roll.
    NoteMove {
        /// Note whose values the drag readout follows.
        grabbed: usize,
        /// Clip the notes live in.
        clip: ClipId,
        /// Tick under the pointer when the drag began.
        origin_tick: Ticks,
        /// Pitch under the pointer when the drag began.
        origin_pitch: u8,
        /// Starting position of every selected note, so the whole selection moves together.
        origins: Vec<(usize, Ticks, u8)>,
        /// Where the button went down, until the pointer has travelled far enough to mean it.
        ///
        /// The same guard `ClipMove` carries, for the same wobble: rows are floor-binned, so a
        /// click drifting one pixel across a row boundary transposed the whole selection — and
        /// auditioned the wrong pitch — before the hand had decided anything.
        pressed_at: Option<Point<Pixels>>,
    },
    /// Painting or erasing drum hits with one continuous gesture.
    DrumPaint {
        /// Clip receiving or losing hits.
        clip: ClipId,
        /// Whether this stroke removes rather than adds.
        erase: bool,
        /// Cells already handled by this stroke, so pointer jitter cannot retrigger them.
        visited: BTreeSet<(u8, Ticks)>,
        /// Row and clip-local tick last reached, used to fill everything between pointer events:
        /// the last painted cell, or the last pointer position of an erase.
        last: Option<(u8, Ticks)>,
        /// Where a painting stroke put its first hit. The rest fall a whole number of steps from
        /// it, so a slow stroke cannot land one hit on every grid line it crosses.
        anchor: Option<Ticks>,
    },
    /// Reordering a named drum lane directly in the editor's label column.
    DrumLaneReorder {
        /// Drum track whose map is being edited.
        track: TrackId,
        /// Stable identity of the lane in hand.
        lane: u64,
    },
    /// Alt/Option-click waits for release to delete; dragging instead duplicates the selection.
    NoteCopy {
        /// Clip containing the source and copied notes.
        clip: ClipId,
        /// Source index before movement, then the corresponding copied index.
        grabbed: usize,
        /// Clip-relative tick under the initial press.
        origin_tick: Ticks,
        /// Pitch under the initial press.
        origin_pitch: u8,
        /// Source positions before movement, then copied indices with those same origins.
        origins: Vec<(usize, Ticks, u8)>,
        /// Present until the drag threshold is crossed and a transaction begins.
        pressed_at: Option<Point<Pixels>>,
        /// Selection restored when copying is cancelled.
        selection_before: BTreeSet<usize>,
        /// Whether the configured delete gesture matched the initial press.
        delete_on_click: bool,
    },
    /// Dragging a note's velocity up or down with the roll's velocity tool.
    NoteVelocity {
        /// Clip the notes live in.
        clip: ClipId,
        /// Pointer y when the drag began.
        start_y: Pixels,
        /// What every selected note was struck at when the drag began, as MIDI 1 to 127.
        ///
        /// The drag is measured against these rather than against wherever the notes are now, so
        /// a selection keeps the differences between its notes: a phrase written soft-loud-soft
        /// is still soft-loud-soft after being played harder. It also means a drag that runs off
        /// the top and comes back restores the shape, instead of leaving the whole chord
        /// flattened against the ceiling it was pushed into.
        origins: Vec<(usize, u8)>,
        /// The note that was grabbed, which the readout is drawn beside.
        grabbed: usize,
    },
    /// Dragging a note's right edge.
    NoteResize {
        /// Clip the note lives in.
        clip: ClipId,
        /// Note being resized.
        index: usize,
        /// Original start and length of every note affected by this gesture.
        origins: Vec<(usize, Ticks, Ticks)>,
        /// Clip-relative pointer tick at the press, preserving where the edge was grabbed.
        origin_tick: Ticks,
        /// Creating a note: its creation modifier must not also disable length snapping.
        drawing: bool,
        /// Where the button went down, until the pointer has travelled far enough to mean it.
        ///
        /// Protects existing ends and the remembered length of a newly drawn note from wobble.
        pressed_at: Option<Point<Pixels>>,
    },
    /// Dragging the boundary between two phonemes inside a note.
    PhonemeDuration {
        /// Clip the note lives in.
        clip: ClipId,
        /// Note whose syllable is being re-cut.
        index: usize,
        /// The phoneme whose end is in hand, as the note's own list counts them.
        phoneme: usize,
        /// Timeline seconds where that phoneme begins — what the pointer is measured
        /// against, fixed at the grab so the boundary cannot chase its own consequences.
        from_seconds: f64,
        /// Timeline seconds where the note ends, which the boundary must stay short of.
        end_seconds: f64,
    },
    /// Dragging one point of a glissando's line.
    GlissandoPoint {
        /// Clip the line is on.
        clip: ClipId,
        /// The line.
        id: GlissandoId,
        /// Which point, counted from the start.
        index: usize,
    },
    /// Dragging one of a sung note's pitch ornament handles.
    Ornament {
        /// Clip the note lives in.
        clip: ClipId,
        /// Note whose ornament is in hand.
        index: usize,
        /// Which of the note's ornaments the handle shapes.
        handle: OrnamentHandle,
    },
    /// Carrying a panel's scrollbar along its track.
    PanelScroll {
        /// Which panel's, which is also which way the drag is measured.
        panel: crate::ui::scrollbars::ScrollPanel,
        /// The pointer's coordinate along that axis when the drag began.
        start: Pixels,
        /// The scroll offset then, which every move is measured against rather than against
        /// wherever the content is now — the same reason a fader remembers where it was grabbed.
        start_offset: f32,
    },
    /// Turning a parameter.
    Param {
        /// What is being changed.
        target: ParamTarget,
        /// Value where the drag was last anchored.
        start_value: f32,
        /// Pointer x where the drag was last anchored.
        start_x: Pixels,
        /// Whether the fine modifier was held at the anchor.
        ///
        /// Kept so a drag can notice the modifier being pressed or released half way through.
        /// The travel is measured from the anchor rather than block by block, so rescaling it
        /// after the fact would snap the value back to a fifth of where the hand had already
        /// taken it; the answer is to move the anchor to the pointer instead, which leaves the
        /// value exactly where it was and changes only what happens next.
        fine: bool,
    },
    /// Turning a parameter's knob.
    ///
    /// The knob follows the pointer itself — Atelier's `Knob` owns the gesture and reports a
    /// value — so this holds only what the knob does not: the transaction that makes the turn
    /// one undo step, and the anchor that lets Shift slow it down as it does every other drag.
    Knob {
        /// What is being changed.
        target: ParamTarget,
        /// The knob's own reading, from 0 to 1, where the drag was last anchored.
        anchor_reading: Option<f32>,
        /// The parameter's normalised value at the anchor.
        anchor_value: f32,
        /// Whether the fine modifier was held at the anchor.
        fine: bool,
    },
    /// Dragging a point along one of a clip's curves.
    CurvePoint {
        /// Whose curve.
        clip: ClipId,
        /// Which of the two.
        which: ClipCurve,
        /// The point being moved, by where it currently sits — a point dropped onto another
        /// replaces it, and the drag goes on holding whichever survived.
        at: Ticks,
    },
    /// Dragging a corner of the envelope graph.
    ///
    /// Absolute rather than measured from where the drag began, unlike [`Drag::Param`]: a corner
    /// follows the pointer because it is *at* the pointer, and the press only lands at all when it
    /// was already within a few pixels of one. The parameters are looked up again on every move,
    /// so nothing here can go stale under an undo or a change of plugin.
    EnvelopeHandle {
        /// Whose envelope.
        subject: crate::ui::plugin_window::PluginSubject,
        /// Which corner.
        handle: crate::ui::envelope::Handle,
        /// The parameter the whole drag is filed under, which for the decay corner is one of the
        /// two it moves.
        target: ParamTarget,
    },
    /// Dragging one of an oscillator patch's pictures: the unison stack, the filter, the FM
    /// sidebands or the chiptune cycle.
    ///
    /// Measured from where the press landed, as [`Drag::Param`] is, so the press can be anywhere
    /// on the plot. See [`crate::ui::synth_edit`].
    SynthPlot {
        /// Whose instrument.
        track: TrackId,
        /// Which picture.
        plot: crate::ui::synth_edit::SynthPlot,
        /// The horizontal parameter, which the whole drag is filed under.
        target: ParamTarget,
        /// How the horizontal axis turns into its parameter, signed for the side of a stack the
        /// press landed on.
        scale: crate::ui::synth_edit::PlotScale,
        /// The horizontal and vertical parameters when the drag began.
        start: (f32, f32),
    },
    /// Dragging one band's node around the equalizer's curve.
    ///
    /// Absolute rather than measured from where the drag began, for [`Drag::EnvelopeHandle`]'s
    /// reason: the node is *at* the pointer, and the press only lands at all when it was already
    /// within a few pixels of one.
    EqNode {
        /// Whose equalizer.
        subject: crate::ui::plugin_window::PluginSubject,
        /// Which band, counting from the lowest.
        band: usize,
        /// The parameter the whole drag is filed under, which is the band's frequency — the one
        /// number every shape's node moves.
        target: ParamTarget,
    },
    /// Dragging a section boundary along the structure lane.
    SectionLabel {
        /// The change being moved, by where it currently sits.
        at: Ticks,
        /// How far into the section the pointer took hold, kept so the boundary does not jump
        /// to the pointer on the first move.
        grab_offset: Ticks,
    },
    /// Dragging a performance slot up or down a clip's performance chain.
    PerformanceReorder {
        /// Clip holding the chain.
        clip: ClipId,
        /// Slot being moved.
        slot: PerformanceSlotId,
        /// Set once the slot has moved to a different position during this drag.
        moved: bool,
    },
    /// Dragging an inline performance slot parameter bar sideways.
    PerformanceParam {
        /// Clip holding the chain.
        clip: ClipId,
        /// Slot whose parameter is being adjusted.
        slot: PerformanceSlotId,
        /// Parameter index within that slot.
        param: ParamId,
        /// Parameter value at the start of the drag.
        start_value: f32,
        /// Pointer x when the drag began.
        start_x: Pixels,
        /// Whether Shift was held when `start_x` was anchored.
        fine: bool,
    },
    /// Dragging a comment along its track's lane or around the piano roll.
    Comment {
        /// What holds it.
        host: CommentHost,
        /// Which comment.
        id: CommentId,
        /// How far right of the comment's pin the pointer took hold.
        grab_offset: Ticks,
    },
    /// Dragging a score dynamic marking or resizing a hairpin along the piano roll.
    DynamicMark {
        /// The clip carrying the marking.
        clip: ClipId,
        /// Which marking.
        id: DynamicMarkId,
        /// Move body or resize hairpin start/end edge.
        edge: crate::ui::dynamics::DynamicDragEdge,
        /// Offset from the marking's start when dragging the body.
        grab_offset: Ticks,
    },
    /// Dragging the start of a lyric line along the lyrics lane.
    LyricLine {
        /// The change being moved, by where it currently sits.
        at: Ticks,
        /// How far into the line the pointer took hold.
        grab_offset: Ticks,
    },
    /// Sweeping along the harmony lane with the button held, hearing each chord in turn.
    ///
    /// Carries nothing: what sounds is whatever is written under the pointer, which the document
    /// already knows. It is a drag rather than a click so that a progression can be *heard as a
    /// progression* — pressing four chords one at a time tells you what each one is, and dragging
    /// across them tells you whether they go anywhere.
    AuditionHarmony,
    /// Moving a chord along the harmony lane by its leading edge.
    HarmonyChord {
        /// Where the chord being moved sits *now*, which the drag updates as it goes: the
        /// document is edited on every pointer move, so the position it started from stops being
        /// the position it is at.
        at: Ticks,
        /// Distance from the chord to the point that was grabbed, so it does not jump under the
        /// pointer.
        grab_offset: Ticks,
    },
    /// Turning one of a generated clip's dials.
    ///
    /// Separate from [`Drag::Param`] because a recipe is not a plugin parameter: there is no
    /// descriptor to normalise through, and moving it rewrites the clip's notes rather than
    /// setting a number the audio thread reads.
    PartDial {
        /// Clip being rewritten.
        clip: ClipId,
        /// Which dial.
        dial: crate::ui::part::Dial,
        /// Where the bar was when the drag began, from 0 to 1.
        start_fraction: f32,
        /// Pointer x when the drag began.
        start_x: Pixels,
    },
    /// Moving a generated clip's complexity and intensity together.
    PartPad {
        /// Clip being rewritten.
        clip: ClipId,
        /// The pad's musical area at the start of the gesture.
        bounds: gpui::Bounds<Pixels>,
    },
    /// Changing one independent kit writer while keeping every other voice's notes.
    DrumVoiceDial {
        /// Clip holding the kit.
        clip: ClipId,
        /// Stable name of its independent writer.
        voice: String,
        /// The writer's density or intensity.
        dial: crate::ui::part::Dial,
        /// The initial normalized dial position.
        start_fraction: f32,
        /// Pointer x when the gesture began.
        start_x: Pixels,
    },
    /// Turning one of a clip's performance dials.
    ///
    /// Separate from [`Drag::PartDial`] because the two write different things: a part dial
    /// rewrites a generated clip's notes, and this one edits the transform stack the notes are
    /// performed through — on any MIDI clip, played or written.
    #[allow(dead_code)]
    PerformDial {
        /// Clip whose stack is being edited.
        clip: ClipId,
        /// Which dial.
        dial: crate::ui::performance::PerformDial,
        /// Where the bar was when the drag began, from 0 to 1.
        start_fraction: f32,
        /// Pointer x when the drag began.
        start_x: Pixels,
    },
    /// Moving one of a layer's shape sliders.
    LayerDial {
        /// The layer whose shape is being edited.
        track: TrackId,
        /// Which slider.
        dial: crate::ui::layer::LayerDial,
        /// Where the bar was when the drag began, from 0 to 1.
        start_fraction: f32,
        /// Pointer x when the drag began.
        start_x: Pixels,
    },
    /// Dragging the time-zoom slider.
    TimeZoom {
        /// Which time axis the slider zooms.
        surface: TimeSurface,
        /// Slider position when the drag began, from 0 to 1.
        start_fraction: f32,
        /// Pointer x when the drag began.
        start_x: Pixels,
    },
    /// Dragging the track grid's tile-size slider.
    TrackGridZoom {
        /// Slider position when the drag began, from 0 to 1.
        start_fraction: f32,
        /// Pointer x when the drag began.
        start_x: Pixels,
    },
    /// Dragging the tempo readout.
    Tempo {
        /// Where the playhead sat when the drag began. The gesture turns the tempo of the
        /// stretch this falls in, held fixed so a drag during playback does not slide onto
        /// the next tempo change mid-gesture.
        at: Ticks,
        /// Tempo when the drag began.
        start_bpm: f64,
        /// Pointer x when the drag began.
        start_x: Pixels,
    },
    /// Sweeping a rectangle to select what it covers.
    RubberBand {
        /// Which surface is being swept.
        surface: BandSurface,
        /// Where the sweep began, in window coordinates.
        anchor: Point<Pixels>,
        /// Where the pointer is now, in window coordinates.
        current: Point<Pixels>,
        /// What was selected before the sweep started, kept so a shift-drag can add to it.
        base_notes: BTreeSet<usize>,
        /// Clips selected before the sweep started.
        base_clips: BTreeSet<ClipId>,
        /// Primary clip before the sweep started; it must not drift with intermediate results.
        primary_clip: Option<ClipId>,
    },
    /// Dragging the divider between a dock and the arrangement.
    ResizeDock {
        /// Which dock is being resized.
        dock: Dock,
        /// Where the pointer was when the drag began: x for a side dock, y for the bottom one.
        start: Pixels,
        /// How large the dock was then — a width or a height, the same way round.
        start_size: Pixels,
    },
    /// Dragging the divider between the track headers and the timeline.
    ResizeHeaders {
        /// Pointer x when the drag began.
        start_x: Pixels,
        /// Column width when the drag began.
        start_width: Pixels,
    },
    /// Dragging the bottom edge of a track's header to make its lane taller or shorter.
    ///
    /// The one resize gesture in the window that is an *edit*: a lane's height is stored in the
    /// document beside its name and its colour, so it is undoable and it makes the project dirty.
    /// A dock's width is a property of the window and is not.
    ResizeTrack {
        /// Track whose lane is being resized.
        track: TrackId,
        /// Pointer y when the drag began.
        start_y: Pixels,
        /// The lane's height then. Absolute rather than accumulated, so a pointer that ran past
        /// the floor and came back finds the lane where it left it.
        start_height: f32,
    },
}

impl Drag {
    /// The edit this gesture records, or `None` when it changes no document state.
    fn edit(&self) -> Option<Edit> {
        match self {
            Drag::Playhead | Drag::RollPlayhead => None,
            // Where a panel is looking is not something to undo.
            Drag::PanelScroll { .. } => None,
            Drag::LoopRegion { .. } => Some(Edit::SetLoopRegion),
            Drag::ClipMove { .. } => Some(Edit::MoveClip),
            Drag::TrackReorder { .. } => Some(Edit::MoveTrack),
            Drag::EffectReorder { .. } => Some(Edit::ReorderEffects),
            Drag::ClipResize { .. } => Some(Edit::ResizeClip),
            Drag::ClipLoop { .. } => Some(Edit::LoopClip),
            Drag::ClipFade { .. } => Some(Edit::SetClipFade),
            Drag::AutomationPoint { target, .. } => Some(Edit::WriteAutomation(*target)),
            Drag::CurvePoint { clip, which, .. } => Some(Edit::write_curve(*which, *clip)),
            Drag::NoteMove { .. } => Some(Edit::MoveNotes),
            Drag::DrumPaint { erase, .. } => Some(if *erase {
                Edit::DeleteNotes
            } else {
                Edit::AddNote
            }),
            Drag::DrumLaneReorder { .. } => Some(Edit::SetDrumAssignment),
            Drag::NoteCopy { pressed_at, .. } => {
                pressed_at.is_none().then_some(Edit::DuplicateNotes)
            }
            Drag::NoteResize { .. } => Some(Edit::ResizeNote),
            Drag::NoteVelocity { .. } => Some(Edit::SetNoteVelocity),
            Drag::PhonemeDuration {
                clip,
                index,
                phoneme,
                ..
            } => Some(Edit::SetPhonemeDuration(*clip, *index, *phoneme)),
            Drag::GlissandoPoint { .. } => Some(Edit::SetGlissando),
            Drag::Ornament {
                clip,
                index,
                handle,
            } => Some(match handle {
                OrnamentHandle::Scoop => Edit::SetScoop(*clip, *index),
                OrnamentHandle::Fall => Edit::SetFall(*clip, *index),
                OrnamentHandle::Vibrato => Edit::SetVibrato(*clip, *index),
            }),
            Drag::Param { target, .. } | Drag::Knob { target, .. } => {
                Some(Edit::AdjustParameter(*target))
            }
            // The decay corner moves two parameters and this names one of them. The undo step is
            // one either way — the whole drag is a transaction — so this only decides the label.
            Drag::EnvelopeHandle { target, .. } => Some(Edit::AdjustParameter(*target)),
            // The same arrangement: a node moves a frequency and a gain, and this names the one
            // it always moves.
            Drag::EqNode { target, .. } => Some(Edit::AdjustParameter(*target)),
            // Two parameters again, filed under the one the sideways axis moves.
            Drag::SynthPlot { target, .. } => Some(Edit::AdjustParameter(*target)),
            // One undo step for the whole sweep, and the same label the right-click menu's
            // "Write It Again" uses — moving a dial is writing the part again with one thing
            // changed, and a stack full of "Adjusted parameter" would say nothing about which.
            Drag::PartDial { .. } | Drag::PartPad { .. } | Drag::DrumVoiceDial { .. } => {
                Some(Edit::GenerateClip)
            }
            // One step for the sweep, named for the clip whose performance it shapes.
            Drag::PerformDial { clip, .. }
            | Drag::PerformanceReorder { clip, .. }
            | Drag::PerformanceParam { clip, .. } => Some(Edit::SetClipTransforms(*clip)),
            // One step for the sweep, as every other slider is.
            Drag::LayerDial { .. } => Some(Edit::SetLayerShape),
            // undo stack until Write is pressed.
            Drag::Tempo { at, .. } => Some(Edit::ChangeTempo(*at)),
            // Selecting is not an edit; it changes what a later edit will act on.
            Drag::RubberBand { .. } => None,
            // Listening changes nothing at all.
            Drag::AuditionHarmony => None,
            Drag::HarmonyChord { .. } => Some(Edit::MoveChord),
            Drag::SectionLabel { .. } => Some(Edit::MoveSection),
            Drag::LyricLine { .. } => Some(Edit::MoveLyricLine),
            Drag::Comment { .. } => Some(Edit::MoveComment),
            Drag::DynamicMark { .. } => Some(Edit::SetDynamics),
            // How far in the view is zoomed is a property of the window, like a panel's width.
            Drag::TimeZoom { .. } | Drag::TrackGridZoom { .. } => None,
            // Panel and window geometry is a property of the window, not the document: resizing
            // a panel or moving the plugin editor is not an edit and must never land on the undo
            // stack.
            Drag::ResizeDock { .. } | Drag::ResizeHeaders { .. } => None,
            // The exception among the resizes, and the reason is where the number is kept: a
            // lane's height is a field of the track, so it travels with the project and belongs
            // on the stack with everything else about that track.
            Drag::ResizeTrack { .. } => Some(Edit::SetTrackHeight),
        }
    }

    /// Clips whose move crossed the drag threshold and may therefore create landing joins.
    fn completed_clip_move(&self) -> Option<&[(ClipId, Ticks)]> {
        match self {
            Drag::ClipMove {
                origins,
                pressed_at: None,
                ..
            } => Some(origins),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_build_never_offers_persistent_recovery_entries() {
        assert!(startup_recoveries().is_empty());
    }

    #[test]
    fn a_window_waiting_for_play_does_not_claim_there_is_no_output() {
        let silent = auris_session::AudioStatus {
            host: None,
            buffer_frames: None,
            device: "none".into(),
            running: false,
            sample_rate: 48_000.0,
            channels: 2,
            gpu: None,
        };
        let waiting = audio_line(&silent, true, Language::English);
        assert!(waiting.starts_with(Key::AudioWaitsForPlay.get(Language::English)));
        let missing = audio_line(&silent, false, Language::English);
        assert!(missing.starts_with(Key::NoAudioOutput.get(Language::English)));
    }

    #[test]
    fn a_clip_click_is_not_a_completed_move() {
        let drag = |pressed_at| Drag::ClipMove {
            clip: ClipId(1),
            grab_offset: Ticks::ZERO,
            origins: vec![(ClipId(1), Ticks::ZERO)],
            origin_lanes: vec![(ClipId(1), TrackId(1))],
            grab_track: TrackId(1),
            pressed_at,
        };
        assert!(
            drag(Some(point(px(10.0), px(10.0))))
                .completed_clip_move()
                .is_none()
        );
        assert!(drag(None).completed_clip_move().is_some());
    }

    #[test]
    fn every_pane_has_its_own_place_in_the_tab_order() {
        // Two stops on one index leaves the order between them down to which was painted first,
        // and the panels are not painted in the order the eye reads them.
        let mut seen = BTreeSet::new();
        for pane in Pane::ALL {
            assert!(
                seen.insert(pane.tab_index()),
                "{pane:?} shares an index with another panel"
            );
            assert!(
                pane.tab_index() > 0,
                "{pane:?} collides with the window's own handle at zero"
            );
        }
        // And the numbering follows the declaration, which is the order Tab should walk them in.
        let indices: Vec<isize> = Pane::ALL.iter().map(|pane| pane.tab_index()).collect();
        let mut sorted = indices.clone();
        sorted.sort_unstable();
        assert_eq!(indices, sorted);
    }

    #[test]
    fn the_disk_is_followed_while_clean_and_offered_while_dirty() {
        use ExternalChange::*;
        // Nothing happened, nothing happens.
        assert_eq!(external_change_action(false, false, false), Nothing);
        assert_eq!(external_change_action(false, true, false), Nothing);
        // A clean window follows the disk silently — nothing of the person's is at stake.
        assert_eq!(external_change_action(true, false, false), Reload);
        // Unsaved work makes it a choice, put up once and then left standing.
        assert_eq!(external_change_action(true, true, false), Offer);
        assert_eq!(external_change_action(true, true, true), Nothing);
        // A manual save takes the file back, and the stale offer comes down with it.
        assert_eq!(external_change_action(false, false, true), Withdraw);
        assert_eq!(external_change_action(false, true, true), Withdraw);
        // The offer stood, the person undid their way back to clean: the disk still wins.
        assert_eq!(external_change_action(true, false, true), Reload);
    }

    #[test]
    fn the_input_meter_rises_at_once_and_falls_at_the_rate_the_others_do() {
        // A louder peak is taken whole: a meter that eased up to a transient would show it at
        // the wrong height, which for the one number somebody is setting a level by is the whole
        // failure.
        assert_eq!(fallen_peak(0.1, 0.9, REPAINT_INTERVAL), 0.9);

        // And a tick that heard nothing falls rather than dropping out. One second of silence is
        // one fall of the engine's own rate, which is 20 dB — a tenth of the amplitude.
        let mut held = 1.0;
        let ticks = (1.0 / REPAINT_INTERVAL.as_secs_f32()).round() as usize;
        for _ in 0..ticks {
            held = fallen_peak(held, 0.0, REPAINT_INTERVAL);
        }
        // Slack because the fall is a product of `ticks` roundings of an f32, and because
        // `REPAINT_INTERVAL` does not divide a second evenly.
        assert!(
            (held - 0.1).abs() < 0.01,
            "a second of silence should fall 20 dB, reached {held}"
        );

        // Silence is reached rather than approached: nothing above it, and never below zero.
        assert_eq!(fallen_peak(0.0, 0.0, REPAINT_INTERVAL), 0.0);
    }

    #[test]
    fn the_window_context_says_which_bindings_are_out_of_reach() {
        let plain = window_context(false, false);
        assert!(plain.contains(actions::KEY_CONTEXT));
        assert!(!plain.contains(actions::context::TYPING));

        // Playing keeps every binding except the ones bound outside the typing context, which is
        // what leaves ⌘S and the space bar working with both hands on the letters.
        let playing = window_context(false, true);
        assert!(playing.contains(actions::KEY_CONTEXT));
        assert!(playing.contains(actions::context::TYPING));

        // A sheet beats the keyboard, and takes the window's own context with it: a rename field
        // needs `a` to be an `a` rather than either a C or the inspector.
        for playing in [false, true] {
            let claimed = window_context(true, playing);
            assert!(claimed.contains(actions::context::PROMPT));
            assert!(!claimed.contains(actions::KEY_CONTEXT));
            assert!(!claimed.contains(actions::context::TYPING));
        }
    }

    #[test]
    fn sweeping_a_progression_strikes_each_chord_once() {
        // One gesture across four bars of chords, as a sequence of pointer moves. What must come
        // out is one strike per chord — not one per pixel, which is what a check for "is this
        // already sounding" is the only thing preventing.
        let c = [48u8, 60, 64, 67];
        let g = [43u8, 55, 59, 62];

        assert_eq!(audition_for(None, &c), Audition::Strike, "the first press");
        assert_eq!(audition_for(Some(&c), &c), Audition::Hold, "still on C");
        assert_eq!(audition_for(Some(&c), &g), Audition::Strike, "onto G");

        // Off the end of the written chords, and back on again.
        assert_eq!(audition_for(Some(&g), &[]), Audition::Silence);
        assert_eq!(audition_for(None, &[]), Audition::Silence, "already quiet");
        assert_eq!(audition_for(None, &g), Audition::Strike);
    }

    #[test]
    fn pressing_the_same_chord_again_sounds_it_again() {
        // Two separate presses on one chord, which is a different thing from a sweep that never
        // left it: the button coming up releases the notes, so the second press finds silence.
        let c = [48u8, 60, 64, 67];
        assert_eq!(audition_for(Some(&c), &c), Audition::Hold);
        assert_eq!(
            audition_for(None, &c),
            Audition::Strike,
            "after the release"
        );
    }

    #[test]
    fn resizing_a_dock_is_never_an_edit() {
        // It belongs in the arm that records nothing. A variant that fell through to a document
        // edit would open a session transaction and land on the undo stack, so pressing undo
        // after dragging a divider would lose the last real change instead.
        assert!(
            Drag::ResizeDock {
                dock: Dock::Left,
                start: px(0.0),
                start_size: px(0.0)
            }
            .edit()
            .is_none()
        );
    }

    fn export_state() -> ExportState {
        ExportState {
            path: std::path::PathBuf::from("Song.wav"),
            progress: Arc::new(AtomicU32::new(0.4f32.to_bits())),
            result: None,
            cancel: Arc::new(AtomicBool::new(false)),
            window: None,
        }
    }

    #[test]
    fn a_stopped_export_is_neither_a_success_nor_a_failure() {
        let mut export = export_state();
        assert_eq!(export.outcome(), ExportOutcome::Running);

        // The press, before the render has noticed it. Still running, and the overlay says so.
        export.cancel();
        assert_eq!(export.outcome(), ExportOutcome::Running);
        assert!(export.cancelling());

        // And the render comes back. A cancellation is reported as an `Ok` message — it did
        // what was asked — so the flag is the only thing that can tell this from a written file.
        export.result = Some(Ok("stopped".to_string()));
        assert_eq!(export.outcome(), ExportOutcome::Stopped);
        assert!(!export.cancelling(), "there is nothing left to wait for");
    }

    #[test]
    fn an_export_that_finished_or_broke_says_which() {
        let mut written = export_state();
        written.result = Some(Ok("wrote Song.wav".to_string()));
        assert_eq!(written.outcome(), ExportOutcome::Wrote);

        let mut broken = export_state();
        broken.result = Some(Err("the disk is full".to_string()));
        assert_eq!(broken.outcome(), ExportOutcome::Failed);
        // Even one that was also cancelled: whatever the flag says, a render that came back an
        // error broke, and the bar is red rather than quiet.
        broken.cancel();
        assert_eq!(broken.outcome(), ExportOutcome::Failed);
    }

    #[test]
    fn a_primary_clip_outside_a_band_joins_the_selection() {
        let primary = ClipId(9);
        let mut clips = BTreeSet::from([ClipId(2), ClipId(3)]);
        assert_eq!(
            selection_with_primary(&mut clips, Some(primary)),
            Some(primary)
        );
        assert_eq!(clips, BTreeSet::from([ClipId(2), ClipId(3), primary]));
    }
}

/// Where an export has got to.
///
/// Three endings rather than two. A render that was stopped on purpose is neither a success nor
/// a failure, and the overlay used to have no way to say so: filling the bar to the end would
/// claim a file that was never written, and painting it red would send somebody looking for a
/// fault they caused themselves. It stops where it got to, in the quiet colour.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExportOutcome {
    /// Still rendering.
    Running,
    /// The file was written.
    Wrote,
    /// Stopped part way, at somebody's asking. No file.
    Stopped,
    /// It broke.
    Failed,
}

pub(crate) use crate::ui::audio_export_ui::AudioExportTarget;

/// Choices being edited before an audio export starts.
///
/// Kept separate from saved preferences until Export is pressed, so cancelling the dialog is a
/// true cancellation rather than a settings change with no file at the end of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExportDialog {
    /// What will be written after the choices are confirmed.
    pub target: AudioExportTarget,
    /// The tentative audio choices shown in the dialog.
    pub settings: ExportPreferences,
    /// Whether the mix is written as its lead-in and one warm cycle, with loop points: `None`
    /// when the song does not loop (looping off, or a cycle region short of the music), so it
    /// cannot be. Not a preference: it belongs to this song, so it starts off every time.
    pub intro_loop: Option<bool>,
}

impl ExportDialog {
    /// Whether the dialog shows the intro-and-loop choice: on a mix, in a format that carries
    /// loop points.
    pub(crate) fn offers_intro_loop(&self) -> bool {
        self.target.offers_intro_loop(self.settings.format)
    }

    /// Whether the export will be written as an intro and loop.
    pub(crate) fn writes_intro_loop(&self) -> bool {
        self.offers_intro_loop() && self.intro_loop == Some(true)
    }
}

/// Progress of a running export.
///
/// The render runs on a background thread, so progress travels through an atomic the UI polls
/// on its repaint tick rather than through a channel that would need draining.
#[derive(Clone, Debug)]
pub struct ExportState {
    /// Where the file is being written.
    pub path: PathBuf,
    /// Completion from 0.0 to 1.0, stored as `f32` bits.
    pub progress: Arc<AtomicU32>,
    /// Set once the render finishes, successfully or not.
    pub result: Option<Result<String, String>>,
    /// Raised when the render should stop; it is read between blocks.
    ///
    /// Shared with the background thread rather than sent to it. A channel would want a receiver
    /// somewhere in the render loop, and what the loop actually asks is a question with a
    /// one-word answer.
    pub cancel: Arc<AtomicBool>,
    /// The utility window the export was started from, which keeps the progress and its Cancel
    /// whichever window the pointer has moved to since.
    ///
    /// The overlay otherwise follows the window that last took input, so a video export started
    /// from its own window lost its progress, and its only way to be stopped, from that window
    /// the moment the arrangement behind it was clicked.
    pub window: Option<gpui::WindowId>,
}

impl ExportState {
    /// Completion from 0.0 to 1.0.
    pub fn fraction(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    /// Asks the render to stop at the end of its current block.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Whether stopping has been asked for and has not happened yet.
    ///
    /// What the button reads while the current block finishes. Without it the overlay looks
    /// exactly as it did before the press, for as long as a block takes.
    pub fn cancelling(&self) -> bool {
        self.result.is_none() && self.cancel.load(Ordering::Relaxed)
    }

    /// Where the export has got to.
    ///
    /// The cancel flag rather than the result decides between [`ExportOutcome::Wrote`] and
    /// [`ExportOutcome::Stopped`], because a stopped render comes back as an `Ok` message: it
    /// did what was asked of it, and the message says so.
    pub fn outcome(&self) -> ExportOutcome {
        match (&self.result, self.cancel.load(Ordering::Relaxed)) {
            (None, _) => ExportOutcome::Running,
            (Some(Err(_)), _) => ExportOutcome::Failed,
            (Some(Ok(_)), true) => ExportOutcome::Stopped,
            (Some(Ok(_)), false) => ExportOutcome::Wrote,
        }
    }
}

/// One background sing keeping a take abreast of its notes.
///
/// Started by the repaint timer once the document has held still, never by a person — the
/// person's render is [`ExportState`] and the overlay. This one stays out of the way: no
/// overlay, no stop button, just the header badge saying the voice is at work. Cancelled
/// between chunks whenever the text it is rendering stops being the text on the screen.
pub struct AutoSing {
    /// The track being rendered.
    pub track: TrackId,
    /// The fingerprint of the text under render, to notice an edit outdating it midway.
    pub fingerprint: u64,
    /// Raised to stop the render between chunks.
    pub cancel: Arc<AtomicBool>,
    /// The revision the staleness check last ran under, so it runs once per edit rather
    /// than once per frame.
    pub checked: u64,
}

pub(crate) use crate::ui::singer_schedule::SingerFailure;

/// A sung pitch contour: one run of (tick, fractional MIDI pitch) points per voiced span.
///
/// Split at silences so a rest is a gap in the drawn line rather than a dive to nowhere,
/// and in fractional pitch so a bend curve reads as the slide it is.
pub type PitchContour = Vec<Vec<(Ticks, f32)>>;

use crate::ui::roll_singing::PhonemeSpan;

/// A singer track's sung pitch and phoneme cuts, folded for drawing.
///
/// Geometry and take freshness are cached together against the session revision: sampling
/// frames and comparing a take walk the whole track, and the roll asks thirty times a second.
pub struct SungGeometry {
    /// The pitch the voice sings, one run per voiced span.
    ///
    /// A backend that predicts its own pitch is drawn from its current take, and is empty until
    /// that take is rendered and while it is stale; one that is fed the host's pitch is drawn from
    /// the frames it is fed, since that curve is what it sings.
    pub contour: PitchContour,
    /// The phoneme segmentation, silence dropped.
    pub phonemes: Vec<PhonemeSpan>,
}

/// The address a rendered preview note is cached under.
///
/// Resolving an asset reference is lexical, without filesystem access. A display name cannot
/// identify the model or its speaker: two tracks may share a name while singing different voices.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SungPreviewKey {
    /// The resolved voice entry file.
    pub voice: std::path::PathBuf,
    /// The chosen speaker, or the model's first speaker.
    pub speaker: Option<String>,
    /// The take's pinned random choice.
    pub seed: u64,
    /// The auditioned MIDI pitch.
    pub pitch: u8,
    /// The pronunciation of this note.
    pub phonemes: Vec<String>,
}

/// One preview note the audition path has asked for and the model has not sung yet.
///
/// Written by the audition path, read by the repaint timer's poll: a pointer handler has no
/// executor in hand to spawn a render from, so the wish waits — at most one frame — for the
/// poll to pick it up. Overwritten freely: a drag sweeping pitches wants the newest note,
/// not a queue of everywhere it has been.
pub struct SungPreviewWish {
    /// The singer track that will play the render.
    pub track: TrackId,
    /// The cache address of the render.
    pub key: SungPreviewKey,
}

/// One cell per curve strip the roll has drawn, shared with the closures that paint them.
type CurveBounds = Rc<RefCell<HashMap<ClipCurve, Rc<Cell<Option<Bounds<Pixels>>>>>>>;

/// Where each canvas was actually drawn last frame.
///
/// Hit tests used to re-derive these rectangles from the window size and the `Metrics`
/// constants, which is only correct while the flex tree lays out exactly as assumed — a short
/// window, or a one-pixel border nobody accounted for, silently moved every click. Recording
/// what was painted removes the whole class: the pointer is compared against the same geometry
/// the user saw.
///
/// `Rc<Cell<_>>` because the paint closures are `'static` and run on the UI thread, so they
/// cannot borrow the view.
#[derive(Clone, Default)]
pub struct CanvasBounds {
    /// The bar ruler above the arrangement.
    pub ruler: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The section strip between the ruler and the harmony.
    pub structure: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The chord strip between the structure lane and the clip lanes.
    pub harmony: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The lyrics strip under the harmony.
    pub lyrics: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The arrangement's clip lanes.
    pub lanes: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The piano roll's note grid.
    pub roll: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where each panel's scrollbar was drawn, keyed by
    /// [`ScrollPanel::index`](crate::ui::scrollbars::ScrollPanel::index).
    ///
    /// Reached through [`CanvasBounds::scrollbar`] rather than directly, so that the one place
    /// the array is indexed is the one place a panel is turned into a slot.
    scrollbars: [Rc<Cell<Option<Bounds<Pixels>>>>; crate::ui::scrollbars::ScrollPanel::COUNT],
    /// The envelope graph in the open plugin window.
    pub envelope: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The equalizer's graph in the open plugin window, above the strip of frequency numbers.
    pub analyser: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The curve strips under the piano roll, one cell per strip that has been drawn.
    ///
    /// A map rather than a field each, because which strips exist is now the user's: the bend, and
    /// a lane for any controller they have opened. Cells are kept once made — there are at most a
    /// hundred and twenty-nine of them, they are a machine word each, and a lane closed and
    /// reopened wants the rectangle it had.
    curves: CurveBounds,
    /// Where labels that can be edited in place were painted, for an inline prompt to cover.
    pub spots: atelier::SpotBook,
}

impl CanvasBounds {
    /// Where a panel's scrollbar was drawn.
    pub(crate) fn scrollbar(
        &self,
        panel: crate::ui::scrollbars::ScrollPanel,
    ) -> Rc<Cell<Option<Bounds<Pixels>>>> {
        Rc::clone(&self.scrollbars[panel.index()])
    }

    /// Where one of the roll's curve strips was painted.
    ///
    /// Asking about a strip that has never been drawn hands back an empty cell rather than
    /// nothing: the caller is either about to paint into it or about to find it empty, and both of
    /// those are the same code as for a strip that is merely off screen.
    pub fn curve(&self, which: ClipCurve) -> Rc<Cell<Option<Bounds<Pixels>>>> {
        Rc::clone(self.curves.borrow_mut().entry(which).or_default())
    }
}

/// Waveform peaks keyed by audio source, shared by every lane in a frame.
pub type WaveformMap = std::collections::HashMap<SourceId, Arc<WaveformPeaks>>;

/// One cancellable filesystem or render command executing away from the GPUI thread.
pub(crate) struct BackgroundCommandState {
    /// Monotonic identity used to discard a result after cancellation or replacement.
    pub(crate) id: u64,
    /// Localized work description drawn beside the status line.
    pub(crate) label: String,
    /// Measured fraction as `f32` bits, or `None` for indeterminate work.
    pub(crate) progress: Option<Arc<std::sync::atomic::AtomicU32>>,
    /// Cooperative cancellation observed between files or render blocks.
    pub(crate) cancelled: Arc<std::sync::atomic::AtomicBool>,
}

/// The one quiet recovery write in flight between repaint ticks.
pub(crate) struct AutosaveTaskState {
    /// Monotonic identity used to ignore an older worker handoff.
    pub(crate) id: u64,
    /// Cooperative stop flag shared with the filesystem worker.
    pub(crate) cancelled: Arc<std::sync::atomic::AtomicBool>,
}

/// One quiet external-change check executing away from the GPUI thread.
pub(crate) struct DiskWatchTaskState {
    /// Monotonic identity used to discard an older worker handoff.
    pub(crate) id: u64,
    /// Cooperative stop flag checked between streamed file chunks.
    pub(crate) cancelled: Arc<std::sync::atomic::AtomicBool>,
}

/// Latch state for feeding an open chord prompt from a MIDI keyboard.
///
/// Tracks the highest simultaneous note count seen during the current press gesture so releasing
/// keys one by one never overwrites a detected four-note chord with a partial triad or dyad.
#[derive(Default, Debug, Clone)]
pub(crate) struct MidiChordLatch {
    /// Highest simultaneous note count seen in the current gesture.
    pub(crate) peak_notes: usize,
    /// Last chord symbol written into the open prompt.
    pub(crate) last_written: Option<String>,
}

impl MidiChordLatch {
    /// Clears the latch after all keys have been released.
    pub(crate) fn reset(&mut self) {
        self.peak_notes = 0;
        self.last_written = None;
    }

    /// Resets the latch when a new prompt opens; if keys are already held, requires either
    /// releasing them or adding another note before overwriting the initial text.
    pub(crate) fn reset_with_held(&mut self, held_notes: usize) {
        self.peak_notes = if held_notes > 0 { held_notes + 1 } else { 0 };
        self.last_written = None;
    }
}

/// One project tab, its session and its editing state.
pub struct AurisApp {
    /// Whether this owner edits a conversational note reference rather than a song.
    pub(crate) reference_editor: bool,
    pub(crate) project_tabs: Option<gpui::WeakEntity<crate::project_tabs::ProjectTabs>>,
    pub(crate) tab_bar_height: Pixels,
    pub(crate) pending_audition: Option<crate::project_windows::AuditionRequest>,
    pub(crate) opening_project: Option<std::path::PathBuf>,
    /// Counts the documents a plugin relink was started for, so a search that finishes after
    /// another project has been opened writes nothing into it.
    pub(crate) plugin_relink_generation: u64,
    pub(crate) project_chooser: Option<crate::ui::project_chooser::ProjectChooser>,
    pub(crate) project_window: Option<gpui::WindowId>,
    /// The document, the engine and every command that touches them.
    pub(crate) session: Session,

    pub(crate) theme: Theme,
    /// Persistent appearance choices, including palettes created in the settings window.
    pub(crate) appearance: Appearance,
    /// The arrangement's time axis: the ruler, the lanes and the strips above them.
    pub(crate) timeline: TimelineView,
    /// Whether the timeline keeps the playhead in view during playback, or a scroll has
    /// released it.
    pub(crate) playhead_follow: atelier::Follow,
    /// The clip editor's time axis — the piano roll, the drum editor and their lanes — zoomed
    /// and scrolled apart from the arrangement's, the way Logic's editors are: a phrase is
    /// edited close up while the song stays laid out whole above it. Which one a wheel or a
    /// zoom command turns is decided by where the pointer is; see [`TimeSurface`].
    pub(crate) roll_timeline: TimelineView,
    /// [`Self::playhead_follow`] for the editor's axis, which pages on its own.
    pub(crate) roll_follow: atelier::Follow,
    /// The clip the editor last brought into view, so a newly chosen clip off its screen is
    /// scrolled to once, and a press on the clip next door (already on screen) moves nothing.
    pub(crate) roll_revealed: Option<ClipId>,
    /// Fractional time-signature wheel notches carried between precise-scroll events.
    pub(crate) signature_scroll_remainder: f32,
    pub(crate) pitch: PitchView,
    /// The drum editor's independent row scrolling and MIDI-address visibility.
    pub(crate) drum_editor: crate::ui::drum_editor::DrumEditorState,
    /// The piano roll's event list: where it is scrolled, and its selected curve row.
    pub(crate) event_list: crate::ui::event_list::EventListState,
    pub(crate) selected_track: Option<TrackId>,
    /// Monitor dropouts already reported, so the frame loop says something once per new gap
    /// rather than thirty times a second for as long as the count stands.
    pub(crate) monitor_gaps: u64,
    /// The clip the editors point at. Always a member of [`Self::selected_clips`].
    pub(crate) selected_clip: Option<ClipId>,
    /// Every selected clip. Edits act on all of them; the piano roll edits the primary one.
    pub(crate) selected_clips: BTreeSet<ClipId>,
    pub(crate) selected_notes: BTreeSet<usize>,
    /// Duration reused by the next piano-roll note; absent until a note is handled.
    pub(crate) last_note_length: Option<Ticks>,
    /// Which tool the piano roll has in hand.
    ///
    /// Deliberately not a setting: a tool is a mode, and a mode the application remembers is a
    /// mode the user comes back to having forgotten. The roll opens holding the pointer every
    /// time, and the strip in its header says which one is in hand.
    pub(crate) tool: RollTool,
    pub(crate) score_layer: ScoreLayer,
    pub(crate) score_preview: Option<ScorePreview>,
    pub(crate) performance_details: [bool; 4],
    /// Techniques added to a clip from the performance section's menu, drawn even at zero.
    pub(crate) performance_added: Vec<(ClipId, crate::ui::techniques::Technique)>,
    pub(crate) drag: Option<Drag>,
    /// Where each panel is docked, which of them are showing, and how large each dock is.
    pub(crate) panels: PanelLayout,
    pub(crate) status: String,
    /// Long-running ordinary commands, kept visible and cancellable in the status bar.
    pub(crate) background_command: Option<BackgroundCommandState>,
    /// Source of stale-result-resistant identities for [`Self::background_command`].
    pub(crate) background_command_generation: u64,
    /// Quiet recovery write currently executing outside GPUI.
    pub(crate) autosave_task: Option<AutosaveTaskState>,
    /// Source of identities for [`Self::autosave_task`].
    pub(crate) autosave_task_generation: u64,
    /// Quiet external-change check currently reading the saved document.
    pub(crate) disk_watch_task: Option<DiskWatchTaskState>,
    /// Source of identities for [`Self::disk_watch_task`].
    pub(crate) disk_watch_task_generation: u64,
    /// A first-launch library download, reported separately from command feedback.
    pub(crate) soundfont_download: Option<crate::startup_soundfonts::SoundFontDownload>,
    /// Audio-export choices being edited before the destination picker opens.
    pub(crate) export_dialog: Option<ExportDialog>,
    pub(crate) clip_processor: Option<crate::ui::audio_process_ui::ClipProcessor>,
    /// Keeps the focused group of export settings visible in short windows.
    pub(crate) export_scroll: gpui::ScrollHandle,
    pub(crate) export: Option<ExportState>,
    /// Each singer track's take freshness, cached under the document revision it was read at.
    ///
    /// The repaint timer redraws thirty times a second and the freshness question renders a
    /// track's frames to answer; cached against [`Session::revision`](auris_session::session::Session::revision),
    /// it is asked once per edit instead. See [`AurisApp::singer_take_badge`].
    pub(crate) sung_badges: std::collections::HashMap<TrackId, auris_session::SingerTakeState>,
    /// The revision [`Self::sung_badges`] was computed under.
    pub(crate) sung_badges_revision: u64,
    /// The tracks playing every note on the nearest semitone, and the revision that was asked
    /// under: the answer means asking each hosted plugin what it speaks, which is not a question
    /// for thirty repaints a second. See [`AurisApp::track_plays_untuned`].
    pub(crate) untuned_tracks: (u64, Vec<TrackId>),
    /// The background re-render keeping voiced singer tracks abreast of their notes.
    ///
    /// Editing the score is the ask; this is the performer noticing. The repaint timer
    /// watches the revision, waits for [`crate::ui::commands`]'s debounce, and renders
    /// with no overlay — the header badge is the on-screen sign the CPU is spent.
    pub(crate) auto_sing: Option<AutoSing>,
    /// The revision the auto-render debounce last saw, and when it saw it arrive.
    pub(crate) auto_sing_seen: (u64, std::time::Instant),
    /// Failures belong to individual tracks, so one unavailable voice cannot stop the others.
    pub(crate) sung_failures: std::collections::HashMap<TrackId, SingerFailure>,
    /// Explicit requests that also re-render an otherwise current take, such as a changed
    /// VOICEVOX connection saved at the same path.
    pub(crate) sung_retry: BTreeSet<TrackId>,
    /// Live VOICEVOX catalogues, tied to the exact connection and speaker that were queried.
    pub(crate) voicevox_catalogs: std::collections::HashMap<
        TrackId,
        (
            auris_session::VoicevoxConnection,
            auris_session::VoicevoxCatalog,
        ),
    >,
    /// Identifies the latest asynchronous speaker-menu request.
    pub(crate) voicevox_menu_generation: u64,
    /// Bounded artwork cache and the current background image request.
    pub(crate) singer_portraits: crate::ui::singer_portrait::SingerPortraits,
    /// The library's speaker faces, keyed by shelf entry.
    pub(crate) singer_icons: crate::ui::singer_portrait::SingerIcons,
    /// Preview notes the voice has already sung, at the engine's rate.
    ///
    /// What makes dragging a note across pitches instant the second time it passes one.
    /// Cleared when a voice is chosen, and capped in the poll so a long session cannot hoard.
    pub(crate) sung_previews: std::collections::HashMap<SungPreviewKey, Arc<AudioBuffer>>,
    /// Each singer track's drawn geometry — pitch contour and phoneme cuts — cached under
    /// the revision it was read at.
    ///
    /// The frames render walks the whole track and the roll paints thirty times a second —
    /// the same arithmetic as [`Self::sung_badges`], and the same cure.
    pub(crate) sung_geometry: std::collections::HashMap<TrackId, Arc<SungGeometry>>,
    /// The revision [`Self::sung_geometry`] was computed under.
    pub(crate) sung_geometry_revision: u64,
    /// The preview note the audition path wants next, until the poll starts singing it.
    pub(crate) sung_preview_wish: Option<SungPreviewWish>,
    /// Whether a preview render is on the background executor right now.
    pub(crate) sung_preview_rendering: bool,
    /// Per-track acoustic measurements and the serial background probe queue.
    pub(crate) drum_analysis: crate::ui::drums::DrumAnalysisState,
    /// Whether the dedicated analysis panel is open.
    pub(crate) analysis_panel: bool,
    /// The music linter's findings and its two schedules.
    pub(crate) lint: crate::ui::lint::LintState,
    /// CPU music-analysis jobs and their unapplied draft.
    pub(crate) music_analysis: crate::ui::music_analysis::MusicAnalysisState,
    pub(crate) visualizer: crate::ui::visualizer::VisualizerState,
    /// The note-roll video window: whether it is open, its preview and what ffmpeg was found.
    pub(crate) video_export: crate::ui::video_export::VideoExportState,
    pub(crate) physical_view: crate::ui::physical_model::PhysicalView,
    /// Live state for the dedicated Prism synthesiser window.
    pub(crate) prism_view: crate::ui::prism_ui::PrismView,
    /// The live picture of a resonating effect's strings or body.
    pub(crate) resonance_view: crate::ui::resonance_view::ResonanceView,
    pub(crate) track_grid: crate::ui::track_grid::TrackGrid,
    pub(crate) timbre_map: crate::ui::timbre_map::TimbreMapState,
    pub(crate) voice_map: crate::ui::voice_map::VoiceMapState,
    pub(crate) drum_map: crate::ui::drum_map::DrumMapState,
    /// Invalidates results started before a voice or its connection settings changed.
    pub(crate) sung_preview_generation: u64,
    /// Drum maps remembered per sound source and copied into each project that uses them.
    pub(crate) drum_maps: auris_session::DrumMapBook,
    /// Installation-wide saved sounds offered by the library.
    pub(crate) sounds: auris_session::SoundBook,
    /// A loading failure shown without replacing the existing library file.
    pub(crate) sound_library_error: Option<String>,
    /// Notes currently sounding because the user is holding a key, dragging one, or pressing a
    /// chord on the harmony lane.
    pub(crate) auditioning: Option<(TrackId, Vec<u8>)>,
    /// The last phrase requested by a multi-note drag, used to avoid restarting identical moves.
    pub(crate) note_selection_preview: Option<auris_session::NoteSelectionPreview>,
    /// Keyboard focus target, so the action bindings reach this view.
    pub(crate) focus: FocusHandle,
    /// Focus target owned by the contextual-menu overlay while it is open.
    ///
    /// Keeping this separate from the document root lets a menu command move focus to another
    /// pane without the overlay teardown mistaking that intentional move for a lost menu focus.
    pub(crate) menu_focus: FocusHandle,
    /// The inputs an inline prompt is typed into, Atelier's own rather than the window's handle.
    pub(crate) prompt_input: crate::ui::inline_edit::PromptInput,
    /// A menu's activation release, which must not press the control that regains focus.
    pub(crate) menu_activation: Option<(gpui::WindowId, String)>,
    /// Window whose transport consumed Space, so its release cannot also click a button.
    pub(crate) transport_space_window: Option<gpui::WindowId>,
    /// Stable, focus-trapped keyboard targets for the controls in modal overlays.
    pub(crate) modal_focus: ModalFocus,
    /// Focus handles for the panels, which is what scopes a binding to one of them.
    pub(crate) panes: PaneFocus,
    /// The panel that last held the keyboard, to give it back after a sheet closes.
    pub(crate) last_pane: Pane,
    /// Window height as of the last frame, used only as a fallback before the first paint.
    pub(crate) viewport_height: Pixels,
    pub(crate) transport_height: Pixels,
    /// Width of the arrangement body as of the last frame.
    pub(crate) arrangement_width: Pixels,
    /// Rectangles the canvases were painted into last frame.
    pub(crate) canvas: CanvasBounds,
    /// How far the mixer's strips have been scrolled sideways.
    ///
    /// gpui keeps this for a scrolling container by itself; it is held here as well so that the
    /// scrollbar under the strips can read where the wheel left them and write where a drag puts
    /// them. Without the handle the two would be separate scroll positions that happen to look
    /// alike until somebody used both.
    pub(crate) mixer_scroll: gpui::ScrollHandle,
    /// Graph presentation; the session remains the sole owner of signal routing.
    pub(crate) mixer_canvas: Option<crate::ui::mixer_graph::MixerCanvas>,
    /// Whether the mixer shows signal flow or the console.
    pub(crate) mixer_graph_visible: bool,
    /// The same, for the browser's list of instruments and effects.
    pub(crate) library_scroll: gpui::ScrollHandle,
    /// The same, for the inspector's column of settings.
    pub(crate) inspector_scroll: gpui::ScrollHandle,
    /// Collapsed inspector groups, retained when the selected object changes.
    pub(crate) inspector_collapsed: [bool; 5],
    /// Effect slots currently expanded inline in the inspector.
    pub(crate) expanded_effect_slots: std::collections::HashSet<EffectSlotId>,
    /// Performance slots currently expanded inline in the inspector.
    pub(crate) expanded_performance_slots: std::collections::HashSet<(ClipId, PerformanceSlotId)>,
    /// Tracks whose instrument parameters are currently expanded inline in the inspector.
    pub(crate) expanded_instruments: std::collections::HashSet<TrackId>,
    /// The same, for the log's lines.
    pub(crate) log_scroll: gpui::ScrollHandle,
    /// Where the history panel is scrolled to.
    pub(crate) history_scroll: gpui::ScrollHandle,
    /// The history panel's copy of the version list, its selection and its comparison.
    pub(crate) history: crate::ui::history_panel::HistoryPanel,
    /// The viewport of the open custom menu-bar dropdown.
    ///
    /// Kept beside the menu state so keyboard movement can reveal the highlighted command and
    /// pointer-wheel scrolling survives the repaint that redraws its hover state.
    pub(crate) menu_bar_scroll: gpui::ScrollHandle,
    /// The open right-click menu, if any.
    pub(crate) menu: Option<ContextMenu>,
    /// Trigger focus restored after a contextual menu releases the keyboard.
    pub(crate) menu_focus_return: Option<gpui::FocusHandle>,
    /// Which menu-bar menu is open, on the platforms that draw their own bar.
    pub(crate) menu_bar: Option<OpenMenu>,
    /// Painted bounds of pinned menu categories in the current project title bar.
    pub(crate) menu_title_bounds: crate::ui::menu_bar::MenuTitleBounds,
    /// The open rename sheet, if any.
    pub(crate) prompt: Option<Prompt>,
    /// Notes currently held on a MIDI keyboard, mirrored each tick for live chord display and
    /// chord prompt entry.
    pub(crate) midi_live_notes: Vec<u8>,
    /// Latch state preventing key-release transitions from overwriting a MIDI-entered chord.
    pub(crate) midi_chord_latch: MidiChordLatch,
    /// Background release check, verified download, or an update awaiting application.
    pub(crate) update_phase: crate::ui::updates::UpdatePhase,
    /// Rejects late results from update work that was canceled or superseded.
    pub(crate) update_generation: u64,
    /// Reopen after applying only when the user chose Restart and Update.
    pub(crate) restart_after_update: bool,
    /// Crash-recovery snapshots discovered before this session was created, newest first.
    ///
    /// Discard walks this queue during the current launch. Recover and Cancel stop asking, so
    /// every remaining entry stays on disk for the next launch.
    pub(crate) recovery_queue: VecDeque<RecoverySnapshot>,
    /// The open command palette, if any.
    pub(crate) palette: Option<crate::ui::palette::Palette>,
    /// The open plugin editor, if any.
    pub(crate) plugin_window: Option<crate::ui::plugin_window::PluginWindow>,
    pub(crate) parameter_list: crate::ui::inspector::ParameterListState,
    /// Native utility and detached panel windows sharing this document.
    pub(crate) auxiliary_windows: std::collections::BTreeMap<
        crate::auxiliary_window::Surface,
        WindowHandle<crate::auxiliary_window::AuxiliaryWindow>,
    >,
    /// Detect main-window deactivation without silencing another window's keyboard.
    pub(crate) main_was_active: bool,
    /// Desktop notifications emitted during automated tests.
    #[cfg(test)]
    pub(crate) sent_notifications: Vec<crate::notifications::DesktopNotification>,
    /// Optional focus override for deterministic notification tests.
    #[cfg(test)]
    pub(crate) force_window_unfocused_for_test: Option<bool>,
    /// Window owning transient menus and text-entry overlays.
    pub(crate) event_window: Option<gpui::WindowId>,
    /// Surface to bring forward after its state has been updated.
    pub(crate) raise_auxiliary: Option<crate::auxiliary_window::Surface>,
    /// Native windows scheduled for creation after the current entity update.
    pub(crate) pending_auxiliary: std::collections::BTreeSet<crate::auxiliary_window::Surface>,
    /// Which branches of the library are open.
    pub(crate) library: crate::ui::library::LibraryTree,
    /// A tree row that should be brought into view after search expands it.
    pub(crate) library_reveal: Option<crate::ui::library::Branch>,
    /// The `.clap` files found by the isolated discovery worker, scanned once and kept.
    /// `None` means the first scan has not completed.
    pub(crate) clap_files: Option<Arc<[std::path::PathBuf]>>,
    /// The `.vst3` bundles found by the same lazy worker as CLAP.
    pub(crate) vst3_files: Option<Arc<[std::path::PathBuf]>>,
    /// Cancellation handle for the installed-plugin discovery process, when it is running.
    pub(crate) plugin_discovery_cancel: Option<Arc<AtomicBool>>,
    /// Generation protecting the UI from a result started before plugin paths changed.
    pub(crate) plugin_discovery_generation: u64,
    /// Whether the bounded discovery worker omitted paths after reaching a safety limit.
    pub(crate) plugin_discovery_truncated: bool,
    /// Last discovery failure, kept so rendering does not retry a failing scan every frame.
    pub(crate) plugin_discovery_error: Option<String>,
    /// The voice shelf's rows, scanned once and kept — the [`Self::clap_files`] arrangement,
    /// cleared when a voice folder is added or forgotten or an Engine's singers change.
    pub(crate) voices: Option<Vec<auris_session::ShelfVoice>>,
    /// Incremented whenever the voice library files or searched folders change.
    pub(crate) voice_library_revision: u64,
    /// The singers each shelf VOICEVOX connection's Engine advertised, by connection file.
    pub(crate) voicevox_shelf_catalogs:
        std::collections::HashMap<std::path::PathBuf, crate::ui::voice_shelf::ShelfCatalog>,
    /// Whether a shelf catalogue request is in flight; they go one at a time.
    pub(crate) voicevox_shelf_pending: bool,
    /// Bounded metadata returned after an opened `.clap` file is inspected in a child process.
    /// Empty results are cached too, so a broken plugin is not retried on every repaint.
    pub(crate) clap_contents:
        std::collections::HashMap<std::path::PathBuf, Arc<[auris_session::ClapPluginInfo]>>,
    /// VST3 audio classes cached after isolated inspection of an expanded bundle.
    pub(crate) vst3_contents:
        std::collections::HashMap<std::path::PathBuf, Arc<[auris_session::Vst3PluginInfo]>>,
    /// Native metadata probes currently running in isolated child processes.
    pub(crate) plugin_probe_cancel: std::collections::HashMap<
        (auris_session::PluginFormat, std::path::PathBuf),
        Arc<AtomicBool>,
    >,
    /// Failed probes, distinct from a valid plugin file that exports no supported classes.
    pub(crate) plugin_probe_errors:
        std::collections::HashMap<(auris_session::PluginFormat, std::path::PathBuf), String>,
    /// The title the operating system was last told, so it is only told again on a change.
    pub(crate) titled: String,
    /// Last state handed to the macOS menu bar, so it is rebuilt only when a visible fact changes.
    pub(crate) native_menu_snapshot: Option<(Language, PanelLayout, crate::menu::MenuState)>,
    /// Whether the export destination dialog is open.
    ///
    /// [`Self::export`] is not set until a path comes back, so this is what stops a second
    /// Export while the picker is still up.
    pub(crate) choosing_export: bool,
    /// What a test answers the next export destination dialog with; always empty outside tests.
    pub(crate) scripted_export_destination: Option<PathBuf>,
    /// What the library is being filtered by.
    ///
    /// Always present rather than opened: a browser with twenty rows of plugins and a hundred
    /// and twenty-eight sounds in one font is a list nobody scrolls twice, and a search that has
    /// to be summoned first is one people forget is there.
    pub(crate) library_search: String,
    /// The input the library's query is typed into.
    pub(crate) library_search_input: crate::ui::text_input::MirroredInput,
    /// Whether that field is taking the keyboard.
    pub(crate) library_search_focused: bool,
    /// The input the timbre map's query is typed into.
    pub(crate) timbre_search_input: crate::ui::text_input::MirroredInput,
    /// Desktop embedded CLI terminal tabs inside the Agent panel.
    pub(crate) agent_terminal: crate::ui::agent_terminal::AgentTerminalState,
    /// Whether [`Self::status`] is reporting a failure, so it can be shown as one.
    pub(crate) status_failed: bool,
    /// The open project's path, when it has changed on disk under a window holding unsaved
    /// work — the standing offer behind the status bar's Reload button.
    pub(crate) external_change: Option<PathBuf>,
    /// When the file on disk was last compared against the session, for throttling the
    /// check to well below the repaint rate. `None` before the first look.
    pub(crate) last_disk_watch: Option<std::time::Instant>,
    /// What the input meter is currently reading, as a linear peak.
    ///
    /// Held here rather than asked for while drawing, because `Session::input_peak` forgets what
    /// it hands back: it is a peak-hold, and a second reader would take half the peaks off the
    /// first. It is read exactly once per repaint tick — see [`Self::sample_input_level`] — and
    /// the meter draws this.
    pub(crate) input_level: f32,
    /// Whether the input has touched full scale since the indicator was last cleared.
    pub(crate) input_clipped: bool,
    /// The same reading, one per input channel, for the meter beside an armed track.
    ///
    /// A second buffer rather than a second look at the first: the device-wide peak and the
    /// per-channel peaks are separate accumulators that each reset on read, so both are taken
    /// once per tick and held here for whoever draws them.
    pub(crate) input_levels: Vec<f32>,
    /// Which of those channels have touched full scale since the indicators were last put out.
    pub(crate) input_clips: Vec<bool>,
    /// This tick's per-channel peaks, kept only so that taking them allocates once.
    pub(crate) input_peaks: Vec<f32>,
    /// Which tracks have an automation lane showing, and on which parameter.
    ///
    /// Presentation rather than document: what a lane *holds* is saved, but which one you happen
    /// to have open is a view of it, and the rule is that presentation stays in the frontend. A
    /// track with no entry has its lane closed, which is also what a freshly opened project gets.
    pub(crate) automation_lanes: BTreeMap<TrackId, ParamTarget>,
    /// Tracks displaying source or rendered frequency content in their lanes.
    pub(crate) spectrogram_tracks: std::collections::HashSet<TrackId>,
    /// Source analysis and rendered images, prepared by one background worker at a time.
    pub(crate) spectrograms: crate::ui::spectrogram::SpectrogramCache,
    /// How far the arrangement's lanes are scrolled down, in pixels.
    ///
    /// The headers and the clip canvas both read it, so the two columns cannot slide apart —
    /// which is the whole reason it lives here rather than in either of them.
    pub(crate) lane_scroll: Pixels,

    /// Preferences that outlive the session.
    pub(crate) settings: Settings,
    pub(crate) settings_baseline: std::rc::Rc<std::cell::RefCell<Settings>>,
    /// Language every string in the window is looked up in.
    pub(crate) language: Language,
    /// The user's key bindings.
    pub(crate) keymap: Keymap,
    /// What a click creates and what deletes.
    pub(crate) pointer: PointerGestures,
    /// The settings window, while it is open.
    pub(crate) settings_window: Option<WindowHandle<SettingsWindow>>,
    pub(crate) issue_report_window:
        Option<WindowHandle<crate::issue_report_window::IssueReportWindow>>,
    /// A crash report written since the last one offered, shown on the start screen until it is
    /// reported or dismissed.
    pub(crate) crash_offer: Option<auris_session::diagnostics::CrashReport>,
    /// The rhythm editor; invalidated when the document is replaced.
    pub(crate) rhythm_window: Option<WindowHandle<crate::ui::rhythm_grid::RhythmWindow>>,
    /// The external singing-backend setup window, while it is open.
    pub(crate) voice_setup_window: Option<WindowHandle<VoiceSetupWindow>>,
    /// The key the pointer is holding down on the drawn keyboard, if any.
    pub(crate) clicked_key: Option<&'static str>,

    _repaint: Task<()>,
}

impl Focusable for AurisApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// How the window opens its session, out of what the settings remember.
///
/// `cfg!` rather than `#[cfg]` so both arms compile everywhere, and a free function so the test
/// window opens the same session the real one does. What a test cannot have is the hardware:
/// `cargo test` runs several windows at once in one process, and each of them claiming the
/// machine's output device — or reading two hundred megabytes of shipped SoundFont, or writing an
/// autosave over somebody's project — is three ways for a suite to be about the machine it ran on
/// rather than about the interface.
fn session_options(settings: &Settings) -> SessionOptions {
    let live = !cfg!(test);
    SessionOptions {
        audio_preferences: settings.audio.clone(),
        autosave: settings.autosave && live,
        audio: live,
        audio_suspended: live,
        gpu: live,
        shipped_fonts: live,
        soundfont_library: live.then(|| auris_session::config_dir().join("soundfonts.json")),
        // Off in a test for the library's reason: a suite must not keep presets in the user's
        // configuration, nor read the ones somebody kept there.
        performance_presets: live
            .then(auris_session::performance_presets::PerformancePresetBook::path),
        // Off in a test for the presets' reason: measured ranges are the installation's.
        voice_ranges: live.then(auris_session::voice_ranges::VoiceRangeBook::path),
        voice_timbres: live.then(auris_session::voice_timbres::VoiceTimbreBook::path),
        // Off in a test for the fonts' reason: a checkout with the dictionary fetched would
        // otherwise run a different suite than a CI machine without it.
        shipped_dictionary: live,
        plugin_paths: settings.plugin_paths.clone(),
        ..SessionOptions::default()
    }
}

/// Crash-recovery snapshots that should be offered when a real window starts.
///
/// Tests create sessions and windows concurrently. They neither inspect nor offer a developer's
/// real recovery data: that would make a test run itself look like a crash-recovery decision and
/// could let a simulated click discard work that belongs to another application instance.
fn startup_recoveries() -> VecDeque<RecoverySnapshot> {
    if cfg!(test) {
        return VecDeque::new();
    }
    match Session::recovery_snapshots() {
        Ok(snapshots) => snapshots.into(),
        Err(error) => {
            log::warn!("could not inspect crash-recovery snapshots: {error}");
            VecDeque::new()
        }
    }
}

/// Adds `primary` to a clip selection and returns the clip its editors should show.
fn selection_with_primary(clips: &mut BTreeSet<ClipId>, primary: Option<ClipId>) -> Option<ClipId> {
    if let Some(primary) = primary {
        clips.insert(primary);
    }
    primary.or_else(|| clips.iter().next().copied())
}

impl Drop for AurisApp {
    fn drop(&mut self) {
        if let Some(cancelled) = self.plugin_discovery_cancel.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
        for cancelled in self
            .plugin_probe_cancel
            .drain()
            .map(|(_, cancelled)| cancelled)
        {
            cancelled.store(true, Ordering::Relaxed);
        }
        self.drum_analysis.reset();
        self.music_analysis.cancel();
        self.timbre_map.cancel();
        self.voice_map.cancel();
        self.drum_map.cancel();
        self.session.stop_output_preview();
    }
}

impl AurisApp {
    /// Builds an empty project window with realtime audio initially suspended.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::new_editor_state(cx, false)
    }

    /// Builds a headless, device-free project owner used for parallel AI Workshop candidates.
    pub(crate) fn new_workshop_candidate(cx: &mut Context<Self>) -> Self {
        Self::new_editor_state(cx, true)
    }

    fn new_editor_state(cx: &mut Context<Self>, reference: bool) -> Self {
        if !reference {
            cx.on_release(|this, cx| {
                let windows: Vec<gpui::AnyWindowHandle> = [
                    this.settings_window.map(Into::into),
                    this.voice_setup_window.map(Into::into),
                    this.rhythm_window.map(Into::into),
                ]
                .into_iter()
                .flatten()
                .collect();
                cx.defer(move |cx| {
                    for handle in windows {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                });
            })
            .detach();
            cx.on_app_quit(|this, cx| {
                if let crate::ui::updates::UpdatePhase::Ready(update) = &this.update_phase {
                    // Restart and Update marks only the window it was chosen in, and this callback may
                    // be another window's, so the choice is read from every window.
                    let restart = this.restart_after_update
                        || crate::project_windows::restart_requested_elsewhere(
                            this.project_window,
                            cx,
                        );
                    if let Err(error) = crate::update_check::spawn_update_helper(update, restart) {
                        log::error!("could not start update helper: {error}");
                        crate::update_check::record_update_launch_failure(&error);
                    }
                }
                // Only an Engine Auris started; one the VOICEVOX editor started keeps running.
                auris_session::VoicevoxSupervisor::global().shut_down();
                async {}
            })
            .detach();
        }
        let settings = Settings::load();
        let language = settings.language();
        let input = InputSettings::load();
        let keymap = input.keys.clone();
        if !reference {
            keymap.apply(cx);
            // GPUI resolves shortcuts on key-down but implicitly clicks focused controls on key-up.
            // Observe the action that actually ran, preserving local controls and unbound Space.
            cx.observe_keystrokes(|this, event, window, _| {
                if event.keystroke.key == "space" {
                    this.transport_space_window = event
                        .action
                        .as_ref()
                        .is_some_and(|action| {
                            action.as_any().is::<actions::TogglePlay>()
                                || action.as_any().is::<actions::ReturnToZero>()
                        })
                        .then(|| window.window_handle().window_id());
                }
            })
            .detach();
        }
        let appearance = Appearance::load();
        let theme = appearance.theme();
        if !reference {
            theme.install(cx);
        }

        // List before creating this session's private workspace. An empty current workspace has
        // no snapshot and would not be offered, but taking the inventory first keeps "previous
        // session" a structural fact rather than a convention the registry must infer.
        let recovery_queue = if reference {
            VecDeque::new()
        } else {
            startup_recoveries()
        };
        if !reference && !cfg!(test) {
            let cleanup = Session::begin_recovery_quarantine_cleanup();
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = cleanup.run() {
                        log::warn!("could not clean old recovery quarantines: {error}");
                    }
                })
                .detach();
        }
        let mut session = Session::new(if reference {
            // Able to hold the hardware, though it opens asleep and stays so until it records:
            // the project it belongs to lends it the output and the keyboards for a take.
            SessionOptions {
                shipped_dictionary: !cfg!(test),
                audio: !cfg!(test),
                audio_suspended: true,
                audio_preferences: settings.audio.clone(),
                ..SessionOptions::headless()
            }
        } else {
            session_options(&settings)
        })
        .expect("a session opens even without audio");
        // The same empty document File → New gives, rather than a separate idea of what a fresh
        // start looks like. Launching used to leave a two-bar arpeggio and a bass line lying
        // around, which was useful while there was nothing else to hear and is now just
        // somebody else's music to delete before starting.
        session.new_project_with_track(&auris_i18n::messages::new_track_name(language, 1));

        // The dictionary the settings name, loaded once for the session's lifetime. A folder
        // that fails to load is logged and left in the settings — deleting the setting over a
        // network share that was asleep would make a transient failure permanent.
        if let Some(folder) = &settings.japanese_dictionary
            && let Err(error) = session.set_japanese_dictionary(Some(folder))
        {
            log::warn!("the Japanese dictionary did not load: {error}");
        }
        // Where singer voices run their inference. Nothing is loaded yet, so this only sets
        // the course; the first voice loaded follows it.
        session.set_singer_acceleration(settings.singer_acceleration);
        session.apply_midi_preferences(&settings.midi);
        // The Engine is the machine's, not this project's: every window installs the same
        // preferences into the one supervisor, and a render may then start the Engine itself.
        // Not under test: the harness would otherwise start whatever Engine this machine has.
        auris_session::VoicevoxSupervisor::global().set_preferences(settings.voicevox.clone());
        if !cfg!(test) {
            auris_session::install_voicevox_launcher();
        }

        let status = audio_line(&session.audio_status(), session.audio_suspended(), language);
        log::info!("{status}");

        // Repaint on a timer rather than per audio block: the playhead and meters live in
        // atomics written by the audio thread, and 30 fps is plenty to read them at.
        let repaint = cx.spawn(async move |this, cx| {
            if reference {
                return;
            }
            loop {
                cx.background_executor().timer(REPAINT_INTERVAL).await;
                if this
                    .update(cx, |this, cx| {
                        this.poll_pending_audition(cx);
                        this.poll_agent_terminal(cx);
                        this.poll_cli_workshop(cx);
                        this.session.poll();
                        if this.session.take_output_changed() {
                            this.set_status(audio_line(
                                &this.session.audio_status(),
                                this.session.audio_suspended(),
                                this.language,
                            ));
                        }
                        // Here rather than while drawing, and here rather than in `poll`: the
                        // input peak is destroyed by being read, so it has to be read exactly
                        // once, on a tick of a known length, by the one thing that shows it.
                        this.sample_input_level();
                        this.poll_midi_input(cx);
                        this.poll_visualizer();
                        this.poll_physical_view();
                        this.poll_prism_view();
                        this.poll_resonance_view();
                        this.poll_track_grid();
                        this.poll_mixer_signals();
                        // Separate from `poll` on purpose: that is housekeeping and this writes
                        // to disk. A success says nothing: it is a private recovery snapshot, and
                        // announcing one every half minute would drown out useful status. A
                        // failure is worth the interruption.

                        this.poll_autosave_task(cx);
                        this.watch_disk(cx);
                        this.poll_auto_sing(cx);
                        this.poll_lint(cx);
                        this.poll_drum_analysis(cx);
                        this.poll_sung_preview(cx);
                        // Also here rather than in a command, because a monitor breaking up
                        // happens *between* commands: without this the only evidence is a noise
                        // the person playing is left to interpret.
                        this.report_monitor_gaps();
                        // The punch-out is a position the playhead crosses rather than a thing
                        // anybody does, so this is the only place that could notice it.
                        this.finish_punch();
                        this.finish_input_calibration();
                        this.finish_typing_calibration();
                        this.finish_midi_calibration();
                        this.poll_singer_portrait(cx);
                        this.poll_voicevox_shelf(cx);
                        this.poll_singer_icons(cx);
                        this.poll_spectrograms(cx);
                        this.report_graph_resource_error();
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        let selected_track = session.project().tracks.first().map(|track| track.id);
        let selected_clip = session.project().tracks.first().and_then(|track| {
            track
                .kind
                .note_clips()
                .and_then(|clips| clips.first())
                .map(|clip| clip.id)
        });

        let (sounds, sound_library_error) =
            match auris_session::SoundBook::read(&auris_session::SoundBook::path()) {
                Ok(book) => (book, None),
                Err(error) => (Default::default(), Some(error.to_string())),
            };
        let mut app = Self {
            reference_editor: reference,
            pending_audition: None,
            opening_project: None,
            plugin_relink_generation: 0,
            project_chooser: None,
            project_window: None,
            project_tabs: None,
            tab_bar_height: px(0.0),
            session,
            theme,
            appearance,
            timeline: TimelineView::default(),
            playhead_follow: atelier::Follow::new(),
            roll_timeline: TimelineView::default(),
            roll_follow: atelier::Follow::new(),
            roll_revealed: None,
            signature_scroll_remainder: 0.0,
            pitch: PitchView::default(),
            drum_editor: crate::ui::drum_editor::DrumEditorState::default(),
            event_list: crate::ui::event_list::EventListState::default(),
            selected_track,
            monitor_gaps: 0,
            selected_clip,
            selected_clips: selected_clip.into_iter().collect(),
            selected_notes: BTreeSet::new(),
            last_note_length: None,
            tool: RollTool::default(),
            score_layer: ScoreLayer::default(),
            score_preview: None,
            performance_details: [false; 4],
            performance_added: Vec::new(),
            drag: None,
            panels: PanelLayout::load(),
            status,
            background_command: None,
            background_command_generation: 0,
            autosave_task: None,
            autosave_task_generation: 0,
            disk_watch_task: None,
            disk_watch_task_generation: 0,
            soundfont_download: None,
            export_dialog: None,
            clip_processor: None,
            export_scroll: gpui::ScrollHandle::new(),
            export: None,
            sung_badges: std::collections::HashMap::new(),
            sung_badges_revision: 0,
            untuned_tracks: (u64::MAX, Vec::new()),
            auto_sing: None,
            auto_sing_seen: (0, std::time::Instant::now()),
            sung_failures: std::collections::HashMap::new(),
            sung_retry: BTreeSet::new(),
            voicevox_catalogs: std::collections::HashMap::new(),
            singer_portraits: Default::default(),
            singer_icons: Default::default(),
            voicevox_menu_generation: 0,
            sung_previews: std::collections::HashMap::new(),
            sung_preview_wish: None,
            sung_preview_rendering: false,
            drum_analysis: Default::default(),
            analysis_panel: false,
            lint: Default::default(),
            music_analysis: Default::default(),
            visualizer: Default::default(),
            video_export: Default::default(),
            physical_view: Default::default(),
            prism_view: Default::default(),
            resonance_view: Default::default(),
            track_grid: Default::default(),
            timbre_map: Default::default(),
            voice_map: Default::default(),
            drum_map: Default::default(),
            sung_preview_generation: 0,
            sung_geometry: std::collections::HashMap::new(),
            sung_geometry_revision: 0,
            drum_maps: auris_session::DrumMapBook::load(),
            sounds,
            sound_library_error,
            auditioning: None,
            note_selection_preview: None,
            focus: cx.focus_handle(),
            menu_focus: cx.focus_handle(),
            prompt_input: crate::ui::inline_edit::PromptInput::new(cx),
            midi_live_notes: Vec::new(),
            midi_chord_latch: MidiChordLatch::default(),
            menu_activation: None,
            transport_space_window: None,
            modal_focus: ModalFocus::new(cx),
            panes: PaneFocus::new(cx),
            last_pane: Pane::Arrangement,
            viewport_height: px(900.0),
            transport_height: Metrics::TRANSPORT_HEIGHT,
            arrangement_width: px(900.0),
            canvas: CanvasBounds::default(),
            mixer_scroll: gpui::ScrollHandle::new(),
            mixer_canvas: None,
            mixer_graph_visible: true,
            library_scroll: gpui::ScrollHandle::new(),
            inspector_scroll: gpui::ScrollHandle::new(),
            inspector_collapsed: [false; 5],
            expanded_effect_slots: std::collections::HashSet::new(),
            expanded_performance_slots: std::collections::HashSet::new(),
            expanded_instruments: std::collections::HashSet::new(),
            log_scroll: gpui::ScrollHandle::new(),
            history_scroll: gpui::ScrollHandle::new(),
            history: Default::default(),
            menu_bar_scroll: gpui::ScrollHandle::new(),
            menu: None,
            menu_focus_return: None,
            menu_bar: None,
            menu_title_bounds: Default::default(),
            prompt: None,
            update_phase: crate::ui::updates::UpdatePhase::Idle,
            update_generation: 0,
            restart_after_update: false,
            recovery_queue,
            palette: None,
            plugin_window: None,
            parameter_list: Default::default(),
            auxiliary_windows: Default::default(),
            main_was_active: false,
            #[cfg(test)]
            sent_notifications: Vec::new(),
            #[cfg(test)]
            force_window_unfocused_for_test: None,
            event_window: None,
            raise_auxiliary: None,
            pending_auxiliary: Default::default(),
            library: crate::ui::library::LibraryTree::default(),
            library_reveal: None,
            clap_files: cfg!(test).then(|| Arc::from(Vec::<std::path::PathBuf>::new())),
            vst3_files: cfg!(test).then(|| Arc::from(Vec::<std::path::PathBuf>::new())),
            plugin_discovery_cancel: None,
            plugin_discovery_generation: 0,
            plugin_discovery_truncated: false,
            plugin_discovery_error: None,
            voices: None,
            voice_library_revision: 0,
            voicevox_shelf_catalogs: std::collections::HashMap::new(),
            voicevox_shelf_pending: false,
            clap_contents: std::collections::HashMap::new(),
            vst3_contents: std::collections::HashMap::new(),
            plugin_probe_cancel: std::collections::HashMap::new(),
            plugin_probe_errors: std::collections::HashMap::new(),
            titled: String::new(),
            native_menu_snapshot: None,
            voice_setup_window: None,
            choosing_export: false,
            scripted_export_destination: None,
            status_failed: false,
            external_change: None,
            last_disk_watch: None,
            input_level: 0.0,
            input_clipped: false,
            input_levels: Vec::new(),
            input_clips: Vec::new(),
            input_peaks: Vec::new(),
            library_search: String::new(),
            library_search_input: crate::ui::text_input::MirroredInput::new(
                cx,
                |this, event, text, cx| {
                    match event {
                        atelier::TextInputEvent::Changed => this.library_search = text,
                        // Return keeps the query and gives the keyboard back; Escape throws it
                        // away too.
                        atelier::TextInputEvent::Submit => this.library_search_focused = false,
                        atelier::TextInputEvent::Cancel => this.leave_library_search(),
                        // Completion keys reach an input only while `set_completing` says candidates are
                        // open, which none of these does.
                        _ => {}
                    }
                    cx.notify();
                },
            ),
            library_search_focused: false,
            timbre_search_input: crate::ui::text_input::MirroredInput::new(
                cx,
                |this, event, text, cx| {
                    match event {
                        atelier::TextInputEvent::Changed => this.timbre_map.search = text,
                        _ => this.timbre_map.search_focused = false,
                    }
                    cx.notify();
                },
            ),
            agent_terminal: crate::ui::agent_terminal::AgentTerminalState::default(),
            automation_lanes: BTreeMap::new(),
            spectrogram_tracks: Default::default(),
            spectrograms: Default::default(),
            lane_scroll: px(0.0),
            settings_baseline: std::rc::Rc::new(std::cell::RefCell::new(settings.clone())),
            settings,
            language,
            pointer: input.pointer,
            keymap,
            settings_window: None,
            issue_report_window: None,
            crash_offer: if reference || cfg!(test) {
                None
            } else {
                crate::issue_report_window::take_crash_offer()
            },
            rhythm_window: None,
            clicked_key: None,
            _repaint: repaint,
        };
        if !reference {
            app.offer_next_recovery();
        }
        app
    }

    /// The document.
    pub(crate) fn project(&self) -> &Project {
        self.session.project()
    }

    /// Everything the registry knows how to build.
    pub(crate) fn registry(&self) -> &Arc<PluginRegistry> {
        self.session.registry()
    }

    /// Waveform peaks for every loaded source, as the arrangement's paint closure needs them.
    pub(crate) fn waveform_map(&self) -> WaveformMap {
        self.project()
            .audio_sources
            .keys()
            .filter_map(|id| {
                self.session
                    .waveform(*id)
                    .map(|peaks| (*id, Arc::clone(peaks)))
            })
            .collect()
    }

    // ---------------------------------------------------------------- panes

    /// Whether something on top of the window has first claim on the keyboard.
    ///
    /// A sheet, the palette, an export dialog or progress sheet, or either menu. Every binding
    /// goes out of reach while one is up: a text field needs the keystrokes to be text, and a menu
    /// being walked with the arrow keys must not also have `y` toggle the library away underneath
    /// it. Each overlay handles Escape itself, since the binding that used to close them is one of
    /// the ones now out of reach.
    pub(crate) fn keys_are_claimed(&self) -> bool {
        self.export_dialog.is_some()
            || self.export.is_some()
            || self.taking_text_input()
            || self.menu.is_some()
            || self.menu_bar.is_some()
    }

    /// The focus handle of the Atelier input that should hold the keyboard: the open text
    /// prompt's, or a search box's while it is being typed into.
    pub(crate) fn text_input_focus(&self) -> Option<&FocusHandle> {
        if let Some(prompt) = self.prompt.as_ref() {
            prompt.field()?;
            return Some(self.prompt_input.focus_for(prompt.target()?));
        }
        if self.palette.is_some() {
            return None;
        }
        if self.timbre_map.open && self.timbre_map.search_focused {
            return Some(self.timbre_search_input.focus_handle());
        }
        if self.library_search_focused {
            return Some(self.library_search_input.focus_handle());
        }
        None
    }

    /// Whether text is being typed into something in this window.
    ///
    /// Narrower than [`Self::keys_are_claimed`], and the two must not be written out separately.
    /// An open menu claims the keyboard and is not typed into; a field is both, and the second
    /// half is a *different* mechanism — the platform types through
    /// [`gpui::Window::handle_input`], which only works while the handle it was registered
    /// against is the focused one. Something added to the claim list and forgotten here is a
    /// field that goes grey, swallows every binding, and receives nothing: that is exactly what
    /// the library's search box did on the day it was written.
    ///
    /// Modal fields and library search use the window handle. The Agent composer owns a child
    /// handle so it can be a real tab stop; [`Self::reconcile_focus`] selects the matching one.
    pub(crate) fn taking_text_input(&self) -> bool {
        self.prompt.is_some()
            || self.palette.is_some()
            || self.library_search_focused
            || (self.timbre_map.open && self.timbre_map.search_focused)
            || self.agent_terminal.focused
    }

    /// The key context the window itself should name.
    ///
    /// Three states, and each of them takes bindings away rather than adding any:
    ///
    /// * While something is being typed into, the application's own bindings must not fire — `i`
    ///   has to type an `i`, not toggle the inspector. Swapping the root's context for one nothing
    ///   is bound to disables the window's bindings in a single move; the panes drop their
    ///   contexts at the same time, in [`Self::pane_context`], which is what stops a pane-scoped
    ///   binding firing from the pane that still holds focus behind the sheet.
    /// * While the computer keyboard is being played, the window keeps its context and gains
    ///   [`actions::context::TYPING`], which every binding on a key the keyboard plays was bound
    ///   *outside* of. Those stop matching and every other binding — `space`, `escape`, ⌘S —
    ///   carries on. See [`actions::reachable_from`] for why it has to be arranged this way round.
    /// * Otherwise, the window's own context and nothing else.
    ///
    /// A sheet wins over the keyboard: the notes stop reaching the instrument at the same moment
    /// the letters start reaching a text field, which is the only order that lets somebody rename
    /// a track without playing a chord into it.
    pub(crate) fn window_context(&self) -> gpui::KeyContext {
        window_context(self.keys_are_claimed(), self.playing_the_keyboard())
    }

    /// Whether the typing keyboard is switched on *and* has an instrument to play.
    ///
    /// The two are asked together everywhere, because a keyboard with nothing to sound must not
    /// hold the alphabet: the last instrument track can be deleted while the mode is on, and
    /// letters that neither played a note nor ran their command would read as a seized-up
    /// application. This way they go back to being commands until there is something to play, and
    /// the mode is still on when there is.
    pub(crate) fn playing_the_keyboard(&self) -> bool {
        self.session.musical_typing() && self.session.audition_track(self.selected_track).is_some()
    }

    /// The key context a pane's element should name, or `None` while a sheet is up.
    ///
    /// A prompt or the palette puts every binding out of reach so a text field can have the
    /// keystrokes. The root swaps its own context for one nothing is bound to; a pane has to drop
    /// its context altogether, because a pane that kept its name would keep matching its own
    /// bindings — it still holds focus, and `t` would put a tool in hand instead of typing a `t`.
    pub(crate) fn pane_context(&self, pane: Pane) -> Option<&'static str> {
        if self.keys_are_claimed() {
            return None;
        }
        Some(match pane {
            Pane::Library => actions::context::LIBRARY,
            Pane::Arrangement => actions::context::ARRANGEMENT,
            Pane::PianoRoll => actions::context::ROLL,
            Pane::Mixer => actions::context::MIXER,
            Pane::Inspector => actions::context::INSPECTOR,
            Pane::Log => actions::context::LOG,
            Pane::Agent => actions::context::AGENT,
            Pane::History => actions::context::HISTORY,
        })
    }

    /// Whether `pane` holds the keyboard, for the ring drawn round it.
    ///
    /// A scoped binding is invisible machinery unless the window says where focus is. Without the
    /// ring, `t` working here and not there would read as the key being broken.
    pub(crate) fn pane_focused(&self, pane: Pane, window: &Window, cx: &App) -> bool {
        self.panes.handle(pane).contains_focused(window, cx)
    }

    /// Puts the keyboard in `pane`, which is what clicking one does.
    pub(crate) fn focus_pane(&mut self, pane: Pane, window: &mut Window) {
        let Some(pane) = self.local_pane(pane, window) else {
            window.focus(&self.focus);
            return;
        };
        self.last_pane = pane;
        // Panel fields do not cover the rest of the window. Leaving their pane releases their
        // claim on the keyboard while preserving the draft for the next visit.
        if pane != Pane::Library && self.library_search_focused {
            self.library_search_focused = false;
        }
        // Modal fields keep their existing input handle.
        if self.taking_text_input() && !self.inline_prompt_open(window) {
            match self.text_input_focus() {
                Some(input) => window.focus(input),
                None => window.focus(&self.focus),
            }
        } else {
            window.focus(self.panes.handle(pane));
        }
    }

    /// Moves the keyboard between a panel and an open sheet as one opens and closes.
    ///
    /// A text field registers itself as the window's input handler only while *its own* handle is
    /// focused — [`gpui::Window::handle_input`] checks that and quietly does nothing otherwise. The
    /// sheet's field is on the window's handle, so a sheet opened while a panel held the keyboard
    /// got no input handler at all: nothing typed reached it, and the platform, with no caret to
    /// ask about, put the IME's candidate window wherever it liked.
    ///
    /// Reconciled here rather than at each of the dozen places a sheet opens, most of which have
    /// no window to hand — and this way it is right again after any path that misses.
    pub(crate) fn reconcile_focus(&mut self, window: &mut Window, cx: &App) {
        if self.export.is_some() {
            // The progress/result sheet has exactly one action. Move focus off the export
            // dialog's former Confirm button so Cancel/Close is reachable immediately.
            if !self.modal_focus.export_cancel().is_focused(window) {
                window.focus(self.modal_focus.export_cancel());
            }
            return;
        }
        if self.export_dialog.is_some() {
            if !self.modal_focus.export_contains_focused(window) {
                window.focus(self.modal_focus.export_confirm());
            }
            return;
        }
        if self
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.field().is_none())
        {
            if !self.modal_focus.prompt_contains_focused(window) {
                window.focus(self.modal_focus.prompt_confirm());
            }
            return;
        }
        // A dock switch can hide a field without clicking another pane. Hidden fields must not
        // keep taking input, and a hidden pane is no longer a place to restore the keyboard to.
        if !self.panels.is_open(Panel::Library) {
            self.library_search_focused = false;
            if self.last_pane == Pane::Library {
                self.last_pane = Pane::Arrangement;
            }
        }
        let terminal_visible =
            self.panels.is_open(Panel::Agent) || self.agent_terminal.workshop.active;
        let terminal_had_focus_before_hide =
            self.agent_terminal.sync_focus(terminal_visible, window, cx);
        if terminal_had_focus_before_hide {
            window.focus(self.panes.handle(Pane::Arrangement));
        }
        if !self.panels.is_open(Panel::Agent) && self.last_pane == Pane::Agent {
            self.last_pane = Pane::Arrangement;
        }
        // [`Self::taking_text_input`] rather than a list written out again here. The library's
        // search box is in a panel and covers nothing, but as far as *this* question goes it is
        // a sheet: something is being typed into, and the handle it is typed through has to be
        // the focused one or nothing reaches it at all.
        if self.agent_terminal.is_active_focused(window, cx) {
            // The embedded CLI terminal owns its own GPUI focus handle and IME input handler.
        } else if self.inline_prompt_open(window) {
            // Atelier's inline field focuses its own input when it opens, and gives the keyboard
            // back when it closes.
        } else if (self.menu.is_some() || self.menu_bar.is_some())
            && self.text_input_focus().is_some()
        {
            // A menu opened over a search box holds the keyboard until it closes: an Atelier
            // input would take its arrows and Return before the menu saw them.
        } else if let Some(input) = self.text_input_focus() {
            // The sheet's field and the search boxes are Atelier's inputs, each with its own
            // focus handle.
            if !input.is_focused(window) {
                window.focus(input);
            }
        } else if self.taking_text_input() {
            if !self.focus.is_focused(window) {
                window.focus(&self.focus);
            }
        } else if self.focus.is_focused(window)
            || self.modal_focus.contains_focused(window, cx)
            || self.prompt_input.is_focused(window, cx)
            || self.library_search_input.is_focused(window)
            || self.timbre_search_input.is_focused(window)
        {
            // Back where it came from, so the panel bindings work again the moment the sheet is
            // gone rather than after the next click.
            if let Some(pane) = self.local_pane(self.last_pane, window) {
                window.focus(self.panes.handle(pane));
            }
        }
    }

    // ---------------------------------------------------------------- gestures

    /// Whether a gesture is in progress.
    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Begins a gesture. Every edit it makes becomes one undo step and one graph rebuild.
    pub(crate) fn begin_drag(&mut self, drag: Drag) {
        if let Some(edit) = drag.edit() {
            self.session.begin_transaction(edit);
        }
        self.drag = Some(drag);
    }

    /// Lets go of a gesture whose first edit refused.
    ///
    /// For the create-and-drag gestures, which open their transaction *before* the write so
    /// that placing a point and shaping it undo as one step: when the write then refuses,
    /// this closes the transaction it opened — recording nothing, since nothing changed —
    /// rather than leaving it to swallow whatever edit comes next.
    pub(crate) fn abandon_drag(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if drag.edit().is_some() {
            self.session.end_transaction();
        }
    }

    /// Ends any gesture in progress.
    pub(crate) fn end_drag(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if let Drag::NoteCopy {
            clip,
            grabbed,
            pressed_at: Some(_),
            delete_on_click: true,
            ..
        } = &drag
        {
            let _ = self.session.remove_notes(*clip, &[*grabbed]);
            self.selected_notes.clear();
        }
        let edited_note = match &drag {
            Drag::NoteResize { clip, index, .. } => Some((*clip, *index)),
            Drag::NoteCopy {
                clip,
                grabbed,
                pressed_at: None,
                ..
            } => Some((*clip, *grabbed)),
            _ => None,
        };
        if let Some((clip, index)) = edited_note
            && let Some(note) = self
                .session
                .midi_clip(clip)
                .and_then(|c| c.notes.get(index))
        {
            self.last_note_length = Some(note.length);
        }
        // A clip dropped over its neighbour is a join, and the join is shaped before the gesture
        // closes so that it is part of the same undo step: the fade exists because the clip
        // landed there, and undoing the move without it would leave a fade over nothing.
        //
        // Only where neither meeting edge already carries one — see
        // `Session::crossfade_landings`, which is where that rule lives and is tested.
        if let Some(origins) = drag.completed_clip_move() {
            let moved: Vec<ClipId> = origins.iter().map(|(clip, _)| *clip).collect();
            let joins = self.session.crossfade_landings(&moved);
            if joins > 0 {
                self.set_status(messages::crossfaded_landings(self.language, joins));
            }
        }
        // Inside the gesture's step, so a click that drew nothing undoes as nothing.
        if let Drag::GlissandoPoint { clip, id, .. } = &drag {
            self.drop_silent_glissando(*clip, *id);
        }
        if drag.edit().is_some() {
            // A gesture that changed nothing records no undo step and triggers no rebuild.
            self.session.end_transaction();
        }
        // A click on an inspector chain slot header that did not reorder the chain toggles
        // its inline parameter disclosure.
        match &drag {
            Drag::EffectReorder {
                slot,
                toggle_on_click: true,
                moved: false,
                ..
            } => {
                self.toggle_effect_slot_expanded(*slot);
            }
            Drag::PerformanceReorder {
                clip,
                slot,
                moved: false,
            } => {
                self.toggle_performance_slot_expanded(*clip, *slot);
            }
            _ => {}
        }
        // A press on empty arrangement begins a sweep, and a sweep that never travelled was a
        // click — which on a timeline means "play from here". Decided on release rather than on
        // press so that reaching for a rubber band does not drag the playhead along with it, and
        // only for the lanes: the same gesture in the piano roll is over pitches, not over time.
        if let Drag::RubberBand {
            surface: BandSurface::Lanes,
            anchor,
            current,
            ..
        } = &drag
            && !crate::gestures::past_drag_threshold(*anchor, *current)
        {
            let x = anchor.x - self.lanes_origin().x;
            let tick = self.snap(self.timeline.x_to_tick(x)).max_zero();
            self.seek(tick);
        }
        // Written when the divider is let go rather than on every pointer move: a drag across the
        // window is a hundred frames, and a hundred writes of the same file.
        if matches!(drag, Drag::ResizeDock { .. } | Drag::ResizeHeaders { .. }) {
            self.remember_layout();
        }
    }

    /// Abandons any gesture in progress, putting the document back where it started.
    ///
    /// The counterpart to [`Self::end_drag`], for the paths that mean "never mind" rather than
    /// "that will do". Every path that clears [`Self::drag`] must go through one of the two: a
    /// transaction left open swallows every later edit, because [`auris_session::Session`]
    /// neither records nor rebuilds while one is running.
    pub(crate) fn abort_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        if drag.edit().is_some() {
            self.session.revert_transaction();
        }
        if let Drag::NoteCopy {
            selection_before, ..
        } = drag
        {
            self.selected_notes = selection_before;
        }
        true
    }

    // ---------------------------------------------------------------- transport

    /// `true` when the transport is rolling.
    pub(crate) fn is_playing(&self) -> bool {
        self.session.is_playing()
    }

    /// Starts or stops playback.
    pub(crate) fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if !self.session.is_playing() && !self.acquire_audio(cx) {
            return;
        }
        self.session.toggle_play();
    }

    /// Playhead position in ticks.
    pub(crate) fn playhead_ticks(&self) -> Ticks {
        self.session.playhead()
    }

    /// Moves the playhead.
    ///
    /// A playhead moved on purpose is one somebody wants to see, so a view that a scroll had
    /// released follows it again.
    pub(crate) fn seek(&mut self, tick: Ticks) {
        self.session.seek(tick);
        self.playhead_follow.engage();
        self.roll_follow.engage();
    }

    /// Brings the playhead back into view and follows it again.
    pub(crate) fn reveal_playhead(&mut self) {
        self.playhead_follow.engage();
        self.roll_follow.engage();
        let playhead = self.playhead_ticks();
        let width = self.arrangement_width;
        self.timeline.page_to(playhead, width);
        if let Some(roll) = self.canvas.roll.get() {
            self.roll_timeline.page_to(playhead, roll.size.width);
        }
    }

    // ---------------------------------------------------------------- selection

    /// Selects one clip, or nothing, replacing whatever was selected.
    ///
    /// Going through here rather than assigning the field is what keeps the primary clip and
    /// the selection from disagreeing — an editor pointed at a clip that is not selected shows
    /// notes that Delete would not touch.
    pub(crate) fn select_clip(&mut self, clip: Option<ClipId>) {
        self.selected_clip = clip;
        self.selected_clips = clip.into_iter().collect();
    }

    /// Selects a set of clips, pointing the editors at `primary`.
    ///
    /// `primary` joins the selection if it is not already in it, and is dropped when it is not
    /// one of them and the set is not empty.
    pub(crate) fn select_clips(&mut self, mut clips: BTreeSet<ClipId>, primary: Option<ClipId>) {
        let selected_clip = selection_with_primary(&mut clips, primary);
        self.selected_clip = selected_clip;
        self.selected_clips = clips;
    }

    /// Whether a clip of either kind is still in the document.
    pub(crate) fn clip_exists(&self, clip: ClipId) -> bool {
        self.session.midi_clip(clip).is_some()
            || self.project().tracks.iter().any(|track| {
                track
                    .kind
                    .as_audio()
                    .is_some_and(|inner| inner.clips.iter().any(|c| c.id == clip))
            })
    }

    /// The time axis of `surface`.
    pub(crate) fn time_view(&self, surface: TimeSurface) -> &TimelineView {
        match surface {
            TimeSurface::Arrangement => &self.timeline,
            TimeSurface::Editor => &self.roll_timeline,
        }
    }

    /// The time axis of `surface`, to zoom or scroll.
    pub(crate) fn time_view_mut(&mut self, surface: TimeSurface) -> &mut TimelineView {
        match surface {
            TimeSurface::Arrangement => &mut self.timeline,
            TimeSurface::Editor => &mut self.roll_timeline,
        }
    }

    /// Which time axis a zoom command is about: the editor's when the pointer is over its grid,
    /// the arrangement's anywhere else, the way the wheel decides.
    pub(crate) fn time_surface_at(&self, pointer: Point<Pixels>) -> TimeSurface {
        // The bounds outlive a closed panel, so they only count while it is open.
        let open = self.panels.is_open(crate::dock::Panel::PianoRoll);
        match self.canvas.roll.get() {
            Some(roll) if open && roll.contains(&pointer) => TimeSurface::Editor,
            _ => TimeSurface::Arrangement,
        }
    }

    /// Brings a clip newly put in the editor into the editor's view.
    ///
    /// Once per clip, and only when no part of it is on screen: the editor scrolls apart from the
    /// arrangement, so a clip chosen up there may be somewhere the editor is not looking. A clip
    /// already in sight — the one next door that a press in the editor just moved to — leaves
    /// the view where the hand put it.
    pub(crate) fn reveal_clip_in_roll(&mut self) {
        if self.roll_revealed == self.selected_clip {
            return;
        }
        self.roll_revealed = self.selected_clip;
        let Some((start, end)) = self
            .selected_midi_clip()
            .map(|clip| (clip.start, clip.start + clip.length))
        else {
            return;
        };
        let width = self
            .canvas
            .roll
            .get()
            .map_or(self.arrangement_width, |bounds| bounds.size.width);
        let (from, to) = self.roll_timeline.visible_range(width);
        if end <= from || start >= to {
            self.roll_timeline.scroll_ticks = start.max_zero();
        }
    }

    /// The selected MIDI clip, if there is one.
    pub(crate) fn selected_midi_clip(&self) -> Option<&MidiClip> {
        self.selected_clip.and_then(|id| self.session.midi_clip(id))
    }

    /// Snaps a tick to the project grid.
    pub(crate) fn snap(&self, tick: Ticks) -> Ticks {
        tick.snap_nearest(self.project().grid)
    }

    /// `tick` on the grid, unless the gesture asked for it not to be.
    ///
    /// Holding the platform's command modifier suspends snapping for as long as it is held,
    /// which is the gesture every DAW uses for "put it exactly here". Without it — and without
    /// an off position on the grid button, which there also was not — nothing a user placed
    /// could sit off the beat.
    pub(crate) fn snap_unless_held(&self, tick: Ticks, modifiers: gpui::Modifiers) -> Ticks {
        if modifiers.secondary() {
            tick
        } else {
            self.snap(tick)
        }
    }

    // ---------------------------------------------------------------- metering

    /// What a track's meter reads: both sides, and whether they have been carrying different
    /// signals.
    pub(crate) fn track_meter(&self, index: usize) -> crate::ui::widgets::MeterReading {
        let meters = self.session.meters();
        crate::ui::widgets::MeterReading {
            peaks: meters.track_channel_peaks(index),
            stereo: meters.track_stereo(index),
        }
    }

    /// The keystroke shown beside a command, written the way this platform writes it.
    ///
    /// Empty for a command with no key and for an id this build does not have — the same answer,
    /// because both mean "nothing to print here" and neither is worth a row of its own. `id` is
    /// one of [`crate::actions::BINDABLE`]'s.
    ///
    /// Asked at the moment it is shown rather than baked into a table, which is the whole reason
    /// a tooltip can carry one: every key here is the user's to move, so the only telling that
    /// stays true is the one that reads the keymap as it draws.
    pub(crate) fn keystroke_for(&self, id: &str) -> String {
        crate::actions::bindable(id)
            .map(|command| crate::actions::menu_keystroke(&self.keymap.display(command)))
            .unwrap_or_default()
    }

    /// Keeps the MIDI keyboards playing the track this window would play.
    ///
    /// One project listens at a time — on Windows an input one program has open cannot be opened
    /// by another, so two asking would leave the second refused — and it is the one
    /// [`crate::project_windows::midi_listener`] picks: the project holding the audio output, or
    /// with none holding it, the one in front. Projects open with their output asleep, so a key
    /// played into one is what wakes it, the way a key typed on Musical Typing does; the first
    /// note is lost to the waking, and every one after it is heard. The track is the selection,
    /// the same one the typing keyboard plays; the session lets a running take keep the keyboard
    /// on the track it is writing.
    pub(crate) fn poll_midi_input(&mut self, cx: &mut Context<Self>) {
        let listening = !cfg!(test) && self.settings.midi.enabled && self.listens_to_midi(cx);
        self.session.set_midi_input(listening);
        if !listening {
            if !self.midi_live_notes.is_empty() {
                self.update_midi_live_notes(Vec::new());
            }
            return;
        }
        if self.session.take_midi_activity() && self.session.audio_suspended() {
            self.acquire_audio(cx);
        }
        self.session.set_midi_target(self.selected_track);
        if let Some(name) = self.session.take_opened_midi_inputs().pop() {
            self.set_status(self.t(Key::MidiInputOpened).replace("{name}", &name));
        }
        if let Some(error) = self.session.take_midi_error() {
            self.set_failed_status(self.t(Key::MidiInputFailed).replace("{error}", &error));
        }
        // MIDI Learn takes the note a hardware key sends, as it takes one typed.
        if let Some(&pitch) = self.session.take_midi_struck().last() {
            self.accept_drum_learn(pitch);
        }
        let sounding = self.session.midi_sounding();
        self.update_midi_live_notes(sounding);
    }

    /// Updates the live MIDI notes snapshot and, when a chord prompt is open, fills it from the
    /// held chord without letting partial key releases clobber the entered symbol.
    pub(crate) fn update_midi_live_notes(&mut self, pitches: Vec<u8>) {
        self.midi_live_notes = pitches;
        self.feed_chord_prompt_from_midi();
    }

    /// The chord currently held on a MIDI keyboard, spelled in the key at the playhead.
    pub(crate) fn live_midi_chord(&self) -> Option<(Chord, String)> {
        let chord = Chord::identify(&self.midi_live_notes)?;
        let key = self.project().harmony.keys.key_at(self.playhead_ticks());
        Some((chord, chord.name_in(key)))
    }

    /// Feeds an open chord prompt from simultaneously held MIDI keyboard notes.
    fn feed_chord_prompt_from_midi(&mut self) {
        let Some(crate::ui::prompt::PromptTarget::Chord(at)) =
            self.prompt.as_ref().and_then(Prompt::target)
        else {
            return;
        };
        if self.midi_live_notes.is_empty() {
            self.midi_chord_latch.reset();
            return;
        }
        if self.midi_live_notes.len() < self.midi_chord_latch.peak_notes {
            return;
        }
        let Some(chord) = Chord::identify(&self.midi_live_notes) else {
            return;
        };
        let snapped = self.session.snap_harmony(at);
        let key = self.project().harmony.keys.key_at(snapped);
        let name = chord.name_in(key);
        self.midi_chord_latch.peak_notes = self.midi_live_notes.len();
        if self.midi_chord_latch.last_written.as_deref() != Some(name.as_str()) {
            if let Some(prompt) = self.prompt.as_mut() {
                prompt.replace_text(&name);
            }
            self.midi_chord_latch.last_written = Some(name);
        }
    }

    /// Takes up edited MIDI preferences and remembers them.
    pub(crate) fn apply_midi_preferences(&mut self, midi: auris_session::MidiPreferences) {
        self.session.apply_midi_preferences(&midi);
        if !midi.enabled {
            self.session.set_midi_input(false);
        }
        self.settings.midi = midi;
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Takes this tick's input peak and folds it into the reading the meter draws.
    ///
    /// Called from the repaint loop and nowhere else. See [`Self::input_level`].
    pub(crate) fn sample_input_level(&mut self) {
        let peak = self.session.input_peak();
        // The input's clip latch is kept here rather than in the engine's meter bank, because
        // the input is not in the graph the bank measures: it is the device, upstream of
        // everything. The peak this reads is a held maximum rather than a falling one, so a
        // sample that touched full scale between two ticks is still in it.
        self.input_clipped |= peak >= 1.0;
        self.input_level = fallen_peak(self.input_level, peak, REPAINT_INTERVAL);

        // And the same for each channel, which is what a meter beside an armed track draws. The
        // buffer is the session's to fill and ours to keep, so it is resized by the device rather
        // than by us — and the readings beside it have to follow, or a device swapped for a wider
        // one would leave every track reading the last one's channels.
        self.session.take_input_peaks(&mut self.input_peaks);
        self.input_levels.resize(self.input_peaks.len(), 0.0);
        self.input_clips.resize(self.input_peaks.len(), false);
        for (channel, peak) in self.input_peaks.iter().enumerate() {
            self.input_clips[channel] |= *peak >= 1.0;
            self.input_levels[channel] =
                fallen_peak(self.input_levels[channel], *peak, REPAINT_INTERVAL);
        }
    }

    /// What the meter beside `track` reads, while it is armed and a device is open.
    ///
    /// `None` for a track that is not armed and whenever nothing is listening, which is what
    /// decides whether the meter is drawn at all: a bar reading silence beside every audio track
    /// in the project would say the interface was dead.
    pub(crate) fn input_level_for(&self, track: TrackId) -> Option<(f32, bool)> {
        if !self.session.input_is_open() {
            return None;
        }
        let input = self.session.track_arm(track)?;
        let clipped = self
            .input_clips
            .iter()
            .skip(input.first)
            .take(input.count)
            .any(|clipped| *clipped);
        Some((input_level_of(&self.input_levels, input), clipped))
    }

    /// Puts out every clip indicator, on the meters and on the input.
    ///
    /// Only ever by asking, which is what makes a latch a latch: an indicator that cleared
    /// itself on the next quiet block would be a reading, and the whole point is to still be lit
    /// when somebody looks up from the keyboard.
    pub(crate) fn clear_clipping(&mut self) {
        self.session.meters().clear_clipped();
        self.input_clipped = false;
        self.input_clips.fill(false);
    }

    /// Whether anything anywhere is showing a clip.
    pub(crate) fn anything_clipped(&self) -> bool {
        self.input_clipped || self.session.meters().anything_clipped()
    }

    /// What the master meter reads: both sides, and whether they have been carrying different
    /// signals.
    pub(crate) fn master_meter(&self) -> crate::ui::widgets::MeterReading {
        let meters = self.session.meters();
        crate::ui::widgets::MeterReading {
            peaks: [0, 1].map(|channel| meters.master_channel_peak(channel)),
            stereo: meters.master_stereo(),
        }
    }

    // ---------------------------------------------------------------- audition

    /// Sounds one note on the selected track, replacing anything already sounding.
    pub(crate) fn audition(&mut self, pitch: u8) {
        self.audition_at(pitch, AUDITION_VELOCITY);
    }

    /// Sounds one specifically grabbed piano-roll note at the ordinary audition level.
    pub(crate) fn audition_note(&mut self, index: usize, pitch: u8) {
        self.audition_note_at(index, pitch, AUDITION_VELOCITY);
    }

    /// Sounds one note as hard as it is written, which is what the velocity tool wants to hear.
    ///
    /// Struck once, when the note is taken hold of, and not again as the drag runs: what the
    /// gesture is *for* is the level it started from, and restriking every few pixels would turn
    /// setting a dynamic into a drum roll.
    pub(crate) fn audition_at(&mut self, pitch: u8, velocity: f32) {
        let Some(track) = self.selected_track else {
            return;
        };
        self.sound(track, vec![pitch], velocity, None);
    }

    /// Sounds the note a piano-roll gesture actually grabbed.
    pub(crate) fn audition_note_at(&mut self, index: usize, pitch: u8, velocity: f32) {
        let Some(track) = self.selected_track else {
            return;
        };
        self.sound(track, vec![pitch], velocity, Some(index));
    }

    /// Plays a moved selection as a timed phrase; identical pointer updates do not restart it.
    pub(crate) fn audition_moved_notes(&mut self, clip: ClipId, origins: &[(usize, Ticks, u8)]) {
        if let [(index, _, _)] = origins {
            if let Some((track, notes)) = self.project().midi_clip(clip)
                && let Some(note) = notes.notes.get(*index)
            {
                let pitch = note.pitch;
                if !self.is_auditioning(pitch) {
                    self.sound(track, vec![pitch], AUDITION_VELOCITY, Some(*index));
                }
            }
            return;
        }
        let indices: Vec<_> = origins.iter().map(|(index, _, _)| *index).collect();
        let Some(preview) = self.session.note_selection_preview(clip, &indices) else {
            self.stop_audition();
            return;
        };
        if self.note_selection_preview.as_ref() == Some(&preview) {
            return;
        }
        self.stop_audition();
        self.session.play_note_selection_preview(&preview);
        if self.session.audio_suspended() {
            self.pending_audition = Some(crate::project_windows::AuditionRequest::Selection(
                preview.clone(),
            ));
        }
        self.note_selection_preview = Some(preview);
    }

    /// Sounds the chord in force at `tick`, and says so when nothing can play it.
    ///
    /// The instrument is borrowed rather than required to be selected: harmony belongs to the
    /// timeline, and the point of writing it first is that the parts do not exist yet.
    ///
    /// Safe to call on every pointer move, which is what lets one gesture sweep a progression. A
    /// chord already sounding is left alone rather than struck again — retriggering it every few
    /// pixels would turn a sweep into a machine gun — and moving off the end of the chords goes
    /// quiet, because that is what is written there.
    pub(crate) fn audition_chord(&mut self, tick: Ticks) {
        let pitches = self.session.harmony_voicing(tick);
        let sounding = self
            .auditioning
            .as_ref()
            .map(|(_, pitches)| pitches.as_slice());
        match audition_for(sounding, &pitches) {
            Audition::Silence => self.stop_audition(),
            Audition::Hold => {}
            Audition::Strike => match self.session.audition_track(self.selected_track) {
                Some(track) => self.sound(track, pitches, CHORD_VELOCITY, None),
                None => self.set_status(self.t(Key::NoInstrumentToHearItOn)),
            },
        }
    }

    /// Sounds a set of notes, replacing anything already sounding.
    pub(crate) fn sound(
        &mut self,
        track: TrackId,
        pitches: Vec<u8>,
        velocity: f32,
        note_index: Option<usize>,
    ) {
        self.stop_audition();
        if self.session.audio_suspended() {
            self.pending_audition = Some(crate::project_windows::AuditionRequest::Notes {
                track,
                pitches,
                velocity,
                note_index,
            });
            return;
        }
        // A voiced singer track auditions through its own voice: the grabbed note is sung
        // by the model off the main thread and played back as audio, so what a drag sounds
        // like is what the take will sing. The formant preview remains for tracks with no
        // voice yet, and chords stay on the instrument path — nothing polyphonic has a
        // syllable.
        match pitches.as_slice() {
            &[pitch] if self.wish_sung_preview(track, pitch, note_index) => {}
            _ => self.session.notes_on(track, &pitches, velocity),
        }
        self.auditioning = Some((track, pitches));
    }

    /// Files a wish for one sung preview note, when the track sings at all.
    ///
    /// Answers `false` for everything that belongs on the ordinary note-on path: a track
    /// that is not a singer, and a singer with no voice chosen. A cached render plays at
    /// once; anything else waits — at most a frame — for the repaint poll, which is the
    /// nearest thing to an executor a pointer press has.
    fn wish_sung_preview(&mut self, track: TrackId, pitch: u8, note_index: Option<usize>) -> bool {
        let Some(singer) = self
            .project()
            .track(track)
            .and_then(|entry| entry.kind.as_singer())
        else {
            return false;
        };
        let Some(voice) = singer.voice.as_ref() else {
            return false;
        };
        let seed = singer.take.as_ref().map(|take| take.seed).unwrap_or(0);
        let Some(resolved) = voice.path.resolve(self.session.project_folder()) else {
            return false;
        };
        let key = SungPreviewKey {
            voice: resolved,
            speaker: voice.speaker.clone(),
            seed,
            pitch,
            phonemes: self.selected_phonemes(track, note_index),
        };
        if let Some(buffer) = self.sung_previews.get(&key) {
            let buffer = Arc::clone(buffer);
            self.session.play_singer_preview(track, &buffer);
            self.sung_preview_wish = None;
            return true;
        }
        self.sung_preview_wish = Some(SungPreviewWish { track, key });
        true
    }

    /// The syllable the grabbed note carries.
    ///
    /// Empty when nothing selected sits on this track — the keyboard strip at the left edge
    /// has no words to offer — and the pipeline sings that as its placeholder vowel.
    fn selected_phonemes(&self, track: TrackId, note_index: Option<usize>) -> Vec<String> {
        let Some(clip) = self.selected_clip else {
            return Vec::new();
        };
        let Some((owner, clip)) = self.project().midi_clip(clip) else {
            return Vec::new();
        };
        if owner != track {
            return Vec::new();
        }
        audition_note_index(note_index, &self.selected_notes)
            .and_then(|index| clip.notes.get(index))
            .map(|note| note.phonemes.clone())
            .unwrap_or_default()
    }

    /// Releases whatever is being auditioned.
    pub(crate) fn stop_audition(&mut self) {
        self.pending_audition = None;
        if self.note_selection_preview.take().is_some() {
            self.session.stop_note_selection_preview();
        }
        // A wish nobody is holding a note for any more is withdrawn rather than played
        // late; the render still lands in the cache for the next pass over that pitch.
        self.sung_preview_wish = None;
        if let Some((track, pitches)) = self.auditioning.take() {
            self.session.notes_off(track, &pitches);
            if self
                .project()
                .track(track)
                .is_some_and(|entry| entry.kind.is_singer())
            {
                self.session.stop_singer_preview(track);
            }
        }
    }

    /// Whether `pitch` is the only thing sounding, which is what a note drag needs to know.
    pub(crate) fn is_auditioning(&self, pitch: u8) -> bool {
        self.auditioning
            .as_ref()
            .is_some_and(|(_, pitches)| pitches.as_slice() == [pitch])
    }

    // ---------------------------------------------------------------- chrome

    /// Sets the status line.
    pub(crate) fn set_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
        self.status_failed = false;
    }

    /// Publishes a live graph, monitor, or hosted-renderer failure on the status line once.
    pub(crate) fn report_graph_resource_error(&mut self) {
        let error = self
            .session
            .take_graph_resource_error()
            .or_else(|| self.session.take_monitor_configuration_error())
            .map(SessionError::Engine)
            .or_else(|| {
                self.session
                    .take_vst3_render_error()
                    .map(SessionError::Vst3)
            })
            .or_else(|| {
                self.session
                    .take_blocked_plugin()
                    .map(SessionError::UntrustedPlugin)
            });
        if let Some(error) = error {
            let text = crate::i18n::error_text(&error, self.language());
            self.set_failed_status(text);
        }
    }

    /// Notices another writer at the open project — the MCP door, a sync service, anything
    /// with the file — and obeys [`external_change_action`]: reload where nothing would be
    /// lost, offer a button where something would, withdraw the offer once the file is ours
    /// again (a manual save takes it back).
    pub(crate) fn watch_disk(&mut self, cx: &mut gpui::Context<Self>) {
        if self.background_command.is_some() || self.disk_watch_task.is_some() {
            return;
        }
        const DISK_WATCH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);
        if self
            .last_disk_watch
            .is_some_and(|at| at.elapsed() < DISK_WATCH_INTERVAL)
        {
            return;
        }
        self.last_disk_watch = Some(std::time::Instant::now());
        let Some(job) = self.session.begin_disk_watch() else {
            return;
        };
        self.disk_watch_task_generation = self.disk_watch_task_generation.wrapping_add(1);
        let id = self.disk_watch_task_generation;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.disk_watch_task = Some(DiskWatchTaskState {
            id,
            cancelled: Arc::clone(&cancelled),
        });
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&cancelled) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(state) = this.disk_watch_task.as_ref().filter(|state| state.id == id)
                else {
                    return;
                };
                let was_cancelled = state.cancelled.load(Ordering::Relaxed);
                this.disk_watch_task = None;
                if was_cancelled {
                    return;
                }
                let Some(modified) =
                    result.and_then(|result| this.session.continue_disk_watch(result))
                else {
                    return;
                };
                this.apply_external_change(modified, cx);
            });
        })
        .detach();
    }

    fn apply_external_change(&mut self, modified: bool, cx: &mut gpui::Context<Self>) {
        match external_change_action(
            modified,
            self.session.is_dirty(),
            self.external_change.is_some(),
        ) {
            ExternalChange::Nothing => {}
            ExternalChange::Withdraw => {
                self.external_change = None;
                cx.notify();
            }
            ExternalChange::Reload => {
                self.external_change = None;
                if let Some(path) = self.session.path().map(std::path::Path::to_path_buf) {
                    self.reload_external_changes_at(path, cx);
                }
            }
            ExternalChange::Offer => {
                if let Some(path) = self.session.path().map(std::path::Path::to_path_buf) {
                    self.external_change = Some(path);
                    let line = self.t(Key::ExternalChangeConflict).to_string();
                    self.set_failed_status(line);
                    cx.notify();
                }
            }
        }
    }

    /// Reloads the open document after an external writer updated it on disk.
    pub(crate) fn reload_external_changes_at(
        &mut self,
        path: PathBuf,
        cx: &mut gpui::Context<Self>,
    ) {
        let same_open = self.session.path().is_some_and(|open| {
            open == path
                || std::fs::canonicalize(open)
                    .ok()
                    .zip(std::fs::canonicalize(&path).ok())
                    .is_some_and(|(a, b)| a == b)
        });
        if !same_open {
            return;
        }
        match self.session.reload_external_changes() {
            Ok(missing) => {
                self.reset_drum_analysis();
                self.external_change = None;
                self.resync_selection();
                self.cancel_auto_sing();
                self.invalidate_sung_previews();
                self.set_status(self.t(Key::AgentReloaded));
                if !missing.is_empty() {
                    self.show_missing_notice(&missing);
                }
            }
            Err(error) => {
                self.external_change = Some(path);
                let text = crate::i18n::error_text(&error, self.language());
                self.set_failed_status(text);
            }
        }
        cx.notify();
    }

    /// Persists agent preferences supplied by the Settings window. A failed write leaves live
    /// settings untouched.
    pub(crate) fn agent_apply_preferences_with<E>(
        &mut self,
        preferences: auris_session::AgentPreferences,
        save: impl FnOnce(&auris_session::Settings) -> Result<(), E>,
    ) -> Result<(), E> {
        if preferences == self.settings.agent {
            return Ok(());
        }
        let previous = std::mem::replace(&mut self.settings.agent, preferences);
        if let Err(error) = save(&self.settings) {
            self.settings.agent = previous;
            return Err(error);
        }
        self.agent_terminal.workshop.preferences = self.settings.agent.clone();
        Ok(())
    }

    /// Stops an in-flight external-change hash at its next streamed chunk boundary.
    pub(crate) fn cancel_disk_watch(&mut self) {
        if let Some(state) = self.disk_watch_task.take() {
            state.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Reports a failure on the status line, in the colour of one.
    ///
    /// Separate from [`Self::set_status`] because the status bar had no error colour at all:
    /// a command that could not be carried out was reported in the same pale grey as the sample
    /// rate beside it.
    pub(crate) fn set_failed_status(&mut self, status: impl Into<String>) {
        self.status = status.into();
        self.status_failed = true;
    }

    /// The document name shown in the application title bar.
    ///
    /// Window chrome owns the product name and save marker separately; keeping this value
    /// document-only lets Atelier centre the title without duplicating application branding.
    pub(crate) fn document_title(&self) -> String {
        if self.session.is_untitled() {
            return self.t(Key::DocumentUntitled).to_owned();
        }
        self.session.document_title()
    }

    /// Window title, marking unsaved changes the way every editor does.
    pub(crate) fn window_title(&self) -> String {
        let name = self.document_title();
        if self.session.is_dirty() {
            format!("{name} • Auris Studio")
        } else {
            format!("{name} — Auris Studio")
        }
    }

    // ---------------------------------------------------------------- settings

    /// Switches the audio backend and remembers the choice.
    ///
    /// Returns the status line to show. Saving is best-effort: failing to write a preferences
    /// file must not undo a device change that already worked.
    pub(crate) fn apply_audio_preferences(
        &mut self,
        audio: AudioPreferences,
    ) -> Result<String, SessionError> {
        self.session.set_audio_preferences(audio)?;
        self.settings.audio = self.session.audio_preferences().clone();
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }

        let line = audio_line(
            &self.session.audio_status(),
            self.session.audio_suspended(),
            self.language,
        );
        self.set_status(line.clone());
        Ok(line)
    }

    /// Starts measuring the input latency, saying so in the status line.
    pub(crate) fn start_input_calibration(&mut self) -> Result<(), SessionError> {
        self.session.start_input_calibration()?;
        self.set_status(Key::MeasuringInputLatency.get(self.language).to_owned());
        Ok(())
    }

    /// Forgets the measured input latency for the devices open now, and saves that.
    pub(crate) fn clear_input_calibration(&mut self) {
        self.session.clear_input_calibration();
        self.settings.audio = self.session.audio_preferences().clone();
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Keeps the result of a latency measurement that has just finished, and reports it.
    ///
    /// Polled, because the measurement ends when its clicks have played rather than when anybody
    /// does anything.
    fn finish_input_calibration(&mut self) {
        let Some(result) = self.session.take_input_calibration() else {
            return;
        };
        let line = match result {
            Ok(found) => {
                self.settings.audio = self.session.audio_preferences().clone();
                if let Err(error) = self.save_settings() {
                    log::warn!("could not save settings: {error}");
                }
                messages::input_latency_measured(self.language, found.offset_ms, found.spread_ms)
            }
            Err(error) => crate::i18n::error_text(&error, self.language),
        };
        self.set_status(line);
    }

    /// Starts a tap-along measuring the typing keyboard, saying so in the status line.
    pub(crate) fn start_typing_calibration(&mut self) -> Result<(), SessionError> {
        self.session.start_typing_calibration()?;
        self.set_status(Key::TappingAlong.get(self.language).to_owned());
        Ok(())
    }

    /// Starts a tap-along measuring a MIDI keyboard, waking the output it needs first.
    pub(crate) fn start_midi_calibration(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(), SessionError> {
        // A project opens with its output asleep, and a click nobody can hear is a measurement
        // that stalls; the keyboard has to be listened to by this project too.
        if !self.acquire_audio(cx) {
            return Err(SessionError::CalibrationStalled);
        }
        self.session.set_midi_input(self.settings.midi.enabled);
        self.session.start_midi_calibration()?;
        self.set_status(Key::MidiTappingAlong.get(self.language).to_owned());
        Ok(())
    }

    /// Forgets the measured MIDI keyboard latency, and saves that.
    pub(crate) fn clear_midi_calibration(&mut self) {
        self.session.clear_midi_calibration();
        self.settings.audio = self.session.audio_preferences().clone();
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Keeps the result of a MIDI tap-along that has just finished, and reports it.
    fn finish_midi_calibration(&mut self) {
        let Some(result) = self.session.take_midi_calibration() else {
            return;
        };
        let line = match result {
            Ok(found) => {
                self.settings.audio = self.session.audio_preferences().clone();
                if let Err(error) = self.save_settings() {
                    log::warn!("could not save settings: {error}");
                }
                messages::typing_latency_measured(self.language, found.offset_ms, found.spread_ms)
            }
            Err(error) => crate::i18n::error_text(&error, self.language),
        };
        self.set_status(line);
    }

    /// Forgets the measured typing latency, and saves that.
    pub(crate) fn clear_typing_calibration(&mut self) {
        self.session.clear_typing_calibration();
        self.settings.audio = self.session.audio_preferences().clone();
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Keeps the result of a tap-along that has just finished, and reports it.
    fn finish_typing_calibration(&mut self) {
        let Some(result) = self.session.take_typing_calibration() else {
            return;
        };
        let line = match result {
            Ok(found) => {
                self.settings.audio = self.session.audio_preferences().clone();
                if let Err(error) = self.save_settings() {
                    log::warn!("could not save settings: {error}");
                }
                messages::typing_latency_measured(self.language, found.offset_ms, found.spread_ms)
            }
            Err(error) => crate::i18n::error_text(&error, self.language),
        };
        self.set_status(line);
    }

    /// Switches the interface language and remembers the choice.
    ///
    /// `preference` of `None` means "follow the system", which is what a fresh install does.
    /// Saving is best-effort: a preferences file that cannot be written must not undo a change
    /// the user can already see.
    pub(crate) fn apply_language(&mut self, preference: Option<Language>, cx: &mut App) {
        self.settings.language = preference;
        self.language = self.settings.language();
        crate::install_component_language(self.language, cx);
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
        // The system menu bar belongs to the platform, not to a view, so it is rebuilt rather
        // than re-rendered — nothing would redraw it otherwise. The in-window bar is a view and
        // needs none of this; it reads `self.language` on the next frame.
        let state = crate::menu::MenuState {
            can_undo: self.session.can_undo(),
            can_redo: self.session.can_redo(),
            looping: self.project().loop_enabled,
            punching: self.project().punch_enabled,
            recording: self.session.is_recording(),
            monitoring: self.session.monitoring(),
            metronome: self.session.metronome(),
            musical_typing: self.session.typing_keyboard().enabled(),
            step_input: self.session.step_input().is_some(),
        };
        cx.set_menus(crate::menu::menus(self.language, &self.panels, state));
        self.native_menu_snapshot = Some((self.language, self.panels.clone(), state));
        if let Some(handle) = self.settings_window {
            let appearance = self.appearance.clone();
            cx.defer(move |cx| {
                let _ = handle.update(cx, move |settings, _, cx| {
                    settings.sync_appearance(appearance, preference);
                    cx.notify();
                });
            });
        }
        if let Some(handle) = self.voice_setup_window {
            let theme = self.theme.clone();
            let language = self.language;
            let _ = handle.update(cx, move |setup, window, cx| {
                setup.sync_appearance(theme, language);
                window.set_window_title(Key::VoiceSetupTitle.get(language));
                cx.notify();
            });
        }
        let name = self.language.endonym();
        self.set_status(messages::language_changed(self.language, name));
    }

    /// Repaints the window in another colour scheme, and remembers the choice.
    ///
    /// Everything visual reads the current theme on the next frame, so there is nothing to
    /// invalidate. Tooltips read the matching gpui global because they live outside this view;
    /// the floating plugin editor re-reads this field every frame, and the settings window
    /// receives the matching appearance after the current event finishes.
    pub(crate) fn apply_scheme(&mut self, id: &str, cx: &mut App) {
        let mut appearance = self.appearance.clone();
        appearance.scheme = id.to_owned();
        if let Err(error) = self.apply_appearance(appearance, cx) {
            log::warn!("could not save the colour scheme: {error}");
        }
        let name = self.appearance.selected_scheme().name.to_owned();
        self.set_status(messages::scheme_changed(self.language(), &name));
    }

    /// Applies and saves palette and font choices, retaining live changes if saving fails.
    pub(crate) fn apply_appearance(
        &mut self,
        appearance: Appearance,
        cx: &mut App,
    ) -> std::io::Result<()> {
        if self.appearance.titlebar_menus != appearance.titlebar_menus {
            self.close_menu_bar();
        }
        self.appearance = appearance.normalised();
        self.theme = self.appearance.theme();
        self.theme.install(cx);
        let saved = self.appearance.save();
        if let Some(handle) = self.settings_window {
            let appearance = self.appearance.clone();
            let language = self.settings.language;
            // Settings may have initiated this change while its window is still being updated.
            // Defer the snapshot so the originating window receives it as well as other windows.
            cx.defer(move |cx| {
                let _ = handle.update(cx, move |settings, _, cx| {
                    settings.sync_appearance(appearance, language);
                    cx.notify();
                });
            });
        }
        if let Some(handle) = self.voice_setup_window {
            let theme = self.theme.clone();
            let language = self.language;
            let _ = handle.update(cx, move |setup, window, cx| {
                setup.sync_appearance(theme, language);
                window.set_window_title(Key::VoiceSetupTitle.get(language));
                cx.notify();
            });
        }
        saved
    }

    /// Installs an edited keymap and remembers it.
    pub(crate) fn apply_keymap(&mut self, keymap: Keymap, cx: &mut App) {
        keymap.apply(cx);
        self.keymap = keymap;
        self.save_input();
    }

    /// Installs edited pointer gestures and remembers them.
    pub(crate) fn apply_pointer_gestures(&mut self, pointer: PointerGestures) {
        self.pointer = pointer;
        self.save_input();
    }

    /// Turns autosaving on or off and remembers the choice.
    ///
    /// Best-effort on the file, like every other preference: a settings file that cannot be
    /// written must not undo a change the user can already see working.
    pub(crate) fn apply_autosave(&mut self, enabled: bool) {
        if !enabled {
            self.cancel_autosave_task();
        }
        self.session.set_autosave(enabled);
        self.settings.autosave = enabled;
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Turns note-length snapping on or off and remembers the choice.
    pub(crate) fn apply_snap_note_lengths(&mut self, enabled: bool) {
        self.settings.snap_note_lengths = enabled;
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Turns background-task desktop notifications on or off and remembers the choice.
    pub(crate) fn apply_desktop_notifications(&mut self, enabled: bool) {
        self.settings.desktop_notifications = enabled;
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Returns whether this project's main window or one of its auxiliary/settings windows
    /// currently has OS focus.
    pub(crate) fn owns_active_window(&self, cx: &gpui::App) -> bool {
        #[cfg(test)]
        if let Some(unfocused) = self.force_window_unfocused_for_test {
            return !unfocused;
        }
        let Some(active) = cx.active_window() else {
            return false;
        };
        let active_id = active.window_id();
        self.project_window == Some(active_id)
            || self
                .auxiliary_windows
                .values()
                .any(|handle| handle.window_id() == active_id)
            || self
                .settings_window
                .as_ref()
                .is_some_and(|handle| handle.window_id() == active_id)
    }

    /// Sends a system desktop notification when desktop notifications are enabled and none of
    /// this project's windows currently hold focus.
    pub(crate) fn notify_background_task(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        cx: &gpui::App,
    ) {
        if !self.settings.desktop_notifications || self.owns_active_window(cx) {
            return;
        }
        let notification = crate::notifications::DesktopNotification {
            title: title.into(),
            body: body.into(),
        };
        #[cfg(test)]
        self.sent_notifications.push(notification.clone());
        crate::notifications::send(notification);
    }

    /// Installs and saves toolbar preferences without changing the document.
    pub(crate) fn apply_toolbar(&mut self, toolbar: auris_session::ToolbarPreferences) {
        self.settings.toolbar = toolbar;
        if let Err(error) = self.save_settings() {
            self.set_status(error.to_string());
        }
    }

    /// Chooses where singer voices run their inference, and remembers the choice.
    ///
    /// Cannot fail here: the session only drops its cached models, and whether the GPU
    /// actually answers is found out — and reported — by the next render that asks for it.
    pub(crate) fn apply_singer_acceleration(&mut self, acceleration: Acceleration) {
        self.cancel_auto_sing();
        self.invalidate_sung_previews();
        self.sung_failures.clear();
        self.session.set_singer_acceleration(acceleration);
        self.settings.singer_acceleration = acceleration;
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Installs how the VOICEVOX Engine is found and started, and remembers it.
    ///
    /// A running Engine is left as it is; the next start reads the new preferences.
    pub(crate) fn apply_voicevox_preferences(
        &mut self,
        preferences: auris_session::VoicevoxPreferences,
    ) {
        auris_session::VoicevoxSupervisor::global().set_preferences(preferences.clone());
        self.settings.voicevox = preferences;
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Points the session's Japanese text frontend at a dictionary folder, and remembers it.
    ///
    /// The error comes back in the user's language for the settings window to show beside the
    /// control — a wrong path should fail at the screen that names it, not under a lyric typed
    /// an hour later — and nothing changes when it does.
    pub(crate) fn apply_japanese_dictionary(
        &mut self,
        folder: Option<std::path::PathBuf>,
    ) -> Result<(), String> {
        self.session
            .set_japanese_dictionary(folder.as_deref())
            .map_err(|error| crate::i18n::error_text(&error, self.language()))?;
        self.settings.japanese_dictionary = folder;
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
        Ok(())
    }

    /// Takes note of where the window is, without writing anything.
    ///
    /// Every frame, because there is no event for "the window has settled": a drag of the title
    /// bar is a hundred small moves and gpui reports the bounds rather than the gesture. Reading
    /// them is free; the file is written once, when the window is put away.
    pub(crate) fn remember_window(&mut self, window: &gpui::Window) {
        let bounds = match window.window_bounds() {
            gpui::WindowBounds::Windowed(bounds) => bounds,
            // The restore size in both cases, which is what a maximised window should come back
            // to when it is unmaximised. Its *current* rectangle is the whole screen, and saving
            // that would leave a window that fills the display and cannot be made smaller by
            // unmaximising it.
            gpui::WindowBounds::Maximized(bounds) | gpui::WindowBounds::Fullscreen(bounds) => {
                bounds
            }
        };
        self.settings.window = Some(WindowPlacement {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            maximized: window.is_maximized(),
        });
    }

    /// Writes the settings file, so where the window is now is where it opens next time.
    ///
    /// Called on the way out rather than on every move: a settings file rewritten a hundred times
    /// while a window is dragged is a hundred writes to answer a question nobody asked yet.
    /// Best-effort, like every other preference.
    pub(crate) fn save_window_placement(&self) {
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Installs and saves how a bounce is written.
    ///
    /// Nothing in the running session reads it — an export takes a copy when it starts — so
    /// unlike the audio preferences this cannot fail and has nothing to restart.
    pub(crate) fn apply_export(&mut self, export: ExportPreferences) {
        // An export form confirmed as it opened has nothing to remember.
        if self.settings.export == export {
            return;
        }
        self.settings.export = export;
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Writes the input settings file.
    ///
    /// Best-effort: a preferences file that cannot be written must not undo a change the user
    /// can already see working.
    fn save_input(&self) {
        let settings = InputSettings {
            keys: self.keymap.clone(),
            pointer: self.pointer,
        };
        if let Err(error) = settings.save() {
            log::warn!("could not save input settings: {error}");
        }
    }

    /// Opens the settings window, or brings the open one forward.
    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        if crate::project_windows::installed(cx) {
            self.refresh_shared_settings();
        }
        if let Some(handle) = self.settings_window
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }

        // Gather everything the window needs *before* opening it: the constructor runs inside
        // this update, and reading `self` back through the entity handle would panic.
        let app = cx.entity().downgrade();
        let appearance = self.appearance.clone();
        let devices = crate::settings_window::AudioDevices {
            output: self.session.output_devices(),
            input: self.session.input_devices(),
        };
        let audio = self.session.audio_preferences().clone();
        let live = self.session.audio_status();
        let keymap = self.keymap.clone();
        let language = self.settings.language;
        let pointer = self.pointer;
        let autosave = self.session.autosave_enabled();
        let auto_update = self.settings.auto_update;
        let desktop_notifications = self.settings.desktop_notifications;
        let snap_note_lengths = self.settings.snap_note_lengths;
        let toolbar = self.settings.toolbar.clone();
        let dictionary = self.settings.japanese_dictionary.clone();
        let singer_acceleration = self.settings.singer_acceleration;
        let voice_paths = self.settings.voice_paths.clone();
        let voice_library_revision = self.voice_library_revision;
        let export = self.settings.export;
        let panels = self.panels.clone();
        let agent = self.settings.agent.clone();
        let midi = self.settings.midi.clone();
        let voicevox = self.settings.voicevox.clone();

        // Wide enough for the navigation column and a page beside it at its reading width.
        let bounds = Bounds::centered(None, size(px(820.), px(640.)), cx);
        let opened = crate::native_window::open(
            cx,
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(480.0), px(360.0))),
                focus: true,
                ..crate::titlebar::options(self.t(Key::Settings))
            },
            |_, cx| {
                cx.new(|cx| {
                    SettingsWindow::new(
                        app,
                        appearance,
                        devices,
                        audio,
                        live,
                        keymap,
                        language,
                        pointer,
                        autosave,
                        auto_update,
                        desktop_notifications,
                        snap_note_lengths,
                        toolbar,
                        dictionary,
                        singer_acceleration,
                        voice_paths,
                        voice_library_revision,
                        export,
                        panels,
                        agent,
                        midi,
                        voicevox,
                        cx,
                    )
                })
            },
        );
        match opened {
            Ok(handle) => self.settings_window = Some(handle),
            Err(error) => {
                let text =
                    messages::failed(self.language, self.t(Key::Settings), error.to_string());
                self.set_status(text);
            }
        }
    }

    /// Opens Settings at a category named by the control that led there.
    pub(crate) fn open_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.open_settings(cx);
        if let Some(handle) = self.settings_window {
            let _ = handle.update(cx, |settings, window, cx| {
                settings.show_tab(tab, window, cx);
            });
        }
    }

    // ---------------------------------------------------------------- panels

    /// Shows `panel` when it is hidden, and hides it when its dock is showing it.
    pub(crate) fn toggle_panel(&mut self, panel: Panel) {
        self.panels.toggle(panel);
        self.remember_layout();
    }

    /// Shows `panel`, for the commands that open one as a side effect of something else.
    ///
    /// Nothing is written unless the arrangement actually changed: opening a clip in the roll is a
    /// double-click, and the roll is usually already showing.
    pub(crate) fn show_panel(&mut self, panel: Panel) {
        let before = self.panels.clone();
        self.panels.show(panel);
        if self.panels != before {
            self.remember_layout();
        }
    }

    /// Moves `panel` into `dock`, and shows it there.
    pub(crate) fn dock_panel(&mut self, panel: Panel, dock: Dock) {
        self.panels.move_to(panel, dock);
        self.remember_layout();
    }

    /// Chrome reserved around the docks, including responsive transport controls.
    pub(crate) fn chrome_height(&self) -> Pixels {
        crate::titlebar::HEIGHT + self.transport_height + Metrics::STATUS_HEIGHT
    }

    /// Applies a dock resize drag.
    pub(crate) fn resize_dock(&mut self, dock: Dock, start_size: Pixels, delta: Pixels) {
        // What the dock could grow into before the arrangement stops being usable. A side dock
        // reads the arrangement's *painted* width rather than the window's, so the clamp and the
        // hit tests are measuring the same thing.
        let available = match dock {
            Dock::Bottom => {
                self.viewport_height
                    - self.chrome_height()
                    - self.project_tabs_height()
                    - PanelLayout::MIN_ARRANGEMENT
            }
            Dock::Left | Dock::Right => {
                start_size + self.arrangement_width - PanelLayout::MIN_ARRANGEMENT_WIDTH
            }
        };
        self.panels.set_size(
            dock,
            PanelLayout::resized(dock, start_size, delta, available),
        );
    }

    /// Applies a track-header column resize drag.
    pub(crate) fn resize_headers(&mut self, start_width: Pixels, delta: Pixels) {
        self.panels.header_width = PanelLayout::resized_headers(start_width, delta);
    }

    /// Applies a lane-height drag.
    ///
    /// Nothing is clamped on the way in. `Session::set_track_height` holds the floor and the
    /// ceiling and is tested against both, and a second copy of the same two numbers up here
    /// would be a second place for them to drift — the header draws whatever the document ended
    /// up with, so the two cannot disagree.
    pub(crate) fn resize_track(&mut self, track: TrackId, start_height: f32, delta: Pixels) {
        let _ = self
            .session
            .set_track_height(track, start_height + f32::from(delta));
    }

    /// Writes the arrangement down, so the next launch opens the way this one was left.
    ///
    /// A failure is logged and nothing else: not being able to write a preference is no reason to
    /// refuse to move a panel.
    pub(crate) fn remember_layout(&self) {
        if let Err(error) = self.panels.save() {
            log::warn!("could not write {}: {error}", PanelLayout::path().display());
        }
    }

    // ---------------------------------------------------------------- geometry

    /// How far the left-hand dock pushes everything to its right.
    ///
    /// Only used by the fallbacks below, which answer for the frame before anything has been
    /// painted; every frame after that reads the painted bounds instead.
    fn left_dock_offset(&self) -> Pixels {
        match self.panels.showing(Dock::Left) {
            Some(_) => self.panels.size(Dock::Left) + Metrics::SPLITTER,
            None => px(0.0),
        }
    }

    /// Origin of the arrangement's clip lanes, taken from where they were last painted.
    pub(crate) fn lanes_origin(&self) -> Point<Pixels> {
        self.canvas.lanes.get().map_or_else(
            || {
                point(
                    self.left_dock_offset() + self.panels.header_width,
                    self.chrome_height() + self.project_tabs_height() - Metrics::STATUS_HEIGHT
                        + self.panels.lanes.header_height(),
                )
            },
            |bounds| bounds.origin,
        )
    }

    /// Origin of the bar ruler, taken from where it was last painted.
    pub(crate) fn timeline_origin(&self) -> Point<Pixels> {
        self.canvas.ruler.get().map_or_else(
            || {
                point(
                    self.left_dock_offset() + self.panels.header_width,
                    self.chrome_height() + self.project_tabs_height() - Metrics::STATUS_HEIGHT,
                )
            },
            |bounds| bounds.origin,
        )
    }
}

#[cfg(test)]
#[path = "singer_tests.rs"]
mod singer_tests;

fn audition_note_index(grabbed: Option<usize>, selected: &BTreeSet<usize>) -> Option<usize> {
    grabbed.or_else(|| selected.iter().next().copied())
}

#[cfg(test)]
mod audition_selection_tests {
    use super::*;

    #[test]
    fn a_grabbed_note_wins_over_the_lowest_selected_index() {
        let selected = [1, 4].into_iter().collect();
        assert_eq!(audition_note_index(Some(4), &selected), Some(4));
        assert_eq!(audition_note_index(None, &selected), Some(1));
    }
}

#[cfg(test)]
mod panel_input_tests {
    use super::*;
    use crate::harness::{click, lane_point, paint, with_a_clip};

    #[gpui::test]
    fn selecting_a_clip_releases_panel_text_without_losing_the_draft(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx, track, clip) = with_a_clip(cx);
        app.update(cx, |this, _| {
            this.panels = Default::default();
            this.panels.show(Panel::Library);
        });
        paint(&app, cx);
        click("library-search", cx);
        paint(&app, cx);
        cx.simulate_input("draft");
        app.read_with(cx, |this, _| {
            assert!(this.taking_text_input());
            assert_eq!(this.library_search, "draft");
        });

        let at = lane_point(&app, cx, track, Ticks(2 * TICKS_PER_QUARTER));
        cx.simulate_click(at, gpui::Modifiers::none());
        paint(&app, cx);
        app.read_with(cx, |this, _| assert_eq!(this.selected_clip, Some(clip)));
        cx.simulate_keystrokes("backspace");
        app.read_with(cx, |this, _| {
            assert!(
                this.session.midi_clip(clip).is_none(),
                "Backspace deletes the selected clip"
            );
            assert!(!this.taking_text_input());
            assert_eq!(
                this.library_search, "draft",
                "leaving a pane preserves its draft"
            );
        });
    }

    #[gpui::test]
    fn pane_focus_does_not_dismiss_an_open_prompt(cx: &mut gpui::TestAppContext) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, _| {
            this.panels = Default::default();
            this.panels.show(Panel::Library);
            this.library_search_focused = true;
            this.open_prompt(crate::ui::prompt::Prompt::new(
                "Time signature",
                crate::ui::prompt::PromptTarget::Signature(Ticks::ZERO),
                "4/4",
            ));
            this.panels.hide(Panel::Library);
        });
        paint(&app, cx);
        cx.update(|window, cx| {
            app.update(cx, |this, _| {
                this.focus_pane(Pane::Arrangement, window);
                assert!(this.prompt.is_some());
            });
            let this = app.read(cx);
            assert!(this.prompt_input.is_focused(window, cx));
        });
        cx.simulate_input("3/4");
        app.read_with(cx, |this, _| {
            assert_eq!(
                this.prompt
                    .as_ref()
                    .and_then(crate::ui::prompt::Prompt::field)
                    .unwrap()
                    .content(),
                "3/4"
            );
        });
    }
}

#[cfg(test)]
mod hidden_panel_input_tests {
    use super::*;
    use crate::harness::{click, lane_point, paint, with_a_clip};

    #[gpui::test]
    fn hiding_a_panel_releases_its_text_and_restores_arrangement_keys(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx, track, clip) = with_a_clip(cx);
        app.update(cx, |this, _| {
            this.panels = Default::default();
            this.panels.show(Panel::Library);
        });
        paint(&app, cx);
        let at = lane_point(&app, cx, track, Ticks(2 * TICKS_PER_QUARTER));
        cx.simulate_click(at, gpui::Modifiers::none());
        click("library-search", cx);
        paint(&app, cx);
        cx.simulate_input("draft");
        cx.dispatch_action(actions::ToggleLibrary);
        paint(&app, cx);
        cx.simulate_keystrokes("backspace");
        app.read_with(cx, |this, _| {
            assert!(!this.panels.is_open(Panel::Library));
            assert!(!this.taking_text_input());
            assert_eq!(this.last_pane, Pane::Arrangement);
            assert!(this.session.midi_clip(clip).is_none());
            assert_eq!(this.library_search, "draft");
        });
    }
}

/// The status line describing what the audio backend ended up doing.
///
/// A window opens with its audio `suspended`: the device is claimed by the first explicit audio
/// command, so a second project window does not take it from the first. Such a window has no
/// running output yet, and saying "no audio output" there would tell somebody with working
/// speakers that they have none.
pub(crate) fn audio_line(
    status: &auris_session::AudioStatus,
    suspended: bool,
    language: Language,
) -> String {
    let engine = crate::ui::recording_ui::output_line(status, suspended, language);
    let gpu = match &status.gpu {
        Some(adapter) => messages::gpu_in_use(language, adapter),
        None => messages::gpu_unavailable(language),
    };
    format!("{engine} · {gpu}")
}

/// One gesture, one undo step — checked by making the gesture rather than by calling what it
/// calls.
///
/// Every drag opens a transaction on the way down and closes it on the way up, and a drag is a
/// hundred pointer moves that each edit the document. The number of steps a gesture leaves behind
/// is invisible on screen: the only way to find out it had become a hundred was to press ⌘Z a
/// hundred times.
#[cfg(test)]
mod window_tests {
    use gpui::TestAppContext;

    use super::AurisApp;
    use auris_session::prelude::{ClipId, TICKS_PER_QUARTER, Ticks};

    use crate::actions;
    use crate::harness::{CLIP_LENGTH, drag, lane_point, with_a_clip};

    /// Halfway along the fixture's clip.
    const HALF_CLIP: Ticks = Ticks(CLIP_LENGTH.0 / 2);

    /// Four beats, the distance these drags travel.
    const FOUR_BEATS: Ticks = Ticks(4 * TICKS_PER_QUARTER);

    /// Where the clip starts now.
    fn start(app: &gpui::Entity<AurisApp>, cx: &gpui::TestAppContext, clip: ClipId) -> Ticks {
        app.read_with(cx, |this, _| {
            this.session
                .midi_clip(clip)
                .expect("the clip is still there")
                .start
        })
    }

    #[gpui::test]
    fn one_drag_takes_one_undo_to_put_back(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = with_a_clip(cx);
        let from = lane_point(&app, cx, track, HALF_CLIP);
        let to = lane_point(&app, cx, track, HALF_CLIP + FOUR_BEATS);

        drag(cx, from, to);
        assert_eq!(start(&app, cx, clip), FOUR_BEATS, "the drag landed");

        cx.dispatch_action(actions::Undo);

        assert_eq!(
            start(&app, cx, clip),
            Ticks::ZERO,
            "one Undo, not one per pointer move"
        );
    }

    /// And the way back out again, since a step that cannot be redone is half a step.
    #[gpui::test]
    fn redo_puts_the_drag_back_where_it_landed(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = with_a_clip(cx);
        let from = lane_point(&app, cx, track, HALF_CLIP);
        let to = lane_point(&app, cx, track, HALF_CLIP + FOUR_BEATS);

        drag(cx, from, to);
        cx.dispatch_action(actions::Undo);
        cx.dispatch_action(actions::Redo);

        assert_eq!(start(&app, cx, clip), FOUR_BEATS);
    }

    /// A gesture that changed nothing must leave nothing behind, or every stray click on the
    /// arrangement costs a step of the history that anybody using it has to walk back through.
    #[gpui::test]
    fn a_gesture_that_moved_nothing_records_no_step(cx: &mut TestAppContext) {
        let (app, cx, track, clip) = with_a_clip(cx);
        // Something to undo *to*, so a spurious step would show up as this not coming back.
        app.update(cx, |this, _| {
            this.session
                .move_clip(clip, FOUR_BEATS)
                .expect("the clip may be moved");
        });
        crate::harness::paint(&app, cx);

        let at = lane_point(&app, cx, track, FOUR_BEATS + HALF_CLIP);
        drag(cx, at, at);

        cx.dispatch_action(actions::Undo);
        assert_eq!(
            start(&app, cx, clip),
            Ticks::ZERO,
            "the one Undo reached the move, so the press left no step of its own"
        );
    }
}
