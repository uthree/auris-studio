//! Errors a session command can return.

use std::path::PathBuf;

use thiserror::Error;

/// Anything that can go wrong while driving a session.
#[derive(Debug, Error)]
pub enum SessionError {
    /// The application's shared SoundFont catalog could not be read or saved.
    #[error("SoundFont library: {0}")]
    SoundFontLibrary(String),
    /// A saved sound name is empty or already used by another entry.
    #[error("choose a new, nonempty sound name")]
    SoundNameUnavailable,
    /// A library edit no longer describes the saved entry shown by the frontend.
    #[error("the saved sound has changed or been removed; reopen its menu and try again")]
    SoundLibraryChanged,
    /// A reusable sound is incomplete, unavailable, or has an invalid name or parameter.
    #[error("sound preset: {0}")]
    SoundPreset(String),
    /// A hosted plugin's native state cannot be read, or a replacement was refused.
    #[error("plugin state: {0}")]
    PluginState(String),
    /// The requested whole-mix level cannot be measured or safely applied.
    #[error("mix normalization: {0}")]
    MixNormalization(String),
    /// An authored note batch cannot be applied without changing its requested values.
    #[error("invalid notes: {0}")]
    InvalidNotes(String),
    /// An authored rhythm contains no steps or unknown notation.
    #[error(
        "use x, X, o for hits and . for rests, or leave the rhythm empty for automatic generation"
    )]
    InvalidRhythm,
    /// A balance measurement no longer describes the document that is open.
    #[error("the project changed while its levels were being measured")]
    StaleBalance,
    /// An offline analysis requires a source that is missing or invalid.
    #[error("render source: {0}")]
    RenderSource(String),
    /// A composed part explicitly selected an unavailable or incompatible instrument source.
    #[error("song instrument: {0}")]
    SongSource(String),
    /// A track cannot be converted, or its document changed while rendering.
    #[error("track conversion: {0}")]
    TrackConversion(String),
    /// Automatic placement was requested inside an existing clip on the target track.
    #[error("there is already a clip at this position; choose an empty area on the track")]
    GenerationPositionOccupied,
    /// Repeated vocal sections have incompatible lyrics or insufficient space.
    #[error("song lyrics: {0}")]
    SongLyrics(String),
    /// Offline music recognition failed or its source was edited before application.
    #[error("music analysis: {0}")]
    MusicAnalysis(String),
    /// A measured drum scan failed, or no longer describes the selected instrument state.
    #[error("drum analysis: {0}")]
    DrumAnalysis(String),
    /// Installed plugin discovery or isolated metadata inspection failed.
    #[error("plugin discovery: {0}")]
    PluginDiscovery(String),
    /// A manual drum assignment names an invalid MIDI key or incompatible source state.
    #[error("invalid drum assignment: {0}")]
    InvalidDrumAssignment(String),
    /// A composite drum clip was given incompatible or unavailable voice instructions.
    #[error("invalid drum recipe: {0}")]
    InvalidDrumRecipe(String),
    /// An automation batch has an unavailable target or invalid points.
    #[error("invalid automation: {0}")]
    InvalidAutomation(String),
    /// A version name is empty, too long, or contains a space or punctuation.
    #[error(
        "version names need 1-80 bytes of letters, digits, hyphens or underscores, with no spaces or punctuation"
    )]
    InvalidVersionName,
    /// A version of the project already has this name; names are never moved to another.
    #[error("a version is already called {0}")]
    VersionNameTaken(String),
    /// No version of the project has this name or number.
    #[error("no version is called {0}; list the versions for their names and numbers")]
    UnknownVersion(String),
    /// Another editor changed the saved document after this session read it.
    #[error("the project changed on disk: {0}; reload its changes or save your work elsewhere")]
    ExternalChanges(PathBuf),

    /// An audio export would replace or be placed alongside files used by the open project.
    #[error("unsafe export destination {}: {reason}", path.display())]
    UnsafeExportDestination {
        /// File or folder refused before rendering began.
        path: PathBuf,
        /// Actionable reason the destination is unsafe.
        reason: String,
    },

    /// A gesture must finish before replacing the document from disk.
    #[error("finish the current edit before accepting external changes")]
    EditInProgress,

    /// Recovering another document would discard edits in the current one.
    #[error("save or discard the current project before recovering another one")]
    RecoveryWouldDiscardChanges,

    /// A recovery entry was removed or no longer belongs to its registry.
    #[error("the recovery snapshot is no longer available: {}", .0.display())]
    RecoveryUnavailable(PathBuf),

    /// Finished audio cannot be prepared or auditioned at the current output rate.
    #[error("output preview: {0}")]
    OutputPreview(String),
    /// The song's timeline cannot be written as asked.
    #[error("song timeline: {0}")]
    Timeline(String),
    /// A file could not be read, written, decoded or encoded.
    #[error(transparent)]
    Io(#[from] auris_io::IoError),

    /// The rendering engine refused the request.
    #[error(transparent)]
    Engine(#[from] auris_engine::EngineError),

    /// A core invariant was violated.
    #[error(transparent)]
    Core(#[from] auris_core::CoreError),

    /// A tuning could not be built, or a Scala file could not be read as one.
    #[error(transparent)]
    Tuning(#[from] auris_core::TuningError),

    /// Composing, recognising chords or notes, or suggesting chords was asked of a song whose
    /// tuning does not have twelve notes to the octave, which all of them assume.
    #[error(
        "this needs a tuning of twelve notes to the octave, and the song's has {steps}; choose \
         12-tone equal temperament, just intonation or a meantone to use it"
    )]
    NeedsTwelveTone {
        /// How many notes the song's tuning has to its period.
        steps: usize,
    },

    /// A Scala file is larger than any tuning could need.
    #[error("{path} is {bytes} bytes, more than a Scala file could need")]
    TuningFileTooLarge {
        /// The file.
        path: std::path::PathBuf,
        /// Its size.
        bytes: u64,
    },

    /// No plugin is registered under this id.
    #[error("no plugin is registered as `{0}`")]
    UnknownPlugin(String),

    /// A plugin file lies outside every plugin folder, so it was not loaded.
    ///
    /// A document or a specification names its plugins by path, and loading one runs its code;
    /// only the platform's plugin folders and the ones listed in the settings are trusted.
    #[error(
        "{} is outside the plugin folders and was not loaded; add its folder to the plugin folders to use it",
        .0.display()
    )]
    UntrustedPlugin(std::path::PathBuf),

    /// A third-party plugin could not be loaded, instantiated or driven.
    #[error(transparent)]
    Clap(#[from] auris_clap::ClapError),

    /// A VST3 plugin could not be discovered, loaded, or driven.
    #[error(transparent)]
    Vst3(#[from] auris_vst3::Vst3Error),

    /// The requested track does not exist.
    #[error("no track with id {0}")]
    UnknownTrack(u64),

    /// The project has no SoundFont with this id.
    #[error("no soundfont with id {0}")]
    UnknownSoundFont(u64),

    /// The SoundFont came with this installation and cannot be removed from its library.
    #[error("soundfont {0} is part of this installation's sound library and cannot be removed")]
    ShippedSoundFont(u64),

    /// The shipped sound library is not installed, so a General MIDI sound cannot be adopted.
    #[error("the shipped sound library is not installed; General MIDI sounds are unavailable")]
    LibraryMissing,

    /// Nothing in the catalogue answers to that name.
    ///
    /// An error rather than a clamp, unlike the settings a session quietly corrects: a grid of
    /// zero has an obvious nearest right answer and a misspelt progression has none. Writing
    /// nothing and saying nothing would be the worst of the three.
    #[error("no chord progression is named `{0}`")]
    UnknownProgression(String),

    /// No performance preset, built in or kept, has this name.
    #[error("no performance preset is named `{0}`")]
    UnknownPerformancePreset(String),

    /// A performance preset could not be kept or deleted, and why.
    #[error("performance preset: {0}")]
    PerformancePreset(crate::performance_presets::KeepRefusal),

    /// A range probe was asked for more speakers than one request sings, or for none.
    #[error("measure 1 to {limit} speakers at a time; this voice has {offered}")]
    TooManyRangeSpeakers {
        /// The most one request measures.
        limit: usize,
        /// How many speakers the voice has.
        offered: usize,
    },

    /// The requested clip does not exist.
    #[error("no clip with id {0}")]
    UnknownClip(u64),

    /// The requested performance slot does not exist on the clip.
    #[error("no performance slot with id {0}")]
    UnknownPerformanceSlot(u64),

    /// A lint fix was found at another revision, or has no fix to apply; lint again.
    #[error("the document changed since this problem was found; lint again before fixing it")]
    LintStale,

    /// The clip exists but holds no note at that index.
    ///
    /// Most many-note commands quietly skip indices a stale selection no longer covers; the
    /// commands that write *words* refuse instead, because a lyric that silently landed nowhere
    /// is a lyric somebody typed and lost.
    #[error("clip {clip} has no note {index}")]
    UnknownNote {
        /// The clip that was addressed.
        clip: u64,
        /// The index that named nothing.
        index: usize,
    },

    /// The mixer graph has no such node: the track or the effect slot is gone.
    #[error("no mixer node {0}")]
    UnknownMixerNode(String),

    /// The track or clip holds no comment with that id.
    #[error("no comment with id {0} there")]
    UnknownComment(u64),

    /// A comment with no words was asked for; there is nothing to pin.
    #[error("a comment needs some text")]
    EmptyComment,

    /// The clip holds no glissando with that id.
    #[error("no glissando with id {0} on that clip")]
    UnknownGlissando(u64),

    /// A glissando was refused for what it is: a line with nothing to run across.
    #[error("glissando: {0}")]
    Glissando(String),

    /// The clip holds no dynamic marking with that id.
    #[error("no dynamic marking with id {0} on that clip")]
    UnknownDynamicMark(u64),

    /// A dynamic marking was refused (negative position or inverted hairpin).
    #[error("dynamics: {0}")]
    Dynamics(String),

    /// Comments are pinned inside note clips only; an audio clip has no piano roll to hold one.
    #[error(
        "clip {0} is not a note clip, so it cannot hold comments; pin the comment on its track"
    )]
    NotANoteClip(u64),

    /// The requested output does not exist on that track.
    #[error("track {track} has no output to {to:?} taken {tap:?}")]
    UnknownOutput {
        /// The track that was addressed.
        track: u64,
        /// Where the output would have landed.
        to: auris_core::Destination,
        /// Where on the strip it would have been taken.
        tap: auris_core::Tap,
    },

    /// The track already has an output to that destination taken at that point.
    #[error("track {track} already has an output to {to:?} taken {tap:?}")]
    DuplicateOutput {
        /// The track that was addressed.
        track: u64,
        /// Where both outputs would land.
        to: auris_core::Destination,
        /// Where on the strip both would be taken.
        tap: auris_core::Tap,
    },

    /// Audio can only be routed into a bus, and this track is not one.
    #[error("track {0} is not a bus, so nothing can be routed into it")]
    NotABus(u64),

    /// The routing would have made a signal loop back on itself.
    ///
    /// An error rather than something to untangle later: a loop has no order it can be rendered
    /// in — every bus in it is waiting for itself — so there is nothing sensible to do with a
    /// document that holds one. The one that arrives in a *file* is repaired instead, because
    /// refusing to open it would be a worse answer than breaking one edge.
    #[error("routing track {from} into track {to} would loop back on itself")]
    RoutingLoop {
        /// The track being routed.
        from: u64,
        /// Where it was aimed.
        to: u64,
    },

    /// The clip cannot be divided at the requested position.
    #[error("clip {0} cannot be split there")]
    CannotSplit(u64),

    /// The named clips cannot become one clip, and the refusal says why.
    #[error("{}", join_refusal_text(*.0))]
    CannotJoin(auris_core::JoinRefusal),

    /// The clip holds notes rather than audio, so it has no gain or fades of its own.
    ///
    /// A note clip's loudness is its velocities; offering to fade one here would quietly do
    /// nothing, which is worse than saying which kind of clip was addressed.
    #[error("clip {0} is not an audio clip")]
    NotAudio(u64),

    /// A numeric setting arrived as NaN or infinity.
    ///
    /// Refused rather than clamped: a clamp picks the nearest value that exists, and NaN has
    /// no nearest anything — whatever produced it was a bug, and folding it into a real number
    /// would bury that.
    #[error("{0} is not a finite number")]
    NotFinite(f64),

    /// The clip was played rather than written, so there is no recipe to write it again from.
    ///
    /// An error rather than a quiet no-op: asking to regenerate a clip somebody performed is
    /// either a mistake or a misunderstanding, and answering "done" to it would be a lie about
    /// notes nobody touched.
    #[error("clip {0} was not written by the composer")]
    NotGenerated(u64),

    /// The clip has no notes in it, so there is no melody to read a harmony off.
    ///
    /// An error rather than an empty accompaniment: a bass line and a comp written from a tune
    /// nobody played would be an accompaniment to nothing, and answering "done" to that is worse
    /// than saying which clip was empty.
    #[error("clip {0} has no notes to accompany")]
    NothingToAccompany(u64),

    /// A lyric could not be turned into phonemes, or the Japanese dictionary failed.
    #[error(transparent)]
    Vocal(#[from] auris_vocal::VocalError),

    /// A voice model could not be loaded, or refused to sing.
    #[error(transparent)]
    Sing(#[from] auris_singer::SingError),

    /// A note-roll video could not be drawn or encoded, or no ffmpeg was found to encode it.
    #[error(transparent)]
    Video(#[from] auris_video::VideoError),

    /// A singer-frame JSON file exceeds the bounded source-buffer size.
    #[error(
        "singer-frame file is too large: {} is at least {observed} bytes; the limit is {limit} bytes",
        path.display()
    )]
    SingerFramesFileTooLarge {
        /// File offered as singer frames.
        path: PathBuf,
        /// Size observed from the open handle or bounded read.
        observed: u64,
        /// Largest source file accepted by the reader.
        limit: u64,
    },

    /// A decoded singer-frame collection exceeds a structural resource limit.
    #[error("singer-frame {field} is too large: {observed}; the limit is {limit}")]
    SingerFramesLimit {
        /// Collection or string whose size crossed the bound.
        field: &'static str,
        /// Decoded element or byte count.
        observed: usize,
        /// Largest accepted count.
        limit: usize,
    },

    /// An editable singer note has a lyric that needs correction before synthesis.
    #[error("invalid lyric '{lyric}' in clip {clip:?}, note {note}: {issue}")]
    SingerLyric {
        /// Clip containing the original note, including repeated passages.
        clip: auris_core::ClipId,
        /// Zero-based index of the original editable note.
        note: usize,
        /// The text shown in the editor.
        lyric: String,
        /// How the user can correct the lyric.
        issue: auris_singer::LyricIssue,
    },

    /// A singer command needs a voice model and the track names none.
    #[error("track {0} names no voice model; choose one first")]
    NoVoice(u64),

    /// A speaker was named that the track's voice model does not have.
    #[error("the voice has no speaker called {name}; it offers {}", offered.join(", "))]
    NoSuchSpeaker {
        /// The name that was asked for.
        name: String,
        /// The names the model does have, in id order.
        offered: Vec<String>,
    },

    /// Singing was asked for on a project that has no folder to keep the take in.
    ///
    /// The same shape as [`Self::RecordingNeedsFolder`], for the same reason: the remedy is a
    /// save *before* the thing the user wanted, not instead of it.
    #[error("a sung take needs a project folder to live in; save the project first")]
    SingingNeedsFolder,

    /// A singer track with no notes was asked to sing.
    #[error("track {0} has no notes to sing")]
    NothingToSing(u64),

    /// The operation only applies to one kind of track.
    #[error("track {id} is {actual}, but this needs {expected}")]
    WrongTrackKind {
        /// Id of the track that was addressed.
        id: u64,
        /// What the track actually is.
        actual: &'static str,
        /// What the operation needed.
        expected: &'static str,
    },

    /// A file chosen for the sampler decoded to no audio at all.
    #[error("{} holds no audio to sample", .0.display())]
    EmptySample(PathBuf),

    /// A change to a sampler's map was refused: a zone that is not there, or more than it holds.
    #[error("sample map: {0}")]
    SampleMap(String),

    /// The document has never been saved, so there is no path to save it back to.
    #[error("the project has no path yet; save it somewhere first")]
    NoPath,

    /// Recording was asked for on a project that has no folder to write the take into.
    ///
    /// Separate from [`Self::NoPath`] because the remedy reads differently: a save is being asked
    /// for *before* the thing the user wanted, not instead of it.
    #[error("a recording needs a project folder to write into; save the project first")]
    RecordingNeedsFolder,

    /// Recording was asked for with neither an armed track nor an audio track selected.
    #[error("select an audio track to record onto, or arm one")]
    NothingToRecordOnto,

    /// Monitoring was asked for on more tracks at once than there are rings to carry them.
    ///
    /// A limit rather than a queue: every ring is made when the device opens, because the input
    /// callback may not allocate one while it is running.
    #[error("no more than {limit} tracks can be monitored at once")]
    TooManyMonitors {
        /// How many may be monitored at once.
        limit: usize,
    },

    /// A crossfade was asked for between two clips that do not overlap on one track.
    ///
    /// Nothing is moved to make them: a crossfade shapes a join somebody has already made by
    /// dragging one clip over another, and a command that dragged clips about on its own would be
    /// a command that undid an arrangement to fix a fade.
    #[error("those clips do not overlap on one track; drag one over the other first")]
    NotOverlapping,

    /// A second take was started while one was already running.
    #[error("a recording is already running")]
    AlreadyRecording,

    /// Stems were asked for from a project with no track that makes a sound of its own.
    ///
    /// Buses are not stems — what comes out of one is already in the stems of the tracks feeding
    /// it — so a project of nothing but buses has nothing to take apart.
    #[error("there is nothing to export as stems; add a track that makes a sound")]
    NothingToStem,

    /// Something was asked for that cannot be done while a take is being written.
    ///
    /// Separate from [`Self::AlreadyRecording`] because it is the other way round: that one
    /// refuses a *recording* because one is running, and this refuses everything else. Changing
    /// the audio device is the case it exists for — the take is stamped in the frames of the
    /// engine being replaced.
    #[error("stop the recording before changing the audio device")]
    RecordingInProgress,

    /// A take was stopped when none was running.
    #[error("no recording is running")]
    NotRecording,

    /// The application settings file could not be written.
    #[error("could not write {path}: {source}")]
    SettingsWrite {
        /// File that could not be written.
        path: PathBuf,
        /// Why it failed.
        #[source]
        source: std::io::Error,
    },

    /// Reopening the audio device failed.
    #[error("could not switch audio device: {0}")]
    AudioRestart(String),

    /// A project referenced audio files that could not be loaded.
    ///
    /// The project itself opened; these clips will be silent until the files come back.
    #[error("{} audio file(s) could not be loaded", .0.len())]
    MissingAudio(Vec<PathBuf>),

    /// Saving here would replace a project that is already in that folder.
    ///
    /// Raised before anything is written, because the system save dialog cannot warn about it:
    /// it offers to replace the path the user typed, and a project goes into a folder named
    /// after that path instead. A host that has asked the user may call
    /// [`Session::save_as_replacing`](crate::Session::save_as_replacing) to go ahead.
    #[error("{} is already a project", .0.display())]
    WouldReplace(PathBuf),

    /// A latency measurement was asked for while one, a take, or playback was already running.
    #[error("stop playback and recording before measuring the input latency")]
    CalibrationBusy,

    /// The measurement's clicks never reached the input.
    ///
    /// The input is somewhere the output cannot reach: headphones, a muted speaker, a cable in
    /// the wrong socket, or the wrong input device chosen.
    #[error("no clicks reached the input; let it hear the output and measure again")]
    CalibrationHeardNothing,

    /// The clicks arrived, but not at a steady distance from where they were played.
    ///
    /// Noise in the room, or an input that was also hearing something else.
    #[error(
        "the clicks arrived {spread_ms:.1} ms apart from one another; measure again somewhere quieter"
    )]
    CalibrationUnsteady {
        /// How far the clicks strayed from their median, in milliseconds.
        spread_ms: f64,
    },

    /// The output never played the clicks, so there was nothing to measure.
    #[error("the audio output did not play the measurement")]
    CalibrationStalled,
}

impl SessionError {
    /// Whether this is a render that was stopped on purpose rather than one that broke.
    ///
    /// Asked here rather than matched at each frontend, because both of them have to get the
    /// same answer and only one of them is looked at every day. A cancellation reported in the
    /// colour of a failure sends somebody looking for what went wrong with an export they
    /// themselves stopped.
    pub fn is_cancellation(&self) -> bool {
        matches!(
            self,
            SessionError::Engine(auris_engine::EngineError::RenderCancelled)
                | SessionError::Sing(auris_singer::SingError::Cancelled)
                | SessionError::Io(auris_io::IoError::ExportCancelled)
                | SessionError::Video(auris_video::VideoError::Cancelled)
        )
    }
}

fn join_refusal_text(refusal: auris_core::JoinRefusal) -> &'static str {
    use auris_core::JoinRefusal;
    match refusal {
        JoinRefusal::TooFew => "name two or more clips on one track to join",
        JoinRefusal::Audio => "audio clips cannot be joined; only note clips can",
        JoinRefusal::DifferentTracks => "only clips on the same track can be joined",
        JoinRefusal::MixedMute => {
            "some of those clips are muted and some are not; match their mute first"
        }
        JoinRefusal::DifferentTransforms => {
            "those clips are performed differently; give them the same note transforms or bake them first"
        }
    }
}
