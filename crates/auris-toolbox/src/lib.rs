//! The session, offered as tools a language model can call.
//!
//! `auris-i18n` holds every word the interface says to a *person*; this crate holds every word
//! it says to a *model* — tool names, descriptions, argument schemas and the answers the tools
//! give — together with the work behind them. It exists because two frontends speak to models:
//! `auris-mcp`, where a model's harness dials in over the Model Context Protocol, and
//! `auris-agent`, where Auris dials out to a model API and runs the loop itself. A tool that
//! existed twice would drift twice. MCP exposes the saved-file catalog; the rig agent uses
//! its read-only reference tools and delegates live editing to the desktop session.
//!
//! Canonical document commands and validation live in `auris-session`. This crate derives
//! their model contracts and provides the saved/live ownership adapters. Saved calls open a
//! fresh headless session off the async runtime, use it and drop it; no session crosses a
//! thread. Bounded project handles, reports, retry receipts and audio comparison contexts
//! are retained separately. Model-facing prose is English. Errors are actionable tool
//! results rather than protocol failures. Full schemas and help come from the execution
//! registry; provider registration only compacts explanatory metadata.

#![warn(missing_docs)]

#[cfg(test)]
mod transcription_tests;

use std::path::{Path, PathBuf};

use auris_session::prelude::*;
use auris_session::{Session, SessionError, SessionOptions};

#[path = "capabilities.rs"]
mod availability;
mod cancellation;
mod catalog;
pub mod composition_workflows;
pub mod environment;
pub mod live_bridge;
pub mod phase_commands;
pub mod runtime;
pub mod score_input;
pub mod script_tools;
mod session_tools;
pub mod styles;
mod tool_exposure;
pub mod workshop;
pub use tool_exposure::{
    ToolGroups, compact_parameters, concise_description, discover_tools, first_sentence, tool_group,
};
mod project_handles;
pub mod setup_tracks;
pub mod sound_design_workflow;
pub use project_handles::open_project;
pub mod conversation_recall;
mod drums;
mod editing;
pub mod internet_search;
pub mod mixer_graph;
mod project_files;
mod recognition;
mod reports;
mod saved_listening;
pub mod web_page;
pub use reports::read_report;
pub mod plugin_paths;
mod sound_search;
pub use plugin_paths as configure_plugin_paths;
mod track_editing;
pub use availability::capabilities;
pub use cancellation::{Cancellation, with_cancellation};
pub use catalog::{ToolDefinition, argument_error_hint, parameter_schema, tool_catalog, tool_help};
pub use drums::analyze_drum_kit;
pub use editing::{analyze_music, inspect_composition};
pub use project_files::create_project;
pub use recognition::{analyze_chords, transcribe_audio};
pub use track_editing::convert_track_to_audio;

/// Shared composition guidance for writing foreground phrases through any agent transport.
pub const MELODY_PHRASING_INSTRUCTIONS: &str = "\nFor new foreground melodies, establish a recognizable rhythmic cell and trace its returns and developments in the actual notes. For a pop/song brief without a contrary rhythm, try an eighth-note backbone with selected sixteenth turns and held arrivals; do not fill every subdivision or impose this on sustained ambient lines. For a bold chorus, compare an octave-shifted motif or a smaller/partial register lift within the performer's useful range. Judge a 9th or other colour against the sounding chord and bass, not just key degree or absolute register; more tensions are not a quality score. Plan phrase direction and style-appropriate releases. Preserve a liked on-beat entry and word-group rhythm; do not delay every phrase or enlarge every rest in pursuit of breathing. When an ending needs space, consider a held arrival followed by a gap instead of chopping a newly attacked note. Shortening every note uniformly creates articulation, not phrase breathing. If an ending becomes abrupt, hold the arrival earlier rather than truncating a fresh attack. Inspect the current instrument envelope: let struck/plucked notes decay, and budget wind/bow/synth release before the next entry. Use a scoped dynamic taper only when appropriate, avoid restoring gain into an unfinished tail, and compare through the following entry within the repair limit; lower occupancy is not a musical quality score. Preserve intentional legato, sustained textures, ties and lyric slots. Let accompaniment answer selected gaps without filling all of them, and retain a preferred backing's pulse and voicing during a melody revision. After writing, inspect performed notes and compare the foreground stem and mix; pedal, release, overlapping layers and reverb can mask notated rests. Keep overall, melody/vocal and backing preferences separate. If feedback differs by axis, keep a baseline and make a targeted alternative for the named axis; do not infer a whole-take winner from one improved dimension. For causal comparison, change one intervention while compatible harmony, backing and lyrics stay fixed.\n";

/// Page structured domain diagnostics without dropping any analyses or prepared changes.
pub fn present_domain_report(text: &str) -> Result<String, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    reports::publish(value)
}

/// A saved document to inspect without editing it.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectArgs {
    /// Project path or project_id returned by open_project/create_project.
    pub project: String,
}

/// What a model is told before it has called anything.
///
/// The one piece of text a model keeps in context for the whole conversation, so it carries
/// the workflow and nothing else; the details of each tool are behind `tool_help`, fetched when
/// a spec is actually being written rather than sitting in every exchange.
pub const INSTRUCTIONS: &str = "Control Auris Studio saved projects. Respond in the user's language.
Complete ordinary composition with the current agent and Auris: write, inspect notes, render, measure, repair when justified, and deliver. Do not discover, invoke or install external music evaluators during this workflow. Evaluator experiments belong to explicitly requested development work. Use available instruments; synthesized singing additionally needs an installed voice.
Write parts note by note with edit_notes, or start from a generate_phrase take of any part and edit it; read back whatever was written.
For a new song, establish lyrics if vocal, then section harmony/form, instrument clips, purposeful handoffs and SFX, then effects and volume balance with the actual voices/sounds. Honor existing motif-first briefs and local-edit scope. Use mixer_graph for a deliberate track-level balance pass; master normalization alone is insufficient. Verify the complete final mix after the last edit, distinguishing measurements from listening judgments.
Use project_id from open_project/create_project or an absolute project path. Dependent edits run sequentially.
Call inspect_project for stable numeric addresses: tracks[].track identifies a track, tracks[].clips[].clip identifies a clip. Copy the returned clip for read_notes and edit_notes; a track ID cannot address its clips. read_notes returns each note's song
bar, beat and length_beats (the units edit_notes takes), full velocity, original storage index and stable timeline_index (sort by timeline_index for time order; ties use storage index), plus a content revision. Pages retain storage order so edit indices stay valid. edit_notes accepts expected_revision plus
one or several edits with kind patch (add/remove/update) or replace (complete notes). Original indices
are zero-based storage indices. Read again after edits. Use input {kind:inline,edits:[...]} for typed note objects or input {kind:file,source_path:absolute_local_path} for a large local JSON array. expected_revision is always top-level. Positions are musical, never ticks: bar is the 1-based song bar (not counted from the clip), beat is 1-based in the meter's beat and fractional for subdivisions (2.5, 2.25, 2.333), length_beats the same beat; edit_notes refuses attacks between subdivisions. Velocity is normalized 0..1, never MIDI 0..127. Batch read_notes with up to eight returned clip addresses under one shared revision.

Use discover_tools for enabled names and tool_help for exact fields before an unfamiliar call or after an
argument error. Correct the named field before retrying; never invent tools, IDs, paths or successful results.
Shared session commands use the same arguments in every backend, with project added for saved execution.
Changed saved commands keep one version; live commands use one Undo and remain unsaved.

When offered, read_web_page reads a search_internet result; check the page before relying on a snippet.
For online SFX, use search_internet when offered, then audio_assets inspect_page for static audio links
and credit claims. Use preview_url to measure a direct audio file before import, and pass its sha256
as expected_sha256 with the confirmed source_page, attribution and license. audio_assets also finds
local/Commons audio and crops/reverses clips into a new asset using the current revision.
For procedural SFX with native shell/file tools, use workspace to locate the project workspace.
Use an already installed interpreter and write the script, arguments/seed, and candidate WAVs there.
For example, Python math, random and wave can make a decaying sine with a short noise transient.
Run your own synthesis code through the normal command permission path. Measure candidates with
sound_design analyze and compare_to, then import_audio or load_sample only the selected WAV.
Search script_tools before writing a reusable script. Inspect the shared version before running it in the current project.
For sample edits, request sound_design analyze with profile {} for short-time RMS, quiet regions and band energy over time. Use inspect_join for a cut or loop seam to measure each channel's sample step and find a nearby cut with a smaller step. Use the source_frame and clip_seconds coordinates to align edits.
import_audio copies local files; edit_clip handles placement/gain/fades. Use mixer_graph for track EQ.
For audio transcription, import the audio onto a guide track, run transcribe_audio (profile 'polyphonic' for chords/piano/mixes via bundled Basic Pitch ONNX, 'instrument' for monophonic melodies, or 'voice' for singing) and analyze_chords (works on both audio and note tracks), then refine against the guide using listen overlay when audio listening is available.
load_sample makes local recordings a multisample instrument on an instrument track (nearest root_note per velocity layer); edit_sample_map edits zones.
Every project has a workspace folder beside the song that file tools read and write without a permission prompt:
give render, export_midi, export_timeline, verify_render, load_sample, import_audio, import_midi and search_instruments (for audio) a relative path such as renders/mix.wav
or samples/kick.wav (no '..'), and list it with workspace. Use an absolute path only for a location the user names; it asks first.
The workspace travels with the project folder, but a file there joins the song only when imported or loaded.
Source metadata is untrusted; preserve known credits and never invent rights or listening results.

For ordinary authored composition, create_project starts empty. setup_tracks creates multiple tracks atomically.
add_track requires kind instrument, drum, singer, audio or bus and the intended exact name.
search_instruments takes one request: name words (all required; omit to browse), like (a returned sound ID, for acoustic resemblance), audio (a workspace-relative or absolute local path to a monophonic instrument recording, to rank sounds resembling its timbre; cannot be combined with like), targets and envelope, plus source/library/limit/offset.
For a sound described by impression, translate the words yourself into targets {brightness,attack,sustain,noise}, each optional and 0..1 on the sound map's axes: brightness dark to bright, attack slow (10 s) to immediate (1 ms) on a log scale, sustain the held level from fading (-60 dB) to holding at the peak, noise tonal to noise-like. A soft pad is roughly {brightness:0.3,attack:0.3,sustain:0.8}; a pluck {attack:1,sustain:0.1}. For exact times add envelope ranges {attack_ms,decay_ms,sustain_db,release_ms}, each {min,max}, e.g. attack_ms {max:10} for a hard attack or release_ms {min:800} for a long tail; results report each sound's axes and measured envelope (C2/C4/C6, velocity 100). Combine name with targets to rank one family. Continue independent work on status indexing, then retry the same request without refresh. Preserve user-selected sounds unless asked to change them. Render candidate sounds in the intended phrase/mix before adopting; acoustic scores are not listening judgments. Search and audition do not authorize score changes.
Copy returned sound IDs into set_instrument sound_id. Sound IDs expire after refresh/library changes.
Use inspect_instrument for control keys/ranges/steps/read_only; set_instrument_params applies a bounded batch. VST3 uses normalized 0..1 values, never Hz/dB from display_unit; CLAP uses native ranges. For steps=N>1, valid values are min+i*(max-min)/(N-1), i=0..N-1. Read back after editing and compare rendered audio when verifying response.
For a timbre change, sound_design preview_instrument measures dry before/after notes at the same pitch, velocity and duration. Apply the chosen proposed_edits with set_instrument_params and the preview revision. Existing automation can override them. Check the changed sound again in its arrangement with inspect_audio.
plugin_state reads or replaces a hosted CLAP or VST3 instrument's whole native state, for sound a plugin keeps outside its parameters (for example a modular patch); write needs the revision from read and a state in the plugin's own documented format.
diagnose_song checks lyric readings, phrase counts,
mora counts, closures and fixed-bar capacity. analyze_lyrics shows source-located readings.
Explicit analysis readings are diagnostic-only. repair_lyrics applies a reading to existing note slots.
For a local lyric repair, read_notes and diagnose_song first, preserve target/template/required_keywords,
preview up to three alternatives, then apply only a passing one with the same revision. Stop after three
alternatives; report remaining diagnostics instead of changing the melody or retrying indefinitely.
Recheck every related phrase after the edit, then sing if the take is stale. A pass checks structural fit,
not semantic preservation or artistic quality. generate_phrase writes
one new clip on an existing track with explicit start_bar/bars and seed. Write harmony and named sections
with edit_harmony first; inspect_project verifies the result. Recipe edits explicitly regenerate notes.
Performance edits use inspect_performance/set_performance and preserve authored notes, curves and recipes.

edit_clip moves/copies/splits/resizes by stable ID and absolute ticks; resizing preserves stored MIDI notes.
FreezeRecipe drops a recipe; BakePerformance explicitly writes performance into the score and curves.
edit_clip_curve reads/merges/replaces/clears authored bend or MIDI controllers; sustain is controller 64.
Reuse bend/CC gestures via list_patterns, save_pattern and apply_pattern (see tool_help).
Writes require the revision returned by the lane read. Controller values are 0..1; bend uses semitones.
edit_glissando draws a scale- or chord-step run on an instrument clip as one line (song bar/beat and MIDI pitch points, steps chord/key/white/black/chromatic or pitch classes); prefer chord or a 3..5-note pitch-class array over full 7-note key scales on minor-key dominants or high-legato ringing runs to avoid semitone clashes; its notes sound but read_notes shows them only after bake.
edit_timeline reads or edits tempo/meter points without moving existing notes.
Arrangement bar ranges start at 1. Only notes use bar/beat; clip, timeline and import positions are
absolute ticks (960 per quarter note), curve points are ticks from 0 relative to their clip.
Comments are notes pinned on a track's lane, inside a clip's piano roll, or on a mixer_graph node; inspect_project lists them with bar, beat and pitch (mixer ones with mixer_node instead).
They never sound. Before editing a passage, read its comments: a person's comment is their note or request for that place,
so follow it unless the current message says otherwise, and say when you could not. edit_comments adds a short comment where
a deliberate choice needs explaining or the user asks for one; never remove or rewrite the user's comments unless asked.

mixer_graph has one operation object with an action tag. Read first and copy stable node IDs.
set_strip changes only supplied gain_db/pan/mute/solo. set_outputs atomically replaces output destinations;
connect adds a unity post-fader output. add_output creates one with a level and tap; set_output edits one
named by source, target and pre_fader. There are no sends: a send is simply another output.
set_sidechain replaces or clears a sidechain. Add/remove/move/enable inserts and inspect/set their parameters
through this tool. All routing must remain a DAG. Parallel effects use bus branches.
Use automation for parameter curves. Static settings may be overridden by existing automation.

Choose a singer voice with list_voices/set_singer_voice and inspect_singer, by measured range where the
voices have one (measure_voice_range); write_lyrics then sing creates
a real take. Confirm take_state current before completion. A guide voice or stale take is unfinished.
Every song with words must carry the song-wide lyrics annotation (video captions and lyric sheets read it,
never the clips): write_lyrics writes it for the lines it sets; after editing sung notes or
lyrics any other way, write the lines with edit_lyrics write in the original kanji spelling. Notes carry only
kana, so edit_lyrics from_vocals can only add kana lines (it keeps lines already written that still fit). Before
finishing, inspect_project lyrics must cover every sung phrase; a song without it is unfinished.
Transcription estimates are drafts. Inspect and explicitly accept them; never invent notes from a filename.

Audio preview/export is not evidence of listening. inspect_audio/analyze measure levels and score data locally.
Deliver verified audio for human feedback; missing subjective feedback does not block delivery.
Compare the same range after a supported edit. After changing an instrument, remeasure its loudness.
Unless the user names other limits, deliver at the song's style level (-14 LUFS integrated when it names none)
under a -1 dBTP ceiling: after the last sound, note or fader change, call normalize_mix (its defaults are those)
and read what it measured; it can stop
short at fader/peak limits. New projects end the master in auris.fx.limiter; keep it last. render exports encoded
WAV, FLAC, MP3 or Ogg as a mix, stems or one file per section (into the workspace unless the user names a place); verify_render checks the actual file against requested loudness, peak and optional ending limits.
Treat FAIL as unfinished. Use read_report to page an immutable large report instead of repeating an edit.
Search documentation for application questions. Preserve unrelated score data and report incomplete work honestly.";

/// Shared live/saved guidance for choosing and verifying non-destructive articulations.
pub const PERFORMANCE_INSTRUCTIONS: &str = "\nFor a part's starting feel, apply a matching preset across tracks in ONE set_performance batch (edits: [{track, preset, settings?}, ...]) using the supplied performance_presets names, then tune individual clips without rewriting notes. Typed notes play exactly on the grid until a stage moves them.
For targeted playing-feel edits on an existing stack, inspect_performance first, set only the requested controls, then independently inspect_performance again.
Choose settings.pitch.glide_ms for a smooth continuous pitch connection. It follows the final performed notes: isolated notes must last at least 80 ms, the gap must be at most 60 ms and the interval at most 24 semitones. Gate, timing and overlaps can prevent a connection. Repeated pitches need no pitch movement.
For guitar strokes, settings.strum spreads simultaneous pitches; it cannot turn a single-note arpeggio into chord strokes while preserving the score.
Verify note_effects for strokes and pitch_effects for generated controller changes and the separate glide contribution. Read completeness, effectiveness and warnings, not just stored values. An incomplete measurement is unknown, not success or proof of no effect. Authored bends or another active gesture do not establish that glide contributed.
If a gesture has no effect, explain the reported conditions; do not silently rewrite notes, fill rests or change the instrument to force it. Preserve unrelated performance settings, notes, curves and recipes.
Compare the same short rendered range before and after when verifying audible response. Use local inspect_audio and performance diagnostics for this mechanical check. Read measured gap durations rather than guessing from beat labels. Controller changes do not establish that a hosted patch responds, and changed audio does not prove musical improvement. Never claim to have listened from measurements alone.\n";

/// Shared live/saved workflow for optional mechanical backing around authored parts.
pub const ACCOMPANIMENT_INSTRUCTIONS: &str = "\nWrite parts note by note with edit_notes or from generate_phrase takes you then edit. Reuse and develop explicitly authored motifs.
Use accompaniment only for plain chord comping/held chord pads, simple arpeggios or basic drum pulses. Do not delegate all backing to it; author specific voice leading and rhythmic interplay yourself.
When choosing or revising harmony, call suggest_harmony with request {melody_clips,start_bar,bars,mood,ending} using the actual motif clips. Mood is neutral/bright/dark/calm/driving/epic/dreamy/tense/funky; ending is settled/open. Compare its recommended and plain candidates, read per-bar melodic tensions and resolution reasons, and keep simple harmony when colour has no benefit. This read-only step returns harmony objects and a revision for explicit accompaniment regeneration; never apply a proposal just because it contains more extended chords. A score is a heuristic comparison, not evidence of better music. Split requests at meter/key changes.
Inspect the project, explicitly identify protected melody clip IDs and use separate configured backing tracks with written harmony.
Call accompaniment with expected_revision, protected_clips, foreground_clips and operation {kind:generate,parts:[{track,name,part,start_bar,bars,seed,settings}]}.
foreground_clips must be a nonempty subset of protected_clips: choose the actual melody, including hand-written or imported notes. These explicit sources shape chord/arpeggio spacing; inspect each returned adaptation status. Protection alone does not select a musical foreground. Written notes and loops are considered, not performance transforms or sound. Explicit rhythm patterns, driving chord density, sustained ambient textures, bass, pads and drums keep their pattern.
Use recipe controls only for that mechanical backing; use authored note arrays for expressive parts. Drum tracks need assigned sounds first.
For chord changes, operation {kind:regenerate,clips:[...],harmony:{start_bar,bars,key,chords}} changes harmony and only those generated backing clips in one edit; omit harmony after an independent harmony edit.
Keep returned IDs and recipes. Hand-edited or frozen backing requires separate explicit handling.
Split targets at meter/section boundaries; each target is limited to 256 quarter notes and the batch to 1024. Protected and unselected clips remain intact.
Rich chords (7th, sus4, diminished) should serve the motif and harmonic movement; do not impose a complexity quota.
Read compact clip/recipe summaries and inspect_audio on the same bars; structural success alone is not evidence of better music.\n";

/// Canonical session tools for live and saved execution.
pub mod live_agent;

/// Full-text search, topic catalog, and full-page reading over the documentation shipped with
/// this build.
pub mod search_documentation {
    /// The tool's name at every door.
    pub const NAME: &str = "search_documentation";
    /// The tool's model-facing description.
    pub const DESCRIPTION: &str = "Reads or searches embedded Auris Studio feature guides \
        (pass list=true for topics, topic=\"<name>\" to read a full guide, or query=\"...\" to \
        search).";

    /// A documentation lookup: list topics, read one topic page, or run a keyword search.
    #[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Args {
        /// Non-blank words or a short phrase to search across all embedded documentation.
        pub query: Option<String>,
        /// Set true to list all embedded documentation topics with one-line summaries.
        #[serde(default)]
        pub list: bool,
        /// Exact topic name (from `list` or `tool_help`'s `related_docs`) to read directly.
        pub topic: Option<String>,
        /// Zero-based line offset when paging a long `topic` document.
        #[serde(default)]
        pub offset: usize,
        /// Maximum passages for `query` (1..10, default 5) or lines for `topic` (10..200, default 120).
        pub limit: Option<usize>,
    }

    struct Document {
        topic: &'static str,
        path: &'static str,
        summary: &'static str,
        text: &'static str,
        /// Non-feature documents (changelog, readme, development, evaluation) rank below feature
        /// guides on keyword search so release notes never crowd out actionable how-to guides.
        is_guide: bool,
    }

    const DOCUMENTS: &[Document] = &[
        Document {
            topic: "performance",
            path: "docs/performance.md",
            summary: "Non-destructive performance stages (swing, gate, legato, interpretation, expression, strum, ghost notes, melodic pitch gestures) and presets.",
            text: include_str!("../../../docs/performance.md"),
            is_guide: true,
        },
        Document {
            topic: "named-techniques",
            path: "docs/named-techniques.md",
            summary: "Switching instrument techniques by name (Pizzicato, Slap, Harmonics, Arco, Tremolo) via inspect_instrument and set_instrument_params.",
            text: include_str!("../../../docs/named-techniques.md"),
            is_guide: true,
        },
        Document {
            topic: "note-ornaments",
            path: "docs/note-ornaments.md",
            summary: "Writing trills, tremolo, drum rolls, grace notes, and flams in edit_notes.",
            text: include_str!("../../../docs/note-ornaments.md"),
            is_guide: true,
        },
        Document {
            topic: "shaping-notes",
            path: "docs/shaping-notes.md",
            summary: "Shaping note velocity, gate, timing, ramps, arches, and grooves via edit_notes shape with preview.",
            text: include_str!("../../../docs/shaping-notes.md"),
            is_guide: true,
        },
        Document {
            topic: "independent-voices",
            path: "docs/independent-voices.md",
            summary: "Separating selected chord tones with edit_clip isolate_voice for single-voice / per-note pitch bends and CC expression.",
            text: include_str!("../../../docs/independent-voices.md"),
            is_guide: true,
        },
        Document {
            topic: "curve-generation",
            path: "docs/curve-generation.md",
            summary: "Generating smooth bend, CC, and automation curves with shared mathematical shapes (ramp, ease_in, ease_out, sine, triangle, square, walk).",
            text: include_str!("../../../docs/curve-generation.md"),
            is_guide: true,
        },
        Document {
            topic: "curve-patterns",
            path: "docs/curve-patterns.md",
            summary: "Listing, saving, and applying reusable pitch-bend and CC gesture patterns in edit_clip_curve.",
            text: include_str!("../../../docs/curve-patterns.md"),
            is_guide: true,
        },
        Document {
            topic: "mixer-graph",
            path: "docs/mixer-graph.md",
            summary: "Mixer strip routing, insert chains, shared return buses, sends, and sidechain compression.",
            text: include_str!("../../../docs/mixer-graph.md"),
            is_guide: true,
        },
        Document {
            topic: "electric-guitar",
            path: "docs/electric-guitar.md",
            summary: "Physical electric guitar dry pickup, auris.fx.guitar_amp, finger_noise, palm mutes, and cutting techniques.",
            text: include_str!("../../../docs/electric-guitar.md"),
            is_guide: true,
        },
        Document {
            topic: "physical-instruments",
            path: "docs/physical-instruments.md",
            summary: "Physical modeling instruments (strings, winds, brass, guitar, bass, harp, piano, mallet), parameters, and registers.",
            text: include_str!("../../../docs/physical-instruments.md"),
            is_guide: true,
        },
        Document {
            topic: "physical-choir",
            path: "docs/physical-choir.md",
            summary: "Physical choir vowels, voice counts, and expressive controls.",
            text: include_str!("../../../docs/physical-choir.md"),
            is_guide: true,
        },
        Document {
            topic: "drums",
            path: "docs/drums.md",
            summary: "Drum kits, roles, grooves, fills, and per-voice drum assignments.",
            text: include_str!("../../../docs/drums.md"),
            is_guide: true,
        },
        Document {
            topic: "piano-roll",
            path: "docs/piano-roll.md",
            summary: "Score notes, glissandos (including chord-tone steps), and piano-roll editing semantics.",
            text: include_str!("../../../docs/piano-roll.md"),
            is_guide: true,
        },
        Document {
            topic: "song-timeline",
            path: "docs/song-timeline.md",
            summary: "Tempo maps, time signatures, named sections, and song style settings.",
            text: include_str!("../../../docs/song-timeline.md"),
            is_guide: true,
        },
        Document {
            topic: "lyric-harness",
            path: "docs/lyric-harness.md",
            summary: "Japanese lyric alignment, mora counting, pitch accent, rhythm checks, and vocal workflow.",
            text: include_str!("../../../docs/lyric-harness.md"),
            is_guide: true,
        },
        Document {
            topic: "voicevox-pronunciation",
            path: "docs/voicevox-pronunciation.md",
            summary: "Japanese singing pronunciation, readings, long vowels, and VOICEVOX tips.",
            text: include_str!("../../../docs/voicevox-pronunciation.md"),
            is_guide: true,
        },
        Document {
            topic: "singing-backends",
            path: "docs/singing-backends.md",
            summary: "VOICEVOX, DiffSinger, and LeapSinger voice backends and range measurement.",
            text: include_str!("../../../docs/singing-backends.md"),
            is_guide: true,
        },
        Document {
            topic: "composition",
            path: "docs/composition.md",
            summary: "Built-in phrase composition presets, recipes, and harmony rules.",
            text: include_str!("../../../docs/composition.md"),
            is_guide: true,
        },
        Document {
            topic: "composition-techniques",
            path: "docs/composition-techniques.md",
            summary: "Musical phrasing, section contrast, arrangement, and mixing craft notes.",
            text: include_str!("../../../docs/composition-techniques.md"),
            is_guide: true,
        },
        Document {
            topic: "sound-design-techniques",
            path: "docs/sound-design-techniques.md",
            summary: "Physical reasoning and measurement workflow for sound effects and ambiences.",
            text: include_str!("../../../docs/sound-design-techniques.md"),
            is_guide: true,
        },
        Document {
            topic: "agent-accompaniment",
            path: "docs/agent-accompaniment.md",
            summary: "Generating accompaniment parts from a melody or harmony map.",
            text: include_str!("../../../docs/agent-accompaniment.md"),
            is_guide: true,
        },
        Document {
            topic: "agent-audio-assets",
            path: "docs/agent-audio-assets.md",
            summary: "Finding, measuring, importing, and cropping project audio assets.",
            text: include_str!("../../../docs/agent-audio-assets.md"),
            is_guide: true,
        },
        Document {
            topic: "agent-audio-delivery",
            path: "docs/agent-audio-delivery.md",
            summary: "Rendering mixes and stems, loudness verification, and delivery checks.",
            text: include_str!("../../../docs/agent-audio-delivery.md"),
            is_guide: true,
        },
        Document {
            topic: "agent-listening",
            path: "docs/agent-listening.md",
            summary: "Auditioning sections with listen and comparing revisions with compare_to.",
            text: include_str!("../../../docs/agent-listening.md"),
            is_guide: true,
        },
        Document {
            topic: "agent-script-tools",
            path: "docs/agent-script-tools.md",
            summary: "Registering and running reusable Python/JS script tools.",
            text: include_str!("../../../docs/agent-script-tools.md"),
            is_guide: true,
        },
        Document {
            topic: "music-analysis",
            path: "docs/music-analysis.md",
            summary: "Chord recognition, audio transcription, and structural analysis tools.",
            text: include_str!("../../../docs/music-analysis.md"),
            is_guide: true,
        },
        Document {
            topic: "agent-workflows",
            path: "docs/agent-workflows.md",
            summary: "End-to-end agent tool workflows and contracts.",
            text: include_str!("../../../docs/agent-workflows.md"),
            is_guide: true,
        },
        Document {
            topic: "features",
            path: "docs/features.md",
            summary: "Overview of Auris Studio desktop and audio features.",
            text: include_str!("../../../docs/features.md"),
            is_guide: true,
        },
        Document {
            topic: "development",
            path: "docs/development.md",
            summary: "Architecture and development conventions.",
            text: include_str!("../../../docs/development.md"),
            is_guide: false,
        },
        Document {
            topic: "evaluation",
            path: "docs/evaluation.md",
            summary: "Audio measurement and evaluation tooling.",
            text: include_str!("../../../docs/evaluation.md"),
            is_guide: false,
        },
        Document {
            topic: "readme",
            path: "README.md",
            summary: "Project overview and installation.",
            text: include_str!("../../../README.md"),
            is_guide: false,
        },
        Document {
            topic: "changelog",
            path: "CHANGELOG.md",
            summary: "Release history.",
            text: include_str!("../../../CHANGELOG.md"),
            is_guide: false,
        },
    ];

    /// Whether `topic` is a known embedded documentation topic name.
    pub fn has_topic(topic: &str) -> bool {
        DOCUMENTS.iter().any(|doc| doc.topic == topic)
    }

    const STOP_WORDS: &[&str] = &[
        "a", "an", "and", "are", "can", "do", "does", "for", "how", "i", "in", "is", "it", "of",
        "on", "the", "to", "what", "when", "where", "with",
    ];

    #[derive(Debug)]
    struct Match<'a> {
        score: usize,
        topic: Option<&'a str>,
        path: &'a str,
        heading: &'a str,
        passage: String,
    }

    /// Lists topics, reads a full topic page, or searches embedded documentation.
    pub fn run(args: &Args) -> Result<String, String> {
        if let Some(raw_topic) = args.topic.as_deref() {
            let needle = raw_topic.trim().to_lowercase();
            if needle.is_empty() {
                return Err(
                    "topic must be non-empty; pass list=true to see available topics".into(),
                );
            }
            let doc = DOCUMENTS
                .iter()
                .find(|doc| {
                    doc.topic == needle
                        || doc.path.eq_ignore_ascii_case(&needle)
                        || doc.path.trim_start_matches("docs/").trim_end_matches(".md") == needle
                })
                .ok_or_else(|| {
                    let available: Vec<&str> = DOCUMENTS.iter().map(|d| d.topic).collect();
                    format!(
                        "Unknown documentation topic `{raw_topic}`. Available topics: {}",
                        available.join(", ")
                    )
                })?;
            let lines: Vec<&str> = doc.text.lines().collect();
            let limit = args.limit.unwrap_or(120).clamp(10, 200);
            let start = args.offset.min(lines.len());
            let end = (start + limit).min(lines.len());
            let body = lines[start..end].join("\n");
            let mut answer = format!(
                "Topic: {} ({})\nLines {}-{} of {}:\n\n{}",
                doc.topic,
                doc.path,
                start + 1,
                end,
                lines.len(),
                body
            );
            if end < lines.len() {
                answer.push_str(&format!(
                    "\n\n(More available: call search_documentation with topic=\"{}\" and offset={})",
                    doc.topic, end
                ));
            }
            return Ok(answer);
        }

        if args.list || args.query.is_none() {
            let mut answer = String::from(
                "Available Auris Studio documentation topics (pass topic=\"<name>\" to read in full):\n",
            );
            for doc in DOCUMENTS {
                answer.push_str(&format!("- {}: {}\n", doc.topic, doc.summary));
            }
            return Ok(answer);
        }

        let query = args.query.as_deref().unwrap_or("").trim();
        if query.is_empty() {
            return Err("the documentation search needs a non-empty query".to_string());
        }
        let phrase = query.to_lowercase();
        let mut terms: Vec<String> = phrase
            .split(|character: char| {
                !character.is_alphanumeric() && character != '-' && character != '_'
            })
            .filter(|term| {
                !term.is_empty()
                    && (!term.is_ascii() || term.len() > 1)
                    && !STOP_WORDS.contains(term)
            })
            .map(String::from)
            .collect();
        terms.sort();
        terms.dedup();
        if terms.is_empty() {
            terms.push(phrase.clone());
        }

        let mut matches = Vec::new();
        let profiles = crate::styles::GENRES
            .iter()
            .chain(crate::styles::USAGES)
            .map(|(_, path, text)| (None, *path, None, *text, true));
        for (topic, path, summary, document, is_guide) in DOCUMENTS
            .iter()
            .map(|doc| {
                (
                    Some(doc.topic),
                    doc.path,
                    Some(doc.summary),
                    doc.text,
                    doc.is_guide,
                )
            })
            .chain(profiles)
        {
            if let (Some(topic_name), Some(summary_text)) = (topic, summary) {
                collect(
                    Some(topic_name),
                    path,
                    topic_name,
                    summary_text,
                    &phrase,
                    &terms,
                    is_guide,
                    &mut matches,
                );
            }
            let mut heading = "Overview";
            let mut paragraph = String::new();
            for line in document.lines().chain(std::iter::once("")) {
                if let Some(title) = line.trim_start().strip_prefix('#') {
                    collect(
                        topic,
                        path,
                        heading,
                        &paragraph,
                        &phrase,
                        &terms,
                        is_guide,
                        &mut matches,
                    );
                    paragraph.clear();
                    heading = title.trim_start_matches('#').trim();
                } else if line.trim().is_empty() {
                    collect(
                        topic,
                        path,
                        heading,
                        &paragraph,
                        &phrase,
                        &terms,
                        is_guide,
                        &mut matches,
                    );
                    paragraph.clear();
                } else {
                    if !paragraph.is_empty() {
                        paragraph.push('\n');
                    }
                    paragraph.push_str(line);
                }
            }
        }

        matches.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.path.cmp(right.path))
                .then_with(|| left.heading.cmp(right.heading))
        });
        matches.dedup_by(|left, right| {
            left.path == right.path
                && left.heading == right.heading
                && left.passage == right.passage
        });
        matches.truncate(args.limit.unwrap_or(5).clamp(1, 10));

        if matches.is_empty() {
            return Ok(format!(
                "No Auris Studio documentation matched `{query}`. Try fewer terms or pass list=true to browse all topics."
            ));
        }
        let mut answer = format!("Auris Studio documentation matches for `{query}`:\n");
        for (index, found) in matches.iter().enumerate() {
            let topic_note = found
                .topic
                .map(|t| format!(" [topic: {t}]"))
                .unwrap_or_default();
            answer.push_str(&format!(
                "\n{}. {} — {}{}\n{}\n",
                index + 1,
                found.path,
                found.heading,
                topic_note,
                found.passage
            ));
        }
        Ok(answer)
    }

    #[allow(clippy::too_many_arguments)]
    fn collect<'a>(
        topic: Option<&'a str>,
        path: &'a str,
        heading: &'a str,
        paragraph: &str,
        phrase: &str,
        terms: &[String],
        is_guide: bool,
        matches: &mut Vec<Match<'a>>,
    ) {
        let passage = paragraph.trim();
        if passage.is_empty() {
            return;
        }
        let heading_lower = heading.to_lowercase();
        let passage_lower = passage.to_lowercase();
        let mut score = usize::from(heading_lower == phrase) * 200
            + usize::from(heading_lower.contains(phrase)) * 120
            + usize::from(passage_lower.contains(phrase)) * 80;
        let mut matched_terms = 0;
        for term in terms {
            let in_heading = heading_lower.matches(term).count().min(3);
            let in_passage = passage_lower.matches(term).count().min(5);
            if in_heading + in_passage > 0 {
                matched_terms += 1;
                score += in_heading * 20 + in_passage * 4;
            }
        }
        let needed = terms.len().div_ceil(2);
        if matched_terms < needed {
            return;
        }
        score += matched_terms * 25 + usize::from(matched_terms == terms.len()) * 40;
        if is_guide {
            score += 40;
        } else {
            score /= 3;
        }
        matches.push(Match {
            score,
            topic,
            path,
            heading,
            passage: shorten(passage, 900),
        });
    }

    fn shorten(text: &str, limit: usize) -> String {
        let mut shortened: String = text.chars().take(limit).collect();
        if text.chars().count() > limit {
            shortened.push('…');
        }
        shortened
    }
}

/// Listening, as numbers.
pub mod analyze {
    use super::*;

    /// The tool's name at every door.
    pub const NAME: &str = "analyze";
    /// The tool's model-facing description.
    pub const DESCRIPTION: &str = "Listens to a project and reports what it measured, changing \
        nothing: length, integrated loudness and peaks for the whole mix, the same per named \
        section — the piece's dynamic arc as numbers — and, with `per_track`, each track alone. \
        This is the ears of the improve loop: render, analyze, edit the spec or rewrite one \
        clip, and ask again. Large results return an immutable report_id snapshot; use read_report for details instead of repeating analysis or edits.";

    /// Arguments to `analyze`.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    pub struct Args {
        /// The project to listen to — an absolute path to a `.auris` file.
        pub project: String,
        /// Also measure every track alone, through the buses it feeds. Costs one render per
        /// track, so ask only when the question is about the balance.
        #[serde(default)]
        pub per_track: bool,
    }

    /// Open, listen, report.
    pub fn run(args: &Args) -> Result<String, String> {
        let mut session = headless()?;
        let missing = session
            .open(&resolve_project(&args.project)?)
            .map_err(|error| error.to_string())?;
        let report = session
            .analyze(args.per_track)
            .map_err(|error| error.to_string())?;

        let mut text = String::new();
        // A missing SoundFont is said once per track it silences, below, with every other
        // reason a part has no sound; here it would only be said twice.
        for asset in missing
            .iter()
            .filter(|asset| asset.kind == auris_session::MissingAssetKind::Audio)
        {
            text.push_str(&format!(
                "Note: the audio file {} is missing; its track rendered silent.\n",
                asset.path.display()
            ));
        }
        for track in session.silent_tracks() {
            text.push_str(&format!(
                "Note: {}; it has notes but rendered silent.\n",
                track.describe()
            ));
        }
        text.push_str(&analysis_text(&report));
        reports::publish_text(text.trim_end().to_string())
    }
}

/// One section, held at a level.
pub mod section_gain {
    use super::*;

    /// The tool's name at every door.
    pub const NAME: &str = "section_gain";
    /// The tool's model-facing description.
    pub const DESCRIPTION: &str = "Holds a track's gain at a level across one named section — \
        dynamics without rewriting a note. Omit `track` for the master; the section is addressed \
        by the label `analyze` shows, every occurrence unless `instance` picks one. Writes gain \
        automation with short ramps at the edges: the fader keeps ruling outside the stretch, \
        and holds on different sections compose. `clear: true` removes the track's whole gain \
        lane instead, giving the fader back everywhere. The change is saved. The master fader \
        sits after the master chain, so a boost there is not limited and can clip — widen \
        contrast by holding the louder sections down instead. Use gain_delta_db instead of gain_db to offset the existing envelope; automation reads it back.";

    /// Arguments to `section_gain`.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Args {
        /// The project to change — an absolute path to a `.auris` file.
        pub project: String,
        /// Stable numeric track ID from inspect_project; omit for the master.
        pub track: Option<u64>,
        /// The section to hold, by label as `analyze` shows it.
        pub section: Option<String>,
        /// Which occurrence of the label, counting from 1 — every one when left out.
        pub instance: Option<usize>,
        /// The level to hold in decibels, within the session's native gain bounds.
        pub gain_db: Option<f32>,
        /// Relative dB change to the existing envelope; preserves its shape. Use instead of gain_db.
        pub gain_delta_db: Option<f32>,
        /// Remove the track's gain lane instead, giving the fader back everywhere.
        #[serde(default)]
        pub clear: bool,
    }

    /// Holds the span — or takes the whole lane back.
    pub fn run(args: &Args) -> Result<String, String> {
        if (args.gain_db.is_some() && args.gain_delta_db.is_some())
            || (args.clear && (args.gain_db.is_some() || args.gain_delta_db.is_some()))
        {
            return Err("choose gain_db, gain_delta_db or clear, not a combination".into());
        }
        let mut session = opened(&args.project)?;
        let strip = args.track.map(TrackId);
        let target = match strip {
            Some(id) => ParamTarget::TrackGain(id),
            None => ParamTarget::MasterGain,
        };
        let label = strip.map_or_else(|| "master".to_owned(), |id| format!("track {}", id.0));
        let descriptor = session
            .descriptor_for(target)
            .ok_or("Unknown track ID; read inspect_project")?;

        if args.clear {
            if !session.clear_automation(target) {
                return Err(format!("nothing is automated on '{label}'"));
            }
            save_from_tool(&mut session)?;
            return Ok(format!(
                "The gain lane on '{}' is gone; the fader rules everywhere again. Saved.",
                label
            ));
        }
        let Some(label) = &args.section else {
            return Err("pass `section` and `gain_db`, or clear: true".into());
        };
        let Some(gain) = args.gain_db.or(args.gain_delta_db) else {
            return Err(
                "pass gain_db for an absolute level, or gain_delta_db for a relative change".into(),
            );
        };
        if !gain.is_finite()
            || (args.gain_db.is_some() && !(descriptor.min..=descriptor.max).contains(&gain))
        {
            return Err(format!(
                "gain_db must be within {}..{} dB; gain_delta_db must be finite",
                descriptor.min, descriptor.max
            ));
        }

        let spans: Vec<(Ticks, Ticks, String, usize, u32, u32)> = {
            let project = session.project();
            let end = project.end_tick();
            let all = project.sections.spans_in(Ticks::ZERO, end);
            if all.is_empty() {
                return Err("this project has no named sections to hold".into());
            }
            let chosen: Vec<_> = all
                .iter()
                .filter(|span| span.label.eq_ignore_ascii_case(label))
                .filter(|span| args.instance.is_none_or(|wanted| span.instance == wanted))
                .map(|span| {
                    (
                        span.start,
                        span.end,
                        span.label.clone(),
                        span.instance,
                        project.signatures.bar_of(span.start),
                        project.signatures.bar_of((span.end - Ticks(1)).max_zero()),
                    )
                })
                .collect();
            if chosen.is_empty() {
                let known: Vec<String> = all
                    .iter()
                    .map(|span| match span.instance {
                        1 => span.label.clone(),
                        instance => format!("{} ({instance})", span.label),
                    })
                    .collect();
                return Err(format!(
                    "no section answers to '{label}' — this song has: {}",
                    known.join(", ")
                ));
            }
            chosen
        };

        let mut text = String::new();
        for (start, end, label, instance, first_bar, last_bar) in &spans {
            if args.gain_delta_db.is_some() {
                if !session.offset_gain_range(target, *start, *end, gain) {
                    return Err("relative gain would exceed the gain limits or the range is invalid; no changes were saved".into());
                }
            } else {
                session.hold_automation(target, *start, *end, gain);
            }
            let which = match instance {
                1 => label.clone(),
                instance => format!("{label} ({instance})"),
            };
            let operation = if args.gain_delta_db.is_some() {
                "offset by"
            } else {
                "held at"
            };
            text.push_str(&format!(
                "{which} bars {first_bar}-{last_bar}: '{}' {operation} {gain:+.1} dB.\n",
                strip.map_or_else(|| "master".to_owned(), |id| format!("track {}", id.0))
            ));
        }
        save_from_tool(&mut session)?;
        text.push_str(
            "The fader keeps ruling outside the stretch. Saved — `analyze` will show the arc.",
        );
        // The trap the first model to use this tool walked straight into: the master fader
        // sits after the limiter, so a boost there is a boost nothing catches.
        if strip.is_none() && gain > 0.0 {
            text.push_str(
                "\nNote: the master fader sits after the master chain, so this boost is not \
                 limited — if `analyze` now shows peaks above 0 dBFS, hold the louder sections \
                 down instead.",
            );
        }
        Ok(text)
    }
}

/// Keeping a progression under a name.
pub mod teach_progression {
    use super::*;

    /// The tool's name at every door.
    pub const NAME: &str = "teach_progression";
    /// The tool's model-facing description.
    pub const DESCRIPTION: &str = "Keeps a chord progression under a name on this machine. It \
        then shows up in `list_progressions` and the desktop picker; a specification still \
        writes the chords out in full — only the built-in catalogue is quotable as `@name`, so \
        a document stays portable.";

    /// Arguments to `teach_progression`.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    pub struct Args {
        /// The name to keep the progression under.
        pub name: String,
        /// The chords, as bars of roman numerals — e.g. `| i | bVII | IVmaj7 | v7 |`.
        pub chords: String,
        /// Which mode the numerals are written against: "major" or "minor". Left out, the
        /// progression is read against whatever key a song is in.
        pub mode: Option<String>,
    }

    /// Parses the chart and keeps it in the book.
    pub fn run(args: &Args) -> Result<String, String> {
        let chart = Chart::parse(&args.chords).ok_or_else(|| {
            format!(
                "could not read '{}' as chords — write bars of roman numerals, like \
                 \"| i | bVII | IVmaj7 | v7 |\"",
                args.chords
            )
        })?;
        let mode = match args.mode.as_deref() {
            None => None,
            Some("major") => Some(ChartMode::Major),
            Some("minor") => Some(ChartMode::Minor),
            Some(other) => {
                return Err(format!("mode is \"major\" or \"minor\", not \"{other}\""));
            }
        };
        if !auris_session::progressions::ProgressionBook::keep_saved(&args.name, &chart, mode)
            .map_err(|error| error.to_string())?
        {
            return Err(format!(
                "'{}' cannot be kept under that name — it is empty, or the built-in catalogue \
                 already uses it",
                args.name
            ));
        }
        Ok(format!(
            "Kept '{}' — {chart}. It now shows in `list_progressions` on this machine; a \
             specification still writes the chords out in full, which is what keeps a document \
             portable.",
            args.name
        ))
    }
}

/// Forgetting a kept progression.
pub mod forget_progression {
    /// The tool's name at every door.
    pub const NAME: &str = "forget_progression";
    /// The tool's model-facing description.
    pub const DESCRIPTION: &str = "Forgets a progression kept with `teach_progression`, by name.";

    /// Arguments to `forget_progression`.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    pub struct Args {
        /// The kept progression to forget, by name.
        pub name: String,
    }

    /// Drops the entry and saves the book.
    pub fn run(args: &Args) -> Result<String, String> {
        if !auris_session::progressions::ProgressionBook::forget_saved(&args.name)
            .map_err(|error| error.to_string())?
        {
            return Err(format!("nothing is kept under '{}'", args.name));
        }
        Ok(format!("Forgot '{}'.", args.name))
    }
}

/// The quotable progressions.
pub mod list_progressions {
    /// The tool's name at every door.
    pub const NAME: &str = "list_progressions";
    /// The tool's model-facing description.
    pub const DESCRIPTION: &str = "Lists the chord progressions a specification can quote by \
        name, with the chords each one plays.";

    /// The catalogue, and what this machine has been taught.
    pub fn run() -> String {
        let mut text =
            String::from("Progressions a spec quotes by name, as `chords = \"@name\"`:\n");
        for entry in auris_session::prelude::progression_catalog() {
            text.push_str(&format!("  @{:<14} {}\n", entry.name, entry.description));
            text.push_str(&format!("  {:<15} {}\n", "", entry.chart));
        }
        // The ones this installation has been taught, listed apart because the difference
        // matters: a document saying `@axis` is portable, one quoting a kept name needs the
        // same catalogue.
        let book = auris_session::progressions::ProgressionBook::load();
        if !book.entries().is_empty() {
            text.push_str("Kept on this machine only — quote the chords, not the name:\n");
            for entry in book.entries() {
                text.push_str(&format!("  {:<15} {}\n", entry.name, entry.chart));
            }
        }
        text.trim_end().to_string()
    }
}

/// A band, written under a melody.
pub mod accompany {
    use super::*;

    /// The tool's wire name.
    pub const NAME: &str = "accompany";
    /// The tool's model-facing description.
    pub const DESCRIPTION: &str = "Reads a melody clip and writes a key, a chord progression \
        and backing tracks under it — the melody-first way around: place the tune with \
        `edit_notes`, then derive the band. The melody itself is not touched. `parts` picks \
        the band (bass, chords and drums when left out); the harmony it writes is a first \
        draft to argue with — `edit_recipe` re-derives any part after a correction. The \
        change is saved.";

    /// Arguments to `accompany`.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Args {
        /// The project to change — an absolute path to a `.auris` file.
        pub project: String,
        /// Stable numeric melody clip ID from inspect_project.
        pub clip: u64,
        /// The parts to write: lead, chords, pad, arp, bass, drums, kick, snare or hat.
        /// Bass, chords and drums when left out.
        pub parts: Option<Vec<String>>,
        /// The first part's seed; the rest count up from it. Drawn at random when left out,
        /// and reported.
        pub seed: Option<u64>,
    }

    /// Writes the band, and saves.
    pub fn run(args: &Args) -> Result<String, String> {
        let parts: Vec<ClipPreset> = match &args.parts {
            None => auris_session::DEFAULT_PARTS.to_vec(),
            Some(named) => named
                .iter()
                .map(|name| {
                    ClipPreset::parse(name).ok_or_else(|| {
                        let all: Vec<&str> =
                            ClipPreset::ALL.iter().map(|preset| preset.name()).collect();
                        format!(
                            "no part is called '{name}' — the parts are: {}",
                            all.join(", ")
                        )
                    })
                })
                .collect::<Result<_, _>>()?,
        };
        let mut session = opened(&args.project)?;
        let id = ClipId(args.clip);
        let seed = args.seed.unwrap_or_else(|| session.fresh_seed());
        let report = session
            .accompany(id, &parts, seed)
            .map_err(|error| error.to_string())?;
        save_from_tool(&mut session)?;

        let band: Vec<String> = report
            .parts
            .iter()
            .filter_map(|part| {
                session
                    .project()
                    .track(*part)
                    .map(|track| track.name.clone())
            })
            .collect();
        let mut text = format!(
            "Read the melody in {} — {} bars — and wrote {} chords under it. Key: {}. \
             Band: {} ({} notes between them), seed {} counting up part by part. Saved.",
            args.clip,
            report.bars,
            report.chords,
            report.key.to_text(),
            band.join(", "),
            report.notes,
            seed,
        );
        if report.substituted {
            text.push_str(
                "\nNote: the General MIDI library is not installed, so the band plays the \
                 built-in oscillators.",
            );
        }
        text.push_str(
            "\nThe key and chords are written into the song — a wrong guess is corrected by \
             ear: `analyze`, then `edit_recipe` on any part after fixing what it follows.",
        );
        Ok(text)
    }
}

/// Saves one headless edit only after this request wins its cancellation/commit race.
fn save_from_tool(session: &mut Session) -> Result<(), String> {
    cancellation::begin_commit()?;
    session.save_from_tool().map_err(|error| error.to_string())
}

/// A session with no audio device and no GPU, with the shipped SoundFonts.
///
/// Loads the same font library used by the desktop application.
fn headless() -> Result<Session, String> {
    cancellation::check()?;
    let mut options = SessionOptions::headless()
        .with_shipped_fonts(true)
        .with_soundfont_library(auris_session::config_dir().join("soundfonts.json"))
        // The window's preset picker and this door keep one shared book of performance presets.
        .with_performance_presets(auris_session::performance_presets::PerformancePresetBook::path())
        .with_shipped_dictionary(true)
        // A new project made here is the window's new project, limiter and all.
        .with_master_limiter(true)
        // The plugin folders the window uses, so a project opened here loads the same
        // plugins and no others.
        .with_plugin_paths(auris_session::Settings::load().plugin_paths);
    if cfg!(test) {
        options.soundfont_library = None;
        options.performance_presets = None;
    }
    Session::new(options).map_err(|error| error.to_string())
}

/// The project file a path means: absolute, and reaching inside the folder a project becomes.
///
/// Models hand back the path they asked `compose` for — `GemmaTake.auris` — where the file
/// really went to `GemmaTake/GemmaTake.auris`, because saving nests a project in a folder of
/// its own. The convention is one-to-one, so rather than teach it as an error, every tool
/// that opens a project walks it: absolutise (a relative path is resolved against wherever
/// the host process happens to be), and when the file is not there, look one folder down
/// under its own name. A path found neither way is refused with the absolute form, so the
/// caller learns what its relative path actually meant.
pub fn resolve_project(path: &str) -> Result<PathBuf, String> {
    if path.starts_with("p:") && !Path::new(path).is_absolute() {
        return project_handles::resolve(path);
    }
    let absolute = std::path::absolute(Path::new(path)).map_err(|error| error.to_string())?;
    if absolute.exists() {
        return Ok(absolute);
    }
    if let (Some(parent), Some(stem), Some(name)) = (
        absolute.parent(),
        absolute.file_stem(),
        absolute.file_name(),
    ) {
        let nested = parent.join(stem).join(name);
        if nested.exists() {
            return Ok(nested);
        }
    }
    Err(format!("file not found: {}", absolute.display()))
}

/// A headless session with `path`'s project already open.
///
/// For the tools that read and adjust rather than render: they have no use for the list of
/// missing audio files, because nothing here plays.
fn opened(path: &str) -> Result<Session, String> {
    let mut session = headless()?;
    session
        .open(&resolve_project(path)?)
        .map_err(|error| error.to_string())?;
    cancellation::check()?;
    Ok(session)
}

/// One loudness, spelt for a reader — a part that made no sound says so.
fn lufs_text(lufs: Option<f32>) -> String {
    lufs.map_or_else(|| "silent".to_string(), |lufs| format!("{lufs:.1} LUFS"))
}

/// [`auris_session::MixAnalysis`], laid out as the tables a reader scans.
fn analysis_text(report: &auris_session::MixAnalysis) -> String {
    let mut text = format!(
        "The mix — {}, {}, peak {:.1} dBFS (true peak {:.1}).\n",
        Seconds(report.seconds).format_clock(),
        lufs_text(report.lufs),
        report.peak_db,
        report.true_peak_db,
    );
    // Said out loud rather than left as a sign flip a reader must catch: past this point the
    // numbers are not louder, they are broken.
    if report.peak_db > 0.0 || report.true_peak_db > 0.0 {
        text.push_str(
            "Note: peaks above 0 dBFS CLIP in a rendered file — bring the level down until \
             the peak is negative before trusting anything else here.\n",
        );
    }
    if !report.sections.is_empty() {
        text.push_str("By section:\n");
        for section in &report.sections {
            // The second chorus is named as the second, because the two differing is usually
            // the very question being asked.
            let label = match section.instance {
                1 => section.label.clone(),
                instance => format!("{} ({instance})", section.label),
            };
            text.push_str(&format!(
                "  {:<14} bars {:>3}-{:<3}  {:>11}  peak {:.1} dBFS\n",
                label,
                section.start_bar,
                section.end_bar,
                lufs_text(section.lufs),
                section.peak_db,
            ));
        }
    }
    if !report.tracks.is_empty() {
        text.push_str("Each track alone, through its buses:\n");
        for track in &report.tracks {
            text.push_str(&format!(
                "  {:<14} {:>11}\n",
                track.name,
                lufs_text(track.lufs)
            ));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documentation_search_finds_a_named_feature_and_limits_its_answer() {
        let answer = search_documentation::run(&search_documentation::Args {
            query: Some("Dragging files in".to_string()),
            limit: Some(2),
            ..Default::default()
        })
        .unwrap();
        assert!(answer.contains("docs/features.md"), "{answer}");
        assert!(answer.contains("Dragging files in"), "{answer}");
        assert!(
            !answer.contains("\n3. "),
            "the requested limit is observed: {answer}"
        );
    }

    #[test]
    fn documentation_lists_topics_and_reads_a_full_feature_guide() {
        let listing = search_documentation::run(&search_documentation::Args {
            list: true,
            ..Default::default()
        })
        .unwrap();
        for topic in [
            "performance",
            "named-techniques",
            "note-ornaments",
            "shaping-notes",
            "independent-voices",
            "curve-generation",
            "curve-patterns",
        ] {
            assert!(listing.contains(&format!("- {topic}:")), "{listing}");
        }
        let guide = search_documentation::run(&search_documentation::Args {
            topic: Some("note-ornaments".into()),
            ..Default::default()
        })
        .unwrap();
        assert!(guide.contains("\"kind\":\"ornament\""), "{guide}");
        assert!(guide.contains("flam"), "{guide}");

        // Feature guides must outrank CHANGELOG.md on practical agent queries.
        let bend = search_documentation::run(&search_documentation::Args {
            query: Some("per-note bend".into()),
            limit: Some(1),
            ..Default::default()
        })
        .unwrap();
        assert!(bend.contains("docs/independent-voices.md"), "{bend}");

        let pizz = search_documentation::run(&search_documentation::Args {
            query: Some("pizzicato".into()),
            limit: Some(3),
            ..Default::default()
        })
        .unwrap();
        assert!(pizz.contains("docs/named-techniques.md"), "{pizz}");
        assert!(!pizz.contains("CHANGELOG.md"), "{pizz}");
    }

    #[test]
    fn every_technique_the_sound_design_skill_names_is_a_heading_search_finds() {
        const SKILL: &str = include_str!("../../../skills/auris-sound-design/SKILL.md");
        technique_indexes_resolve("the skill", SKILL);
        technique_indexes_resolve("/sfx", sound_design_workflow::INSTRUCTIONS);
    }

    /// Every name a `Techniques: ` index in `text` lists is a heading of the sound design page
    /// that a search for it answers first, and every heading of that page is in an index.
    fn technique_indexes_resolve(source: &str, text: &str) {
        const TECHNIQUES: &str = include_str!("../../../docs/sound-design-techniques.md");
        let headings: Vec<&str> = TECHNIQUES
            .lines()
            .filter_map(|line| line.strip_prefix("### "))
            .collect();
        let names: Vec<&str> = text
            .lines()
            .filter_map(|line| line.split_once("Techniques: ").map(|(_, index)| index))
            .flat_map(|index| index.trim_end_matches('.').split("; "))
            .collect();
        assert!(names.len() >= 20, "{source}: {names:?}");
        let mut lost = Vec::new();
        for name in &names {
            assert!(
                headings.contains(name),
                "{source} names {name:?}, not a heading"
            );
            let answer = search_documentation::run(&search_documentation::Args {
                query: Some((*name).to_string()),
                limit: Some(1),
                ..Default::default()
            })
            .unwrap();
            if !answer.contains(&format!("docs/sound-design-techniques.md — {name}")) {
                lost.push(*name);
            }
        }
        assert!(
            lost.is_empty(),
            "search answers another page first for {lost:?}"
        );
        for heading in &headings {
            assert!(
                names.contains(heading),
                "{heading:?} is in no index of {source}"
            );
        }
    }

    #[test]
    fn documentation_search_refuses_an_empty_query() {
        let error = search_documentation::run(&search_documentation::Args {
            query: Some("  ".to_string()),
            ..Default::default()
        })
        .unwrap_err();
        assert!(error.contains("non-empty"), "{error}");
    }

    #[test]
    fn the_progression_list_answers_with_real_entries() {
        assert!(list_progressions::run().contains("@axis"));
    }

    #[test]
    fn bad_chords_and_bad_modes_are_refused_with_directions() {
        // Neither reaches the book, so nothing on the machine changes under a test.
        let unreadable = teach_progression::run(&teach_progression::Args {
            name: "test".to_string(),
            chords: "definitely not chords !!".to_string(),
            mode: None,
        })
        .unwrap_err();
        assert!(unreadable.contains("roman numerals"), "{unreadable}");
        let sideways = teach_progression::run(&teach_progression::Args {
            name: "test".to_string(),
            chords: "| i | iv |".to_string(),
            mode: Some("sideways".to_string()),
        })
        .unwrap_err();
        assert!(sideways.contains("major"), "{sideways}");
    }
}

/// Model-facing audio inspection images and captions.
pub mod audio_inspection;
mod axes;
pub mod modulation;
pub mod palette;
