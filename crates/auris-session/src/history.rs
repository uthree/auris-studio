//! Undo/redo over whole-project snapshots.
//!
//! A [`Project`] holds ids, numbers and note lists — never audio samples — so a clone costs a
//! few kilobytes even for a large arrangement. Snapshotting the whole document is therefore
//! affordable, and it removes a whole class of bugs that command-based undo suffers from, where
//! one edit path forgets to record its inverse.

use std::collections::VecDeque;

use auris_core::Project;
use auris_core::project::{ClipCurve, ClipId, SourceId};
use auris_core::time::Ticks;

use crate::param::ParamTarget;

/// What one undo step reverses.
///
/// An enum rather than a display string: the session must not decide what words a frontend
/// shows, and a localised frontend cannot translate a `String` that arrived from here. Adding a
/// variant makes every frontend's `match` fail to compile, which is the reminder we want.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Edit {
    /// A reusable instrument patch and its insert chain were applied.
    ApplySoundPreset,
    /// A hosted plugin's complete native state was replaced.
    SetPluginState,
    /// A measured drum assignment was applied, optionally remapping generated drum notes.
    ApplyDrumMap,
    /// A musical drum role's assigned MIDI key was added, changed or removed.
    SetDrumAssignment,
    /// Whole-document changes from an external editor or a grouped live-agent request.
    ExternalChanges,
    /// The document was returned to the far end of an undone branch.
    RestoreBranch,
    /// Cycle playback was turned on or off.
    ToggleLoop,
    /// The cycle region was moved.
    SetLoopRegion,
    /// Moving the punch region.
    SetPunchRegion,
    /// The tempo of one stretch of the timeline was turned.
    ///
    /// The position of the change being turned travels along, because repeated-edit coalescing
    /// compares whole `Edit` values — see [`Edit::AdjustParameter`]. Without it, nudging the
    /// tempo here and then seeking elsewhere and nudging there folded into a single step.
    ChangeTempo(Ticks),
    /// A tempo change was written somewhere on the timeline.
    SetTempoPoint,
    /// The song's genre or usage was chosen.
    SetStyle,
    /// The document's tuning was replaced.
    SetTuning,
    /// A tempo change was removed, letting the tempo before it run through.
    RemoveTempoPoint,
    /// A tempo change was set to glide to the next one, or to hold.
    SetTempoRamp,
    /// The time signature of one stretch of the timeline was changed.
    ///
    /// Carries the position of the change being turned, for the reason [`Edit::ChangeTempo`]
    /// does: the readout's wheel coalesces, and two stretches must not fold into one step.
    ChangeSignature(Ticks),
    /// A signature change was written somewhere on the timeline.
    SetSignaturePoint,
    /// A signature change was removed, letting the meter before it run through.
    RemoveSignaturePoint,
    /// An instrument track was added.
    AddInstrumentTrack,
    /// A drum track was added.
    AddDrumTrack,
    /// A singer track was added.
    AddSingerTrack,
    /// An audio track was added.
    AddAudioTrack,
    /// A bus was added.
    AddBusTrack,
    /// A track was deleted.
    DeleteTrack,
    /// A track was copied.
    DuplicateTrack,
    /// Bars of another project were laid into this one.
    PlaceExcerpt,
    /// A layer was added on another track's notes.
    AddLayerTrack,
    /// How a layer shapes its source's notes was changed.
    SetLayerShape,
    /// A layer was given notes of its own.
    DetachLayer,
    /// A note track was rendered and replaced with audio.
    ConvertTrackToAudio,
    /// A track was moved up or down the list.
    MoveTrack,
    /// Mixer nodes were moved in graph coordinates.
    MoveMixerNodes,
    /// Mixer nodes were automatically arranged.
    ArrangeMixerNodes,
    /// A track was renamed.
    RenameTrack,
    /// A track was given a different colour.
    SetTrackColor,
    /// Several tracks were recoloured together, such as by their sounds' timbre clusters.
    SetTrackColors,
    /// A track's lane was made taller or shorter.
    SetTrackHeight,
    /// A track was muted or unmuted.
    MuteTrack,
    /// A track was soloed or unsoloed.
    SoloTrack,
    /// A track's outputs were added, removed or pointed somewhere else.
    ///
    /// An output's *level* has no variant of its own: it is a mixer control like a fader, so
    /// turning one records [`Edit::AdjustParameter`] over [`ParamTarget::Output`] and coalesces
    /// the same way.
    SetTrackOutput,
    /// An output was moved before or after the fader.
    SetOutputTap,
    /// A track's instrument was replaced.
    ChangeInstrument,
    /// Hosted plugins whose files had gone were pointed at installed files holding the same
    /// plugins.
    RelinkPlugins,
    /// A key, a progression and a set of parts were written around a melody.
    Accompany,
    /// A clip was created.
    AddClip,
    /// A clip was deleted.
    DeleteClip,
    /// Clips were taken to the clipboard.
    ///
    /// The same removal as [`Edit::DeleteClip`] and a variant of its own all the same: what Undo
    /// is called decides whether somebody believes the material is gone or believes it is waiting
    /// to be pasted, and those are different things to believe.
    CutClips,
    /// Clips were laid down from the clipboard.
    PasteClips,
    /// A clip was copied.
    DuplicateClip,
    /// A clip was divided in two.
    SplitClip,
    /// Clips on one track were joined into one.
    JoinClips,
    /// A clip was renamed.
    RenameClip,
    /// A clip was muted or unmuted.
    MuteClip,
    /// A clip was moved along the timeline.
    MoveClip,
    /// A clip's length changed.
    ResizeClip,
    /// Time was inserted inside a MIDI clip.
    InsertClipTime,
    /// Time was removed from inside a MIDI clip.
    DeleteClipTime,
    /// A clip was set to repeat, or stopped repeating.
    ///
    /// Its own variant rather than [`Edit::ResizeClip`] because the two edges do different things
    /// and undo has to say which one is coming back: a resize changes what the clip *is*, and this
    /// changes only how many times it is said.
    LoopClip,
    /// An audio clip's own gain changed.
    SetClipGain,
    /// An audio clip's fade-in or fade-out changed.
    SetClipFade,
    /// Two overlapping clips were crossfaded into each other.
    ///
    /// Its own variant rather than [`Edit::SetClipFade`] because it is one decision about a join
    /// and it moves the fades on two clips: an undo labelled "the fade" would say nothing about
    /// which of them was about to change back, and it changes both.
    Crossfade,
    /// What tempo an audio clip was recorded at, or whether it follows the piece's, changed.
    ///
    /// One step for the pair, because they are one decision: telling a clip its tempo is what
    /// makes following it mean anything, and taking the tempo away stops it following.
    SetClipTempo,
    /// A note was added.
    AddNote,
    /// Notes were deleted.
    DeleteNotes,
    /// Notes were taken to the clipboard. See [`Edit::CutClips`] for why this is not a delete.
    CutNotes,
    /// Notes were laid down from the clipboard.
    PasteNotes,
    /// Notes were copied.
    DuplicateNotes,
    /// Notes were shifted in pitch.
    TransposeNotes,
    /// Notes were struck harder or softer.
    SetNoteVelocity,
    /// Notes were moved.
    MoveNotes,
    /// A note's length changed.
    ResizeNote,
    /// One field of one row of a clip's event list was rewritten.
    ///
    /// Its own step whichever column it was, because the list is a different gesture from the
    /// drag that would have made the same change: a value typed is a decision made once.
    EditEvent,
    /// Notes were snapped onto a division of the beat.
    QuantizeNotes,
    /// A note was given its word.
    SetLyric,
    /// A phrase was laid across a run of notes, one mora each.
    WriteLyrics,
    /// A note's phonemes were corrected by hand.
    SetPhonemes,
    /// One phoneme's sung length was pinned by hand.
    ///
    /// Carries its whole address because a boundary drag arrives as repeats and coalescing
    /// compares `Edit` values — two different boundaries must not fold into one step.
    SetPhonemeDuration(ClipId, usize, usize),
    /// A note's phoneme pins were all taken off, handing the timing back to the rule.
    ResetPhonemeTiming,
    /// A note's scoop — the rise into it — was set, adjusted or taken off.
    ///
    /// Carries its address for the reason [`Edit::SetPhonemeDuration`]'s does: a handle drag
    /// arrives as repeats, and two notes' handles must not fold into one step.
    SetScoop(ClipId, usize),
    /// A note's fall — the drop off its end — was set, adjusted or taken off.
    SetFall(ClipId, usize),
    /// A note's vibrato was set, adjusted or taken off.
    SetVibrato(ClipId, usize),
    /// A note's pitch ornaments were all taken off.
    ResetOrnaments,
    /// A singer track's frame hop was changed.
    SetFrameHop,
    /// A singer track was pointed at a voice model, or its voice was taken away.
    SetSingerVoice,
    /// A singer track was told which of its voice's speakers sings.
    SetSingerSpeaker,
    /// A singer track's take was rendered by its voice model.
    Sing,
    /// A problem the music linter found was repaired by its obvious fix.
    LintFix,
    /// The music linter was told to ignore, or to report again, some of its findings.
    LintSuppression,
    /// An effect was added to a chain.
    AddEffect,
    /// An effect was removed from a chain.
    RemoveEffect,
    /// An effect was bypassed or re-enabled.
    BypassEffect,
    /// A chain was reordered.
    ReorderEffects,
    /// An effect was pointed at a track to key from, or stopped listening to one.
    SetEffectSidechain,
    /// A parameter value changed.
    ///
    /// Which parameter travels along, because repeated-edit coalescing compares whole `Edit`
    /// values: without the target, a cutoff notch and a fader notch made within the window
    /// folded into a single step, and undo took both back at once.
    AdjustParameter(ParamTarget),
    /// A point was written on a parameter's automation lane, or moved along it.
    ///
    /// Which parameter travels along for the reason [`Edit::AdjustParameter`]'s does: a point
    /// dragged on one lane and then a point dragged on another must not fold into one step.
    WriteAutomation(ParamTarget),
    /// A point was taken off a lane.
    EraseAutomation,
    /// A point was written on a clip's pitch bend, or moved along it.
    ///
    /// Which clip travels along for the reason [`Edit::WriteAutomation`]'s parameter does: a bend
    /// drawn on one clip and then on another must not fold into a single undo step.
    WriteBend(ClipId),
    /// A point was taken off a clip's bend, or the whole curve was.
    EraseBend,
    /// A point was written on a clip's vocal tension curve, or moved along it.
    WriteTension(ClipId),
    /// A point was taken off a clip's vocal tension curve, or the whole curve was.
    EraseTension,
    /// A point was written on one of a clip's controllers, or moved along it.
    ///
    /// The controller number travels with the clip, so a frontend can say which lane was drawn on
    /// rather than "a controller" — and so that two lanes of the same clip do not fold into one
    /// undo step, for the reason two clips do not.
    WriteController(u8, ClipId),
    /// A point was taken off one of a clip's controllers, or the whole curve was.
    EraseController(u8),
    /// A whole lane was removed, giving the parameter its stored value back.
    ClearAutomation,
    /// An audio file was imported onto a track.
    ImportAudio,
    /// A take was recorded onto an audio track.
    RecordTake,
    /// A SoundFont was imported into the project.
    ImportSoundFont,
    /// A track was pointed at one of a SoundFont's sounds.
    ChoosePreset,
    /// Audio files were loaded into a track's sampler.
    LoadSample,
    /// A sampler's map changed: a recording's root, keys, layer or level, or one removed.
    EditSampleMap,
    /// The key changed somewhere on the timeline.
    SetKey,
    /// A chord changed somewhere on the timeline.
    SetChord,
    /// A chord moved along the timeline.
    MoveChord,
    /// A stretch of the timeline lost its chords.
    ClearHarmony,
    /// A section label changed somewhere on the timeline — written, renamed or removed.
    SetSection,
    /// A section boundary moved along the timeline.
    MoveSection,
    /// A line of the song-wide lyrics changed — written, retyped, removed or brought in from
    /// the sung notes.
    SetLyricLine,
    /// A lyric line moved along the timeline.
    MoveLyricLine,
    /// A comment was pinned, retyped or taken off.
    SetComment,
    /// A comment moved.
    MoveComment,
    /// A glissando was written, reshaped or taken off.
    SetGlissando,
    /// A glissando was written into its clip as notes.
    BakeGlissando,
    /// A score dynamic marking was written, moved or taken off.
    SetDynamics,
    /// A named progression was written across a range of bars.
    StampProgression,
    /// A clip was written from the harmony under it.
    GenerateClip,
    /// A short cue was composed: its progression, its section and its clips.
    ComposeCue,
    /// A generated clip stopped being generated.
    FreezeClip,
    /// How a clip's notes are performed changed, without the notes changing.
    ///
    /// Carries the clip, for the reason [`Edit::ChangeTempo`] carries its position: a dial on
    /// one clip's stack coalesces while it turns, and two clips must not fold into one step.
    SetClipTransforms(ClipId),
    /// A clip's performance was written into its notes, and the stack cleared.
    FreezeClipTransforms,
    /// The document was replaced by an adopted song.
    Compose,
    /// Every fader was set from a measurement of what the mix actually sounds like.
    BalanceLevels,
}

impl Edit {
    /// The step that writing on `which` records.
    ///
    /// A clip's curves share every command, and this is where they stop sharing: an undo menu
    /// saying "the pitch bend" over a wheel movement would be a menu that lies about the thing it
    /// is offering to take back.
    pub fn write_curve(which: ClipCurve, clip: ClipId) -> Edit {
        match which {
            ClipCurve::Bend => Edit::WriteBend(clip),
            ClipCurve::Tension => Edit::WriteTension(clip),
            ClipCurve::Controller(number) => Edit::WriteController(number, clip),
        }
    }

    /// The step that erasing from `which` records.
    pub fn erase_curve(which: ClipCurve) -> Edit {
        match which {
            ClipCurve::Bend => Edit::EraseBend,
            ClipCurve::Tension => Edit::EraseTension,
            ClipCurve::Controller(number) => Edit::EraseController(number),
        }
    }
}

/// Notes the whole history may hold before the oldest step is dropped.
///
/// A step limit alone bounds the *count* and not the size, and the module's "a few kilobytes"
/// is right about audio and not about documents in general: a `pop-band` preset — eleven tracks,
/// 1 841 notes — is a 566 KB document, which is about 300 bytes a note, and a long arrangement
/// with a sung part carries lyrics and per-note phonemes on top of that. Sixty-four of those is
/// the number nothing was watching.
///
/// Two million notes is roughly half a gigabyte by that measure, and more than a thousand steps
/// on a document the size of that preset — so the step limit is still what a session of ordinary
/// edits runs into, and this only catches the documents that would have been a problem.
///
/// Notes rather than bytes because counting them is a walk over the clips with nothing
/// allocated, while measuring the snapshot would mean serialising a whole document on every
/// edit. It is a proxy, and named as one.
const NOTE_BUDGET: usize = 2_000_000;

/// Branches a history keeps at once; the oldest goes first.
///
/// A branch is one whole document, like an undo step, so the bound is the same kind of bound as
/// the step limit. Sixteen is a session's worth of changing one's mind; it is also small beside
/// sixty-four steps, which is what keeps the branches from deciding how much undo there is.
const BRANCH_LIMIT: usize = 16;

/// A bounded undo/redo stack of project snapshots.
///
/// Undo then a new edit used to throw the undone steps away, as every linear editor does. They
/// are kept instead as a branch: the state at the far end of the line that was left, which
/// [`Session::restore_undo_branch`](crate::Session::restore_undo_branch) returns to as one
/// ordinary edit. Undo and Redo themselves stay linear — a key that sometimes chose a branch
/// would be a key nobody could predict — so a branch is reached only by asking for it.
pub struct History {
    past: VecDeque<Snapshot>,
    future: VecDeque<Snapshot>,
    branches: VecDeque<Branch>,
    limit: usize,
    pub(crate) recording_agent: Option<AgentGroup>,
    /// Snapshots ever appended to `past`, so a [`Mark`] knows how many to take back off.
    appended: u64,
    /// The id the next branch gets; ids are never reused, so a [`Mark`] can tell new from old.
    next_branch: u64,
}

/// A line of edits Undo walked back from and a new edit then left behind.
#[derive(Clone)]
struct Branch {
    id: u64,
    /// The document at the branch's far end: the newest state reached on it.
    tip: Project,
    /// The steps that were undone, oldest first.
    edits: Vec<Edit>,
    /// Whether an agent's request made any of them.
    agent: bool,
}

/// A kept branch as a frontend or an agent is told about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchSummary {
    /// What [`Session::restore_undo_branch`](crate::Session::restore_undo_branch) is given.
    pub id: u64,
    /// How many steps were undone to leave it.
    pub steps: usize,
    /// The newest of those steps: the edit that made the state the branch keeps.
    pub last_edit: Edit,
    /// Whether an agent's request made any of the steps.
    pub agent: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct AgentGroup {
    pub(crate) id: u64,
    pub(crate) interrupted: bool,
}

/// Where the history stood before an edit that may yet be withdrawn.
///
/// An agent's edits within one request share a single snapshot, so withdrawing one of them by
/// undoing would take the request's earlier, accepted edits with it. A mark instead lets the
/// history be put back exactly as it was, with the redo branch the edit cleared.
pub(crate) struct Mark {
    appended: u64,
    next_branch: u64,
    last_agent: Option<Option<AgentGroup>>,
    future: Option<VecDeque<Snapshot>>,
}

#[derive(Clone)]
struct Snapshot {
    edit: Edit,
    project: Project,
    agent: Option<AgentGroup>,
}

impl Default for History {
    fn default() -> Self {
        Self::new(64)
    }
}

/// Notes one snapshot is holding, the proxy [`NOTE_BUDGET`] is measured in.
fn snapshot_notes(project: &Project) -> usize {
    project
        .tracks
        .iter()
        .map(|track| {
            let note_clips: usize = track
                .kind
                .note_clips()
                .into_iter()
                .flatten()
                .map(|clip| clip.notes.len())
                .sum();
            note_clips
        })
        .sum()
}

impl History {
    pub(crate) fn references_source(&self, id: SourceId) -> bool {
        self.past
            .iter()
            .chain(&self.future)
            .map(|snapshot| &snapshot.project)
            .chain(self.branches.iter().map(|branch| &branch.tip))
            .any(|project| project.audio_sources.contains_key(&id))
    }

    /// A history holding at most `limit` undo steps.
    pub fn new(limit: usize) -> Self {
        Self {
            past: VecDeque::new(),
            future: VecDeque::new(),
            branches: VecDeque::new(),
            limit: limit.max(1),
            recording_agent: None,
            appended: 0,
            next_branch: 0,
        }
    }

    /// Remember the present state so [`Self::rollback`] can return to it.
    ///
    /// The redo branch is copied only when there is one, which during an agent's request there
    /// almost never is.
    pub(crate) fn mark(&self) -> Mark {
        Mark {
            appended: self.appended,
            next_branch: self.next_branch,
            last_agent: self.past.back().map(|snapshot| snapshot.agent),
            future: (!self.future.is_empty()).then(|| self.future.clone()),
        }
    }

    /// Forget every step recorded since `mark`, restoring the redo branch they cleared.
    ///
    /// A step that eviction pushed off the far end in the meantime stays gone; it was the oldest
    /// in a full history, and losing it is the price of not copying the whole stack per edit.
    pub(crate) fn rollback(&mut self, mark: Mark) {
        for _ in mark.appended..self.appended {
            self.past.pop_back();
        }
        self.appended = mark.appended;
        if let (Some(last), Some(agent)) = (self.past.back_mut(), mark.last_agent) {
            last.agent = agent;
        }
        if let Some(future) = mark.future {
            self.future = future;
        }
        // The redo branch just put back is the branch the withdrawn edit had kept.
        self.branches.retain(|branch| branch.id < mark.next_branch);
        self.next_branch = mark.next_branch;
    }

    /// Records the state *before* `edit`.
    ///
    /// Call this immediately before mutating the project. Recording a new edit discards the
    /// redo stack, which is what every editor does after diverging from an undone branch.
    pub fn push(&mut self, edit: Edit, project: &Project) {
        self.keep_branch();
        if let Some(group) = self.recording_agent
            && let Some(last) = self.past.back_mut()
            && last.agent.is_some_and(|held| held.id == group.id)
        {
            last.agent = Some(group);
            return;
        }
        self.past.push_back(Snapshot {
            edit: if self.recording_agent.is_some() {
                Edit::ExternalChanges
            } else {
                edit
            },
            project: project.clone(),
            agent: self.recording_agent,
        });
        self.appended += 1;
        // A deque, so dropping the oldest step is not a move of every other whole document.
        while self.past.len() > self.limit {
            self.past.pop_front();
        }
        // And a second bound, on how much those steps hold rather than how many there are.
        // Branches go first: they are the history nobody is walking. The newest step is never
        // dropped: an undo that could not go back one step would be worse than the memory.
        while !self.branches.is_empty() && self.held_notes() > NOTE_BUDGET {
            self.branches.pop_front();
        }
        while self.past.len() > 1 && self.held_notes() > NOTE_BUDGET {
            self.past.pop_front();
        }
    }

    /// Moves a redo stack that is about to be discarded into a branch.
    ///
    /// A branch whose far end is a state another branch already keeps replaces it rather than
    /// joining it: undoing to the same place twice and editing on is one change of mind, not
    /// two copies of the document.
    fn keep_branch(&mut self) {
        if self.future.is_empty() {
            return;
        }
        let steps = std::mem::take(&mut self.future);
        // The back of the redo stack is the next step Redo would reapply, so the oldest; the
        // front is where Undo started from.
        let edits: Vec<Edit> = steps.iter().rev().map(|snapshot| snapshot.edit).collect();
        let agent = steps.iter().any(|snapshot| snapshot.agent.is_some());
        let tip = steps
            .into_iter()
            .next()
            .expect("a non-empty redo stack")
            .project;
        self.branches.retain(|branch| branch.tip != tip);
        self.branches.push_back(Branch {
            id: self.next_branch,
            tip,
            edits,
            agent,
        });
        self.next_branch += 1;
        while self.branches.len() > BRANCH_LIMIT {
            self.branches.pop_front();
        }
    }

    /// The kept branches, newest first.
    pub fn branches(&self) -> Vec<BranchSummary> {
        self.branches
            .iter()
            .rev()
            .map(|branch| BranchSummary {
                id: branch.id,
                steps: branch.edits.len(),
                last_edit: *branch.edits.last().expect("a branch holds a step"),
                agent: branch.agent,
            })
            .collect()
    }

    /// The document a kept branch ends in, without removing the branch.
    ///
    /// Returning to a branch is an ordinary edit, and an edit can be withdrawn or undone; the
    /// branch staying where it was is what lets either happen without losing it.
    pub fn branch_tip(&self, id: u64) -> Option<&Project> {
        self.branches
            .iter()
            .find(|branch| branch.id == id)
            .map(|branch| &branch.tip)
    }

    /// Notes every snapshot and kept branch is holding, which is what [`NOTE_BUDGET`] bounds.
    fn held_notes(&self) -> usize {
        self.past
            .iter()
            .chain(&self.future)
            .map(|snapshot| &snapshot.project)
            .chain(self.branches.iter().map(|branch| &branch.tip))
            .map(snapshot_notes)
            .sum()
    }

    /// Applies an unrecorded state change to both branches without discarding history.
    pub(crate) fn for_each_project_mut(&mut self, mut apply: impl FnMut(&mut Project)) {
        for snapshot in self.past.iter_mut().chain(self.future.iter_mut()) {
            apply(&mut snapshot.project);
        }
        for branch in &mut self.branches {
            apply(&mut branch.tip);
        }
    }

    /// Keeps an unrecorded loop switch outside the meaning of every undo snapshot.
    pub fn sync_loop_enabled(&mut self, current: &Project) {
        self.for_each_project_mut(|project| project.loop_enabled = current.loop_enabled);
    }

    /// Seeds snapshots that do not yet have a loop region without replacing authored regions.
    pub fn seed_missing_loop_regions(&mut self, current: &Project) {
        let Some(region) = current.loop_region else {
            return;
        };
        self.for_each_project_mut(|project| {
            if project.loop_region.is_none() {
                project.loop_region = Some(region);
            }
        });
    }

    /// Keeps an unrecorded punch switch outside the meaning of every undo snapshot.
    pub fn sync_punch_enabled(&mut self, current: &Project) {
        self.for_each_project_mut(|project| project.punch_enabled = current.punch_enabled);
    }

    /// Seeds snapshots that do not yet have a punch region without replacing authored regions.
    pub fn seed_missing_punch_regions(&mut self, current: &Project) {
        let Some(region) = current.punch_region else {
            return;
        };
        self.for_each_project_mut(|project| {
            if project.punch_region.is_none() {
                project.punch_region = Some(region);
            }
        });
    }

    /// Keeps the view-adjacent editing grid outside the meaning of every undo snapshot.
    pub fn sync_grid(&mut self, current: &Project) {
        self.for_each_project_mut(|project| project.grid = current.grid);
    }

    /// Steps back, returning the project state to restore.
    ///
    /// `current` is the live project, which moves onto the redo stack.
    pub fn undo(&mut self, current: &Project) -> Option<Project> {
        let snapshot = self.past.pop_back()?;
        self.future.push_back(Snapshot {
            edit: snapshot.edit,
            project: current.clone(),
            agent: snapshot.agent,
        });
        Some(snapshot.project)
    }

    /// Steps forward, returning the project state to restore.
    pub fn redo(&mut self, current: &Project) -> Option<Project> {
        let snapshot = self.future.pop_back()?;
        self.past.push_back(Snapshot {
            edit: snapshot.edit,
            project: current.clone(),
            agent: snapshot.agent,
        });
        Some(snapshot.project)
    }

    /// The edit that [`Self::undo`] would reverse.
    pub fn undo_edit(&self) -> Option<Edit> {
        self.past.back().map(|s| s.edit)
    }

    /// The edit that [`Self::redo`] would reapply.
    pub fn redo_edit(&self) -> Option<Edit> {
        self.future.back().map(|s| s.edit)
    }

    /// `true` when there is something to undo.
    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    /// `true` when there is something to redo.
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub(crate) fn agent_target(&self, redo: bool) -> Option<u64> {
        let stack = if redo { &self.future } else { &self.past };
        stack
            .back()?
            .agent
            .filter(|group| !group.interrupted)
            .map(|group| group.id)
    }

    pub(crate) fn agent_summary(&self, redo: bool) -> serde_json::Value {
        let stack = if redo { &self.future } else { &self.past };
        serde_json::json!({"available_group":self.agent_target(redo),"total":stack.len(),
            "entries":stack.iter().rev().take(8).map(|snapshot|serde_json::json!({
                "agent_group":snapshot.agent.map(|group|group.id),
                "interrupted":snapshot.agent.is_some_and(|group|group.interrupted),
                "edit":format!("{:?}",snapshot.edit)
            })).collect::<Vec<_>>()})
    }

    /// Forgets all history, for example after opening a different project.
    pub fn clear(&mut self) {
        self.past.clear();
        self.future.clear();
        self.branches.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_named(name: &str) -> Project {
        Project::new(name, 48_000.0)
    }

    /// A project carrying `notes` notes on one clip, for measuring what a snapshot holds.
    fn project_with_notes(name: &str, notes: usize) -> Project {
        use auris_core::project::{ClipId, MidiClip, Note};
        use auris_core::time::Ticks;

        let mut project = Project::new(name, 48_000.0);
        let track = project.add_instrument_track(name, "auris.synth.chiptune");
        let clips = project
            .track_mut(track)
            .and_then(|track| track.kind.note_clips_mut())
            .expect("an instrument track holds note clips");
        let mut clip = MidiClip::new(ClipId(1), "notes", Ticks::ZERO, Ticks(1920));
        clip.notes = (0..notes)
            .map(|index| Note::new(60, Ticks(index as i64 * 120), Ticks(120)))
            .collect();
        clips.push(clip);
        project
    }

    #[test]
    fn a_document_too_large_to_keep_sixty_four_of_loses_the_oldest_steps() {
        // The step limit bounds the count and not the size. Sixty-four snapshots of a document
        // with enough notes in it is the case nothing was watching, so the note budget drops the
        // oldest steps rather than the whole history growing with the document.
        let mut history = History::default();
        let big = project_with_notes("big", NOTE_BUDGET / 4);
        for _ in 0..8 {
            history.push(Edit::AddNote, &big);
        }

        assert!(
            history.held_notes() <= NOTE_BUDGET,
            "the budget was exceeded: {} notes",
            history.held_notes()
        );
        assert!(history.can_undo(), "the newest step was dropped");
    }

    #[test]
    fn the_newest_step_survives_a_document_larger_than_the_whole_budget() {
        // One snapshot over budget on its own: undo must still go back one step. Losing the
        // ability to undo at all would be worse than holding the memory.
        let mut history = History::default();
        let enormous = project_with_notes("enormous", NOTE_BUDGET + 1);
        history.push(Edit::AddNote, &enormous);

        assert!(history.can_undo(), "the only step was dropped");
        assert_eq!(history.undo_edit(), Some(Edit::AddNote));
    }

    #[test]
    fn an_ordinary_session_is_still_bounded_by_the_step_limit() {
        // The budget must not change what a session of ordinary edits does: sixty-four steps of
        // a small document, and the sixty-fifth drops the first.
        let mut history = History::default();
        for index in 0..80 {
            history.push(Edit::AddNote, &project_named(&format!("step {index}")));
        }
        assert_eq!(history.past.len(), 64);
    }

    #[test]
    fn undo_and_redo_walk_the_stack() {
        let mut history = History::default();
        let first = project_named("first");
        history.push(Edit::RenameTrack, &first);
        let second = project_named("second");

        let restored = history.undo(&second).unwrap();
        assert_eq!(restored.name, "first");
        assert!(!history.can_undo());
        assert!(history.can_redo());

        let redone = history.redo(&restored).unwrap();
        assert_eq!(redone.name, "second");
        assert!(history.can_undo());
    }

    #[test]
    fn a_new_edit_ends_redo_and_keeps_what_was_undone_as_a_branch() {
        let mut history = History::default();
        history.push(Edit::AddClip, &project_named("a"));
        let _ = history.undo(&project_named("b"));
        assert!(history.can_redo());

        history.push(Edit::AddNote, &project_named("a"));
        assert!(!history.can_redo());
        let branches = history.branches();
        assert_eq!(
            branches,
            [BranchSummary {
                id: 0,
                steps: 1,
                last_edit: Edit::AddClip,
                agent: false
            }]
        );
        assert_eq!(history.branch_tip(0).unwrap().name, "b");
    }

    #[test]
    fn a_branch_keeps_its_newest_state_and_its_steps_oldest_first() {
        // s0 -rename-> s1 -move-> s2, undo both, redo one, then edit: the branch reaches s2.
        let mut history = History::default();
        history.push(Edit::RenameTrack, &project_named("s0"));
        history.push(Edit::MoveClip, &project_named("s1"));
        let s1 = history.undo(&project_named("s2")).unwrap();
        let s0 = history.undo(&s1).unwrap();
        let s1 = history.redo(&s0).unwrap();
        history.push(Edit::AddNote, &s1);
        let branch = &history.branches()[0];
        assert_eq!((branch.steps, branch.last_edit), (1, Edit::MoveClip));
        assert_eq!(history.branch_tip(branch.id).unwrap().name, "s2");

        let mut history = History::default();
        history.push(Edit::RenameTrack, &project_named("s0"));
        history.push(Edit::MoveClip, &project_named("s1"));
        let s1 = history.undo(&project_named("s2")).unwrap();
        let s0 = history.undo(&s1).unwrap();
        history.push(Edit::AddNote, &s0);
        let branch = &history.branches()[0];
        assert_eq!((branch.steps, branch.last_edit), (2, Edit::MoveClip));
        assert_eq!(history.branch_tip(branch.id).unwrap().name, "s2");
    }

    #[test]
    fn the_same_state_left_twice_is_one_branch_and_branches_are_bounded() {
        let mut history = History::default();
        history.push(Edit::AddClip, &project_named("base"));
        for _ in 0..2 {
            let base = history.undo(&project_named("take")).unwrap();
            history.push(Edit::AddNote, &base);
            let base = history.undo(&project_named("other")).unwrap();
            let _ = history.redo(&base);
            let base = history.undo(&project_named("other")).unwrap();
            history.push(Edit::AddClip, &base);
        }
        let tips: Vec<String> = history
            .branches()
            .iter()
            .map(|branch| history.branch_tip(branch.id).unwrap().name.clone())
            .collect();
        assert_eq!(tips.len(), 2, "{tips:?}");

        let mut history = History::default();
        for index in 0..BRANCH_LIMIT + 4 {
            history.push(Edit::AddNote, &project_named("base"));
            let base = history
                .undo(&project_named(&format!("take {index}")))
                .unwrap();
            history.push(Edit::AddNote, &base);
        }
        let branches = history.branches();
        assert_eq!(branches.len(), BRANCH_LIMIT);
        let newest = history.branch_tip(branches[0].id).unwrap();
        assert_eq!(newest.name, format!("take {}", BRANCH_LIMIT + 3));
    }

    #[test]
    fn a_withdrawn_edit_gives_back_its_redo_stack_and_not_a_branch() {
        let mut history = History::default();
        history.push(Edit::AddClip, &project_named("a"));
        let a = history.undo(&project_named("b")).unwrap();
        let mark = history.mark();
        history.push(Edit::AddNote, &a);
        assert_eq!(history.branches().len(), 1);
        history.rollback(mark);
        assert!(history.branches().is_empty());
        assert_eq!(history.redo(&a).unwrap().name, "b");
        history.clear();
        assert!(history.branches().is_empty());
    }

    #[test]
    fn the_stack_is_bounded() {
        let mut history = History::new(3);
        for index in 0..10 {
            let edit = if index == 9 {
                Edit::MoveNotes
            } else {
                Edit::MoveClip
            };
            history.push(edit, &project_named(&index.to_string()));
        }
        assert_eq!(history.past.len(), 3);
        // The oldest snapshots are dropped, so the remaining ones are the most recent.
        assert_eq!(history.undo_edit(), Some(Edit::MoveNotes));
        assert_eq!(history.undo(&project_named("x")).unwrap().name, "9");
    }

    #[test]
    fn undo_on_an_empty_history_is_a_no_op() {
        let mut history = History::default();
        assert!(history.undo(&project_named("x")).is_none());
        assert!(history.redo(&project_named("x")).is_none());
    }
}
