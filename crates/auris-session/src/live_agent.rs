//! Canonical session commands shared by saved-file and live agents.

use crate::{Session, prelude::*};
pub mod automation;
pub mod comments;
pub mod curve_generator;
pub mod document_editing;
pub mod dynamics;
pub mod file_jobs;
pub mod glissando;
pub mod harmony_suggestions;
mod jobs;
pub mod layers;
mod lint;
pub mod lyric_annotation;
pub mod recipes;
pub mod vocal_editing;
pub use jobs::{AgentJob, AgentResult, AgentStep};
mod harmony;
pub mod note_editing;
pub mod note_shape;
pub mod performance;

/// Read or reverse one complete live agent request using the session's ordinary history.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum HistoryOperation {
    /// Inspect bounded entries and the current numeric revision.
    Read,
    /// Reverse the latest uninterrupted agent request.
    Undo {
        /// Exact available_group from history.undo.
        group: u64,
        /// Numeric revision returned by history, not the note content hash.
        expected_revision: u64,
    },
    /// Reapply the latest uninterrupted agent request.
    Redo {
        /// Exact available_group from history.redo.
        group: u64,
        /// Numeric revision returned by history.
        expected_revision: u64,
    },
    /// Return to the end of an undone branch as one new Undo step.
    Branch {
        /// An id from history.branches.
        id: u64,
        /// Numeric revision returned by history.
        expected_revision: u64,
    },
}
mod vocals;
pub use vocals::{VocalJob, VocalResult, VocalStep};
/// The line a [`Command::ReportStatus`] shows: one line, whitespace collapsed, 1-80 characters.
///
/// The host draws it on a single row, so a line break or a paragraph would be cut off where the
/// user cannot see it; refusing says so to the model instead.
pub fn report_status(status: &str) -> Result<String, String> {
    let line = status.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.chars().count() {
        0 => Err("status needs a short line of text".into()),
        1..=80 => Ok(line),
        _ => Err("status is limited to 80 characters; say only the step you are on".into()),
    }
}

fn lint_limit() -> usize {
    32
}

fn sound_search_limit() -> usize {
    10
}

/// Adds `loop_end_tick` to a clip summary when the clip repeats past its own end.
///
/// Left off an unlooped clip so the common case costs a model nothing to read; present, it is the
/// absolute tick where the repeats stop, which is the value `edit_clip`'s `loop` takes back.
/// How far before `start_bar` a clip opened with `pickup_beats` begins.
///
/// The beat is that of the bar before, the bar the pickup is sung in, and the pickup is at most
/// that whole bar: a longer lead-in is a clip that starts a bar earlier.
fn clip_pickup(
    signatures: &SignatureMap,
    start_bar: u32,
    pickup_beats: Option<f64>,
) -> Result<Ticks, String> {
    let Some(beats) = pickup_beats else {
        return Ok(Ticks::ZERO);
    };
    if start_bar < 2 {
        return Err("pickup_beats needs a bar before start_bar, and bar 1 has none".into());
    }
    let before = signatures.signature_at(signatures.bar_start(start_bar - 1));
    let pickup = Ticks((beats * before.ticks_per_beat().raw() as f64).round() as i64);
    if !(beats > 0.0 && pickup <= before.ticks_per_bar()) {
        return Err(format!(
            "Use pickup_beats above 0 and at most {}, one bar of the meter before start_bar",
            before.numerator
        ));
    }
    Ok(pickup)
}

/// Last verified stopping point for repeated agent calls on the same document.
pub(crate) struct SettledMix {
    revision: u64,
    target: f32,
    ceiling: f32,
    lufs: f32,
    peak: f32,
}

impl SettledMix {
    fn matches(&self, revision: u64, target: f32, ceiling: f32) -> bool {
        self.revision == revision && self.target == target && self.ceiling == ceiling
    }
}

/// What `normalize_mix` adds to its answer when the target it was given is one the song's
/// style does not hold: `verify_render` and the linter judge the mix by the style's range, so a
/// mix normalized to a level outside it reaches the level asked for and still fails.
pub(crate) fn off_style_target(named: Option<f32>, style: Option<(f32, f32)>) -> Option<String> {
    let (named, (low, high)) = (named?, style?);
    crate::lint::off_target(named, (low, high))?;
    Some(format!(
        " The target named, {named:.1} LUFS, is outside this style's {low:.0} to {high:.0} LUFS, which verify_render and lint_project hold the mix to; omit target_lufs to aim at the middle of it."
    ))
}

pub(crate) fn normalization_reply(
    target_lufs: f32,
    ceiling_db: f32,
    offset: f32,
    limited: bool,
    before: (Option<f32>, f32),
    after: (Option<f32>, f32),
    off_style: &str,
) -> String {
    let reached = after.0.unwrap_or(f32::NEG_INFINITY);
    let stage = match (limited, target_lufs - reached > 1.0) {
        (true, _) => " The master limiter holds the ceiling.",
        (false, true) => {
            " The master chain has no limiter, so the loudest peak stopped the lift; insert auris.fx.limiter last on the master with mixer_graph and normalize again."
        }
        (false, false) => "",
    };
    format!(
        "Moved source faders {:+.2} dB. Mix {:.1} -> {:.1} LUFS; true peak {:.1} -> {:.1} dBTP. Target {:.1} LUFS, ceiling {:.1} dBTP.{stage}{off_style} Inspect_audio again before judging the sound.",
        offset,
        before.0.unwrap_or(f32::NEG_INFINITY),
        reached,
        before.1,
        after.1,
        target_lufs,
        ceiling_db
    )
}

fn with_loop_end(
    mut summary: serde_json::Value,
    start: Ticks,
    content: Ticks,
    sounding: Ticks,
) -> serde_json::Value {
    if sounding > content {
        summary["loop_end_tick"] = (start + sounding).raw().into();
    }
    summary
}

fn mixer_summary(mixer: &auris_core::project::MixerStrip) -> serde_json::Value {
    serde_json::json!({
        "gain_db":mixer.gain_db, "pan":mixer.pan,
        "mute":mixer.mute, "solo":mixer.solo,
        "effects":mixer.effects.iter().map(|slot| serde_json::json!({
            "id":slot.id, "effect_id":slot.effect_id, "enabled":slot.enabled
        })).collect::<Vec<_>>()
    })
}

/// One empty clip created alongside a track in [`Command::SetupTracks`].
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveSetupClip {
    /// Exact clip name; must contain non-whitespace text.
    #[schemars(length(min = 1, max = 160))]
    pub name: String,
    /// First bar, starting at 1.
    #[schemars(range(min = 1))]
    pub start_bar: u32,
    /// Duration in bars, 1..1024.
    #[schemars(range(min = 1, max = 1024))]
    pub bars: u32,
    /// Optional pickup beats before start_bar, in the meter's beat.
    #[serde(default)]
    pub pickup_beats: Option<f64>,
}

/// One drum-role key mapping passed inside [`LiveSetupTrack`].
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveDrumAssignment {
    /// kick, snare, closed_hat, open_hat, crash or tom.
    #[schemars(extend("enum"=["kick","snare","closed_hat","open_hat","crash","tom"]))]
    pub role: String,
    /// MIDI key 0..127.
    #[schemars(range(max = 127))]
    pub note: u8,
}

// Both workshop composers supplied a role-to-key map when setting up a noise
// drum. Keep the list as the canonical wire format and validate both through
// the same atomic setup command.
fn drum_assignments_input<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<LiveDrumAssignment>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Input {
        List(Vec<LiveDrumAssignment>),
        ByRole(std::collections::BTreeMap<String, u8>),
    }
    match <Input as serde::Deserialize>::deserialize(deserializer)? {
        Input::List(items) => Ok(items),
        Input::ByRole(map) => Ok(map
            .into_iter()
            .map(|(role, note)| LiveDrumAssignment { role, note })
            .collect()),
    }
}

/// One track created by [`Command::SetupTracks`].
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveSetupTrack {
    /// Nonempty track name.
    #[schemars(length(min = 1, max = 160))]
    pub name: String,
    /// One string: instrument, drum, singer, audio or bus.
    pub kind: TrackKind,
    /// Optional exact sound_id from search_instruments (instrument or drum tracks only).
    #[serde(default)]
    pub sound_id: Option<String>,
    /// Drum tracks only. Supply a list of role and note pairs, e.g. [{"role":"kick","note":36}].
    #[serde(default, deserialize_with = "drum_assignments_input")]
    #[schemars(with = "Vec<LiveDrumAssignment>", length(max = 12))]
    pub drum_assignments: Vec<LiveDrumAssignment>,
    /// Optional initial empty MIDI clips on this track (instrument, drum or singer tracks only).
    #[serde(default)]
    #[schemars(length(max = 16))]
    pub clips: Vec<LiveSetupClip>,
}

/// One section entry in [`Command::SetHarmony`].
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HarmonySectionSpec {
    /// First bar, 1-based.
    #[schemars(range(min = 1))]
    pub start_bar: u32,
    /// Duration in bars, 1..4096.
    #[schemars(range(min = 1, max = 4096))]
    pub bars: u32,
    /// Optional key such as D major or A minor.
    #[serde(default)]
    pub key: Option<String>,
    /// Bar-per-entry chord array such as ["I","IV V","vi","V"] or pipe-delimited chart.
    #[serde(default, deserialize_with = "harmony::deserialize_chords")]
    #[schemars(with = "Option<harmony::ChordChartInput>")]
    pub chords: Option<String>,
    /// Optional section label, e.g. Intro, Verse 1, Chorus.
    #[serde(default)]
    pub section: Option<String>,
    /// Clear chords in this range instead of supplying chords.
    #[serde(default)]
    pub clear_chords: bool,
    /// Clear key changes in this range instead of supplying key.
    #[serde(default)]
    pub clear_key: bool,
    /// Clear section labels in this range instead of supplying section.
    #[serde(default)]
    pub clear_section: bool,
}

/// One phrase request in [`Command::GeneratePhrases`].
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhraseSpec {
    /// Stable instrument, drum or singer track ID.
    pub track: u64,
    /// lead, chords, pad, arp, bass, drums, kick, snare or hat.
    #[schemars(extend("enum" = ["lead", "chords", "pad", "arp", "bass", "drums", "kick", "snare", "hat"]))]
    pub part: String,
    /// First bar, starting at 1.
    #[schemars(range(min = 1))]
    pub start_bar: u32,
    /// Duration in bars, 1..1024.
    #[schemars(range(min = 1, max = 1024))]
    pub bars: u32,
    /// Optional deterministic take seed.
    #[serde(default)]
    pub seed: Option<u64>,
    /// Optional starting controls: density, range, rhythm, motif, subdivision, groove, intensity, dynamics, syncopation, fill, voices, strum, low_root, figure, style (same fields as generate_phrase settings).
    #[serde(default)]
    pub settings: recipes::PhraseSettings,
}

/// One clip operation in [`Command::EditClips`].
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchClipEdit {
    /// Stable clip ID.
    pub clip: u64,
    /// Requested clip operation (same schema as edit_clip operation).
    #[schemars(with = "serde_json::Map<String, serde_json::Value>")]
    pub operation: document_editing::ClipOperation,
}

/// One lyric assignment in [`Command::WriteLyricsBatch`].
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchLyricWrite {
    /// Stable singer clip ID.
    pub clip: u64,
    /// Original nonempty written phrase.
    #[schemars(length(min = 1, max = 16384))]
    pub text: String,
    /// Optional nonempty kana pronunciation (with '|' between notes from analyze_lyrics note_reading).
    #[serde(default)]
    #[schemars(length(min = 1, max = 16384))]
    pub reading: Option<String>,
    /// Optional zero-based storage index from read_notes.
    #[serde(default)]
    pub from: Option<usize>,
}

fn default_drum_search_limit() -> usize {
    10
}

/// Targets on the voice map's axes in [`Command::SearchVoices`], each 0..1.
#[derive(
    Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct VoiceSearchTargets {
    /// 0 dark, 1 bright.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub brightness: Option<f64>,
    /// 0 clean, 1 breathy or husky.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub breathiness: Option<f64>,
    /// 0 light (a short vocal tract, as a child's), 1 deep (a long one, as a grown man's).
    #[schemars(range(min = 0.0, max = 1.0))]
    pub depth: Option<f64>,
}

/// One speaker of one voice, as a [`Command::SearchVoices`] result names it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VoiceSpeaker {
    /// Absolute voice entry path from a result.
    pub voice: String,
    /// Exact speaker name from that result.
    pub speaker: String,
}

/// A melody's compass in [`Command::SearchVoices`], as MIDI notes.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MelodySpan {
    /// The lowest sung note.
    pub low: u8,
    /// The highest sung note.
    pub high: u8,
}

/// A validated session operation; the frontend owns project selection and persistence.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    /// Offer an optional local Issue draft after verifying a missing feature or suspected defect. Check tool_help/capabilities first; distinguish application limitations from missing agent tools, configuration, denied permissions and transient errors. Explain workarounds and uncertainty. Never quote or summarize private prompts, logs or learned preferences in this suggestion. The desktop shows an invitation; only the human can open it and authorize each private context category. Does not publish, send context to AI, or grant consent.
    SuggestIssueReport {
        /// Generic title and evidence-based limitation, without private conversation excerpts.
        suggestion: crate::issue_report::Suggestion,
    },
    /// Ask the user one question with 2..8 fixed answers, shown as a card under your reply. Exclusive by default; multiple=true allows several. Use it instead of a numbered list whenever the user must choose before you can continue, then end your turn: the pick arrives as the user's next message with the exact labels, and the user may type something else instead. Never answer it yourself. No document edits.
    OfferChoices {
        /// Question, options and whether several may be picked.
        #[serde(flatten)]
        card: crate::choices::ChoiceCard,
    },
    /// Opt in to bounded transition evidence, read its cursor or stop collection. Starting requires explicit user consent via the host permission gate. No audio or document edits.
    ExecutionTrace {
        /// Collection control or cursor read.
        operation: crate::execution_trace::TraceOperation,
    },
    /// Suggest up to three melody-aware chord progressions without changing notes or harmony. Pass request with melody_clips, start_bar, bars and optional key/mood/ending. Keeps a plain alternative; 7th, sus4 and diminished colour needs melodic evidence and appropriate resolution, never a complexity quota. Returns explanations, tensions, a content revision and harmony objects usable by the accompaniment tool where it is offered. Read tool_help for bounds. These are heuristic proposals; compare and audition before claiming musical improvement.
    SuggestHarmony {
        /// Explicit foreground clips and musical intent for one short phrase.
        request: harmony_suggestions::Request,
    },
    /// Generate or regenerate backing clips. Preserves all other clips. Protected clips only reserve tracks; foreground requires notes on non-drum tracks. Uses Auris writers. Read inspect_project for expected_revision. Runs on a worker and applies atomically as one Undo; stale/cancelled work and hand-edited regeneration targets are refused. Returns recipes, not notes. Split at meter/section boundaries; see tool_help for limits.
    Accompaniment {
        /// Content revision from inspect_project or read_notes.
        expected_revision: String,
        /// 1..16 distinct melody clip IDs to protect; never inferred from names.
        #[schemars(length(min = 1, max = 16))]
        protected_clips: Vec<u64>,
        /// 1..16 distinct foreground clips to arrange around, a subset of protected_clips. Includes authored and imported melodies; never inferred from names or recipes.
        #[schemars(length(min = 1, max = 16))]
        foreground_clips: Vec<u64>,
        /// Generate configured backing clips or explicitly regenerate selected recipes.
        operation: crate::session::accompaniment::Operation,
    },
    /// Analyze Japanese lyrics into source-located phrases, moras, '|'-delimited note_reading for write_lyrics, optional melody fit checks (字余り/字足らず), and Tokyo pitch accent (＼) without editing. Each mora's slot is note, hold (a long vowel, ー or the second あ of さあ, that may end the previous note) or rest (っ, sung as a rest after the previous note). Each phrase reports min_notes..max_notes and note_reading, the reading cut into notes with '|' for write_lyrics. Pass fit to check phrases against the note count of their melody (字余り/字足らず). With the dictionary each phrase also reports its Tokyo pitch accent in kana with ＼ after the nucleus (は＼し 箸, はし＼ 橋, はし 端), the speech lyric_accent measures a melody against. readings and fit number phrases from 1: the first line is phrase 1. Explicit kana readings are diagnostic-only; use repair_lyrics to apply a pronunciation to existing note slots.
    AnalyzeLyrics {
        /// Original Japanese lyric, up to 65536 UTF-8 bytes.
        text: String,
        /// Optional request-local readings, addressed by one-based musical phrase.
        #[serde(default)]
        readings: Vec<crate::lyric_harness::PhraseReading>,
        /// Optional note counts each phrase must fit, addressed by one-based musical phrase.
        #[serde(default)]
        fit: Vec<crate::lyric_harness::PhraseFit>,
    },
    /// Compare explicit singer-clip phrases. Returns all independent complaints and the live document revision. No audio synthesis or document edits.
    DiagnoseSong {
        /// Existing one-mora-per-note singer phrases to compare, one to sixteen.
        #[schemars(length(min = 1, max = 16))]
        comparisons: Vec<crate::lyric_harness::ClipComparison>,
    },
    /// Preview or atomically apply a local lyric repair using 1..3 candidates. Keep the same target, template and required keywords throughout the repair round. Only a passing candidate may change target lyrics/phonemes; pitches, timing, ornaments and all other notes are preserved. Stop after three alternatives and report unresolved diagnostics. candidate_accents tallies each candidate's spoken accent against the target's melody (followed, same_pitch, opposed), as lyric_accent does; prefer fewer opposed steps between passing candidates. Read notes first; stale revisions are rejected.
    RepairLyrics {
        /// Bounded alternatives, immutable musical template, keywords and revision.
        #[serde(flatten)]
        request: crate::lyric_harness::RepairRequest,
    },
    /// Material supplied by the host: earlier versions of this song (a workshop edit that names earlier candidates as sources) and input projects (other songs a medley or mashup is made from). list shows each source's note clips with in_current and matches_current; restore copies the named clips' notes, lyrics and phonemes exactly into the current score as one Undo edit, keeping each clip's position and length. Clip IDs carry over between versions, so a clip restores into the same ID unless into names another. For an input project, outline reports its sections with bars, tempo, meter, key, chords and lyrics, and its tracks; place copies named bars of it with their tracks, sounds, effects, routing and automation and, unless kept, its timeline, under new IDs as one Undo edit, appending by default or at at_bar, transposed if asked, or into existing tracks; fit measures how bars of one source would sit over the current score or another source, by written chords, key, tempo and meter. Use this instead of rewriting remembered notes; re-sing restored and placed singer clips.
    SourceMaterial {
        /// List, pin the current score before a trial, or restore named clips from one source.
        operation: crate::session::source_material::Operation,
    },
    /// Measure a melody section by section (register, range, leaps, chorus lift, intro/outro bars, line form, entries, syncopation, cadence and development warnings). Set score=true to also include score lint, lyric_rhythm, lyric_accent and ready_to_sing in one call.
    MelodyShape {
        /// Track holding the melody (lead or singer).
        track: u64,
        /// When true, also return score lint, lyric_rhythm, lyric_accent and ready_to_sing.
        #[serde(default)]
        score: bool,
    },
    /// Measure how a singer track's melody moves against the spoken Tokyo pitch accent of its Japanese lyric, section by section. Of the places where speech rises or falls between two notes, it counts the steps the melody takes the same way (followed), repeats (same_pitch) or takes the opposite way (opposed). Songs follow the accent as a tendency, not a rule: a section with too many opposed steps is a warning, listing the widest steps against speech with clip and note for edit_notes, because listeners mishear and dislike melodies far from their words; a section that follows almost everything is only a note, since departing from speech is a composer's choice. Single lines are never judged. Each line shows the dictionary's accent in kana with ＼ after the nucleus (は＼し 箸, はし＼ 橋, はし 端); when it is wrong for the intended reading or dialect, pass accents to correct that line and measure again. Read it after the lyrics are written onto the melody. Needs the Japanese dictionary; changes nothing.
    LyricAccent {
        /// The singer track whose sung lyrics to measure.
        track: u64,
        /// Optional request-local accent corrections, by line number from a previous report.
        #[serde(default)]
        accents: Vec<crate::session::lyric_accent::AccentOverride>,
    },
    /// Show a singer's mora grid and diagnose Japanese lyric timing by section. Each slot shows the moras sung on its note. The report covers moras per second, the shortest mora, which lines end on a held mora, ん or diphthong い held at least twice as long as the mora before it inside a line (a note: songs do it, if less often than with other moras), moras too short to keep their vowel in synthesis (a warning), and rests of a sixteenth or more inside one word, such as マフ・ラー (a note once, a warning from two in a section; needs the Japanese dictionary). Spots list clip and note for edit_notes. Read it after the lyrics are written onto the melody. With the dictionary, notes also suggest checking sustained particles, upward leaps on final particles and unbroken runs across spoken phrases. Treat these as optional. For pitch accent read lyric_accent as well, and read both again after editing the lead's notes, since a mora moved to another note is sung at that note's pitch. Changes nothing.
    LyricRhythm {
        /// The singer track whose sung lyrics to draw and measure.
        track: u64,
    },
    /// Measure how the arrangement follows the song form. Reports which parts play in each section, how many different bars each part plays, whether the drums change in the bar before each chorus, and how many bars of intro and outro surround the voice. Warns when every section has the same parts, a chorus adds nothing to the section before it, no fill leads into a chorus, or the intro or outro is shorter than eight bars; also when three or more sections share one main drum bar, or a chorus loops a verse's progression started on another chord. Read it after writing the backing and act on its warnings; it measures the written notes, not how they sound.
    ArrangementShape {},
    /// Workshop candidates only: tell the user, in one short line, what you are working on now. The candidate's card shows it while you work until the next one replaces it; elsewhere it is not shown. Call it when you start each new step, before that step's first tool call, in the language of the assignment. Keep it short, about 30 characters, since the card has room for two lines. Name the concrete musical work, such as "Fitting the chorus lyrics to the melody" or "Thinning the strings under the second verse", never a generic "Working" or a tool name. Changes nothing.
    ReportStatus {
        /// Workshop only. Persist a substitution, approximation or unmet request on the candidate card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issue: Option<crate::workshop::ProductionIssue>,
        /// The line, 1-80 characters.
        #[schemars(length(min = 1, max = 80))]
        status: String,
    },
    /// Read or undo/redo one complete user request in the live session, or return to an undone branch. First use operation {"kind":"read"}; then supply its available_group and numeric revision. Human edits and open gestures are boundaries. Use this for "undo that change" instead of rewriting old notes. Does not save. Session-local; unavailable for saved-project calls.
    History {
        /// Read, undo or redo; reversal requires the exact group and revision.
        operation: HistoryOperation,
    },
    /// List the saved project's versions (each save, each agent request before and after, named ones), name the current song, compare two or one with the current song, or restore one as a single Undo edit. Restore needs expected_revision from inspect_project and keeps the project path; concurrent edits invalidate worker results. Versions hold asset references, not audio copies.
    Checkpoints {
        /// Listing, naming, comparison or restoration.
        operation: crate::CheckpointOperation,
        /// Current revision, required for restore only.
        expected_revision: Option<String>,
    },
    /// Find local or online audio, inspect web pages for direct audio links, measure URLs before importing, and trim or reverse clips. Use inspect_page on a search result, then preview_url and import_url on the selected audio link. import_url can verify the preview's SHA-256 and store source credits. Processing preserves original files, uses one Undo and checks the revision. Use mixer_graph for track EQ.
    AudioAssets {
        /// Material operation, performed off the UI thread.
        operation: crate::session::audio_assets::Operation,
    },
    /// Measure short workspace files or raw clip windows, compare dry instrument settings, or inspect a proposed cut or loop seam per channel. Pass profile for RMS, quiet intervals, and band energy over time.
    SoundDesign {
        /// Analyze a source, preview instrument edits, or inspect a join without changing the song.
        operation: crate::session::sound_design::Operation,
    },
    /// Import a local audio file as a new track at an absolute tick position. Existing music and tempo are preserved. Copy and decode run off the UI thread; cancellation or document changes discard the staged import. One Undo removes it.
    ImportAudio {
        /// Workspace-relative path (samples/loop.wav) or absolute local path, up to 512 MiB; no network paths.
        path: String,
        /// Nonnegative absolute timeline position in ticks.
        at_tick: i64,
        /// Optional track and clip name, up to 256 bytes; otherwise the source stem.
        name: Option<String>,
    },
    /// Load local audio files into an instrument or drum track's sampler zones (copies into Audio/ without placing timeline clips; write notes with add_clip and edit_notes). Each recording becomes a zone pitched by equal temperament from its root_note, so vocal chops, hits, textures or notes of a real instrument become a playable part. Each note plays the zone whose root is nearest, inside the velocity layer holding the note's velocity (low_velocity..high_velocity, normalized 0..1); give low_key/high_key only for a split other than nearest-root, e.g. one drum hit per key. Zones with the same root and layer alternate note by note (round robin). Pitching a recording far from its root sounds unnatural, so for a real instrument load one recording every few semitones. Each path is relative to the project workspace (samples/kick.wav, no permission prompt) or an absolute local path (asks first). Files are copied into the project's Audio folder, so they survive save and reopen; nothing is placed on the timeline, so write notes with add_clip and edit_notes. Each recording's pitch is measured (YIN): root_note omitted uses a note name in the file name such as Piano_C3, else the nearest key to the measured pitch, else 60, and tune corrects the measured offset so off-key, sung or microtonal recordings play in tune; each zone reports measured_hz. append keeps the current zones; otherwise they are replaced. loop repeats each sample between loop_start and loop_end while held (pads, drones). Afterwards edit_sample_map changes zones, and set_instrument_params reaches tune, key_tracking (off plays every key at the recorded pitch), attack/decay/sustain/release, loop, loop_start and loop_end. A track arriving from another instrument loses that instrument's settings and automation; a track already on the sampler playing a SoundFont keeps its level, tune and envelope, and the recordings replace the font. A drum track goes on the drum sampler (auris.sampler.drums) instead: its drum lanes are kept as pads, every key plays unpitched and nothing loops, so a kit is one hit per lane: give each sample root_note, low_key and high_key all equal to its lane's key and one_shot true (a short drum note then still plays the whole hit), and put the closed and open hats in choke_group 1. A drum track the user put on the sampler with recordings stays there. One Undo removes it.
    LoadSample {
        /// Stable instrument or drum track ID; audio, singer and bus tracks are refused.
        track: u64,
        /// One to 128 recordings, each becoming one zone.
        samples: Vec<crate::session::AgentSample>,
        /// Add to the current zones instead of replacing them; default false.
        append: Option<bool>,
        /// Loop the samples while a note is held; omitted keeps the track's current setting (off for a new sampler).
        #[serde(rename = "loop")]
        looped: Option<bool>,
    },
    /// Change or remove zones of a sampler track's map of recordings, as one Undo. Indices are the zone numbers load_sample and inspect_instrument report, before this call, for edits and remove alike. Each zone reports plays, the keys it actually sounds on.
    EditSampleMap {
        /// Stable instrument track on auris.sampler.
        track: u64,
        /// Changes to existing zones; omitted fields keep their value.
        #[serde(default)]
        edits: Vec<crate::session::SampleZoneEdit>,
        /// Zone indices to remove.
        #[serde(default)]
        remove: Vec<usize>,
    },
    /// Append a Standard MIDI File as new editable instrument/drum tracks. Keep the current tempo/meter maps and existing tracks. Notes, bends and controllers retain exact source ticks; playback instruments are defaults and need review. One Undo removes the whole import.
    ImportMidi {
        /// Workspace-relative (midi/idea.mid) or absolute local .mid path, up to 32 MiB.
        path: String,
        /// Nonnegative absolute insertion tick, added to all source positions.
        at_tick: i64,
    },
    /// Correct singer-note lyrics, supported IPA/duration pins and pitch ornaments in one atomic edit (run sing afterwards to update stale takes). Read inspect_singer capabilities and read_notes first. Unsupported controls are refused; stale revisions and failed batches leave all notes unchanged. Rerender stale takes with sing.
    EditVocalNotes {
        /// Stable singer clip ID.
        clip: u64,
        /// Exact revision returned by read_notes.
        expected_revision: String,
        /// 1..256 ordered note corrections.
        #[schemars(length(min = 1, max = 256))]
        edits: Vec<vocal_editing::VocalEdit>,
    },
    /// Read, edit, or generate shaped curves (ramp/ease/sine/walk) and gain_ride for native-unit parameter automation through stable track/effect/send IDs. Read first; writes require the returned document revision. Static values and authored notes are preserved.
    Automation {
        /// Exact parameter address.
        target: automation::ControlTarget,
        /// Paged read, atomic set, local gain_ride for track_gain, or clear.
        operation: automation::Operation,
        /// Required for writes; copied from the latest read.
        expected_revision: Option<String>,
    },
    /// Inspect, partially edit or explicitly regenerate 1..16 generated clips. Writes preserve other clips and mix state; hand-edited generated notes require explicit replacement permission. Recipe controls change stored notes; performance controls are separate. Subdivision is a grid, not note duration: eighth, sixteenth, eighth-triplet or sixteenth-triplet. Rhythm must use repeating grid steps: x hit, X accent, o ghost, dot/tilde/hyphen rest (example x...x...); empty clears it. Adjust note count with density, not subdivision. Held length and swing are not written: set them with set_performance gate and swing_percent. For a piano-style chord comp, low_root adds the root under the voicing and strum staggers onsets upward by a note value (32 or 64). For chords and pad, centre sets the MIDI note the voicings average to (finer than octave) and voices sets notes per chord (2..6, 0 = the chord's own). figure names what a bass, chords or arp part plays throughout, and style its idiom.
    EditRecipe {
        /// Unique stable generated clip IDs.
        #[schemars(length(min = 1, max = 16))]
        clips: Vec<u64>,
        /// Optional exact writer name within a composite drum kit.
        drum_voice: Option<String>,
        /// Read, patch controls or explicitly regenerate a take.
        operation: recipes::Operation,
    },
    /// Change one drum-role assignment for the editor and future generation. Existing notes and retained recipes stay unless remap_clips moves every generated drum voice onto the saved assignments in the same undo step; hand-placed hits stay. Read current assignments with inspect_project. Removing the last role preserves an explicitly empty map.
    SetDrumAssignment {
        /// Stable drum track ID.
        track: u64,
        /// kick, snare, closed_hat, open_hat, crash or tom.
        #[schemars(extend("enum"=["kick","snare","closed_hat","open_hat","crash","tom"]))]
        role: String,
        /// MIDI key 0..127; required unless remove is true.
        note: Option<u8>,
        /// Explicitly remove this role; omit note when true.
        #[serde(default)]
        remove: bool,
        /// Also move generated drum notes and their recipes onto the saved assignments, so a
        /// regenerated take plays the new note. Refused whole if a generated voice plays a role
        /// left unassigned. Requires note.
        #[serde(default)]
        remap_clips: bool,
    },
    /// Render an immutable snapshot to a new mix, stems or one file per section, as WAV, FLAC, MP3 or Ogg Vorbis, then measure the encoded files. For game audio, lay sound effects or cues out one per section (structure lane) and render sections with trim_silence, mono and a normalisation. Default delivery mode attenuates only when needed for ceiling_db (default -1 dBTP) before encoding; stems share one gain. Read attenuation_db, source and encoded measurements. Opt into analysis for an exact 1-frame..300-second range at an explicit rate, stereo float32 with zero protective gain, source/state/environment identities and a persistent manifest. Analysis has its own seconds/frame range and optional source/bus, dry routing, causal context or cycle warmup. Destinations relative to the project workspace (renders/mix.wav, stems/v1) need no permission prompt and report workspace_path; absolute paths ask first and must not be in the Audio folder. Existing outputs are never replaced. No save or document edit; cancellation/stale documents discard private stages.
    Render {
        /// Explicit mix file or stem folder destination.
        destination: file_jobs::AudioDestination,
        /// Omit for the whole arrangement; bar ranges are one-based.
        range: Option<file_jobs::BarRange>,
        /// 16, 24 (default), or 32 float bits per sample.
        bit_depth: Option<u16>,
        /// Include effect tails; defaults to false.
        #[serde(default)]
        include_tail: bool,
        /// Maximum encoded true peak, -12..-0.1 dBTP; default -1. Only attenuation is applied.
        #[schemars(range(min = -12, max = -0.1))]
        ceiling_db: Option<f32>,
        /// Opt into immutable training output, precise timing and a persistent provenance manifest.
        analysis: Option<file_jobs::AnalysisRender>,
        /// wav, flac, mp3 or ogg. Omit to take a mix path's extension, or wav for a folder.
        format: Option<file_jobs::RenderFormat>,
        /// Cut silence under -60 dBFS from both ends of each file, keeping 1 ms before the sound. Mix or sections only.
        #[serde(default)]
        trim_silence: bool,
        /// Fold each file to one channel (the mean of the channels).
        #[serde(default)]
        mono: bool,
        /// Scale each file so its sample peak reaches this level, -40..0 dBFS. Mix or sections only; the true-peak ceiling still applies after it.
        normalize_peak_db: Option<f32>,
        /// Scale each file to this integrated loudness, -40..-6 LUFS, holding its true peak under -1 dBTP. Needs 0.4 s of sound; use normalize_peak_db for short effects. Mix or sections only.
        normalize_lufs: Option<f32>,
        /// Write game music that loops: the lead-in before the cycle region, then exactly one cycle rendered warm (reverb and releases already ringing), with loop points in the file (Ogg LOOPSTART/LOOPLENGTH, WAV smpl). Needs looping on and a cycle region holding the music; a wav or ogg mix only; never trimmed.
        #[serde(default)]
        intro_loop: bool,
    },
    /// Create a protected 24 kHz WAV audition of 1..120 seconds from the current snapshot. Returns a playable file under the document's preview folder. Does not imply listening.
    Preview {
        /// Explicit one-based bar range within the arrangement.
        range: file_jobs::BarRange,
    },
    /// Export instrumental MIDI with trailing rests. Uses the unsaved score. Never overwrites or saves the project. Returns note count, duration in ticks/seconds and PPQ.
    ExportMidi {
        /// New workspace-relative (midi/song.mid) or absolute local MIDI file path.
        output: String,
    },
    /// Write section, bar, beat, tempo, meter and lyric timing for video editing as .json (cuts, lip sync, MV: comments), .srt/.lrc (from the song-wide edit_lyrics lane), or .csv/.edl/.xml markers. A .json output holds everything with the document revision, and cuts: moments a picture could change at (sections, parts entering or leaving, breaks, fills, key and tempo changes), ranked by strength, drum hits, mouth shapes for lip sync and the comments; .srt and .lrc hold the lyric lines; .csv, .edl (DaVinci Resolve) and .xml (Premiere Pro) hold markers for the sections, strong cuts and directions, the last two formats needing fps. A track or clip comment that begins with MV: is a direction for the video. Name fps for frame numbers and audio for the rendered whole-song file, which adds its end, SHA-256, level curves, its shift from the score, and where sections and cuts are heard. Times are the score's, from the start of a whole-song render. Uses the unsaved score. Never overwrites or saves the project. Returns sections, the strongest cuts, directions, ends and warnings.
    ExportTimeline {
        /// New workspace-relative (video/timeline.json) or absolute .json, .srt, .lrc, .csv, .edl or .xml path.
        output: String,
        /// Frame rate 1..240, such as 60 or 29.97, to number frames in.
        fps: Option<f64>,
        /// Workspace-relative (renders/mix.wav) or absolute rendered whole-song audio to measure.
        audio: Option<String>,
    },
    /// Measure an existing encoded WAV and return PASS/FAIL against supplied delivery limits. A failed verdict is an unfinished delivery, not a successful listening check.
    VerifyRender {
        /// Workspace-relative (renders/mix.wav) or absolute local WAV path to inspect.
        path: String,
        /// Target loudness, -60..-6 LUFS. Omitted, the file is held to the range the song's style names (a loop -16 to -18, dance -9 to -11), or loudness is not checked when the style names none.
        target_lufs: Option<f32>,
        /// True-peak ceiling, -12..0 dBTP; default -1.
        ceiling_db: Option<f32>,
        /// Allowed loudness error, 0..12 LU; default 1.
        tolerance_lu: Option<f32>,
        /// Optional final half-second RMS limit, -120..0 dBFS.
        ending_rms_max_db: Option<f32>,
    },
    /// List the files in the project workspace, the folder beside the song where agent tools read and write without a permission prompt. Every file tool (render, export_midi, export_timeline, verify_render, load_sample, import_audio, import_midi) takes a path relative to it, such as renders/mix.wav or samples/kick.wav; folders are created on demand and '..' is refused. The workspace travels with the project folder on save, but nothing in it is part of the song until it is imported or loaded, which copies it into the project's Audio folder. Returns at most 256 files with their workspace paths and sizes.
    Workspace {
        /// Optional subfolder to list, relative to the workspace; omitted lists all of it.
        folder: Option<String>,
    },
    /// Read or edit positioned tempo/meter changes without moving existing notes, and choose the song's genre and usage (set_style). Read returns the style, native bounds and the current document revision.
    EditTimeline {
        /// Explicit read, set or removal operation with absolute ticks.
        operation: document_editing::TimelineOperation,
    },
    /// Move/copy/split/resize/loop/remove MIDI or audio clips, or isolate_voice (separate selected chord notes onto a new track for per-voice bend/CC), by stable ID. Preserves contents, recipes and performance unless explicitly frozen or baked. A looped clip stores one pass (length_ticks) and repeats it to loop_end_tick, so edit the one pass rather than writing the repeats out. One atomic Undo step.
    EditClip {
        /// Stable clip ID from inspect_project.
        clip: u64,
        /// Requested operation in absolute timeline ticks.
        operation: document_editing::ClipOperation,
    },
    /// Read, edit, generate shaped curves (ramp/ease/sine/walk), or apply reusable gesture patterns (list_patterns/apply_pattern) on authored pitch bend or normalized MIDI controllers (CC64 sustain, CC11 expression); pitch bend is channel-wide (use edit_clip isolate_voice for single-note bends in chords). Derived performance curves are preserved. Read the lane first; mutations require its revision. Every read also returns authored_curves: exactly the lanes this clip carries, with their point counts, so one read tells you which controllers exist. read_notes reports the same inventory.
    /// For repeated gestures use edit_clip_curve operation kind list_patterns then apply_pattern with name bend_hold, notes `[0,3]`, depth 2. Omit notes for all, optionally filter with min_ticks. Channel-wide: avoid chords. save_pattern keeps a named local pattern with description, normalized points `[[0,0],[0.5,-1],[1,0]]` and optional controllers keyed by CC number.
    EditClipCurve {
        /// Stable MIDI clip ID.
        clip: u64,
        /// Bend or numbered controller lane.
        curve: document_editing::CurveTarget,
        /// Paged read, merge, replacement or clear.
        operation: document_editing::CurveOperation,
        /// Required for writes, returned by the latest lane read.
        expected_revision: Option<String>,
    },
    /// Read, draw, reshape, remove or bake glissando lines on an instrument clip. A line is a run written through time and pitch; its notes are struck where it crosses its pitch classes, at playback rather than stored. Each segment strikes the keys from its start up or down to, not including, its end, so the note the run arrives at is written separately with edit_notes. Points are 1-based song bar/beat (not counted from the clip) and a MIDI pitch, which may lie between keys. steps names chord (the harmony-track chord at the line's start, falling back to key), key (the song's diatonic key scale at the line's start — natural minor in minor keys), white, black, or chromatic, or lists pitch classes C=0..B=11. Over minor-key dominants (e.g. V7) or with high legato (ringing harp runs), prefer chord or a 3..5-note chord/pentatonic pitch-class array over full 7-note scales to avoid semitone clashes or a missing leading tone. read returns each line with how many notes it strikes and the revision writes need. bake writes one line's run into the clip as ordinary notes and removes the line, sounding the same; read_notes lists only written notes, never an unbaked run. Instrument tracks only. One Undo per write.
    EditGlissando {
        /// Stable MIDI clip ID on an instrument track.
        clip: u64,
        /// read, write, remove or bake.
        operation: glissando::Operation,
        /// Required for writes, returned by the latest read or write.
        expected_revision: Option<String>,
    },
    /// Read, add, update, or remove score dynamic markings (ppp..fff, sfz, fp, crescendo/decrescendo hairpins) on a MIDI clip by song bar/beat. Adding a marking automatically installs the non-destructive Dynamics performance stage; tune amount, contrast, or continuous CC11 in set_performance. One Undo per write.
    EditDynamics {
        /// Stable MIDI clip ID.
        clip: u64,
        /// read, write, or remove.
        operation: dynamics::Operation,
        /// Required for writes, returned by the latest read, write, or inspect_project.
        expected_revision: Option<String>,
    },
    /// Discover instrument parameter keys, value_domain, units, steps, read_only flags, values and automation overrides. VST3 values are normalized 0..1, not display units such as Hz/dB. Follow next_offset.
    InspectInstrument {
        /// Stable instrument or drum track ID.
        track: u64,
        /// Zero-based parameter offset.
        #[serde(default)]
        offset: usize,
    },
    /// Set 1..256 static controls atomically by value or named technique. For example {"track":1,"param":"technique","value":"pizzicato"}. Use the inspected value_domain for numbers (VST3: normalized 0..1). Discover exact keys/ranges/steps with inspect_instrument; read_only controls cannot be changed. Omitted controls and existing automation are preserved. Identical retries are no-ops.
    SetInstrumentParams {
        /// One or more parameter targets; duplicate targets are refused.
        #[schemars(length(min = 1, max = 256))]
        edits: Vec<InstrumentControl>,
        /// Use the revision returned by sound_design preview_instrument to apply a measured candidate.
        expected_revision: Option<String>,
    },
    /// Write a whole game sound-effect patch into a track playing auris.synth.sfx (add or set_instrument it first). The sound is retro 8-bit (sfxr style, chiptune oscillator and noise): use it for chiptune or pixel-art projects, and recorded sounds from audio_assets for realistic or cinematic ones. generate replaces every control with a draw for a category (pickup, laser, explosion, powerup, hit, jump, blip) from a seed; play the result from middle C (60), since the category's pitch goes into transpose. mutate nudges about half the continuous controls of the current patch by up to amount of their range, keeping waveform, one_shot, seed and level. The values are stored like any knob turn, so the effect survives builds whose recipes change; keep the seed to ask for the same draw again. Returns every control's previous and new value. One Undo step.
    DesignSfx {
        /// Stable track ID of an auris.synth.sfx track.
        track: u64,
        /// generate {category, seed} or mutate {seed, amount}.
        design: crate::session::sfx_design::SfxDesign,
    },
    /// Compose a short game cue (ME) that ends on a held cadence: victory (bVI-bVII-I fanfare), level_up (IV-V-I), item (V-I), game_over (minor, falling to i) or stinger. It keeps the document's key and tempo where it starts, writes its progression into the harmony lane, marks it as a section named after the kind (so render --sections exports it as its own file), writes one clip on each of the lead, chords, bass and drums tracks named (at least one), cuts every part at the final downbeat and holds the chord struck there, and lands the lead on the tonic. Length is bars (counting the held last bar) or seconds rounded to bars; default 4 bars for victory and game_over, 2 otherwise. Default position is one bar of rest after the last clip; at_bar is 1-based. The clips are frozen so the ending survives; compose again with another seed for another take. An omitted seed is drawn at random and returned. One Undo step.
    ComposeCue {
        /// kind, optional bars or seconds, optional at_bar, the tracks, and a seed.
        cue: crate::session::cue::CueRequest,
    },
    /// Read or replace a hosted CLAP or VST3 instrument's complete native state (or Prism's structured JSON patch): the bytes a project save stores, in the plugin's own format. Use it for sound a plugin keeps outside its parameters, such as a modular patch's modules and cables; use set_instrument_params for single controls. read returns the state as utf8 text when it is UTF-8, otherwise base64, with a revision. write must pass that revision and the complete new state; the plugin loads it before the document changes, so a state it refuses changes nothing. One Undo step; identical writes are no-ops. The plugin may normalise what it accepts: read again before the next edit. Hosted CLAP/VST3 instruments and Prism only; states are limited to 262144 bytes.
    PluginState {
        /// Stable instrument or drum track ID.
        track: u64,
        /// Read, or write a replacement.
        operation: crate::session::plugin_state::PluginStateOperation,
    },
    /// Read a MIDI clip's non-destructive settings, suggested_preset and measured note/pitch effects. Optional drum_voice addresses one named writer in a drum kit; omit it for the whole clip. Notes, curves and recipes are unchanged.
    InspectPerformance {
        /// Stable MIDI clip ID from inspect_project or read_notes.
        clip: u64,
        /// Exact drum writer name from the clip's notes or recipe; omit for the whole clip.
        drum_voice: Option<String>,
    },
    /// Apply built-in performance presets (19 presets; see tool_help) and/or tune non-destructive playing controls (expression, interpretation including pitch-register tilt, dynamics, strum, ghost, melody) across one or many tracks/clips in one atomic Undo step.
    /// Single-target mode: supply one of clip/track/clips with preset and/or settings.
    /// Batch mode: supply `edits` (1..64 items) to set multiple tracks/clips in one call.
    /// Built-in presets (none swings): piano_ballad, piano_pop_comp, electric_piano_soul, acoustic_strum, rock_rhythm_guitar, funk_cutting_guitar, lead_guitar, finger_bass, funk_bass, synth_bass_tight, pop_drums, funk_drums, machine_drums, string_legato, brass_section, woodwind_solo, synth_lead, synth_pad, chiptune.
    SetPerformance {
        /// Stable MIDI clip ID (single-target mode; omit when using track, clips or edits).
        clip: Option<u64>,
        /// Stable track ID: updates every MIDI clip on that track (single-target mode).
        track: Option<u64>,
        /// 1..64 MIDI clip IDs to update together (single-target mode).
        #[serde(default)]
        #[schemars(length(max = 64))]
        clips: Vec<u64>,
        /// Exact drum writer name; omit to edit the whole clip's performance.
        drum_voice: Option<String>,
        /// Optional preset name to install before applying any `settings` overrides.
        preset: Option<String>,
        /// Partial settings applied on top of existing stages (or `preset`); omit unchanged fields.
        settings: Option<Box<performance::PerformancePatch>>,
        /// Batch mode: 1..64 target edits applied together in one Undo step.
        #[serde(default)]
        #[schemars(length(max = 64))]
        edits: Vec<performance::PerformanceEdit>,
    },
    /// Write or clear the document's key, Roman-numeral chord progression and/or section label across a bounded bar range. For a new song, write its harmony and named form (intro, verse, chorus, bridge, outro as appropriate) before adding notes. Changes metadata only; existing notes and mix are preserved. One Undo reverts the edit; persistence follows the host.
    EditHarmony {
        /// First bar, 1-based.
        #[schemars(range(min = 1))]
        start_bar: u32,
        /// Duration in bars, 1..4096. Charts repeat to fill this range.
        #[schemars(range(min = 1, max = 4096))]
        bars: u32,
        /// Optional key such as D major or A minor; replaces internal key changes and restores the prior key after the range.
        key: Option<String>,
        /// Prefer an array of bars, e.g. ["I","IV V","vi","ii V"]. Each entry spans one bar, with one or more chords sharing it equally; two chords in 4/4 start on beats 1 and 3. Choose harmonic rhythm per bar; there is no one-chord limit. Alternatively use an explicit pipe-delimited chart "| I | IV V | vi | ii V |", a single chord, or @catalogue. Unbarred multi-chord strings are rejected to prevent squeezing the whole progression into each bar. Placement follows meter changes, ignores the editing grid, and preserves outside harmony. Notes are unchanged.
        #[serde(default, deserialize_with = "harmony::deserialize_chords")]
        #[schemars(with = "Option<harmony::ChordChartInput>")]
        chords: Option<String>,
        /// Optional section name for this range, e.g. Intro or Chorus. Replaces internal section changes and restores the previous section after the range. Supply section alone to write structure without changing harmony.
        section: Option<String>,
        /// Clear this range instead of supplying chords.
        #[serde(default)]
        clear_chords: bool,
        /// Remove the key changes in this range instead of supplying key, so the key in force before it runs through (from bar 1 the song key extends). Redundant same-key changes at the edges are dropped.
        #[serde(default)]
        clear_key: bool,
        /// Remove the section names in this range instead of supplying section, leaving it unnamed; the section after the range is kept. Use it to delete a section label.
        #[serde(default)]
        clear_section: bool,
    },
    /// Write the song-wide lyrics lane used for video export subtitles and lyric sheets (read back by inspect_project): always write the original lyric expression (kanji/mixed script/original spelling, never hiragana-only readings). Required for every song with words, beside the clip notes: use kind 'write' with explicit lines in original spelling placed by 1-based bar/beat (first sung word to line end). Note: from_vocals only copies kana from sung notes, so never use it for final Japanese display lyrics; write_lyrics populates the lane automatically from its text field. Never changes notes. One Undo.
    EditLyrics {
        /// from_vocals, write or clear.
        operation: lyric_annotation::Operation,
    },
    /// Pin, retype, move or remove comments: notes people and agents leave on a track's lane (song time) or inside a note clip (optionally on a piano-roll pitch row). Comments never sound or change notes. inspect_project lists every comment; read the ones in a passage before editing it. Positions are 1-based song bar/beat. Never remove or rewrite the user's comments unless asked. One Undo.
    EditComments {
        /// add, edit or remove.
        operation: comments::Operation,
    },
    /// Discover installed singing voices in pages of 16 without loading their models. Copy a returned voice path into set_singer_voice. Each voice lists the measured ranges of its speakers (ranges; empty until measure_voice_range has run): usable is where the voice sings in tune, comfortable where it also stays clean. Choose a voice and speaker whose comfortable range holds the melody, or set the key so it does. Discovery is not validation; no models are downloaded.
    ListVoices {
        /// VOICEVOX speaker offset within each voice on this page. Follow next_speaker_offset at the same voice offset before selecting a style.
        #[serde(default)]
        speaker_offset: usize,
        /// Zero-based page offset; follow next_offset.
        #[serde(default)]
        offset: usize,
    },
    /// Measure where an installed voice sings, once per installation: each speaker sings a held note on every semitone from C2 to C6 on three vowels, and pitch analysis reads where the notes come out in tune (usable) and also clean (comfortable). A note outside usable does not sound as written. Costs about 15 s of synthesis per speaker on VOICEVOX and more on CPU models, so measure the candidates you are choosing between rather than a whole shelf. Results are kept and shown by list_voices and inspect_singer. Does not edit the project.
    MeasureVoiceRange {
        /// Absolute local voice entry path returned by list_voices.
        voice: String,
        /// Exact speaker names to measure; omit for every speaker of the voice (at most 64).
        speakers: Option<Vec<String>>,
    },
    /// Find installed singing voices by how they sound, or by resemblance to a speaker. Every speaker sings one short probe once per installation, and three axes are measured from it: brightness (spectral tilt), breathiness (aperiodicity) and depth (vocal-tract length read from the vowels' formants). The first search sings every speaker not yet measured, about 2 s each on VOICEVOX and more on CPU models, and keeps the result for later searches and the window's voice map. Translate impressions yourself: husky or whispery is high breathiness, a child's voice low depth, a mature man's high depth, bright and clear high brightness with low breathiness. Results give each speaker's axes (each −1..1), its acoustic group, the speakers nearest it, and its measured range where known. Pass a result's voice and speaker to set_singer_voice. Does not edit the project.
    SearchVoices {
        /// Words that must all occur in the speaker or voice name.
        name: Option<String>,
        /// Targets on the axes, 0..1; ranks by distance to them.
        targets: Option<VoiceSearchTargets>,
        /// A speaker from an earlier result; ranks by resemblance in every measured feature.
        like: Option<VoiceSpeaker>,
        /// The melody's lowest and highest notes: keeps speakers whose measured comfortable range holds it, and those not measured yet, marked so.
        melody: Option<MelodySpan>,
        /// At most this many results, 1..32 (default 8).
        #[schemars(range(min = 1, max = 32))]
        limit: Option<usize>,
        /// Sing every speaker again instead of reading earlier measurements.
        #[serde(default)]
        refresh: bool,
    },
    /// Read voice, speakers, take state and section_coverage of note/lyric onsets. Follow next_section_offset and compare later sung sections with the plan. Read-only; no model loading.
    InspectSinger {
        /// Stable singer track ID.
        track: u64,
        /// Zero-based speaker offset; follow next_offset for voices with more than 128 speakers.
        #[serde(default)]
        offset: usize,
        /// Zero-based section page offset, independent of speaker offset. Follow section_coverage.next_section_offset.
        #[serde(default)]
        section_offset: usize,
    },
    /// Choose a local installed singing voice and optional speaker for a singer track. Use list_voices for paths, then inspect_singer for speaker names. To change speaker, repeat the selected voice path with a speaker. Validates before editing; failure leaves the track unchanged. One transaction. Remote network/device model paths and remote VOICEVOX servers are refused; local loopback VOICEVOX is supported.
    SetSingerVoice {
        /// Stable singer track ID.
        track: u64,
        /// Absolute local voice entry path returned by list_voices or explicitly supplied by the user.
        voice: String,
        /// Exact speaker name; omit for the voice's default. Unknown names are refused with available names.
        speaker: Option<String>,
    },
    /// Write original lyrics (kanji/mixed script/original expression, never hiragana readings) across a singer clip's notes in time order; text also populates the song-wide lyrics lane used for video export captions, while optional reading carries kana pronunciation. Keep original kanji/kana spelling in text for display; supply optional kana reading separately for pronunciation, including without a dictionary. The clip name becomes its complete written lyrics without abbreviation. Optional from is a zero-based storage index from read_notes; omit to start at the earliest note. Without reading, kana is split into moras and other text requires the installed Japanese dictionary. In reading, write sung Japanese pronunciation so particles, long vowels and 言う are never misread when no dictionary is loaded: write particles/fixed は/へ as わ/え (or space-separated words like きみは わらう, こんにちは→こんにちわ, とはいえ→とわいえ), sung long /oo/ as お/ー keeping both moras (今日→きょお, しよう→しよお, 笑おう→わらおお, 行こう→いこお; keep う for おもう), sung long /ee/ as え/ー (先生→せんせえ, 時計→とけえ, 綺麗→きれえ), and 言う as ゆう. Separate multiple lyric lines in one clip with '\n' in both text and reading so captions never collapse into one long line when reading has word spaces. Run analyze_lyrics with fit when mora counts are not yet verified to get '|'-grouped note_reading. Insufficient note slots are refused without editing; later unfilled notes keep their words. Also writes the filled notes' span into the song-wide lyrics annotation in original spelling, one line per text line when each line's moras fill its notes; edit_lyrics refines it. Returns filled count, available notes, full clip name and annotated lines; one transaction. Use read_notes to verify before sing.
    WriteLyrics {
        /// Stable singer clip ID.
        clip: u64,
        /// Original nonempty written phrase, e.g. 桜咲いた. Never replace it with its reading.
        #[schemars(length(min = 1, max = 16384))]
        text: String,
        /// Optional nonempty kana pronunciation, e.g. さくらさいた; leaves the written text intact. Without '|' each mora takes one note. With '|' between notes (analyze_lyrics note_reading, e.g. さあ|いっ|しょ|に; a space between two kana also starts a new note) a group may hold a long vowel or end in っ, which is sung as a rest: the next note must start at least a thirty-second note after that note ends.
        #[schemars(length(min = 1, max = 16384))]
        reading: Option<String>,
        /// Zero-based storage index from read_notes; notes from this position in time order receive lyrics.
        from: Option<usize>,
    },
    /// Synthesize the selected singer's notes and lyrics into an actual playback take on a cancellable worker. Select a voice with set_singer_voice and write_lyrics first. Publishes only if the document is unchanged; one Undo restores the prior take. Does not save the project. Inspect_singer confirms the resulting take; a guide voice is not a completed vocal render.
    Sing {
        /// Stable singer track ID.
        track: u64,
        /// Optional take seed; preserves the previous seed, or uses 0 for a first take.
        seed: Option<u64>,
    },
    /// Preview then accept an immutable external draft as new editable tracks in one Undo. Multitrack apply requires the preview revision and digest. Existing timeline maps are retained unless version two explicitly requests replacement. Review notes, timing and playback instruments.
    ImportTranscription {
        /// Validated recognizer-independent draft; resolved by the tool host before authorization.
        draft: Box<crate::TranscriptionDraft>,
        /// New track/clip name for the pitched note draft.
        name: String,
        /// Nonnegative absolute insertion tick.
        at_tick: i64,
        /// Validate and preview without editing the project.
        #[serde(default)]
        preview: bool,
        /// Exact preview revision; required when applying multitrack drafts.
        expected_revision: Option<String>,
        /// Digest returned by preview; required when applying multitrack drafts.
        preview_digest: Option<String>,
    },
    /// Read or edit the live mixer DAG (read, set_strip, add_output for sends, set_sidechain, add_effect, parameters, set_parameters, batch) using track:N, track:master and effect:N IDs.
    MixerGraph {
        /// The validated graph operation; persistence belongs to the frontend.
        operation: crate::mixer_graph::commands::GraphAction,
    },
    /// Read the current arrangement and stable track/clip IDs. Use read_notes for note data.
    Inspect {},
    /// Lint notes, harmony and vocals, optionally rendering audio to check the mix. Mechanical checks include too many notes struck at once, bars too dense to hear, held minor seconds, muddy low seconds, held notes outside both the written key and chord, avoid notes, duplicate or inaudible notes, impossible pitches, and bars that sound chords with no chord written (fix: the chords the notes spell, when one per bar is unambiguous). It also flags a singer asked for two notes at once and sung notes with no lyric. audio=true also renders the mix and each sounding track (seconds of work) to find clipping, a mix far too loud or quiet, tracks that play notes but make no sound, single notes that sound off their written pitch or with no pitch, notes written into a chord that the instrument does not play (a one-note-at-a-time sound, a full voice pool, a preset with no sample there), and stretches that cancel when summed to mono. Returns diagnostics with stable ids, ticks/bars, note {clip,index} refs and an obvious fix when one exists; pass those ids to apply_lint_fixes. No edits. Passing lint is not musical quality, and a finding may be deliberate: judge it against the user's intent before changing anything. ignore_rules lists what the user chose to ignore, with their reason when written; never undo or work around those.
    LintProject {
        /// Also render and measure the audio. Default false.
        #[serde(default)]
        audio: bool,
        /// Optional first one-based bar to report.
        #[schemars(range(min = 1))]
        start_bar: Option<u32>,
        /// Optional number of bars to report from start_bar.
        #[schemars(range(min = 1))]
        bars: Option<u32>,
        /// Zero-based first diagnostic, for paging.
        #[serde(default)]
        offset: usize,
        /// Page size, 1..64; default 32.
        #[serde(default = "lint_limit")]
        #[schemars(range(min = 1, max = 64))]
        limit: usize,
    },
    /// Apply the obvious fixes of diagnostics returned by lint_project, by id, as one Undo step. Only diagnostics that still exist in the current document are fixed; audio diagnostics need a lint_project audio=true at the current revision. Returns what was applied and what was not. Diagnostics without a fix need a musical decision: edit the notes yourself instead.
    ApplyLintFixes {
        /// 1..64 diagnostic ids from lint_project.
        #[schemars(length(min = 1, max = 64))]
        ids: Vec<String>,
    },
    /// Ignore one lint_project finding the user agreed is deliberate or a false positive: its rule stops being reported in the chosen scope, with the reason recorded beside it, as one Undo step. Call it only after the user agreed in the conversation; the host still asks them to confirm. Never use it to make a song pass its checks, and never ignore a finding you could fix.
    IgnoreLint {
        /// The diagnostic id from lint_project.
        id: String,
        /// Where the rule stops being reported: clip (default: the finding's one clip), track (its track), section (the section it starts in) or song.
        #[serde(default)]
        scope: LintIgnoreScope,
        /// Why it is kept, in the user's words where they gave them; 1..512 bytes.
        reason: String,
    },
    /// Read bounded scan/measurement failures after searching. Does not rescan.
    InstrumentDiagnostics {
        /// Zero-based first diagnostic.
        #[serde(default)]
        offset: usize,
        /// Page size, 1..16.
        #[serde(default = "sound_search_limit")]
        #[schemars(range(min = 1, max = 16))]
        limit: usize,
    },
    /// Inspect actual rendered audio and score without saving: mel image, levels, piano roll and up to 128 harmony_events including within-bar chord/key changes. Event tick is absolute (960 per quarter); bar/beat are 1-based, tick_in_beat uses the meter's beat, start_seconds is relative to the inspected range. Check harmony_events_truncated; inspect_project retains the full harmony maps. Choose the range: section (with instance for a repeat, default the first), start_bar with bars, or nothing for the whole song; at most 60 seconds. Frame the picture: the piano roll fits the notes' octaves unless low_pitch/high_pitch zoom it, and low_hz/high_hz spread the mel bands over one register. Visual interpretation is not listening. Use the same range before and after editing.
    InspectAudio {
        /// A section label exactly as inspect_project lists it, such as サビ.
        section: Option<String>,
        /// Which occurrence of section, from 1; default the first.
        #[schemars(range(min = 1))]
        instance: Option<usize>,
        /// First bar of an explicit range, from 1; give bars with it.
        #[schemars(range(min = 1))]
        start_bar: Option<u32>,
        /// Number of bars in the explicit range, 1..32; the range must fit in 60 seconds.
        #[schemars(range(min = 1, max = 32))]
        bars: Option<u32>,
        /// Optional track ID for solo routing; omit for the mix.
        track: Option<u64>,
        /// Lowest MIDI pitch the piano roll shows; default fits the notes, a whole octave from C.
        #[schemars(range(max = 127))]
        low_pitch: Option<u8>,
        /// Highest MIDI pitch the piano roll shows; default fits the notes, up to a B.
        #[schemars(range(max = 127))]
        high_pitch: Option<u8>,
        /// Lowest frequency of the mel panel in Hz; default 0.
        #[schemars(range(min = 0.0, max = 19_900.0))]
        low_hz: Option<f64>,
        /// Highest frequency of the mel panel in Hz, at least 100 above low_hz; default 20000.
        #[schemars(range(min = 100.0, max = 20_000.0))]
        high_hz: Option<f64>,
    },
    /// Measure per-track balance, 6-band spectral profile, stereo width/panning and vocal/foreground masking in one read-only call. Renders the mix and active tracks (at 24 kHz, up to 30 seconds) through their inserts, faders, pans and bus sends, reporting warnings first: 1–4 kHz presence masking against the foreground, buried/detached foreground, 2–5 kHz upper-mid harshness, 150–400 Hz low-mid buildup, centered backing crowding, mono collapse and flat chorus-vs-verse dynamics. Omit section and start_bar/bars to automatically analyze the first chorus or drop against a verse, falling back to the first non-frame section. Measurement, not listening; changes nothing.
    MixBalance {
        /// Primary section label as inspect_project lists it (e.g. サビ or Chorus); omit for auto-selection.
        section: Option<String>,
        /// Which occurrence of section, from 1; default the first.
        #[schemars(range(min = 1))]
        instance: Option<usize>,
        /// First bar of an explicit range, from 1; give bars with it.
        #[schemars(range(min = 1))]
        start_bar: Option<u32>,
        /// Number of bars in the explicit range, 1..32.
        #[schemars(range(min = 1, max = 32))]
        bars: Option<u32>,
        /// Optional second section label (e.g. Verse 1 or Aメロ) to compare loudness and spectrum against.
        compare_section: Option<String>,
        /// Optional explicit foreground track IDs; inferred from singer/lead tracks when omitted.
        #[serde(default)]
        #[schemars(length(max = 16))]
        foreground_tracks: Vec<u64>,
    },
    /// Measure how each register's loudness repeats, in beats: a modulation spectrogram of the rendered mix (or one track), each octave band's envelope resampled onto the score's beat grid and Fourier-transformed again. Peaks say what pulses and how often: 1 cycle per beat is a hit on every beat, 2 eighths in 4/4, 4 sixteenths, 3 triplets, per_bar once a bar. Depth is the envelope's swing as a fraction of its mean (0.1 faint, 0.5 clear, above 1 separated hits); short hits also show at whole multiples of their rate, so the slowest strong peak is the pulse. Choose the region: section (every occurrence, or one with instance), each_section to compare all sections from one render, start_bar with bars, or nothing for the whole song; at most 240 seconds per region. Returns a picture (bands low to high, beat rates on a log axis) and per-band peaks and rhythm depths. Measurement, not listening; changes nothing.
    ModulationSpectrum {
        /// A section label exactly as inspect_project lists it, such as サビ.
        section: Option<String>,
        /// Which occurrence of section, from 1; omit to measure every occurrence.
        #[schemars(range(min = 1))]
        instance: Option<usize>,
        /// Measure every named section separately, in song order (at most 16).
        #[serde(default)]
        each_section: bool,
        /// First bar of an explicit range, from 1; give bars with it.
        #[schemars(range(min = 1))]
        start_bar: Option<u32>,
        /// Number of bars in the explicit range, 1..256.
        #[schemars(range(min = 1, max = 256))]
        bars: Option<u32>,
        /// Optional track ID for solo routing; omit for the mix.
        track: Option<u64>,
        /// third_octave (default, 30 bands) or octave (10 bands, coarser and shorter).
        #[serde(default)]
        bands: crate::modulation::Bands,
    },
    /// Hear the open song yourself as 48 kHz stereo WAV audio with spectral, stereo and peak measurements: pass section or start_bar/bars (omit for the whole mix up to ten minutes), tracks to solo non-destructively, include_tail for endings, or compare_to an earlier audition_id for before/after A/B comparison. Offered only to a model that accepts audio. Supply tracks to solo one or more tracks non-destructively (e.g. [vocal, guitar] to hear masking, [drums, bass] for groove) without changing mixer switches; set include_tail true to hear ending reverb/release decay. To hear an edit, call it again on the same bars/section/tracks with compare_to set to an earlier audition_id: you then receive before, then after, at one common protective gain. Returns audition_id, revision, exact WAV measurements, spectral bands and stereo image; up to four IDs are retained, fewer when they are long. Judge only what you actually hear. No save or Undo.
    Listen {
        /// A section label exactly as inspect_project lists it, such as サビ or Chorus.
        section: Option<String>,
        /// Which occurrence of section, from 1; default the first.
        #[schemars(range(min = 1))]
        instance: Option<usize>,
        /// First bar of an explicit range, starting at 1; give bars with it. Omit section and start_bar/bars for the whole song.
        #[schemars(range(min = 1))]
        start_bar: Option<u32>,
        /// Number of bars in an explicit range, at least 1, fitting at most ten minutes.
        #[schemars(range(min = 1))]
        bars: Option<u32>,
        /// Optional track IDs (1..16) to solo non-destructively through their buses/master; omit for the full mix.
        #[serde(default)]
        #[schemars(length(max = 16))]
        tracks: Vec<u64>,
        /// Include instrument/reverb tail after the range (useful for endings/outros); default false.
        #[serde(default)]
        include_tail: bool,
        /// Opaque audition_id from this open document, with the same bars, timing, tracks and include_tail.
        compare_to: Option<String>,
    },

    /// Search instruments by name words, resemblance to a returned sound (like) or a monophonic
    /// instrument audio file (audio), 0..1 targets on the sound map's axes (brightness, attack
    /// speed, held sustain level, noise) and measured envelope ranges; with none of them it
    /// browses. Translate impressions into targets yourself. Inspect returned axes, envelope and
    /// relative distance, then render a musical phrase before adopting. Copy returned sound IDs
    /// into set_instrument. Retry indexing results later without refreshing. Shared by desktop
    /// Agent and MCP.
    SearchInstruments {
        /// Name words, like, audio, targets and envelope ranges; all optional.
        request: crate::SoundSearch,
        /// Rescan only on the first page; invalidates existing acoustic measurements.
        #[serde(default)]
        refresh: bool,
    },
    /// Search and rank drum kits acoustically across built-in drum machines, loaded SoundFont
    /// bank-128 kits and saved drum patches. Supports name filtering, acoustic resemblance to a
    /// returned kit (`like`), and 0..1 targets on brightness, low-end weight, decay length and
    /// noise. Copy any returned `id` directly into `set_instrument` or `setup_tracks`.
    SearchDrums {
        /// Words that must all occur in the kit name, library or tags.
        #[serde(default)]
        name: Option<String>,
        /// A drum kit `id` returned by `search_drums`: rank other kits by acoustic resemblance.
        #[serde(default)]
        like: Option<String>,
        /// Optional 0..1 targets on brightness, weight, decay and noise.
        #[serde(default)]
        targets: crate::DrumTargets,
        /// Restrict results to one sound origin.
        #[serde(default)]
        source: Option<crate::SoundSource>,
        /// Case-insensitive library name substring filter.
        #[serde(default)]
        library: Option<String>,
        /// Maximum results, 1..50; defaults to 10.
        #[serde(default = "default_drum_search_limit")]
        #[schemars(range(min = 1, max = 50))]
        limit: usize,
        /// Rescan the library catalog before measuring drum kits.
        #[serde(default)]
        refresh: bool,
    },
    /// Patch, replace, ornament (trill/tremolo/roll/grace/flam), or shape (velocity/gate/timing/groove ramp/arch) notes atomically in 1..16 clips. For patch and replace, bar is the 1-based song bar (as in add_clip, not counted from the clip), beat is 1-based within that bar in the meter's beat (quarter in 4/4, eighth in 6/8), fractional for subdivisions (2.5 offbeat, 2.25 sixteenth, 2.333 triplet), and length_beats counts the same beat. Attacks must sit on a straight subdivision down to an eighth of a beat or a triplet down to a sixth; anything between is refused with the nearest choices, so use swing/humanize performance for feel. Velocity is normalized 0..1, never MIDI 0..127; for example {"pitch":60,"bar":5,"beat":1,"length_beats":1,"velocity":0.75}. Use input {"kind":"inline","edits":[...]} or {"kind":"file","source_path":"/absolute/notes.json"}, never both. Edits are typed objects, not JSON strings; expected_revision belongs at the top level. Read read_notes first and supply its revision. Patch indices address original storage order. Preserves recipes, curves, metadata on updated notes and performance. Identical replacements are no-ops.
    /// To write repeated strokes or pickups use an inline edit such as `{"kind":"ornament","clip":1,"figure":"trill","step_ticks":120,"indices":[0,2]}`. Use storage indices from read_notes, or omit indices for all notes. Optional min_ticks filters by length. Trill and grace take a signed semitone interval (default +2). Tremolo, roll and flam repeat the original pitch. This rewrites selected notes within their original time span. Use only on instruments or drums.
    EditNotes {
        /// Exact content revision from the latest read_notes or inspect_project, or from the
        /// answer of the last command that changed the document.
        expected_revision: String,
        /// One patch or replacement per clip, at most 65536 resulting notes total.
        #[schemars(length(min = 1, max = 16))]
        edits: Vec<note_editing::NoteEdit>,
    },
    /// Read 1..8 MIDI clip pages in one call. Copy each clip from inspect_project tracks[].clips[].clip or add_clip's clip result, never tracks[].track or add_track's track result. Track IDs and clip IDs are different addresses. Each request is `{clip:<returned clip ID>,offset:0}`; offset defaults to zero. Returns one shared revision and clips containing up to 128 notes each with song bar, beat and length_beats in the same units edit_notes takes (each clip also reports its bars `[first,last]`; on_grid:false marks a stored attack between subdivisions), normalized velocity 0..1, original zero-based storage indices (`index`) and a stable timeline rank (`timeline_index`). Pages remain in storage order so edits address the original indices; sort by `timeline_index` for lyric and phrase work. The rank uses start position then storage index as its tie-break. Follow each clip's next_offset; truncated is explicit. Do not edit between pages. Pass the top-level revision to edit_notes; stale indices are rejected. Every command that changes the document also answers with the new revision, so an empty clip from add_clip can take edit_notes without being read first. A clip that carries authored bend or controller lanes also lists them in authored_curves as `{kind,number,points}`, in the shape edit_clip_curve's curve takes; an absent field means the clip has none, so never sweep controller numbers to find them.
    ReadNotes {
        /// Up to eight distinct clip pages; omitted offset starts at zero.
        #[schemars(length(min = 1, max = 8))]
        clips: Vec<note_editing::NoteRead>,
    },
    /// Add one empty track and return its numeric track ID. Pass kind as one string, for example {"name":"Drums","kind":"drum"}. Instrument and drum tracks start with a default sound; then use set_instrument with an ID from search_instruments. Use add_clip followed by edit_notes to write music. The host owns persistence.
    AddTrack {
        /// The exact desired name; must contain non-whitespace text.
        #[schemars(length(min = 1))]
        name: String,
        /// One string: instrument, drum, singer, audio or bus. Never an array or instrument ID.
        kind: TrackKind,
    },
    /// Rename a track using its stable numeric ID from inspect_project or add_track.
    RenameTrack {
        /// Stable track ID.
        track: u64,
        /// New name; must contain non-whitespace text.
        #[schemars(length(min = 1))]
        name: String,
    },
    /// Add a layer (an instrument track playing another melodic or singer track's notes, for doubling or splitting a part), read or reshape it, or detach it into notes of its own. Shape filters by source key range and top/bottom voice, then transposes and scales velocity/length and shifts by quarter notes; omitted fields keep their values. A layer has no clips of its own: edit the source's notes. Drums cannot be followed.
    Layer {
        /// Add, read, shape or detach.
        operation: layers::Operation,
    },
    /// Remove one track and its clips. Layers following it are detached first, keeping their sound.
    RemoveTrack {
        /// Stable track ID.
        track: u64,
    },
    /// Replace the sound of an instrument or drum track using a built-in plugin ID or an exact ID from search_instruments. The built-in game sound-effect instrument is auris.synth.sfx. Keeps notes, clips, mixer and effects. Replacing the instrument clears its old parameter automation. SoundFonts must already be loaded; search IDs expire on refresh, library changes, bounded handle eviction, or restart.
    SetInstrument {
        /// Stable track ID.
        track: u64,
        /// Built-in plugin ID, or an exact ID returned by search_instruments.
        #[serde(rename = "sound_id")]
        instrument: String,
    },

    /// Measure the whole mix, apply a common gain toward target_lufs under a true-peak ceiling, and measure again. Finish every song with this after the last sound, note or fader change. Keeps relative balance and the master fader. With source gain automation, uses a dedicated master gain insert before the final limiter and preserves all lanes. When the master chain ends in auris.fx.limiter (new projects have one), its ceiling is set to ceiling_db and peaks may be pushed up to 6 dB into it; without one the loudest moment alone limits the result, which leaves drum-heavy mixes several dB short. The measured result may fall short at fader or peak limits. Persistence follows the host.
    NormalizeMix {
        /// Desired integrated loudness, -60 to -6 LUFS; defaults to the middle of the range the song's style asks for (a loop -17, dance -10), or -14, the streaming level, when the style names none.
        #[schemars(range(min = -60, max = -6))]
        target_lufs: Option<f32>,
        /// Maximum reconstructed peak, -12 to 0 dBTP; defaults to -1.
        #[schemars(range(min = -12, max = 0))]
        ceiling_db: Option<f32>,
    },

    /// Add an empty MIDI clip to an instrument, drum or singer track and return its numeric clip ID. start_bar is 1-based in the project's meter; bars is a duration. A line that enters before its barline (a pickup, 弱起) needs a clip that starts before it: pickup_beats opens the clip that many beats before start_bar, and it may overlap the end of the clip before as long as their notes do not sound together; lint_project then reports the overlap, and its fix ends the clip before where this one begins. Audio and bus tracks cannot hold MIDI clips.
    AddClip {
        /// Stable track ID.
        track: u64,
        /// Exact clip name; must contain non-whitespace text.
        #[schemars(length(min = 1))]
        name: String,
        /// First bar, starting at 1.
        #[schemars(range(min = 1))]
        start_bar: u32,
        /// Duration in bars, 1 through 1024.
        #[schemars(range(min = 1, max = 1024))]
        bars: u32,
        /// Beats before start_bar at which the clip begins instead, in the meter's beat (quarter in 4/4, eighth in 6/8) and at most one bar: 1 opens the clip on the last beat of the bar before, 0.5 on its last offbeat. The clip still ends where start_bar + bars ends. Write the pickup notes at their own song positions, in bar start_bar - 1. Omit for a clip that starts on the barline.
        #[serde(default)]
        pickup_beats: Option<f64>,
    },
    /// Generate a new MIDI phrase on an existing instrument or drum track using the project's key, chords and meter. Write melodic harmony with edit_harmony first; drum parts use the track's sound assignments. part is lead, chords, pad, arp, bass, drums, kick, snare or hat. A drum part is struck for the section most of it lies in: softer in a verse, harder in a chorus, hardest in the last chorus; settings.intensity overrides it. settings.groove chooses what a kit plays (four-on-the-floor, half-time, breakbeat and others), so give each section its own. A drum part is refused when the track's sound has no note assigned to its roles. Returns clip ID, note count, seed, intensity and, for a drum or bass part, the groove; zero notes is an empty clip, not a finished phrase. Existing clips are preserved. One Undo removes the new clip; persistence follows the host.
    GeneratePhrase {
        /// Stable instrument or drum track ID from inspect_project or add_track.
        track: u64,
        /// Melodic parts require an instrument track; drum parts require a drum track. A singer track takes lead only: the take arrives without a recipe, moved by octaves into a singing range, ready for write_lyrics.
        #[schemars(extend("enum" = ["lead", "chords", "pad", "arp", "bass", "drums", "kick", "snare", "hat"]))]
        part: String,
        /// First bar, starting at 1, in the project's meter.
        #[schemars(range(min = 1))]
        start_bar: u32,
        /// Duration in bars, 1 through 1024.
        #[schemars(range(min = 1, max = 1024))]
        bars: u32,
        /// Deterministic take seed; a different seed selects a different take. Omitted, an
        /// unused one is drawn at random and returned, so the take can be asked for again.
        #[serde(default)]
        seed: Option<u64>,
        /// Optional starting controls: density, pitch range, a grid rhythm and its subdivision,
        /// a lead's motif, groove, intensity, dynamics, syncopation, fill, voices, strum,
        /// low_root, figure and style. The notes are written straight; a swung groove such as
        /// shuffle, or one in the drums under the phrase, sets the clip's swing. Change it with
        /// set_performance swing_percent.
        #[serde(default)]
        settings: recipes::PhraseSettings,
    },

    /// Set and enable a playback loop using a 1-based start bar and duration. Undo restores both the region and its enabled state.
    SetLoop {
        /// First bar, starting at 1.
        #[schemars(range(min = 1))]
        start_bar: u32,
        /// Loop duration in bars, 1 through 1024.
        #[schemars(range(min = 1, max = 1024))]
        bars: u32,
    },

    /// Create 1..16 tracks atomically: {name, kind, sound_id?, drum_assignments?, clips?: [{name, start_bar, bars, pickup_beats?}]}. Returns IDs and revision.
    SetupTracks {
        /// Track specs, 1..16.
        #[schemars(
            with = "Vec<serde_json::Map<String, serde_json::Value>>",
            length(min = 1, max = 16)
        )]
        tracks: Vec<LiveSetupTrack>,
    },

    /// Write song key (e.g. C major, A minor) and 1..32 section harmony entries using Roman-numeral chords (e.g. ["I","vi","IV","V7"]): {start_bar, bars, key?, chords?, section?, clear_*?}.
    SetHarmony {
        /// Optional song starting key at bar 1.
        #[serde(default)]
        key: Option<String>,
        /// Section entries, 1..32.
        #[schemars(
            with = "Vec<serde_json::Map<String, serde_json::Value>>",
            length(min = 1, max = 32)
        )]
        sections: Vec<HarmonySectionSpec>,
    },

    /// Generate 1..64 MIDI phrases atomically across tracks and sections using the project's key, chords, style and meter (write harmony with set_harmony/edit_harmony first for melodic parts). Best for drafting standard section-by-section drums, bass, chords, pad or arp backing, which you can then refine with edit_notes; use edit_notes directly for vocal/foreground melodies, signature riffs, countermelodies, unison hits, or solo/chamber pieces. Each item takes {track, part, start_bar, bars, seed?, settings?}; set settings.groove per section on drums and optional settings.figure on bass/chords/arp (power on chords for driving root-and-fifth power chords; generated bass follows the drums' groove on the same bars, or the project genre's default groove). For a stop before the next section, give every part ending there the same settings.break_beats. Items may come in any order: drums are written first, then leads, then the parts that follow them, and clips are returned in the order asked for. Pass settings.foreground_clips on chords/arp to make room around hand-authored lead clips, and omit placeholder clips in setup_tracks on tracks filled here.
    GeneratePhrases {
        /// Phrase specs, 1..64.
        #[schemars(length(min = 1, max = 64))]
        phrases: Vec<PhraseSpec>,
    },

    /// Edit 1..32 clips atomically: {clip, operation} (edit_clip shape).
    EditClips {
        /// Clip operations, 1..32.
        #[schemars(
            with = "Vec<serde_json::Map<String, serde_json::Value>>",
            length(min = 1, max = 32)
        )]
        operations: Vec<BatchClipEdit>,
    },

    /// Write lyrics across 1..16 singer clips atomically ({clip, text, reading?, from?}): put original lyric expression (kanji/mixed script, never hiragana-only readings) in text because it populates the song-wide lyrics lane used for video export, and put sung kana pronunciation in reading. In reading, write particles/fixed は/へ as わ/え (or space-separated), sung long /oo/ as お/ー keeping both moras (今日→きょお, しよう→しよお, 笑おう→わらおお), sung long /ee/ as え/ー (時計→とけえ, 綺麗→きれえ), and 言う as ゆう so they are never misread without a dictionary; separate multiple lines in one clip with '\n' in both text and reading, and '|'-grouped note_reading from analyze_lyrics is supported.
    WriteLyricsBatch {
        /// Lyric writes, 1..16.
        #[schemars(
            with = "Vec<serde_json::Map<String, serde_json::Value>>",
            length(min = 1, max = 16)
        )]
        writes: Vec<BatchLyricWrite>,
    },

    /// Run 1..8 instrument searches in one call (search_instruments shape).
    SearchInstrumentsBatch {
        /// Search requests, 1..8.
        #[schemars(
            with = "Vec<serde_json::Map<String, serde_json::Value>>",
            length(min = 1, max = 8)
        )]
        requests: Vec<crate::SoundSearch>,
        /// Rescan before first search.
        #[serde(default)]
        refresh: bool,
    },
}

impl Command {
    /// Whether every local file this command names is a project-workspace path.
    ///
    /// The permission policy lets such a file operation run without asking, so this reads only
    /// the text, exactly as [`Session::agent_path`](crate::Session) will: a path is a workspace
    /// path when [`crate::workspace_relative`] accepts it. `false` for commands without files.
    pub fn uses_only_workspace(&self) -> bool {
        let inside = |path: &str| crate::workspace_relative(path).is_some();
        match self {
            Self::ImportAudio { path, .. }
            | Self::ImportMidi { path, .. }
            | Self::VerifyRender { path, .. } => inside(path),
            Self::LoadSample { samples, .. } => {
                !samples.is_empty() && samples.iter().all(|sample| inside(&sample.path))
            }
            Self::ExportMidi { output } => inside(output),
            Self::ExportTimeline { output, audio, .. } => {
                inside(output) && audio.as_deref().is_none_or(inside)
            }
            Self::Render {
                destination,
                analysis,
                ..
            } => {
                inside(destination.target())
                    && analysis
                        .as_ref()
                        .is_none_or(|request| inside(&request.manifest_path))
            }
            Self::SearchInstruments { request, .. } => request.audio.as_deref().is_some_and(inside),
            Self::SearchInstrumentsBatch { requests, .. } => {
                requests.iter().any(|request| request.audio.is_some())
                    && requests
                        .iter()
                        .filter_map(|request| request.audio.as_deref())
                        .all(inside)
            }
            _ => false,
        }
    }

    /// Whether this operation can change the document; file output alone does not change it.
    pub fn is_mutating(&self) -> bool {
        match self {
            Self::EditNotes { edits, .. } => edits.is_empty()
                || !edits.iter().all(
                    |e| matches!(e,note_editing::NoteEdit::Shape{settings,..} if settings.preview),
                ),
            Self::ImportTranscription { preview, .. } => !preview,
            Self::AudioAssets { operation } => operation.is_mutating(),
            Self::RepairLyrics { request } => request.apply,
            Self::History { operation } => !matches!(operation, HistoryOperation::Read),
            Self::Checkpoints { operation, .. } => operation.is_mutating(),
            Self::SourceMaterial { operation } => operation.is_mutating(),
            Self::Automation { operation, .. } => !operation.is_read_only(),
            Self::EditRecipe { operation, .. } => !operation.is_read_only(),
            Self::MixerGraph { operation } => !operation.is_read_only(),
            Self::EditClipCurve { operation, .. } => !operation.is_read_only(),
            Self::EditGlissando { operation, .. } => operation.is_mutating(),
            Self::EditDynamics { operation, .. } => operation.is_mutating(),
            Self::EditTimeline { operation } => !operation.is_read_only(),
            Self::Layer { operation } => !operation.is_read_only(),
            Self::SetPerformance { .. } => true,
            Self::PluginState { operation, .. } => operation.is_mutating(),
            Self::Inspect {}
            | Self::ReportStatus { .. }
            | Self::MelodyShape { .. }
            | Self::LyricAccent { .. }
            | Self::LyricRhythm { .. }
            | Self::ArrangementShape {}
            | Self::LintProject { .. }
            | Self::SuggestIssueReport { .. }
            | Self::OfferChoices { .. }
            | Self::ExecutionTrace { .. }
            | Self::SuggestHarmony { .. }
            | Self::AnalyzeLyrics { .. }
            | Self::DiagnoseSong { .. }
            | Self::InspectInstrument { .. }
            | Self::InspectPerformance { .. }
            | Self::ListVoices { .. }
            | Self::MeasureVoiceRange { .. }
            | Self::SearchVoices { .. }
            | Self::InspectSinger { .. }
            | Self::SoundDesign { .. }
            | Self::InspectAudio { .. }
            | Self::MixBalance { .. }
            | Self::ModulationSpectrum { .. }
            | Self::Listen { .. }
            | Self::ReadNotes { .. }
            | Self::SearchInstruments { .. }
            | Self::SearchDrums { .. }
            | Self::SearchInstrumentsBatch { .. }
            | Self::InstrumentDiagnostics { .. }
            | Self::Render { .. }
            | Self::Preview { .. }
            | Self::ExportMidi { .. }
            | Self::ExportTimeline { .. }
            | Self::VerifyRender { .. }
            | Self::Workspace { .. } => false,
            _ => true,
        }
    }
    /// The inspection an `inspect_audio` command asks for; `None` for every other command.
    pub fn inspection_request(&self) -> Option<crate::audio_inspection::InspectionRequest> {
        let Self::InspectAudio {
            section,
            instance,
            start_bar,
            bars,
            track,
            low_pitch,
            high_pitch,
            low_hz,
            high_hz,
        } = self
        else {
            return None;
        };
        Some(crate::audio_inspection::InspectionRequest {
            section: section.clone(),
            instance: *instance,
            start_bar: *start_bar,
            bars: *bars,
            track: *track,
            low_pitch: *low_pitch,
            high_pitch: *high_pitch,
            low_hz: *low_hz,
            high_hz: *high_hz,
        })
    }
    /// The audition a `listen` command asks for; `None` for every other command.
    pub fn listening_request(&self) -> Option<crate::audio_audition::ListeningRequest> {
        let Self::Listen {
            section,
            instance,
            start_bar,
            bars,
            tracks,
            include_tail,
            compare_to,
        } = self
        else {
            return None;
        };
        Some(crate::audio_audition::ListeningRequest {
            section: section.clone(),
            instance: *instance,
            start_bar: *start_bar,
            bars: *bars,
            tracks: tracks.clone(),
            include_tail: *include_tail,
            compare_to: compare_to.clone(),
        })
    }

    /// Whether execution requires detached work and an owner-side continuation.
    pub fn needs_worker(&self) -> bool {
        matches!(
            self,
            Self::NormalizeMix { .. }
                | Self::AudioAssets { .. }
                | Self::SoundDesign { .. }
                | Self::Accompaniment { .. }
                | Self::ListVoices { .. }
                | Self::MeasureVoiceRange { .. }
                | Self::SearchVoices { .. }
                | Self::SetSingerVoice { .. }
                | Self::Sing { .. }
                | Self::Render { .. }
                | Self::Preview { .. }
                | Self::ExportMidi { .. }
                | Self::ExportTimeline { .. }
                | Self::VerifyRender { .. }
                | Self::LintProject { audio: true, .. }
                | Self::ImportAudio { .. }
                | Self::LoadSample { .. }
                | Self::ImportMidi { .. }
                | Self::Checkpoints { .. }
                | Self::MixBalance { .. }
                | Self::ModulationSpectrum { .. }
        )
    }
}

/// Where an ignored lint rule stops being reported, relative to the finding it was taken from.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LintIgnoreScope {
    /// The one clip the finding's notes are in.
    #[default]
    Clip,
    /// The finding's track.
    Track,
    /// The section the finding starts in.
    Section,
    /// The whole song.
    Song,
}

/// Types of empty tracks the agent can add.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// A melodic instrument.
    Instrument,
    /// A percussion instrument.
    Drum,
    /// A singing track.
    Singer,
    /// An audio track.
    Audio,
    /// A mixer bus.
    Bus,
}

/// One static instrument parameter edit in native descriptor units.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstrumentControl {
    /// Stable instrument or drum track ID.
    pub track: u64,
    /// Exact parameter key returned by inspect_instrument.
    pub param: String,
    /// Numeric value or a named choice advertised by this instrument.
    pub value: ControlValue,
}

/// A static parameter setting in native units or by its displayed option.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum ControlValue {
    /// Existing numeric wire format.
    Number(f32),
    /// Choice name resolved independently for each instrument.
    Choice(String),
}

fn technique_control(d: &auris_core::ParamDescriptor) -> bool {
    !d.read_only
        && !d.choices.is_empty()
        && ["technique", "articulation"]
            .iter()
            .any(|key| d.key.eq_ignore_ascii_case(key) || d.name.eq_ignore_ascii_case(key))
}

impl InstrumentControl {
    fn resolve(self, session: &mut Session) -> Result<crate::InstrumentParamEdit, String> {
        let track = TrackId(self.track);
        let mut param = self.param;
        let value = match self.value {
            ControlValue::Number(value) => value,
            ControlValue::Choice(name) => {
                if name.trim().is_empty() || name.len() > 256 {
                    return Err("Choice must contain 1..256 bytes".into());
                }
                let descriptors = session.instrument_descriptors(track);
                let technique = param == "technique";
                let label = name.trim();
                let lower = label.to_ascii_lowercase();
                let alias = match lower.as_str() {
                    "pizz" => "pizzicato",
                    "harmonic" => "harmonics",
                    "pull" => "pop",
                    other => other,
                };
                let mut found = None;
                for d in descriptors.iter().filter(|d| {
                    if technique {
                        technique_control(d)
                    } else {
                        d.key.as_ref() == param
                    }
                }) {
                    for (i, choice) in d.choices.iter().enumerate() {
                        if choice.eq_ignore_ascii_case(label)
                            || (technique && choice.eq_ignore_ascii_case(alias))
                        {
                            if found.is_some() {
                                return Err("Ambiguous instrument choice. Use an exact key and numeric value".into());
                            }
                            found = Some((d.key.to_string(), i as f32));
                        }
                    }
                }
                let (key,value)=found.ok_or_else(||format!("Track {} does not advertise this choice for {param}. See inspect_instrument for supported techniques",track.0))?;
                param = key;
                value
            }
        };
        Ok(crate::InstrumentParamEdit {
            track,
            param,
            value,
        })
    }
}

/// Adds the document revision to a command's JSON object answer, unless it carries one already.
///
/// edit_notes and edit_clip_curve take the revision read_notes returns. A command that changed
/// the document and answered without one left the model a read for nothing but the new hash:
/// a fifth of all read_notes calls in the workshop logs came straight after add_clip. Commands
/// that already name a `revision` keep theirs, whatever it means to them.
fn with_document_revision(
    text: String,
    revision: impl FnOnce() -> Result<String, String>,
) -> String {
    let Ok(serde_json::Value::Object(mut answer)) = serde_json::from_str(&text) else {
        return text;
    };
    if answer.contains_key("revision") {
        return text;
    }
    let Ok(revision) = revision() else {
        return text;
    };
    answer.insert("revision".into(), revision.into());
    serde_json::Value::Object(answer).to_string()
}

/// Rewrites every number with more than six decimals, outside string literals, in the shortest
/// form that reads back as the same `f32`.
///
/// Parameters, gains and pans are `f32`; widened to `f64` for JSON they print their binary
/// error (0.7799999713897705 for 0.78), and seconds computed in `f64` print sixteen digits.
/// Each costs the model a dozen tokens for nothing it can use, on every reading of a mixer or
/// an inspection. Seven significant digits are more than any value here is set or heard to.
/// Integers, short decimals and anything inside quotes are left alone.
fn trim_float_noise(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut in_string = false;
    while at < bytes.len() {
        let byte = bytes[at];
        if in_string {
            if byte == b'\\' {
                let end = (at + 2).min(bytes.len());
                out.push_str(&text[at..end]);
                at = end;
                continue;
            }
            in_string = byte != b'"';
        } else if byte == b'"' {
            in_string = true;
        } else if byte.is_ascii_digit() && (at == 0 || !is_word_byte(bytes[at - 1])) {
            let start = at;
            let mut end = at;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let mut decimals = 0;
            if end + 1 < bytes.len() && bytes[end] == b'.' && bytes[end + 1].is_ascii_digit() {
                end += 1;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                    decimals += 1;
                }
            }
            let token = &text[start..end];
            let ends_word = end < bytes.len() && is_word_byte(bytes[end]);
            match token.parse::<f64>() {
                Ok(value) if decimals > 6 && !ends_word && (value as f32).is_finite() => {
                    out.push_str(&(value as f32).to_string());
                }
                _ => out.push_str(token),
            }
            at = end;
            continue;
        }
        let width = text[at..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&text[at..at + width]);
        at += width;
    }
    out
}

/// The preset a requested phrase part names.
fn phrase_preset(part: &str) -> Result<ClipPreset, String> {
    ClipPreset::parse(part).ok_or_else(|| {
        format!(
            "Unknown part '{part}'; use lead, chords, pad, arp, bass, drums, kick, snare or hat"
        )
    })
}

/// When a part of a batch is written, relative to the others.
///
/// A bass takes the groove of the drums already under it, and chords and arpeggios make room
/// for a lead already there, so whatever is read goes first.
fn writing_order(preset: ClipPreset) -> u8 {
    match preset {
        ClipPreset::Drums | ClipPreset::Kick | ClipPreset::Snare | ClipPreset::Hat => 0,
        ClipPreset::Lead => 1,
        ClipPreset::Chords | ClipPreset::Pad | ClipPreset::Arp | ClipPreset::Bass => 2,
    }
}

/// Whether a byte continues a word or a number, so a digit beside it is not a number of its own.
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'e' | b'E')
}

impl Session {
    /// Execute a file-free command against this session, preserving ordinary undo semantics.
    ///
    /// A command that changes the document answers with its new `revision` when its answer is
    /// a JSON object, so the next edit_notes need not read the notes again only to learn it.
    pub fn agent_command(&mut self, command: Command) -> Result<String, String> {
        self.agent_command_with_plugin_paths(command, &[])
    }

    /// Run a live command using the frontend's additional plugin search folders.
    pub fn agent_command_with_plugin_paths(
        &mut self,
        command: Command,
        plugin_paths: &[std::path::PathBuf],
    ) -> Result<String, String> {
        let trace = if matches!(command, Command::ExecutionTrace { .. }) {
            None
        } else {
            self.trace_call_begin()
        };
        let name = if trace.is_some() {
            serde_json::to_value(&command)
                .ok()
                .and_then(|v| v["action"].as_str().map(str::to_owned))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let before = self.revision();
        let result = self
            .with_agent_history(|session| session.execute_agent_command(command, plugin_paths))
            .map(|text| {
                let text = trim_float_noise(&text);
                if self.revision() == before {
                    return text;
                }
                with_document_revision(text, || self.agent_document_revision())
            });
        self.trace_call_end(trace, &name, result.is_ok());
        result
    }

    fn execute_agent_command(
        &mut self,
        command: Command,
        plugin_paths: &[std::path::PathBuf],
    ) -> Result<String, String> {
        let error = |error: crate::SessionError| error.to_string();
        match command {
            Command::SuggestIssueReport { suggestion } => {
                suggestion.validate()?;
                Ok(serde_json::json!({"suggestion":suggestion,"published":false,"private_context_included":false,"next":"The desktop offers a report invitation. The human must open the draft and explicitly approve each private context category. No permission to disclose or publish has been granted."}).to_string())
            }
            Command::OfferChoices { card } => {
                card.validate()?;
                Ok(serde_json::json!({"shown":true,"multiple":card.multiple,"options":card.options.len(),"next":"The desktop shows the card. End your turn now without choosing for the user; the pick arrives as the user's next message."}).to_string())
            }
            Command::ExecutionTrace { operation } => self.execution_trace(operation),
            Command::SuggestHarmony { request } => self.agent_suggest_harmony(request),
            Command::AnalyzeLyrics {
                text,
                readings,
                fit,
            } => serde_json::to_string(&self.analyze_lyrics_fitted(&text, &readings, &fit)?)
                .map_err(|e| e.to_string()),
            Command::DiagnoseSong { comparisons } => {
                if comparisons.is_empty() {
                    return Err("Pass nonempty comparisons".into());
                }
                let report = self.diagnose_clip_lyrics(&comparisons)?;
                let mut value = serde_json::to_value(report).map_err(|e| e.to_string())?;
                value["revision"] = self.agent_document_revision()?.into();
                Ok(value.to_string())
            }
            Command::RepairLyrics { request } => {
                self.repair_lyrics(&request).map(|v| v.to_string())
            }
            Command::History { operation } => self.agent_history(operation),
            Command::EditVocalNotes {
                clip,
                expected_revision,
                edits,
            } => self.agent_edit_vocal_notes(clip, expected_revision, edits),
            Command::Automation {
                target,
                operation,
                expected_revision,
            } => self.agent_automation(target, operation, expected_revision),
            Command::EditRecipe {
                clips,
                drum_voice,
                operation,
            } => self.agent_edit_recipe(clips, drum_voice, operation),
            Command::SetDrumAssignment {
                track,
                role,
                note,
                remove,
                remap_clips,
            } => {
                if note.is_some() == remove || note.is_some_and(|note| note > 127) {
                    return Err("Supply note within 0..127, or remove:true without note".into());
                }
                if remove && remap_clips {
                    return Err(
                        "remap_clips needs a note to move generated hits to; remove does not take it"
                            .into(),
                    );
                }
                let role = serde_json::from_value::<auris_core::project::DrumRole>(role.into())
                    .map_err(|_| "Unknown drum role")?;
                let track = TrackId(track);
                let changed = match note {
                    Some(note) if remap_clips => {
                        self.set_drum_assignment_remapping(track, role, note)
                    }
                    note => self.set_drum_assignment(track, role, note),
                }
                .map_err(|e| e.to_string())?;
                Ok(serde_json::json!({"track":track.0,"changed":changed,"assignments":self.drum_assignments(track)}).to_string())
            }
            Command::EditTimeline { operation } => self.agent_edit_timeline(operation),
            Command::EditClip { clip, operation } => self.agent_edit_clip(clip, operation),
            Command::EditClipCurve {
                clip,
                curve,
                operation,
                expected_revision,
            } => self.agent_clip_curve(clip, curve, operation, expected_revision),
            Command::EditGlissando {
                clip,
                operation,
                expected_revision,
            } => self.agent_edit_glissando(clip, operation, expected_revision),
            Command::EditDynamics {
                clip,
                operation,
                expected_revision,
            } => self.agent_edit_dynamics(clip, operation, expected_revision),
            Command::InspectInstrument { track, offset } => {
                let track = TrackId(track);
                if self
                    .project()
                    .track(track)
                    .and_then(|t| t.kind.as_instrument())
                    .is_none()
                {
                    return Err("Expected instrument or drum track".into());
                }
                let descriptors = self.instrument_descriptors(track).to_vec();
                if offset > descriptors.len() {
                    return Err("Offset exceeds parameter count".into());
                }
                let parameters: Vec<_> = descriptors
                    .iter()
                    .skip(offset)
                    .take(32)
                    .map(|descriptor| {
                        let target = crate::ParamTarget::Instrument {
                            track,
                            param: descriptor.id,
                        };
                        self.agent_parameter_report(target, descriptor)
                    })
                    .collect();
                let next = offset + parameters.len();
                let mut report = serde_json::json!({"track":track.0,"parameters":parameters,"total":descriptors.len(),"next_offset":(next < descriptors.len()).then_some(next)});
                if offset == 0
                    && self
                        .project()
                        .track(track)
                        .and_then(|t| t.kind.as_instrument())
                        .is_some_and(|i| {
                            auris_sampler::plays_project_recordings(
                                &i.instrument_id,
                                &i.instrument_state,
                            )
                        })
                {
                    report["sample_map"] = self.agent_sample_map_report(track)["zones"].take();
                }
                if offset == 0
                    && self
                        .project()
                        .track(track)
                        .and_then(|t| t.kind.as_instrument())
                        .is_some_and(|i| i.instrument_id == crate::prism::PRISM_ID)
                {
                    let patch = self.prism_patch(track);
                    report["prism_patch"] = serde_json::json!({
                        "modulations": patch.modulations,
                        "fx_order": patch.fx_order,
                        "lfo_point_counts": patch.lfo_shapes.iter().map(|s| s.points.len()).collect::<Vec<_>>(),
                        "custom_tables": patch.custom_tables.iter().map(|t| t.as_ref().map(|d| &d.name)).collect::<Vec<_>>(),
                        "hint": "Use plugin_state (read/write UTF-8 JSON) to edit Prism modulations, MSEG LFO shapes, FX rack order, or custom wavetables."
                    });
                }
                let techniques: Vec<_> = descriptors
                    .iter()
                    .filter(|d| technique_control(d))
                    .map(|d| serde_json::json!({"param":d.key,"choices":d.choices}))
                    .collect();
                if !techniques.is_empty() {
                    report["techniques"] = serde_json::json!(techniques)
                }
                Ok(report.to_string())
            }
            Command::EditSampleMap {
                track,
                edits,
                remove,
            } => self.agent_edit_sample_map(TrackId(track), edits, remove),
            Command::SetInstrumentParams {
                edits,
                expected_revision,
            } => {
                if let Some(expected) = expected_revision
                    && self.agent_document_revision()? != expected
                {
                    return Err("Stale document revision; preview the instrument again before applying edits".into());
                }
                let edits: Vec<_> = edits
                    .into_iter()
                    .map(|edit| edit.resolve(self))
                    .collect::<Result<_, _>>()?;
                serde_json::to_string(&self.set_instrument_params(&edits)?)
                    .map_err(|e| e.to_string())
            }
            Command::ComposeCue { cue } => {
                serde_json::to_string(&self.compose_cue(&cue).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())
            }
            Command::DesignSfx { track, design } => {
                serde_json::to_string(&self.design_sfx(TrackId(track), &design)?)
                    .map_err(|e| e.to_string())
            }
            Command::PluginState { track, operation } => {
                use crate::session::plugin_state::{PluginStateOperation, decode_state};
                let track = TrackId(track);
                match operation {
                    PluginStateOperation::Read => {
                        serde_json::to_string(&self.plugin_state(track).map_err(error)?)
                    }
                    PluginStateOperation::Write {
                        expected_revision,
                        encoding,
                        state,
                    } => {
                        let bytes = decode_state(encoding, &state).map_err(error)?;
                        serde_json::to_string(
                            &self
                                .set_plugin_state(track, &bytes, &expected_revision)
                                .map_err(error)?,
                        )
                    }
                }
                .map_err(|e| e.to_string())
            }
            Command::InspectPerformance { clip, drum_voice } => {
                self.agent_inspect_performance(ClipId(clip), drum_voice.as_deref())
            }
            Command::SetPerformance {
                clip,
                track,
                clips,
                drum_voice,
                preset,
                settings,
                edits,
            } => {
                let single_given = clip.is_some()
                    || track.is_some()
                    || !clips.is_empty()
                    || preset.is_some()
                    || settings.is_some()
                    || drum_voice.is_some();
                let batch = if !edits.is_empty() {
                    if single_given {
                        return Err(
                            "Use either `edits` or top-level clip/track/clips/preset/settings, not both"
                                .into(),
                        );
                    }
                    edits
                } else {
                    vec![performance::PerformanceEdit {
                        clip,
                        track,
                        clips,
                        drum_voice,
                        preset,
                        settings: settings.map(|b| *b),
                    }]
                };
                self.agent_set_performance_edits(batch)
            }
            Command::EditHarmony {
                start_bar,
                bars,
                key,
                chords,
                section,
                clear_chords,
                clear_key,
                clear_section,
            } => self.agent_edit_harmony_clearing(
                start_bar,
                bars,
                harmony::HarmonyWrite {
                    key: key.as_deref(),
                    chords: chords.as_deref(),
                    section: section.as_deref(),
                    clear_chords,
                    clear_key,
                    clear_section,
                },
            ),
            Command::WriteLyrics {
                clip,
                text,
                reading,
                from,
            } => {
                if text.trim().is_empty() || text.len() > 16384 {
                    return Err("text must contain lyrics within 16384 UTF-8 bytes".into());
                }
                if reading
                    .as_ref()
                    .is_some_and(|reading| reading.len() > 16384)
                {
                    return Err("reading must fit within 16384 UTF-8 bytes".into());
                }
                let (track, target) = self
                    .project()
                    .midi_clip(ClipId(clip))
                    .ok_or("Unknown MIDI clip ID")?;
                if !self
                    .project()
                    .track(track)
                    .is_some_and(|t| t.kind.is_singer())
                {
                    return Err("write_lyrics requires a singer clip".into());
                }
                if target.notes.is_empty() || from.is_some_and(|from| from >= target.notes.len()) {
                    return Err(
                        "from must be a current zero-based note index from read_notes".into(),
                    );
                }
                let mut indices: Vec<_> = (0..target.notes.len()).collect();
                indices.sort_by_key(|i| (target.notes[*i].start, *i));
                let first = from
                    .map(|from| {
                        indices
                            .iter()
                            .position(|i| *i == from)
                            .ok_or("Unknown note index")
                    })
                    .transpose()?
                    .unwrap_or(0);
                let indices = &indices[first..];
                self.begin_transaction(crate::Edit::WriteLyrics);
                let written = match self.write_lyrics_with_sokuon_rests(
                    ClipId(clip),
                    indices,
                    &text,
                    reading.as_deref(),
                ) {
                    Ok(written) => written,
                    Err(failure) => {
                        self.end_transaction();
                        let mut detail = error(failure);
                        detail.push_str(&self.lyric_write_error_hint(
                            &text,
                            reading.as_deref(),
                            indices.len(),
                        ));
                        return Err(detail);
                    }
                };
                let lines = self.written_lyric_lines(
                    ClipId(clip),
                    &written.filled_indices,
                    &text,
                    reading.as_deref(),
                );
                self.annotate_written_lines(&lines);
                // The notes are kana, one mora each; the clip is named in the written spelling,
                // every lyric line it holds, so a verse written line by line names it whole.
                if let Some(name) = self.written_clip_name(ClipId(clip), &text) {
                    let _ = self.rename_clip(ClipId(clip), name);
                }
                self.end_transaction();
                let mut answer = serde_json::json!({
                    "filled": written.filled,
                    "available": indices.len(),
                    "clip_name": self.midi_clip(ClipId(clip)).map(|clip| &clip.name),
                    "lyric_annotation": lines.iter().map(|line| serde_json::json!({"text":line.text,"start_tick":line.start.raw(),"end_tick":line.end.raw()})).collect::<Vec<_>>(),
                    "unsaved": true
                });
                if written.sokuon_rests > 0 {
                    answer["sokuon_rests"] = written.sokuon_rests.into();
                }
                if written.filled < indices.len() {
                    answer["unfilled_notes"] = (indices.len() - written.filled).into();
                }
                let hints = self.lyric_pronunciation_hints(
                    ClipId(clip),
                    &written.filled_indices,
                    &text,
                    reading.as_deref(),
                );
                if !hints.is_empty() {
                    answer["pronunciation_hints"] = hints.into();
                }
                if let Some(warnings) = self.singer_score_warnings(track) {
                    answer["score_warnings"] = warnings;
                }
                Ok(answer.to_string())
            }
            Command::EditLyrics { operation } => self.agent_edit_lyrics(operation),
            Command::EditComments { operation } => self.agent_edit_comments(operation),
            Command::Workspace { folder } => self.agent_list_workspace(folder.as_deref()),
            Command::InspectSinger {
                track,
                offset,
                section_offset,
            } => self.agent_inspect_singer(TrackId(track), offset, section_offset),
            command @ (Command::AudioAssets { .. }
            | Command::SoundDesign { .. }
            | Command::Accompaniment { .. }
            | Command::ListVoices { .. }
            | Command::MeasureVoiceRange { .. }
            | Command::SearchVoices { .. }
            | Command::SetSingerVoice { .. }
            | Command::Sing { .. }
            | Command::Render { .. }
            | Command::Preview { .. }
            | Command::ExportMidi { .. }
            | Command::ExportTimeline { .. }
            | Command::VerifyRender { .. }
            | Command::LintProject { audio: true, .. }
            | Command::ImportAudio { .. }
            | Command::LoadSample { .. }
            | Command::ImportMidi { .. }
            | Command::Checkpoints { .. }
            | Command::MixBalance { .. }
            | Command::ModulationSpectrum { .. }) => {
                let cancelled = std::sync::atomic::AtomicBool::new(false);
                let mut job = self.begin_agent_job(command, crate::Settings::load())?;
                loop {
                    match self.continue_agent_job(job.run(&cancelled)?, &cancelled)? {
                        AgentStep::Work(next) => job = next,
                        AgentStep::Done(text) => return Ok(text),
                    }
                }
            }
            Command::ImportTranscription {
                draft,
                name,
                at_tick,
                preview,
                expected_revision,
                preview_digest,
            } => {
                let rejection = |code: &str| {
                    serde_json::json!({"error": {"code":code,"repreview_required":true}})
                        .to_string()
                };
                let multitrack =
                    matches!(draft.as_ref(), crate::TranscriptionDraft::Multitrack { .. });
                if !preview && multitrack && expected_revision.is_none() {
                    return Err(rejection("transcription_revision_required"));
                }
                if !preview
                    && expected_revision.as_ref().is_some_and(|expected| {
                        self.agent_document_revision().as_ref() != Ok(expected)
                    })
                {
                    return Err(rejection("transcription_revision_mismatch"));
                }
                let digest = draft.preview_digest(&name, at_tick)?;
                if !preview && multitrack && preview_digest.as_deref() != Some(&digest) {
                    return Err(rejection(if preview_digest.is_none() {
                        "transcription_preview_required"
                    } else {
                        "transcription_preview_mismatch"
                    }));
                }
                if preview {
                    draft.validate()?;
                    let report = if let crate::TranscriptionDraft::Multitrack { transcription } =
                        draft.as_ref()
                    {
                        self.import_multitrack_transcription(transcription, &name, at_tick, true)
                    } else {
                        Ok(serde_json::json!({"preview":true,"notes":draft.note_count(),"at_tick":at_tick,"revision":self.agent_document_revision()?}).to_string())
                    }?;
                    let mut report: serde_json::Value =
                        serde_json::from_str(&report).map_err(|e| e.to_string())?;
                    report["preview_digest"] = digest.into();
                    Ok(report.to_string())
                } else {
                    self.agent_import_draft(*draft, name, at_tick)
                }
            }
            Command::MixerGraph { operation } => self
                .apply_mixer_graph(&operation)
                .map(|report| report.to_string()),
            Command::LintProject {
                audio: false,
                start_bar,
                bars,
                offset,
                limit,
            } => {
                let request = lint::LintRequest::new(start_bar, bars, offset, limit)?;
                self.agent_lint_report(&request)
            }
            Command::ApplyLintFixes { ids } => self.agent_apply_lint_fixes(&ids),
            Command::IgnoreLint { id, scope, reason } => {
                self.agent_ignore_lint(&id, scope, &reason)
            }
            Command::InstrumentDiagnostics { offset, limit } => self
                .sound_library_job(plugin_paths)
                .diagnostics(offset, limit),
            Command::SearchInstruments { request, refresh } => {
                self.sound_library_job(plugin_paths).run(request, refresh)
            }
            Command::SearchDrums {
                name,
                like,
                targets,
                source,
                library,
                limit,
                refresh,
            } => self.search_drum_kits(
                crate::DrumSearchQuery {
                    name: name.as_deref(),
                    like: like.as_deref(),
                    targets,
                    source,
                    library: library.as_deref(),
                    limit,
                    refresh,
                },
                plugin_paths,
            ),
            Command::EditNotes {
                expected_revision,
                edits,
            } => self.agent_edit_notes(&expected_revision, edits),
            Command::SourceMaterial { operation } => self.agent_source_material(operation),
            Command::ArrangementShape {} => Ok(
                crate::session::arrangement_shape::arrangement_shape(self.project()).to_string(),
            ),
            Command::LyricAccent { track, accents } => self
                .lyric_accent(TrackId(track), &accents)
                .and_then(|report| serde_json::to_string(&report).map_err(|e| e.to_string())),
            Command::LyricRhythm { track } => self
                .lyric_rhythm(TrackId(track))
                .and_then(|report| serde_json::to_string(&report).map_err(|e| e.to_string())),
            Command::MelodyShape { track, score } => {
                if score {
                    self.agent_check_score(TrackId(track))
                } else {
                    crate::session::melody_shape::melody_shape(self.project(), TrackId(track))
                        .map(|report| report.to_string())
                }
            }
            Command::ReportStatus { issue: Some(_), .. } => {
                Err("Production reports require a Workshop candidate".into())
            }
            Command::ReportStatus { status, .. } => report_status(&status)
                .map(|status| serde_json::json!({ "shown": status }).to_string()),
            Command::Inspect {} => {
                let project = self.project();
                let tracks: Vec<_> = project
                    .tracks
                    .iter()
                    .map(|track| {
                        let clips: Vec<_> = if let Some(clips)=track.kind.note_clips() {
                            clips.iter().map(|clip|with_loop_end(serde_json::json!({"clip":clip.id.0,"name":clip.name,"start_tick":clip.start.raw(),"length_ticks":clip.length.raw(),"note_count":clip.notes.len()}), clip.start, clip.length, clip.sounding_length())).collect()
                        } else if let Some(audio)=track.kind.as_audio() {
                            audio.clips.iter().map(|clip|with_loop_end(serde_json::json!({"clip":clip.id.0,"name":clip.name,"start_tick":clip.start.raw(),"length_ticks":project.audio_clip_length_ticks(clip).raw(),"gain_db":clip.gain_db,"source_bpm":clip.source_bpm,"follows_tempo":clip.follows_tempo,"fade_in_frames":clip.fade_in_frames,"fade_out_frames":clip.fade_out_frames,"source_frames":clip.length_frames,"source_sample_rate":project.audio_sources.get(&clip.source).map(|source|source.sample_rate),"fade_in_curve":clip.fade_in_curve,"fade_out_curve":clip.fade_out_curve}), clip.start, project.audio_clip_length_ticks(clip), project.audio_clip_sounding_ticks(clip))).collect()
                        } else { Vec::new() };
                        serde_json::json!({"track":track.id.0, "name":track.name,
                        "kind":track.kind.label(), "mixer":mixer_summary(&track.mixer), "clips":clips,"drum_assignments":self.drum_assignments(track.id),
                        "instrument":track.kind.as_instrument().map(|inner| &inner.instrument_id),
                        "layer":track.kind.layer().map(|source| serde_json::json!({"follows":source.track.0,"shape":layers::shape_json(&source.shape)})),
                        "soundfont_preset":self.track_preset(track.id)})
                    })
                    .collect();
                Ok(serde_json::json!({"title":(!self.is_untitled()).then(|| self.document_title()), "tracks":tracks, "revision":self.agent_document_revision()?,
                    "document_instance":self.document_instance(), "session_revision":self.revision(),
                    "verification_regions":crate::production_record::verification_regions(project),
                    "phase_facts":crate::production_record::phase_facts(self),
                    "sample_rate":project.sample_rate,"duration_seconds":project.duration_seconds(), "harmony":project.harmony,
                    "style":project.style, "sections":project.sections, "lyrics":lyric_annotation::lyric_lines_json(project), "comments":comments::comments_json(project), "tempo_map":project.tempo_map, "signatures":project.signatures, "loop_region":project.loop_region, "loop_enabled":project.loop_enabled, "ticks_per_quarter":Ticks::QUARTER.raw()})
                .to_string())
            }
            Command::InspectAudio { .. } => {
                let request = command
                    .inspection_request()
                    .ok_or("Expected inspect_audio")?;
                let report = self
                    .audio_inspection_job(&request)?
                    .run(&std::sync::atomic::AtomicBool::new(false))?;
                serde_json::to_string(&report).map_err(|e| e.to_string())
            }
            Command::Listen { .. } => {
                // The whole `Audition`, clips included: the door that delivers the audio
                // parses it back, and a text-only door must not call this at all.
                let request = command.listening_request().ok_or("Expected listen")?;
                let job = self.begin_listening_request(&request)?;
                let result = job.run(&std::sync::atomic::AtomicBool::new(false))?;
                serde_json::to_string(&self.continue_listening(result)?).map_err(|e| e.to_string())
            }
            Command::ReadNotes { clips } => self.agent_read_notes(&clips),
            Command::AddTrack { name, kind } => {
                if name.trim().is_empty() {
                    return Err("A track needs a name".into());
                }
                let id = match kind {
                    TrackKind::Instrument => {
                        self.add_default_instrument_track(name).map_err(error)?
                    }
                    TrackKind::Drum => self.add_default_drum_track(name).map_err(error)?,
                    TrackKind::Singer => self.add_singer_track(name),
                    TrackKind::Audio => self.add_audio_track(name),
                    TrackKind::Bus => self.add_bus_track(name),
                };
                Ok(serde_json::json!({"track":id.0,"unsaved":true}).to_string())
            }
            Command::RenameTrack { track, name } => {
                if name.trim().is_empty() {
                    return Err("A track needs a name".into());
                }
                self.rename_track(TrackId(track), name).map_err(error)?;
                Ok("Renamed track".into())
            }
            Command::Layer { operation } => self.agent_layer(operation),
            Command::RemoveTrack { track } => {
                self.remove_track(TrackId(track)).map_err(error)?;
                Ok("Removed track".into())
            }
            Command::SetInstrument { track, instrument } => {
                if self.registry().has_instrument(&instrument) {
                    self.set_track_instrument(TrackId(track), &instrument)
                        .map_err(error)?;
                } else {
                    self.use_library_sound(TrackId(track), &instrument, plugin_paths)?;
                }
                Ok("Changed instrument. Mixer settings stayed the same; inspect_audio again because the new sound may be much louder or quieter.".into())
            }
            Command::NormalizeMix {
                target_lufs,
                ceiling_db,
            } => {
                let style = crate::session::style_checks::style_checks(self.project().style);
                let off_style = off_style_target(target_lufs, style.loudness).unwrap_or_default();
                let target_lufs = target_lufs.unwrap_or_else(|| style.loudness_target());
                let ceiling_db = ceiling_db.unwrap_or(crate::session::NEW_DOCUMENT_CEILING_DB);
                if let Some(last) = self.settled_mix.as_ref()
                    && last.matches(self.revision(), target_lufs, ceiling_db)
                {
                    return Ok(format!(
                        "Unchanged mix. Reusing measured {:.1} LUFS, {:.1} dBTP. Target {:.1} LUFS, ceiling {:.1} dBTP. No further gain pass needed. Check the balance before any more edits.{off_style}",
                        last.lufs, last.peak, target_lufs, ceiling_db
                    ));
                }
                self.settled_mix = None;
                let report = self.normalize_mix(target_lufs, ceiling_db).map_err(error)?;
                let reached = report.after.lufs.unwrap_or(f32::NEG_INFINITY);
                let stage = match (report.limited, target_lufs - reached > 1.0) {
                    (true, _) => " The master limiter holds the ceiling.",
                    (false, true) => {
                        " The master chain has no limiter, so the loudest peak stopped the lift; insert auris.fx.limiter last on the master with mixer_graph and normalize again."
                    }
                    (false, false) => "",
                };
                let within = (reached - target_lufs).abs() <= 0.8;
                let stalled = report.offset_db.abs() < 0.05 && target_lufs - reached > 0.8;
                if (within || stalled)
                    && report.after.true_peak_db <= ceiling_db + 0.1
                    && reached.is_finite()
                {
                    self.settled_mix = Some(SettledMix {
                        revision: self.revision(),
                        target: target_lufs,
                        ceiling: ceiling_db,
                        lufs: reached,
                        peak: report.after.true_peak_db,
                    });
                }
                let guidance = if within && self.settled_mix.is_some() {
                    " Within target tolerance; do not call normalize_mix again unless you change sounds or faders."
                } else if stalled {
                    " Ceiling-limited; tame loud track peaks or adjust the limiter first."
                } else {
                    ""
                };
                let control = report.trim_slot.map_or_else(
                    || "source faders".to_owned(),
                    |slot| format!("master normalization gain (slot {})", slot.0),
                );
                Ok(format!(
                    "Moved {control} {:+.2} dB. Mix {:.1} -> {:.1} LUFS; true peak {:.1} -> {:.1} dBTP. Target {:.1} LUFS, ceiling {:.1} dBTP.{stage}{guidance}{off_style} Inspect_audio again before judging the sound.",
                    report.offset_db,
                    report.before.lufs.unwrap_or(f32::NEG_INFINITY),
                    reached,
                    report.before.true_peak_db,
                    report.after.true_peak_db,
                    target_lufs,
                    ceiling_db
                ))
            }
            Command::AddClip {
                track,
                name,
                start_bar,
                bars,
                pickup_beats,
            } => {
                if name.trim().is_empty() || start_bar == 0 || !(1..=1024).contains(&bars) {
                    return Err("Use a name, start_bar >= 1 and bars 1..1024".into());
                }
                let end = start_bar.checked_add(bars).ok_or("Bar range overflow")?;
                let signatures = &self.project().signatures;
                let pickup = clip_pickup(signatures, start_bar, pickup_beats)?;
                let start = signatures.bar_start(start_bar) - pickup;
                let length = signatures.bar_start(end) - start;
                let id = self
                    .add_midi_clip(TrackId(track), name, start, length)
                    .map_err(error)?;
                Ok(serde_json::json!({"track":track,"clip":id.0,"start_tick":start.raw(),"length_ticks":length.raw(),"unsaved":true}).to_string())
            }
            Command::GeneratePhrase {
                track,
                part,
                start_bar,
                bars,
                seed,
                settings,
            } => {
                let mut result = self.agent_generate_phrase(&PhraseSpec {
                    track,
                    part,
                    start_bar,
                    bars,
                    seed,
                    settings,
                })?;
                result["unsaved"] = true.into();
                Ok(result.to_string())
            }
            Command::SetLoop { start_bar, bars } => {
                if start_bar == 0 || !(1..=1024).contains(&bars) {
                    return Err("Use start_bar >= 1 and bars 1..1024".into());
                }
                let end_bar = start_bar.checked_add(bars).ok_or("Bar range overflow")?;
                let start = self.project().signatures.bar_start(start_bar);
                let end = self.project().signatures.bar_start(end_bar);
                self.set_agent_loop_region(start, end);
                Ok("Set playback loop".into())
            }
            Command::SetupTracks { tracks } => {
                if !(1..=16).contains(&tracks.len()) {
                    return Err("tracks must contain 1..16 items".into());
                }
                for (index, item) in tracks.iter().enumerate() {
                    if item.name.trim().is_empty() || item.name.chars().count() > 160 {
                        return Err(format!(
                            "tracks[{index}]: track name must be 1..160 characters"
                        ));
                    }
                    if item.sound_id.is_some()
                        && !matches!(item.kind, TrackKind::Instrument | TrackKind::Drum)
                    {
                        return Err(format!(
                            "tracks[{index}]: sound_id requires an instrument or drum track"
                        ));
                    }
                    if !item.drum_assignments.is_empty() && !matches!(item.kind, TrackKind::Drum) {
                        return Err(format!(
                            "tracks[{index}]: drum_assignments requires a drum track"
                        ));
                    }
                    if !item.clips.is_empty()
                        && matches!(item.kind, TrackKind::Audio | TrackKind::Bus)
                    {
                        return Err(format!(
                            "tracks[{index}]: audio or bus track cannot hold MIDI clips"
                        ));
                    }
                    for (cidx, clip) in item.clips.iter().enumerate() {
                        if clip.name.trim().is_empty()
                            || clip.start_bar == 0
                            || !(1..=1024).contains(&clip.bars)
                            || clip.start_bar.checked_add(clip.bars).is_none()
                        {
                            return Err(format!(
                                "tracks[{index}].clips[{cidx}]: use a name, start_bar >= 1 and bars 1..1024"
                            ));
                        }
                    }
                }
                self.begin_transaction(crate::Edit::AddInstrumentTrack);
                let built = (|| -> Result<Vec<serde_json::Value>, String> {
                    let mut out = Vec::with_capacity(tracks.len());
                    for item in tracks {
                        let id = match item.kind {
                            TrackKind::Instrument => self
                                .add_default_instrument_track(&item.name)
                                .map_err(error)?,
                            TrackKind::Drum => {
                                self.add_default_drum_track(&item.name).map_err(error)?
                            }
                            TrackKind::Singer => self.add_singer_track(&item.name),
                            TrackKind::Audio => self.add_audio_track(&item.name),
                            TrackKind::Bus => self.add_bus_track(&item.name),
                        };
                        if let Some(sound) = &item.sound_id {
                            self.use_library_sound(id, sound, plugin_paths)?;
                        }
                        for mapping in item.drum_assignments {
                            if mapping.note > 127 {
                                return Err("drum note must be 0..127".into());
                            }
                            let role = serde_json::from_value::<auris_core::project::DrumRole>(
                                mapping.role.into(),
                            )
                            .map_err(|_| "Unknown drum role")?;
                            self.set_drum_assignment(id, role, Some(mapping.note))
                                .map_err(error)?;
                        }
                        let mut created_clips = Vec::with_capacity(item.clips.len());
                        for clip in item.clips {
                            let end = clip
                                .start_bar
                                .checked_add(clip.bars)
                                .ok_or("Bar range overflow")?;
                            let signatures = &self.project().signatures;
                            let pickup =
                                clip_pickup(signatures, clip.start_bar, clip.pickup_beats)?;
                            let start = signatures.bar_start(clip.start_bar) - pickup;
                            let length = signatures.bar_start(end) - start;
                            let cid = self
                                .add_midi_clip(id, &clip.name, start, length)
                                .map_err(error)?;
                            created_clips.push(serde_json::json!({
                                "clip": cid.0,
                                "name": clip.name,
                                "start_tick": start.raw(),
                                "length_ticks": length.raw(),
                            }));
                        }
                        out.push(serde_json::json!({
                            "track": id.0,
                            "name": item.name,
                            "sound_id": item.sound_id,
                            "clips": created_clips,
                        }));
                    }
                    Ok(out)
                })();
                match built {
                    Ok(created) => {
                        self.end_transaction();
                        Ok(serde_json::json!({"tracks": created, "unsaved": true}).to_string())
                    }
                    Err(err) => {
                        self.revert_transaction();
                        Err(err)
                    }
                }
            }
            Command::SetHarmony { key, sections } => {
                self.agent_edit_harmony_batch(key.as_deref(), &sections)
            }
            Command::GeneratePhrases { phrases } => {
                if !(1..=64).contains(&phrases.len()) {
                    return Err("phrases must contain 1..64 items".into());
                }
                // Some parts read what others have already put in the document, so the order
                // they are written in is the music's and only the answer's is the caller's.
                let mut order = Vec::with_capacity(phrases.len());
                for (index, spec) in phrases.iter().enumerate() {
                    let preset = phrase_preset(&spec.part)
                        .map_err(|error| format!("phrases[{index}]: {error}"))?;
                    order.push((writing_order(preset), index));
                }
                order.sort_unstable();
                self.begin_transaction(crate::Edit::GenerateClip);
                let mut clips = vec![serde_json::Value::Null; phrases.len()];
                for (_, index) in order {
                    match self.agent_generate_phrase(&phrases[index]) {
                        Ok(item) => clips[index] = item,
                        Err(error) => {
                            self.revert_transaction();
                            return Err(format!("phrases[{index}]: {error}"));
                        }
                    }
                }
                self.end_transaction();
                Ok(
                    serde_json::json!({"clips": clips, "count": clips.len(), "unsaved": true})
                        .to_string(),
                )
            }
            Command::EditClips { operations } => {
                let pairs = operations
                    .into_iter()
                    .map(|item| (item.clip, item.operation))
                    .collect();
                self.agent_edit_clips_batch(pairs)
            }
            Command::WriteLyricsBatch { writes } => {
                if !(1..=16).contains(&writes.len()) {
                    return Err("writes must contain 1..16 lyric entries".into());
                }
                self.begin_transaction(crate::Edit::WriteLyrics);
                let mut out = Vec::with_capacity(writes.len());
                let mut errors: Vec<String> = Vec::new();
                let mut singer_tracks: Vec<TrackId> = Vec::new();
                for (index, item) in writes.into_iter().enumerate() {
                    if item.text.trim().is_empty() || item.text.len() > 16384 {
                        errors.push(format!(
                            "writes[{index}]: text must contain lyrics within 16384 UTF-8 bytes"
                        ));
                        continue;
                    }
                    if item
                        .reading
                        .as_ref()
                        .is_some_and(|reading| reading.len() > 16384)
                    {
                        errors.push(format!(
                            "writes[{index}]: reading must fit within 16384 UTF-8 bytes"
                        ));
                        continue;
                    }
                    let Some((track, target)) = self.project().midi_clip(ClipId(item.clip)) else {
                        errors.push(format!(
                            "writes[{index}]: Unknown MIDI clip ID {}",
                            item.clip
                        ));
                        continue;
                    };
                    if !self
                        .project()
                        .track(track)
                        .is_some_and(|t| t.kind.is_singer())
                    {
                        errors.push(format!(
                            "writes[{index}]: write_lyrics requires a singer clip"
                        ));
                        continue;
                    }
                    if !singer_tracks.contains(&track) {
                        singer_tracks.push(track);
                    }
                    if target.notes.is_empty()
                        || item.from.is_some_and(|from| from >= target.notes.len())
                    {
                        errors.push(format!(
                            "writes[{index}]: from must be a current zero-based note index"
                        ));
                        continue;
                    }
                    let mut indices: Vec<_> = (0..target.notes.len()).collect();
                    indices.sort_by_key(|i| (target.notes[*i].start, *i));
                    let first = match item.from {
                        Some(from) => match indices.iter().position(|i| *i == from) {
                            Some(pos) => pos,
                            None => {
                                errors.push(format!("writes[{index}]: Unknown note index"));
                                continue;
                            }
                        },
                        None => 0,
                    };
                    let indices = &indices[first..];
                    let written = match self.write_lyrics_with_sokuon_rests(
                        ClipId(item.clip),
                        indices,
                        &item.text,
                        item.reading.as_deref(),
                    ) {
                        Ok(written) => written,
                        Err(err) => {
                            let mut detail = format!(
                                "writes[{index}] (clip {}, available={}): {err}",
                                item.clip,
                                indices.len()
                            );
                            detail.push_str(&self.lyric_write_error_hint(
                                &item.text,
                                item.reading.as_deref(),
                                indices.len(),
                            ));
                            errors.push(detail);
                            continue;
                        }
                    };
                    let lines = self.written_lyric_lines(
                        ClipId(item.clip),
                        &written.filled_indices,
                        &item.text,
                        item.reading.as_deref(),
                    );
                    self.annotate_written_lines(&lines);
                    if let Some(name) = self.written_clip_name(ClipId(item.clip), &item.text) {
                        let _ = self.rename_clip(ClipId(item.clip), name);
                    }
                    let mut entry = serde_json::json!({
                        "clip": item.clip,
                        "filled": written.filled,
                        "available": indices.len(),
                        "clip_name": self.midi_clip(ClipId(item.clip)).map(|c| &c.name),
                    });
                    if written.sokuon_rests > 0 {
                        entry["sokuon_rests"] = written.sokuon_rests.into();
                    }
                    if written.filled < indices.len() {
                        entry["unfilled_notes"] = (indices.len() - written.filled).into();
                    }
                    let hints = self.lyric_pronunciation_hints(
                        ClipId(item.clip),
                        &written.filled_indices,
                        &item.text,
                        item.reading.as_deref(),
                    );
                    if !hints.is_empty() {
                        entry["pronunciation_hints"] = hints.into();
                    }
                    out.push(entry);
                }
                if !errors.is_empty() {
                    self.revert_transaction();
                    return Err(errors.join("\n"));
                }
                self.end_transaction();
                let mut response = serde_json::json!({
                    "results": out,
                    "count": out.len(),
                    "unsaved": true,
                });
                let warnings: Vec<_> = singer_tracks
                    .into_iter()
                    .filter_map(|track| {
                        self.singer_score_warnings(track)
                            .map(|w| serde_json::json!({"track": track.0, "warnings": w}))
                    })
                    .collect();
                if !warnings.is_empty() {
                    response["score_warnings"] = warnings.into();
                }
                Ok(response.to_string())
            }
            Command::SearchInstrumentsBatch { requests, refresh } => self
                .sound_library_job(plugin_paths)
                .run_batch(requests, refresh, None),
        }
    }

    /// Generates one requested phrase and describes what was written: the shared body of the
    /// single and the batch command, so that a phrase answers alike through either.
    fn agent_generate_phrase(&mut self, spec: &PhraseSpec) -> Result<serde_json::Value, String> {
        let &PhraseSpec {
            track,
            start_bar,
            bars,
            ref settings,
            ..
        } = spec;
        if start_bar == 0 || !(1..=1024).contains(&bars) {
            return Err("Use start_bar >= 1 and bars 1..1024".into());
        }
        let range = settings.range()?;
        let preset = phrase_preset(&spec.part)?;
        let after = start_bar.checked_add(bars).ok_or("Bar range overflow")?;
        let start = self.project().signatures.bar_start(start_bar);
        let end = self.project().signatures.bar_start(after);
        if !preset.is_drums()
            && self
                .project()
                .harmony
                .events_in(start, end, &self.project().signatures)
                .is_empty()
        {
            return Err(format!(
                "No chords in bars {start_bar}..{}; use set_harmony or edit_harmony before generating a melodic phrase",
                after - 1
            ));
        }
        if range.is_some() && preset.is_drums() {
            return Err("range is for melodic parts; a drum part has no register".into());
        }
        let seed = spec.seed.unwrap_or_else(|| self.fresh_seed());
        let mut recipe = ClipRecipe::new(preset, seed);
        let heard = settings.apply(&mut recipe)?;
        if preset.is_drums() {
            self.require_drum_sounds(TrackId(track), preset)?;
        }
        let section = (preset.is_drums() && settings.intensity.is_none())
            .then(|| crate::session::arrangement_shape::drum_intensity(self.project(), start, end))
            .flatten();
        if let Some((_, intensity)) = &section {
            recipe.intensity = *intensity;
        }
        let intensity = recipe.intensity;
        let foreground = settings
            .foreground_clips
            .as_deref()
            .filter(|_| matches!(preset, ClipPreset::Chords | ClipPreset::Arp));
        if let Some(ids) = foreground
            && !(1..=16).contains(&ids.len())
        {
            return Err("foreground_clips requires 1..16 clip IDs".into());
        }
        let (clip, foreground_status) = self
            .generate_clip_with_foreground(
                TrackId(track),
                start,
                end - start,
                recipe,
                range,
                settings.groove.is_some(),
                foreground,
            )
            .map_err(|error| error.to_string())?;
        let written = self.project().midi_clip(clip).map(|(_, clip)| clip);
        let notes = written.map_or(0, |clip| clip.notes.len());
        let pitches = written
            .into_iter()
            .flat_map(|clip| &clip.notes)
            .map(|note| note.pitch);
        let pitch_range = pitches.clone().min().zip(pitches.max());
        let mut result = serde_json::json!({"clip":clip.0,"track":track,
            "part":preset.name(),"start_bar":start_bar,"bars":bars,"seed":seed,
            "notes":notes,"intensity":intensity});
        if (preset.is_drums() || preset == ClipPreset::Bass)
            && let Some(recipe) = written.and_then(|clip| clip.recipe.as_ref())
        {
            result["groove"] = recipe.groove.as_str().into();
        }
        if !preset.is_drums()
            && let Some((low, high)) = pitch_range
        {
            result["pitch_range"] = serde_json::json!([low, high]);
            let missed = range.is_some_and(|(from, to)| {
                (i32::from(low) + i32::from(high) - i32::from(from) - i32::from(to)).abs() > 12
            });
            if missed {
                // A part moves at most two octaves from its own register.
                result["range_missed"] = true.into();
            }
        }
        if let Some((label, _)) = section {
            result["struck_for"] = label.into();
        }
        if let Some(status) = foreground_status {
            result["foreground_adaptation"] = status.into();
        }
        if !heard.is_empty() {
            result["notes_on_settings"] = heard.into();
        }
        Ok(result)
    }

    /// Runs `melody_shape`, score `lint_project`, and (for a singer track) `lyric_rhythm` and
    /// `lyric_accent` in one call, plus a `ready_to_sing` summary.
    fn agent_check_score(&self, track: TrackId) -> Result<String, String> {
        let is_singer = self
            .project()
            .track(track)
            .ok_or("Unknown track ID")?
            .kind
            .is_singer();
        let melody = crate::session::melody_shape::melody_shape(self.project(), track)?;
        let lint = self.unresolved_lint(16).unwrap_or_else(
            || serde_json::json!({"warnings_and_errors": 0, "by_rule": {}, "diagnostics": []}),
        );
        let mut response = serde_json::json!({
            "revision": self.agent_document_revision()?,
            "track": track.0,
            "is_singer": is_singer,
            "melody_shape": melody,
            "lint": lint,
        });
        if is_singer {
            let rhythm = self.lyric_rhythm(track)?;
            let accent = self.lyric_accent(track, &[])?;
            let mut blockers =
                crate::session::melody_form::development_warnings(self.project(), track);
            for d in self.lint_score().diagnostics {
                if d.track == Some(track)
                    && matches!(
                        d.rule,
                        crate::lint::Rule::SingerOverlap
                            | crate::lint::Rule::MissingLyric
                            | crate::lint::Rule::ExtremePitch
                            | crate::lint::Rule::NoBreath
                    )
                {
                    let (bar, beat, _) = self.project().signatures.bar_beat_at(d.start);
                    blockers.push(format!(
                        "{}: bar {bar} beat {beat} — {}",
                        d.rule.name(),
                        d.describe()
                    ));
                }
            }
            for s in &rhythm.sections {
                if s.sokuon_issues > 0 {
                    blockers.push(format!(
                        "sokuon_issues in {}: {} sokuon note/rest issue(s)",
                        s.section, s.sokuon_issues
                    ));
                }
            }
            response["ready_to_sing"] = blockers.is_empty().into();
            if !blockers.is_empty() {
                response["blockers"] = blockers.into();
            }
            response["lyric_rhythm"] = serde_json::to_value(&rhythm).map_err(|e| e.to_string())?;
            response["lyric_accent"] = serde_json::to_value(&accent).map_err(|e| e.to_string())?;
        }
        Ok(response.to_string())
    }

    /// Suggest a `note_reading` or `melody_options` when a lyric write does not fit its notes.
    fn lyric_write_error_hint(
        &self,
        text: &str,
        reading: Option<&str>,
        available: usize,
    ) -> String {
        let readings: Vec<_> = reading
            .into_iter()
            .map(|kana| crate::lyric_harness::PhraseReading {
                phrase: 1,
                kana: kana.to_owned(),
            })
            .collect();
        let fit = (1..=256)
            .contains(&available)
            .then_some(crate::lyric_harness::PhraseFit {
                phrase: 1,
                notes: available,
            });
        if let Some(fit) = fit
            && let Ok(analysis) = self.analyze_lyrics_fitted(text, &readings, &[fit])
            && analysis.phrases.len() == 1
            && let Some(phrase) = analysis.phrases.first()
            && let Some(fit) = &phrase.fit
        {
            if fit.verdict == crate::lyric_harness::FitVerdict::Fits
                && let Some(nr) = &phrase.note_reading
            {
                return format!("; suggested note_reading: {nr}");
            }
            if !fit.melody_options.is_empty()
                && let Ok(opts) = serde_json::to_string(&fit.melody_options)
            {
                return format!("; melody_options: {opts}");
            }
        }
        String::new()
    }

    /// Surface actionable Japanese pronunciation hints when no dictionary is loaded and the
    /// written notes retain ambiguous orthography (non-initial は/へ, /o/+/u/, /e/+/i/, or いう),
    /// or when a reading appears to drop the second mora of a line-final おう/えい (e.g. 笑おう→わらお).
    fn lyric_pronunciation_hints(
        &self,
        clip: ClipId,
        filled_indices: &[usize],
        text: &str,
        reading: Option<&str>,
    ) -> Vec<String> {
        let mut hints = Vec::new();
        if let Some(reading) = reading {
            let text_lines: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect();
            let reading_lines: Vec<&str> = reading
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect();
            if text_lines.len() == reading_lines.len() {
                fn trim_punct(s: &str) -> &str {
                    s.trim_end_matches(|c: char| {
                        c.is_whitespace()
                            || matches!(
                                c,
                                '。' | '、'
                                    | '！'
                                    | '？'
                                    | '!'
                                    | '?'
                                    | '…'
                                    | '・'
                                    | '」'
                                    | '』'
                                    | '"'
                                    | '\''
                                    | ')'
                                    | '）'
                            )
                    })
                }
                for (t_line, r_line) in text_lines.iter().zip(&reading_lines) {
                    let t_clean = trim_punct(t_line);
                    let r_clean: String = trim_punct(r_line)
                        .chars()
                        .filter(|c| !c.is_whitespace() && *c != '|')
                        .collect();
                    if t_clean.ends_with("おう")
                        && r_clean.ends_with('お')
                        && !r_clean.ends_with("おお")
                    {
                        hints.push(format!(
                            "Line \"{t_line}\" ends in おう (2 moras) but reading ends in a single お (\"{r_line}\"); write おお or おー to keep both moras."
                        ));
                    } else if t_clean.ends_with("えい")
                        && r_clean.ends_with('え')
                        && !r_clean.ends_with("ええ")
                    {
                        hints.push(format!(
                            "Line \"{t_line}\" ends in えい (2 moras) but reading ends in a single え (\"{r_line}\"); write ええ or えー to keep both moras."
                        ));
                    }
                }
            }
        }
        if self.japanese_dictionary().is_some() {
            return hints;
        }
        let Some(target) = self.midi_clip(clip) else {
            return hints;
        };
        let mut saw_ha = false;
        let mut saw_he = false;
        let mut saw_ou = false;
        let mut saw_ei = false;
        let mut saw_iu = false;
        let mut prev_ends_o = false;
        let mut prev_ends_e = false;
        let mut prev_bare_i = false;
        for (pos, &index) in filled_indices.iter().enumerate() {
            let Some(note) = target.notes.get(index) else {
                continue;
            };
            let lyric = note.lyric.trim();
            if pos > 0 {
                if matches!(lyric, "は" | "ハ") && note.phonemes == ["h", "a"] {
                    saw_ha = true;
                }
                if matches!(lyric, "へ" | "ヘ") && note.phonemes == ["h", "e"] {
                    saw_he = true;
                }
                if prev_ends_o && matches!(lyric, "う" | "ウ") && note.phonemes == ["ɯ"] {
                    saw_ou = true;
                }
                if prev_ends_e && matches!(lyric, "い" | "イ") && note.phonemes == ["i"] {
                    saw_ei = true;
                }
                if prev_bare_i && matches!(lyric, "う" | "ウ") && note.phonemes == ["ɯ"] {
                    saw_iu = true;
                }
            }
            if note
                .phonemes
                .windows(2)
                .any(|pair| pair[0] == "o" && pair[1] == "ɯ")
            {
                saw_ou = true;
            }
            if note
                .phonemes
                .windows(2)
                .any(|pair| pair[0] == "e" && pair[1] == "i")
            {
                saw_ei = true;
            }
            if matches!(lyric, "いう" | "イウ") && note.phonemes == ["i", "ɯ"] {
                saw_iu = true;
            }
            prev_ends_o = note.phonemes.last().is_some_and(|p| p == "o");
            prev_ends_e = note.phonemes.last().is_some_and(|p| p == "e");
            prev_bare_i = matches!(lyric, "い" | "イ") && note.phonemes == ["i"];
        }
        if saw_ha {
            hints.push("No Japanese dictionary is loaded: non-initial 'は' was stored as /ha/. If it is a particle or fixed word (こんにちは/では/とはいえ), write 'わ' or add a space after は in reading.".into());
        }
        if saw_he {
            hints.push("No Japanese dictionary is loaded: non-initial 'へ' was stored as /he/. If it is the direction particle, write 'え' or add a space after へ in reading.".into());
        }
        if saw_ou {
            hints.push("No Japanese dictionary is loaded: 'う' after an /o/ vowel was stored as /u/. For sung long /oo/ (e.g. 今日→きょお, しよう→しよお, 行こう→いこお), write 'お' or 'ー' in reading.".into());
        }
        if saw_ei {
            hints.push("No Japanese dictionary is loaded: 'い' after an /e/ vowel was stored as /i/. For sung long /ee/ (e.g. 先生→せんせえ, 時計→とけえ, 綺麗→きれえ), write 'え' or 'ー' in reading (keep 'い' if intentionally sung /ei/).".into());
        }
        if saw_iu {
            hints.push("No Japanese dictionary is loaded: 'いう' was stored as /i u/. If it is the verb 言う (or という/っていう), write 'ゆう' in reading.".into());
        }
        hints
    }

    /// Compact inline warnings returned after writing lyrics so issues are caught before `sing`.
    fn singer_score_warnings(&self, track: TrackId) -> Option<serde_json::Value> {
        let mut out = serde_json::Map::new();
        let dev = crate::session::melody_form::development_warnings(self.project(), track);
        if !dev.is_empty() {
            out.insert("melody_develops".into(), dev.into());
        }
        let report = self.lint_score();
        let mut overlaps = 0usize;
        let mut missing_lyrics = 0usize;
        for d in &report.diagnostics {
            if d.track == Some(track) {
                match d.rule {
                    crate::lint::Rule::SingerOverlap => overlaps += 1,
                    crate::lint::Rule::MissingLyric => missing_lyrics += 1,
                    _ => {}
                }
            }
        }
        if overlaps > 0 {
            out.insert("singer_overlap".into(), overlaps.into());
        }
        if missing_lyrics > 0 {
            out.insert("missing_lyric".into(), missing_lyrics.into());
        }
        (!out.is_empty()).then_some(serde_json::Value::Object(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session::new(crate::SessionOptions::headless()).unwrap()
    }

    #[test]
    fn a_target_outside_the_styles_range_is_said_to_be() {
        let lofi = Some((-16.0, -14.0));
        // The agent that named -17 for a lo-fi track was told nothing, and failed verify_render.
        let note = off_style_target(Some(-17.0), lofi).unwrap();
        assert!(
            note.contains("-17.0 LUFS") && note.contains("-16 to -14"),
            "{note}"
        );
        // Inside the range, within the half unit the checks allow, with no target, or with no
        // style to compare with, there is nothing to say.
        assert_eq!(off_style_target(Some(-15.0), lofi), None);
        assert_eq!(off_style_target(Some(-16.4), lofi), None);
        assert_eq!(off_style_target(None, lofi), None);
        assert_eq!(off_style_target(Some(-17.0), None), None);

        let mut session = session();
        let track = session.add_default_instrument_track("Keys").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER * 2))
            .unwrap();
        session.set_style(auris_core::style::Style {
            genre: Some(auris_core::style::Genre::HipHopLofi),
            usage: None,
        });
        let normalize = |session: &mut Session, target_lufs| {
            session
                .agent_command(Command::NormalizeMix {
                    target_lufs,
                    ceiling_db: None,
                })
                .unwrap()
        };
        assert!(normalize(&mut session, Some(-20.0)).contains("outside this style"));
        assert!(!normalize(&mut session, None).contains("outside this style"));
    }

    #[test]
    fn unchanged_agent_mix_reuses_a_verified_result_only_for_the_same_request() {
        let mut session = session();
        let track = session.add_default_instrument_track("Keys").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER * 2))
            .unwrap();
        let command = || Command::NormalizeMix {
            target_lufs: Some(-23.0),
            ceiling_db: Some(-1.0),
        };
        session.agent_command(command()).unwrap();
        let last = session.settled_mix.as_ref().unwrap();
        assert!(!last.matches(session.revision(), -14.0, -1.0));
        assert!(!last.matches(session.revision(), -23.0, -2.0));
        let revision = session.revision();
        assert!(
            session
                .agent_command(command())
                .unwrap()
                .contains("Reusing measured")
        );
        assert_eq!(session.revision(), revision);
        session.add_singer_track("Extra");
        assert!(
            !session
                .settled_mix
                .as_ref()
                .unwrap()
                .matches(session.revision(), -23.0, -1.0)
        );
    }

    #[test]
    fn a_status_line_is_one_short_line_and_changes_nothing() {
        let mut session = session();
        let before = session.project().clone();
        let command = |status: &str| Command::ReportStatus {
            issue: None,
            status: status.into(),
        };
        assert!(!command("x").is_mutating());
        let shown: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(command("  サビの歌詞を\nメロディに合わせています "))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(shown["shown"], "サビの歌詞を メロディに合わせています");
        assert_eq!(session.project(), &before);
        assert!(!session.is_dirty());
        assert!(session.agent_command(command(" \n ")).is_err());
        assert!(session.agent_command(command(&"あ".repeat(81))).is_err());
        assert!(
            crate::agent_policy::Operation::parse(
                "edit_project",
                &serde_json::json!({"command":{"action":"report_status","status":"Writing"}}),
            )
            .is_ok_and(|op| op.name == "edit_project.report_status" && !op.mutating)
        );
    }

    #[test]
    fn float_noise_is_trimmed_outside_strings_only() {
        assert_eq!(
            trim_float_noise(r#"{"value":0.7799999713897705,"pan":-0.25999999046325684}"#),
            r#"{"value":0.78,"pan":-0.26}"#
        );
        assert_eq!(
            trim_float_noise(r#"{"seconds":13.52112676056338,"bar":3,"beat":2.5}"#),
            r#"{"seconds":13.521127,"bar":3,"beat":2.5}"#
        );
        // Strings, escaped quotes inside them, exponents and words keep every digit.
        for kept in [
            r#"{"text":"0.7799999713897705 \"1.23456789\""}"#,
            r#"{"tiny":1.2345678e-9}"#,
            "v1.234567891 x",
            "見た 0.12",
        ] {
            assert_eq!(trim_float_noise(kept), kept);
        }
        assert_eq!(
            trim_float_noise("Rendered audio, revision 183.\n{\"peak\":-6.894632938247643}"),
            "Rendered audio, revision 183.\n{\"peak\":-6.894633}"
        );
    }

    #[test]
    fn a_command_that_changes_the_document_answers_with_its_revision() {
        let mut session = session();
        let track = session.add_default_instrument_track("Keys").unwrap();
        let answer = |text: String| serde_json::from_str::<serde_json::Value>(&text).unwrap();
        let added = answer(
            session
                .agent_command(Command::AddClip {
                    track: track.0,
                    name: "Phrase".into(),
                    start_bar: 1,
                    bars: 1,
                    pickup_beats: None,
                })
                .unwrap(),
        );
        let revision = added["revision"].as_str().unwrap().to_owned();
        assert_eq!(revision, session.agent_document_revision().unwrap());
        // The revision is the one edit_notes wants: no read_notes in between.
        let edited = answer(
            session
                .agent_command(Command::EditNotes {
                    expected_revision: revision.clone(),
                    edits: vec![note_editing::NoteEdit::Replace {
                        clip: added["clip"].as_u64().unwrap(),
                        notes: vec![],
                    }],
                })
                .unwrap(),
        );
        assert!(edited["revision"].is_string());
        // A command that changed nothing says nothing about revisions.
        let status = answer(
            session
                .agent_command(Command::ReportStatus {
                    issue: None,
                    status: "Writing".into(),
                })
                .unwrap(),
        );
        assert!(status.get("revision").is_none(), "{status}");
        // A non-object answer, and one naming its own revision, pass through untouched.
        assert_eq!(with_document_revision("ok".into(), || unreachable!()), "ok");
        assert_eq!(
            with_document_revision(r#"{"revision":7}"#.into(), || unreachable!()),
            r#"{"revision":7}"#
        );
    }

    #[test]
    fn a_clip_opened_with_a_pickup_starts_before_its_bar_and_ends_where_it_would() {
        let mut session = session();
        let track = session.add_singer_track("Lead");
        let add = |session: &mut Session, start_bar, pickup_beats| {
            session
                .agent_command(Command::AddClip {
                    track: track.0,
                    name: "Line".into(),
                    start_bar,
                    bars: 2,
                    pickup_beats,
                })
                .map(|text| serde_json::from_str::<serde_json::Value>(&text).unwrap())
        };
        let bar = Ticks::QUARTER.raw() * 4;
        let verse = add(&mut session, 1, None).unwrap();
        assert_eq!(verse["start_tick"], 0);
        // A beat and a half before bar 3: the clip overlaps the verse's last beats and ends
        // with bar 4, as a clip without a pickup would.
        let chorus = add(&mut session, 3, Some(1.5)).unwrap();
        assert_eq!(chorus["start_tick"], bar * 2 - 1440);
        assert_eq!(chorus["length_ticks"], bar * 2 + 1440);
        // Bar 1 has no bar before it, and a pickup is at most one bar.
        assert!(add(&mut session, 1, Some(1.0)).is_err());
        assert!(add(&mut session, 3, Some(0.0)).is_err());
        assert!(add(&mut session, 3, Some(4.5)).is_err());
        assert!(add(&mut session, 3, Some(4.0)).is_ok());
        // The beat is the eighth of 6/8, as edit_notes counts it.
        session.set_signature_at(Ticks::ZERO, TimeSignature::new(6, 8));
        let compound = add(&mut session, 2, Some(2.0)).unwrap();
        assert_eq!(compound["start_tick"], 2880 - 960);
    }

    #[test]
    fn a_pickup_clip_over_the_end_of_the_clip_before_is_sung_in_its_place() {
        let mut session = session();
        let track = session.add_singer_track("Lead");
        let verse = session
            .add_midi_clip(track, "Verse", Ticks::ZERO, Ticks::QUARTER * 8)
            .unwrap();
        // The verse stops after beat 2 of its second bar; the chorus enters on beat 4 of it.
        for beat in 0..6 {
            session
                .add_note(verse, Note::new(60, Ticks::QUARTER * beat, Ticks::QUARTER))
                .unwrap();
        }
        let chorus: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(Command::AddClip {
                    track: track.0,
                    name: "Chorus".into(),
                    start_bar: 3,
                    bars: 1,
                    pickup_beats: Some(1.0),
                })
                .unwrap(),
        )
        .unwrap();
        let chorus = ClipId(chorus["clip"].as_u64().unwrap());
        for beat in 0..4 {
            session
                .add_note(chorus, Note::new(72, Ticks::QUARTER * beat, Ticks::QUARTER))
                .unwrap();
        }
        session
            .write_lyrics(verse, &[0, 1, 2, 3, 4, 5], "あいうえおか")
            .unwrap();
        session
            .write_lyrics(chorus, &[0, 1, 2, 3], "さしすせ")
            .unwrap();
        // At 120 BPM a beat is half a second: the verse's C4 at beat 5.5, silence at 6.5, and
        // the chorus's C5 from beat 7, a beat before the barline.
        let frames = session.singer_frames(track).unwrap();
        let pitch_at = |seconds: f64| frames.f0_hz[(seconds / frames.hop_seconds) as usize];
        assert!((pitch_at(2.75) - 261.6).abs() < 15.0, "{}", pitch_at(2.75));
        assert_eq!(pitch_at(3.25), 0.0);
        assert!((pitch_at(3.75) - 523.3).abs() < 30.0, "{}", pitch_at(3.75));
        assert!((pitch_at(5.25) - 523.3).abs() < 30.0, "{}", pitch_at(5.25));
        // Two clips sharing a beat of the timeline ask the voice for nothing it cannot do, but
        // the verse's empty tail lies hidden under the chorus: the linter says so, and its fix
        // ends the verse where the chorus begins without changing a sung note.
        let warnings = |session: &Session| {
            session
                .lint_score()
                .diagnostics
                .into_iter()
                .filter(|diagnostic| diagnostic.severity != crate::lint::Severity::Info)
                .collect::<Vec<_>>()
        };
        let found = warnings(&session);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, crate::lint::Rule::OverlappingClips);
        assert_eq!(
            found[0].fix,
            Some(crate::lint::Fix::TrimClip {
                clip: verse,
                end: Ticks::QUARTER * 7
            })
        );
        session
            .apply_lint_fix(&found[0], session.revision())
            .unwrap();
        assert!(warnings(&session).is_empty());
        let trimmed = session.singer_frames(track).unwrap();
        assert_eq!(trimmed.f0_hz, frames.f0_hz);
    }

    #[test]
    fn generate_phrase_inherits_genre_style_and_default_groove() {
        for genre in auris_core::style::Genre::ALL {
            assert!(
                auris_compose::rhythm::groove(genre.default_groove()).is_some(),
                "{genre:?} default groove {} is unknown",
                genre.default_groove()
            );
        }

        let mut session = session();
        session.set_style(auris_core::style::Style {
            genre: Some(auris_core::style::Genre::DanceElectronic),
            usage: Some(auris_core::style::Usage::Song),
        });
        session
            .agent_edit_harmony(
                1,
                8,
                Some("A minor"),
                Some("| i | VI | III | VII |"),
                false,
                None,
            )
            .unwrap();
        let drums = session.add_default_drum_track("Drums").unwrap();
        let bass = session.add_default_instrument_track("Bass").unwrap();
        let chords = session.add_default_instrument_track("Chords").unwrap();

        let batch = serde_json::json!({
            "action": "generate_phrases",
            "phrases": [
                {"track": drums.0, "part": "drums", "start_bar": 1, "bars": 4, "seed": 7},
                {"track": bass.0, "part": "bass", "start_bar": 1, "bars": 4, "seed": 7},
                {"track": chords.0, "part": "chords", "start_bar": 1, "bars": 4, "seed": 7},
                {"track": drums.0, "part": "drums", "start_bar": 5, "bars": 4, "seed": 7,
                 "settings": {"groove": "basic-rock"}}
            ]
        });
        let reply: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(serde_json::from_value(batch).unwrap())
                .unwrap(),
        )
        .unwrap();
        let clips = reply["clips"].as_array().unwrap();
        assert_eq!(clips[0]["groove"], "house");
        assert_eq!(clips[1]["groove"], "house");
        assert_eq!(clips[3]["groove"], "basic-rock");
        let chord_clip = auris_core::ClipId(clips[2]["clip"].as_u64().unwrap());
        assert_eq!(
            session.clip_recipe(chord_clip).unwrap().style,
            Some(auris_core::PerformanceStyle::Synthwave)
        );
    }

    #[test]
    fn a_figure_and_a_style_reach_the_recipe_and_can_be_patched() {
        let mut session = session();
        session.set_style(auris_core::style::Style {
            genre: Some(auris_core::style::Genre::DanceElectronic),
            usage: Some(auris_core::style::Usage::Song),
        });
        session
            .agent_edit_harmony(1, 4, Some("A minor"), Some("| i | VI |"), false, None)
            .unwrap();
        let drums = session.add_default_drum_track("Drums").unwrap();
        let part = session.add_default_instrument_track("Part").unwrap();
        let generate =
            |session: &mut Session, track: TrackId, part: &str, settings: serde_json::Value| {
                let command = serde_json::json!({"action": "generate_phrase", "track": track.0,
                    "part": part, "start_bar": 1, "bars": 4, "seed": 3, "settings": settings});
                let text = session.agent_command(serde_json::from_value(command).unwrap())?;
                let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
                Ok::<_, String>((ClipId(reply["clip"].as_u64().unwrap()), reply))
            };

        for (name, figure) in [
            ("bass", "walk"),
            ("chords", "charleston"),
            ("chords", "power"),
            ("arp", "alberti"),
        ] {
            let (clip, reply) = generate(
                &mut session,
                part,
                name,
                serde_json::json!({"figure": figure, "style": "jazz-trio"}),
            )
            .unwrap();
            assert!(reply.get("notes_on_settings").is_none(), "{reply}");
            let recipe = session.clip_recipe(clip).unwrap();
            assert_eq!(recipe.figure.as_deref(), Some(figure));
            // The style asked for wins over the one the genre would have given.
            assert_eq!(recipe.style, Some(PerformanceStyle::JazzTrio));
            session.undo();
        }

        // A part that plays no figure says so; a figure belonging to another part is refused.
        let (clip, reply) = generate(
            &mut session,
            drums,
            "drums",
            serde_json::json!({"figure": "walk"}),
        )
        .unwrap();
        assert!(
            reply["notes_on_settings"]
                .to_string()
                .contains("figure ignored"),
            "{reply}"
        );
        assert_eq!(session.clip_recipe(clip).unwrap().figure, None);
        let before = session.project().clone();
        assert!(
            generate(
                &mut session,
                part,
                "bass",
                serde_json::json!({"figure": "alberti"})
            )
            .is_err()
        );
        assert_eq!(session.project(), &before);

        let (clip, _) = generate(
            &mut session,
            part,
            "bass",
            serde_json::json!({"figure": "walk"}),
        )
        .unwrap();
        let patch = |session: &mut Session, settings: serde_json::Value| {
            let operation = serde_json::json!({"kind": "patch", "settings": settings});
            session
                .agent_edit_recipe(
                    vec![clip.0],
                    None,
                    serde_json::from_value(operation).unwrap(),
                )
                .map(|text| serde_json::from_str::<serde_json::Value>(&text).unwrap())
        };
        let reply = patch(
            &mut session,
            serde_json::json!({"figure": "pulse", "style": "rock"}),
        )
        .unwrap();
        let summary = &reply["clips"][0]["recipe"];
        assert_eq!(summary["figure"], "pulse");
        assert_eq!(summary["style"], "rock");
        assert_eq!(summary["foreground_clips"], serde_json::json!([]));
        let recipe = session.clip_recipe(clip).unwrap();
        assert_eq!(recipe.figure.as_deref(), Some("pulse"));
        assert_eq!(recipe.style, Some(PerformanceStyle::Rock));
        assert!(patch(&mut session, serde_json::json!({"figure": "held"})).is_err());
        // An unrelated patch keeps the figure, and auto gives the choice back.
        patch(&mut session, serde_json::json!({"density": 0.4})).unwrap();
        let recipe = session.clip_recipe(clip).unwrap();
        assert_eq!(recipe.figure.as_deref(), Some("pulse"));
        patch(&mut session, serde_json::json!({"figure": "auto"})).unwrap();
        assert_eq!(session.clip_recipe(clip).unwrap().figure, None);
    }

    #[test]
    fn a_break_stops_every_part_together_and_can_be_patched_away() {
        let mut session = session();
        session
            .agent_edit_harmony(1, 4, Some("A minor"), Some("| i | VI |"), false, None)
            .unwrap();
        let drums = session.add_default_drum_track("Drums").unwrap();
        let bass = session.add_default_instrument_track("Bass").unwrap();
        let chords = session.add_default_instrument_track("Chords").unwrap();
        let settings = serde_json::json!({"break_beats": 2.0});
        let batch = serde_json::json!({"action": "generate_phrases", "phrases": [
            {"track": drums.0, "part": "drums", "start_bar": 1, "bars": 4, "seed": 7, "settings": settings},
            {"track": bass.0, "part": "bass", "start_bar": 1, "bars": 4, "seed": 7, "settings": settings},
            {"track": chords.0, "part": "chords", "start_bar": 1, "bars": 4, "seed": 7, "settings": settings}
        ]});
        let reply: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(serde_json::from_value(batch).unwrap())
                .unwrap(),
        )
        .unwrap();
        let cutoff = Ticks::QUARTER * 14;
        let end = |session: &Session, clip: ClipId| {
            let (_, clip) = session.project().midi_clip(clip).unwrap();
            clip.notes
                .iter()
                .map(|note| note.start + note.length)
                .max()
                .expect("the part wrote notes")
        };
        let clips: Vec<ClipId> = reply["clips"]
            .as_array()
            .unwrap()
            .iter()
            .map(|clip| {
                assert!(clip.get("notes_on_settings").is_none(), "{clip}");
                ClipId(clip["clip"].as_u64().unwrap())
            })
            .collect();
        assert_eq!(clips.len(), 3);
        for clip in &clips {
            assert_eq!(session.clip_recipe(*clip).unwrap().break_beats, Some(2.0));
            assert!(end(&session, *clip) <= cutoff);
        }

        let patch = |session: &mut Session, beats: f32| {
            let operation =
                serde_json::json!({"kind": "patch", "settings": {"break_beats": beats}});
            session
                .agent_edit_recipe(
                    vec![clips[1].0],
                    None,
                    serde_json::from_value(operation).unwrap(),
                )
                .map(|text| serde_json::from_str::<serde_json::Value>(&text).unwrap())
        };
        let reply = patch(&mut session, 1.0).unwrap();
        assert_eq!(reply["clips"][0]["recipe"]["break_beats"], 1.0);
        for beats in [-1.0, 8.5] {
            assert!(patch(&mut session, beats).is_err(), "{beats} beats");
        }
        let reply = patch(&mut session, 0.0).unwrap();
        assert!(reply["clips"][0]["recipe"].get("break_beats").is_none());
        assert_eq!(session.clip_recipe(clips[1]).unwrap().break_beats, None);
        assert!(end(&session, clips[1]) > cutoff);
    }

    #[test]
    fn generate_phrase_foreground_clips_thins_chords_around_authored_lead() {
        let mut session = session();
        session
            .agent_edit_harmony(
                1,
                4,
                Some("C major"),
                Some("| I | vi | IV | V |"),
                false,
                None,
            )
            .unwrap();
        let lead_track = session.add_default_instrument_track("Lead").unwrap();
        let lead_clip = session
            .add_midi_clip(lead_track, "Lead", Ticks::ZERO, Ticks::QUARTER * 16)
            .unwrap();
        let eighth = Ticks(Ticks::QUARTER.raw() / 2);
        for step in 0..32 {
            session
                .add_note(
                    lead_clip,
                    auris_core::Note::new(72 + (step % 5) as u8, eighth * step as i64, eighth),
                )
                .unwrap();
        }

        let plain_track = session.add_default_instrument_track("Plain").unwrap();
        let adapted_track = session.add_default_instrument_track("Adapted").unwrap();
        let plain: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(
                    serde_json::from_value(serde_json::json!({
                        "action": "generate_phrase",
                        "track": plain_track.0,
                        "part": "chords",
                        "start_bar": 1,
                        "bars": 4,
                        "seed": 11,
                        "settings": {"density": 0.65}
                    }))
                    .unwrap(),
                )
                .unwrap(),
        )
        .unwrap();
        let adapted: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(
                    serde_json::from_value(serde_json::json!({
                        "action": "generate_phrase",
                        "track": adapted_track.0,
                        "part": "chords",
                        "start_bar": 1,
                        "bars": 4,
                        "seed": 11,
                        "settings": {"density": 0.65, "foreground_clips": [lead_clip.0]}
                    }))
                    .unwrap(),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(adapted["foreground_adaptation"], "evaluated");
        assert!(
            adapted["notes"].as_u64().unwrap() < plain["notes"].as_u64().unwrap(),
            "expected foreground avoidance to thin chords: adapted={adapted}, plain={plain}"
        );
        let adapted_clip = ClipId(adapted["clip"].as_u64().unwrap());
        assert_eq!(
            session.clip_recipe(adapted_clip).unwrap().foreground_clips,
            [lead_clip.0]
        );
        assert_eq!(
            session.regenerate_clip(adapted_clip).unwrap() as u64,
            adapted["notes"].as_u64().unwrap(),
            "writing the chords again forgot the melody they were given"
        );

        let drums = session.add_default_drum_track("Drums").unwrap();
        let drum_reply: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(
                    serde_json::from_value(serde_json::json!({
                        "action": "generate_phrase",
                        "track": drums.0,
                        "part": "drums",
                        "start_bar": 1,
                        "bars": 4,
                        "seed": 11,
                        "settings": {"foreground_clips": [lead_clip.0]}
                    }))
                    .unwrap(),
                )
                .unwrap(),
        )
        .unwrap();
        assert!(
            drum_reply["notes_on_settings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m.as_str().is_some_and(|s| s.contains("foreground_clips")))
        );
    }

    #[test]
    fn generate_phrase_settings_reach_the_recipe_and_place_the_part() {
        let generate = |part: &str, settings: serde_json::Value| {
            let mut session = session();
            session
                .agent_edit_harmony(
                    1,
                    8,
                    Some("C major"),
                    Some("| I | vi | IV | V |"),
                    false,
                    None,
                )
                .unwrap();
            let track = if part == "drums" {
                session.add_default_drum_track("Beat").unwrap()
            } else {
                session.add_default_instrument_track("Part").unwrap()
            };
            let command = serde_json::json!({"action":"generate_phrase","track":track.0,
                "part":part,"start_bar":1,"bars":4,"seed":3,"settings":settings});
            let result = session
                .agent_command(serde_json::from_value(command).unwrap())
                .map(|text| serde_json::from_str::<serde_json::Value>(&text).unwrap());
            (session, result)
        };
        for (part, low, high) in [("bass", 28, 43), ("lead", 48, 64), ("lead", 72, 88)] {
            let (_, result) = generate(part, serde_json::json!({"range":{"low":low,"high":high}}));
            let result = result.unwrap();
            let written = &result["pitch_range"];
            let middle = (written[0].as_i64().unwrap() + written[1].as_i64().unwrap()) / 2;
            let centre = (low + high) / 2;
            assert!(
                (middle - centre).abs() <= 6,
                "{part} {low}..{high} wrote {written}"
            );
            assert!(result.get("range_missed").is_none());
        }
        // Two octaves is as far as a part moves: a lead asked into the bass says so.
        let (_, result) = generate("lead", serde_json::json!({"range":{"low":24,"high":40}}));
        assert_eq!(result.unwrap()["range_missed"], true);
        let count = |density: f32| {
            let (_, result) = generate("arp", serde_json::json!({"density":density}));
            result.unwrap()["notes"].as_u64().unwrap()
        };
        assert!(count(0.1) < count(0.9));
        let (session, result) = generate("chords", serde_json::json!({"rhythm":"x..x..x."}));
        let clip = auris_core::ClipId(result.unwrap()["clip"].as_u64().unwrap());
        let recipe = session.clip_recipe(clip).unwrap();
        assert_eq!(recipe.rhythm.as_deref(), Some("x~~x~~x~"));
        // Swing is performance: the writing tool has no such setting to store it in.
        assert!(
            serde_json::from_value::<Command>(serde_json::json!({"action":"generate_phrase",
                "track":1,"part":"lead","start_bar":1,"bars":4,"settings":{"swing":62}}))
            .is_err()
        );
        for (part, settings) in [
            ("drums", serde_json::json!({"range":{"low":36,"high":60}})),
            ("lead", serde_json::json!({"range":{"low":60,"high":65}})),
            ("lead", serde_json::json!({"density":1.5})),
            ("lead", serde_json::json!({"rhythm":"x?x"})),
        ] {
            let (session, result) = generate(part, settings.clone());
            assert!(result.is_err(), "{part} {settings}");
            assert!(
                session
                    .project()
                    .tracks
                    .iter()
                    .all(|track| track.kind.note_clips().is_none_or(|clips| clips.is_empty()))
            );
        }
    }

    #[test]
    fn a_generated_kit_plays_the_groove_it_was_asked_for_and_its_bass_follows() {
        let mut session = session();
        session
            .agent_edit_harmony(1, 8, Some("A minor"), Some("| i | VI |"), false, None)
            .unwrap();
        let drums = session.add_default_drum_track("Beat").unwrap();
        let bass = session.add_default_instrument_track("Bass").unwrap();
        let generate =
            |session: &mut Session, track: TrackId, part: &str, settings: serde_json::Value| {
                let command = serde_json::json!({"action":"generate_phrase","track":track.0,
                "part":part,"start_bar":1,"bars":4,"seed":3,"settings":settings});
                let text = session.agent_command(serde_json::from_value(command).unwrap())?;
                let result: serde_json::Value = serde_json::from_str(&text).unwrap();
                let clip = ClipId(result["clip"].as_u64().unwrap());
                let stored = session.project().midi_clip(clip).unwrap().1.clone();
                Ok::<_, String>((result, stored))
            };
        let kicks = |clip: &auris_core::MidiClip| {
            let mut steps: Vec<_> = clip
                .notes
                .iter()
                .filter(|n| n.drum_voice == "kick" && n.start < Ticks::QUARTER * 4)
                .map(|n| n.start)
                .collect();
            steps.sort();
            steps
        };
        let (_, plain) = generate(&mut session, drums, "drums", serde_json::json!({})).unwrap();
        session.undo();
        let (result, floor) = generate(
            &mut session,
            drums,
            "drums",
            serde_json::json!({"groove":"four-on-the-floor","fill":0.0,"intensity":0.9}),
        )
        .unwrap();
        session.undo();
        assert_eq!(result["groove"], "four-on-the-floor");
        assert_eq!(
            kicks(&floor),
            (0..4).map(|b| Ticks::QUARTER * b).collect::<Vec<_>>()
        );
        assert_ne!(kicks(&plain), kicks(&floor));
        let recipe = floor.recipe.unwrap();
        assert_eq!((recipe.fill, recipe.intensity), (0.0, 0.9));
        // A control the part never reads is reported and left out, not a label on the clip; a
        // value nobody can play is still an error.
        for (track, part, settings, name) in [
            (
                bass,
                "chords",
                serde_json::json!({"groove":"half-time"}),
                "groove",
            ),
            (bass, "bass", serde_json::json!({"fill":0.2}), "fill"),
            (bass, "lead", serde_json::json!({"voices":3}), "voices"),
            (drums, "drums", serde_json::json!({"strum":32}), "strum"),
            (
                bass,
                "chords",
                serde_json::json!({"vary_rhythm":true}),
                "vary_rhythm",
            ),
        ] {
            let (result, stored) = generate(&mut session, track, part, settings.clone())
                .unwrap_or_else(|e| panic!("{part} {settings}: {e}"));
            session.undo();
            let said = result["notes_on_settings"].to_string();
            assert!(said.contains(&format!("{name} ignored")), "{said}");
            let fresh = ClipRecipe::new(stored.recipe.as_ref().unwrap().preset, 3);
            let kept = stored.recipe.unwrap();
            assert_eq!(
                (
                    &kept.groove,
                    kept.fill,
                    kept.voices,
                    kept.strum,
                    kept.vary_rhythm
                ),
                (&fresh.groove, fresh.fill, fresh.voices, fresh.strum, false),
                "{part} {settings}"
            );
        }
        assert!(
            generate(
                &mut session,
                drums,
                "drums",
                serde_json::json!({"groove":"polka"})
            )
            .is_err()
        );
        // A rhythm on a kit hides its groove, and that is said. A rhythm given here is varied
        // unless the call asks for it exactly, and only the exact one is remarked on.
        let (result, stored) = generate(
            &mut session,
            drums,
            "drums",
            serde_json::json!({"groove":"half-time","rhythm":"x...x..."}),
        )
        .unwrap();
        session.undo();
        let said = result["notes_on_settings"].to_string();
        assert!(said.contains("groove is not heard"), "{said}");
        assert!(stored.recipe.unwrap().vary_rhythm);
        let (result, stored) = generate(
            &mut session,
            bass,
            "bass",
            serde_json::json!({"rhythm":"x..x..x."}),
        )
        .unwrap();
        session.undo();
        assert!(result.get("notes_on_settings").is_none(), "{result}");
        assert!(stored.recipe.unwrap().vary_rhythm);
        let (result, stored) = generate(
            &mut session,
            bass,
            "bass",
            serde_json::json!({"rhythm":"x..x..x.","vary_rhythm":false}),
        )
        .unwrap();
        session.undo();
        let said = result["notes_on_settings"].to_string();
        assert!(said.contains("played exactly"), "{said}");
        assert!(!stored.recipe.unwrap().vary_rhythm);
        // Without a rhythm there is nothing to vary, and the recipe stays at its default.
        let (_, stored) = generate(&mut session, bass, "bass", serde_json::json!({})).unwrap();
        session.undo();
        assert!(!stored.recipe.unwrap().vary_rhythm);
        // The bass takes the kit's groove unless it was asked for one, the default included.
        generate(
            &mut session,
            drums,
            "drums",
            serde_json::json!({"groove":"half-time"}),
        )
        .unwrap();
        for (settings, groove) in [
            (serde_json::json!({}), "half-time"),
            (serde_json::json!({"groove":"basic-rock"}), "basic-rock"),
        ] {
            let (result, _) = generate(&mut session, bass, "bass", settings).unwrap();
            assert_eq!(result["groove"], groove);
            session.undo();
        }
    }

    /// Runs one JSON command and reads its answer.
    fn answer(session: &mut Session, command: serde_json::Value) -> serde_json::Value {
        let command = serde_json::from_value(command).unwrap();
        serde_json::from_str(&session.agent_command(command).unwrap()).unwrap()
    }

    #[test]
    fn a_phrase_batch_is_written_in_musical_order_and_answered_in_the_callers() {
        // The same four parts, whichever way round they are asked for.
        let write = |order: [&str; 4]| {
            let mut session = session();
            session
                .agent_edit_harmony(
                    1,
                    8,
                    Some("C major"),
                    Some("| I | vi | IV | V |"),
                    false,
                    None,
                )
                .unwrap();
            let drums = session.add_default_drum_track("Drums").unwrap();
            let [lead, chords, bass] = ["Lead", "Chords", "Bass"]
                .map(|name| session.add_default_instrument_track(name).unwrap());
            let phrases: Vec<_> = order
                .iter()
                .map(|part| {
                    let (track, settings) = match *part {
                        "drums" => (drums, serde_json::json!({"groove": "half-time"})),
                        "lead" => (lead, serde_json::json!({"rhythm": "x.x.x.x.x.x.x.x."})),
                        "chords" => (chords, serde_json::json!({"density": 0.65})),
                        _ => (bass, serde_json::json!({})),
                    };
                    serde_json::json!({"track": track.0, "part": part, "start_bar": 1,
                        "bars": 8, "seed": 11, "settings": settings})
                })
                .collect();
            let reply = answer(
                &mut session,
                serde_json::json!({"action": "generate_phrases", "phrases": phrases}),
            );
            let clips = reply["clips"].as_array().unwrap();
            let parts: Vec<_> = clips.iter().map(|c| c["part"].as_str().unwrap()).collect();
            assert_eq!(parts, order);
            let written = |part: &str| {
                let item = clips.iter().find(|clip| clip["part"] == part).unwrap();
                let clip = ClipId(item["clip"].as_u64().unwrap());
                let clip = session.project().midi_clip(clip).unwrap().1;
                assert_eq!(item["notes"], clip.notes.len());
                let notes: Vec<_> = clip
                    .notes
                    .iter()
                    .map(|note| (note.start, note.pitch, note.length))
                    .collect();
                (item["groove"].clone(), notes)
            };
            let result = ["drums", "lead", "chords", "bass"].map(written);
            session.undo();
            assert!(
                session
                    .project()
                    .tracks
                    .iter()
                    .all(|track| track.kind.note_clips().is_none_or(|clips| clips.is_empty())),
                "one Undo removes the batch"
            );
            result
        };
        let forward = write(["drums", "lead", "chords", "bass"]);
        let backward = write(["bass", "chords", "lead", "drums"]);
        assert_eq!(forward, backward);
        assert_eq!(backward[3].0, "half-time", "the bass follows the kit");
    }

    #[test]
    fn a_phrase_batch_reports_ranges_like_a_single_phrase_and_names_the_item_that_failed() {
        let mut session = session();
        session
            .agent_edit_harmony(1, 4, Some("C major"), Some("| I | V |"), false, None)
            .unwrap();
        let track = session.add_default_instrument_track("Part").unwrap();
        let drums = session.add_default_drum_track("Beat").unwrap();
        let phrase = |low: u8, high: u8| {
            serde_json::json!({"track": track.0, "part": "lead", "start_bar": 1, "bars": 4,
                "seed": 3, "settings": {"range": {"low": low, "high": high}}})
        };
        let kit = serde_json::json!({"track": drums.0, "part": "drums", "start_bar": 1, "bars": 4});
        let reply = answer(
            &mut session,
            serde_json::json!({"action": "generate_phrases",
                "phrases": [phrase(24, 40), kit, phrase(48, 64)]}),
        );
        session.undo();
        for (index, (low, high)) in [(0_usize, (24, 40)), (2, (48, 64))] {
            let mut command = phrase(low, high);
            command["action"] = "generate_phrase".into();
            let single = answer(&mut session, command);
            session.undo();
            let item = &reply["clips"][index];
            assert!(item["pitch_range"].is_array(), "{item}");
            for field in ["pitch_range", "range_missed", "notes", "intensity"] {
                assert_eq!(
                    item.get(field),
                    single.get(field),
                    "{field} of item {index}"
                );
            }
        }
        assert_eq!(reply["clips"][0]["range_missed"], true);
        assert!(reply["clips"][1].get("pitch_range").is_none());

        // The failing item is named by where the caller put it, and nothing is kept.
        let before = session.project().clone();
        let mut late = phrase(48, 64);
        late["start_bar"] = 99.into();
        for (bad, said) in [
            (late, "No chords in bars 99..102"),
            (phrase(60, 65), "octave"),
        ] {
            let command = serde_json::json!({"action": "generate_phrases",
                "phrases": [bad, kit]});
            let error = session
                .agent_command(serde_json::from_value(command).unwrap())
                .unwrap_err();
            assert!(error.starts_with("phrases[0]: "), "{error}");
            assert!(error.contains(said), "{error}");
            assert_eq!(session.project(), &before);
        }
    }

    #[test]
    fn a_phrase_takes_a_motif_a_subdivision_and_a_low_root_where_they_are_read() {
        let mut session = session();
        session
            .agent_edit_harmony(1, 4, Some("C major"), Some("| I | V |"), false, None)
            .unwrap();
        let track = session.add_default_instrument_track("Part").unwrap();
        let drums = session.add_default_drum_track("Beat").unwrap();
        let settings = serde_json::json!({"motif": "0 2 4 2", "subdivision": "eighth-triplet",
            "low_root": true});
        for (part, ignored) in [
            ("lead", &["low_root"][..]),
            ("chords", &["motif"][..]),
            ("pad", &["motif"][..]),
            ("arp", &["low_root", "motif"][..]),
            ("bass", &["low_root", "motif"][..]),
            ("drums", &["low_root", "motif", "subdivision"][..]),
        ] {
            let on = if part == "drums" { drums } else { track };
            let result = answer(
                &mut session,
                serde_json::json!({"action": "generate_phrase", "track": on.0, "part": part,
                    "start_bar": 1, "bars": 4, "seed": 3, "settings": settings}),
            );
            let clip = ClipId(result["clip"].as_u64().unwrap());
            let recipe = session.clip_recipe(clip).unwrap().clone();
            session.undo();
            let said = result["notes_on_settings"].to_string();
            let reads = |name: &str| {
                let reads = !ignored.contains(&name);
                assert_eq!(said.contains(&format!("{name} ignored")), !reads, "{said}");
                reads
            };
            let fresh = ClipRecipe::new(recipe.preset, 3);
            assert_eq!(
                recipe.low_root,
                reads("low_root") || fresh.low_root,
                "{part}"
            );
            let motif = if reads("motif") {
                vec![0, 2, 4, 2]
            } else {
                fresh.motif
            };
            assert_eq!(recipe.motif, motif, "{part}");
            let subdivision = if reads("subdivision") {
                Subdivision::EighthTriplet
            } else {
                fresh.subdivision
            };
            assert_eq!(recipe.subdivision, subdivision, "{part}");
        }
        let refused = serde_json::json!({"action": "generate_phrase", "track": track.0,
            "part": "lead", "start_bar": 1, "bars": 4, "settings": {"motif": "0 x"}});
        assert!(
            session
                .agent_command(serde_json::from_value(refused).unwrap())
                .is_err()
        );
    }

    #[test]
    fn a_drum_part_with_no_assigned_sound_is_refused_and_adds_no_clip() {
        let mut session = session();
        let track = session.add_default_drum_track("Beat").unwrap();
        let command = |part: &str| {
            serde_json::from_value::<Command>(serde_json::json!({"action":"generate_phrase",
                "track":track.0,"part":part,"start_bar":1,"bars":2}))
            .unwrap()
        };
        session
            .set_drum_map(
                track,
                auris_core::DrumMap::from_voices([(auris_core::project::DrumRole::Kick, 36)]),
            )
            .unwrap();
        // What is assigned can be written; what is not cannot.
        assert!(session.agent_command(command("drums")).is_ok());
        let before = session.project().clone();
        let refused = session.agent_command(command("snare")).unwrap_err();
        assert!(refused.contains("set_drum_assignment"), "{refused}");
        assert_eq!(session.project(), &before);
        session
            .set_drum_map(track, auris_core::DrumMap::default())
            .unwrap();
        let before = session.project().clone();
        assert!(session.agent_command(command("drums")).is_err());
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn generated_phrases_keep_their_seed_meter_and_existing_music_and_undo_once() {
        for preset in ClipPreset::ALL {
            let mut session = session();
            session.set_signature_at(Ticks::ZERO, TimeSignature::new(3, 4));
            session
                .agent_edit_harmony(
                    1,
                    8,
                    Some("D major"),
                    Some("| I | IV | V | I |"),
                    false,
                    None,
                )
                .unwrap();
            let track = if preset.is_drums() {
                session.add_default_drum_track("Beat").unwrap()
            } else {
                session.add_default_instrument_track("Lead").unwrap()
            };
            let existing = session
                .add_midi_clip(track, "Keep", Ticks::ZERO, Ticks::QUARTER * 3)
                .unwrap();
            session
                .add_note(existing, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
                .unwrap();
            let before = session.project().clone();
            let command = || Command::GeneratePhrase {
                settings: Default::default(),
                track: track.0,
                part: preset.name().into(),
                start_bar: 3,
                bars: 2,
                seed: Some(42),
            };
            let result: serde_json::Value =
                serde_json::from_str(&session.agent_command(command()).unwrap()).unwrap();
            let clip = session
                .project()
                .midi_clip(ClipId(result["clip"].as_u64().unwrap()))
                .unwrap()
                .1;
            assert_eq!(clip.start, Ticks::QUARTER * 6);
            assert_eq!(clip.length, Ticks::QUARTER * 6);
            assert!(!clip.notes.is_empty(), "{preset:?}");
            assert_eq!(result["notes"].as_u64().unwrap(), clip.notes.len() as u64);
            assert_eq!(clip.recipe.as_ref().unwrap().preset, preset);
            assert_eq!(clip.recipe.as_ref().unwrap().seed, 42);
            assert!(
                clip.notes
                    .iter()
                    .all(|n| n.start >= Ticks::ZERO && n.start + n.length <= clip.length)
            );
            let generated = clip.notes.clone();
            assert_eq!(
                session.project().midi_clip(existing),
                before.midi_clip(existing)
            );
            assert!(session.path().is_none());
            session.undo();
            assert_eq!(session.project(), &before);
            let result: serde_json::Value =
                serde_json::from_str(&session.agent_command(command()).unwrap()).unwrap();
            assert_eq!(
                session
                    .project()
                    .midi_clip(ClipId(result["clip"].as_u64().unwrap()))
                    .unwrap()
                    .1
                    .notes,
                generated
            );
        }
    }

    #[test]
    fn invalid_phrase_requests_preserve_the_document_and_undo_history() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let before = session.project().clone();
        for (part, start_bar, bars) in [
            ("lead", 1, 4),
            ("unknown", 1, 4),
            ("lead", 0, 4),
            ("lead", 1, 0),
            ("lead", 1, 1025),
            ("lead", u32::MAX, 1),
        ] {
            assert!(
                session
                    .agent_command(Command::GeneratePhrase {
                        settings: Default::default(),
                        track: track.0,
                        part: part.into(),
                        start_bar,
                        bars,
                        seed: Some(0)
                    })
                    .is_err()
            );
            assert_eq!(session.project(), &before);
        }
        session.undo();
        assert!(session.project().tracks.is_empty());
    }

    #[test]
    fn drum_phrase_generation_needs_no_harmony_and_draws_and_reports_its_seed() {
        let mut session = session();
        let track = session.add_default_drum_track("Beat").unwrap();
        let command = serde_json::from_value(serde_json::json!({"action":"generate_phrase",
            "track":track.0,"part":"drums","start_bar":1,"bars":2}))
        .unwrap();
        let result: serde_json::Value =
            serde_json::from_str(&session.agent_command(command).unwrap()).unwrap();
        let seed = result["seed"].as_u64().unwrap();
        let clip = ClipId(result["clip"].as_u64().unwrap());
        assert_eq!(
            session
                .midi_clip(clip)
                .unwrap()
                .recipe
                .as_ref()
                .unwrap()
                .seed,
            seed
        );
        assert!(result["notes"].as_u64().unwrap() > 0);
        assert!(session.project().harmony.is_empty());
    }

    #[test]
    fn generated_drums_are_struck_harder_in_a_chorus_than_in_a_verse() {
        let bar = Ticks::QUARTER * 4;
        let labels = [
            "Intro", "Verse 1", "Chorus 1", "Verse 2", "Chorus 2", "Outro",
        ];
        // Sixteen takes of the song, each section generated from a seed of its own: whichever
        // take a verse and a chorus are, the check on the finished drums reads a difference.
        for take in 0..16_u64 {
            let mut session = session();
            let track = session.add_default_drum_track("Beat").unwrap();
            for (index, label) in labels.iter().enumerate() {
                session.set_section(bar * (index as i64 * 8), Some((*label).into()));
            }
            session.set_section(bar * 48, None);
            let mut results = Vec::new();
            for index in 0..labels.len() as u32 {
                let command = Command::GeneratePhrase {
                    settings: Default::default(),
                    track: track.0,
                    part: "drums".into(),
                    start_bar: index * 8 + 1,
                    bars: 8,
                    seed: Some(take * 31 + u64::from(index) * 7),
                };
                let result: serde_json::Value =
                    serde_json::from_str(&session.agent_command(command).unwrap()).unwrap();
                results.push(result);
            }
            let stored = |result: &serde_json::Value| {
                let clip = ClipId(result["clip"].as_u64().unwrap());
                let clip = session.project().midi_clip(clip).unwrap().1;
                let mean = clip
                    .notes
                    .iter()
                    .map(|n| f64::from(n.velocity))
                    .sum::<f64>()
                    / clip.notes.len() as f64;
                (clip.recipe.as_ref().unwrap().intensity, mean)
            };
            for (index, result) in results.iter().enumerate() {
                let reported = result["intensity"].as_f64().unwrap();
                assert!((reported - f64::from(stored(result).0)).abs() < 1e-6);
                match index {
                    0 | 5 => assert!(result.get("struck_for").is_none(), "{result}"),
                    _ => assert_eq!(result["struck_for"], labels[index]),
                }
            }
            let plain = ClipRecipe::new(ClipPreset::Drums, 0).intensity;
            assert_eq!(stored(&results[0]).0, plain);
            assert!(stored(&results[1]).0 < plain && plain < stored(&results[2]).0);
            assert_eq!(stored(&results[1]).0, stored(&results[3]).0);
            assert!(stored(&results[2]).0 < stored(&results[4]).0);
            let (verse, chorus, last) = (
                stored(&results[1]).1.max(stored(&results[3]).1),
                stored(&results[2]).1,
                stored(&results[4]).1,
            );
            assert!(
                verse < chorus && chorus < last,
                "take {take}: {verse} {chorus} {last}"
            );
            // Wide enough to hear, not only to pass the check: the first slope left a verse and
            // a chorus 0.06 apart, about one decibel on a drums-only render.
            assert!(chorus - verse > 0.15, "take {take}: {verse} {chorus}");
            let project = session.project();
            let spans = project.sections.spans_in(Ticks::ZERO, project.end_tick());
            assert_eq!(
                crate::session::arrangement_shape::flat_drums(project, &spans),
                None,
                "take {take}"
            );
        }
    }

    #[test]
    fn phrase_generation_rejects_wrong_track_kinds_before_recording_an_edit() {
        let mut session = session();
        session
            .agent_edit_harmony(1, 4, None, Some("| I | V |"), false, None)
            .unwrap();
        let melodic = session.add_default_instrument_track("Lead").unwrap();
        let drum = session.add_default_drum_track("Beat").unwrap();
        let singer = session.add_singer_track("Vocal");
        let before = session.project().clone();
        for (track, part) in [
            (melodic, "drums"),
            (drum, "lead"),
            // A singer takes a lead and nothing else.
            (singer, "chords"),
            (singer, "drums"),
            (TrackId(u64::MAX), "lead"),
        ] {
            assert!(
                session
                    .agent_command(Command::GeneratePhrase {
                        settings: Default::default(),
                        track: track.0,
                        part: part.into(),
                        start_bar: 1,
                        bars: 4,
                        seed: Some(0)
                    })
                    .is_err()
            );
            assert_eq!(session.project(), &before);
        }
        session.undo();
        assert!(session.project().track(singer).is_none());
    }

    #[test]
    fn inspection_size_does_not_depend_on_hosted_effect_state() {
        let mut mixer = MixerStrip::default();
        mixer.effects.push(auris_core::project::EffectSlot::new(
            EffectSlotId(1),
            "test.fx",
        ));
        let before = mixer_summary(&mixer);
        mixer.effects[0]
            .state
            .set_hosted_bytes(&vec![42; 1_000_000]);
        mixer.effects[0].state.params.insert("hidden".into(), 0.5);
        assert_eq!(mixer_summary(&mixer), before);
        assert!(before.to_string().len() < 256);
    }

    #[test]
    fn direct_replacement_rejects_invalid_notes_without_recording_history() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        let note = Note::new(60, Ticks::ZERO, Ticks::QUARTER);
        session.replace_notes(clip, vec![note.clone()]).unwrap();
        let before = session.project().clone();
        for bad in [
            Note {
                pitch: 128,
                ..note.clone()
            },
            Note {
                velocity: f32::NAN,
                ..note.clone()
            },
            Note {
                start: Ticks(-1),
                ..note.clone()
            },
            Note {
                length: Ticks::ZERO,
                ..note.clone()
            },
            Note {
                start: Ticks(i64::MAX),
                ..note.clone()
            },
        ] {
            assert!(
                session
                    .replace_notes(clip, vec![note.clone(), bad])
                    .unwrap_err()
                    .to_string()
                    .contains("notes[1]")
            );
            assert_eq!(session.project(), &before);
        }
        session.undo();
        assert!(
            session
                .project()
                .midi_clip(clip)
                .unwrap()
                .1
                .notes
                .is_empty()
        );
    }

    #[test]
    fn musical_controls_validate_before_editing() {
        let mut session = session();
        let before = session.project().clone();
        for command in [
            Command::EditTimeline {
                operation: document_editing::TimelineOperation::SetTempo {
                    at_tick: 0,
                    bpm: f64::NAN,
                    ramp: None,
                },
            },
            Command::SetLoop {
                start_bar: 0,
                bars: 8,
            },
            Command::SetLoop {
                start_bar: u32::MAX,
                bars: 8,
            },
        ] {
            assert!(session.agent_command(command).is_err());
            assert_eq!(session.project(), &before);
        }
        session
            .agent_command(Command::EditTimeline {
                operation: document_editing::TimelineOperation::SetTempo {
                    at_tick: 0,
                    bpm: 144.0,
                    ramp: None,
                },
            })
            .unwrap();
        session.undo();
        assert_eq!(session.project(), &before);
        session
            .agent_command(Command::SetLoop {
                start_bar: 3,
                bars: 4,
            })
            .unwrap();
        assert!(session.project().loop_enabled);
        assert_eq!(
            session.project().loop_region,
            Some((Ticks::from_beats(8.0), Ticks::from_beats(24.0)))
        );
    }

    #[test]
    fn the_title_the_agent_reads_is_the_file_name_and_there_is_no_command_to_change_it() {
        let mut session = session();
        let inspect = |session: &mut Session| -> serde_json::Value {
            serde_json::from_str(&session.agent_command(Command::Inspect {}).unwrap()).unwrap()
        };
        assert!(inspect(&mut session)["title"].is_null());
        let folder = tempfile::tempdir().unwrap();
        session
            .save_as(&folder.path().join("夜明けのテーマ.auris"))
            .unwrap();
        assert_eq!(inspect(&mut session)["title"], "夜明けのテーマ");
        let schema = serde_json::to_string(&schemars::schema_for!(Command)).unwrap();
        assert!(!schema.contains("RenameProject") && !schema.contains("rename_project"));
    }

    #[test]
    fn agent_loop_undo_restores_the_switch_without_changing_earlier_history() {
        let mut session = session();
        let empty = session.project().clone();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let before = session.project().clone();
        session.begin_agent_request("");
        session
            .agent_command(Command::RenameTrack {
                track: track.0,
                name: "Renamed".into(),
            })
            .unwrap();
        session
            .agent_command(Command::SetLoop {
                start_bar: 3,
                bars: 4,
            })
            .unwrap();
        session.end_agent_request();
        let after = session.project().clone();
        assert!(after.loop_enabled);
        assert!(session.undo().is_some());
        assert_eq!(session.project(), &before);
        assert!(session.redo().is_some());
        assert_eq!(session.project(), &after);
        session.undo();
        session.undo();
        assert_eq!(session.project(), &empty);
    }

    #[test]
    fn file_commands_and_destinations_are_rejected() {
        for value in [
            serde_json::json!({"action":"create_project", "output":"song.auris"}),
            serde_json::json!({"action":"render", "output":"song.wav"}),
            serde_json::json!({"action":"inspect", "project":"other.auris"}),
        ] {
            assert!(serde_json::from_value::<Command>(value).is_err());
        }
    }

    #[test]
    fn saved_document_edits_leave_the_file_unchanged() {
        let mut session = session();
        let folder = tempfile::tempdir().unwrap();
        let path = session
            .save_as(&folder.path().join("Song.auris"))
            .unwrap()
            .document;
        let before = std::fs::read(&path).unwrap();
        session
            .agent_command(Command::AddTrack {
                name: "Unsaved".into(),
                kind: TrackKind::Audio,
            })
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(session.path(), Some(path.as_path()));
        assert!(session.is_dirty());
    }

    #[test]
    fn agent_can_select_the_built_in_sfx_instrument_and_undo_its_patch() {
        let mut session = session();
        let track = session.add_default_instrument_track("Laser").unwrap();
        session
            .agent_command(Command::SetInstrument {
                track: track.0,
                instrument: auris_synth::Sfx::ID.into(),
            })
            .unwrap();
        let before = session.project().clone();
        let command = serde_json::from_value(serde_json::json!({
            "action": "design_sfx",
            "track": track.0,
            "design": {"kind": "generate", "category": "laser", "seed": 4},
        }))
        .unwrap();
        let changes: Vec<serde_json::Value> =
            serde_json::from_str(&session.agent_command(command).unwrap()).unwrap();
        assert!(changes.iter().any(|change| change["param"] == "slide"
            && change["value"].as_f64().is_some_and(|value| value < 0.0)));
        assert!(session.undo().is_some());
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn setup_tracks_accepts_drum_roles_by_name_without_losing_batch_validation() {
        let setup = |assignments: serde_json::Value| {
            serde_json::from_value::<Command>(serde_json::json!({
                "action":"setup_tracks", "tracks":[
                    {"kind":"instrument", "name":"Lead"},
                    {"kind":"drum", "name":"Noise", "drum_assignments":assignments}
                ]
            }))
            .unwrap()
        };
        let mut session = session();
        let before = session.project().tracks.len();
        for bad in [
            serde_json::json!({"kick":36,"snare":128}),
            serde_json::json!({"kick":36,"typo":60}),
        ] {
            assert!(session.agent_command(setup(bad)).is_err());
            assert_eq!(session.project().tracks.len(), before);
        }
        for assignments in [
            serde_json::json!({"kick":36,"snare":60,"closed_hat":96}),
            serde_json::json!([{"role":"kick","note":36},{"role":"snare","note":60},{"role":"closed_hat","note":96}]),
        ] {
            session.agent_command(setup(assignments)).unwrap();
            let id = session.project().tracks.last().unwrap().id;
            let map = session.drum_assignments(id).unwrap();
            use auris_core::project::DrumRole;
            assert_eq!(map.voices[&DrumRole::Kick], 36);
            assert_eq!(map.voices[&DrumRole::Snare], 60);
            assert_eq!(map.voices[&DrumRole::ClosedHat], 96);
        }
    }

    #[test]
    fn a_drum_assignment_command_with_remap_clips_moves_the_generated_hits() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let clip = session
            .generate_clip(
                track,
                Ticks::ZERO,
                Ticks::QUARTER * 4,
                ClipRecipe::new(ClipPreset::Snare, 7),
            )
            .unwrap();
        let assign = |remap_clips: bool, note: Option<u8>| {
            serde_json::from_value::<Command>(serde_json::json!({
                "action": "set_drum_assignment",
                "track": track.0,
                "role": "snare",
                "note": note,
                "remove": note.is_none(),
                "remap_clips": remap_clips,
            }))
            .unwrap()
        };

        session.agent_command(assign(true, Some(84))).unwrap();
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert!(!notes.is_empty());
        assert!(notes.iter().all(|note| note.pitch == 84), "{notes:?}");

        // Without it the assignment changes and the clip does not, as before.
        session.agent_command(assign(false, Some(40))).unwrap();
        assert!(
            session
                .midi_clip(clip)
                .unwrap()
                .notes
                .iter()
                .all(|note| note.pitch == 84)
        );

        let refused = session.agent_command(assign(true, None)).unwrap_err();
        assert!(refused.starts_with("remap_clips needs"), "{refused}");
    }

    #[test]
    fn analyze_lyrics_note_reading_preserves_word_spaces_for_particle_wa() {
        let mut session = session();
        let track = session.add_singer_track("Vocal");
        let clip = session
            .add_midi_clip(track, "Line", Ticks::ZERO, Ticks::QUARTER * 6)
            .unwrap();
        let notes = (0..6)
            .map(|i| Note::new(60, Ticks::QUARTER * i, Ticks::QUARTER))
            .collect();
        session.replace_notes(clip, notes).unwrap();

        let analysis: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(Command::AnalyzeLyrics {
                    text: "君は笑う".into(),
                    readings: vec![crate::lyric_harness::PhraseReading {
                        phrase: 1,
                        kana: "きみは わらう".into(),
                    }],
                    fit: vec![crate::lyric_harness::PhraseFit {
                        phrase: 1,
                        notes: 6,
                    }],
                })
                .unwrap(),
        )
        .unwrap();
        let note_reading = analysis["phrases"][0]["note_reading"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(note_reading, "き|み|は| わ|ら|う");

        let reply: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(Command::WriteLyrics {
                    clip: clip.0,
                    text: "君は笑う".into(),
                    reading: Some(note_reading),
                    from: None,
                })
                .unwrap(),
        )
        .unwrap();
        assert!(reply.get("pronunciation_hints").is_none(), "{reply}");
        let clip_notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(clip_notes[2].phonemes, ["w", "a"]);
    }

    #[test]
    fn write_lyrics_reports_pronunciation_hints_unfilled_notes_and_fit_options() {
        let mut session = session();
        let track = session.add_singer_track("Vocal");
        let clip = session
            .add_midi_clip(track, "Line", Ticks::ZERO, Ticks::QUARTER * 8)
            .unwrap();
        let notes = (0..8)
            .map(|i| Note::new(60, Ticks::QUARTER * i, Ticks::QUARTER))
            .collect();
        session.replace_notes(clip, notes).unwrap();

        // Without a dictionary, unspaced は and /ou/ trigger actionable pronunciation hints,
        // and leftover notes are surfaced as unfilled_notes.
        let reply: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(Command::WriteLyrics {
                    clip: clip.0,
                    text: "今日はしよう".into(),
                    reading: Some("きょうはしよう".into()),
                    from: None,
                })
                .unwrap(),
        )
        .unwrap();
        assert_eq!(reply["filled"], 6);
        assert_eq!(reply["available"], 8);
        assert_eq!(reply["unfilled_notes"], 2);
        let hints = reply["pronunciation_hints"].as_array().unwrap();
        assert!(hints.iter().any(|h| h.as_str().unwrap().contains("'は'")));
        assert!(hints.iter().any(|h| h.as_str().unwrap().contains("'う'")));

        // Writing sung pronunciation (わ and お) clears hints and stores /oo/ and /wa/.
        let fixed: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(Command::WriteLyrics {
                    clip: clip.0,
                    text: "今日はしよう".into(),
                    reading: Some("きょおわ しよお".into()),
                    from: None,
                })
                .unwrap(),
        )
        .unwrap();
        assert!(fixed.get("pronunciation_hints").is_none(), "{fixed}");
        let clip_notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(clip_notes[0].phonemes, ["kʲ", "o"]);
        assert_eq!(clip_notes[1].phonemes, ["o"]);
        assert_eq!(clip_notes[2].phonemes, ["w", "a"]);
        assert_eq!(clip_notes[4].phonemes, ["j", "o"]);
        assert_eq!(clip_notes[5].phonemes, ["o"]);

        // Single-clip write_lyrics also surfaces melody_options when moras exceed notes.
        let err = session
            .agent_command(Command::WriteLyrics {
                clip: clip.0,
                text: "さくらさいたさくらさいた".into(),
                reading: Some("さくらさいたさくらさいた".into()),
                from: None,
            })
            .unwrap_err();
        assert!(err.contains("melody_options"), "{err}");

        // Without a dictionary, /ei/ and 言う (いう) also surface pronunciation hints,
        // and writing え / ゆう clears them and stores /ee/ and /jɯ ɯ/.
        let ei_iu: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(Command::WriteLyrics {
                    clip: clip.0,
                    text: "綺麗と言う".into(),
                    reading: Some("きれいという".into()),
                    from: None,
                })
                .unwrap(),
        )
        .unwrap();
        let hints = ei_iu["pronunciation_hints"].as_array().unwrap();
        assert!(hints.iter().any(|h| h.as_str().unwrap().contains("/ee/")));
        assert!(hints.iter().any(|h| h.as_str().unwrap().contains("'ゆう'")));

        let fixed_ei_iu: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(Command::WriteLyrics {
                    clip: clip.0,
                    text: "綺麗と言う".into(),
                    reading: Some("きれえとゆう".into()),
                    from: None,
                })
                .unwrap(),
        )
        .unwrap();
        assert!(
            fixed_ei_iu.get("pronunciation_hints").is_none(),
            "{fixed_ei_iu}"
        );
        let clip_notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(clip_notes[2].phonemes, ["e"]);
        assert_eq!(clip_notes[4].phonemes, ["j", "ɯ"]);
        assert_eq!(clip_notes[5].phonemes, ["ɯ"]);

        // Dropping the second mora of line-final おう (e.g. 笑おう -> わらお) is surfaced as a hint.
        let dropped: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(Command::WriteLyrics {
                    clip: clip.0,
                    text: "見て笑おう".into(),
                    reading: Some("みてわらお".into()),
                    from: None,
                })
                .unwrap(),
        )
        .unwrap();
        let dropped_hints = dropped["pronunciation_hints"].as_array().unwrap();
        assert!(
            dropped_hints
                .iter()
                .any(|h| h.as_str().unwrap().contains("ends in おう")),
            "{dropped}"
        );
    }
}

#[cfg(test)]
mod technique_tests {
    use super::*;
    #[test]
    fn named_techniques_follow_the_current_instrument_and_fail_atomically() {
        let mut s = Session::new(crate::SessionOptions::headless()).unwrap();
        let add = |s: &mut Session, id: &str| s.add_instrument_track(id, id).unwrap().0;
        let violin = add(&mut s, "auris.physical.violin");
        let bass = add(&mut s, "auris.physical.bass");
        let guitar = add(&mut s, "auris.physical.guitar");
        let inspect = s
            .agent_command(Command::InspectInstrument {
                track: violin,
                offset: 0,
            })
            .unwrap();
        assert!(serde_json::from_str::<serde_json::Value>(&inspect).unwrap()["techniques"][0]["choices"].as_array().unwrap().iter().any(|v|v=="Pizzicato"));
        let edit = |track, value: &str| InstrumentControl {
            track,
            param: "technique".into(),
            value: ControlValue::Choice(value.into()),
        };
        let batch = |edits| Command::SetInstrumentParams {
            edits,
            expected_revision: None,
        };
        let before = s.project().clone();
        assert!(
            s.agent_command(batch(vec![edit(violin, "pizz"), edit(guitar, "slap")]))
                .is_err()
        );
        assert_eq!(s.project(), &before);
        assert_eq!(edit(guitar, "harmonics").resolve(&mut s).unwrap().value, 1.);
        assert_eq!(edit(bass, "Harmonics").resolve(&mut s).unwrap().value, 4.);
        s.agent_command(batch(vec![
            edit(violin, "pizzicato"),
            edit(bass, "slap"),
            edit(guitar, "harmonic"),
        ]))
        .unwrap();
        assert_ne!(s.project(), &before);
        s.undo().unwrap();
        assert_eq!(s.project(), &before);
    }
}
