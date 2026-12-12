//! What the menus, buttons and key bindings do.
//!
//! These are thin: the document work happens in `auris-session`, and what remains here is the
//! desktop half — file dialogs, keeping the selection pointing at something that still exists,
//! moving long work off the main thread, and turning results into a status line.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use auris_i18n::{Key, messages};
use auris_session::prelude::*;
use auris_session::session::{MAX_TRACK_HEIGHT, MIN_TRACK_HEIGHT};
use auris_session::{DeliveryShaping, RecoverySnapshot, SingerTakeState};

use crate::ui::missing_assets::{MissingStatus, missing_status, notice_lines, wants_notice};
use crate::ui::silent_export::PendingExport;
use gpui::{Context, Window};

use crate::app::{
    AudioExportTarget, AurisApp, AutoSing, Drag, ExportDialog, ExportState, SingerFailure,
};
use crate::i18n::{edit_key, error_text};
use crate::ui::drop::{DropAction, DropKind, DropOutcome, Dropped, drop_action};

/// How long the document must hold still before an edited singer track is re-sung.
///
/// Long enough that a run of keystrokes or a chain of drags coalesces into one render,
/// short enough that the voice answers while the edit is still on the editor's mind.
pub(crate) const AUTO_SING_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(800);

/// How many preview renders the cache holds before it is emptied and started over.
///
/// Each is under a second of mono audio; the cap is about bounding a marathon session, not
/// about memory pressure, so wholesale clearing beats bookkeeping an eviction order.
const SUNG_PREVIEW_CACHE: usize = 128;

/// A singer plan and the exact worker-validated model lease that executes it.
struct PreparedSingerRender {
    plan: auris_session::SingPlan,
    model: Arc<std::sync::Mutex<auris_session::VoiceModel>>,
}

/// Identity and UI state shared by a manual singer's model-load and render stages.
#[derive(Clone)]
struct SingerExportLease {
    generation: u64,
    fingerprint: u64,
    folder: Option<PathBuf>,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
}

/// One menu, keyboard, or wheel step through the track-height range.
pub(crate) const TRACK_HEIGHT_STEP: f32 = 0.08;

/// Normalized position for a lane height.
///
/// Logarithmic so the useful compact range is not crushed into the first few pixels by the
/// generous corrupted-document ceiling.
fn track_height_fraction(height: f32) -> f32 {
    let range = MAX_TRACK_HEIGHT / MIN_TRACK_HEIGHT;
    ((height.clamp(MIN_TRACK_HEIGHT, MAX_TRACK_HEIGHT) / MIN_TRACK_HEIGHT).ln() / range.ln())
        .clamp(0.0, 1.0)
}

/// Lane height at a normalized position.
fn track_height_at(fraction: f32) -> f32 {
    let range = MAX_TRACK_HEIGHT / MIN_TRACK_HEIGHT;
    MIN_TRACK_HEIGHT * range.powf(fraction.clamp(0.0, 1.0))
}

/// Where the playhead lands after `direction` steps of `step` from `at`.
///
/// Onto the grid first, then along it. A playhead left between two lines by a click steps onto
/// the next one rather than carrying its offset along for ever, which is what makes the arrow
/// keys a way of *walking the bar* rather than a way of adding a constant. Already on a line, a
/// step is a whole division.
///
/// Never before the start of the song: there is nothing there, and a playhead that could be
/// pushed to a negative tick is one that draws off the left of the ruler.
pub(crate) fn stepped_playhead(at: Ticks, step: Ticks, direction: i64) -> Ticks {
    let step = step.raw().max(1);
    let at = at.raw().max(0);
    let landed = match direction >= 0 {
        // The first line strictly after here, which on a line is the next one along.
        true => at / step * step + step,
        // The first line strictly before here. `at + step - 1` rounds *up* to a line, so
        // subtracting one division from it lands on the line just passed rather than on the one
        // the playhead is already sitting on.
        false => (at + step - 1) / step * step - step,
    };
    Ticks(landed.max(0))
}

/// The track `delta` places along the list from whichever is selected.
///
/// Stops at both ends rather than wrapping. A track list is a column with a top and a bottom, and
/// an arrow key that jumped from the last track to the first would be a keypress somebody has to
/// undo by looking at the screen to find out where they ended up.
///
/// With nothing selected, Down takes the first track and Up the last — the same rule the menu
/// bar's own walk uses, and the only one that puts the first press where the direction points.
pub(crate) fn adjacent_track(
    tracks: &[TrackId],
    selected: Option<TrackId>,
    delta: isize,
) -> Option<TrackId> {
    let at = selected.and_then(|id| tracks.iter().position(|track| *track == id));
    let Some(at) = at else {
        return match delta >= 0 {
            true => tracks.first().copied(),
            false => tracks.last().copied(),
        };
    };
    let last = tracks.len().checked_sub(1)?;
    let landed = (at as isize + delta).clamp(0, last as isize) as usize;
    tracks.get(landed).copied()
}

/// The one-based ordinal for the next note clip created on `track`.
fn next_clip_ordinal(project: &Project, track: TrackId) -> usize {
    project
        .track(track)
        .and_then(|track| track.kind.note_clips())
        .map_or(1, |clips| clips.len() + 1)
}

/// Removes one plugin search path transactionally around the caller's persistence function.
///
/// Keeping this tiny policy independent of the filesystem lets the rollback be exercised without
/// making the process-wide settings directory unwritable underneath concurrently running GPUI
/// tests.
fn remove_plugin_path_and_save(
    settings: &mut Settings,
    path: &Path,
    save: impl FnOnce(&Settings) -> Result<(), SessionError>,
) -> Result<bool, SessionError> {
    let Some(index) = settings
        .plugin_paths
        .iter()
        .position(|candidate| candidate == path)
    else {
        return Ok(false);
    };
    let removed = settings.plugin_paths.remove(index);
    if let Err(error) = save(settings) {
        settings.plugin_paths.insert(index, removed);
        return Err(error);
    }
    Ok(true)
}

impl AurisApp {
    /// Claims the single visible slot for an ordinary long-running command.
    pub(crate) fn start_background_command(
        &mut self,
        label: String,
        measurable: bool,
    ) -> Option<(u64, Arc<AtomicBool>, Option<Arc<AtomicU32>>)> {
        if self.background_command.is_some() {
            self.set_status(self.t(Key::BackgroundCommandBusy).to_string());
            return None;
        }
        self.cancel_autosave_task();
        self.cancel_disk_watch();
        self.background_command_generation = self.background_command_generation.wrapping_add(1);
        let id = self.background_command_generation;
        let cancelled = Arc::new(AtomicBool::new(false));
        let progress = measurable.then(|| Arc::new(AtomicU32::new(0.0_f32.to_bits())));
        self.set_status(label.clone());
        self.background_command = Some(crate::app::BackgroundCommandState {
            id,
            label,
            progress: progress.clone(),
            cancelled: Arc::clone(&cancelled),
        });
        Some((id, cancelled, progress))
    }

    /// Whether a worker result still belongs to the command shown in the status bar.
    fn background_command_is_current(&self, id: u64) -> bool {
        self.background_command
            .as_ref()
            .is_some_and(|state| state.id == id && !state.cancelled.load(Ordering::Relaxed))
    }

    /// Releases the visible worker slot only for the command that owns it.
    fn finish_background_command(&mut self, id: u64) -> bool {
        if !self.background_command_is_current(id) {
            return false;
        }
        self.background_command = None;
        true
    }

    /// Requests cancellation and invalidates the worker's eventual UI handoff.
    pub(crate) fn cancel_background_command(&mut self) {
        let Some(state) = self.background_command.take() else {
            return;
        };
        state.cancelled.store(true, Ordering::Relaxed);
        self.set_status(self.t(Key::BackgroundCommandCancelled).to_string());
    }

    /// Stops a quiet recovery write at its next filesystem boundary.
    pub(crate) fn cancel_autosave_task(&mut self) {
        if let Some(state) = &self.autosave_task {
            state.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Starts a due recovery write without performing filesystem work on the repaint callback.
    pub(crate) fn poll_autosave_task(&mut self, cx: &mut Context<Self>) {
        if self.autosave_task.is_some() || self.background_command.is_some() {
            return;
        }
        let job = match self.session.begin_autosave_job() {
            Ok(Some(job)) => job,
            Ok(None) => return,
            Err(error) => {
                self.set_failed_status(self.failure(Key::CmdSave, &error));
                return;
            }
        };
        self.autosave_task_generation = self.autosave_task_generation.wrapping_add(1);
        let id = self.autosave_task_generation;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.autosave_task = Some(crate::app::AutosaveTaskState {
            id,
            cancelled: Arc::clone(&cancelled),
        });
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&cancelled) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(state) = this.autosave_task.as_ref().filter(|state| state.id == id) else {
                    return;
                };
                let cancelled = Arc::clone(&state.cancelled);
                this.autosave_task = None;
                match result {
                    Ok(Some(result)) => {
                        let _ = this.session.continue_autosave(result, cancelled.as_ref());
                    }
                    Ok(None) => this.session.reschedule_autosave(),
                    Err(error) => {
                        this.set_failed_status(this.failure(Key::CmdSave, &error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// How far one press of an arrow key moves something.
    ///
    /// The editing grid, except where the grid is off. Off is a division of one tick — the finest
    /// position the document can hold — and stepping a tick at a time is an arrow key held down
    /// for a bar and a half to cross a beat. Nothing about switching snapping off says the
    /// keyboard should stop being useful, so off means a beat here.
    pub(crate) fn step_ticks(&self) -> Ticks {
        match self.project().grid {
            grid if grid.raw() > 1 => grid,
            _ => Ticks(TICKS_PER_QUARTER),
        }
    }

    /// Walks the playhead one division along the grid.
    pub(crate) fn step_playhead(&mut self, direction: i64) {
        let landed = stepped_playhead(self.playhead_ticks(), self.step_ticks(), direction);
        self.seek(landed);
    }

    /// Moves the selection one track up or down the list.
    pub(crate) fn select_adjacent_track(&mut self, delta: isize) {
        let tracks: Vec<TrackId> = self.project().tracks.iter().map(|track| track.id).collect();
        if let Some(next) = adjacent_track(&tracks, self.selected_track, delta) {
            self.select_track(next);
            // The header column scrolls independently of the selection, so stepping past the
            // bottom of the panel would otherwise select a track nobody can see.
            self.reveal_track(next);
        }
    }

    /// Moves the selected notes one division along the grid.
    ///
    /// Silently does nothing with no clip open or nothing selected, which is what a nudge should
    /// do: it is a key somebody presses several times in a row, and a status line on each press
    /// saying there is nothing to move would be four complaints for one mistake.
    pub(crate) fn nudge_notes(&mut self, direction: i64) {
        let Some(clip) = self.selected_clip else {
            return;
        };
        let origins = self.selected_note_origins(clip);
        if origins.is_empty() {
            return;
        }
        let delta = Ticks(self.step_ticks().raw() * direction);
        let _ = self.session.move_notes(clip, &origins, delta, 0);
    }

    /// Moves the selected clips one division along the grid.
    pub(crate) fn nudge_clips(&mut self, direction: i64) {
        let origins = self.selected_clip_origins();
        if origins.is_empty() {
            return;
        }
        let delta = Ticks(self.step_ticks().raw() * direction);
        let _ = self.session.move_clips(&origins, delta);
    }

    /// Selects a track and points the piano roll at a clip that belongs to it.
    pub(crate) fn select_track(&mut self, track: TrackId) {
        if self.selected_track == Some(track) {
            return;
        }
        self.stop_audition();
        self.selected_track = Some(track);
        self.selected_notes.clear();
        // The clip selection must always be recomputed, never left behind: keeping the previous
        // track's clip meant note edits and Delete acted on a track that was no longer selected.
        let first = self
            .project()
            .track(track)
            .and_then(|t| t.kind.note_clips())
            .and_then(|clips| clips.first())
            .map(|clip| clip.id);
        self.select_clip(first);
        if self.selected_clip.is_some() {
            self.center_roll_on_selection();
        }
        self.reveal_track(track);
    }

    /// Selects the track a press landed on, keeping a selection that already includes what was
    /// pressed.
    ///
    /// [`Self::select_track`] narrows the clip selection to that track's first clip, which is
    /// right for a press on a header and wrong for a press on a clip that spans tracks with
    /// others — grabbing one of several selected clips must not drop the rest.
    pub(crate) fn select_track_for_press(&mut self, track: TrackId, clip: Option<ClipId>) {
        if press_keeps_selection(&self.selected_clips, clip) {
            self.selected_track = Some(track);
        } else {
            self.select_track(track);
        }
    }

    /// Re-points the selection at objects that still exist, after the document was replaced.
    pub(crate) fn resync_selection(&mut self) {
        self.selected_track = self
            .selected_track
            .filter(|id| self.project().track(*id).is_some())
            .or_else(|| self.project().tracks.first().map(|track| track.id));
        // Anything the new document does not contain drops out of the selection rather than
        // lingering as an id that resolves to nothing.
        let surviving = self
            .selected_clips
            .iter()
            .copied()
            .filter(|id| self.clip_exists(*id))
            .collect();
        let primary = self.selected_clip.filter(|id| self.clip_exists(*id));
        self.select_clips(surviving, primary);
        self.selected_notes.clear();
        self.drag = None;
        // A sheet or menu opened over the old document holds ids minted by it, and every
        // document numbers from one: committed after the swap, a rename sheet would land on
        // whatever the new document keeps under the same number. Down they come.
        self.prompt = None;
        self.menu = None;
    }

    /// Drops the note selection when `clip`'s notes have just been rewritten.
    ///
    /// The selection is plain indices into the clip's note list, and a regenerated clip has a
    /// new list — different notes, different order, different length. Kept, the old indices
    /// name whatever landed at those positions: the roll paints them selected, and Delete,
    /// Transpose or a velocity drag edits notes the user never chose. Every path that reaches
    /// `Session::set_clip_recipe` or its relatives calls this on success.
    pub(crate) fn forget_rewritten_notes(&mut self, clip: ClipId) {
        if self.selected_clip == Some(clip) {
            self.selected_notes.clear();
        }
    }

    /// Toggles a track's mute.
    pub(crate) fn toggle_mute(&mut self, track: TrackId) {
        let muted = self.project().track(track).is_some_and(|t| t.mixer.mute);
        let _ = self.session.set_track_mute(track, !muted);
    }

    /// Toggles a track's solo.
    pub(crate) fn toggle_solo(&mut self, track: TrackId) {
        let soloed = self.project().track(track).is_some_and(|t| t.mixer.solo);
        let _ = self.session.set_track_solo(track, !soloed);
    }

    /// Appends an instrument track using the first registered instrument.
    pub(crate) fn add_instrument_track(&mut self) {
        let count = self.project().tracks.len() + 1;
        let name = messages::new_track_name(self.language(), count);
        match self.session.add_default_instrument_track(name) {
            Ok(id) => {
                self.selected_track = Some(id);
                // A brand-new track has no clips, so nothing should stay selected from the old one.
                self.select_clip(None);
                self.selected_notes.clear();
                // A track added past the bottom of the panel would otherwise look like a command
                // that did nothing at all.
                self.reveal_track(id);
            }
            Err(error) => self.set_failed_status(self.failure(Key::CmdAddInstrumentTrack, &error)),
        }
    }

    /// Appends a drum track with the built-in kit ready to play.
    pub(crate) fn add_drum_track(&mut self) {
        let count = self.project().tracks.len() + 1;
        let name = messages::new_drum_track_name(self.language(), count);
        match self.session.add_default_drum_track(name) {
            Ok(id) => {
                self.restore_drum_map_for_source(id);
                self.select_track(id);
                self.reveal_track(id);
            }
            Err(error) => {
                self.set_failed_status(self.failure(Key::CmdAddDrumTrack, &error));
            }
        }
    }

    /// Appends a singer track, previewing through the built-in vocal instrument.
    pub(crate) fn add_singer_track(&mut self) {
        let count = self.project().tracks.len() + 1;
        let name = messages::new_singer_track_name(self.language(), count);
        let id = self.session.add_singer_track(name);
        self.selected_track = Some(id);
        self.select_clip(None);
        self.selected_notes.clear();
        self.reveal_track(id);
    }

    /// Appends an empty audio track.
    pub(crate) fn add_audio_track(&mut self) {
        let count = self.project().tracks.len() + 1;
        let name = messages::new_audio_track_name(self.language(), count);
        let id = self.session.add_audio_track(name);
        self.selected_track = Some(id);
        self.select_clip(None);
        self.selected_notes.clear();
        self.reveal_track(id);
    }

    /// Appends a bus, which nothing is routed to yet.
    pub(crate) fn add_bus_track(&mut self) {
        let count = self.project().tracks.len() + 1;
        let name = messages::new_bus_name(self.language(), count);
        let id = self.session.add_bus_track(name);
        self.selected_track = Some(id);
        self.select_clip(None);
        self.selected_notes.clear();
        self.reveal_track(id);
    }

    /// Removes one of a track's outputs.
    pub(crate) fn remove_output(&mut self, track: TrackId, to: Destination, tap: Tap) {
        if let Err(error) = self.session.remove_track_output(track, to, tap) {
            self.set_failed_status(self.failure(Key::CmdRemoveOutput, &error));
        }
    }

    /// Moves one of a track's outputs before or after the fader.
    pub(crate) fn toggle_output_pre_fader(&mut self, track: TrackId, to: Destination, tap: Tap) {
        if let Err(error) = self.session.toggle_output_tap(track, to, tap) {
            self.set_failed_status(self.failure(Key::CmdMoveOutputTap, &error));
        }
    }

    /// Deletes the selected track.
    pub(crate) fn delete_selected_track(&mut self) {
        let Some(id) = self.selected_track else {
            return;
        };
        if self.session.remove_track(id).is_ok() {
            self.selected_track = self.project().tracks.first().map(|track| track.id);
            if let Some(track) = self.selected_track {
                self.reveal_track(track);
            }
            self.select_clip(None);
            self.selected_notes.clear();
        }
    }

    /// Creates an empty MIDI clip at `start` on an instrument track.
    pub(crate) fn create_clip_at(&mut self, track: TrackId, start: Ticks) {
        let length = self
            .project()
            .signatures
            .signature_at(start)
            .ticks_per_bar();
        let count = next_clip_ordinal(self.project(), track);
        let name = messages::new_clip_name(self.language(), count);
        match self.session.add_midi_clip(track, name, start, length) {
            Ok(id) => {
                self.select_clip(Some(id));
                self.selected_notes.clear();
                self.center_roll_on_selection();
            }
            // Which of the two kinds refused says which sentence is true: an audio track has
            // clips and they arrive by import, and a bus has none at all.
            Err(SessionError::WrongTrackKind { actual: "Bus", .. }) => {
                self.set_status(self.t(Key::BusHoldsNoClips));
            }
            Err(SessionError::WrongTrackKind { .. }) => {
                self.set_status(self.t(Key::AudioClipsComeFromImport));
            }
            Err(error) => self.set_failed_status(error_text(&error, self.language())),
        }
    }

    /// The time-zoom slider, for whichever view is drawing its own chrome.
    ///
    /// The arrangement and the piano roll share one [`crate::ui::timeline::TimelineView`], so
    /// both sliders drive the same value and move together. That is the honest rendering of what
    /// the application does: the two views agree pixel-for-pixel about where a tick lands, which
    /// is why a clip and its notes line up at all.
    pub(crate) fn zoom_slider(
        &self,
        id: &'static str,
        surface: crate::ui::timeline::TimeSurface,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme.clone();
        gpui::IntoElement::into_any_element(crate::ui::widgets::zoom_slider(
            id,
            self.time_view(surface).zoom_fraction(),
            &theme,
            cx.listener(move |this, event: &gpui::MouseDownEvent, _, _| {
                this.begin_drag(Drag::TimeZoom {
                    surface,
                    start_fraction: this.time_view(surface).zoom_fraction(),
                    start_x: event.position.x,
                });
            }),
            cx.listener(
                move |this, event: &crate::ui::widgets::SliderKeyboardEvent, _, cx| {
                    this.time_view_mut(surface)
                        .set_zoom_fraction(event.fraction);
                    cx.notify();
                },
            ),
        ))
    }

    /// Normalized position representing the mean height of the current track list.
    pub(crate) fn current_track_height_fraction(&self) -> f32 {
        let tracks = &self.project().tracks;
        if tracks.is_empty() {
            return 0.0;
        }
        let mean = tracks.iter().map(|track| track.height).sum::<f32>() / tracks.len() as f32;
        track_height_fraction(mean)
    }

    /// Applies one normalized track-height position to every lane.
    pub(crate) fn set_track_height_fraction(&mut self, fraction: f32) {
        self.session
            .set_all_track_heights(track_height_at(fraction));
    }

    /// Shifts a dragged selection by however many lanes the pointer has crossed.
    ///
    /// The whole selection moves by one delta rather than each clip landing under the pointer,
    /// so two clips a track apart are still a track apart when they are dropped. A delta that
    /// would push any of them off either end of the track list, or onto a track of the wrong
    /// kind, is refused entirely — dropping half a selection somewhere is not what the gesture
    /// meant, and the timeline move that came with it still stands.
    pub(crate) fn move_clips_by_lane(
        &mut self,
        origin_lanes: &[(ClipId, TrackId)],
        grab_track: TrackId,
        under_pointer: TrackId,
    ) {
        let Some(target_lane) = self.project().track_index(under_pointer) else {
            return;
        };
        let Some(grab_lane) = self.project().track_index(grab_track) else {
            return;
        };
        let delta = target_lane as isize - grab_lane as isize;
        if delta == 0 || origin_lanes.is_empty() {
            return;
        }

        let mut moves = Vec::with_capacity(origin_lanes.len());
        for (clip, track) in origin_lanes {
            let Some(lane) = self.project().track_index(*track) else {
                return;
            };
            let Some(destination) = lane
                .checked_add_signed(delta)
                .and_then(|lane| self.project().tracks.get(lane))
                .map(|track| track.id)
            else {
                return;
            };
            if !self.session.clip_fits_track(*clip, destination) {
                return;
            }
            moves.push((*clip, destination));
        }
        if let Err(error) = self.session.move_clips_to_track(&moves) {
            self.set_failed_status(self.failure(Key::EditMoveClip, &error));
        }
    }

    /// Selects a clip and shows it in the editor.
    ///
    /// What a double-click on a region does in every editor that has regions, and what the clip
    /// menu's Edit does. Shared so the two cannot drift into opening it slightly differently.
    pub(crate) fn open_clip_in_editor(&mut self, clip: ClipId) {
        self.select_clip(Some(clip));
        self.selected_notes.clear();
        self.show_panel(crate::dock::Panel::PianoRoll);
        self.center_roll_on_selection();
    }

    /// Repeats a clip out past its own end, or stops it repeating.
    ///
    /// Every selected clip when the one asked about is inside the selection, the way every other
    /// clip command works — and each is toggled from *its own* state rather than from the one
    /// that was clicked, because a mixed selection has no single answer to flip.
    pub(crate) fn toggle_clip_loop(&mut self, clip: ClipId) {
        let chosen = self.clips_for_command(clip);
        let mut looped = 0usize;
        self.session.begin_transaction(Edit::LoopClip);
        for clip in &chosen {
            if self.session.toggle_clip_loop(*clip).unwrap_or(false) {
                looped += 1;
            }
        }
        self.session.end_transaction();
        self.set_status(self.t(match looped * 2 >= chosen.len() {
            true => Key::ClipLooped,
            false => Key::ClipUnlooped,
        }));
    }

    /// Snaps the selected notes onto the grid the arrangement is showing.
    ///
    /// The editing grid rather than a value of its own: quantising to a division nobody can see
    /// is a jump with no explanation, and the grid is already on screen, already cycled by a
    /// keystroke, and already what every other snap in the application obeys.
    pub(crate) fn quantize_selected_notes(&mut self, what: Quantize) {
        let Some(clip) = self.selected_clip else {
            return;
        };
        let chosen: Vec<usize> = self.selected_notes.iter().copied().collect();
        if chosen.is_empty() {
            self.set_status(self.t(Key::NothingSelected));
            return;
        }
        let grid = self.project().grid;
        match self.session.quantize_notes(clip, &chosen, grid, what) {
            Ok(0) => self.set_status(self.t(Key::AlreadyOnTheGrid)),
            Ok(moved) => self.set_status(messages::notes_quantised(self.language(), moved)),
            Err(error) => self.set_failed_status(self.failure(Key::CmdQuantize, &error)),
        }
    }

    /// Deletes whatever the current selection covers.
    pub(crate) fn delete_selection(&mut self) {
        if !self.editable_score() && self.last_pane == crate::app::Pane::PianoRoll {
            return;
        }
        if let Some(clip) = self.selected_clip
            && !self.selected_notes.is_empty()
        {
            let doomed: Vec<usize> = self.selected_notes.iter().copied().collect();
            let _ = self.session.remove_notes(clip, &doomed);
            self.selected_notes.clear();
            return;
        }
        if !self.selected_clips.is_empty() {
            let doomed: Vec<ClipId> = self.selected_clips.iter().copied().collect();
            if self.session.remove_clips(&doomed).is_ok() {
                self.select_clip(None);
            }
        }
    }

    /// Steps back one edit.
    pub(crate) fn undo(&mut self) {
        match self.session.undo() {
            Some(edit) => {
                self.resync_selection();
                if edit == Edit::SetDrumAssignment
                    && let Some(track) = self.selected_drum_track()
                {
                    self.remember_drum_map(track);
                }
                let what = self.t(edit_key(edit));
                self.set_status(messages::undid(self.language(), what));
            }
            None => self.set_status(self.t(Key::NothingToUndo)),
        }
    }

    /// Steps forward one edit.
    pub(crate) fn redo(&mut self) {
        match self.session.redo() {
            Some(edit) => {
                self.resync_selection();
                if edit == Edit::SetDrumAssignment
                    && let Some(track) = self.selected_drum_track()
                {
                    self.remember_drum_map(track);
                }
                let what = self.t(edit_key(edit));
                self.set_status(messages::redid(self.language(), what));
            }
            None => self.set_status(self.t(Key::NothingToRedo)),
        }
    }

    /// Replaces the document with an empty project, asking first if that would lose work.
    ///
    /// `Session::new_project` clears the undo history along with the document, so there is no
    /// getting the old one back afterwards — and `secondary-n` is one key away from two other
    /// bindings. The sheet finishes the command itself once it has an answer.
    pub(crate) fn new_project_asking(&mut self) -> bool {
        if !self.confirm_discard(crate::ui::prompt::PendingAction::NewProject) {
            return false;
        }
        self.new_project();
        true
    }

    /// Replaces the document with an empty project.
    pub(crate) fn new_project(&mut self) {
        self.cancel_autosave_task();
        self.cancel_disk_watch();
        self.reset_drum_analysis();
        self.agent_reset_conversation();
        self.session
            .new_project_with_track(&messages::new_track_name(self.language(), 1));
        self.resync_selection();
        self.reset_view();
        self.set_status(self.t(Key::NewProjectStatus));
    }

    /// Saves to the current path, prompting when there is not one yet.
    pub(crate) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.path().is_none() {
            self.save_as(window, cx);
            return;
        }
        self.cancel_autosave_task();
        let job = match self.session.begin_save_in_place() {
            Ok(job) => job,
            Err(error) => {
                self.set_failed_status(self.failure(Key::CmdSave, &error));
                return;
            }
        };
        self.start_save_job(job, None, None, window, cx);
    }

    /// Prompts for a path and saves there.
    ///
    /// What lands on disk is a project *folder*: choosing `MySong.auris` writes
    /// `MySong/MySong.auris` with the song's audio beside it, so the whole thing can be moved or
    /// handed to someone else afterwards. The status line names the document that resulted rather
    /// than the path that was typed, since they differ.
    pub(crate) fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_as_then(None, window, cx);
    }

    /// [`Self::save_as`], carrying on with `then` once the file has landed.
    ///
    /// The follow-up has to travel with the dialog rather than be done when this returns: the
    /// picker is asynchronous, so "save, then close the window" would otherwise close it while
    /// the user was still choosing a name.
    pub(crate) fn save_as_then(
        &mut self,
        then: Option<crate::ui::prompt::PendingAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.session.document_title();
        let language = self.language();
        // Through the window rather than the app, so the continuation gets a `Window` back: the
        // follow-up may be "and now close it", which there is no other way to do from here.
        let view = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let handle = rfd::AsyncFileDialog::new()
                    .set_title(Key::DialogSaveProject.get(language))
                    .set_file_name(format!("{name}.{}", auris_session::PROJECT_EXTENSION))
                    .add_filter(
                        Key::FilterProject.get(language),
                        &[auris_session::PROJECT_EXTENSION],
                    )
                    .save_file()
                    .await;
                let Some(handle) = handle else { return };
                let path = handle.path().to_path_buf();
                let _ = view.update_in(cx, |this, window, cx| {
                    this.finish_save_as(&path, then, window, cx);
                    cx.notify();
                });
            })
            .detach();
    }

    /// Writes the document at the chosen path, or asks before replacing what is there.
    fn finish_save_as(
        &mut self,
        path: &std::path::Path,
        then: Option<crate::ui::prompt::PendingAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_autosave_task();
        let job = match self.session.begin_save_as(path) {
            Ok(job) => job,
            Err(error) => {
                self.set_failed_status(self.failure(Key::CmdSave, &error));
                return;
            }
        };
        self.start_save_job(job, Some(path.to_path_buf()), then, window, cx);
    }

    /// Runs a prepared save away from the window thread and applies only a current result.
    pub(crate) fn start_save_job(
        &mut self,
        job: auris_session::SaveJob,
        chosen: Option<PathBuf>,
        then: Option<crate::ui::prompt::PendingAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = self
            .t(if chosen.is_some() {
                Key::CmdSaveAs
            } else {
                Key::CmdSave
            })
            .to_string();
        let Some((id, cancelled, _)) = self.start_background_command(label, false) else {
            return;
        };
        let previous_document = self.session.path().map(Path::to_path_buf);
        let view = cx.entity().downgrade();
        cx.notify();
        window
            .spawn(cx, async move |cx| {
                let saved = cx
                    .background_executor()
                    .spawn(async move { job.run(&cancelled) })
                    .await;
                let _ =
                    view.update_in(cx, |this, window, cx| {
                        if !this.finish_background_command(id) {
                            return;
                        }
                        match saved {
                            Ok(Some(result)) => match this.session.continue_save(result) {
                                Some(Ok(report)) => {
                                    this.agent_document_saved_from(previous_document.as_deref());
                                    this.report_save(&report);
                                    if let Some(next) = then {
                                        this.run_pending(next, window, cx);
                                    }
                                }
                                Some(Err(error)) => {
                                    this.set_failed_status(this.failure(Key::CmdSave, &error));
                                }
                                None => this
                                    .set_status(this.t(Key::BackgroundCommandChanged).to_string()),
                            },
                            Ok(None) => {
                                this.set_status(this.t(Key::BackgroundCommandCancelled).to_string())
                            }
                            Err(SessionError::WouldReplace(existing)) => {
                                let Some(chosen) = chosen else {
                                    this.set_failed_status(this.failure(
                                        Key::CmdSave,
                                        &SessionError::WouldReplace(existing),
                                    ));
                                    cx.notify();
                                    return;
                                };
                                this.open_prompt(crate::ui::prompt::Prompt::ask(
                                    this.t(Key::ReplaceTitle),
                                    crate::ui::prompt::Question::Replace {
                                        chosen,
                                        existing,
                                        then,
                                    },
                                ));
                            }
                            Err(error) => {
                                this.set_failed_status(this.failure(Key::CmdSave, &error));
                            }
                        }
                        cx.notify();
                    });
            })
            .detach();
    }

    /// Reports where a project landed, and what did not travel with it.
    pub(crate) fn report_save(&mut self, report: &auris_session::SaveReport) {
        // Saved under a name is the other moment a path becomes the one being worked on. A
        // resave over the same file changes nothing here, because it was already at the top.
        self.remember_recent(&report.document);
        let language = self.language();
        let shown = report.document.display().to_string();
        self.set_status(if report.uncollected.is_empty() {
            messages::saved(language, &shown)
        } else {
            // The folder is not portable, and the only way to find that out used to be opening
            // it on another machine and hearing silence.
            messages::saved_uncollected(language, &shown, report.uncollected.len())
        });
    }

    /// Copies everything the project refers to into its folder.
    ///
    /// A SoundFont library runs to hundreds of megabytes, so this says what it is doing and
    /// gives the window a frame to say it in before starting.
    pub(crate) fn collect_assets(&mut self, cx: &mut Context<Self>) {
        let job = match self.session.begin_collect_assets() {
            Ok(job) => job,
            Err(error) => {
                self.set_failed_status(self.failure(Key::CmdCollectAssets, &error));
                return;
            }
        };
        let label = messages::collecting(self.language());
        let Some((id, cancelled, progress)) = self.start_background_command(label, true) else {
            return;
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Some(worker_progress) = progress else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    job.run(&cancelled, |fraction| {
                        worker_progress.store(fraction.to_bits(), Ordering::Relaxed);
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_background_command(id) {
                    return;
                }
                let language = this.language();
                match result.and_then(|result| this.session.continue_collect_assets(result)) {
                    Some(Ok(0)) => this.set_status(messages::assets_already_collected(language)),
                    Some(Ok(count)) => this.set_status(messages::assets_collected(language, count)),
                    Some(Err(error)) => {
                        this.set_failed_status(this.failure(Key::CmdCollectAssets, &error))
                    }
                    None => this.set_status(this.t(Key::BackgroundCommandChanged).to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts the view back to the top left, for a document that is not the one it was showing.
    ///
    /// Opening a project while scrolled out to bar 400 showed an empty timeline, and there was
    /// no command for going back — the scroll is not part of the document, so nothing restored
    /// it either.
    pub(crate) fn reset_view(&mut self) {
        self.mixer_canvas = None;
        // The observed editor closes on the next draw, before reused clip ids can be edited.
        self.rhythm_window = None;
        self.export_dialog = None;
        self.clip_processor = None;
        // The tracks it names, and the export it would go on with, are the last document's.
        self.prompt.take_if(|prompt| {
            matches!(
                prompt.body,
                crate::ui::prompt::PromptBody::Ask(
                    crate::ui::prompt::Question::SilentExport { .. }
                )
            )
        });
        self.close_visualizer();
        self.visualizer = Default::default();
        self.spectrogram_tracks.clear();
        self.music_analysis.clear();
        self.close_timbre_map();
        self.timbre_map.clear();
        self.spectrograms.clear();
        self.cancel_auto_sing();
        self.invalidate_sung_previews();
        self.sung_failures.clear();
        self.sung_retry.clear();
        self.sung_badges.clear();
        self.timeline.scroll_ticks = Ticks::ZERO;
        self.roll_timeline.scroll_ticks = Ticks::ZERO;
        self.lane_scroll = gpui::px(0.0);
    }

    /// Prompts for a project file and opens it, asking first if that would lose work.
    ///
    /// Opening an old project "just to look at something" is routine, and `Session::open` clears
    /// the undo history, so the document on screen has to be dealt with before the picker opens
    /// rather than after a file has been chosen.
    pub(crate) fn open_project(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if crate::project_windows::installed(cx)
            || self.confirm_discard(crate::ui::prompt::PendingAction::OpenProject)
        {
            self.pick_and_open_project(cx);
        }
    }

    /// Prompts for a project file and opens it, with the document already dealt with.
    pub(crate) fn pick_and_open_project(&mut self, cx: &mut Context<Self>) {
        let language = self.language();
        cx.spawn(async move |this, cx| {
            let handle = rfd::AsyncFileDialog::new()
                .set_title(Key::DialogOpenProject.get(language))
                .add_filter(
                    Key::FilterProject.get(language),
                    &[auris_session::PROJECT_EXTENSION],
                )
                .pick_file()
                .await;
            let Some(handle) = handle else { return };
            let _ = this.update(cx, |this, cx| {
                this.open_project_window(handle.path().to_path_buf(), cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the project at `path`, with the document already dealt with.
    ///
    /// The end of both ways in: the file dialog picks a path and lands here, and a dropped
    /// project arrives here already knowing one.
    pub(crate) fn open_project_at(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.reset_drum_analysis();
        // A reload offer belongs to the document that was open when the agent changed it. Take
        // it down before the asynchronous open starts so it cannot be clicked during the switch.
        self.agent_chat.pending_reload = None;
        let shown = path.display().to_string();
        let job = self.session.begin_open_project(&path);
        let Some((id, cancelled, _)) =
            self.start_background_command(messages::opening(self.language(), &shown), false)
        else {
            return;
        };
        self.opening_project = Some(std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { job.run(&cancelled) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_background_command(id) {
                    return;
                }
                this.opening_project = None;
                match loaded {
                    Ok(Some(result)) => match this.session.continue_open_project(result) {
                        Some(missing) => {
                            this.project_chooser = None;
                            this.agent_reset_conversation();
                            this.remember_recent(&path);
                            this.resync_selection();
                            // A different document, so the view of the old one means nothing.
                            this.reset_view();
                            let language = this.language();
                            // A file another build saved gets its note only when nothing is missing:
                            // an absent audio file is a silent track right now, and the version note
                            // matters the day a regenerate button is pressed, not before.
                            let foreign = this.session.saved_by_another_build().map(str::to_string);
                            this.set_status(match (missing_status(&missing), foreign) {
                                (MissingStatus::Nothing, Some(version)) if version.is_empty() => {
                                    messages::opened_from_older_build(language, &shown)
                                }
                                (MissingStatus::Nothing, Some(version)) => {
                                    messages::opened_from_build(language, &shown, &version)
                                }
                                (MissingStatus::Nothing, None) => {
                                    messages::opened(language, &shown)
                                }
                                (MissingStatus::Audio(path), _) => {
                                    messages::opened_missing_one(language, &shown, path)
                                }
                                (MissingStatus::SoundFont { file, tracks }, _) => {
                                    messages::opened_missing_soundfont(
                                        language, &shown, file, tracks,
                                    )
                                }
                                (MissingStatus::Several(count), _) => {
                                    messages::opened_missing_many(language, &shown, count)
                                }
                            });
                            this.show_missing_notice(&missing);
                            this.relink_plugins(cx);
                        }
                        None => this.set_status(this.t(Key::BackgroundCommandChanged).to_string()),
                    },
                    Ok(None) => {
                        this.set_status(this.t(Key::BackgroundCommandCancelled).to_string())
                    }
                    Err(error) => this.set_failed_status(this.failure(Key::CmdOpenProject, &error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Restores a crash-recovery snapshot as a new unsaved document.
    ///
    /// This follows the same document-replacement path as [`Self::open_project_at`]: stale agent
    /// state is detached before loading, then selection and every document-specific view cache
    /// are rebuilt only after the session accepts the project. The recorded source document is
    /// never selected as a save path; that guarantee belongs to `Session::recover_autosave`.
    pub(crate) fn recover_project(&mut self, snapshot: RecoverySnapshot, cx: &mut Context<Self>) {
        let name = crate::ui::prompt::recovery_name(&snapshot, self.language());
        let job = match self.session.begin_recover_autosave(&snapshot) {
            Ok(job) => job,
            Err(error) => {
                let language = self.language();
                let failure = self.failure(Key::Recover, &error);
                self.open_prompt(crate::ui::prompt::recovery_prompt(&snapshot, language));
                self.reject_prompt(failure);
                return;
            }
        };
        let Some((id, cancelled, _)) =
            self.start_background_command(messages::recovering(self.language(), &name), false)
        else {
            self.open_prompt(crate::ui::prompt::recovery_prompt(
                &snapshot,
                self.language(),
            ));
            return;
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let recovered = cx
                .background_executor()
                .spawn(async move { job.run(&cancelled) })
                .await;
            let cleanup = this
                .update(cx, |this, cx| {
                    if !this.background_command_is_current(id) {
                        return None;
                    }
                    match recovered {
                        Ok(Some(result)) => match this.session.continue_recover_autosave(result) {
                            Some((missing, cleanup)) => {
                                this.reset_drum_analysis();
                                this.agent_chat.pending_reload = None;
                                this.agent_reset_conversation();
                                if let Some(index) = this
                                    .recovery_queue
                                    .iter()
                                    .position(|candidate| candidate == &snapshot)
                                {
                                    this.recovery_queue.remove(index);
                                }
                                this.resync_selection();
                                this.reset_view();
                                let language = this.language();
                                this.set_status(match missing_status(&missing) {
                                    MissingStatus::Nothing => messages::recovered(language, &name),
                                    MissingStatus::Audio(path) => {
                                        messages::recovered_missing_one(language, &name, path)
                                    }
                                    MissingStatus::SoundFont { file, tracks } => {
                                        messages::recovered_missing_soundfont(
                                            language, &name, file, tracks,
                                        )
                                    }
                                    MissingStatus::Several(count) => {
                                        messages::recovered_missing_many(language, &name, count)
                                    }
                                });
                                this.show_missing_notice(&missing);
                                this.relink_plugins(cx);
                                cx.notify();
                                Some(cleanup)
                            }
                            None => {
                                this.finish_background_command(id);
                                this.set_status(this.t(Key::BackgroundCommandChanged).to_string());
                                cx.notify();
                                None
                            }
                        },
                        Ok(None) => {
                            this.finish_background_command(id);
                            this.set_status(this.t(Key::BackgroundCommandCancelled).to_string());
                            cx.notify();
                            None
                        }
                        Err(error) => {
                            this.finish_background_command(id);
                            let language = this.language();
                            let failure = this.failure(Key::Recover, &error);
                            this.open_prompt(crate::ui::prompt::recovery_prompt(
                                &snapshot, language,
                            ));
                            this.reject_prompt(failure);
                            cx.notify();
                            None
                        }
                    }
                })
                .ok()
                .flatten();
            let Some(cleanup) = cleanup else { return };
            let cleanup_result = cx
                .background_executor()
                .spawn(async move { cleanup.run() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.finish_background_command(id) {
                    if let Err(error) = cleanup_result {
                        log::warn!("recovered project but kept its source workspace: {error}");
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Permanently removes a recovery snapshot without blocking the prompt handler.
    pub(crate) fn discard_recovery(&mut self, snapshot: RecoverySnapshot, cx: &mut Context<Self>) {
        let name = crate::ui::prompt::recovery_name(&snapshot, self.language());
        let job = Session::begin_discard_recovery(&snapshot);
        let Some((id, cancelled, _)) =
            self.start_background_command(self.t(Key::DiscardRecovery).to_string(), false)
        else {
            self.open_prompt(crate::ui::prompt::recovery_prompt(
                &snapshot,
                self.language(),
            ));
            return;
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let discarded = cx
                .background_executor()
                .spawn(async move { job.run(&cancelled) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_discard_recovery(id, snapshot, name, discarded);
                cx.notify();
            });
        })
        .detach();
    }

    /// Reconciles a discard result even when cancellation raced with its atomic quarantine move.
    pub(crate) fn finish_discard_recovery(
        &mut self,
        id: u64,
        snapshot: RecoverySnapshot,
        name: String,
        discarded: Result<Option<RecoverySnapshot>, SessionError>,
    ) {
        let was_current = self.finish_background_command(id);
        if !was_current && !matches!(&discarded, Ok(Some(_))) {
            return;
        }
        match discarded {
            // Once the worker has quarantined the snapshot, cancellation is too late to undo the
            // discard. Apply that committed truth even though generic cancellation already
            // released the status slot; otherwise the dead entry remains at the head of the UI
            // queue and is offered again.
            Ok(Some(discarded)) => {
                if let Some(index) = self
                    .recovery_queue
                    .iter()
                    .position(|candidate| candidate == &discarded)
                {
                    self.recovery_queue.remove(index);
                }
                if was_current || self.background_command.is_none() {
                    self.set_status(messages::recovery_discarded(self.language(), &name));
                }
                if self.prompt.is_none() && self.background_command.is_none() {
                    self.offer_next_recovery();
                }
            }
            Ok(None) => {
                self.set_status(self.t(Key::BackgroundCommandCancelled).to_string());
                self.open_prompt(crate::ui::prompt::recovery_prompt(
                    &snapshot,
                    self.language(),
                ));
            }
            Err(error) => {
                let language = self.language();
                self.open_prompt(crate::ui::prompt::recovery_prompt(&snapshot, language));
                self.reject_prompt(self.failure(Key::DiscardRecovery, &error));
            }
        }
    }

    /// Prompts for a MIDI file and reads it as a new document, asking first if that would lose
    /// work.
    ///
    /// Guarded before the picker rather than after a file has been chosen, the same way opening a
    /// project is: the document on screen has to be dealt with before a dialog goes up, or the
    /// user answers a question about work they have already stopped thinking about.
    pub(crate) fn import_midi(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.confirm_discard(crate::ui::prompt::PendingAction::ImportMidiPicked) {
            return;
        }
        self.pick_and_import_midi(cx);
    }

    /// Prompts for a MIDI file, with the document already dealt with.
    pub(crate) fn pick_and_import_midi(&mut self, cx: &mut Context<Self>) {
        let extensions: Vec<String> = auris_session::midi_extensions()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let language = self.language();
        cx.spawn(async move |this, cx| {
            let extension_refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
            let handle = rfd::AsyncFileDialog::new()
                .set_title(Key::DialogImportMidi.get(language))
                .add_filter(Key::FilterMidi.get(language), &extension_refs)
                .pick_file()
                .await;
            let Some(handle) = handle else { return };
            let _ = this.update(cx, |this, cx| {
                this.import_midi_at(handle.path().to_path_buf(), cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads the MIDI file at `path` as a new document, with the old one already dealt with.
    ///
    /// The end of both ways in: the file dialog picks a path and lands here, and a dropped `.mid`
    /// arrives here already knowing one.
    pub(crate) fn import_midi_at(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let job = match self.session.begin_midi_import(&path) {
            Ok(job) => job,
            Err(error) => {
                self.set_failed_status(self.failure(Key::CmdImportMidi, &error));
                return;
            }
        };
        let label = messages::opening(self.language(), path.display().to_string());
        let Some((id, cancelled, _)) = self.start_background_command(label, false) else {
            return;
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { job.run(&cancelled) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_background_command(id) {
                    return;
                }
                match loaded {
                    Ok(Some(result)) => match this.session.continue_midi_import(result) {
                        Some(report) => {
                            this.agent_reset_conversation();
                            this.resync_selection();
                            this.reset_view();
                            let first = this.project().tracks.first().map(|track| track.id);
                            this.selected_track = None;
                            if let Some(track) = first {
                                this.select_track(track);
                            }
                            let language = this.language();
                            this.set_status(messages::midi_imported(
                                language,
                                report.tracks,
                                report.notes,
                            ));
                        }
                        None => this.set_status(this.t(Key::BackgroundCommandChanged).to_string()),
                    },
                    Ok(None) => {
                        this.set_status(this.t(Key::BackgroundCommandCancelled).to_string())
                    }
                    Err(error) => {
                        this.set_failed_status(this.failure(Key::CmdImportMidi, &error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The singer track a singer command should act on.
    ///
    /// The selected track when it is a singer; otherwise the project's only singer track, so
    /// the ordinary one-singer song never asks which. Two singers with neither selected is a
    /// genuine question, answered with `None` — the caller's status line says what to do.
    pub(crate) fn singer_target(&self) -> Option<TrackId> {
        self.selected_track
            .filter(|track| {
                self.project()
                    .track(*track)
                    .is_some_and(|track| track.kind.is_singer())
            })
            .or_else(|| {
                let mut singers = self
                    .project()
                    .tracks
                    .iter()
                    .filter(|track| track.kind.is_singer());
                let only = singers.next().map(|track| track.id);
                singers.next().is_none().then_some(only).flatten()
            })
    }

    /// How a singer track's take stands against its notes, cached against the document.
    ///
    /// The answer renders the track's frames, and the repaint timer would otherwise ask thirty
    /// times a second for a header badge; the cache empties whenever
    /// [`Session::revision`](auris_session::session::Session::revision) moves, so an edit is
    /// what makes the question worth asking again.
    pub(crate) fn singer_take_badge(&mut self, track: TrackId) -> SingerTakeState {
        let revision = self.session.revision();
        if self.sung_badges_revision != revision {
            self.sung_badges.clear();
            self.sung_badges_revision = revision;
        }
        if let Some(state) = self.sung_badges.get(&track) {
            return *state;
        }
        let state = self
            .session
            .singer_take_state(track)
            .unwrap_or(SingerTakeState::Absent);
        self.sung_badges.insert(track, state);
        state
    }

    /// Asks which voice model should sing the singer track, and writes the answer down.
    ///
    /// The model is opened by the session before anything is recorded, so a file that is not a
    /// voice fails right here, at the picker that chose it. Opening a couple of hundred
    /// megabytes costs a beat on the main thread and is accepted: it happens once per voice per
    /// session, on a deliberate action.
    pub(crate) fn choose_singer_voice(&mut self, cx: &mut Context<Self>) {
        let Some(track) = self.singer_target() else {
            self.set_failed_status(self.t(Key::ErrorNoSingerTrack).to_string());
            return;
        };
        let language = self.language();
        cx.spawn(async move |this, cx| {
            let handle = rfd::AsyncFileDialog::new()
                .set_title(Key::DialogChooseVoice.get(language))
                .add_filter(Key::FilterVoiceModel.get(language), &["yaml", "json"])
                .pick_file()
                .await;
            let Some(handle) = handle else { return };
            let path = handle.path().to_path_buf();
            let _ = this.update(cx, |this, cx| {
                this.apply_singer_voice(track, path, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Imports a complete voice folder into this project and chooses it for the named track.
    pub(crate) fn import_singer_voice_bank(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Some(folder) = self.session.project_folder().map(Path::to_owned) else {
            return;
        };
        let revision = self.session.revision();
        let label = self.t(Key::SingerImportProjectFolder).to_string();
        cx.spawn(async move |this, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title(&label)
                .pick_folder()
                .await
            else {
                return;
            };
            let Some((id, cancelled, _)) = this
                .update(cx, |this, _| {
                    if this.session.project_folder() != Some(folder.as_path())
                        || this.session.revision() != revision
                    {
                        return None;
                    }
                    this.start_background_command(label, false)
                })
                .ok()
                .flatten()
            else {
                return;
            };
            let project = folder.clone();
            let source = handle.path().to_owned();
            let bank = cx
                .background_executor()
                .spawn(async move {
                    auris_session::stage_project_voice_bank(&source, &project, &cancelled)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_background_command(id)
                    || this.session.project_folder() != Some(folder.as_path())
                    || this.session.revision() != revision
                {
                    return;
                }
                match bank {
                    Ok(Some(bank)) => this.load_singer_voice_selection(
                        track,
                        bank.entry().to_owned(),
                        None,
                        Some(bank),
                        cx,
                    ),
                    Ok(None) => {
                        this.set_status(this.t(Key::BackgroundCommandCancelled).to_string())
                    }
                    Err(error) => {
                        this.set_failed_status(this.failure(Key::SingerImportProjectFolder, &error))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Moves the selected singer track to the next of its voice's speakers, round the list.
    ///
    /// A voice trained on several corpora carries one speaker per source; a single-speaker
    /// voice says so and stays. The list is the model's own, so the track's voice has to be
    /// loadable here — which choosing it already proved.
    pub(crate) fn next_singer_speaker(&mut self) {
        let Some(track) = self.singer_target() else {
            self.set_failed_status(self.t(Key::ErrorNoSingerTrack).to_string());
            return;
        };
        let speakers = match self.session.singer_speakers(track) {
            Ok(speakers) => speakers,
            Err(error) => {
                let line = self.failure(Key::CmdNextSpeaker, &error);
                self.set_failed_status(line);
                return;
            }
        };
        if speakers.len() < 2 {
            self.set_failed_status(self.t(Key::ErrorOneSpeaker).to_string());
            return;
        }
        let current = self
            .session
            .singer_voice(track)
            .ok()
            .flatten()
            .and_then(|voice| voice.speaker.clone())
            .and_then(|name| speakers.iter().position(|known| *known == name))
            .unwrap_or(0);
        let next = (current + 1) % speakers.len();
        self.set_singer_speaker_for(track, speakers[next].clone());
    }

    /// Chooses a named speaker for an explicit track from the inspector or the next-speaker action.
    pub(crate) fn set_singer_speaker_for(&mut self, track: TrackId, speaker: String) {
        match self.session.set_singer_speaker(track, Some(&speaker)) {
            Ok(()) => {
                self.select_track(track);
                self.invalidate_sung_previews();
                self.sung_failures.remove(&track);
                if self
                    .auto_sing
                    .as_ref()
                    .is_some_and(|auto| auto.track == track)
                {
                    self.cancel_auto_sing();
                }
                let speakers = self.session.singer_speakers(track).unwrap_or_default();
                let index = speakers
                    .iter()
                    .position(|name| name == &speaker)
                    .unwrap_or(0);
                let language = self.language();
                self.set_status(messages::speaker_chosen(
                    language,
                    &speaker,
                    index + 1,
                    speakers.len(),
                ));
            }
            Err(error) => {
                let line = self.failure(Key::CmdNextSpeaker, &error);
                self.set_failed_status(line);
            }
        }
    }

    /// Points a singer track at a voice file and says what happened — the shared tail of
    /// the file picker above and the library's voice rows.
    pub(crate) fn apply_singer_voice(
        &mut self,
        track: TrackId,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.apply_singer_voice_selection(track, path, None, cx);
    }

    pub(crate) fn apply_singer_voice_selection(
        &mut self,
        track: TrackId,
        path: PathBuf,
        speaker: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.load_singer_voice_selection(track, path, speaker, None, cx);
    }

    fn load_singer_voice_selection(
        &mut self,
        track: TrackId,
        path: PathBuf,
        speaker: Option<String>,
        bank: Option<auris_session::StagedVoiceBank>,
        cx: &mut Context<Self>,
    ) {
        if let Some(current) = self
            .session
            .singer_voice_info(track)
            .ok()
            .flatten()
            .filter(|voice| voice.path == path)
        {
            self.select_track(track);
            if let Some(speaker) = speaker
                && current.speaker.as_deref() != Some(speaker.as_str())
            {
                self.set_singer_speaker_for(track, speaker);
            }
            cx.notify();
            return;
        }
        let label = self.t(Key::CmdChooseVoice).to_string();
        let Some((id, cancelled, _)) = self.start_background_command(label, false) else {
            return;
        };
        // The selected voice has not changed yet, so keep its reusable cache and metadata if this
        // load fails. Only retire work whose completion would now contradict the pending choice.
        self.invalidate_pending_sung_preview();
        let job = if bank.is_some() || self.session.is_project_voice_bank(&path) {
            self.session.begin_local_singer_voice_load(&path)
        } else {
            self.session.begin_singer_voice_load(&path)
        };
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { job.run(&cancelled) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_background_command(id) {
                    return;
                }
                match loaded {
                    Ok(Some(result)) => match this.session.continue_singer_voice_load(result) {
                        Some(voice) => {
                            this.finish_apply_singer_voice(track, &voice, speaker.as_deref(), bank)
                        }
                        None => this.set_status(this.t(Key::BackgroundCommandChanged).to_string()),
                    },
                    Ok(None) => {
                        this.set_status(this.t(Key::BackgroundCommandCancelled).to_string())
                    }
                    Err(error) => this.set_failed_status(this.failure(Key::CmdChooseVoice, &error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_apply_singer_voice(
        &mut self,
        track: TrackId,
        voice: &auris_session::SingerVoiceLoadResult,
        speaker: Option<&str>,
        bank: Option<auris_session::StagedVoiceBank>,
    ) {
        if bank
            .as_ref()
            .is_some_and(|bank| !self.session.is_project_voice_bank(bank.entry()))
        {
            self.set_status(self.t(Key::BackgroundCommandChanged).to_string());
            return;
        }
        match self
            .session
            .set_singer_voice_selection_from_load(track, voice, speaker)
        {
            Ok(()) => {
                if let Some(bank) = bank {
                    bank.publish();
                }
                self.select_track(track);
                self.invalidate_sung_previews();
                self.sung_failures.remove(&track);
                if self
                    .auto_sing
                    .as_ref()
                    .is_some_and(|auto| auto.track == track)
                {
                    self.cancel_auto_sing();
                }
                let name = self
                    .session
                    .singer_voice(track)
                    .ok()
                    .flatten()
                    .map(|voice| voice.name.clone())
                    .unwrap_or_default();
                let language = self.language();
                self.set_status(messages::voice_chosen(language, &name));
            }
            Err(error) => {
                let line = self.failure(Key::CmdChooseVoice, &error);
                self.set_failed_status(line);
            }
        }
    }

    /// Chooses a voice from the library shelf for the selected — or only — singer track.
    ///
    /// The browser interface a voice shares with the instruments: one row, one click. Like the
    /// picker, this prepares the model on a cancellable worker before the short document edit.
    pub(crate) fn set_track_voice(
        &mut self,
        row: auris_session::ShelfVoice,
        cx: &mut Context<Self>,
    ) {
        let Some(track) = self.singer_target() else {
            self.set_failed_status(self.t(Key::ErrorNoSingerTrack).to_string());
            return;
        };
        self.choose_shelf_voice(track, row, cx);
    }

    /// Drops cached and pending auditions when the voice behind them changes.
    ///
    /// Artwork is not among them: it is keyed by voice file and speaker, so choosing another
    /// voice or style simply asks for another key, and switching back is free. Only a change to
    /// the files themselves can make a cached image wrong, which is [`Self::forget_voice_shelf`].
    pub(crate) fn invalidate_sung_previews(&mut self) {
        self.stop_audition();
        self.voicevox_catalogs.clear();
        self.sung_previews.clear();
        self.sung_preview_generation = self.sung_preview_generation.wrapping_add(1);
    }

    /// Retires in-flight audition work without discarding the current voice's reusable cache.
    fn invalidate_pending_sung_preview(&mut self) {
        self.stop_audition();
        self.sung_preview_generation = self.sung_preview_generation.wrapping_add(1);
    }

    /// Rescans the voice shelf and forgets artwork, because a voice file may have changed.
    pub(crate) fn forget_voice_shelf(&mut self) {
        self.voices = None;
        self.singer_portraits.invalidate();
        self.singer_icons.invalidate();
    }

    /// Refreshes the shelf and re-sings tracks using a connection that was just saved.
    pub(crate) fn singer_configuration_changed(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.forget_voice_shelf();
        self.invalidate_sung_previews();
        let tracks: Vec<_> = self
            .project()
            .tracks
            .iter()
            .filter_map(|track| {
                let voice = track.kind.as_singer()?.voice.as_ref()?;
                (voice.path.resolve(self.session.project_folder()).as_deref() == Some(path))
                    .then_some(track.id)
            })
            .collect();
        for track in tracks {
            self.sung_failures.remove(&track);
            if self
                .auto_sing
                .as_ref()
                .is_some_and(|auto| auto.track == track)
            {
                self.cancel_auto_sing();
            }
            let speaker = self
                .session
                .singer_voice(track)
                .ok()
                .flatten()
                .and_then(|voice| voice.speaker.clone());
            match self.session.set_singer_voice(track, Some(path)) {
                Ok(()) => {
                    if let Some(speaker) = speaker
                        && self
                            .session
                            .singer_speakers(track)
                            .is_ok_and(|speakers| speakers.contains(&speaker))
                    {
                        let _ = self.session.set_singer_speaker(track, Some(&speaker));
                    }
                    self.sung_retry.insert(track);
                }
                Err(error) => {
                    if let Ok(fingerprint) = self.session.singer_input_fingerprint(track) {
                        self.record_singer_failure(
                            track,
                            fingerprint,
                            self.session.project_folder().map(Path::to_path_buf),
                            &error,
                        );
                    }
                }
            }
        }
        self.sung_badges.clear();
        cx.notify();
    }

    /// Adds a folder of voice models to the places shown on the library shelf.
    ///
    /// Remembered, never copied: a voice is hundreds of megabytes somebody keeps where they
    /// keep it, and the shelf is only a listing.
    pub(crate) fn remember_voice_path(&mut self, path: PathBuf) -> bool {
        if self.settings.voice_paths.contains(&path) {
            return false;
        }
        self.settings.voice_paths.push(path);
        self.save_voice_paths();
        true
    }

    /// Stops listing one of the added voice folders.
    ///
    /// The files are untouched and a track that names a voice there still names it — this is
    /// a shelf, not the document.
    pub(crate) fn forget_voice_path(&mut self, index: usize) -> bool {
        if index < self.settings.voice_paths.len() {
            self.settings.voice_paths.remove(index);
            self.save_voice_paths();
            true
        } else {
            false
        }
    }

    /// Writes the voice folders out and makes the shelf look again.
    fn save_voice_paths(&mut self) {
        self.forget_voice_shelf();
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Renders the singer track through its voice model, off the main thread.
    ///
    /// The render reuses the export overlay — a sung take *is* an offline render, with the same
    /// progress bar and the same stop button — and the same one-at-a-time rule, because two
    /// long renders at once would fight over the machine and the status line. The plan is
    /// checked up front, so every refusal a person can act on arrives before any work is spent;
    /// the landing happens back on this thread, where the session is.
    pub(crate) fn sing_track(&mut self, cx: &mut Context<Self>) {
        if self.auto_sing.is_some()
            || self.choosing_export
            || self.agent_vocal_busy()
            || self.export.as_ref().is_some_and(|e| e.result.is_none())
        {
            self.set_status(self.t(Key::ExportAlreadyRunning));
            return;
        }
        self.cancel_auto_sing();
        let Some(track) = self.singer_target() else {
            self.set_failed_status(self.t(Key::ErrorNoSingerTrack).to_string());
            return;
        };
        if self.background_command.is_some() {
            self.set_status(self.t(Key::BackgroundCommandBusy).to_string());
            return;
        }
        if let Err(error) = self.session.preflight_singer_plan(track) {
            let line = self.failure(Key::CmdSing, &error);
            self.set_failed_status(line);
            return;
        }
        let job = match self.session.begin_singer_track_voice_load(track) {
            Ok(job) => job,
            Err(error) => {
                let line = self.failure(Key::CmdSing, &error);
                self.set_failed_status(line);
                return;
            }
        };
        let fingerprint = match self.session.singer_input_fingerprint(track) {
            Ok(fingerprint) => fingerprint,
            Err(error) => {
                let line = self.failure(Key::CmdSing, &error);
                self.set_failed_status(line);
                return;
            }
        };
        let track_name = self
            .project()
            .track(track)
            .map(|track| track.name.clone())
            .unwrap_or_default();
        let lease = SingerExportLease {
            generation: self.sung_preview_generation,
            fingerprint,
            folder: self.session.project_folder().map(Path::to_path_buf),
            progress: Arc::new(AtomicU32::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        self.cancel_autosave_task();
        self.cancel_disk_watch();
        self.export = Some(ExportState {
            path: PathBuf::from(track_name),
            progress: Arc::clone(&lease.progress),
            result: None,
            cancel: Arc::clone(&lease.cancel),
            window: None,
        });
        cx.notify();

        let worker_lease = lease.clone();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { job.run(&worker_lease.cancel) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.singer_export_is_current(&lease) {
                    return;
                }
                if lease.cancel.load(Ordering::Relaxed)
                    || lease.generation != this.sung_preview_generation
                    || this.session.singer_input_fingerprint(track).ok() != Some(lease.fingerprint)
                    || this.session.project_folder() != lease.folder.as_deref()
                {
                    this.finish_cancelled_singer_export(&lease);
                    cx.notify();
                    return;
                }
                match loaded {
                    Ok(Some(result)) => match this.session.continue_singer_voice_load(result) {
                        Some(voice) => {
                            match this.session.sing_plan_from_voice_load(track, None, &voice) {
                                Ok(plan) if plan.fingerprint == lease.fingerprint => {
                                    let prepared = PreparedSingerRender {
                                        plan,
                                        model: voice.model(),
                                    };
                                    this.start_singer_render(track, prepared, lease, cx);
                                }
                                Ok(_) => this.finish_cancelled_singer_export(&lease),
                                Err(error) => {
                                    this.finish_failed_singer_export(&lease, &error);
                                }
                            }
                        }
                        None => this.finish_cancelled_singer_export(&lease),
                    },
                    Ok(None) => this.finish_cancelled_singer_export(&lease),
                    Err(error) => this.finish_failed_singer_export(&lease, &error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts inference after the explicit voice-load job has installed a current model.
    fn start_singer_render(
        &mut self,
        track: TrackId,
        prepared: PreparedSingerRender,
        lease: SingerExportLease,
        cx: &mut Context<Self>,
    ) {
        let PreparedSingerRender { plan, model } = prepared;
        let landing = match self.session.begin_singer_landing(&plan) {
            Ok(job) => job,
            Err(error) => {
                self.finish_failed_singer_export(&lease, &error);
                return;
            }
        };
        let voice_name = self
            .session
            .singer_voice(track)
            .ok()
            .flatten()
            .map(|voice| voice.name.clone())
            .unwrap_or_default();
        let worker_progress = Arc::clone(&lease.progress);
        let worker_cancel = Arc::clone(&lease.cancel);
        let landing_cancel = Arc::clone(&lease.cancel);
        let result_lease = lease.clone();

        cx.spawn(async move |this, cx| {
            let sung = cx
                .background_executor()
                .spawn(async move {
                    landing
                        .render(&plan, &model, &worker_cancel, |done, total| {
                            let fraction = done as f32 / total.max(1) as f32;
                            worker_progress.store(fraction.to_bits(), Ordering::Relaxed);
                        })
                        .map_err(|error| (error.is_cancellation(), error))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                if !this.singer_export_is_current(&result_lease) {
                    return;
                }
                // Another window can change the connection, or reload the document, while
                // this overlay is open. A completed old performance must not replace it.
                if landing_cancel.load(Ordering::Relaxed)
                    || result_lease.generation != this.sung_preview_generation
                    || this.session.singer_input_fingerprint(track).ok()
                        != Some(result_lease.fingerprint)
                    || this.session.project_folder() != result_lease.folder.as_deref()
                {
                    this.finish_cancelled_singer_export(&result_lease);
                    cx.notify();
                    return;
                }
                let message = match sung {
                    Ok(Some(result)) => match this.session.continue_singer_landing(result) {
                        Ok(Some(seconds)) => {
                            this.sung_failures.remove(&track);
                            this.sung_retry.remove(&track);
                            let language = this.language();
                            let text = messages::take_sung(language, &voice_name, seconds);
                            this.set_status(text.clone());
                            Ok(text)
                        }
                        Ok(None) => {
                            let text = this.t(Key::SingCancelled).to_string();
                            this.set_status(text.clone());
                            Ok(text)
                        }
                        Err(error) => {
                            let text = this.failure(Key::CmdSing, &error);
                            this.set_failed_status(text.clone());
                            Err(text)
                        }
                    },
                    Ok(None) => {
                        let text = this.t(Key::SingCancelled).to_string();
                        this.set_status(text.clone());
                        Ok(text)
                    }
                    // Stopped on purpose: the previous take, if any, is untouched.
                    Err((true, _)) => {
                        let text = this.t(Key::SingCancelled).to_string();
                        this.set_status(text.clone());
                        Ok(text)
                    }
                    Err((false, error)) => {
                        let text = this.failure(Key::CmdSing, &error);
                        this.set_failed_status(text.clone());
                        Err(text)
                    }
                };
                if let Some(export) = this
                    .export
                    .as_mut()
                    .filter(|export| Arc::ptr_eq(&export.cancel, &result_lease.cancel))
                {
                    export.result = Some(message);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn singer_export_is_current(&self, lease: &SingerExportLease) -> bool {
        self.export.as_ref().is_some_and(|export| {
            export.result.is_none()
                && Arc::ptr_eq(&export.cancel, &lease.cancel)
                && Arc::ptr_eq(&export.progress, &lease.progress)
        })
    }

    fn finish_cancelled_singer_export(&mut self, lease: &SingerExportLease) {
        if !self.singer_export_is_current(lease) {
            return;
        }
        lease.cancel.store(true, Ordering::Relaxed);
        let text = self.t(Key::SingCancelled).to_string();
        self.set_status(text.clone());
        if let Some(export) = self.export.as_mut() {
            export.result = Some(Ok(text));
        }
    }

    fn finish_failed_singer_export(
        &mut self,
        lease: &SingerExportLease,
        error: &auris_session::SessionError,
    ) {
        if !self.singer_export_is_current(lease) {
            return;
        }
        let text = self.failure(Key::CmdSing, error);
        self.set_failed_status(text.clone());
        if let Some(export) = self.export.as_mut() {
            export.result = Some(Err(text));
        }
    }

    /// Asks any background re-render to stop: a person just took the stage.
    ///
    /// The flag is read between chunks, so the model finishes the chunk in hand and then
    /// puts the work down; whatever was rendered is thrown away, and the next quiet moment
    /// starts over from the text as it stands then.
    pub(crate) fn cancel_auto_sing(&mut self) {
        if let Some(auto) = &self.auto_sing {
            auto.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// The last failed attempt for this track, cleared when its input changes.
    pub(crate) fn singer_failure(&self, track: TrackId) -> Option<&str> {
        self.sung_failures
            .get(&track)
            .map(|failure| failure.message.as_str())
    }

    /// Explicitly retries a track, including a current take whose connection was changed.
    pub(crate) fn retry_singer_take(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if self.project().track(track).is_some_and(|track| {
            track
                .kind
                .as_singer()
                .is_some_and(|singer| singer.clips.iter().all(|clip| clip.notes.is_empty()))
        }) {
            self.sung_retry.remove(&track);
            let error = auris_session::SessionError::NothingToSing(track.0);
            self.set_failed_status(self.failure(Key::CmdSing, &error));
            cx.notify();
            return;
        }
        self.sung_failures.remove(&track);
        self.sung_retry.insert(track);
        if self
            .auto_sing
            .as_ref()
            .is_some_and(|auto| auto.track == track)
        {
            self.cancel_auto_sing();
        }
        self.auto_sing_seen = (
            self.session.revision(),
            std::time::Instant::now() - AUTO_SING_DEBOUNCE,
        );
        self.poll_auto_sing(cx);
        cx.notify();
    }

    /// Keeps an unrelated edit from repeatedly retrying an unavailable voice.
    fn refresh_singer_failures(&mut self) {
        let revision = self.session.revision();
        let folder = self.session.project_folder().map(Path::to_path_buf);
        self.sung_failures.retain(|track, failure| {
            if failure.folder != folder {
                return false;
            }
            if failure.revision != revision {
                if self.session.singer_input_fingerprint(*track).ok() != Some(failure.fingerprint) {
                    return false;
                }
                failure.revision = revision;
            }
            true
        });
    }

    /// Reports a failure only if the track still describes the attempted performance.
    fn record_singer_failure(
        &mut self,
        track: TrackId,
        fingerprint: u64,
        folder: Option<PathBuf>,
        error: &auris_session::SessionError,
    ) {
        if self.session.singer_input_fingerprint(track).ok() != Some(fingerprint)
            || self.session.project_folder() != folder.as_deref()
        {
            return;
        }
        let message = self.failure(Key::CmdSing, error);
        let failed_note = match error {
            SessionError::SingerLyric { clip, note, .. } => Some((*clip, *note)),
            _ => None,
        };
        if let Some((clip, index)) = failed_note
            && let Some((start, pitch)) = self.project().midi_clip(clip).and_then(|(_, clip)| {
                clip.notes
                    .get(index)
                    .map(|note| (clip.start + note.start, note.pitch))
            })
        {
            self.select_track(track);
            self.select_clip(Some(clip));
            self.selected_notes = BTreeSet::from([index]);
            self.score_layer = crate::ui::score_layer::ScoreLayer::Source;
            self.timeline.scroll_ticks = start.max(Ticks::ZERO);
            self.roll_timeline.scroll_ticks = start.max(Ticks::ZERO);
            let height = self
                .canvas
                .roll
                .get()
                .map(|bounds| f32::from(bounds.size.height))
                .filter(|height| *height > 0.0)
                .unwrap_or(self.pitch.row_height);
            self.pitch.center_on(pitch, gpui::px(height));
            self.show_panel(crate::dock::Panel::PianoRoll);
        }
        self.set_failed_status(message.clone());
        self.sung_failures.insert(
            track,
            SingerFailure {
                note: failed_note,
                revision: self.session.revision(),
                fingerprint,
                folder,
                message,
            },
        );
    }

    /// Keeps voiced singer tracks' takes abreast of their notes, from the repaint timer.
    ///
    /// Editing the score *is* the ask — pressing Sing after every word was the workflow this
    /// replaces — so no command starts this and no overlay stands over it; the header badge
    /// is the on-screen sign the voice is at work. Three rules keep it civil. It waits for
    /// [`AUTO_SING_DEBOUNCE`] of stillness, so a run of keystrokes costs one render, not
    /// one per key. It renders one track at a time and yields to the export overlay, so it
    /// never doubles the machine's load. Failures are remembered per track and input, while
    /// empty or voiceless tracks are skipped so the other singers keep moving.
    pub(crate) fn poll_auto_sing(&mut self, cx: &mut Context<Self>) {
        let revision = self.session.revision();
        self.refresh_singer_failures();

        // A render in flight: once per edit, ask whether the edit outdated it.
        if let Some(auto) = &mut self.auto_sing {
            if auto.checked != revision {
                auto.checked = revision;
                let track = auto.track;
                let fingerprint = auto.fingerprint;
                let stale = self.session.singer_input_fingerprint(track).ok() != Some(fingerprint);
                if stale {
                    self.cancel_auto_sing();
                }
            }
            return;
        }

        // The debounce: any movement of the revision restarts the clock.
        let now = std::time::Instant::now();
        if self.auto_sing_seen.0 != revision {
            self.auto_sing_seen = (revision, now);
            return;
        }
        if now.duration_since(self.auto_sing_seen.1) < AUTO_SING_DEBOUNCE {
            return;
        }
        if self.auto_sing.is_some()
            || self.choosing_export
            || self.export.as_ref().is_some_and(|e| e.result.is_none())
            || self.agent_vocal_busy()
        {
            return;
        }

        // Explicit retries go first; an empty or failed track never holds up its neighbours.
        let mut voiced: Vec<TrackId> = self
            .project()
            .tracks
            .iter()
            .filter(|track| {
                track.kind.as_singer().is_some_and(|singer| {
                    singer.voice.is_some() && singer.clips.iter().any(|clip| !clip.notes.is_empty())
                })
            })
            .map(|track| track.id)
            .collect();
        self.sung_retry.retain(|track| voiced.contains(track));
        voiced.sort_by_key(|track| !self.sung_retry.contains(track));
        let mut chosen = None;
        for track in voiced {
            if self.sung_failures.contains_key(&track) {
                continue;
            }
            let retry = self.sung_retry.remove(&track);
            if !retry && self.singer_take_badge(track) == SingerTakeState::Current {
                continue;
            }
            let Ok(fingerprint) = self.session.singer_input_fingerprint(track) else {
                continue;
            };
            let folder = self.session.project_folder().map(Path::to_path_buf);
            if let Err(error) = self.session.preflight_singer_plan(track) {
                if !matches!(error, auris_session::SessionError::NothingToSing(_)) {
                    self.record_singer_failure(track, fingerprint, folder, &error);
                }
                continue;
            }
            match self
                .session
                .begin_singer_voice_load_for_automatic_access(track)
            {
                Ok(job) => {
                    chosen = Some((track, fingerprint, folder, job));
                    break;
                }
                Err(error) => {
                    if !matches!(error, auris_session::SessionError::NothingToSing(_)) {
                        self.record_singer_failure(track, fingerprint, folder, &error);
                    }
                }
            }
        }
        let Some((track, fingerprint, folder, job)) = chosen else {
            return;
        };

        let cancel = Arc::new(AtomicBool::new(false));
        self.auto_sing = Some(AutoSing {
            track,
            fingerprint,
            cancel: Arc::clone(&cancel),
            checked: revision,
        });
        cx.notify();

        let result_cancel = Arc::clone(&cancel);
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { job.run(&cancel) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let current = this.auto_sing.as_ref().is_some_and(|auto| {
                    auto.track == track && Arc::ptr_eq(&auto.cancel, &result_cancel)
                });
                if !current {
                    return;
                }
                this.auto_sing = None;
                if result_cancel.load(Ordering::Relaxed) {
                    cx.notify();
                    return;
                }
                if this.session.singer_input_fingerprint(track).ok() != Some(fingerprint)
                    || this.session.project_folder() != folder.as_deref()
                {
                    cx.notify();
                    return;
                }
                let mut continue_scheduler = false;
                match loaded {
                    Ok(Some(result)) => {
                        if let Some(voice) = this.session.continue_singer_voice_load(result) {
                            match this.session.sing_plan_from_voice_load(track, None, &voice) {
                                Ok(plan) if plan.fingerprint == fingerprint => {
                                    let prepared = PreparedSingerRender {
                                        plan,
                                        model: voice.model(),
                                    };
                                    this.start_auto_singer_render(
                                        track,
                                        fingerprint,
                                        folder,
                                        result_cancel,
                                        prepared,
                                        cx,
                                    );
                                }
                                Ok(_) => {}
                                Err(error) => {
                                    this.record_singer_failure(track, fingerprint, folder, &error);
                                    continue_scheduler = true;
                                }
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        this.record_singer_failure(track, fingerprint, folder, &error);
                        continue_scheduler = true;
                    }
                }
                if continue_scheduler {
                    this.poll_auto_sing(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts automatic inference after its policy-checked voice load has completed.
    fn start_auto_singer_render(
        &mut self,
        track: TrackId,
        expected_fingerprint: u64,
        folder: Option<PathBuf>,
        cancel: Arc<AtomicBool>,
        prepared: PreparedSingerRender,
        cx: &mut Context<Self>,
    ) {
        let PreparedSingerRender { plan, model } = prepared;
        let landing = match self.session.begin_singer_landing(&plan) {
            Ok(job) => job,
            Err(error) => {
                self.record_singer_failure(track, expected_fingerprint, folder, &error);
                return;
            }
        };
        let voice_name = self
            .session
            .singer_voice(track)
            .ok()
            .flatten()
            .map(|voice| voice.name.clone())
            .unwrap_or_default();
        self.auto_sing = Some(AutoSing {
            track,
            fingerprint: expected_fingerprint,
            cancel: Arc::clone(&cancel),
            checked: self.session.revision(),
        });
        cx.notify();

        let landing_cancel = Arc::clone(&cancel);
        cx.spawn(async move |this, cx| {
            let sung = cx
                .background_executor()
                .spawn(async move {
                    let mut model = model.lock().expect("no thread panics holding a voice");
                    let rendered = model
                        .sing_render_with(
                            &plan.frames,
                            &plan.score,
                            plan.speaker,
                            plan.seed,
                            |_, _| !cancel.load(Ordering::Relaxed),
                        )
                        .map_err(auris_session::SessionError::from);
                    match rendered {
                        Ok(render) => landing.run(render, &cancel),
                        Err(error) => Err(error),
                    }
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let current = this.auto_sing.as_ref().is_some_and(|auto| {
                    auto.track == track && Arc::ptr_eq(&auto.cancel, &landing_cancel)
                });
                if !current {
                    return;
                }
                this.auto_sing = None;
                if landing_cancel.load(Ordering::Relaxed) {
                    cx.notify();
                    return;
                }
                if this.session.singer_input_fingerprint(track).ok() != Some(expected_fingerprint)
                    || this.session.project_folder() != folder.as_deref()
                {
                    cx.notify();
                    return;
                }
                match sung {
                    Ok(Some(result)) => match this.session.continue_singer_landing(result) {
                        Ok(Some(seconds)) => {
                            this.sung_failures.remove(&track);
                            let language = this.language();
                            this.set_status(messages::take_sung(language, &voice_name, seconds));
                        }
                        Ok(None) => {}
                        Err(error) => this.record_singer_failure(
                            track,
                            expected_fingerprint,
                            folder.clone(),
                            &error,
                        ),
                    },
                    Ok(None) => {}
                    Err(error) if error.is_cancellation() => {}
                    Err(error) => {
                        this.record_singer_failure(track, expected_fingerprint, folder, &error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Sings the wished preview note in the background, from the repaint timer.
    ///
    /// The audition path files a wish because a pointer handler has no executor in hand;
    /// this poll — one frame later at worst — renders it, caches it at the engine's rate,
    /// and plays it if the hand is still down on that note. One render at a time, and a
    /// drag sweeping pitches overwrites the wish while it waits, so the sweep costs the
    /// notes it settles on rather than everywhere it passed through.
    pub(crate) fn poll_sung_preview(&mut self, cx: &mut Context<Self>) {
        if self.sung_preview_rendering {
            return;
        }
        let Some(wish) = &self.sung_preview_wish else {
            return;
        };
        let track = wish.track;
        let key = wish.key.clone();
        if !self
            .session
            .singer_voice(track)
            .ok()
            .flatten()
            .is_some_and(|voice| {
                voice.path.resolve(self.session.project_folder()).as_ref() == Some(&key.voice)
                    && voice.speaker == key.speaker
            })
        {
            self.sung_preview_wish = None;
            return;
        }
        let job = match self.session.begin_singer_track_voice_load(track) {
            Ok(job) => job,
            Err(_) => {
                self.sung_preview_wish = None;
                return;
            }
        };
        let generation = self.sung_preview_generation;
        self.sung_preview_rendering = true;
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { job.run(&AtomicBool::new(false)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.sung_preview_generation {
                    this.sung_preview_rendering = false;
                    cx.notify();
                    return;
                }
                let still_requested = this
                    .sung_preview_wish
                    .as_ref()
                    .is_some_and(|wish| wish.track == track && wish.key == key);
                if !still_requested {
                    this.sung_preview_rendering = false;
                    cx.notify();
                    return;
                }
                match loaded {
                    Ok(Some(result)) => match this.session.continue_singer_voice_load(result) {
                        Some(voice) => match voice.speaker_id(key.speaker.as_deref()) {
                            Ok(speaker) => this.start_sung_preview_render(
                                track,
                                key,
                                generation,
                                speaker,
                                voice.model(),
                                cx,
                            ),
                            Err(_) => {
                                this.sung_preview_rendering = false;
                                this.sung_preview_wish = None;
                            }
                        },
                        None => this.sung_preview_rendering = false,
                    },
                    Ok(None) => this.sung_preview_rendering = false,
                    Err(_) => {
                        this.sung_preview_rendering = false;
                        this.sung_preview_wish = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts preview inference only after its voice model is warm in the session cache.
    fn start_sung_preview_render(
        &mut self,
        track: TrackId,
        key: crate::app::SungPreviewKey,
        generation: u64,
        speaker: u32,
        model: Arc<std::sync::Mutex<auris_session::VoiceModel>>,
        cx: &mut Context<Self>,
    ) {
        let frames = match self
            .session
            .preview_note_frames(track, key.pitch, &key.phonemes)
        {
            Ok(frames) => frames,
            Err(_) => {
                self.sung_preview_rendering = false;
                self.sung_preview_wish = None;
                return;
            }
        };
        let score = self.session.preview_note_score(&frames, key.pitch);
        let seed = key.seed;
        cx.spawn(async move |this, cx| {
            let sung = cx
                .background_executor()
                .spawn(async move {
                    let mut model = model.lock().expect("no thread panics holding a voice");
                    let rate = f64::from(model.info().sample_rate);
                    model
                        .sing_score(&frames, &score, speaker, seed)
                        .map(|samples| (samples, rate))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_sung_preview(track, key, generation, sung.map_err(|_| ()));
                cx.notify();
            });
        })
        .detach();
    }

    /// Lands an asynchronous audition without replacing a newer voice or note request.
    pub(crate) fn finish_sung_preview(
        &mut self,
        track: TrackId,
        key: crate::app::SungPreviewKey,
        generation: u64,
        sung: Result<(Vec<f32>, f64), ()>,
    ) {
        self.sung_preview_rendering = false;
        if generation != self.sung_preview_generation {
            return;
        }
        let still_requested = self
            .sung_preview_wish
            .as_ref()
            .is_some_and(|wish| wish.track == track && wish.key == key);
        let Ok((samples, rate)) = sung else {
            if still_requested {
                self.sung_preview_wish = None;
            }
            return;
        };
        let same_voice = self
            .session
            .singer_voice(track)
            .ok()
            .flatten()
            .is_some_and(|voice| {
                voice.path.resolve(self.session.project_folder()).as_ref() == Some(&key.voice)
                    && voice.speaker == key.speaker
            });
        if !same_voice {
            if still_requested {
                self.sung_preview_wish = None;
            }
            return;
        }
        let buffer = self.session.singer_preview_buffer(&samples, rate);
        if self.sung_previews.len() >= SUNG_PREVIEW_CACHE {
            self.sung_previews.clear();
        }
        self.sung_previews.insert(key, Arc::clone(&buffer));
        if still_requested {
            self.session.play_singer_preview(track, &buffer);
            self.sung_preview_wish = None;
        }
    }

    /// Writes the singer track's frame features — phonemes, pitch, energy — to a JSON file.
    pub(crate) fn export_singer_frames(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(track) = self.singer_target() else {
            self.set_failed_status(self.t(Key::ErrorNoSingerTrack).to_string());
            return;
        };
        let name = self
            .project()
            .track(track)
            .map(|track| track.name.clone())
            .unwrap_or_else(|| self.session.document_title());
        let language = self.language();
        let view = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let handle = rfd::AsyncFileDialog::new()
                    .set_title(Key::DialogExportFrames.get(language))
                    .set_file_name(format!("{name}.frames.json"))
                    .add_filter(Key::FilterJson.get(language), &["json"])
                    .save_file()
                    .await;
                let Some(handle) = handle else { return };
                let path = handle.path().to_path_buf();
                let _ = view.update(cx, |this, cx| {
                    this.start_singer_frames_export(track, path, cx);
                    cx.notify();
                });
            })
            .detach();
    }

    /// Renders and writes the already-chosen singer-frame destination on a worker.
    fn start_singer_frames_export(
        &mut self,
        track: TrackId,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let job = match self.session.begin_singer_frames_export(track, &path) {
            Ok(job) => job,
            Err(error) => {
                self.set_failed_status(self.failure(Key::CmdExportSingerFrames, &error));
                return;
            }
        };
        let label = self.t(Key::CmdExportSingerFrames).to_string();
        let Some((id, cancelled, _)) = self.start_background_command(label, false) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let written = cx
                .background_executor()
                .spawn(async move { job.run(&cancelled) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_background_command(id) {
                    return;
                }
                match written {
                    Ok(Some(result)) => match this.session.continue_singer_frames_export(result) {
                        Some(Ok((path, frames))) => this.set_status(messages::frames_exported(
                            this.language(),
                            &path.display().to_string(),
                            frames,
                        )),
                        Some(Err(error)) => {
                            this.set_failed_status(this.failure(Key::CmdExportSingerFrames, &error))
                        }
                        None => this.set_status(this.t(Key::BackgroundCommandChanged).to_string()),
                    },
                    Ok(None) => {
                        this.set_status(this.t(Key::BackgroundCommandCancelled).to_string())
                    }
                    Err(error) => {
                        this.set_failed_status(this.failure(Key::CmdExportSingerFrames, &error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Prompts for a destination and writes the document out as a MIDI file.
    pub(crate) fn export_midi(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.session.document_title();
        let language = self.language();
        let view = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let handle = rfd::AsyncFileDialog::new()
                    .set_title(Key::DialogExportMidi.get(language))
                    .set_file_name(format!("{name}.mid"))
                    .add_filter(Key::FilterMidi.get(language), &["mid"])
                    .save_file()
                    .await;
                let Some(handle) = handle else { return };
                let path = handle.path().to_path_buf();
                let _ = view.update(cx, |this, cx| {
                    this.start_midi_export(path, cx);
                    cx.notify();
                });
            })
            .detach();
    }

    /// Encodes and writes the already-chosen MIDI destination on a worker.
    fn start_midi_export(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let job = self.session.begin_midi_export(&path);
        let label = self.t(Key::CmdExportMidi).to_string();
        let Some((id, cancelled, _)) = self.start_background_command(label, false) else {
            return;
        };
        let worker_cancelled = Arc::clone(&cancelled);
        cx.spawn(async move |this, cx| {
            let written = cx
                .background_executor()
                .spawn(async move { job.run(&worker_cancelled) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish_background_command(id) {
                    return;
                }
                match written {
                    Ok(Some(result)) => {
                        match this
                            .session
                            .continue_midi_export(result, cancelled.as_ref())
                        {
                            Ok(Some(report)) => this.set_status(messages::midi_exported(
                                this.language(),
                                &report.path.display().to_string(),
                                report.notes,
                            )),
                            Ok(None) => {
                                this.set_status(this.t(Key::BackgroundCommandChanged).to_string())
                            }
                            Err(error) => {
                                this.set_failed_status(this.failure(Key::CmdExportMidi, &error));
                            }
                        }
                    }
                    Ok(None) => {
                        this.set_status(this.t(Key::BackgroundCommandCancelled).to_string())
                    }
                    Err(error) => {
                        this.set_failed_status(this.failure(Key::CmdExportMidi, &error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Renders every track alone, measures it, and sets the mix from what came out.
    pub(crate) fn balance_levels(&mut self, cx: &mut Context<Self>) {
        let Some((id, cancelled, progress)) =
            self.start_background_command(self.t(Key::EditBalanceLevels).to_string(), true)
        else {
            return;
        };
        let Some(progress) = progress else {
            return;
        };
        // Claim the single worker slot before preparing hosted render instances. A repeated
        // command while another job is running must be a cheap rejection, not a second round of
        // native-plugin setup on the GPUI thread.
        let job = self.session.begin_balance_levels_job();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut next = Some(job);
            while let Some(job) = next {
                let worker_progress = Arc::clone(&progress);
                let worker_cancelled = Arc::clone(&cancelled);
                let measured = cx
                    .background_executor()
                    .spawn(async move {
                        let mut update = |fraction: f32| {
                            worker_progress.store(fraction.to_bits(), Ordering::Relaxed);
                        };
                        job.run(
                            &mut RenderProgress::reporting(&mut update)
                                .cancelled_by(&worker_cancelled),
                        )
                    })
                    .await;
                let continued = this.update(cx, |this, cx| {
                    if !this.background_command_is_current(id) {
                        return None;
                    }
                    let step =
                        measured.and_then(|result| this.session.continue_composed_balance(result));
                    match &step {
                        Ok(auris_session::ComposeBalanceStep::Pending(_)) => {}
                        _ => {
                            this.background_command = None;
                        }
                    }
                    cx.notify();
                    Some(step)
                });
                match continued {
                    Ok(Some(Ok(auris_session::ComposeBalanceStep::Pending(job)))) => {
                        next = Some(job);
                    }
                    Ok(Some(Ok(auris_session::ComposeBalanceStep::Complete(report)))) => {
                        let _ = this.update(cx, |this, cx| {
                            let language = this.language();
                            let parts = report.tracks.len();
                            let lufs = report.now_lufs.unwrap_or(auris_session::TARGET_LUFS);
                            let short = report.short_by_db();
                            this.set_status(match short >= 1.0 {
                                true => messages::mix_balanced_short(language, parts, lufs, short),
                                false => messages::mix_balanced(language, parts, lufs),
                            });
                            cx.notify();
                        });
                        return;
                    }
                    Ok(Some(Err(SessionError::StaleBalance))) => {
                        let _ = this.update(cx, |this, cx| {
                            this.set_status(this.t(Key::BackgroundCommandChanged).to_string());
                            cx.notify();
                        });
                        return;
                    }
                    Ok(Some(Err(error))) => {
                        let _ = this.update(cx, |this, cx| {
                            if error.is_cancellation() {
                                this.set_status(
                                    this.t(Key::BackgroundCommandCancelled).to_string(),
                                );
                            } else {
                                this.set_failed_status(this.failure(Key::CmdBalanceLevels, &error));
                            }
                            cx.notify();
                        });
                        return;
                    }
                    Ok(None) | Err(_) => return,
                }
            }
        })
        .detach();
    }

    /// Prompts for an audio file and drops it onto a new audio track.
    pub(crate) fn import_audio(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let extensions: Vec<String> = auris_session::supported_audio_extensions()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let language = self.language();
        cx.spawn(async move |this, cx| {
            let extension_refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
            let handle = rfd::AsyncFileDialog::new()
                .set_title(Key::DialogImportAudio.get(language))
                .add_filter(Key::FilterAudio.get(language), &extension_refs)
                .pick_file()
                .await;
            let Some(handle) = handle else { return };
            let path = handle.path().to_path_buf();

            let Ok(rate) = this.update(cx, |this, cx| {
                let text = messages::importing(this.language(), path.display().to_string());
                this.set_status(text);
                cx.notify();
                // Read while the session is in hand: the decode has to land on the project's
                // rate, and the thread that does it cannot ask what that is.
                this.project().sample_rate
            }) else {
                return;
            };

            let loaded = read_file(
                cx.background_executor().clone(),
                Reading::Audio { rate },
                path.clone(),
            )
            .await;

            let _ = this.update(cx, |this, cx| {
                let start = this.playhead_ticks();
                match loaded.and_then(|loaded| this.take_loaded(&path, loaded, start)) {
                    Ok(line) => this.set_status(line),
                    Err(error) => this.set_failed_status(this.failure(Key::CmdImportAudio, &error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Prompts for audio files and adds them to a track's sampler map.
    ///
    /// The other way an audio file enters a song: rather than a clip on the timeline, a sound the
    /// track plays from its notes. Several may be chosen at once, each becoming a zone at the
    /// root its name spells. Decoded on a worker, like every other import.
    pub(crate) fn load_sample(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let extensions: Vec<String> = auris_session::supported_audio_extensions()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let language = self.language();
        cx.spawn(async move |this, cx| {
            let extension_refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
            let handles = rfd::AsyncFileDialog::new()
                .set_title(Key::DialogLoadSample.get(language))
                .add_filter(Key::FilterAudio.get(language), &extension_refs)
                .pick_files()
                .await;
            let Some(handles) = handles.filter(|handles| !handles.is_empty()) else {
                return;
            };
            let paths: Vec<PathBuf> = handles
                .iter()
                .map(|handle| handle.path().to_path_buf())
                .collect();
            let Ok(rate) = this.update(cx, |this, cx| {
                let text = messages::importing(this.language(), paths[0].display().to_string());
                this.set_status(text);
                cx.notify();
                this.project().sample_rate
            }) else {
                return;
            };
            let mut loaded = Vec::with_capacity(paths.len());
            for path in &paths {
                let read = read_file(
                    cx.background_executor().clone(),
                    Reading::Audio { rate },
                    path.clone(),
                )
                .await;
                loaded.push((path.clone(), read));
            }
            let _ = this.update(cx, |this, cx| {
                let decoded = loaded
                    .into_iter()
                    .map(|(path, read)| read.map(|read| (path, read)))
                    .collect::<Result<Vec<_>, _>>();
                match decoded.and_then(|decoded| this.take_samples(track, decoded)) {
                    Ok(line) => this.set_status(line),
                    Err(error) => {
                        this.set_failed_status(this.failure(Key::SamplerLoadSample, &error))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Gives decoded audio to a track's sampler, and says so.
    #[cfg(test)]
    pub(crate) fn take_sample(
        &mut self,
        track: TrackId,
        path: &Path,
        loaded: Loaded,
    ) -> Result<String, SessionError> {
        self.take_samples(track, vec![(path.to_path_buf(), loaded)])
    }

    /// Adds several decoded files to a track's sampler map in one undo step, and says so.
    pub(crate) fn take_samples(
        &mut self,
        track: TrackId,
        loaded: Vec<(PathBuf, Loaded)>,
    ) -> Result<String, SessionError> {
        let samples = loaded
            .into_iter()
            .map(|(path, loaded)| match loaded {
                Loaded::Audio(buffer) => Ok((path, buffer)),
                _ => Err(SessionError::EmptySample(path)),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let count = samples.len();
        let first = samples
            .first()
            .and_then(|(path, _)| path.file_stem())
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        self.session.place_samples(track, samples, false)?;
        Ok(match count {
            1 => messages::sample_loaded(self.language(), &first),
            _ => messages::samples_loaded(self.language(), count),
        })
    }

    /// Prompts for one audio file and plays it on one key of a drum track.
    ///
    /// `layer` adds it to what the key already plays, as a round-robin take, instead of
    /// replacing it.
    pub(crate) fn load_drum_sample(
        &mut self,
        track: TrackId,
        note: u8,
        layer: bool,
        cx: &mut Context<Self>,
    ) {
        let extensions: Vec<String> = auris_session::supported_audio_extensions()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let language = self.language();
        cx.spawn(async move |this, cx| {
            let extension_refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title(Key::DialogLoadSample.get(language))
                .add_filter(Key::FilterAudio.get(language), &extension_refs)
                .pick_file()
                .await
            else {
                return;
            };
            let path = handle.path().to_path_buf();
            let _ = this.update(cx, |this, cx| {
                this.read_drum_sample(track, note, path, layer, cx);
            });
        })
        .detach();
    }

    /// Decodes an audio file on a worker and plays it on one key of a drum track.
    ///
    /// The file dialog and a drop onto a pad both end here.
    pub(crate) fn read_drum_sample(
        &mut self,
        track: TrackId,
        note: u8,
        path: PathBuf,
        layer: bool,
        cx: &mut Context<Self>,
    ) {
        let rate = self.project().sample_rate;
        self.set_status(messages::importing(
            self.language(),
            path.display().to_string(),
        ));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let read = read_file(
                cx.background_executor().clone(),
                Reading::Audio { rate },
                path.clone(),
            )
            .await;
            let _ = this.update(cx, |this, cx| {
                match read
                    .and_then(|loaded| this.take_drum_sample(track, note, &path, loaded, layer))
                {
                    Ok(line) => this.set_status(line),
                    Err(error) => {
                        this.set_failed_status(this.failure(Key::SamplerLoadSample, &error))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Gives decoded audio to one key of a drum track, and says so.
    pub(crate) fn take_drum_sample(
        &mut self,
        track: TrackId,
        note: u8,
        path: &Path,
        loaded: Loaded,
        layer: bool,
    ) -> Result<String, SessionError> {
        let Loaded::Audio(buffer) = loaded else {
            return Err(SessionError::EmptySample(path.to_path_buf()));
        };
        self.session
            .place_drum_sample(track, note, path, buffer, layer)?;
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        Ok(messages::drum_sample_loaded(
            self.language(),
            &name,
            self.drum_lane_title(track, note),
        ))
    }

    /// Prompts for audio files and makes a new pad of each on a drum sampler track.
    pub(crate) fn load_drum_pads(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let extensions: Vec<String> = auris_session::supported_audio_extensions()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let language = self.language();
        cx.spawn(async move |this, cx| {
            let extension_refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
            let Some(handles) = rfd::AsyncFileDialog::new()
                .set_title(Key::DialogLoadSample.get(language))
                .add_filter(Key::FilterAudio.get(language), &extension_refs)
                .pick_files()
                .await
            else {
                return;
            };
            let paths = handles
                .iter()
                .map(|handle| handle.path().to_path_buf())
                .collect();
            let _ = this.update(cx, |this, cx| this.read_drum_pads(track, paths, cx));
        })
        .detach();
    }

    /// Decodes audio files on a worker, one after another, and makes a new pad of each.
    ///
    /// One at a time and in the order given, so the pads take keys in that order. The file
    /// dialog and a drop onto the pad list both end here.
    pub(crate) fn read_drum_pads(
        &mut self,
        track: TrackId,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let rate = self.project().sample_rate;
        cx.spawn(async move |this, cx| {
            for path in paths {
                let started = this.update(cx, |this, cx| {
                    this.set_status(messages::importing(
                        this.language(),
                        path.display().to_string(),
                    ));
                    cx.notify();
                });
                if started.is_err() {
                    return;
                }
                let read = read_file(
                    cx.background_executor().clone(),
                    Reading::Audio { rate },
                    path.clone(),
                )
                .await;
                let _ = this.update(cx, |this, cx| {
                    match read.and_then(|loaded| this.take_drum_pad(track, &path, loaded)) {
                        Ok(line) => this.set_status(line),
                        Err(error) => {
                            this.set_failed_status(this.failure(Key::SamplerLoadSample, &error))
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Makes a new pad of decoded audio on a drum track, and says so.
    pub(crate) fn take_drum_pad(
        &mut self,
        track: TrackId,
        path: &Path,
        loaded: Loaded,
    ) -> Result<String, SessionError> {
        let Loaded::Audio(buffer) = loaded else {
            return Err(SessionError::EmptySample(path.to_path_buf()));
        };
        let note = self.session.add_drum_pad(track, path, buffer)?;
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        Ok(messages::drum_sample_loaded(
            self.language(),
            &name,
            self.drum_lane_title(track, note),
        ))
    }

    /// Takes a pad off a drum track, its lane with it, and says so.
    pub(crate) fn remove_drum_pad(&mut self, track: TrackId, note: u8) {
        let title = self.drum_lane_title(track, note);
        match self.session.remove_drum_pad(track, note) {
            Ok(true) => {
                let line = messages::drum_pad_removed(self.language(), title);
                self.set_status(line);
            }
            Ok(false) => {}
            Err(error) => self.set_failed_status(error.to_string()),
        }
    }

    /// Gives a file that has been read to the document, and says what happened.
    ///
    /// The file dialogs and a drop all land here, which is what stops them from drifting apart —
    /// a gesture that imported a file without selecting the track it made would be a gesture whose
    /// result the user has to go and find.
    fn take_loaded(
        &mut self,
        path: &Path,
        loaded: Loaded,
        start: Ticks,
    ) -> Result<String, SessionError> {
        match loaded {
            Loaded::Audio(buffer) => self.take_audio(path, buffer, start),
            Loaded::Font(font) => self.take_soundfont(path, font),
        }
    }

    /// Puts decoded audio on a new track, and says so.
    fn take_audio(
        &mut self,
        path: &Path,
        buffer: AudioBuffer,
        start: Ticks,
    ) -> Result<String, SessionError> {
        self.session.place_audio(path, buffer, start)?;
        // The track it made is the last one, and it is scrolled to rather than merely selected:
        // an import onto an arrangement taller than the window otherwise lands out of sight.
        if let Some(track) = self.project().tracks.last().map(|track| track.id) {
            self.select_track(track);
        }
        Ok(messages::imported(
            self.language(),
            path.display().to_string(),
        ))
    }

    /// Opens the notice listing the files a project could not find, when the status line alone
    /// would not say enough.
    ///
    /// Which files and which tracks, not how many. The clips and parts that lost their sound are
    /// indistinguishable from silence on the timeline, and a count in a status line that the
    /// next command overwrites left the log as the only way to find out. When that is "enough"
    /// is [`wants_notice`]'s decision.
    pub(crate) fn show_missing_notice(&mut self, missing: &[auris_session::MissingAsset]) {
        if !wants_notice(missing) {
            return;
        }
        let lines = notice_lines(self.language(), missing, |track| {
            self.project().track(track).map(|track| track.name.clone())
        });
        self.open_prompt(crate::ui::prompt::Prompt::notice(
            self.t(Key::MissingAudioTitle),
            lines.into_iter().map(Into::into),
        ));
    }

    /// Looks, off this thread, for the installed files of hosted plugins the document names from
    /// files that have gone, and points the document at them.
    ///
    /// The commonest cause is a plugin author folding several files into one, as AmiSynth did
    /// with Modular, which leaves every project saved before it naming a file the installer
    /// retired. The search runs the plugins' code in worker processes, and what it finds is one
    /// undo step, so the repair is visible as an unsaved change and can be taken back.
    pub(crate) fn relink_plugins(&mut self, cx: &mut Context<Self>) {
        self.plugin_relink_generation += 1;
        let Some(job) = self.session.plugin_relink_job() else {
            return;
        };
        let generation = self.plugin_relink_generation;
        cx.spawn(async move |this, cx| {
            let cancelled = std::sync::atomic::AtomicBool::new(false);
            let plan = cx
                .background_executor()
                .spawn(async move { job.run(&cancelled, std::time::Duration::from_secs(60)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.plugin_relink_generation != generation {
                    return;
                }
                let plan = match plan {
                    Ok(plan) => plan,
                    Err(error) => {
                        log::warn!("relinking plugins failed: {error}");
                        return;
                    }
                };
                let applied = this.session.apply_plugin_relinks(&plan);
                let language = this.language();
                let mut missing: Vec<String> = plan
                    .unresolved
                    .iter()
                    .map(|link| link.file_name())
                    .collect();
                missing.sort();
                missing.dedup();
                let relinked = (!applied.is_empty())
                    .then(|| messages::plugins_relinked(language, applied.len()));
                let not_found = (!missing.is_empty()).then(|| {
                    messages::plugins_not_found(language, missing.len(), missing.join(", "))
                });
                let status = match (relinked, not_found) {
                    (Some(relinked), Some(not_found)) => format!("{relinked}; {not_found}"),
                    (Some(text), None) | (None, Some(text)) => text,
                    (None, None) => return,
                };
                this.set_status(status);
                cx.notify();
            });
        })
        .detach();
    }

    /// Prompts for a SoundFont and adds it to the project's library.
    ///
    /// Unlike importing audio this puts nothing on the timeline: a font is a shelf of sounds, and
    /// which track plays which one is a separate choice made in the library.
    pub(crate) fn import_soundfont(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let extensions: Vec<String> = auris_session::supported_soundfont_extensions()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let language = self.language();
        cx.spawn(async move |this, cx| {
            let extension_refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
            let handle = rfd::AsyncFileDialog::new()
                .set_title(Key::DialogImportSoundFont.get(language))
                .add_filter(Key::FilterSoundFont.get(language), &extension_refs)
                .pick_file()
                .await;
            let Some(handle) = handle else { return };
            let path = handle.path().to_path_buf();

            let Ok(shelf) = this.update(cx, |this, cx| {
                let text = messages::importing(this.language(), path.display().to_string());
                this.set_status(text);
                cx.notify();
                this.session.soundfont_shelf()
            }) else {
                return;
            };

            // A font is hundreds of megabytes often enough that reading one here would be a
            // window that stops answering for a second or two — and placing it in the library
            // is a copy of all of it when the library is on another volume.
            let loaded = read_file(
                cx.background_executor().clone(),
                Reading::Font { shelf },
                path.clone(),
            )
            .await;

            let _ = this.update(cx, |this, cx| {
                match loaded.and_then(|loaded| this.take_loaded(&path, loaded, Ticks::ZERO)) {
                    Ok(line) => this.set_status(line),
                    Err(error) => {
                        this.set_failed_status(this.failure(Key::CmdImportSoundFont, &error))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads one SoundFont into the library, opens it there, and says what it holds.
    fn take_soundfont(&mut self, path: &Path, font: LoadedFont) -> Result<String, SessionError> {
        let id = self.session.install_soundfont(path, font)?;
        let name = self
            .session
            .soundfonts()
            .find(|font| font.id == id)
            .map(|font| font.name.clone())
            .unwrap_or_default();
        let sounds = self.session.soundfont_presets(id).len();
        // Show what just arrived. The library is the only place these sounds can be chosen from,
        // and importing a font is the act of going to choose one.
        self.show_panel(crate::dock::Panel::Library);
        self.library
            .set_open(crate::ui::library::Branch::SoundFonts, true);
        self.library
            .set_open(crate::ui::library::Branch::Font(id), true);
        Ok(messages::soundfont_imported(self.language(), &name, sounds))
    }

    /// Does what a drop is asking for: opens a project, or reads files into the open one.
    ///
    /// The one destructive answer goes through the same guard the Open command does, so a drop
    /// that would throw away unsaved work asks first and can be answered with Save.
    pub(crate) fn accept_drop(
        &mut self,
        paths: Vec<PathBuf>,
        start: Ticks,
        cx: &mut Context<Self>,
    ) {
        match drop_action(&paths) {
            DropAction::Open(path) => {
                self.open_project_window(path, cx);
            }
            DropAction::OpenMidi(path) => {
                if self.confirm_discard(crate::ui::prompt::PendingAction::ImportMidi(path.clone()))
                {
                    self.import_midi_at(path, cx);
                }
            }
            DropAction::Import(dropped) => self.import_dropped(dropped, start, cx),
            DropAction::Confused => {
                self.set_failed_status(messages::project_wants_to_be_alone(self.language()))
            }
        }
        cx.notify();
    }

    /// Imports dropped files, in the order they were dropped.
    ///
    /// `start` is where dropped audio lands on the timeline. A font ignores it: a font goes on a
    /// shelf rather than onto a track, and where on the timeline it was let go means nothing.
    ///
    /// One file at a time, on this thread, with the status line repainted between each. Decoding
    /// is slow enough that a drop of a folder of takes would otherwise be several seconds of a
    /// frozen window with nothing to say what was happening.
    fn import_dropped(&mut self, dropped: Dropped, start: Ticks, cx: &mut Context<Self>) {
        let language = self.language();
        let mut outcome = DropOutcome::default();
        for path in &dropped.rejected {
            outcome.failed.push(messages::cannot_import(
                language,
                path.display().to_string(),
            ));
        }
        if dropped.accepted.is_empty() {
            // Nothing to read, so nothing to wait for: say so now rather than a frame later.
            self.report(outcome.summary(language));
            cx.notify();
            return;
        }

        cx.spawn(async move |this, cx| {
            for (path, kind) in dropped.accepted {
                let Ok((rate, shelf)) = this.update(cx, |this, cx| {
                    let text = messages::importing(this.language(), path.display().to_string());
                    this.set_status(text);
                    cx.notify();
                    (this.project().sample_rate, this.session.soundfont_shelf())
                }) else {
                    return;
                };

                // A font can be hundreds of megabytes and an audio file is decoded and resampled,
                // so both are read away from this thread. One at a time even so: a folder of takes
                // dropped at once would otherwise decode all of them into memory together.
                let loaded = read_file(
                    cx.background_executor().clone(),
                    Reading::of(kind, rate, shelf),
                    path.clone(),
                )
                .await;

                let done = this.update(cx, |this, cx| {
                    let done = loaded.and_then(|loaded| this.take_loaded(&path, loaded, start));
                    cx.notify();
                    // Turned into a line here, while the view that knows the language is in hand.
                    done.map_err(|error| this.failure(import_key(kind), &error))
                });
                match done {
                    Ok(Ok(line)) => outcome.imported.push(line),
                    Ok(Err(line)) => outcome.failed.push(line),
                    // The window has gone; there is nobody left to report to.
                    Err(_) => return,
                }
            }

            let _ = this.update(cx, |this, cx| {
                let language = this.language();
                this.report(outcome.summary(language));
                cx.notify();
            });
        })
        .detach();
    }

    /// Says what this build is.
    ///
    /// A notice sheet rather than a window: there is nothing to decide and nothing to type, and
    /// this application already has one way of putting a few lines on the screen and taking them
    /// away again.
    ///
    /// The version comes from the manifest at compile time, so it cannot drift from what was
    /// built. What people are usually after when they open this is exactly that number — it is
    /// the first thing any bug report needs.
    pub(crate) fn show_about(&mut self) {
        let status = self.session.audio_status();
        let lines = [
            format!("Auris Studio {}", env!("CARGO_PKG_VERSION")),
            // What the engine actually opened, and where the preferences live. Both are the
            // first things anybody is asked for when something is wrong, and both were only
            // findable by hunting through Settings and the file system.
            messages::audio_status(
                self.language(),
                &status.device,
                status.sample_rate,
                status.channels,
            ),
            auris_session::config_dir().display().to_string(),
        ];
        self.open_prompt(crate::ui::prompt::Prompt::notice(
            self.t(Key::CmdAbout),
            lines
                .into_iter()
                .filter(|line| !line.is_empty())
                .map(Into::into),
        ));
    }

    /// Puts a project at the head of the recent list and writes the settings out.
    ///
    /// Written straight away rather than on the way out, unlike the window's placement: the
    /// value of this list is highest exactly when the last session ended badly, and a crash
    /// that took the history of what was being worked on with it would be the one case it was
    /// for. It is one small file and this happens twice an hour at most.
    pub(crate) fn remember_recent(&mut self, path: &std::path::Path) {
        self.settings.remember_recent(path);
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Forgets every project in the recent list.
    pub(crate) fn forget_recent(&mut self) {
        self.settings.recent.clear();
        if let Err(error) = self.save_settings() {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Asks for a folder (or a CLAP/VST3 bundle) to look for plugins in, and remembers it.
    ///
    /// A folder picker rather than a file picker, which is the one dialog that works on both
    /// platforms: on macOS plugin bundles are directories, so a file picker cannot select one
    /// at all, and a folder picker selects either the bundle or a folder holding several.
    ///
    /// Nothing is loaded here. The added path is scanned for files the next time the browser
    /// draws, and opening one of them is still something a person has to ask for — see
    /// `Session::hosted_plugins_in`, which is where somebody else's code finally runs.
    pub(crate) fn add_plugin_path(&mut self, cx: &mut Context<Self>) {
        let language = self.language();
        cx.spawn(async move |this, cx| {
            let handle = rfd::AsyncFileDialog::new()
                .set_title(Key::DialogPluginFolder.get(language))
                .pick_folder()
                .await;
            let Some(handle) = handle else { return };
            let path = handle.path().to_path_buf();
            let _ = this.update(cx, |this, cx| {
                if !this.settings.plugin_paths.contains(&path) {
                    this.settings.plugin_paths.push(path);
                    if let Err(error) = this.save_settings() {
                        this.settings.plugin_paths.pop();
                        this.set_failed_status(this.failure(Key::BrowserAddPluginFolder, &error));
                    } else {
                        this.invalidate_plugin_files();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Stops looking in one of the added places.
    ///
    /// The plugins under it are not unloaded and a project that names one still names it — this
    /// is a browser listing, not a registry. What it does mean is that the file has to be found
    /// again before it can be added to anything new.
    pub(crate) fn forget_plugin_path(&mut self, path: &Path) -> Result<bool, SessionError> {
        let save = self.settings_saver();
        let removed = remove_plugin_path_and_save(&mut self.settings, path, save)?;
        if removed {
            self.invalidate_plugin_files();
        }
        Ok(removed)
    }

    /// Makes the browser look again after the plugin folders were durably changed.
    pub(crate) fn invalidate_plugin_files(&mut self) {
        // The same folders decide which plugins a document may load, so a plugin a project
        // names in a folder just added is loaded now rather than at the next open.
        self.session.set_plugin_paths(&self.settings.plugin_paths);
        self.plugin_discovery_generation = self.plugin_discovery_generation.wrapping_add(1);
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
        // The list of files was cached the first time the browser drew it, and the whole point
        // of this edit is that the answer has changed.
        self.clap_files =
            cfg!(test).then(|| std::sync::Arc::from(Vec::<std::path::PathBuf>::new()));
        self.vst3_files =
            cfg!(test).then(|| std::sync::Arc::from(Vec::<std::path::PathBuf>::new()));
        self.plugin_discovery_truncated = false;
        self.plugin_discovery_error = None;
        self.clap_contents.clear();
        self.vst3_contents.clear();
        self.plugin_probe_errors.clear();
        // Plugin-file branches are indexed into that cached list. A rescan may put a different
        // native binary at the same index, and stale disclosure state must never load it without
        // a new click from the user.
        self.library.forget_plugin_files();
    }

    /// Asks for a track's new name.
    ///
    /// A method rather than the body of one menu row, because there are three ways in now: the
    /// header's menu, the mixer strip's menu, and a double-click on the name itself. A name is
    /// the one thing about a track that is written rather than chosen, and reaching a menu to
    /// change it is a step nobody takes twice — which is how a project ends up with eight tracks
    /// called Audio 1.
    pub(crate) fn prompt_to_rename_track(&mut self, track: TrackId) {
        self.prompt_to_rename_track_at(track, crate::ui::inline_edit::header_name_spot(track));
    }

    /// Asks for a track's new name, typed over the label recorded as `spot`.
    pub(crate) fn prompt_to_rename_track_at(&mut self, track: TrackId, spot: gpui::SharedString) {
        let name = self
            .project()
            .track(track)
            .map(|track| track.name.clone())
            .unwrap_or_default();
        let title = self.t(Key::RenameTrackTitle);
        self.open_prompt(
            crate::ui::prompt::Prompt::new(
                title,
                crate::ui::prompt::PromptTarget::Track(track),
                name,
            )
            .inline(crate::ui::inline_edit::InlinePlace::Spot(spot)),
        );
    }

    /// Shows a track's automation lane on `target`, or hides it when it is already on that one.
    ///
    /// One lane per track: choosing a different parameter swaps what the row draws rather than
    /// stacking a second row. Clicking the parameter that is already showing closes it, which is
    /// what makes the same menu item both the way in and the way out.
    pub(crate) fn show_automation(&mut self, track: TrackId, target: ParamTarget) {
        match self.automation_lanes.get(&track) {
            Some(showing) if *showing == target => {
                self.automation_lanes.remove(&track);
            }
            _ => {
                self.automation_lanes.insert(track, target);
                // The row appears under the track, which on a full arrangement is past the bottom
                // of the panel — a command that opened something out of sight reads as one that
                // did nothing.
                self.reveal_track(track);
            }
        }
    }

    /// Puts a summary on the status line, in the colour its outcome deserves.
    fn report(&mut self, summary: Option<(String, bool)>) {
        let Some((line, succeeded)) = summary else {
            return;
        };
        match succeeded {
            true => self.set_status(line),
            false => self.set_failed_status(line),
        }
    }

    /// Opens the WAV choices for the complete arrangement.
    pub(crate) fn start_export(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_export_dialog(AudioExportTarget::Mix, cx);
    }

    /// Opens the WAV choices for the marked cycle region.
    pub(crate) fn start_export_cycle(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_export_dialog(AudioExportTarget::Cycle, cx);
    }

    /// Opens the WAV choices for one file per audible track.
    pub(crate) fn start_export_stems(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_export_dialog(AudioExportTarget::Stems, cx);
    }

    /// Opens the choices for one file per section of the structure lane.
    pub(crate) fn start_export_sections(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_export_dialog(AudioExportTarget::Sections, cx);
    }

    /// Opens the short audio-export form after refusing targets that cannot be written.
    fn open_export_dialog(&mut self, target: AudioExportTarget, cx: &mut Context<Self>) {
        if self.export_dialog.is_some()
            || self.choosing_export
            || self.export.as_ref().is_some_and(|e| e.result.is_none())
        {
            self.set_status(self.t(Key::ExportAlreadyRunning));
            return;
        }
        self.cancel_auto_sing();
        if let Some(reason) = target.unavailable(self.project()) {
            self.set_failed_status(self.t(reason));
            return;
        }
        if matches!(target, AudioExportTarget::Sections)
            && self
                .project()
                .sections
                .spans_in(Ticks::ZERO, self.project().end_tick())
                .is_empty()
        {
            self.set_failed_status(self.t(Key::NoSectionsToExport));
            return;
        }
        // A completed result is no longer the topmost decision once a new export is requested.
        self.export = None;
        let mut settings = self.settings.export;
        settings.normalize_for_project_rate(self.project().sample_rate);
        let intro_loop = auris_session::intro_loop_possible(self.project()).then_some(false);
        self.export_dialog = Some(ExportDialog {
            target,
            settings,
            intro_loop,
        });
        cx.notify();
    }

    /// Commits the visible audio choices and opens the appropriate destination picker, asking
    /// first when part of the song would be written as silence.
    pub(crate) fn confirm_export_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.export_dialog.take() else {
            return;
        };
        self.apply_export(dialog.settings);
        let export = PendingExport::Audio(dialog);
        if self.confirm_silence(export) {
            self.run_export(export, cx);
        }
        cx.notify();
    }

    /// Opens the destination picker an audio export's target asks for.
    pub(crate) fn choose_audio_destination(
        &mut self,
        dialog: ExportDialog,
        cx: &mut Context<Self>,
    ) {
        match dialog.target {
            AudioExportTarget::Mix => self.choose_export_destination(
                false,
                dialog.writes_intro_loop(),
                dialog.settings,
                cx,
            ),
            AudioExportTarget::Cycle => {
                self.choose_export_destination(true, false, dialog.settings, cx)
            }
            AudioExportTarget::Stems => self.choose_stems_destination(dialog.settings, cx),
            AudioExportTarget::Sections => self.choose_sections_destination(dialog.settings, cx),
        }
    }

    /// Where an export is to be written, from the dialog `ask` opens.
    ///
    /// A test has nobody to answer a native dialog, so there it is never opened: the answer is
    /// [`Self::scripted_export_destination`], and an empty one is a dialog that was cancelled.
    pub(crate) fn export_destination<A, F>(
        &mut self,
        ask: A,
    ) -> impl Future<Output = Option<PathBuf>> + use<A, F>
    where
        A: FnOnce() -> F + 'static,
        F: Future<Output = Option<rfd::FileHandle>> + 'static,
    {
        let scripted = self.scripted_export_destination.take();
        async move {
            if cfg!(test) {
                return scripted;
            }
            ask().await.map(|handle| handle.path().to_path_buf())
        }
    }

    /// Prompts for a folder and renders one audio file per track into it.
    ///
    /// The same flow as [`Self::start_export`] — one snapshot, one background render, one overlay
    /// with a bar and a Cancel — with a folder in place of a file name. It is a separate command
    /// rather than a checkbox on the export sheet because it answers a different question: an
    /// export is a piece to listen to, and stems are a session for somebody else to open.
    fn choose_stems_destination(&mut self, export: ExportPreferences, cx: &mut Context<Self>) {
        if self.choosing_export || self.export.as_ref().is_some_and(|e| e.result.is_none()) {
            self.set_status(self.t(Key::ExportAlreadyRunning));
            return;
        }
        let mut job = self
            .session
            .render_job_at(export.sample_rate.map(f64::from));
        let guard = self.session.export_guard();
        // Refused before the dialog opens, for the reason a cycle export is: a folder chosen for
        // an export that cannot happen is a question asked for nothing.
        let stems = job.stem_tracks().len();
        if stems == 0 {
            self.set_failed_status(self.t(Key::ErrorNothingToStem));
            return;
        }
        let options = OfflineOptions {
            sample_rate: export.sample_rate.map(f64::from),
            ..OfflineOptions::whole_project()
        };
        let settings =
            export.audio_settings(options.sample_rate.unwrap_or(job.project().sample_rate));
        self.choosing_export = true;
        let language = self.language();

        let destination = self.export_destination(move || {
            rfd::AsyncFileDialog::new()
                .set_title(Key::DialogExportStems.get(language))
                .pick_folder()
        });

        cx.spawn(async move |this, cx| {
            let Some(folder) = destination.await else {
                let _ = this.update(cx, |this, _| this.choosing_export = false);
                return;
            };

            let progress = Arc::new(AtomicU32::new(0));
            let cancel = Arc::new(AtomicBool::new(false));
            let _ = this.update(cx, |this, cx| {
                this.choosing_export = false;
                this.export = Some(ExportState {
                    path: folder.clone(),
                    progress: Arc::clone(&progress),
                    result: None,
                    cancel: Arc::clone(&cancel),
                    window: None,
                });
                cx.notify();
            });

            let render_folder = folder.clone();
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    let mut report = |fraction: f32| {
                        progress.store(fraction.to_bits(), Ordering::Relaxed);
                    };
                    let planned = job.stem_paths(&render_folder, settings.format);
                    guard
                        .check_stems(&render_folder, &planned)
                        .and_then(|()| {
                            job.render_audio_stems(
                                &render_folder,
                                &settings,
                                &options,
                                &mut RenderProgress::reporting(&mut report).cancelled_by(&cancel),
                            )
                        })
                        .map(|stems| stems.len())
                        .map_err(|error| {
                            (
                                error.is_cancellation(),
                                crate::i18n::error_text(&error, language),
                            )
                        })
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let language = this.language();
                let message = match rendered {
                    Ok(written) => {
                        let text = messages::exported_stems(
                            language,
                            written,
                            folder.display().to_string(),
                        );
                        this.set_status(text.clone());
                        Ok(text)
                    }
                    // Whatever was finished before the button was pressed stays on disk, which is
                    // why this is not phrased as a failure either.
                    Err((true, _)) => {
                        let text = Key::ExportCancelled.get(language).to_string();
                        this.set_status(text.clone());
                        Ok(text)
                    }
                    Err((false, error)) => {
                        let text =
                            messages::failed(language, Key::CmdExportStems.get(language), &error);
                        this.set_failed_status(text.clone());
                        Err(text)
                    }
                };
                if let Some(export) = this.export.as_mut() {
                    export.result = Some(message);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Prompts for a folder and renders one file per section of the structure lane into it,
    /// each trimmed, folded and normalised as the dialog asked.
    ///
    /// The stems flow with sections in place of tracks: a folder of sound effects or cues laid
    /// out one per section, ready for a game engine.
    fn choose_sections_destination(&mut self, export: ExportPreferences, cx: &mut Context<Self>) {
        if self.choosing_export || self.export.as_ref().is_some_and(|e| e.result.is_none()) {
            self.set_status(self.t(Key::ExportAlreadyRunning));
            return;
        }
        let mut job = self
            .session
            .render_job_at(export.sample_rate.map(f64::from));
        let guard = self.session.export_guard();
        let options = OfflineOptions {
            sample_rate: export.sample_rate.map(f64::from),
            ..OfflineOptions::whole_project()
        };
        let settings =
            export.audio_settings(options.sample_rate.unwrap_or(job.project().sample_rate));
        let shaping = export.shaping();
        let cuts = match job.section_cuts(&options, settings.format) {
            Ok(cuts) => cuts,
            Err(_) => {
                self.set_failed_status(self.t(Key::NoSectionsToExport));
                return;
            }
        };
        self.choosing_export = true;
        let language = self.language();

        let destination = self.export_destination(move || {
            rfd::AsyncFileDialog::new()
                .set_title(Key::DialogExportSections.get(language))
                .pick_folder()
        });

        cx.spawn(async move |this, cx| {
            let Some(folder) = destination.await else {
                let _ = this.update(cx, |this, _| this.choosing_export = false);
                return;
            };

            let progress = Arc::new(AtomicU32::new(0));
            let cancel = Arc::new(AtomicBool::new(false));
            let _ = this.update(cx, |this, cx| {
                this.choosing_export = false;
                this.export = Some(ExportState {
                    path: folder.clone(),
                    progress: Arc::clone(&progress),
                    result: None,
                    cancel: Arc::clone(&cancel),
                    window: None,
                });
                cx.notify();
            });

            let render_folder = folder.clone();
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    let mut report = |fraction: f32| {
                        progress.store(fraction.to_bits(), Ordering::Relaxed);
                    };
                    let planned: Vec<_> = cuts
                        .iter()
                        .map(|cut| render_folder.join(&cut.file_name))
                        .collect();
                    guard
                        .check_stems(&render_folder, &planned)
                        .and_then(|()| {
                            job.render_sections(
                                &render_folder,
                                &settings,
                                &options,
                                &shaping,
                                &mut RenderProgress::reporting(&mut report).cancelled_by(&cancel),
                            )
                        })
                        .map(|files| files.len())
                        .map_err(|error| {
                            (
                                error.is_cancellation(),
                                crate::i18n::error_text(&error, language),
                            )
                        })
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let language = this.language();
                let message = match rendered {
                    Ok(written) => {
                        let text = messages::exported_sections(
                            language,
                            written,
                            folder.display().to_string(),
                        );
                        this.set_status(text.clone());
                        Ok(text)
                    }
                    Err((true, _)) => {
                        let text = Key::ExportCancelled.get(language).to_string();
                        this.set_status(text.clone());
                        Ok(text)
                    }
                    Err((false, error)) => {
                        let text = messages::failed(
                            language,
                            Key::CmdExportSections.get(language),
                            &error,
                        );
                        this.set_failed_status(text.clone());
                        Err(text)
                    }
                };
                if let Some(export) = this.export.as_mut() {
                    export.result = Some(message);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The export flow behind both commands: the whole arrangement, or the cycle region.
    fn choose_export_destination(
        &mut self,
        cycle: bool,
        intro_loop: bool,
        export: ExportPreferences,
        cx: &mut Context<Self>,
    ) {
        // `export` is not set until a path comes back, so the running check alone let a second
        // Export through while the picker was still up — two renders, and the summary of
        // whichever finished second.
        if self.choosing_export || self.export.as_ref().is_some_and(|e| e.result.is_none()) {
            self.set_status(self.t(Key::ExportAlreadyRunning));
            return;
        }
        // A snapshot, so the render is unaffected by anything edited while it runs.
        let mut job = self
            .session
            .render_job_at(export.sample_rate.map(f64::from));
        let guard = self.session.export_guard();
        let target = if cycle {
            AudioExportTarget::Cycle
        } else {
            AudioExportTarget::Mix
        };
        let Some(options) = target.options(&job, export) else {
            self.set_failed_status(self.t(Key::NoCycleToExport));
            return;
        };
        // What the file will be labelled, which `render_to_audio` corrects if the render turns out
        // to run at another rate.
        let settings =
            export.audio_settings(options.sample_rate.unwrap_or(job.project().sample_rate));
        // An intro and loop is never trimmed: trimming would move the loop and cut the end it
        // wraps from.
        let shaping = DeliveryShaping {
            trim_silence: export.trim_silence && !intro_loop,
            ..export.shaping()
        };
        // Which command failed, when one does — and a different suggested name, so a cycle
        // bounced next to a full export does not offer to overwrite it.
        let command = target.command();
        self.choosing_export = true;
        let name = self.session.document_title();
        let suggested = target.file_name(&name, export.format);
        let extension = export.format.extension();
        let language = self.language();
        let filter = match export.format {
            AudioExportFormat::Wav => Key::FilterWav,
            AudioExportFormat::Flac => Key::FilterFlac,
            AudioExportFormat::Mp3 => Key::FilterMp3,
            AudioExportFormat::Ogg => Key::FilterOgg,
        };

        let destination = self.export_destination(move || {
            rfd::AsyncFileDialog::new()
                .set_title(Key::DialogExportWav.get(language))
                .set_file_name(suggested)
                .add_filter(filter.get(language), &[extension])
                .save_file()
        });

        cx.spawn(async move |this, cx| {
            let Some(path) = destination.await else {
                let _ = this.update(cx, |this, _| this.choosing_export = false);
                return;
            };

            let progress = Arc::new(AtomicU32::new(0));
            let cancel = Arc::new(AtomicBool::new(false));
            let _ = this.update(cx, |this, cx| {
                this.choosing_export = false;
                this.export = Some(ExportState {
                    path: path.clone(),
                    progress: Arc::clone(&progress),
                    result: None,
                    cancel: Arc::clone(&cancel),
                    window: None,
                });
                cx.notify();
            });

            let render_path = path.clone();
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    let mut report = |fraction: f32| {
                        progress.store(fraction.to_bits(), Ordering::Relaxed);
                    };
                    let mut progress = RenderProgress::reporting(&mut report).cancelled_by(&cancel);
                    guard
                        .check_file(&render_path)
                        .and_then(|()| {
                            // A shaped file is rendered whole, shaped, then written; a plain one
                            // streams straight to disk.
                            if shaping == DeliveryShaping::default() && !intro_loop {
                                job.render_to_audio(
                                    &render_path,
                                    &settings,
                                    &options,
                                    &mut progress,
                                )
                                .map(|summary| (summary.seconds, summary.peak_db))
                            } else {
                                job.render_delivery(
                                    &render_path,
                                    &settings,
                                    &options,
                                    &shaping,
                                    intro_loop,
                                    &mut progress,
                                )
                                .map(|file| (file.seconds, file.shaping.peak_db))
                            }
                        })
                        // Stringified here so nothing that is not `Send` has to cross back, but the
                        // one distinction that matters is kept: a cancellation is not a failure.
                        .map_err(|error| {
                            (
                                error.is_cancellation(),
                                crate::i18n::error_text(&error, language),
                            )
                        })
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                let language = this.language();
                let message = match rendered {
                    Ok((seconds, peak_db)) => {
                        let text = messages::exported(
                            language,
                            path.display().to_string(),
                            Seconds(seconds).format_clock(),
                            peak_db,
                        );
                        this.set_status(text.clone());
                        Ok(text)
                    }
                    // Stopped on purpose. In the ordinary colour, and phrased as a thing that
                    // was done rather than a thing that went wrong: an export somebody cancelled
                    // reported in red sends them looking for the fault.
                    Err((true, _)) => {
                        let text = Key::ExportCancelled.get(language).to_string();
                        this.set_status(text.clone());
                        Ok(text)
                    }
                    Err((false, error)) => {
                        let text = messages::failed(language, command.get(language), &error);
                        // The failure colour, like every other Err arm: once the overlay is
                        // dismissed the status line is the only record of the failure, and in
                        // the ordinary grey it read as just another note.
                        this.set_failed_status(text.clone());
                        Err(text)
                    }
                };
                if let Some(export) = this.export.as_mut() {
                    export.result = Some(message);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Scrolls the piano roll to the middle of the selected clip's pitch range.
    ///
    /// Without this, selecting a bass part while the roll is parked two octaves up shows an
    /// empty grid and looks like the clip is missing.
    pub(crate) fn center_roll_on_selection(&mut self) {
        if self.editing_a_drum_clip() {
            return;
        }
        let Some(clip) = self.selected_midi_clip() else {
            return;
        };
        // A clip with nothing in it yet opens on middle C, where most parts begin. It used to
        // keep the roll wherever it was parked, which for a new clip was the octave above C6.
        let middle = clip
            .pitch_range()
            .map_or(60, |range| ((range.0 as u16 + range.1 as u16) / 2) as u8);
        let body_height = crate::theme::Metrics::BOTTOM_DOCK_HEIGHT
            - crate::theme::Metrics::PANEL_HEADER_HEIGHT
            - crate::theme::Metrics::RULER_HEIGHT;
        self.pitch.center_on(middle, body_height);
    }

    /// `"Could not <action>: <reason>"`, with both halves translated.
    pub(crate) fn failure(&self, action: Key, error: &SessionError) -> String {
        messages::failed(
            self.language(),
            self.t(action),
            error_text(error, self.language()),
        )
    }

    /// Length of an audio clip on the musical timeline.
    pub(crate) fn audio_clip_length_ticks(&self, clip: &AudioClip) -> Ticks {
        self.session.audio_clip_length_ticks(clip)
    }
}

/// The command a dropped file would have been, so a failure names the same thing the menu does.
/// A file read into memory on a worker thread, waiting to be given to the document.
pub(crate) enum Loaded {
    /// Audio, decoded and resampled to the project's rate.
    Audio(AudioBuffer),
    /// A SoundFont, read whole.
    Font(LoadedFont),
}

/// Reads one file into memory away from the thread that draws.
///
/// The expensive half of an import — a decode and a resample, or hundreds of megabytes of
/// SoundFont — and the half that needs no document, so it can happen anywhere. It used to happen
/// on this thread, after a yield that let the status line paint first: the window then said what
/// it was about to do and stopped answering while it did it, which is a freeze with a caption.
///
async fn read_file(
    executor: gpui::BackgroundExecutor,
    reading: Reading,
    path: PathBuf,
) -> Result<Loaded, SessionError> {
    executor
        .spawn(async move {
            match reading {
                Reading::Audio { rate } => decode_audio(&path, rate).map(Loaded::Audio),
                Reading::Font { shelf: Some(shelf) } => {
                    read_soundfont_onto(&shelf, &path).map(Loaded::Font)
                }
                Reading::Font { shelf: None } => read_soundfont(&path).map(Loaded::Font),
            }
        })
        .await
}

/// What is to be read, and the one thing the reader needs that the file does not say.
#[derive(Clone, Debug, PartialEq)]
enum Reading {
    /// Audio, to be decoded and resampled to the project's rate.
    ///
    /// Carried rather than looked up: the rate is the document's, and the thread doing the
    /// reading is not the thread allowed to ask it anything.
    Audio {
        /// The project's sample rate.
        rate: f64,
    },
    /// A SoundFont, read whole.
    ///
    /// Carried for the audio rate's reason: where the library keeps its fonts is the session's
    /// to say, and placing the file there is part of the work that must not happen on the
    /// thread that draws.
    Font {
        /// The library's folder, or `None` when this session keeps no library.
        shelf: Option<PathBuf>,
    },
}

impl Reading {
    /// What a dropped file of this kind needs read.
    fn of(kind: DropKind, rate: f64, shelf: Option<PathBuf>) -> Reading {
        match kind {
            DropKind::Audio => Reading::Audio { rate },
            DropKind::SoundFont => Reading::Font { shelf },
            // `drop_action` sends everything that replaces the document down another branch, and
            // the two file dialogs that come here name what they asked for themselves.
            DropKind::Project | DropKind::Midi => {
                unreachable!("a whole document is opened, not imported into one")
            }
        }
    }
}

fn import_key(kind: DropKind) -> Key {
    match kind {
        DropKind::Audio => Key::CmdImportAudio,
        DropKind::SoundFont => Key::CmdImportSoundFont,
        DropKind::Project => Key::CmdOpenProject,
        DropKind::Midi => Key::CmdImportMidi,
    }
}

/// Whether a press on `clip` should leave the clip selection as it is.
///
/// Pulled out of the view so the rule can be tested: pressing a clip that is already part of a
/// selection spanning several tracks used to narrow the selection down to that track's first
/// clip, so dragging one of several selected clips moved only that one.
fn press_keeps_selection(selected: &BTreeSet<ClipId>, clip: Option<ClipId>) -> bool {
    clip.is_some_and(|id| selected.contains(&id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_plugin_folder_persistence_rolls_the_ordered_setting_back() {
        let first = PathBuf::from("first");
        let doomed = PathBuf::from("doomed");
        let last = PathBuf::from("last");
        let mut settings = Settings {
            plugin_paths: vec![first.clone(), doomed.clone(), last.clone()],
            ..Settings::default()
        };

        let result =
            remove_plugin_path_and_save(&mut settings, &doomed, |_| Err(SessionError::NoPath));

        assert!(matches!(result, Err(SessionError::NoPath)));
        assert_eq!(settings.plugin_paths, [first, doomed, last]);
    }

    #[test]
    fn successful_plugin_folder_persistence_receives_and_keeps_the_removed_setting() {
        let kept = PathBuf::from("kept");
        let doomed = PathBuf::from("doomed");
        let mut settings = Settings {
            plugin_paths: vec![kept.clone(), doomed.clone()],
            ..Settings::default()
        };
        let mut persisted = None;

        let removed = remove_plugin_path_and_save(&mut settings, &doomed, |candidate| {
            persisted = Some(candidate.plugin_paths.clone());
            Ok(())
        })
        .unwrap();

        assert!(removed);
        assert_eq!(persisted, Some(vec![kept.clone()]));
        assert_eq!(settings.plugin_paths, [kept]);
    }

    #[gpui::test]
    fn background_command_slot_rejects_duplicates_reports_progress_and_cancels(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx) = crate::harness::open(cx);
        let (id, cancelled, progress) = app.update(cx, |app, _| {
            let (id, cancelled, progress) = app
                .start_background_command("Long operation".to_owned(), true)
                .expect("the idle worker slot is available");
            assert!(
                app.start_background_command("Duplicate".to_owned(), true)
                    .is_none(),
                "a second worker was admitted while the first still owned the UI slot"
            );
            (id, cancelled, progress.unwrap())
        });
        progress.store(0.5_f32.to_bits(), Ordering::Relaxed);
        crate::harness::paint(&app, cx);
        assert!(cx.debug_bounds("background-command-progress").is_some());
        assert!(cx.debug_bounds("background-command-cancel").is_some());

        crate::harness::click("background-command-cancel", cx);
        app.read_with(cx, |app, _| {
            assert!(app.background_command.is_none());
            assert!(
                !app.background_command_is_current(id),
                "a cancelled worker result could still be applied"
            );
        });
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(
            !app.update(cx, |app, _| app.finish_background_command(id)),
            "an old worker released a newer or empty worker slot"
        );
    }

    #[gpui::test]
    fn midi_export_leaves_the_gpui_thread_and_clears_its_visible_job(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx) = crate::harness::open(cx);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "auris-gpui-midi-export-{}-{nonce}.mid",
            std::process::id()
        ));
        app.update(cx, |app, cx| {
            let track = app.session.add_default_instrument_track("MIDI").unwrap();
            let clip = app
                .session
                .add_midi_clip(track, "MIDI", Ticks::ZERO, Ticks::QUARTER)
                .unwrap();
            app.session
                .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
                .unwrap();
            app.start_midi_export(path.clone(), cx);
            assert!(
                app.background_command.is_some(),
                "the worker is visible before the callback returns"
            );
        });

        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.background_command.is_none());
            assert!(!app.status_failed, "a successful export is not an error");
        });
        assert!(path.is_file());
        std::fs::remove_file(path).unwrap();
    }

    #[gpui::test]
    fn save_as_stays_staged_until_the_gpui_continuation_publishes_it(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx) = crate::harness::open(cx);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("auris-gpui-save-{}-{nonce}", std::process::id()));
        let chosen = root.join("Song.auris");
        let document = root.join("Song").join("Song.auris");

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.session.add_default_instrument_track("Saved").unwrap();
                let job = app.session.begin_save_as(&chosen).unwrap();
                app.start_save_job(job, Some(chosen.clone()), None, window, cx);
                assert!(app.background_command.is_some());
                assert!(
                    !document.exists(),
                    "the worker may stage bytes but cannot publish before the continuation"
                );
            });
        });

        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.background_command.is_none());
            assert_eq!(app.session.path(), Some(document.as_path()));
            assert!(!app.session.is_dirty());
        });
        assert!(document.is_file());
        crate::harness::remove_project_folder(&app, cx, &root);
    }

    #[test]
    fn the_track_height_scale_covers_the_whole_lane_range() {
        assert_eq!(track_height_at(0.0), MIN_TRACK_HEIGHT);
        assert_eq!(track_height_at(1.0), MAX_TRACK_HEIGHT);
    }

    #[test]
    fn the_track_height_scale_round_trips_a_normal_lane() {
        let height = 72.0;
        assert!((track_height_at(track_height_fraction(height)) - height).abs() < 1e-4);
    }

    #[test]
    fn a_step_lands_on_the_grid_rather_than_carrying_an_offset_along() {
        let beat = Ticks(TICKS_PER_QUARTER);

        // From a line, a whole division either way.
        assert_eq!(stepped_playhead(Ticks(0), beat, 1), beat);
        assert_eq!(stepped_playhead(beat * 2, beat, -1), beat);

        // From between two lines, onto the nearer one in the direction of travel — never
        // half a division past it, which is what adding the step outright would do.
        let ragged = Ticks(TICKS_PER_QUARTER * 3 / 2);
        assert_eq!(stepped_playhead(ragged, beat, 1), beat * 2);
        assert_eq!(stepped_playhead(ragged, beat, -1), beat);

        // Walking back from anywhere reaches zero and stops there.
        assert_eq!(stepped_playhead(beat, beat, -1), Ticks(0));
        assert_eq!(stepped_playhead(Ticks(0), beat, -1), Ticks(0));
        assert_eq!(stepped_playhead(Ticks(1), beat, -1), Ticks(0));

        // And a walk out and back is a walk back to where it began, for any starting line —
        // the pair of rules is what makes the arrow keys usable at all.
        for bar in 0..8 {
            let at = beat * bar;
            let there = stepped_playhead(at, beat, 1);
            assert_eq!(stepped_playhead(there, beat, -1), at, "at bar {bar}");
        }
    }

    #[test]
    fn stepping_through_the_track_list_stops_at_both_ends() {
        let tracks = [TrackId(7), TrackId(8), TrackId(9)];

        assert_eq!(
            adjacent_track(&tracks, Some(TrackId(8)), 1),
            Some(TrackId(9))
        );
        assert_eq!(
            adjacent_track(&tracks, Some(TrackId(8)), -1),
            Some(TrackId(7))
        );

        // Past either end is the end again, not the other one. A list is a column with a top and
        // a bottom, and an arrow that wrapped would move the selection somewhere the eye is not.
        assert_eq!(
            adjacent_track(&tracks, Some(TrackId(9)), 1),
            Some(TrackId(9))
        );
        assert_eq!(
            adjacent_track(&tracks, Some(TrackId(7)), -1),
            Some(TrackId(7))
        );

        // With nothing selected the first press lands where the direction points.
        assert_eq!(adjacent_track(&tracks, None, 1), Some(TrackId(7)));
        assert_eq!(adjacent_track(&tracks, None, -1), Some(TrackId(9)));

        // A selection that has outlived its track behaves as no selection rather than as an
        // index into a list it is not in — which a `position` unwrapped to zero would have.
        assert_eq!(
            adjacent_track(&tracks, Some(TrackId(99)), 1),
            Some(TrackId(7))
        );

        // And a song with no tracks answers nothing at all rather than panicking on an index.
        assert_eq!(adjacent_track(&[], None, 1), None);
        assert_eq!(adjacent_track(&[], Some(TrackId(7)), -1), None);
    }

    #[test]
    fn pressing_a_clip_that_is_already_selected_keeps_the_rest() {
        let selected = BTreeSet::from([ClipId(1), ClipId(2)]);
        assert!(press_keeps_selection(&selected, Some(ClipId(2))));
    }

    #[test]
    fn pressing_anywhere_else_starts_a_new_selection() {
        let selected = BTreeSet::from([ClipId(1), ClipId(2)]);
        assert!(!press_keeps_selection(&selected, Some(ClipId(3))));
        assert!(
            !press_keeps_selection(&selected, None),
            "a press on empty lane space is not a press on a selected clip"
        );
        assert!(!press_keeps_selection(&BTreeSet::new(), Some(ClipId(1))));
    }

    #[test]
    fn new_clip_names_count_clips_on_the_target_track() {
        let mut project = Project::new("Song", 48_000.0);
        let first = project.add_singer_track("First", "auris.instrument.vocal");
        let second = project.add_singer_track("Second", "auris.instrument.vocal");

        assert_eq!(next_clip_ordinal(&project, first), 1);
        project
            .add_midi_clip(first, "Clip 1", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        project
            .add_midi_clip(first, "Clip 2", Ticks::QUARTER, Ticks::QUARTER)
            .unwrap();

        assert_eq!(next_clip_ordinal(&project, first), 3);
        assert_eq!(
            next_clip_ordinal(&project, second),
            1,
            "another track's clips do not number this one"
        );
    }
}
