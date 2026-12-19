//! The vocabulary of a menu choice, and the one place every choice is carried out.
//!
//! [`MenuCommand`] and `AurisApp::run_menu_command` live in one file on purpose. They are an
//! enum and its exhaustive match, and the compiler is what keeps them in step: a variant added
//! here fails to build until the match answers it. Separating them would turn that compile error
//! into a menu item that quietly does nothing.

use auris_i18n::{Key, messages};
use auris_session::prelude::*;

use gpui::{Context, Pixels, Point};

use crate::app::{AurisApp, FadeEdge};
use crate::dock::{Dock, Panel, TimelineLane};
use crate::ui::inline_edit::InlinePlace;
use crate::ui::prompt::{Prompt, PromptTarget};

use super::timeline::progression_target;

impl MenuCommand {
    /// The rebindable command that does the same thing from the keyboard, so a menu row can show
    /// its keystroke beside it the way the menu bar does.
    pub(crate) fn binding(&self) -> Option<&'static str> {
        Some(match self {
            Self::DuplicateClip(_) => "clip.duplicate",
            Self::CutClips(_) => "clip.cut",
            Self::CopyClips(_) => "clip.copy",
            Self::PasteClips { .. } => "clip.paste",
            Self::DeleteClip(_) | Self::DeleteNotes => "edit.delete",
            Self::ToggleClipMute(_) => "clip.mute",
            Self::SplitClipAtPlayhead(_) => "clip.split",
            Self::JoinClips(_) => "clip.join",
            Self::ToggleClipLoop(_) => "clip.loop",
            Self::DuplicateNotes => "edit.duplicate",
            Self::CutNotes => "edit.cut",
            Self::CopyNotes => "edit.copy",
            Self::PasteNotes => "edit.paste",
            Self::SelectAllNotes => "edit.select_all",
            Self::DuplicateTrack(_) => "track.duplicate",
            Self::DeleteTrack(_) => "track.delete",
            Self::ToggleTrackMute(_) => "track.mute",
            Self::ToggleTrackSolo(_) => "track.solo",
            Self::ToggleLoop => "transport.loop",
            Self::TogglePunch => "transport.punch",
            Self::ToggleTimelineLane(lane) => match lane {
                TimelineLane::Structure => "view.structure_lane",
                TimelineLane::Keys => "view.key_lane",
                TimelineLane::Chords => "view.chord_lane",
                TimelineLane::Lyrics => "view.lyrics_lane",
            },
            _ => return None,
        })
    }
}

/// What choosing a menu item does.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuCommand {
    /// Applies the obvious fix of the linter problem with this id.
    LintFix(String),
    /// Hands the linter problem with this id to the agent.
    LintAskAgent(String),
    /// Opens the Problems tab on the linter problem with this id.
    LintShow(String),
    /// Adds this ignore rule to the project.
    LintIgnore(auris_session::lint::LintSuppression),
    /// Rename an exact project-local song conversation.
    WorkshopThreadRename(String),
    /// Archive or restore an exact project-local song conversation.
    WorkshopThreadArchive(String, bool),
    /// Ask before permanently deleting an exact song conversation.
    WorkshopThreadDelete(String),
    /// Opens a reference score draft, optionally from the selected MIDI clip.
    ComposerMelody(bool),
    /// Attaches a MIDI file to the current conversation.
    ComposerMidi,
    /// Opens the chord reference prompt for the current conversation.
    ComposerChords,
    /// Opens the sound map to attach an instrument choice.
    ComposerSound,
    /// Selects a model for the new-song draft.
    WorkshopModel(usize),
    /// Refreshes the new-song model catalogue.
    WorkshopRefreshModels,
    /// Copies the Markdown source of the message captured when its menu opened.
    CopyAgentMarkdown(String),
    /// A command scoped to the conversation identified when the menu opened.
    AgentConversation {
        /// Stable conversation identity.
        id: String,
        /// Rename, archive or delete.
        action: String,
    },
    /// Changes the piano roll's grid without changing the arrangement or document.
    PianoRollGrid(auris_session::PianoRollGrid),
    /// Selects relative or absolute positioning for note drags.
    RelativeNoteSnap(bool),
    /// Sets the note-roll video's frame size.
    VideoSize(auris_session::VideoSize),
    /// Enables or disables grid snapping for note ends.
    SnapNoteEnds(bool),
    /// Captures a track before asking to replace a saved user sound.
    OverwriteSound {
        /// Exact library entry shown when the menu opened.
        sound: std::sync::Arc<auris_session::SoundPreset>,
        /// Source selected when the menu opened; absent when overwrite is unavailable.
        track: Option<TrackId>,
    },
    /// Renames the exact saved user sound shown by the menu.
    RenameSound(std::sync::Arc<auris_session::SoundPreset>),
    /// Saves an independent named copy of an exact library entry.
    DuplicateSound(std::sync::Arc<auris_session::SoundPreset>),
    /// Asks to remove the exact saved user sound shown by the menu.
    DeleteSound(std::sync::Arc<auris_session::SoundPreset>),
    /// Asks to take an imported SoundFont out of the application library.
    RemoveSoundFont {
        /// The font, by its id in the open project.
        font: auris_session::prelude::SoundFontId,
        /// Its name as the library showed it.
        name: String,
    },
    /// Independent note expression, without rewriting the score.
    #[allow(dead_code)]
    SetExpressionSettings { clip: ClipId, settings: Expression },
    /// Updates right-hand clock, pitch coverage and stroke dynamics.
    #[allow(dead_code)]
    SetStrumSettings { clip: ClipId, settings: Strum },
    /// Updates one clip's non-destructive ghost-note settings.
    #[allow(dead_code)]
    SetGhostSettings { clip: ClipId, settings: GhostNotes },
    /// Recognize written chords on one track, or across all pitched tracks.
    AnalyzeChords(Option<TrackId>),
    /// Write the notes a hummed or sung audio clip holds onto a track of their own.
    HumToNotes(ClipId),
    /// Cancel an offline CPU analysis.
    CancelMusicAnalysis,
    /// Display the current draft with its alternatives.
    ViewMusicAnalysis,
    /// Explicitly accept supported chord intervals.
    ApplyMusicChords,
    /// Accept one alternative in the symbolic chord report.
    ApplyMusicCandidate {
        /// Report interval index.
        segment: usize,
        /// Alternative within that interval.
        candidate: usize,
    },
    /// Measure this instrument using rendered audio, without changing its notes.
    AnalyzeDrums(TrackId),
    /// Store the measured assignment for future generation, preserving every existing clip.
    UseDrumMapForGeneration(TrackId),
    /// Apply a measured map to future generation and tagged generated drum clips.
    ApplyDrumMap(TrackId),
    /// Cancel this track's queued or active drum probe.
    CancelDrumAnalysis(TrackId),
    /// Open the MIDI-note prompt for a new manual drum lane.
    NewDrumLane(TrackId),
    /// Apply the complete General MIDI percussion template.
    ApplyGeneralMidiDrumMap(TrackId),
    /// Apply one user-level saved map by picker position.
    ApplySavedDrumMap { track: TrackId, index: usize },
    /// Rename one manual drum lane.
    RenameDrumLane { track: TrackId, lane: u64 },
    /// Change a lane's MIDI key, optionally moving existing hits.
    SetDrumLaneNote {
        track: TrackId,
        lane: u64,
        move_existing_hits: bool,
    },
    /// Capture the next played or clicked MIDI note for a lane, or create one.
    LearnDrumLane { track: TrackId, lane: Option<u64> },
    /// Move a manual drum lane in presentation order.
    MoveDrumLane {
        track: TrackId,
        lane: u64,
        offset: i32,
    },
    /// Toggle one automatic-generation role on a lane.
    ToggleDrumLaneRole {
        track: TrackId,
        lane: u64,
        role: DrumRole,
    },
    /// Remove a manual drum lane without deleting its existing notes.
    RemoveDrumLane { track: TrackId, lane: u64 },
    /// Put one drum sampler pad in a choke group, or take it out of one.
    SetDrumPadChoke {
        track: TrackId,
        note: u8,
        choke: Option<u8>,
    },
    /// Choose a voice file for one explicit singer track.
    ChooseSingerVoice(TrackId),
    /// Open Find Voices for one explicit singer track.
    FindVoices(TrackId),
    /// Apply one installed voice to the explicit singer track.
    SingerVoice {
        /// The track to change.
        track: TrackId,
        /// The shelf row: the voice entry file, and the VOICEVOX style if the row names one.
        voice: auris_session::ShelfVoice,
    },
    /// Choose a named speaker or backend style for an explicit singer track.
    SingerSpeaker {
        /// The track to change.
        track: TrackId,
        /// The speaker or style's stable name.
        speaker: String,
    },
    /// Fetch current singing styles from this track's VOICEVOX Engine.
    RefreshVoicevoxSpeakers {
        /// The singer whose connection is queried.
        track: TrackId,
        /// Where the refreshed menu should remain anchored.
        at: Point<Pixels>,
    },
    /// Add and select a named style advertised by the connected VOICEVOX Engine.
    VoicevoxSpeaker {
        /// The singer to change.
        track: TrackId,
        /// The unchanged connection that supplied these choices.
        connection: std::sync::Arc<auris_session::VoicevoxConnection>,
        /// The selected query/decode pair and its human-readable name.
        choice: auris_session::VoicevoxSpeakerChoice,
    },
    /// Copy a track, its clips and its effects.
    DuplicateTrack(TrackId),
    /// Add a layer playing this track's notes on another instrument.
    AddLayer(TrackId),
    /// Give a layer notes of its own, written as it sounds.
    DetachLayer(TrackId),
    /// Put a layer's shape back to playing its source as written.
    ResetLayerShape(TrackId),
    /// Choose which voice of a chord a layer keeps.
    SetLayerVoice {
        /// The layer.
        track: TrackId,
        /// The voice it keeps.
        voice: LayerVoice,
    },
    /// Render the source and replace this track with audio in one undo step.
    ConvertTrackToAudio(TrackId),
    /// Rename a track.
    RenameTrack(TrackId),
    /// Delete a track.
    DeleteTrack(TrackId),
    /// Silence or unsilence a track.
    ToggleTrackMute(TrackId),
    /// Solo or unsolo a track.
    ToggleTrackSolo(TrackId),
    /// Tint a track with a palette entry.
    SetTrackColor(TrackId, Color),
    /// Tint a track in its sound's timbre-cluster colour, scanning the library first if need be.
    ColorTrackByTimbre(TrackId),
    /// Open the clip content and spectrogram choices for a track.
    ShowAudioDisplayPicker {
        /// The track whose clips are drawn.
        track: TrackId,
        /// Where the display choices should open.
        at: Point<Pixels>,
    },
    /// Change how a track is drawn without changing its audio or document.
    SetTrackSpectrogram {
        /// The track to display.
        track: TrackId,
        /// Whether to draw its frequency content instead of its waveform.
        enabled: bool,
    },
    /// Show or hide the whole project's rendered spectrogram.
    SetProjectSpectrogram(bool),
    /// Show or hide one of the annotation strips over the arrangement.
    ToggleTimelineLane(TimelineLane),
    /// Drop every recipe on a track, so nothing on it is written again.
    FreezeTrack(TrackId),
    /// Show a track's automation lane on a parameter, or hide it when it is already showing that
    /// one.
    ///
    /// One lane per track rather than a stack of them: choosing a second parameter swaps what the
    /// row draws. That is the whole difference between this and Logic, and it is the difference
    /// between a row and a panel — the room a stack needs is room the arrangement does not have
    /// until a track can be folded.
    ShowAutomation(TrackId, ParamTarget),
    /// Take a parameter's lane away, giving it back its stored value.
    ClearAutomation(ParamTarget),
    /// Open the sheet that edits one note's lyric.
    EditLyric {
        /// The clip the note is in.
        clip: ClipId,
        /// The note's index.
        index: usize,
    },
    /// Open the sheet that corrects one note's phonemes.
    EditPhonemes {
        /// The clip the note is in.
        clip: ClipId,
        /// The note's index.
        index: usize,
    },
    /// Take every hand-placed phoneme pin off one note.
    ResetPhonemeTiming {
        /// The clip the note is in.
        clip: ClipId,
        /// The note's index.
        index: usize,
    },
    /// Sets which pitch classes a glissando strikes.
    GlissandoSteps {
        /// The clip the line is on.
        clip: ClipId,
        /// The line.
        id: GlissandoId,
        /// The set it strikes from now on.
        steps: PitchClasses,
    },
    /// Sets how long each key of a glissando is held.
    GlissandoLegato {
        /// The clip the line is on.
        clip: ClipId,
        /// The line.
        id: GlissandoId,
        /// As a multiple of the time to the next key.
        legato: f32,
    },
    /// Sets how hard a glissando's first and last keys are struck.
    GlissandoVelocity {
        /// The clip the line is on.
        clip: ClipId,
        /// The line.
        id: GlissandoId,
        /// The first key's velocity.
        from: f32,
        /// The last key's velocity.
        to: f32,
    },
    /// Writes a glissando into its clip as notes.
    BakeGlissando {
        /// The clip the line is on.
        clip: ClipId,
        /// The line.
        id: GlissandoId,
    },
    /// Takes a glissando off its clip.
    RemoveGlissando {
        /// The clip the line is on.
        clip: ClipId,
        /// The line.
        id: GlissandoId,
    },
    /// Put a default scoop on one note, or take the one it wears off.
    SetScoop {
        /// The clip the note is in.
        clip: ClipId,
        /// The note's index.
        index: usize,
        /// `true` puts the ornament on; `false` takes it off. The menu row that emits this
        /// reads the note, so its label and this flag always agree.
        on: bool,
    },
    /// Put a default fall on one note, or take the one it wears off.
    SetFall {
        /// The clip the note is in.
        clip: ClipId,
        /// The note's index.
        index: usize,
        /// `true` puts the ornament on; `false` takes it off.
        on: bool,
    },
    /// Put a default vibrato on one note, or take the one it wears off.
    SetVibrato {
        /// The clip the note is in.
        clip: ClipId,
        /// The note's index.
        index: usize,
        /// `true` puts the ornament on; `false` takes it off.
        on: bool,
    },
    /// Take every pitch ornament off one note.
    ResetOrnaments {
        /// The clip the note is in.
        clip: ClipId,
        /// The note's index.
        index: usize,
    },
    /// Open the sheet that lays a phrase across the selected notes.
    WriteLyrics {
        /// The clip whose selection takes the phrase.
        clip: ClipId,
    },
    /// Append an instrument track.
    NewInstrumentTrack,
    /// Append a drum track.
    NewDrumTrack,
    /// Append a singer track.
    NewSingerTrack,
    /// Append an audio track.
    NewAudioTrack,
    /// Append a bus.
    NewBusTrack,
    /// Straighten a clip out, taking one of its curves off entirely.
    ClearCurve {
        /// Whose curve.
        clip: ClipId,
        /// Which one.
        which: ClipCurve,
    },
    /// Stretch an audio clip to follow the piece's tempo, or stop.
    FollowTempo {
        /// Which clip.
        clip: ClipId,
        /// Whether it should be following afterwards.
        follows: bool,
    },
    /// Ask what tempo an audio clip's material was recorded at.
    ClipSourceTempo(ClipId),
    /// Show or hide one of the piano roll's curve strips.
    ShowCurveLane {
        /// Which strip.
        which: ClipCurve,
        /// Whether it should be showing afterwards.
        shown: bool,
    },
    /// Show or hide the piano roll's event list.
    ShowEventList(bool),
    /// Open the list of places a track's output could go.
    ShowOutputPicker {
        /// Track being routed.
        track: TrackId,
        /// Where the list is dropped.
        at: Point<Pixels>,
    },
    /// Add or remove one destination while retaining the other output branches.
    ToggleTrackOutput(TrackId, Destination),
    /// Disconnect selected graph edges in one undoable document edit.
    DeleteMixerConnections(Vec<auris_session::mixer_graph::MixerEdge>),
    /// Add a track from the mixer graph's canvas, its strip placed where the menu opened.
    NewMixerTrack {
        /// Which kind of track.
        kind: crate::ui::mixer_graph::NewMixerTrack,
        /// The window position the canvas was right-clicked at.
        at: Point<Pixels>,
    },
    /// Lay the mixer graph out again from its routing.
    ArrangeMixerGraph,
    /// Remove one of a track's outputs.
    RemoveOutput {
        /// Track the output leaves.
        track: TrackId,
        /// Where it lands.
        to: Destination,
        /// Where it is taken.
        tap: Tap,
    },
    /// Move one of a track's outputs before or after the fader.
    ToggleOutputPreFader {
        /// Track the output leaves.
        track: TrackId,
        /// Where it lands.
        to: Destination,
        /// Where it is taken now.
        tap: Tap,
    },

    /// Copy a clip, immediately after the original.
    DuplicateClip(ClipId),
    /// Put a clip — or the whole selection it belongs to — on the clipboard, and remove it.
    CutClips(ClipId),
    /// Put a clip, or the selection it belongs to, on the clipboard.
    CopyClips(ClipId),
    /// Lay the clipboard's clips onto a track, starting at a position.
    PasteClips {
        /// Where the topmost copied clip lands.
        track: TrackId,
        /// Where it starts.
        at: Ticks,
    },
    /// Rename a clip.
    RenameClip(ClipId),
    /// Delete a clip.
    DeleteClip(ClipId),
    /// Silence or unsilence a clip.
    ToggleClipMute(ClipId),
    /// Divide a clip at the playhead.
    SplitClipAtPlayhead(ClipId),
    /// Join the selection a clip belongs to into one clip, or a lone clip with its neighbour.
    JoinClips(ClipId),
    /// Set the cycle region to a clip's extent.
    LoopOverClip(ClipId),
    /// Repeat a clip out to the next one on its lane, or stop it repeating.
    ToggleClipLoop(ClipId),
    /// Play the next of the takes stacked on a clip's bars, muting the others.
    NextTake(ClipId),
    /// Open a clip in the piano roll.
    EditClip(ClipId),
    /// Create an empty clip on a track.
    NewClip {
        /// Track to create it on.
        track: TrackId,
        /// Where it starts.
        start: Ticks,
    },

    /// Copy the selected notes.
    DuplicateNotes,
    /// Put the selected notes on the clipboard and take them out of the clip.
    CutNotes,
    /// Put the selected notes on the clipboard.
    CopyNotes,
    /// Lay the clipboard's notes into the clip being edited, at the playhead.
    PasteNotes,
    /// Delete the selected notes.
    DeleteNotes,
    /// Shift the selected notes in pitch.
    TransposeNotes(i32),
    /// Sets how hard the selected notes are struck, as a dynamic marking's MIDI velocity.
    SetNoteVelocity(u8),
    /// Snap the selected notes onto the editing grid.
    QuantizeNotes(Quantize),
    /// Select every note in the clip being edited.
    SelectAllNotes,
    /// Add one note.
    NewNote {
        /// Pitch to add it at.
        pitch: u8,
        /// Where it starts, relative to the clip.
        start: Ticks,
    },

    /// Opens Auris's parameter editor for this exact plugin slot.
    PluginParameters(crate::ui::plugin_window::PluginSubject),
    /// Closes this plugin's primary editor without toggling its audio.
    ClosePluginEditor(crate::ui::plugin_window::PluginSubject),
    /// Bypass or re-enable an effect.
    ToggleEffect {
        /// Track owning the chain, or `None` for the master bus.
        track: Option<TrackId>,
        /// Slot to bypass.
        slot: EffectSlotId,
    },
    /// Move an effect along its chain.
    MoveEffect {
        /// Track owning the chain, or `None` for the master bus.
        track: Option<TrackId>,
        /// Slot to move.
        slot: EffectSlotId,
        /// How far, in positions.
        delta: isize,
    },
    /// Remove an effect.
    RemoveEffect(EffectSlotId),
    /// Show the plugin browser, aimed at a chain.
    /// Open the list of effects, aimed at one particular strip.
    ShowEffectPicker {
        /// Strip to add to, or `None` for the master bus.
        track: Option<TrackId>,
        /// Where to put the menu.
        at: Point<Pixels>,
    },
    /// Append a performance processor to a MIDI clip's chain.
    AddPerformanceSlot {
        /// Clip receiving the slot.
        clip: ClipId,
        /// Which built-in processor to insert.
        kind: PerformanceKind,
    },
    /// Bypass or re-enable a performance slot.
    TogglePerformanceSlot {
        /// Clip owning the chain.
        clip: ClipId,
        /// Slot to toggle.
        slot: PerformanceSlotId,
    },
    /// Move a performance slot up or down its clip's chain.
    MovePerformanceSlot {
        /// Clip owning the chain.
        clip: ClipId,
        /// Slot to move.
        slot: PerformanceSlotId,
        /// How far, in positions.
        delta: isize,
    },
    /// Remove a performance slot from its clip.
    RemovePerformanceSlot {
        /// Clip owning the chain.
        clip: ClipId,
        /// Slot to remove.
        slot: PerformanceSlotId,
    },
    /// Open the picker of performance processors for a MIDI clip.
    ShowPerformancePicker {
        /// Clip to add to.
        clip: ClipId,
        /// Where to put the menu.
        at: Point<Pixels>,
    },
    /// Write one parameter of a performance slot (used by choice menus).
    SetPerformanceParam {
        /// Clip owning the chain.
        clip: ClipId,
        /// Target slot.
        slot: PerformanceSlotId,
        /// Parameter index.
        param: ParamId,
        /// New real value.
        value: f32,
    },
    /// Open the list of tracks an effect could be keyed from.
    ShowSidechainPicker {
        /// Strip the effect sits in, or `None` for the master bus.
        track: Option<TrackId>,
        /// Which slot in it.
        slot: EffectSlotId,
        /// Where to put the menu.
        at: Point<Pixels>,
    },
    /// Open the list of shapes one of a clip's fades could take.
    ShowFadeShapePicker {
        /// The clip whose fade it is.
        clip: ClipId,
        /// Which of its two edges.
        edge: FadeEdge,
        /// Where to put the menu.
        at: Point<Pixels>,
    },
    /// Set the shape of one of a clip's fades.
    SetFadeCurve {
        /// The clip whose fade it is.
        clip: ClipId,
        /// Which of its two edges.
        edge: FadeEdge,
        /// The shape to give it.
        curve: FadeCurve,
    },
    /// Open the list of device inputs a track could be recorded from.
    ShowInputPicker {
        /// The track to arm.
        track: TrackId,
        /// Where to put the menu.
        at: Point<Pixels>,
    },
    /// Turn following the microphone into note takes on or off.
    ToggleVoiceInput,
    /// Set how many bars are counted in front of a take, or none.
    SetCountIn {
        /// Bars to count, or zero for no count-in.
        bars: u32,
    },
    /// Arm a track on particular input channels, or disarm it.
    SetTrackInput {
        /// The track.
        track: TrackId,
        /// The channels to read, or `None` to disarm it.
        input: Option<InputChannels>,
    },
    /// Put one recording of a sampler's map in a velocity layer.
    SetSampleVelocity {
        /// The sampler's track.
        track: TrackId,
        /// Which zone of its map.
        zone: usize,
        /// Softest velocity answered, 0..1.
        low: f32,
        /// Hardest velocity answered, 0..1.
        high: f32,
    },
    /// Point one effect at a track to key from, or stop it listening to one.
    SetEffectSidechain {
        /// Strip the effect sits in, or `None` for the master bus.
        track: Option<TrackId>,
        /// Which slot in it.
        slot: EffectSlotId,
        /// The track to key from, or `None` for nothing.
        source: Option<TrackId>,
    },
    /// Add one effect to one strip.
    AddEffect {
        /// Strip to add to, or `None` for the master bus.
        track: Option<TrackId>,
        /// Registry id of the effect.
        effect_id: String,
    },

    /// Move the cycle region's start.
    SetLoopStart(Ticks),
    /// Move the cycle region's end.
    SetLoopEnd(Ticks),
    /// Turn cycling on or off.
    ToggleLoop,
    /// Remove the cycle region.
    ClearLoop,
    /// Move the punch-in to this position.
    SetPunchStart(Ticks),
    /// Move the punch-out to this position.
    SetPunchEnd(Ticks),
    /// Turn punch recording on or off.
    TogglePunch,
    /// Set the punch region to whatever the cycle is set to.
    PunchFromCycle,
    /// Forget the punch region.
    ClearPunch,

    /// Open the list of named progressions, aimed at a position.
    ShowProgressionPicker {
        /// Where the first bar of the chosen progression goes.
        at: Ticks,
        /// Where to put the menu.
        anchor: Point<Pixels>,
    },
    /// Write a catalogue progression onto the timeline.
    StampProgression {
        /// Catalogue name, such as `axis` or `marusa`.
        name: &'static str,
        /// Where the first bar of it goes.
        at: Ticks,
    },
    /// Open the list of tunings.
    ShowTuningMenu {
        /// Where to put the menu.
        anchor: Point<Pixels>,
    },
    /// Make a preset the document's tuning.
    SetTuningPreset(TuningPreset),
    /// Type the frequency the tuning is pinned to.
    PromptTuningReference,
    /// Read a Scala scale file into the document's tuning.
    ImportScala,
    /// Place the document's tuning on the keyboard as a Scala keyboard map says.
    ImportKeyboardMap,
    /// Type the key that takes effect at a position.
    SetKeyAt(Ticks),
    /// Remove the key change at a position.
    RemoveKeyAt(Ticks),
    /// Type the tempo that runs from a position.
    SetTempoAt(Ticks),
    /// Remove the tempo change in force at a position.
    RemoveTempoAt(Ticks),
    /// Make the tempo change in force at a position glide to the next one, or hold.
    ToggleTempoRampAt(Ticks),
    /// Turn the meter of the stretch a position falls in.
    SetSignature(Ticks, TimeSignature),
    /// Type a meter the list does not offer, for the stretch a position falls in.
    TypeSignature,
    /// Write a signature change at the bar a position falls in.
    SetSignatureAt(Ticks),
    /// Remove the signature change in force at a position.
    RemoveSignatureAt(Ticks),
    /// Type an audio clip's own gain.
    ClipGain(ClipId),
    /// Remove an audio clip's fades.
    ClearFades(ClipId),
    /// Crossfade an audio clip with the clip it overlaps.
    Crossfade(ClipId),
    /// Type the chord that sounds from a position.
    SetChordAt(Ticks),
    /// Remove the chord change at a position.
    RemoveChordAt(Ticks),
    /// Name the song section in force at a position.
    SetSectionAt(Ticks),
    /// Remove the section change in force at a position.
    RemoveSectionAt(Ticks),
    /// Leave the song unnamed from a position onwards — how a structure ends.
    EndSectionsAt(Ticks),
    /// Type the song-wide lyric line in force at a position, or start one there.
    SetLyricLineAt(Ticks),
    /// Remove the lyric line in force at a position.
    RemoveLyricLineAt(Ticks),
    /// Type a new comment pinned at a position (and row, inside a clip).
    AddCommentAt {
        /// What will hold it.
        host: CommentHost,
        /// Song time on a track, clip time inside a clip.
        at: Ticks,
        /// The piano-roll row, inside a clip.
        pitch: Option<u8>,
    },
    /// Retype a comment.
    EditComment {
        /// What holds it.
        host: CommentHost,
        /// Which comment.
        id: CommentId,
    },
    /// Take a comment off.
    RemoveComment {
        /// What holds it.
        host: CommentHost,
        /// Which comment.
        id: CommentId,
    },
    /// Stop showing words from a position: the silence after a line.
    EndLyricLineAt(Ticks),
    /// Rewrite the song-wide lyrics from what the singer tracks sing.
    LyricsFromVocals,
    /// Empty the chords over a range.
    ClearHarmony {
        /// Where the cleared stretch begins.
        from: Ticks,
        /// Where it ends, and the music resumes.
        to: Ticks,
    },

    /// Open the list of presets, aimed at a place on a track.
    ShowPresetPicker {
        /// Track the clip would go on.
        track: TrackId,
        /// Where it would start.
        start: Ticks,
        /// Where to put the menu.
        anchor: Point<Pixels>,
    },
    /// Write a clip from the harmony under it.
    GenerateClip {
        /// Track to write it on.
        track: TrackId,
        /// Where it starts.
        start: Ticks,
        /// What the clip should be.
        preset: ClipPreset,
    },
    /// Read a melody's harmony and write a band behind it.
    AccompanyClip(ClipId),
    /// Write a generated clip's notes again, from the harmony as it now stands.
    RegenerateClip(ClipId),
    /// Write another take of a generated clip.
    RerollClip(ClipId),
    /// Open the independent drum writers of one shared kit clip.
    DrumVoicesMenu {
        /// The kit clip.
        clip: ClipId,
        /// Where to open the next menu.
        anchor: Point<Pixels>,
    },
    /// Rewrite one drum writer, retaining the other voices' notes.
    RegenerateDrumVoice {
        /// The shared clip.
        clip: ClipId,
        /// The stable writer name.
        voice: String,
    },
    /// Draw another take of one drum writer.
    RerollDrumVoice {
        /// The shared clip.
        clip: ClipId,
        /// The stable writer name.
        voice: String,
    },
    /// Keep a generated clip's notes and forget how they got there.
    FreezeClip(ClipId),
    /// Make a generated clip a different kind of part.
    SetClipPreset {
        /// Clip to rewrite.
        clip: ClipId,
        /// What it should be instead.
        preset: ClipPreset,
    },
    /// Give a generated drum clip a different groove.
    SetClipGroove {
        /// Clip to rewrite.
        clip: ClipId,
        /// Catalogue name, such as `basic-rock` or `shuffle`.
        groove: &'static str,
    },
    /// Divide a generated clip's beats a different way.
    SetClipSubdivision {
        /// Clip to rewrite.
        clip: ClipId,
        /// How finely the beat should divide.
        subdivision: Subdivision,
    },
    /// Point a clip's swing transform at a different grid.
    #[allow(dead_code)]
    SetPerformSwingGrid {
        /// Clip whose performance is being shaped.
        clip: ClipId,
        /// The grid whose offbeats the swing delays.
        subdivision: Subdivision,
    },
    /// Replace a clip's performance with a preset's stages.
    ApplyPerformPreset {
        /// Clip whose performance is being shaped.
        clip: ClipId,
        /// The preset's name, built in or kept.
        name: String,
    },
    /// Open one instrument family's presets.
    ShowPerformPresetFamily {
        /// Clip whose performance is being shaped.
        clip: ClipId,
        /// The family to list.
        family: PresetFamily,
        /// Where the menu stays anchored.
        at: Point<Pixels>,
    },
    /// Ask which family to keep the clip's performance under.
    ShowPerformPresetSave {
        /// Clip whose performance is kept.
        clip: ClipId,
        /// Where the menu stays anchored.
        at: Point<Pixels>,
    },
    /// Name a preset kept from the clip's performance.
    SavePerformPreset {
        /// Clip whose performance is kept.
        clip: ClipId,
        /// The family it is filed under.
        family: PresetFamily,
    },
    /// List the kept presets for deletion.
    ShowPerformPresetDelete {
        /// Where the menu stays anchored.
        at: Point<Pixels>,
    },
    /// Delete a kept preset.
    DeletePerformPreset(String),
    /// Add a playing technique to a clip's performance.
    #[allow(dead_code)]
    AddPerformTechnique {
        /// Clip whose performance is being shaped.
        clip: ClipId,
        /// The technique to add.
        technique: crate::ui::techniques::Technique,
    },
    /// Set the pitch order of a chord stroke.
    #[allow(dead_code)]
    SetPerformStrokeDirection {
        /// Clip whose performance is being shaped.
        clip: ClipId,
        /// Order in which its chord pitches sound.
        direction: StrokeDirection,
    },

    /// Move a panel to one of the window's edges.
    DockPanel {
        /// Panel to move.
        panel: Panel,
        /// Where it should live.
        dock: Dock,
    },
    /// Show or hide a panel.
    TogglePanel(Panel),

    /// Put a discrete plugin parameter on one of its named positions.
    ///
    /// The value rather than the index: a choice parameter stores its position as the number the
    /// plugin reads, and the menu is built where the descriptor is in hand.
    SetParamChoice {
        /// Which parameter of which plugin.
        target: ParamTarget,
        /// The position to take.
        value: f32,
    },

    /// Put a parameter back on whatever its descriptor calls the default.
    ///
    /// The same thing double-clicking the control does. It is in the menu as well because the
    /// menu is now where a parameter is asked about at all, and a list that offers to automate a
    /// fader and not to straighten it is a list with a hole in it.
    ResetParam(ParamTarget),

    /// Ask for a parameter's value as a number.
    SetParamValue(ParamTarget),

    /// Open a project from the recent list.
    OpenRecent(std::path::PathBuf),
    /// Empty the recent list.
    ForgetRecent,

    /// Change how an existing lane gets from one point to the next.
    ///
    /// A new lane is given the shape its parameter implies — a chooser holds, a fader runs
    /// straight — but the implication is not always right. A volume that should drop on the bar
    /// line rather than slide into it wants Step, and a cutoff written as a sequence of settings
    /// wants it too. Only offered on a lane that exists, because the shape is the lane's and
    /// there is nothing to shape before the first point.
    SetAutomationCurve {
        /// Which lane.
        target: ParamTarget,
        /// The shape to give it.
        curve: AutomationCurve,
    },
}

impl AurisApp {
    /// Splits the addressed selection as one edit and selects all right-hand arrivals.
    fn split_clips_for_command(&mut self, clip: ClipId, at: Ticks) {
        let chosen = self.clips_for_command(clip);
        self.session.begin_transaction(Edit::SplitClip);
        let mut rights = std::collections::BTreeSet::new();
        let mut failure = None;
        for chosen_clip in chosen {
            match self.session.split_clip(chosen_clip, at) {
                Ok(right) => {
                    rights.insert(right);
                }
                Err(error) => failure = Some(error),
            }
        }
        self.session.end_transaction();
        if !rights.is_empty() {
            self.select_clips(rights, None);
            self.selected_notes.clear();
            self.set_status(self.t(Key::SplitClipStatus));
        } else if let Some(error) = failure {
            self.set_failed_status(self.failure(Key::MenuSplitAtPlayhead, &error));
        }
    }

    /// Carries out a menu choice.
    pub(crate) fn run_menu_command(&mut self, command: MenuCommand, cx: &mut Context<Self>) {
        if !self.editable_score()
            && matches!(
                command,
                MenuCommand::DuplicateNotes
                    | MenuCommand::CutNotes
                    | MenuCommand::CopyNotes
                    | MenuCommand::PasteNotes
                    | MenuCommand::DeleteNotes
                    | MenuCommand::TransposeNotes(_)
                    | MenuCommand::SetNoteVelocity(_)
                    | MenuCommand::QuantizeNotes(_)
                    | MenuCommand::SelectAllNotes
                    | MenuCommand::NewNote { .. }
                    | MenuCommand::EditLyric { .. }
                    | MenuCommand::EditPhonemes { .. }
                    | MenuCommand::ResetPhonemeTiming { .. }
                    | MenuCommand::SetScoop { .. }
                    | MenuCommand::GlissandoSteps { .. }
                    | MenuCommand::GlissandoLegato { .. }
                    | MenuCommand::GlissandoVelocity { .. }
                    | MenuCommand::BakeGlissando { .. }
                    | MenuCommand::RemoveGlissando { .. }
                    | MenuCommand::SetFall { .. }
                    | MenuCommand::SetVibrato { .. }
                    | MenuCommand::ResetOrnaments { .. }
                    | MenuCommand::WriteLyrics { .. }
                    | MenuCommand::ClearCurve { .. }
            )
        {
            self.set_status(self.t(Key::ScorePerformedHint));
            cx.notify();
            return;
        }
        match command {
            MenuCommand::LintFix(id) => self.apply_lint(&id, cx),
            MenuCommand::LintAskAgent(id) => self.ask_agent_about_lint(&id, cx),
            MenuCommand::LintIgnore(suppression) => self.lint_ignore(suppression, cx),
            MenuCommand::LintShow(id) => {
                self.lint.tab = crate::ui::lint::LogTab::Problems;
                self.show_panel(crate::dock::Panel::Log);
                self.reveal_lint(&id);
                cx.notify();
            }
            MenuCommand::CopyAgentMarkdown(text) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            }
            MenuCommand::AgentConversation { id, action } => {
                self.conversation_menu_command(id, &action, cx)
            }
            MenuCommand::PianoRollGrid(grid) => {
                self.settings.piano_roll_grid = grid;
                self.remember_note_snap();
            }
            MenuCommand::RelativeNoteSnap(relative) => {
                self.settings.relative_note_snap = relative;
                self.remember_note_snap();
            }
            MenuCommand::SnapNoteEnds(enabled) => self.apply_snap_note_lengths(enabled),
            MenuCommand::VideoSize(size) => self.edit_video_style(|style| style.size = size),
            MenuCommand::SetExpressionSettings { clip, settings } => {
                if let Ok(stack) = self.session.clip_transforms(clip) {
                    let next = crate::ui::expression::with_expression_settings(&stack, settings);
                    self.session
                        .begin_transaction(auris_session::Edit::SetClipTransforms(clip));
                    let _ = self.session.set_clip_transforms(clip, next);
                    self.session.end_transaction();
                }
            }
            MenuCommand::SetStrumSettings { clip, settings } => {
                if let Ok(stack) = self.session.clip_transforms(clip) {
                    let next = crate::ui::strum::with_strum_settings(&stack, settings);
                    self.session
                        .begin_transaction(auris_session::Edit::SetClipTransforms(clip));
                    let _ = self.session.set_clip_transforms(clip, next);
                    self.session.end_transaction();
                }
            }
            MenuCommand::SetGhostSettings { clip, settings } => {
                if let Ok(stack) = self.session.clip_transforms(clip) {
                    let next = crate::ui::performance::with_ghost_settings(&stack, settings);
                    self.session
                        .begin_transaction(auris_session::Edit::SetClipTransforms(clip));
                    let _ = self.session.set_clip_transforms(clip, next);
                    self.session.end_transaction();
                }
            }
            MenuCommand::AnalyzeChords(track) => self.begin_chord_analysis(track, cx),
            MenuCommand::HumToNotes(clip) => self.begin_hum_transcription(clip, cx),
            MenuCommand::CancelMusicAnalysis => {
                self.music_analysis.cancel_requested();
                self.set_status(self.t(Key::AnalysisCancelled));
            }
            MenuCommand::ViewMusicAnalysis => self.view_music_analysis(),
            MenuCommand::ApplyMusicChords => self.accept_music_analysis(None),
            MenuCommand::ApplyMusicCandidate { segment, candidate } => {
                self.accept_music_analysis(Some((segment, candidate)))
            }
            MenuCommand::AnalyzeDrums(track) => self.begin_drum_analysis(track, cx),
            MenuCommand::ApplyDrumMap(track) => self.apply_measured_drums(track, true),
            MenuCommand::UseDrumMapForGeneration(track) => self.apply_measured_drums(track, false),
            MenuCommand::CancelDrumAnalysis(track) => self.cancel_drum_analysis(track),
            MenuCommand::NewDrumLane(track) => self.prompt_for_new_drum_lane(track),
            MenuCommand::ApplyGeneralMidiDrumMap(track) => {
                self.apply_drum_map_template(track, DrumMap::general_midi())
            }
            MenuCommand::ApplySavedDrumMap { track, index } => {
                self.apply_saved_drum_map(track, index)
            }
            MenuCommand::RenameDrumLane { track, lane } => {
                self.prompt_to_rename_drum_lane(track, lane)
            }
            MenuCommand::SetDrumLaneNote {
                track,
                lane,
                move_existing_hits,
            } => self.prompt_for_drum_lane_note(track, lane, move_existing_hits),
            MenuCommand::LearnDrumLane { track, lane } => self.begin_drum_learn(track, lane),
            MenuCommand::MoveDrumLane {
                track,
                lane,
                offset,
            } => self.move_drum_lane(track, lane, offset),
            MenuCommand::ToggleDrumLaneRole { track, lane, role } => {
                self.toggle_drum_lane_role(track, lane, role)
            }
            MenuCommand::RemoveDrumLane { track, lane } => self.remove_drum_lane(track, lane),
            MenuCommand::SetDrumPadChoke { track, note, choke } => self.edit_drum_pad(
                track,
                note,
                auris_session::DrumPadEdit {
                    choke: Some(choke),
                    ..Default::default()
                },
            ),
            MenuCommand::ChooseSingerVoice(track) => {
                self.select_track(track);
                self.choose_singer_voice(cx);
            }
            MenuCommand::FindVoices(track) => {
                self.select_track(track);
                self.open_voice_map(cx);
            }
            MenuCommand::SingerVoice { track, voice } => {
                self.select_track(track);
                self.choose_shelf_voice(track, voice, cx);
            }
            MenuCommand::SingerSpeaker { track, speaker } => {
                self.set_singer_speaker_for(track, speaker)
            }
            MenuCommand::RefreshVoicevoxSpeakers { track, at } => {
                self.open_singer_speaker_menu(track, at, cx);
            }
            MenuCommand::VoicevoxSpeaker {
                track,
                connection,
                choice,
            } => {
                self.choose_voicevox_speaker(track, connection, choice, cx);
            }
            MenuCommand::DuplicateTrack(track) => match self.session.duplicate_track(track) {
                Ok(copy) => {
                    self.select_track(copy);
                    self.set_status(self.t(Key::DuplicatedTrack));
                }
                Err(error) => self.set_failed_status(self.failure(Key::MenuDuplicate, &error)),
            },
            MenuCommand::AddLayer(track) => self.add_layer_on(track),
            MenuCommand::DetachLayer(track) => match self.session.detach_layer(track) {
                Ok(()) => self.set_status(self.t(Key::DetachedLayer)),
                Err(error) => self.set_failed_status(self.failure(Key::MenuDetachLayer, &error)),
            },
            MenuCommand::ResetLayerShape(track) => {
                if let Err(error) = self.session.set_layer_shape(track, LayerShape::default()) {
                    self.set_failed_status(self.failure(Key::LayerReset, &error));
                }
            }
            MenuCommand::SetLayerVoice { track, voice } => self.set_layer_voice(track, voice),
            MenuCommand::RenameTrack(track) => self.prompt_to_rename_track(track),
            MenuCommand::OverwriteSound { sound, track } => {
                if let Some(track) = track {
                    let Some(source) = self.project().track(track).map(|track| track.name.clone())
                    else {
                        return;
                    };
                    match self.session.capture_sound(track, &sound.name) {
                        Ok(replacement) => {
                            self.open_prompt(Prompt::ask(
                                messages::overwrite_sound_title(self.language(), &sound.name),
                                crate::ui::prompt::Question::OverwriteSound {
                                    expected: sound,
                                    replacement: std::sync::Arc::new(replacement),
                                    source,
                                },
                            ));
                        }
                        Err(error) => {
                            self.set_failed_status(self.failure(Key::OverwriteSound, &error))
                        }
                    }
                }
            }
            MenuCommand::RenameSound(sound) => {
                self.open_prompt(Prompt::rename_sound(
                    messages::rename_sound_title(self.language(), &sound.name),
                    sound,
                ));
            }
            MenuCommand::DuplicateSound(sound) => {
                let base = messages::sound_copy_name(self.language(), &sound.name);
                let mut name = base.clone();
                let mut suffix = 2;
                while self.sounds.entries().iter().any(|entry| entry.name == name) {
                    name = format!("{base} ({suffix})");
                    suffix += 1;
                }
                self.open_prompt(Prompt::duplicate_sound(
                    messages::duplicate_sound_title(self.language(), &sound.name),
                    sound,
                    name,
                ));
            }
            MenuCommand::DeleteSound(sound) => {
                self.open_prompt(Prompt::ask(
                    messages::delete_sound_title(self.language(), &sound.name),
                    crate::ui::prompt::Question::DeleteSound(sound),
                ));
            }
            MenuCommand::RemoveSoundFont { font, name } => {
                // Counted when asked, so the sheet names what this project will keep.
                let users = self.session.soundfont_users(font).len();
                self.open_prompt(Prompt::ask(
                    messages::remove_soundfont_title(self.language(), &name),
                    crate::ui::prompt::Question::RemoveSoundFont { font, name, users },
                ));
            }
            MenuCommand::ConvertTrackToAudio(track) => self.convert_track_to_audio(track, cx),
            MenuCommand::DeleteTrack(track) => {
                self.select_track(track);
                self.delete_selected_track();
            }
            MenuCommand::ToggleTrackMute(track) => self.toggle_mute(track),
            MenuCommand::ToggleTrackSolo(track) => self.toggle_solo(track),
            MenuCommand::SetTrackColor(track, color) => {
                let _ = self.session.set_track_color(track, color);
            }
            MenuCommand::ColorTrackByTimbre(track) => self.color_tracks_by_timbre(Some(track), cx),
            MenuCommand::ShowAudioDisplayPicker { track, at } => {
                let menu = self.audio_display_menu(at, track);
                self.open_menu(menu);
            }
            MenuCommand::SetTrackSpectrogram { track, enabled } => {
                self.set_track_spectrogram(track, enabled, cx);
            }
            MenuCommand::SetProjectSpectrogram(enabled) => {
                self.set_project_spectrogram(enabled, cx);
            }
            MenuCommand::ToggleTimelineLane(lane) => self.toggle_timeline_lane(lane, cx),
            MenuCommand::FreezeTrack(track) => self.freeze_track(track),
            MenuCommand::ShowAutomation(track, target) => self.show_automation(track, target),
            MenuCommand::ClearAutomation(target) => {
                self.session.clear_automation(target);
            }
            MenuCommand::EditLyric { clip, index } => self.open_lyric_prompt(clip, index),
            MenuCommand::EditPhonemes { clip, index } => self.open_phonemes_prompt(clip, index),
            MenuCommand::ResetPhonemeTiming { clip, index } => {
                if self.clip_accepts_phonemes(clip) {
                    let _ = self.session.clear_phoneme_timing(clip, index);
                } else {
                    self.set_failed_status(self.t(Key::VoicevoxPhonemesHint).to_string());
                }
            }
            MenuCommand::GlissandoSteps { clip, id, steps } => {
                self.reshape_glissando(clip, id, |line| line.steps = steps);
            }
            MenuCommand::GlissandoLegato { clip, id, legato } => {
                self.reshape_glissando(clip, id, |line| line.legato = legato);
            }
            MenuCommand::GlissandoVelocity { clip, id, from, to } => {
                self.reshape_glissando(clip, id, |line| {
                    line.velocity = from;
                    line.velocity_end = to;
                });
            }
            MenuCommand::BakeGlissando { clip, id } => {
                if let Err(error) = self.session.bake_glissando(clip, id) {
                    self.report_session_error(&error);
                }
            }
            MenuCommand::RemoveGlissando { clip, id } => {
                if let Err(error) = self.session.remove_glissando(clip, id) {
                    self.report_session_error(&error);
                }
            }
            MenuCommand::SetScoop { clip, index, on } => {
                let _ = self
                    .session
                    .set_note_scoop(clip, index, on.then(Scoop::default));
            }
            MenuCommand::SetFall { clip, index, on } => {
                let _ = self
                    .session
                    .set_note_fall(clip, index, on.then(Fall::default));
            }
            MenuCommand::SetVibrato { clip, index, on } => {
                let _ = self
                    .session
                    .set_note_vibrato(clip, index, on.then(Vibrato::default));
            }
            MenuCommand::ResetOrnaments { clip, index } => {
                let _ = self.session.clear_note_ornaments(clip, index);
            }
            MenuCommand::WriteLyrics { clip } => self.open_write_lyrics_prompt(clip),
            MenuCommand::NewInstrumentTrack => self.add_instrument_track(),
            MenuCommand::NewDrumTrack => self.add_drum_track(),
            MenuCommand::NewSingerTrack => self.add_singer_track(),
            MenuCommand::NewAudioTrack => self.add_audio_track(),
            MenuCommand::NewBusTrack => self.add_bus_track(),
            MenuCommand::WorkshopModel(index) => self.choose_workshop_model(index),
            MenuCommand::WorkshopThreadRename(id) => self.rename_workshop_thread(id, cx),
            MenuCommand::WorkshopThreadArchive(id, archived) => {
                self.archive_workshop_thread(id, archived, cx)
            }
            MenuCommand::WorkshopThreadDelete(id) => self.ask_delete_workshop_thread(id, cx),
            MenuCommand::WorkshopRefreshModels => self.refresh_workshop_models(),
            MenuCommand::ComposerMelody(selection) => self.start_midi_draft(selection),
            MenuCommand::ComposerMidi => self.choose_midi_attachment(cx),
            MenuCommand::ComposerChords => self.open_agent_chords(),
            MenuCommand::ComposerSound => {
                if self.can_attach_agent_music() {
                    self.timbre_map.open = true;
                }
            }

            MenuCommand::ClearCurve { clip, which } => {
                self.session.clear_curve(clip, which);
            }
            MenuCommand::FollowTempo { clip, follows } => {
                let chosen = self.clips_for_command(clip);
                self.session.begin_transaction(Edit::SetClipTempo);
                for chosen_clip in chosen {
                    let _ = self.session.set_clip_follows_tempo(chosen_clip, follows);
                }
                self.session.end_transaction();
            }
            MenuCommand::ClipSourceTempo(clip) => self.prompt_for_clip_source_tempo(clip),
            MenuCommand::ShowCurveLane { which, shown } => {
                self.panels.set_curve_lane(which, shown);
                self.remember_layout();
            }
            MenuCommand::ShowEventList(shown) => {
                self.panels.event_list = shown;
                self.remember_layout();
            }
            MenuCommand::ShowOutputPicker { track, at } => {
                let menu = self.output_menu(at, track);
                self.open_menu(menu);
            }
            MenuCommand::DeleteMixerConnections(edges) => self.delete_mixer_connections(&edges),
            MenuCommand::NewMixerTrack { kind, at } => self.add_mixer_track(kind, at, cx),
            MenuCommand::ArrangeMixerGraph => self.arrange_mixer_nodes(cx),
            MenuCommand::ToggleTrackOutput(track, to) => {
                let outputs = self
                    .project()
                    .track(track)
                    .map(|track| track.outputs.clone())
                    .unwrap_or_default();
                // Every output to that destination goes, whichever point it is taken from: the
                // row stands for the destination, and a check that stayed ticked after it was
                // cleared would read as a click that did nothing.
                let result = if outputs.iter().any(|output| output.to == to) {
                    let kept: Vec<_> = outputs
                        .into_iter()
                        .filter(|output| output.to != to)
                        .collect();
                    self.session.set_track_outputs(track, &kept)
                } else {
                    self.session.add_track_output(track, to)
                };
                if let Err(error) = result {
                    self.set_failed_status(self.failure(Key::MixerGraph, &error));
                }
            }
            MenuCommand::RemoveOutput { track, to, tap } => self.remove_output(track, to, tap),
            MenuCommand::ToggleOutputPreFader { track, to, tap } => {
                self.toggle_output_pre_fader(track, to, tap)
            }

            MenuCommand::DuplicateClip(clip) => {
                let mut copies = std::collections::BTreeSet::new();
                let mut failure = None;
                // One click, one step. `duplicate_clip` records a step per call, so duplicating a
                // selection of three left three of them: one Undo took back the last copy and left
                // the other two sitting there, which is a document the user never asked for. The
                // copies that succeeded stay copied even when a later one fails — same as every
                // other command here that works through a selection — and now one Undo reverses
                // the whole click rather than the tail of it.
                self.session.begin_transaction(Edit::DuplicateClip);
                for source in self.clips_for_command(clip) {
                    match self.session.duplicate_clip(source) {
                        Ok(copy) => {
                            copies.insert(copy);
                        }
                        Err(error) => failure = Some(error),
                    }
                }
                self.session.end_transaction();
                match failure {
                    Some(error) => self.set_failed_status(self.failure(Key::MenuDuplicate, &error)),
                    None => {
                        // The copies become the selection, so dragging straight afterwards moves
                        // the new material rather than the original.
                        self.select_clips(copies, None);
                        self.selected_notes.clear();
                        self.set_status(self.t(Key::DuplicatedClip));
                    }
                }
            }
            MenuCommand::CutClips(clip) | MenuCommand::CopyClips(clip) => {
                let cutting = matches!(command, MenuCommand::CutClips(_));
                let chosen = self.clips_for_command(clip);
                let taken = match cutting {
                    true => self.session.cut_clips(&chosen).unwrap_or(0),
                    false => self.session.copy_clips(&chosen),
                };
                if taken == 0 {
                    return;
                }
                if cutting {
                    self.select_clip(None);
                    self.selected_notes.clear();
                }
                self.set_status(self.t(match cutting {
                    true => Key::CutToClipboard,
                    false => Key::CopiedToClipboard,
                }));
            }
            MenuCommand::PasteClips { track, at } => {
                if self.session.clipboard().is_empty() {
                    self.set_status(self.t(Key::NothingToPaste));
                    return;
                }
                match self.session.paste_clips(track, at) {
                    Ok(pasted) if !pasted.is_empty() => {
                        // The arrivals become the selection, for the reason a duplicate's copies
                        // do: dragging straight afterwards should move what was just laid down.
                        self.select_clips(pasted.into_iter().collect(), None);
                        self.selected_notes.clear();
                        self.set_status(self.t(Key::PastedFromClipboard));
                    }
                    // A paste that fits nowhere — every copied clip is the wrong kind for the
                    // tracks under it, or the rows below the target have run out.
                    Ok(_) => self.set_status(self.t(Key::NothingToPaste)),
                    Err(error) => self.set_failed_status(self.failure(Key::CmdPasteClips, &error)),
                }
            }
            MenuCommand::RenameClip(clip) => {
                let name = self
                    .clip_name(clip)
                    .map(|name| name.to_string())
                    .unwrap_or_default();
                let title = self.t(Key::RenameClipTitle);
                self.open_prompt(
                    Prompt::new(title, PromptTarget::Clip(clip), name).inline(InlinePlace::Target),
                );
            }
            MenuCommand::DeleteClip(clip) => {
                let doomed = self.clips_for_command(clip);
                if self.session.remove_clips(&doomed).is_ok() {
                    self.select_clip(None);
                    self.selected_notes.clear();
                }
            }
            MenuCommand::ToggleClipMute(clip) => {
                let muted = self.clip_is_muted(clip);
                let chosen = self.clips_for_command(clip);
                self.session.begin_transaction(Edit::MuteClip);
                for chosen_clip in chosen {
                    let _ = self.session.set_clip_muted(chosen_clip, !muted);
                }
                self.session.end_transaction();
            }
            MenuCommand::SplitClipAtPlayhead(clip) => {
                let at = self.playhead_ticks();
                self.split_clips_for_command(clip, at);
            }
            MenuCommand::JoinClips(clip) => self.join_clips_for_command(clip),
            MenuCommand::LoopOverClip(clip) => {
                // The *sounding* extent, repeats included: cycling over a looped clip and
                // hearing only its first bar would be a cycle region nobody could explain.
                if let (Some(start), Some(length)) = (
                    self.session.clip_start(clip),
                    self.session.clip_sounding_length(clip),
                ) {
                    self.session.set_loop_region(start, start + length);
                    self.session.set_loop_enabled(true);
                }
            }
            MenuCommand::ToggleClipLoop(clip) => self.toggle_clip_loop(clip),
            MenuCommand::NextTake(clip) => match self.session.next_take(clip) {
                Ok(take) => {
                    let name = self
                        .session
                        .project()
                        .midi_clip(take)
                        .map(|(_, found)| found.name.clone())
                        .unwrap_or_default();
                    self.select_clip(Some(take));
                    self.set_status(self.t(Key::TakeChosen).replace("{name}", &name));
                }
                Err(error) => self.report_session_error(&error),
            },
            MenuCommand::EditClip(clip) => self.open_clip_in_editor(clip),
            MenuCommand::NewClip { track, start } => self.create_clip_at(track, start),

            MenuCommand::QuantizeNotes(what) => self.quantize_selected_notes(what),
            MenuCommand::DuplicateNotes => {
                let Some(clip) = self.selected_clip else {
                    return;
                };
                let chosen: Vec<usize> = self.selected_notes.iter().copied().collect();
                if let Ok(copies) = self.session.duplicate_notes(clip, &chosen) {
                    // The copies become the selection, so the same command can be run again to
                    // lay out a third and a fourth.
                    self.selected_notes = copies.into_iter().collect();
                }
            }
            MenuCommand::CutNotes | MenuCommand::CopyNotes => {
                let cutting = command == MenuCommand::CutNotes;
                let Some(clip) = self.selected_clip else {
                    return;
                };
                let chosen: Vec<usize> = self.selected_notes.iter().copied().collect();
                let taken = match cutting {
                    true => self.session.cut_notes(clip, &chosen).unwrap_or(0),
                    false => self.session.copy_notes(clip, &chosen),
                };
                if taken == 0 {
                    return;
                }
                if cutting {
                    // The indices are gone with the notes, and a selection still naming them
                    // would point at whatever slid into their places.
                    self.selected_notes.clear();
                }
                self.set_status(self.t(match cutting {
                    true => Key::CutToClipboard,
                    false => Key::CopiedToClipboard,
                }));
            }
            MenuCommand::PasteNotes => {
                let Some(clip) = self.selected_clip else {
                    self.set_status(self.t(Key::NoClipToPasteInto));
                    return;
                };
                if self.session.clipboard().is_empty() {
                    self.set_status(self.t(Key::NothingToPaste));
                    return;
                }
                // Clip-relative, because a note position is. A playhead parked before the clip
                // pastes at its beginning, which `paste_notes` clamps for us.
                let start = self.session.midi_clip(clip).map(|midi| midi.start);
                let at = self.playhead_ticks() - start.unwrap_or_default();
                match self.session.paste_notes(clip, at) {
                    Ok(pasted) if !pasted.is_empty() => {
                        // The arrivals become the selection, so they can be dragged straight
                        // away without hunting for them among what was already there.
                        self.selected_notes = pasted.into_iter().collect();
                        self.set_status(self.t(Key::PastedFromClipboard));
                    }
                    Ok(_) => self.set_status(self.t(Key::NothingToPaste)),
                    Err(error) => self.set_failed_status(self.failure(Key::CmdPasteNotes, &error)),
                }
            }
            MenuCommand::DeleteNotes => self.delete_selection(),
            MenuCommand::TransposeNotes(semitones) => {
                if self.editing_a_drum_clip() {
                    if semitones.abs() == 1 {
                        self.move_drum_selection(-semitones);
                    }
                    cx.notify();
                    return;
                }
                let Some(clip) = self.selected_clip else {
                    return;
                };
                let chosen: Vec<usize> = self.selected_notes.iter().copied().collect();
                let _ = self.session.transpose_notes(clip, &chosen, semitones);
            }
            MenuCommand::SetNoteVelocity(midi) => {
                let Some(clip) = self.selected_clip else {
                    return;
                };
                let chosen: Vec<usize> = self.selected_notes.iter().copied().collect();
                let _ = self
                    .session
                    .set_note_velocity(clip, &chosen, f32::from(midi) / 127.0);
            }
            MenuCommand::SelectAllNotes => {
                let count = self
                    .selected_midi_clip()
                    .map(|clip| clip.notes.len())
                    .unwrap_or(0);
                self.selected_notes = (0..count).collect();
            }
            MenuCommand::NewNote { pitch, start } => {
                let Some(clip) = self.selected_clip else {
                    return;
                };
                let length = if self.editing_a_drum_clip() {
                    Ticks(self.project().grid.raw().max(1))
                } else {
                    self.last_note_length
                        .unwrap_or_else(|| Ticks(self.project().grid.raw().max(1)))
                };
                if let Ok(index) = self.session.add_note(clip, Note::new(pitch, start, length)) {
                    self.selected_notes.clear();
                    self.selected_notes.insert(index);
                    if !self.editing_a_drum_clip() {
                        self.last_note_length = Some(length);
                    }
                }
            }

            MenuCommand::ToggleEffect { track, slot } => self.toggle_effect(track, slot),
            MenuCommand::PluginParameters(subject) => self.open_plugin_window(subject),
            MenuCommand::ClosePluginEditor(subject) => self.close_plugin_editor(subject),
            MenuCommand::MoveEffect { track, slot, delta } => self.move_effect(track, slot, delta),
            MenuCommand::RemoveEffect(slot) => self.remove_effect(slot),
            MenuCommand::ShowEffectPicker { track, at } => {
                let menu = self.effect_picker_menu(at, track);
                self.open_menu(menu);
            }
            MenuCommand::AddPerformanceSlot { clip, kind } => {
                self.add_performance_slot(clip, kind);
            }
            MenuCommand::TogglePerformanceSlot { clip, slot } => {
                self.toggle_performance_slot(clip, slot);
            }
            MenuCommand::MovePerformanceSlot { clip, slot, delta } => {
                self.move_performance_slot(clip, slot, delta);
            }
            MenuCommand::RemovePerformanceSlot { clip, slot } => {
                self.remove_performance_slot(clip, slot);
            }
            MenuCommand::ShowPerformancePicker { clip, at } => {
                let menu = self.performance_picker_menu(at, clip);
                self.open_menu(menu);
            }
            MenuCommand::SetPerformanceParam {
                clip,
                slot,
                param,
                value,
            } => {
                self.session
                    .begin_transaction(auris_session::Edit::SetClipTransforms(clip));
                let _ = self.session.set_performance_param(clip, slot, param, value);
                self.session.end_transaction();
            }
            MenuCommand::ShowInputPicker { track, at } => {
                let menu = self.input_menu(at, track);
                self.open_menu(menu);
            }
            MenuCommand::SetTrackInput { track, input } => self.set_track_input(track, input),
            MenuCommand::SetCountIn { bars } => self.set_count_in(bars),
            MenuCommand::ToggleVoiceInput => self.toggle_voice_input(),
            MenuCommand::ShowSidechainPicker { track, slot, at } => {
                let menu = self.sidechain_menu(at, track, slot);
                self.open_menu(menu);
            }
            MenuCommand::SetEffectSidechain {
                track,
                slot,
                source,
            } => self.set_effect_sidechain(track, slot, source),
            MenuCommand::SetSampleVelocity {
                track,
                zone,
                low,
                high,
            } => self.set_sample_velocity(track, zone, low, high),
            MenuCommand::AddEffect { track, effect_id } => self.add_effect_to(track, &effect_id),

            MenuCommand::ShowProgressionPicker { at, anchor } => {
                let menu = self.progression_picker_menu(anchor, at);
                self.open_menu(menu);
            }
            MenuCommand::ShowTuningMenu { anchor } => {
                let menu = self.tuning_menu(anchor);
                self.open_menu(menu);
            }
            MenuCommand::SetTuningPreset(preset) => match self.session.set_tuning_preset(preset) {
                Ok(()) => self.announce_tuning(),
                Err(error) => self.set_failed_status(self.failure(Key::TuningTitle, &error)),
            },
            MenuCommand::PromptTuningReference => self.prompt_for_tuning_reference(),
            MenuCommand::ImportScala => self.import_scala(false, cx),
            MenuCommand::ImportKeyboardMap => self.import_scala(true, cx),
            MenuCommand::StampProgression { name, at } => {
                let bars =
                    progression_target(self.project().loop_region, at, &self.project().signatures)
                        .1;
                match self.session.stamp_named_progression(name, at, bars) {
                    Ok(chords) => self.set_status(messages::progression_written(
                        self.language(),
                        name,
                        chords,
                    )),
                    Err(error) => self.set_failed_status(self.failure(Key::MenuHarmony, &error)),
                }
            }
            MenuCommand::ShowPresetPicker {
                track,
                start,
                anchor,
            } => {
                let menu = self.preset_picker_menu(anchor, track, start);
                self.open_menu(menu);
            }
            MenuCommand::GenerateClip {
                track,
                start,
                preset,
            } => {
                let recipe = ClipRecipe::new(preset, self.session.fresh_seed());
                match self.session.generate_clip_here(track, start, recipe) {
                    Ok(clip) => {
                        self.select_clip(Some(clip));
                        self.report_clip(preset, clip);
                    }
                    Err(error) => {
                        self.set_failed_status(self.failure(Key::MenuGenerateClip, &error))
                    }
                }
            }
            MenuCommand::AccompanyClip(clip) => {
                let seed = self.session.fresh_seed();
                match self.session.accompany(clip, &DEFAULT_PARTS, seed) {
                    Ok(report) => {
                        // The melody stays selected. What was added is around it, and pointing the
                        // editors at a bass line somebody did not ask to look at would be the
                        // application deciding it knows better than the person who was mid-phrase.
                        self.set_status(messages::accompaniment_written(
                            self.language(),
                            &report.key.to_text(),
                            report.parts.len(),
                            report.chords,
                        ));
                    }
                    Err(error) => self.set_failed_status(self.failure(Key::MenuAccompany, &error)),
                }
            }
            MenuCommand::RegenerateClip(clip) => {
                let chosen = self.clips_for_command(clip);
                self.session.begin_transaction(Edit::GenerateClip);
                for chosen_clip in chosen {
                    self.regenerate_clip(chosen_clip);
                }
                self.session.end_transaction();
            }
            MenuCommand::RerollClip(clip) => {
                let chosen = self.clips_for_command(clip);
                self.session.begin_transaction(Edit::GenerateClip);
                for chosen_clip in chosen {
                    self.reroll_clip(chosen_clip);
                }
                self.session.end_transaction();
            }
            MenuCommand::DrumVoicesMenu { clip, anchor } => {
                let menu = self.drum_voices_menu(anchor, clip);
                self.open_menu(menu);
            }
            MenuCommand::RegenerateDrumVoice { clip, voice } => {
                self.rewrite_drum_voice(clip, &voice, false);
            }
            MenuCommand::RerollDrumVoice { clip, voice } => {
                self.rewrite_drum_voice(clip, &voice, true);
            }
            MenuCommand::FreezeClip(clip) => {
                let chosen = self.clips_for_command(clip);
                self.session.begin_transaction(Edit::FreezeClip);
                for chosen_clip in chosen {
                    self.freeze_clip(chosen_clip);
                }
                self.session.end_transaction();
            }
            MenuCommand::SetClipPreset { clip, preset } => self.set_clip_preset(clip, preset),
            MenuCommand::SetClipGroove { clip, groove } => self.set_clip_groove(clip, groove),
            MenuCommand::SetClipSubdivision { clip, subdivision } => {
                self.set_clip_subdivision(clip, subdivision)
            }
            MenuCommand::SetPerformSwingGrid { clip, subdivision } => {
                self.set_perform_swing_grid(clip, subdivision)
            }
            MenuCommand::AddPerformTechnique { clip, technique } => {
                self.add_perform_technique(clip, technique)
            }
            MenuCommand::SetPerformStrokeDirection { clip, direction } => {
                self.set_perform_stroke_direction(clip, direction)
            }
            MenuCommand::ApplyPerformPreset { clip, name } => {
                if let Err(error) = self.session.apply_performance_preset(clip, &name) {
                    self.set_status(crate::i18n::error_text(&error, self.language()));
                }
            }
            MenuCommand::ShowPerformPresetFamily { clip, family, at } => {
                let menu = self.perform_preset_family_menu(at, clip, family);
                self.open_menu(menu);
            }
            MenuCommand::ShowPerformPresetSave { clip, at } => {
                let menu = self.perform_preset_save_menu(at, clip);
                self.open_menu(menu);
            }
            MenuCommand::SavePerformPreset { clip, family } => {
                self.prompt_for_perform_preset(clip, family)
            }
            MenuCommand::ShowPerformPresetDelete { at } => {
                let menu = self.perform_preset_delete_menu(at);
                self.open_menu(menu);
            }
            MenuCommand::DeletePerformPreset(name) => {
                if let Err(error) = self.session.forget_performance_preset(&name) {
                    self.set_status(crate::i18n::error_text(&error, self.language()));
                }
            }
            MenuCommand::SetParamChoice { target, value } => self.session.set_param(target, value),
            MenuCommand::ResetParam(target) => self.reset_param(target),
            MenuCommand::SetParamValue(target) => self.prompt_for_param(target),
            MenuCommand::OpenRecent(path) => {
                self.open_project_window(path, cx);
            }
            MenuCommand::ForgetRecent => self.forget_recent(),
            MenuCommand::SetAutomationCurve { target, curve } => {
                self.session.set_automation_curve(target, curve);
            }

            MenuCommand::DockPanel { panel, dock } => self.dock_panel(panel, dock),
            MenuCommand::TogglePanel(panel) => self.toggle_panel(panel),

            MenuCommand::SetKeyAt(tick) => {
                let current = self.project().harmony.key_at(tick).to_text();
                let title = self.t(Key::SetKeyTitle);
                self.open_prompt(
                    Prompt::new(title, PromptTarget::Key(tick), current)
                        .inline(InlinePlace::Target),
                );
            }
            MenuCommand::RemoveKeyAt(tick) => self.session.remove_key(tick),
            MenuCommand::SetTempoAt(tick) => self.prompt_for_tempo_from(tick),
            MenuCommand::RemoveTempoAt(tick) => self.session.remove_tempo_point(tick),
            MenuCommand::ToggleTempoRampAt(tick) => {
                let ramp = self.project().tempo_map.glides_from(tick);
                self.session.set_tempo_ramp(tick, !ramp)
            }
            MenuCommand::SetSignature(tick, signature) => {
                self.session.set_signature_at(tick, signature)
            }
            MenuCommand::TypeSignature => self.prompt_for_signature(),
            MenuCommand::SetSignatureAt(tick) => self.prompt_for_signature_from(tick),
            MenuCommand::RemoveSignatureAt(tick) => self.session.remove_signature_point(tick),
            MenuCommand::ClipGain(clip) => self.prompt_for_clip_gain(clip),
            MenuCommand::ClearFades(clip) => {
                let chosen = self.clips_for_command(clip);
                self.session.begin_transaction(Edit::SetClipFade);
                for chosen_clip in chosen {
                    let _ = self.session.set_clip_fades(chosen_clip, 0, 0);
                }
                self.session.end_transaction();
            }
            MenuCommand::Crossfade(clip) => self.crossfade_clip(clip),
            MenuCommand::ShowFadeShapePicker { clip, edge, at } => {
                let menu = self.fade_shape_menu(at, clip, edge);
                self.open_menu(menu);
            }
            MenuCommand::SetFadeCurve { clip, edge, curve } => {
                let chosen = self.clips_for_command(clip);
                self.session.begin_transaction(Edit::SetClipFade);
                for chosen_clip in chosen {
                    let _ = match edge {
                        FadeEdge::In => self.session.set_fade_in_curve(chosen_clip, curve),
                        FadeEdge::Out => self.session.set_fade_out_curve(chosen_clip, curve),
                    };
                }
                self.session.end_transaction();
            }
            MenuCommand::SetChordAt(tick) => {
                let current = self
                    .project()
                    .harmony
                    .numeral_at(tick)
                    .map(|numeral| numeral.to_string())
                    .unwrap_or_default();
                let title = self.t(Key::SetChordTitle);
                self.open_prompt(
                    Prompt::new(title, PromptTarget::Chord(tick), current)
                        .inline(InlinePlace::Target),
                );
            }
            MenuCommand::RemoveChordAt(tick) => self.session.remove_chord(tick),
            MenuCommand::ClearHarmony { from, to } => self.session.clear_harmony(from, to),
            MenuCommand::SetSectionAt(tick) => self.prompt_for_section(tick),
            MenuCommand::RemoveSectionAt(tick) => self.session.remove_section(tick),
            MenuCommand::EndSectionsAt(tick) => self.session.set_section(tick, None),
            MenuCommand::SetLyricLineAt(tick) => self.prompt_for_lyric_line(tick),
            MenuCommand::RemoveLyricLineAt(tick) => self.session.remove_lyric_line(tick),
            MenuCommand::AddCommentAt { host, at, pitch } => {
                self.prompt_for_new_comment(host, at, pitch);
            }
            MenuCommand::EditComment { host, id } => self.prompt_for_comment(host, id),
            // A stale menu over a comment already gone has nothing left to take off.
            MenuCommand::RemoveComment { host, id } => {
                let _ = self.session.remove_comment(host, id);
            }
            MenuCommand::EndLyricLineAt(tick) => self.session.set_lyric_line(tick, None),
            MenuCommand::LyricsFromVocals => {
                self.session.annotate_lyrics_from_vocals(None);
            }

            MenuCommand::SetLoopStart(tick) => {
                let end = self
                    .project()
                    .loop_region
                    .map(|(_, end)| end)
                    .unwrap_or(tick);
                self.session.set_loop_region(tick, end.max(tick));
                self.session.set_loop_enabled(true);
            }
            MenuCommand::SetLoopEnd(tick) => {
                let start = self
                    .project()
                    .loop_region
                    .map(|(start, _)| start)
                    .unwrap_or(Ticks::ZERO);
                self.session.set_loop_region(start.min(tick), tick);
                self.session.set_loop_enabled(true);
            }
            MenuCommand::ToggleLoop => self.toggle_loop(),
            MenuCommand::ClearLoop => {
                self.session.set_loop_enabled(false);
                self.session.set_loop_region(Ticks::ZERO, Ticks::ZERO);
            }

            // The same pair as the cycle's, and switching punch on as a side effect for the same
            // reason: somebody who has just said where the punch-in goes has said they want one.
            MenuCommand::SetPunchStart(tick) => {
                let end = self.session.punch_region().map_or(tick, |(_, end)| end);
                self.session.set_punch_region(tick, end.max(tick));
                self.session.set_punch_enabled(true);
            }
            MenuCommand::SetPunchEnd(tick) => {
                let start = self
                    .session
                    .punch_region()
                    .map_or(Ticks::ZERO, |(start, _)| start);
                self.session.set_punch_region(start.min(tick), tick);
                self.session.set_punch_enabled(true);
            }
            MenuCommand::TogglePunch => self.toggle_punch(),
            // The two are usually the same bars — loop to find the bad one, punch to replace it —
            // and dragging the second region to match the first by hand is a minute's work for a
            // thing the application already knows.
            MenuCommand::PunchFromCycle => {
                if let Some((start, end)) = self.project().loop_region {
                    self.session.set_punch_region(start, end);
                    self.session.set_punch_enabled(true);
                }
            }
            MenuCommand::ClearPunch => {
                self.session.set_punch_enabled(false);
                self.session.set_punch_region(Ticks::ZERO, Ticks::ZERO);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use gpui::TestAppContext;

    use super::*;
    use crate::harness::{CLIP_LENGTH, open};

    fn two_selected_clips(
        cx: &mut TestAppContext,
    ) -> (
        gpui::Entity<AurisApp>,
        &mut gpui::VisualTestContext,
        ClipId,
        ClipId,
    ) {
        let (app, cx) = open(cx);
        let (first, second) = app.update(cx, |this, _| {
            let track = this
                .session
                .add_default_instrument_track("Test")
                .expect("the registry nominates an instrument");
            let first = this
                .session
                .add_midi_clip(track, "First", Ticks::ZERO, CLIP_LENGTH)
                .expect("the track takes a MIDI clip");
            let second = this
                .session
                .add_midi_clip(track, "Second", Ticks::ZERO, CLIP_LENGTH)
                .expect("the track takes a second MIDI clip");
            this.select_clips(BTreeSet::from([first, second]), Some(first));
            (first, second)
        });
        (app, cx, first, second)
    }

    #[gpui::test]
    fn clip_mute_from_a_selected_clip_applies_to_the_whole_selection(cx: &mut TestAppContext) {
        let (app, cx, first, second) = two_selected_clips(cx);
        app.update(cx, |this, cx| {
            this.run_menu_command(MenuCommand::ToggleClipMute(first), cx);
            assert!(this.clip_is_muted(first));
            assert!(this.clip_is_muted(second));

            assert!(
                this.session.undo().is_some(),
                "the batch records one undo step"
            );
            assert!(!this.clip_is_muted(first));
            assert!(!this.clip_is_muted(second));
        });
    }

    #[gpui::test]
    fn clip_split_from_a_selected_clip_applies_to_the_whole_selection(cx: &mut TestAppContext) {
        let (app, cx, first, second) = two_selected_clips(cx);
        app.update(cx, |this, _| {
            let midpoint = Ticks(CLIP_LENGTH.raw() / 2);
            this.split_clips_for_command(first, midpoint);
            assert_eq!(
                this.selected_clips.len(),
                2,
                "both right halves are selected"
            );
            assert_eq!(this.clip_extent(first), Some((Ticks::ZERO, midpoint)));
            assert_eq!(this.clip_extent(second), Some((Ticks::ZERO, midpoint)));

            assert!(
                this.session.undo().is_some(),
                "the batch records one undo step"
            );
            assert_eq!(this.clip_extent(first), Some((Ticks::ZERO, CLIP_LENGTH)));
            assert_eq!(this.clip_extent(second), Some((Ticks::ZERO, CLIP_LENGTH)));
        });
    }
}
