//! How Auris Studio fits together.
//!
//! # Issue drafts and disclosure consent
//!
//! [`crate::issue_report::Draft`] is ephemeral and excludes application logs, user prompts and
//! musical preference evidence until the person approves each exact local excerpt. Consent
//! is scoped to one draft, never persisted in settings, and cannot be granted by a model or
//! permission-bypass mode. Editing or removing a private excerpt revokes its approval and
//! invalidates any derived AI assessment. The desktop snapshots this launch's bounded logs,
//! the current chat/selected song conversation, and recent preference evidence; it does not
//! attach project files or audio. Local redaction is best-effort, so review remains necessary.
//!
//! `suggest_issue_report` returns only an optional invitation, after distinguishing application
//! limitations from missing agent tools, configuration, denied permissions and transient errors.
//! The desktop opens it only on a human action. Optional AI diagnosis separately asks to send the
//! displayed draft to the configured provider, with no tools, saved instructions or history.
//! It examines supplied evidence and cannot establish reproduction or source-level root cause.
//! Clipboard and browser actions use the same consent-filtered body. GitHub opens without a body
//! in its URL; the person pastes, reviews and publishes there.
//! Model-authored title/explanation proposals also require local review before entering the draft.
//!
//! # Questions with fixed answers
//!
//! A [`crate::choices::ChoiceCard`] is how an agent asks the person to pick: exclusive, or with
//! `multiple` several at once. The editor's agent offers one through `offer_choices`, the song
//! workshop's director as the `choices` beside its reply (kept on the
//! [`crate::workshop::Message`]). Neither waits inside a model turn — a tool that blocked on a
//! person would hold the provider's request open for as long as they are away. The agent ends
//! its turn instead; the window draws the card, and the pick goes back as the person's next
//! message, the exact labels [`crate::choices::ChoiceCard::answer`] writes. Typing anything else
//! passes the card by. The tool is left out of the saved-project catalogue, which has no window.
//!
//! # Runtime tools
//!
//! Saved-project MCP registers and dispatches through the toolbox execution registry.
//! Runtime discovery and help use the same enabled tool set as execution.
//! Built-in backends share documentation search, discovery, help and capability tools.
//! Saved and live tools share exact note editing by song bar and beat, stable object references and
//! content revisions. The single mixer_graph entry point dispatches typed graph operations.
//! Arrangement, authored controller curves, timeline and performance commands live in the session;
//! saved execution adds persistence, while the desktop retains document ownership and Undo.
//! Detached agent jobs share a worker/owner continuation for vocals and file delivery. Export
//! workers stage and inspect encoded bytes; only the unchanged owner publishes those files.
//! Agent audio delivery captures the requested range as private floating-point stages before
//! integer encoding. One attenuation-only gain enforces the requested peak ceiling without
//! editing the document; stems share that gain to preserve their relative levels. The encoded
//! bytes are checked again before publication. Earlier mix analysis is not a delivery guarantee.
//!
//!
//! The workspace has no root crate — `cargo doc` on it produces a list of crates and no
//! account of how they relate. This module is that account. It lives here because `auris-session`
//! is the only crate that depends on every other backend crate, which is what lets the links below
//! actually resolve; a page anywhere else could name its neighbours but not point at them.
//!
//! Nothing here is code. Read it alongside the crates it describes rather than instead of them:
//! each crate's own front page explains what that crate is for, and this one explains why the
//! boundaries between them are where they are.
//!
//! # Project tabs and windows
//!
//! Each desktop project tab owns a separate session, undo history, recovery workspace,
//! agent conversation and background jobs. A native window retains those document entities
//! and paints the selected one. New and open commands add tabs; an already-open path selects
//! its existing tab and activates its window. Closing a tab checks that document's unsaved
//! changes. Closing a window checks all its tabs, and application quit collects save decisions
//! from every project before closing any. Save approvals carry document identities and
//! revisions so edits made during an asynchronous save require another decision.
//!
//! Realtime audio has one owner. Other sessions use [`crate::Session::set_audio_suspended`]
//! to release hardware while retaining their documents and offline rendering capabilities.
//! An explicit playback, recording or monitoring command transfers ownership; focus alone
//! does not. A recording session refuses suspension. Headless sessions never acquire hardware.
//! The desktop coordinates tabs and windows; device lifecycle remains in the session layer.
//! Settings editors save differences against their previous snapshots with
//! [`crate::Settings::save_changes`] so an unrelated setting from another window survives.
//!
//! # Agent conversations
//!
//! The new-song workshop is a persistent natural-language conversation. A tool-free director
//! asks focused questions or dispatches one to three independent composer workers, choosing the
//! count to fit the request. Further requests can add rounds without selecting a candidate;
//! the director receives earlier titles and concepts alongside the conversation. Each composer owns
//! a headless session and edits it through the normal session commands. Provider calls run in
//! parallel; voice inference and final audition rendering use a bounded audio-work gate.
//! Progress describes observed command stages, never simulated elapsed-time percentages.
//! Selecting an exact candidate sets the baseline for further edits without closing the chat.
//! Without an explicit selection, the latest successful round supplies the baseline only when
//! it contains a single candidate. Failed revisions retain that earlier baseline; comparisons
//! require an explicit choice. This implicit continuation does not record a preference selection.
//! A successful single-candidate edit of the selected song advances the baseline to that result.
//! Comparisons, cancelled jobs and recovery of older rounds do not change the selection.
//! Descendants open that candidate's saved score; selection never regenerates the music.
//! The session's `workshop` store retains transcripts, comparison rounds, parent identities,
//! documents and audition assets. The application keeps one library of named workshop
//! conversations, [`crate::workshop::Store::library`], in the configuration directory, including
//! their drafts, attachments and candidate feedback. It belongs to no project because the workshop
//! opens before one exists: a store keyed by the open document would be a fresh, empty recovery
//! folder on every launch. A window that finds the last conversation open elsewhere starts a new
//! one. Archiving is reversible; deleting, after a confirmation, removes the conversation's folder
//! with its attachments and generated songs, and leaves the learned preferences alone. Opening or
//! deleting another conversation waits until production has stopped. Decoded score references
//! longer than a few kilobytes are kept beside the transcript, named by their content, so the
//! transcript itself stays small enough to rewrite on every turn.
//! Opening a candidate in the editor copies its history into that project's editor conversation.
//! Explicit one-to-five-star ratings and comments belong to the exact candidate and inform
//! subsequent requests in that conversation; they never change the score or start production.
//! The frontend owns presentation, provider selection, audition and explicit editor handoff.
//! Local cross-project preference evidence records contextual choices. It is optional, inspectable
//! and clearable, and does not infer dislike from nonselection or override explicit instructions.
//! The desktop's personalization settings show the recent preference history, allow corrections to a
//! request or chosen alternative, and support individual removal or a confirmed history reset.
//!
//! Neither kind of workshop memory grows without bound in model context; the thresholds are
//! [`crate::workshop::digest_policy`]. A conversation whose model-facing tail outgrows its budget
//! is summarized by the configured model, and the director and composers then receive that summary
//! and the newest messages verbatim; the readable transcript keeps every message, because rounds
//! and the editor handoff refer to them by position. Once the stored choices outgrow theirs, the
//! oldest are summarized, moved to an append-only archive beside the preferences rather than
//! deleted, and the director receives that summary, labelled as one, beside the newest choices.
//! Summaries run in the background only while the director is idle, are applied only against the
//! exact state they were written from, and a failed one changes nothing. Resetting the history
//! removes the summary and the archive as well. The panel's own model memory has its own
//! compaction (`auris_agent`'s turn summaries), which this does not change.
//! Corrections compare the original observation under the storage lock, so concurrent selection,
//! deletion or reset cannot be silently overwritten. Preference I/O runs on a background executor.
//! Direction planning, lyric generation and composer workers share the agent's musical-design
//! principles. The conversational composer extends the resolved live-agent prompt with its
//! isolated-session contract: expressive note authoring, purposeful arrangement, a mixer pass
//! and inspection of the current full mix. The `SongRequest` authoring API also provides a
//! source-and-singer setup without notes and validates authored-note, mix and vocal evidence
//! before rendering standalone candidates. A failed agent never silently falls back to a
//! generated song. These checks establish completion evidence, not musical quality.
//!
//! A composer is offered only the tools that work inside its candidate and do something there.
//! A tool the candidate refuses (playback, nested generator jobs, network, files outside its
//! workspace) or one that has no reader there (a choice card, an issue draft, an attachment
//! export, an execution trace, silencing a lint finding the user never agreed
//! to) is left out of its catalog, of `discover_tools`
//! and of `capabilities`, and is still refused if called. A cheaper model reads an offered tool as
//! a usable one: given the whole catalog, Sonnet spent most of its failed calls on refused tools,
//! and GPT Luna put up a choice card and waited for an answer no one would give.
//! [`crate::AgentPreferences::withheld_tools`] carries the list to the agent runtime, which never
//! saves it; the chat panel's catalog is unchanged.
//!
//! A conversation also retains a bounded `memory.production.json` beside model memory.
//! The session defines attributed intent/role/motif/decision notes and revision-bound evidence;
//! the agent runtime owns persistence under the same generation lock as conversation history.
//! Reset removes both files, and Save As copies both. Tool observations enter through the host,
//! independently of model summaries. Inspection reconciles clip IDs and conservatively marks
//! evidence stale after a revision change (including Undo) or document restart. Coverage tracks section excerpts,
//! boundaries, endings and loop joins; measurements never establish human preference.
//! Large record views use immutable report pages while the complete record stays on disk.
//! An optional workflow selection belongs to this record; model-facing task instructions live
//! in the toolbox. The compact prompt is experimental and retains the same selected tool catalog.
//!
//! Candidate rounds own a baseline and up to three score snapshots. Detached jobs build exact
//! note/accompaniment alternatives and render them with common protective gain. Owner checks,
//! content revisions, expiry and cancellation precede publication and adoption. Adopting a
//! candidate copies the evaluated score as one Undo edit, never regenerates it. Scoped phrase
//! operations produce ordinary validated note patches while preserving explicit ranges and
//! protected notes. The live candidate catalog is opt-in so existing local-model context
//! budgets are not silently enlarged; saved-project tools use the same canonical commands.
//!
//! [`crate::conversations::ConversationStore`] manages project-local conversations independently
//! of the score. Creating, renaming, archiving, deleting or opening a conversation neither changes
//! the music nor records an Undo step. The desktop owns navigation and focus; the agent library
//! owns bounded model memory and provider execution. Readable transcripts and composer drafts
//! survive model-memory compaction. Resuming a conversation continues against the current score,
//! never the score that existed when a historical message was written.
//! Messages submitted during a turn wait in a conversation-local queue. The desktop dispatches
//! them in order after successful completion; Stop and failures pause the queue. Queues survive
//! reopening as paused drafts. Explicit priority sends cancel the current worker, wait for its
//! native shutdown, then resume from checkpointed model memory. Each backend checkpoints the
//! pending request before model work, so cancellation retains its intent and uncertain outcome.
//! Conversations can also refer to symbolic MIDI scores. [`crate::midi_reference::MidiReference`] owns bounded
//! SMF decoding, exact note/lyric snapshots and immutable storage. The desktop edits a copy in
//! its inline piano roll; this never modifies the source clip or imported file. Snapshots live
//! under the settings directory's `conversation-midi` folder so queued and historical turns
//! retain their own score. All agent backends receive the score as bounded reference text,
//! with explicit tick units and source origin, rather than an audio-listening claim.
//! [`crate::music_reference`] also captures bar-delimited chords in a fixed key and meter,
//! and instrument/preset identities selected in the timbre map. These immutable JSON references
//! use the existing text-attachment transport and never apply harmony or instrument edits.
//! The new-song workshop shares the desktop reference editor but owns a separate draft.
//! Its background owner decodes references once when a message is submitted and retains the
//! resulting text in [`crate::workshop::Message`]. Both the director and isolated composers
//! receive those snapshots, including on recovery; later source-file edits do not rewrite them.
//! Editor handoff keeps readable attachment paths and model reference context.
//! Each user message retains its attachment references as display metadata, so the transcript
//! can identify sent files after reopening. These references never repopulate the next draft
//! or authorize file access; only files explicitly attached in the current window can do that.
//! Both conversation surfaces accept audio, image and UTF-8 text attachments through a picker
//! or file drop. Explicitly submitted files are copied on a storage worker into a content-addressed
//! archive before model submission. Readable logs retain portable paths to these copies; Save As
//! carries them with the conversation even after the original files have moved. Selecting a file
//! opens a local image, selectable-text or audio preview without sending another model request.
//! Historical editor references never repopulate the next draft or grant model file access.
//! Workshop follow-ups and isolated composers reuse the latest archived references associated with
//! their comparison round; arbitrary paths in restored workshop metadata are never sent.
//! User messages, candidate titles and concepts support mouse selection and platform copy shortcuts.
//!
//! Storage runs on background threads. Stable locks serialize metadata edits, transcript revisions
//! reject stale windows, and runtime memory generation tombstones prevent deleted conversations
//! from reappearing after late worker writes. Browsing a different conversation does not detach
//! the running worker or transfer its approvals. A different conversation becomes executable only
//! after the current worker is stopped. A project-wide process lease prevents simultaneous turns
//! in different windows and is released between turns. Save As copies storage after cancellation;
//! it never transfers live worker channels to a different document.
//!
//! # Track overview
//!
//! [`crate::Session::watch_track_overview`] enables simultaneous observation of the tracks.
//! Each render track publishes its own post-fader stereo signal into a preallocated, lock-free
//! scope, independently of the plugin editor and the single-source audio visualizer. Readers
//! are replaced on graph rebuilds so removed or replaced sources cannot leave stale audio.
//! [`crate::Session::track_overview_frame`] copies samples on the caller's thread without an FFT.
//! Mechanical observation is the union of overview and instrument-editor requests; closing one
//! reader leaves the other active. Observation does not edit the project or its undo history.
//! The desktop owns the grid layout, selection, display freeze and mechanical projections.
//!
//! # Piano-roll editing
//!
//! The desktop's piano roll keeps its snap grid and absolute/relative preference in
//! [`crate::Settings`], independently of the arrangement's project division. Grid, zoom,
//! pointer anchors and temporary modifier overrides are presentation policy; the session
//! receives concrete note positions through `move_notes`, `duplicate_notes_at_offset` and
//! `resize_notes`. Selected notes share the grabbed note's delta, preserving phrase timing.
//! Creation uses absolute song positions; relative dragging preserves the original start
//! or end offset, rather than quantizing a note's duration. These gestures are undoable
//! document commands, while changing the editor's snap preferences is not a document edit.
//!
//! # Authored note replacement
//!
//! [`crate::Session::replace_notes`] validates a complete note sequence before replacing
//! only the authored notes of one clip. Clip timing, curves, transforms and recipe survive.
//! The operation records one Undo step; identical sequences are no-ops, including an empty
//! sequence on an empty clip. Agent `edit_notes` places notes by song bar and fractional
//! beat, never by tick: the session does the multiplication a model kept getting wrong, and
//! refuses an attack between subdivisions instead of writing it. Pitches are numeric MIDI and
//! notes are addressed by original storage indices checked against a content revision. That
//! check is per clip: the session remembers what the revisions it handed out held of each clip,
//! so a revision read before an edit elsewhere still edits a clip nothing has touched since, and
//! a refusal names the clip that changed. An update may name only a bar or only a beat and keeps
//! the other. Patches and replacements share an atomic batch across up to sixteen clips. Large batches can be read
//! once from bounded JSON input before authorizing the exact draft. The source is not an asset.
//! Saved MCP keeps a version of changed documents; live execution creates one unsaved Undo step.
//!
//! # Reusable sounds
//!
//! [`crate::SoundPreset`] holds an instrument's complete state and its ordered insert effects,
//! including bypass switches and opaque hosted-plugin state. [`crate::SoundBook`] keeps named
//! user sounds in the installation's configuration directory. Applying a sound copies its
//! settings into the document: playback and project reopening never depend on the user library.
//! Library edits reload under a cross-process lock and write atomically. Overwrite, rename and
//! delete require the exact previously displayed entry, refusing stale edits from another window.
//! These operations change only the library; applied project settings and factory patches survive.
//! Duplication copies the selected saved entry under a new name, including its insert chain and
//! external references, without reading a selected track or changing the original entry.
//! SoundFont references use resolved file paths and bank/program pairs; applying remaps the font
//! to the receiving project's identity. Hosted binaries remain external library references.
//!
//! [`crate::Session::capture_sound`] and [`crate::Session::apply_sound`] own this workflow for
//! every frontend. Applying replaces the target's instrument and complete insert chain as one
//! undoable command, allocating fresh effect identities and removing the old instrument/effect
//! automation. Notes, track faders, pan and routing belong to the song and stay in place.
//! Sidechain track identities also belong to the song and are not part of a reusable sound.
//! [`crate::factory_sound_families`] groups editable starting patches beneath every physical
//! instrument. Each family's first patch keeps the engine's existing default parameters; other
//! patches override exposed controls. All use the same data and application path as user sounds.
//! The browser can collapse families and search their translated patch names. Family display
//! names may broaden, while stored plugin identities and existing project settings stay stable.
//!
//! # Live instrument discovery
//!
//! [`crate::Session::sound_library_job`] snapshots loaded fonts and configured plugin search roots for a
//! worker-owned search catalog: built-in instruments, loaded SoundFont presets, the saved user and
//! factory sounds of [`crate::SoundBook`] and [`crate::factory_sounds`], and every CLAP and VST3
//! instrument with its presets. The desktop map ([`crate::Session::timbre_map_job`]) is drawn from
//! the same catalog and the same acoustic index, so a sound the agent can find is a point on the
//! map and the other way round. `search_instruments` takes one [`crate::SoundSearch`]: name
//! words alone page through the catalogue, and `like`, `audio`, `targets` or `envelope` rank
//! measured sounds through a reusable background acoustic index instead. Each page holds at most
//! 50 exact, process-local preset IDs. Both MCP and Rig use the same session implementation. MCP
//! resolves IDs against the named saved project and passes them as `sound_id`; Rig resolves
//! against the unsaved document and passes them as `set_instrument.instrument`.
//!
//! CLAP discovery providers supply locations and opaque load keys. VST3 supplies unit programs
//! and standard preset files. Only published preset interfaces are searchable; a private plugin
//! browser is not a preset API. Applying a native preset prepares a separate instance first,
//! snapshots its state, then records one undoable edit. No preset path is supplied by the model.
//!
//! Third-party code runs in the plugin worker process for every frontend alike
//! ([`crate::handle_plugin_discovery_worker`]): listing a plugin file's instruments and presets,
//! measuring one of its sounds, and rendering an audition note. A plugin that crashes or hangs
//! ends its own child, and the window, the command line and the MCP server see the same catalog.
//! A saved sound counts as third-party when its instrument, an insert or its SoundFont lives in a
//! file; one made of built-in parts is measured in the caller's process. Each listing is kept on
//! disk under the plugin file's stamp and each measurement under its files' stamps, so the cost
//! of loading every preset is paid once per installed version. Building an instance is nearly
//! all of a plugin sound's measuring cost, so a lone CLAP or VST3 instrument is built once per
//! sound and started afresh between its nine notes; see the worker's `native` module for why that
//! measures as faithfully as a fresh instance per note does. Adopting a sound — applying it to a
//! track — still loads the plugin in the document's process, because the track is going to play it.
//!
//! Acoustic indexing uses six reference triggers and the full standardized feature space. One
//! index measures at most 1,024 sounds: built-ins first, then saved sounds, SoundFont presets and
//! plugin presets last, so a plugin with thousands of presets cannot crowd out the application's
//! own sounds. Each failed/silent source is reported within fixed metadata and index budgets. Explicit refresh, library-identity changes,
//! bounded handle eviction and process restart invalidate IDs; heavyweight catalog eviction does
//! not redirect an issued handle. Neither discovery nor measurement edits the document.
//!
//! Acoustic discovery shares [`crate::SoundAxes`] with the desktop map: brightness and noise from
//! the reference notes' spectra, attack speed and held sustain level from the envelope measured on
//! C2, C4 and C6. [`crate::TimbreTargets`] are optional 0..1 values on those axes, so a target and
//! a point on the map mean the same thing. Words such as "soft" are translated into targets by the
//! calling agent; a person reads the map directly.
//! Responses expose the axes, measured envelopes and relative mismatch, never a probability or
//! listening judgment. `like` alone orders by full-feature distance; `audio` extracts monophonic
//! notes through [`crate::AudioTimbreQuery`] and ranks by pitch-aligned timbre mismatch against
//! the catalog's C3/C4/C5 planes; with targets either blends resemblance with the target distance.
//! Name, source and library constraints always apply.
//!
//! The measured envelope ([`crate::SoundEnvelope`]) is a separate render: C2, C4 and C6 at velocity
//! 100, held until the level settles or dies and recorded until the tail falls 60 dB, each phase
//! capped at four seconds. It reports attack, decay and release in milliseconds and sustain in dB
//! below the peak, so [`crate::EnvelopeTargets`] can be ranges a person or a model states in those
//! units. Both the map and the agent's index rank with the same distance. Those renders dominate a
//! scan, so whole measurements of sounds that live in files are cached under the configuration
//! directory, one file per sound, keyed by file stamp and measurement version; built-ins and saved
//! sounds made of them are code and are always measured.
//!
//! The live agent queries the owning session for built-in instruments, loaded SoundFont
//! presets and installed CLAP/VST3 instruments. The frontend supplies its configured plugin
//! search folders. Discovery caches plugin descriptors and issues opaque, session-local
//! handles; rescanning expires them rather than silently redirecting a prior selection.
//! SoundFont selections are validated against the loaded bank before any edit is recorded.
//! All replacements use the existing session commands and their Undo behavior. The model
//! never supplies a plugin filesystem path; MCP supplies its saved project path independently.
//!
//! # Visual audio inspection
//!
//! The live agent's `inspect_audio` command snapshots the open document through
//! [`crate::Session::audio_inspection_job`]. The UI checks permissions and creates the render;
//! a cancellable worker renders at most a minute and measures mel power, sample peak/RMS and
//! authored notes. The range is named the way [`crate::modulation`] names its regions — a
//! section and its occurrence, a bar range, or the whole song — through the same resolver, so
//! both tools mean the same bars by `section: "サビ"`. The picture is framed separately: the
//! piano roll fits the notes' octaves unless the model zooms it, and the mel bands can be spread
//! over one register. A changed revision or a replaced conversation discards the result.
//! Neither the document nor its files are written.
//!
//! `auris-toolbox` converts these measurements into an in-memory PNG and explicit captions.
//! The agent sends numeric data to every model and adds the last two inspection images to
//! ephemeral user-message context for vision-capable Ollama models (or a compatible vision
//! endpoint). Images never occur inside tool results, where Rig's Ollama transport rejects
//! them. Captured revisions remain explicit: old pictures are comparison evidence, not the
//! current sound. Image interpretation must not be represented as listening.
//!
//! The score panel describes authored notes before performance transforms, while mel power
//! measures the actual mix or a selected track's solo routing. A fixed colour scale preserves
//! gain differences. These representations intentionally answer different questions.
//!
//! `modulation_spectrum` is the same pipeline asked a rhythmic question: how each octave band's
//! loudness repeats. [`crate::modulation`] renders the chosen regions once on an ordinary agent
//! job ([`crate::live_agent::AgentJob`]), measures every band's envelope with
//! [`auris_dsp::modulation`], resamples it onto the score's beat grid through the tempo map and
//! only then transforms it, so the axis is cycles per beat and a tempo change does not smear it.
//! The region is a section (by label, one occurrence or all), every section in turn, a bar range
//! or the whole song, because comparing sections is what the measurement is for. The report
//! travels as the job's text; each door recognises the tool by name and lets
//! `auris-toolbox` draw its picture, exactly as it does for `inspect_audio`.
//!
//! # The music linter
//!
//! [`crate::lint`] finds problems with one right answer — a dozen notes struck on one tick, a
//! held minor second, a sustained note outside both the written key and chord, a duplicate
//! note, chords sounding under no chord symbol, a mix that clips, a track that plays notes and
//! makes no sound, a lone note rendered off its written pitch, a note of a chord the
//! instrument leaves out — and leaves everything
//! with more than one answer to people and agents. Score rules read the document
//! ([`crate::lint::lint_score`]); audio rules render the mix and every sounding track once on a
//! worker ([`crate::lint::AudioLintJob`]). A finding carries a [`crate::lint::Fix`] only when the
//! repair is obvious, and [`crate::Session::apply_lint_fix`] applies it as one Undo step at the
//! revision it was found at, refusing a stale one.
//!
//! The desktop re-lints the score after every edit and runs the audio pass in the background
//! only after an edit, once the document holds still and nothing else is playing, rendering,
//! singing or talking to a model. The agent lints only when it calls `lint_project` (with
//! `audio=true` for the render), and applies fixes by id through `apply_lint_fixes`. A clean
//! report is a mechanical check, never a claim about musical quality.
//!
//! What a song does on purpose is recorded in the document, not in anyone's settings:
//! [`auris_core::project::LintSuppression`] names one rule or every rule, over the whole song,
//! a track, a clip or every section with one label, and [`crate::Session::suppress_lint`] adds
//! one as an Undo step. The agent adds one only through `ignore_lint`, from a finding's id and
//! with a reason, and the policy has it confirmed the way a removal is: silencing a check is
//! the user's decision. Suppressed findings are counted, not reported, at both doors. Ignoring
//! changes what is shown and not what sounds, so it carries the last audio pass forward rather
//! than asking for another render.
//!
//! # Hearing unsaved music
//!
//! The live `listen` operation lets the model in the conversation hear the open document
//! itself. [`crate::Session::begin_listening`] snapshots it, a worker renders the bars and
//! encodes exact 48 kHz 16-bit stereo WAV bytes, and [`crate::Session::continue_listening`]
//! accepts the [`crate::audio_audition::Audition`] only while the document revision still
//! matches. Neither saving nor an audio output device is required, and listening adds no Undo
//! step. Nothing at this layer talks to a model: the frontend that dispatched the call hands
//! the clips to the model that asked, as audio input. `auris-agent` places them in the request
//! that follows the tool result, once, because neither rig's tool results nor an
//! OpenAI-compatible tool message can carry audio; `auris-mcp` returns them as MCP audio
//! content. A model that cannot take audio is never offered the tool, so no text stands in
//! for listening.
//!
//! The session retains at most four immutable raw excerpts behind opaque IDs. A comparison
//! requires identical bars and timing and delivers the baseline (`before`) ahead of the
//! current render (`after`); replacing the document clears the IDs. Both excerpts receive one
//! common attenuation when needed for the -1 dB estimated true-peak ceiling, so their relative
//! level is the mix's own. Measurements describe both the source and the exact decoded WAV;
//! audition protection never changes project faders or conceals a source overload. The
//! true-peak estimate uses 4x FIR interpolation, not a certified BS.1770 meter. Cancellation
//! is checked around render and encode, and stopped or stale work is never adopted.
//!
//!
//! # Offline music recognition
//!
//! `auris-analysis` recognizes written chords and sung melodies
//! on the CPU. Library timbre exploration uses [`crate::Session::timbre_map_job`]: a read-only
//! snapshot of the sound catalog shares immutable SoundFonts with independent background
//! instruments, measures matched reference notes through [`auris_dsp::timbre`] (in the plugin worker
//! for anything third-party), and retains a feature-space index.
//! The desktop places each sound on fixed [`crate::SoundAxes`]. Cluster colours and sound-to-sound
//! searches share a distance combining those axes with spectral detail, noise and release.
//! Recorded queries retain the raw note descriptors for pitch alignment.
//! Only adopting a sound edits a track. Map audition uses independent
//! output previews, including in an empty project. [`crate::Session::timbre_preview_job`] renders
//! an actual note from the same immutable library snapshot on a worker thread, and a plugin's
//! note in the plugin worker process. The desktop cancels obsolete requests before replacing or closing the preview.
//! Library family icons are separate metadata: `SoundIcon` interprets each preset's own name,
//! cluster summaries count every member's family, and an isolated agent completion can suggest
//! a name and an icon from that fixed vocabulary. Manual corrections live in application
//! settings, keyed by instrument ID, resolved font path/bank/patch, plugin file/id/preset or
//! saved sound name, rather than scan-local cluster IDs. The desktop applies these corrections before automatic hints.
//! The session collects written notes or shares source audio with
//! a worker job. Analysis returns a draft; applying harmony or a transcription is an
//! explicit, undoable session command. Source audio times stay in seconds until placement maps
//! them through the current tempo map. Cancellation and source/document validation belong to
//! the job boundary, never to the audio callback. Unknown harmony and silence are distinct,
//! and candidate scores are matching scores rather than calibrated probabilities.
//!
//! # The smallest complete program
//!
//! ```
//! use auris_session::{Session, SessionOptions};
//!
//! // No window and no audio device — the same session the command line tool drives, and the
//! // same one the desktop application drives with a device attached.
//! let mut session = Session::new(SessionOptions::headless())?;
//! let track = session.add_default_instrument_track("Lead")?;
//!
//! assert_eq!(session.project().tracks.len(), 1);
//! assert!(session.can_undo());
//! # Ok::<(), auris_session::SessionError>(())
//! ```
//!
//! * [`architecture`] — the crates, the direction they depend in, and the two threads.
//! * [`realtime`] — what may and may not happen on the audio callback thread.
//! * [`plugins`] — writing an instrument or an effect, with a worked example.
//! * [`composition`] — writing one part over the harmony a document already holds.
//! * [`timelines`] — the four maps laid along the song, and what the meter has that they lack.
//! * [`harmony`] — the key and the chords, and why they belong to the timeline.
//! * [`documents`] — what a project is on disk, and how it refers to files it does not contain.
//! * [`platforms`] — where macOS and Windows differ, and the rules that keep both alive.

pub mod architecture {
    //! The crates, the direction they depend in, and the two threads.
    //!
    //! # The dependency rule
    //!
    //! Dependencies run strictly downhill, and the boundary is enforced by what each crate is
    //! *allowed to name* rather than by convention:
    //!
    //! ```text
    //! BACKEND — no UI dependency of any kind
    //!   auris-core      types, music theory, plugin traits, project model — no local dependencies
    //!   auris-dsp       effects and DSP primitives
    //!   auris-synth     built-in instruments                      → auris-dsp
    //!   auris-sampler   SoundFont playback: the bank and the sampler instrument → auris-dsp
    //!   auris-clap      hosting of third-party CLAP plugins        → auris-core only
    //!   auris-vst3      hosting of third-party VST3 plugins        → auris-core only
    //!   auris-engine    render graph, transport, cpal in and out, offline renderer
    //!   auris-io        audio file import/export, project save/load
    //!   auris-video     note-roll videos: frames in software, encoded by an installed ffmpeg
    //!                   → auris-core only
    //!   auris-gpu       optional wgpu compute for offline analysis
    //!   auris-onnx      the one ONNX Runtime environment a process may build, used by
    //!                   auris-singer                              → ort only
    //!   auris-compose   phrase-level automatic composition: one clip over the harmony
    //!   auris-vocal     lyrics to phonemes, notes to voice-model frames → auris-core only
    //!   auris-singer    offline neural voice synthesis             → auris-core, auris-vocal
    //!   auris-i18n      interface text in every language
    //!   auris-session   the document, the engine and every command a frontend needs
    //!   auris-toolbox   the commands presented as tools for a language model → auris-session
    //!
    //! FRONTEND
    //!   auris-gpui      the desktop application  (binary: auris-studio)
    //!   auris-cli       the command line tool    (binary: auris)
    //!   auris-mcp       the Model Context Protocol server (binary: auris-mcp)
    //!   auris-agent     the model client — Ollama or OpenAI-compatible (library: background model worker)
    //!
    //! ALONGSIDE THE APPLICATION
    //!   auris-update-helper  replaces the installed binary once the application has exited,
    //!                        which is the one thing the application cannot do to itself
    //!                        (binary: auris-update-helper)
    //! ```
    //!
    //! Three rules carry most of the weight.
    //!
    //! **[`auris_core`] depends on nothing local.** It holds [`AudioBuffer`](auris_core::AudioBuffer),
    //! the [`Instrument`](auris_core::plugin::Instrument) and [`Effect`](auris_core::plugin::Effect)
    //! traits, the parameter model, the [`PluginRegistry`](auris_core::registry::PluginRegistry) and
    //! the serialisable [`Project`](auris_core::project::Project). Everything else is downstream of
    //! it, so a change here is a change to the whole system and is made carefully.
    //!
    //! [`auris_core::theory`] is here for that reason and no other. Keys, scales, chords and roman
    //! numerals started in the composer, where they were used; they came down when the document
    //! itself gained a key and a chord progression, because the document model may not name a crate
    //! above it. [`auris_compose`] re-exports the module, so the composer's own paths are unchanged.
    //!
    //! Both instrument crates depend on [`auris_dsp`], for its primitives and not its effects.
    //! [`auris_dsp::Adsr`] is the one that matters: the built-in voices and the sampler's
    //! per-note fade are the same generator, so an attack of five milliseconds means the same
    //! thing on both, and it will go on meaning the same thing after the next correction.
    //!
    //! [`auris_video`] draws a note-roll video in software and never carries an encoder: it looks
    //! for an `ffmpeg` already installed and pipes raw frames into it. A bundled ffmpeg would be
    //! tens of megabytes on every platform and an H.264 encoder inside it either GPL or the
    //! platform's own; the installed one brings whichever its owner chose. The desktop's preview is
    //! a frame from the same renderer the export uses, which is why the frames are drawn with
    //! `tiny-skia` below the session rather than by the window's toolkit above it.
    //! The chord caption follows the same rule: its names are outlined from an installed font
    //! rather than bundled, and the chords come from the written harmony or, when there is none,
    //! from the session's recogniser — which [`auris_video`] cannot name, so
    //! [`crate::Session::note_score`] fills them in. The tempo and the beat counter across from
    //! it need no recogniser: the score carries the tempo map and every notated beat in seconds,
    //! so the counter's polygon has as many corners as the signature in force has beats.
    //!
    //! **[`auris_engine`] does not depend on [`auris_dsp`] or [`auris_synth`].** It drives plugins
    //! purely through the `auris-core` traits. That is what keeps the plugin system honest: if the
    //! engine could reach for a concrete effect it would eventually do so, and the traits would
    //! quietly stop being sufficient for anyone else's. [`crate::Session::new`] installs those
    //! packs into the registry through [`crate::default_registry`].
    //!
    //! **A frontend depends on [`crate::Session`], on its own toolkit or transport library, and on the presentation
    //! crate for its reader — and on nothing else in the workspace.** There are two presentation
    //! crates because there are two kinds of reader: `auris-i18n` is every word said to a
    //! *person*, in their language; `auris-toolbox` is every word said to a *model* — tool
    //! names, descriptions, argument schemas and the work behind them, in English, because
    //! every model reads it and neither protocol has a language field. The window and the CLI
    //! take the first; `auris-mcp` and `auris-agent` take the second, and taking it from one
    //! shared crate provides the file-based MCP catalog and the rig agent's reference tools.
    //! The desktop also links `auris-agent`, its UI-free model transport library. Each chat owns
    //! a cancellable worker thread with an async runtime; channels carry requests, permission
    //! decisions and live-edit results. The worker never owns or edits the window's session.
    //! Dropping a worker cancels its network/approval waits without joining on the UI thread.
    //! Rig runs in-process. The optional Codex backend launches the official `codex app-server`
    //! over stdio. The Claude Code backend uses the CLI's bidirectional stream-json protocol.
    //! The OpenCode backend uses `opencode acp` over stdio (ACP v1).
    //! All CLI backends connect to a per-conversation, authenticated loopback MCP endpoint.
    //! All backends use one live tool host and the same desktop permission/edit path; this
    //! embedded MCP never opens saved projects independently. Each CLI owns its authentication;
    //! the application never reads or copies its credential files. The model catalogue probes
    //! available connections off the UI thread; selecting a model selects its route as one
    //! decision. API endpoint configuration is retained independently of that selection.
    //! CLI backends also expose native shell and file tools. Their working directory is the
    //! saved project folder, or disposable scratch space for an unsaved song. Native approvals
    //! cross the desktop's policy gate as `cli_command`, `cli_file_change`, or `cli_file_read`;
    //! external effects are durable and do not join the document's undo history. Codex keeps a
    //! read-only sandbox and untrusted-command approval policy: trusted sandboxed reads can run
    //! directly, while file writes and command escalations require a decision. Claude routes
    //! its explicit native tool catalog through ask rules and the stdio approval callback.
    //! OpenCode uses an isolated configuration directory, keeping its provider authentication in
    //! the CLI, and routes native permission requests through the same gate. It selects the
    //! configuration schema for CLI major version 1 or 2 before launching ACP; V2 exposes
    //! direct live tools with Code Mode disabled so each operation retains its own permission.
    //! Inference waits for the authenticated live tool catalogue to be requested; a saved
    //! project is also the CLI process directory, keeping its initial and ACP locations aligned.
    //! Custom provider
    //! configuration and user plugins are not inherited. Its model variants are selected as
    //! advertised model IDs. Native tools operate on external files; the open song is still
    //! edited through live MCP.
    //! Reference attachments are prepared in the transport worker, never on the UI or audio
    //! thread. Original audio snapshots have separate disk budgets (512 MiB per file, 1 GiB per
    //! turn/cache) from model payloads. Copying is streamed and cancellable. Text files are
    //! marked as reference data rather than user requests.
    //! CLI backends receive audio references as local CPU tempo/chord measurements,
    //! using the session's existing file analysis service on a temporary snapshot of the
    //! original attachment. This is explicitly not listening or note transcription.
    //! Long reports sample timestamped beats and chord windows with their strides disclosed.
    //! Preparation runs on a blocking worker with cancellation, before starting a model turn.
    //! A bounded conversation-local snapshot cache retains the attached bytes behind opaque
    //! attachment IDs.
    //! Version-one multitrack drafts extend this boundary with full MIDI range, percussion,
    //! explicit playback mapping and persisted declared provenance. Preview validates the same
    //! source-seconds mapping without editing. Unsupported fields are rejected before mutation.
    //! Multitrack application requires the preview's document revision and a digest binding the
    //! normalized draft and placement settings. Version two adds explicit timeline preservation
    //! or replacement, source tempo/meter anchors, controller tails, semitone bends and aligned
    //! written lyrics/readings/phonemes. Validation precedes the single import transaction.
    //! Singer takes retain immutable synthesis evidence: available engine/model/speaker/style
    //! identities, inference settings and input/output hashes. Remote claims and local hashes
    //! remain distinct; entry configuration hashes never stand in for model artifact hashes.
    //! Analysis rendering uses the existing snapshot/publication pipeline with precise frames
    //! or seconds, stereo float32 samples and a persistent manifest. Source-preserving output
    //! carries zero gain and separate document/render/dependency identities. An explicit
    //! [`crate::audio_input::AudioInputContract`] fixes the model input representation and bounds;
    //! incompatible inputs fail without lossy preprocessing. Optional
    //! [`crate::execution_trace`] collection records bounded transition evidence after consent.
    //! Permission checks keep the original invocation identity through normalization and have
    //! their own IDs and outcomes; completing a check never completes the pending invocation.
    //! The collector owns durable run payloads, data policy and schema-compatible replay;
    //! `docs/model-training.md` describes the public workflow.

    //! `export_audio_attachment` copies an attached original to a separate, conversation-scoped
    //! local analysis file, preserving bytes, rate and channels and returning its SHA-256. It never
    //! exposes the internal snapshot. One current copy per attachment is retained; re-export
    //! replaces the previous path, and attachment expiry removes it.
    //! `import_transcription` accepts an inline draft or a bounded local JSON file; file reading
    //! is authorized before I/O, then the exact validated draft crosses the canonical edit/revision
    //! gate. No worker mutates the session. Saved-project MCP offers the same session import command.
    //! Audio materials use `audio_assets`: bounded local filename search, keyless Commons search,
    //! source inspection, direct HTTP(S) ingestion and copy-on-write crop/reversal. File I/O,
    //! decoding, hashing and sample processing run in detached jobs; publication checks owner,
    //! revision, folder and render rate. Import and processing each create one Undo entry.
    //! Original assets remain intact. AudioSource provenance stores source paths/URLs, SHA-256
    //! and attributed creator/license claims with serde defaults for older projects; it is data,
    //! never verified rights or instructions. Remote search/download pass the network approval
    //! gate. EQ uses the existing mixer graph on audio-track inserts; no RT processing changes.
    //!
    //! Native audio API turns retain the same exact sources. Above 25 MiB, the session prepares
    //! a full-length 16 kHz PCM16 WAV for upload, preserving mono/stereo channels; the original
    //! remains available for local analysis. Decoding has the importer's 512 MiB sample budget,
    //! and preparation accepts at most thirty minutes. The transport bounds actual payloads
    //! at 128 MiB per turn; this is an Auris budget, not a provider capability guarantee.
    //! Live agents write bounded harmony with `edit_harmony` and singer lyrics with
    //! `write_lyrics`; both are undoable document edits and never regenerate notes.
    //! The song's words are kept twice, for two readers. A singer's notes carry what is *sung*,
    //! a mora or a word at a time; [`Project::lyrics`](auris_core::Project::lyrics) carries what
    //! is *read* — the line in force at each moment, as written — for video subtitles and the
    //! lyrics lane. Song composition writes each phrase there as it writes the vocal, and the
    //! agent's `write_lyrics` annotates the notes it fills in the same undo step, so neither
    //! door can produce a song with words and no lines. `edit_lyrics` writes explicit lines or
    //! rebuilds them from a singer track ([`Session::annotate_lyrics_from_vocals`](crate::Session::annotate_lyrics_from_vocals)),
    //! which can only spell kana — the notes carry nothing else — and so keeps a line already
    //! written over a sung line while it still reads to the moras sung there;
    //! nothing rewrites the annotation behind a person's back, and editing it never moves a note.
    //! Comments are the source-code habit brought to a score: text pinned to a place that
    //! nothing plays. A track holds them in song time along its lane and a note clip in its own
    //! time, optionally on a piano-roll row, so they move, copy and split with the notes they are
    //! about ([`Comment`](auris_core::Comment)). A node of the mixer graph holds them too, on its
    //! strip or effect slot and with no moment, so they leave with the effect they describe
    //! ([`CommentHost::Mixer`](crate::session::CommentHost::Mixer)). The session's comment commands
    //! ([`Session::add_comment`](crate::Session::add_comment) and its neighbours) are undoable and
    //! touch nothing audible. `inspect_project` lists every comment for an agent and
    //! `edit_comments` writes them; the instructions tell a model to read the comments in a
    //! passage before editing it and never to remove a person's without being asked.
    //! Bar-addressed harmony follows the meter map independently of the pointer editing grid.
    //! A supplied key replaces internal modulations; the range restores its previous key and
    //! chord (including silence) at the end, leaving outside harmony intact.
    //! Agent chord arrays give one explicit bar per entry, with whitespace inside an entry
    //! dividing that bar. String charts use explicit `|` bar groups or a catalogue name;
    //! unbarred multi-chord lists are refused before editing rather than guessed into one bar.
    //! `list_voices`, `measure_voice_range`, `search_voices`, `inspect_singer`,
    //! `set_singer_voice` and `sing` complete the vocal workflow. A voice's range is measured
    //! rather than declared — see [`crate::voice_ranges`] — and the measurement is the
    //! installation's, not the document's: the linter holds a measured singer to it and a sung
    //! phrase is written inside it. What a voice sounds like is measured the same way, once, by
    //! [`crate::voice_timbres`]: the window's voice map and `search_voices` read one book, so a
    //! scan in either makes the other fast.
    //! Voice discovery, local-access model loading, synthesis and WAV staging run on cancellable
    //! workers through `live_agent::VocalJob`. Only the UI continues a job against the original
    //! document revision, applies a validated voice/speaker or publishes its staged take, and
    //! records Undo. The same live policy gate covers these operations on every model transport.
    //! If
    //! `auris-gpui` ever needs `auris-engine`, `auris-core` or `auris-io` directly, something
    //! that belongs in the session layer has leaked into the UI. Move it down rather than
    //! adding the dependency.
    //!
    //! # Why a session layer exists
    //!
    //! Keeping the *rendering* backend UI-free is the easy part. The piece that usually leaks is
    //! the orchestration around it: building the registry, rebuilding the render graph after an
    //! edit, deciding which changes need a whole new graph and which fit in a command, tracking
    //! undo, resolving a parameter to the plugin that owns it. All of that is [`crate::Session`],
    //! so a second frontend reuses it instead of reimplementing it slightly differently.
    //!
    //! The command line tool exists as much to keep the split honest as to be useful: it drives
    //! the identical session with no window and no audio device, so anything that leaks into the
    //! UI stops compiling there. `auris-mcp` is the same wager made a third time — the identical
    //! session behind the Model Context Protocol, over stdio, so a language model's harness can
    //! write, render and inspect projects as tools. The `auris-agent` library approaches it from the
    //! other direction: Auris itself dials a model — a local Ollama server or any
    //! OpenAI-compatible API — offers read-only toolbox references and live session commands.
    //! Antigravity CLI is a separate signed-in transport. Its text-only headless stream has no
    //! external approval protocol, so an ephemeral agent with no native tools returns structured
    //! toolbox requests. Auris validates and executes those through the same ToolHost and live
    //! permission checks; CLI shell/file tools are never enabled. Its private working folder
    //! carries the agent, output schema and an isolated `--gemini_dir` profile, while
    //! authentication stays inside `agy`. Completed
    //! text is restored through the shared transcript; CLI session identifiers are never reused.
    //! The desktop executes [`live_agent::Command`](crate::live_agent::Command) against the
    //! currently open session, so changes appear immediately and remain unsaved and undoable.
    //! An agent's `set_loop` records both the region and its enabled state in that request's
    //! Undo group. Human transport toggles remain unrecorded listening choices; the agent must
    //! not use that toggle path, which synchronizes the switch across earlier history snapshots.
    //! The host brackets each user request with `begin_agent_request`/`end_agent_request`,
    //! passing the user's words so the versions on either side of the request carry them.
    //! Synchronous commands and worker publication tag the ordinary history while they execute;
    //! adjacent edits with that tag share one snapshot. No gesture stays open while the model
    //! thinks. Human edits remain separate and interrupt a request's ownership. Live `history`
    //! reverses only the latest uninterrupted group with a numeric revision guard; saved-project
    //! adapters do not expose ephemeral session history.
    //! The desktop owns [`agent_policy::Policy`](crate::agent_policy::Policy): every live tool
    //! asks it for a decision, and live edits are checked again immediately before execution.
    //! Deny rules override every mode; plan mode forbids mutations even with an allow rule.
    //! Saved policy deserialization migrates known retired operation names before validation.
    //! Retired grants return to the mode's defaults rather than granting a broader command;
    //! retired denials cover their successors. Unknown rules still fail closed.
    //!
    //! One-time approvals bind the exact command to the current document revision. Standalone MCP
    //! adapts the shared command catalog to saved projects and does not consult this live policy.
    //! Auto-review mode delegates operations needing confirmation to a separate conversation
    //! with the selected backend/model and no execution tools. It receives human requests and
    //! exact operation evidence, never authority from the executing model. Deny rules run first;
    //! repeated long strings use a lossless shared-text encoding within a 256 KiB request.
    //! Background evidence collection supplies recent completed native calls and bounded current
    //! project-local script snapshots, with contents and SHA-256. Hidden/external paths and
    //! oversized scripts are not silently treated as inspected. Script hashes and resolved paths
    //! are checked again after an approving review; changed evidence cannot grant a permit.
    //! review approval grants only a one-time permit after the desktop checks the document and
    //! policy again. A refusal blocks the operation; uncertainty, malformed output, unavailable
    //! models and timeout leave manual confirmation available. Cancelling the pending approval
    //! also cancels the review. Bypass skips this review as well as user confirmation.
    //! New manually written agent compositions use bounded `edit_harmony` section labels as well
    //! as key/chord metadata. A section-only edit preserves harmony and notes, restores the prior
    //! section after its range and is one undo step. Song-spec compositions already carry their
    //! form into the document; clip names and assistant prose are not section metadata.
    //! The MCP presentation supports explicit short project handles (never an implicit current
    //! project), startup task groups, concise schemas and full on-demand help. Discovery handles
    //! have a random process scope and are checked against the owning library snapshot; refresh,
    //! library changes and bounded handle eviction invalidate them. Search filters apply before paging or neighbor selection,
    //! and diagnostics are read separately. Saved-file tools share the desktop's configured
    //! plugin paths for searching and selecting sounds. Diagnostics page the searched roots,
    //! detected files and load outcomes alongside scan and acoustic measurement failures;
    //! reading them uses the existing snapshot without rescanning or loading plugins.
    //! `configure_plugin_paths` reads or edits these machine-level roots through
    //! [`Settings::edit_plugin_paths`](crate::Settings::edit_plugin_paths). It refuses malformed
    //! settings, saves only changed preferences and requires a fresh sound search afterward.
    //! [`Session::setup_tracks`](crate::Session::setup_tracks)
    //! creates a bounded batch
    //! as one transaction; the saved-project adapter saves once and retains bounded retry receipts.
    //! [`Session::set_instrument_params`](crate::Session::set_instrument_params) and
    //! [`Session::replace_notes_batch`](crate::Session::replace_notes_batch) group bounded
    //! control or score edits into one undo step. Failed batches leave the document intact;
    //! unchanged retries create no history. Their saved-file tools save once and keep one version.
    //! Conversation compaction is presentation work in `auris-agent`: a tool-less model
    //! summarizes older exchanges while the latest two completed exchanges remain verbatim.
    //! Summary failures leave history intact, and summaries never grant tool permissions.
    //!
    //! **New work that is a *command* — anything a user could ask for — goes in `auris-session` so
    //! every frontend gets it. New work that is *presentation* stays in the frontend.**
    //!
    //! Track conversion follows this boundary too. [`Session::convert_track_job`](crate::Session::convert_track_job)
    //! captures an instrument/drum source or a singer performance for a worker; the session lands
    //! the result as a float WAV in `Audio/` and replaces the track in one undo step. Only source
    //! processing, including instrument automation, is baked. The track id, mixer, effects, outputs
    //! and mixer automation survive, so the audio passes through the same mix exactly once.
    //! Singer conversion reuses a current take or renders the selected voice for the current score.
    //! The resulting clip starts at zero, retaining lead-in silence and the original timing; it
    //! plays at a fixed audio speed. A cancelled render or an edited document cannot replace a score.
    //! The desktop track menu, `auris convert-track-to-audio <project.auris> --track <name|id:number>`,
    //! and the toolbox's `convert_track_to_audio` command share this operation. File-based frontends
    //! keep the saved score as a version before saving the converted project.
    //!
    //! [`Session::offset_gain_range`](crate::Session::offset_gain_range) shifts an existing
    //! envelope, preserving its shape and the values outside the requested range.
    //! [`Session::render_range_options`](crate::Session::render_range_options) converts a
    //! timeline selection through the tempo map. The toolbox presents these commands as
    //! section-relative gain and audition tools. Auditions return the absolute local WAV
    //! path and measurements through either frontend; clients open the file for playback.
    //!
    //! Availability is also session knowledge: [`Session::playback_readiness`](crate::Session::playback_readiness)
    //! distinguishes loaded instruments from empty samplers and guide/stale vocals. Shared
    //! voice discovery reads the same settings as the desktop library. Effect-chain tools call
    //! the session's routing commands; [`Session::write_automation_points`](crate::Session::write_automation_points)
    //! validates a whole parameter batch before making one undo step. Authored motif and rhythm
    //! travel with each clip recipe, so local regeneration keeps those musical choices.
    //!
    //! The common `listen` command, [`audio_audition`](crate::audio_audition), renders a short
    //! excerpt, optionally pairs it with a retained immutable audition for comparison, and
    //! returns the WAV for the controlling model to hear itself (see "Hearing unsaved music").
    //! Saved calls retain an opaque listening context across fresh sessions; both adapters
    //! share bounded excerpt retention and protective gain. Numeric inspection presents
    //! measurements and a spectrogram. Short preview files receive protective
    //! attenuation independently of ordinary delivery renders and never change project gain.
    //! MCP clients can therefore repeat listen, localized edit and listen,
    //! even when the controlling model accepts only text. The critic has no editing tools.
    //! An accepted upload is not proof of accurate hearing: observations remain fallible,
    //! refusals must stay visible, and numeric audio analysis remains separately identified.
    //!
    //! # A selection is an argument, never a field
    //!
    //! Several commands mean something different depending on what is selected, and none of them
    //! holds a selection: [`audition_track`](crate::Session::audition_track) sounds a chord on
    //! whatever instrument is to hand, and [`record_targets`](crate::Session::record_targets) says
    //! where a take would land. Both take an `Option<TrackId>` from the caller.
    //!
    //! A selection belongs to whatever is *showing* the document. The command line has none at all,
    //! two windows onto one session would have one each, and a `selected` field on the session
    //! would be a piece of view state that every frontend then had to remember to keep true. What
    //! the session does own is the deliberate half — the armed tracks are stored, because arming is
    //! something a person did rather than somewhere they happen to be looking. A selection can
    //! stand in for exactly one arm, which is why arming is what a band recording at once does:
    //! there is only one thing an eye can be on.
    //!
    //! # The two threads
    //!
    //! A piano-roll phrase audition snapshots explicit note indices with
    //! [`Session::note_selection_preview`](crate::Session::note_selection_preview).
    //! Onsets, releases and velocities retain the selected phrase's rests and overlaps;
    //! the tempo map at its current location converts them into relative sample frames.
    //! [`Session::play_note_selection_preview`](crate::Session::play_note_selection_preview)
    //! sends the immutable schedule to the audio thread, which splits blocks at each event
    //! without advancing the transport. Releasing or cancelling the gesture stops its voices.
    //! Replaced schedules return through the same retirement channel as replaced graphs.
    //!
    //! Audio preferences select a host as well as a device. Windows builds include WASAPI
    //! (the default shared-mode host), with CPAL's realtime priority support enabled. The `asio`
    //! Cargo feature adds ASIO and is forwarded by every frontend through the session to the
    //! engine. Distributed Windows releases enable it explicitly; local builds default to WASAPI.
    //! ASIO input clones the output's device so both directions share the same driver, stream
    //! state, sample rate and buffer size. A host or output change closes capture before output
    //! and reattaches monitoring to the new engine; a recording take refuses such changes.
    //! ASIO output capabilities are cached before opening a stream, because enumerating other
    //! drivers while one is loaded is not supported. Hardware buffer size is queried from the
    //! stream on the control thread; renderer chunk size and requested size are not evidence of
    //! hardware latency. A buffer's duration is not a round-trip latency measurement.
    //!
    //! The UI thread owns the [`Project`](auris_core::project::Project), which is the editable
    //! document. The audio thread owns an [`auris_engine::RenderGraph`], which is that document
    //! flattened into something renderable without a single allocation: live plugin instances,
    //! note events already converted to absolute sample positions, every scratch buffer pre-sized.
    //!
    //! ```text
    //!        UI thread                                    audio callback
    //!   ┌──────────────────┐   EngineCommand::SetGraph   ┌────────────────────┐
    //!   │ Project (edited) │ ──────────────────────────► │ RenderGraph        │
    //!   │ RenderGraph::build                             │ Transport          │
    //!   │                  │ ◄────────────────────────── │ render_block()     │
    //!   └──────────────────┘   retired graph (dropped)   └────────────────────┘
    //!         collect_garbage()                                 meters ▲
    //!                                                        playhead ▲
    //! ```
    //!
    //! A structural edit rebuilds the graph off the audio thread and sends it down a bounded
    //! queue; the audio thread swaps it in and pushes the old one back so its destructor — which
    //! frees plugins and sample buffers — runs on the UI thread. Small changes such as a fader
    //! move travel as cheap [`auris_engine::EngineCommand`]s instead. See [`super::realtime`].
    //!
    //! # Transactions
    //!
    //! Every mutator on [`crate::Session`] records its own undo step, so a pointer drag would
    //! push one step per pointer move. A gesture therefore wraps itself in a transaction with
    //! [`Session::begin_transaction`](crate::Session::begin_transaction) and
    //! [`Session::end_transaction`](crate::Session::end_transaction): one undo step for the whole
    //! gesture, and none at all when the drag changed nothing — which is what stops a selection
    //! click quietly pushing real history off the end of the stack. The transaction also batches
    //! the graph rebuild, so a structural edit inside one sets a flag and the close rebuilds once.
    //!
    //! # Reading a file is not a change to the document
    //!
    //! Decoding audio and reading a SoundFont are the two slowest things the application does that
    //! are not audio, and neither of them needs the document: each turns a path into bytes in
    //! memory. So each is split in two. [`decode_audio`](crate::decode_audio) and
    //! [`read_soundfont`](crate::read_soundfont) are free functions that run anywhere;
    //! [`Session::place_audio`](crate::Session::place_audio) and
    //! [`Session::install_soundfont`](crate::Session::install_soundfont) change the document, and
    //! so run on the thread that owns it. [`Session::import_audio`](crate::Session::import_audio)
    //! is still both halves in one call, for a caller with nothing else to be doing — the command
    //! line has nothing else to be doing. The gpui frontend runs the first half on a worker and
    //! keeps painting.
    //!
    //! Native melodic instruments are [`auris_synth::Physical`], one type registered once for
    //! each [`auris_synth::Model`]: piano, hammered dulcimer, acoustic and electric guitar,
    //! bass, bowed strings, mallet bars, bells, reeds and whistles. Each model is an engine
    //! behind one polyphonic shell that owns the voices, the controllers and the stereo
    //! image. Whatever rings on its own — a string's partials, a bar's or a bell's modes, the
    //! soundboard or box they drive — is a bank of damped phasors advanced eight at a time.
    //! Whatever only sounds while it is fed — a string under a bow, an air column on a reed
    //! or a jet — is the wave going round it in a delay line, and the hammer, the bow's
    //! friction, the reed and the jet are solved against that wave sample by sample. Every
    //! voice is allocated in `prepare`, and the ordinary plugin parameter/state contract
    //! carries the excitation controls through editing, automation, undo and persistence.
    //! How loud each register of the piano is comes from the measured rates at which its
    //! strings decay, not from a voicing table: a string can only give the bridge the energy
    //! it loses. A key struck too softly to throw its hammer lifts its damper all the same,
    //! so a note taken silently answers the ones played around it. The bowed strings keep
    //! Helmholtz's motion the way a player does, by catching a note firmly, easing off, and
    //! leaning in when the string slips twice a period; and they move the finger until the
    //! note is in tune, because a firm bow pulls it flat. Each engine's module note is the
    //! account of its own physics.
    //! All of them render in stereo by placing each note where the real instrument would put it,
    //! heard from the player's seat: a piano's or marimba's low notes on the left, the strings
    //! in orchestral seating with the violins left and the basses right, the dulcimer's bass
    //! bridge on the right. A note's place is fixed when it starts, so a held note never moves,
    //! and the gains `1 - pan` and `1 + pan` keep the mono downmix identical to the centred
    //! instrument. A `width` parameter scales the spread from mono to twice the natural image.
    //! Every model carries one [`auris_synth::Quality`] choice, `quality`, which holds for live
    //! playback and for any block the engine marks
    //! [`is_offline`](auris_core::ProcessContext::is_offline) — export, freeze, bounce,
    //! analysis — alike, so what plays as you work is what an export writes. Draft trims the modal instruments' partial budget to about a third and runs
    //! the bowed and blown ones at the host's own rate, which is what lets a dense part play
    //! live on a slow machine; Standard and High run those at twice the rate, and a string
    //! bowed near the bridge high on the instrument at twice that again. It defaults to
    //! Standard, which a live callback can afford. The level is taken when a note starts, so
    //! the control neither allocates nor disturbs a sounding note. The GPU is deliberately not involved in the sound: the
    //! heaviest of these models is a few thousand phasors a block, which a GPU round trip
    //! would cost more to schedule than to compute — the reasoning is [`auris_gpu`]'s own,
    //! under "When the GPU is used". Where the GPU is used is the picture of them.
    //! There is no sample asset behind these instruments. [`crate::DEFAULT_INSTRUMENT`] names
    //! the physical piano. SoundFont import uses the same worker/session boundary as before.
    //! [`auris_synth::Choir`] is a polyphonic instrument for wordless ensemble vowels. Each
    //! note is four singers, each a pair of two-mass vocal folds that lung pressure sets
    //! oscillating, solved against an eight-section vocal-tract waveguide behind a narrow
    //! epilarynx. Nothing prescribes the waveform: the pitch is the folds' own, held to the
    //! note by measuring each period and correcting tension, and breath is turbulence on the
    //! glottal jet. A note above a vowel's first resonance is sung with the vowel opened and
    //! the tract shortened, as sopranos do, because past it the tract stalls the folds. Its
    //! vowel, voice size,
    //! ensemble variation and stereo width are ordinary automatable plugin parameters; it uses
    //! instrument tracks and MIDI notes, with no lyric or offline voice-model setup.
    //! Its factory tract profiles, source controls and lip radiation are fitted offline to
    //! real sustained vowels, using the production DSP at 48 kHz and a frozen log-mel loss.
    //! Training and held-out singers are disjoint. Only calibrated constants enter the
    //! application; the fitting overrides require the development `choir-calibration` feature.
    //!
    //! Accompaniment interprets supported GM family hints as native instruments before looking
    //! for an optional installed font. The hint describes musical intent, not a promise to
    //! reproduce a GM patch: slap bass, muted guitar and string pads become editable starting
    //! parameters. The existing strum, mute, expression and pitch-performance stages still
    //! perform the notes. Explicit SoundFont and hosted sources take precedence and are
    //! validated before editing. Unknown families retain the ordinary reported fallback.
    //! Selection never rewrites notes.
    //!
    //! What the split buys costs one thing back: the document can move while a file is being read.
    //! The placing half is where that is caught — audio decoded against a sample rate the project
    //! no longer has is decoded again rather than laid down to play at the wrong pitch.
    //!
    //! Audio-track spectrograms follow the same split. [`Session::spectrogram_job`](crate::Session::spectrogram_job)
    //! shares the decoded source; [`SpectrogramJob::run`](crate::SpectrogramJob::run) analyses it
    //! on a worker with overlapping Hann windows and logarithmic frequency bands. Every channel
    //! is transformed separately before taking the maximum, so opposite-phase stereo stays
    //! visible. Time columns are bounded and pool every overlapping window, including in long
    //! sources. The frontend owns the display mode and image cache, and validates the job against
    //! the session's current source buffer before publishing it. Analysis stays in source
    //! coordinates: clip offsets, repeats and stretching are presentation mappings of that data.
    //! Other track kinds and the project overview use
    //! [`Session::rendered_spectrogram_job`](crate::Session::rendered_spectrogram_job): a render
    //! snapshot performs the arrangement on the worker before the same FFT analysis. Track
    //! views use the stem renderer's solo routing, including buses, extra outputs and master effects;
    //! the project view uses the current mix's mute and solo settings. The cache is keyed by
    //! document revision, obsolete renders are cancelled, and results from older revisions are
    //! discarded. Elapsed-time images are split at tempo changes to follow the musical ruler.
    //!
    //! The live visualizer has a separate stereo scope from the plugin editor. Each tap copies
    //! paired samples under one sequence counter, without allocation or waiting on the audio
    //! thread, from before a strip's fader or after it as the visualizer asks
    //! ([`crate::VisualizerTap`]). `Session::visualizer_frame` carries those channels and their
    //! sample rate to the frontend for a triggered time-domain oscilloscope, then transforms the
    //! channels independently and averages their power, preserving right-only and
    //! opposite-polarity signals. Undefined correlation is explicit for silent channels.
    //!
    //! Loudness is the one reading that has to hear *every* sample, so it does not come from a
    //! window. The scope also counts what it has published, `Session::measure_visualizer_loudness`
    //! takes exactly the frames since its last call into an [`auris_dsp::LoudnessMeter`], and the
    //! ring is long enough that a missed repaint or two loses nothing. The meter runs on the UI
    //! thread, where its growing integrated history is allowed to allocate. The frontend owns
    //! freeze, display history and saved comparisons; none of these changes the document or
    //! rendered audio.
    //!
    //! # The third thread, and why recording needed one
    //!
    //! Two threads is the whole story for playback and one short of it for recording. cpal has no
    //! duplex stream, so an input device is a *second* callback on a *second* clock — and the
    //! samples it produces have to reach a file, which is blocking I/O that may not happen on
    //! either audio thread.
    //!
    //! ```text
    //!    input callback            record thread              UI thread
    //!   ┌───────────────┐  full   ┌──────────────┐          ┌────────────┐
    //!   │ Capture       │ ──────► │ CaptureReader│ ──────►  │  Session   │
    //!   │ (device)      │ ◄────── │ WavRecorder  │   file   │  Take      │
    //!   └───────────────┘  empty  └──────────────┘          └────────────┘
    //!                                                    drop(Capture) ends it
    //! ```
    //!
    //! Two rules came out of building it, and both are worth knowing before adding anything else
    //! that leaves an audio callback.
    //!
    //! **The pool is the same exchange the graph handover uses, and for the same reason.** Full
    //! buffers out, empty ones back, both bounded. The callback never allocates and never waits;
    //! when the reader falls behind far enough to empty the pool it *drops* the block and counts
    //! it, because a recording with a hole in it is a bad take and a recording that stalled the
    //! device is a stalled machine.
    //!
    //! **The writer runs on a thread of its own, not on the session's.** The session's thread is a
    //! UI's, and a modal dialog that blocks it for a second would cost the take a second of audio.
    //! That in turn is why `Capture` hands out a separate reader: `cpal::Stream` is not `Send` on
    //! every host cpal supports, so the device cannot travel and the pool's far end must.
    //!
    //! **One thread however many tracks are armed.** A take on four tracks is one device's
    //! channels split four ways, not four devices, and the pool has exactly one consumer by
    //! construction — so the block is split by channel where it is drained, and each part goes to
    //! its own file. That is the whole of multitrack recording below the session, and the only
    //! thing it asked of the callback was that a pooled buffer end on a frame boundary: one that
    //! stopped half way through a frame would file every channel one place along for the rest of
    //! the take. A track armed to a channel the device does not have records silence rather than
    //! its neighbour, so a missing input says which one went missing.
    //!
    //! **A count-in is a phase of the transport, not a stretch of the timeline.** The playhead is
    //! held at the position the take will begin from while the click counts, and the arrangement
    //! is silent — `auris_engine::transport::Transport::rolling` is what every source asks, and
    //! the difference between that and `playing` is the whole feature. Nothing else would let
    //! bar one be counted in, there being no timeline in front of it. The take opens *during* the
    //! count, so its file holds however much of the count the input caught: the capture stamps
    //! that alongside the position, and the head is trimmed on the way to a clip.
    //!
    //! # Monitoring, and why the device stopped belonging to the take
    //!
    //! Ending a take used to be `drop`: closing the device dropped the sender, and a disconnected
    //! channel is a signal that cannot arrive before the last block has. It was the neatest part
    //! of the design and it did not survive monitoring, which holds the same device open with no
    //! take running — pressing stop would have taken the monitor down every time.
    //!
    //! So the device belongs to the [`Session`](crate::Session), one of it for both, and a take is
    //! a *phase* within an open device. Two consequences, both load bearing:
    //!
    //! * **The pool's reader is on loan.** There is one, a second take needs it, so the writer
    //!   thread hands it back with the frame count instead of dying with it.
    //! * **Stopping is a flag, and a flag can be read before the block already on its way.** The
    //!   writer waits for two quiet passes rather than closing on the first.
    //!
    //! The monitored signal itself takes a different road out. It cannot use the pool — that has
    //! one consumer by construction, and it is the file writer — so
    //! [`auris_engine::monitor`] is a second channel from the same callback: a ring of stereo
    //! frames the input callback fills and the *render graph* empties, joined to a track so the
    //! input arrives before the effects, the fader and the outputs.
    //!
    //! **A ring per monitored track, all of them made when the device opens.** The set changes
    //! while the input callback is running and that callback may not allocate, so the slots exist
    //! before they are wanted and a switch is an atomic flag on one of them. That is also the
    //! whole of why there is a limit on how many tracks can be monitored at once.
    //!
    //! The two clocks turn up again here and get the opposite answer from the one
    //! [`auris_engine::capture`] gives. A take may not be silently corrected, because a take is
    //! being kept. A monitor may, because it is being *listened to*: when drift closes the gap or
    //! opens it too far the reader jumps to the live edge and counts it. It never jumps backwards,
    //! which is the one refinement worth remembering — replaying a third of a second of somebody's
    //! own voice is a worse noise than the gap that prompted it.
    //!
    //! # Playing a MIDI keyboard
    //!
    //! A hardware keyboard is the typing keyboard with real keys, and shares everything with it
    //! that can be shared: the track it plays ([`audition_track`](crate::Session::audition_track)
    //! of the selection, or the take's own track), the rule that a held note is released where it
    //! went down, and the note take that writes it down. What cannot be shared is the timing. A
    //! frontend services the session every thirty milliseconds or so, and a note that waited for
    //! that would sound late by a different amount each time, so [`auris_engine::midi`] answers
    //! each message on the MIDI backend's own thread — straight into the engine's command queue —
    //! and stamps it with the frame being *heard* at that instant. The session reads the stamped
    //! events on its next [`poll`](crate::Session::poll) and hands them to the take, which is why
    //! a take is placed where the player was rather than on the timer's grid. That thread is not
    //! the audio thread: it may lock, and the one lock it takes is held for one message.
    //!
    //! The sustain pedal is held there too rather than sent on, for every instrument that does
    //! not answer it itself: a take writes a pedalled note as the long note that was heard. One
    //! that does is sent the pedal as controller 64 instead, and its take writes the keys as they
    //! were held and the pedal as a lane. Those are the physical models with dampers
    //! ([`auris_synth::Model::has_dampers`]: the piano, hammered strings, mallets and bells), the
    //! SoundFont sampler, and a hosted plugin the controller can reach — a CLAP plugin whose note
    //! port takes MIDI, a VST3 plugin that maps controller 64 to a parameter. The bend wheel spans
    //! two semitones, the MIDI default.
    //!
    //! A headless session never listens: what it does must not depend on what is plugged into
    //! the machine. [`set_midi_input`](crate::Session::set_midi_input) is the switch, and the
    //! desktop keeps it on for one project: the one holding the audio output, or the one in front
    //! while none does, whose sleeping output the first key played wakes.
    //!
    //! # Playing when there is no MIDI keyboard on the desk
    //!
    //! The computer keyboard can be one, in Logic and GarageBand's layout key for key: `a` is C
    //! up to `;`, the octave on `z` and `x`, the velocity on `c` and `v`, the bend on `1` and `2`,
    //! the modulation wheel across `3` to `8`, and sustain on Tab. The layout is copied rather
    //! than improved on because its whole value is that a hand already knows it.
    //!
    //! All of it is in [`MusicalTyping`](crate::MusicalTyping) rather than in a frontend, because
    //! none of "the letter `d` means E" needs a window — a frontend turns a key event into
    //! [`typing_press`](crate::Session::typing_press) and
    //! [`typing_release`](crate::Session::typing_release) and has done its whole job.
    //!
    //! Three rules are worth carrying away, because each is the sort only found by getting it
    //! wrong:
    //!
    //! * **A held key remembers the track it was pressed on.** Which track a strike goes to is the
    //!   caller's choice and it can change while a key is down. A release that followed the
    //!   selection instead would leave the first track sounding for ever, and there is no gesture
    //!   a user can make to recover from that.
    //! * **A release is answered even when the keyboard is switched off,** because that is exactly
    //!   how a key comes to be down with the mode gone: somebody let go of the switch before the
    //!   note. Anything that ends a performance without a key being lifted — the window losing
    //!   focus, a panic — goes through
    //!   [`release_typed_notes`](crate::Session::release_typed_notes) for the same reason.
    //! * **The keyboard puts back what belongs to the instrument, and keeps what belongs to it.**
    //!   The octave and the velocity are read at the moment a note is struck and sent nowhere, so
    //!   they stay where the hands left them. The bend and the wheel are channel state the
    //!   instrument goes on holding — [`pitch_bend`](crate::Session::pitch_bend) and
    //!   [`controller`](crate::Session::controller) are the live commands for them — so putting
    //!   the keyboard away returns both to zero on every track it moved them on. Otherwise a
    //!   track is left bent, nothing on screen says so, and the timeline plays back wrong.
    //!
    //! The part that *is* a frontend's problem is that the letters are already bound to commands,
    //! and this cannot be solved by intercepting them: gpui resolves a keystroke to an action
    //! before any key listener runs, so a bound key never reaches one. The binding has to fail to
    //! match instead. `auris_gpui::actions::reachable_from` asks
    //! [`shadows_musical_typing`](crate::shadows_musical_typing) about each keystroke as it binds
    //! it, and puts the ones the keyboard plays outside a context the window adds while the mode
    //! is on. Asked about the keystroke rather than the command, so a rebound key is handled
    //! without anything having to know it moved.
    //!
    //! The desktop frontend also *draws* the keyboard, as a floating panel that is on screen for
    //! as long as the mode is. Everything on it is read back out of
    //! [`MusicalTyping`](crate::MusicalTyping) on each frame —
    //! [`sounding`](crate::MusicalTyping::sounding) lights the keys that are down,
    //! [`root`](crate::MusicalTyping::root) says which note each key is on, and
    //! [`wheel_step`](crate::MusicalTyping::wheel_step) which of `3` to `8` is in force. Those
    //! three exist for that panel and are the reason it needs no state: a drawn keyboard with
    //! its own copy of any of them would be a second thing to keep in step, and the day the two
    //! disagreed it would light one key while another sounded.
    //!
    //! A panel inside the window rather than a window of its own, and here the reason is this
    //! module's rather than a layout preference: a second operating-system window takes the
    //! platform's key events with it, so a picture of the keyboard in one would stop the keyboard
    //! working the moment somebody clicked on the picture.
    //!
    //! # Track colours
    //!
    //! Track colours are stable document palette slots, defaulted by track kind. Clips inherit
    //! their track's slot. The desktop theme resolves these slots to editable colours and shares
    //! them with the library: instruments, percussion, voices and effects (buses).
    //! Applying a theme changes presentation without editing the document. Older arbitrary RGB
    //! tints remain readable, and composition uses the same kind defaults as manual creation.
    //!
    //! # Where the audio actually goes
    //!
    //! [`auris_engine::render_block`] is the single implementation of "produce N frames".
    //! Realtime playback calls it from the device callback; [`auris_engine::render_project`] calls
    //! it in a loop as fast as the CPU allows. Both execute the same track DSP, event scheduling,
    //! automation and delay compensation. Offline rendering groups tracks into dependency
    //! generations, including outputs and sidechain keys, and uses Rayon for wide
    //! generations. Workers only modify their own track; the caller then commits outputs in
    //! stable order before the next generation starts. Reordering independent contributions
    //! can introduce floating-point roundoff relative to playback, while output length and
    //! sample timing remain unchanged. A caller-placed plugin joins the workers only when
    //! its format allows `process` to move between threads
    //! ([`Instrument::bound_to_one_thread`](auris_core::plugin::Instrument::bound_to_one_thread)):
    //! CLAP and VST3 both do. Realtime rendering
    //! retains the serial routing order and never dispatches to or waits for Rayon.
    //!
    //! # How it gets there: outputs and buses
    //!
    //! [`Session::mixer_graph`](crate::Session::mixer_graph) projects the document into one
    //! node per strip — every track, every bus, and the master exactly once. An effect is not a
    //! node: it belongs to a strip's ordered insert chain, processed before the fader, so there is
    //! no effect to wire on its own and no second master for the master's limiter. Edges are
    //! outputs (each with its level and tap), sidechain keys (strip to strip, naming the keyed
    //! effect) and a layer's borrowed notes. The graph editor connects strips through a
    //! [`MixerPort`](crate::mixer_graph::MixerPort) — a strip's summing input or one effect's key —
    //! with [`Session::connect_mixer`](crate::Session::connect_mixer), which revalidates the
    //! complete routing before delegating to an ordinary undoable command. Parallel processing
    //! uses a bus. Layout belongs to the frontend and
    //! never changes signal order. The graph and console read the same saved document, so an
    //! undo, project load or model tool edit updates both views without a second routing store.
    //! [`GraphAction`](crate::mixer_graph::commands::GraphAction) is the shared saved-file and
    //! live-agent graph contract. Stable `track:N` and `track:master` node identities, and the
    //! `effect:N` identities of the inserts each node lists, survive renaming and reordering.
    //! An effect identity addresses an insert's own operations and never a connection end. Reads page nodes in processing order and include their
    //! outgoing edges. All agent transports expose `mixer_graph` with the same tagged operation
    //! schema. The live permission policy classifies graph reads separately
    //! from edits and connection/effect removal. Persistence stays with the caller: live edits
    //! are undoable and unsaved, while MCP keeps a version of actual changes once.
    //!
    //! A track's audio does not necessarily go to the master. It carries any number of
    //! [`Output`](auris_core::Output)s, each landing on the master or a **bus** at a level of its
    //! own and taken after the fader or before it ([`Tap`](auris_core::Tap)). There is no separate
    //! send: what a desk calls one is an output beside the track's others, so one edge type carries
    //! every copy, one latency rule delays them and one meter route reads them. An output is named
    //! by its destination and tap — a track holds at most one per pair, because two copies of the
    //! same signal into the same place are one copy at the sum of their levels — and that name is
    //! also what its automation lane is addressed by. No outputs means disconnected; sidechain
    //! keys can still carry its signal. Graph connections add a unity post-fader output without
    //! replacing others, and disconnection removes exactly one edge. The console's output menu
    //! toggles destinations. Documents older than format 36 kept sends in a list of their own;
    //! `auris_io` folds them into outputs as it opens them. Older than 37, comments could be
    //! pinned to an effect; they are moved onto its strip.
    //!
    //! The graph owns selection and pointer geometry, while the session owns deletion and undo.
    //! Editable edges have stable identities independent of graph order and insert positions.
    //! The desktop distinguishes post-fader outputs, pre-fader outputs and sidechains with themed
    //! colors, solid/dashed/dotted strokes, and labels. Duplicate source/target pairs are placed in
    //! deterministic parallel Bezier lanes ordered by role and tap. Their endpoints stay attached
    //! to the ports. Painting, label anchors and nearest-wire hit testing share a flattened
    //! window-space route, including pan, zoom and text-scale lane clearance. Labels select their
    //! exact edge ID directly. These are frontend geometry and presentation; session identities
    //! and the audible graph remain authoritative.
    //! Ctrl+wheel zooms about the pointer between 50% and 200%; the desktop toolbar also steps
    //! the zoom and restores 100% about the canvas centre. Nodes scope rem-based typography and
    //! spacing to their viewport, with matching control and port dimensions. Cached node bounds
    //! follow the zoom immediately and are refined during prepaint before edges are painted.
    //! Node positions, zoom and canvas-local pan are stored in `Project::mixer_graph_view`,
    //! keyed by the same stable node identities as the model tools. Old files default to the
    //! automatic layout at 100%. Camera navigation marks the project unsaved without an undo
    //! step. Shift-dragging the background selects intersecting nodes; dragging any selected
    //! node moves the complete selection, whose members use the selection border. A node drag
    //! records one `Edit::MoveMixerNodes` transaction for all moved nodes and pointer updates;
    //! automatic arrangement records one `Edit::ArrangeMixerNodes`. No-op gestures
    //! preserve history. Missing automatic coordinates seed snapshots before the first edit;
    //! subsequent camera synchronization never overwrites authored historical positions.
    //! Layout undo/redo and rollback restore coordinates without rebuilding audio, while camera
    //! navigation stays current. The desktop applies restored positions even when routing is
    //! unchanged. Opening another document discards the old canvas and restores
    //! that project's view, including fit scales below 50%; new nodes use the automatic layout.
    //! **Fit graph** frames all visible nodes, flattened wire paths and measured labels with
    //! screen-space padding. It extends the minimum zoom below 50% when needed, while leaving
    //! node positions and the session's routing untouched.
    //! Up to two later layout passes refine the fit after newly visible cards are measured;
    //! a viewport change cancels queued refinements.
    //! Delete, Backspace and the edge context menu use `Session::disconnect_mixer_edges` to
    //! preflight the complete selection, then remove it in one undo transaction. Insert-chain
    //! edges describe order and are not selectable. Every output branch has its own compensation
    //! delay and prepared scratch buffer, so copying to buses of different latencies does not
    //! alter the shared source buffer or allocate on the audio callback.
    //!
    //! Each render graph also prepares its own [`SignalMeters`](auris_engine::SignalMeters),
    //! keyed by stable route identities with slot indices resolved before audio takes ownership.
    //! The session retains an atomic reader through graph rebuilds, replacing the bank so stale
    //! edges never inherit readings. `Session::watch_mixer_signals` enables measurement only
    //! while the graph is visible; `Session::mixer_edge_peak` reads an exact connection without
    //! consuming its peak. Inserts measure their input, enabled keyed effects their actual key,
    //! outputs their compensated branch, and sends their compensated, smoothed-gain contribution
    //! before summing. Realtime reports neither allocate nor lock, and offline renders do not
    //! publish. Peaks attack immediately and fall with the ordinary meters, even for skipped
    //! muted strips. Panic and output previews clear the bank. The desktop maps these readings
    //! logarithmically to a role-colored glow and slightly thicker core at its usual meter rate;
    //! selection outlines and pointer geometry remain independent of the signal level.
    //! Active wires also carry short, fading highlights from source to target. The desktop
    //! samples a monotonic clock at the same meter cadence, retaining its origin through edits,
    //! theme changes and panning. Highlights advance by arc length along the shared flattened
    //! route, including bends and parallel lanes, and scale with the viewport. Timing is entirely
    //! in the frontend; animation never schedules work on the audio thread. The graph's
    //! **Animate signals** control stores the motion preference in appearance settings; disabling
    //! it retains level glow, fixed arrows and every selection/edit interaction.
    //! Hovering a wire or its label shows the named endpoints and the same measured peak in
    //! dBFS, including insert links. The card reads current document names and levels at the
    //! normal UI cadence; silence is negative infinity and levels above full scale stay visible.
    //! Label bounds own their exact route, while bare strokes use nearest-path hit testing.
    //!
    //! A bus is a [`TrackKind`](auris_core::TrackKind), not a thing of its own. That is what gives
    //! it a fader, a pan, a mute, an effect chain, a colour and an automation lane without any of
    //! them being written a second time, and it is why every command that addresses a strip by
    //! [`TrackId`](auris_core::TrackId) addresses a bus too. What it has instead of clips is
    //! whatever is routed into it.
    //!
    //! Two consequences are worth knowing before reading the code.
    //!
    //! **The order tracks are mixed in is not the order they are stored in.** A bus cannot go
    //! through its own strip until everything feeding it has arrived, so the renderer walks
    //! [`Project::routing_order`](auris_core::Project::routing_order) rather than the track list.
    //!
    //! **Solo travels both ways along the routing.** Soloing a drum track has to leave the drum
    //! bus open, or its audio has nowhere to go; soloing the drum *bus* has to leave the drum
    //! tracks open, or a thing with no material of its own plays silence. A track is audible
    //! exactly when it lies on a path through something soloed —
    //! [`Project::solo_resolution`](auris_core::Project::solo_resolution) is that rule.
    //!
    //! A loop has no order it can be rendered in, so the session refuses to close one and
    //! [`Project::repair_routing`](auris_core::Project::repair_routing) breaks any that arrives in
    //! a file. What routing does to plugin delay compensation is in [`super::realtime`].
    //!
    //! # A key is an edge too, and it faces the other way
    //!
    //! An effect slot may name a track to be **keyed** from: a compressor on the bass listening to
    //! the kick drum, or a hosted plugin with a sidechain port. That is
    //! [`EffectSlot::sidechain`](auris_core::project::EffectSlot::sidechain), and three things
    //! follow from where it is written down.
    //!
    //! **It is recorded on the listener, not the source.** The effect is the end that wants one; a
    //! track has no idea how many chains are keyed from it. So it is the one edge in the routing
    //! stored facing backwards, and
    //! [`Project::routing_order`](auris_core::Project::routing_order) turns it round rather than
    //! every walk doing so again. The question "would this loop?" therefore has two names —
    //! [`routing_would_cycle`](auris_core::Project::routing_would_cycle) for an output or a send,
    //! and [`sidechain_would_cycle`](auris_core::Project::sidechain_would_cycle) for a key, whose
    //! whole content is the swap.
    //!
    //! **The key is what the source puts into the mix.** The engine taps it after that track's
    //! chain, fader, pan and mute — so turning a kick down ducks less, and muting it stops the
    //! duck. A solo elsewhere silences a key for the same reason, which is consistent: under that
    //! solo the source is contributing nothing either.
    //!
    //! **Nothing pays for it unless it is used.** A tap is made per track some chain actually
    //! listens to, and only where the effect in the slot answers
    //! [`Effect::wants_sidechain`](auris_core::plugin::Effect::wants_sidechain) — so a project
    //! with no key in it carries no extra buffer and copies nothing.
    //!
    //! # Notes are an edge too: layers
    //!
    //! A **layer** is an instrument track that plays another track's clips instead of its own —
    //! [`NoteSource`](auris_core::NoteSource) on the track, made by
    //! [`Session::add_layer_track`](crate::Session::add_layer_track). It is the cheapest way to put
    //! one part through several instruments: each layer is a whole track, so its own fader,
    //! chain, outputs, sends and automation are the ones every track already has, and a filter
    //! shared by the source and its layers is a bus they all feed. Nothing about routing changed.
    //!
    //! **The source is always a track with notes of its own.** A layer is never followed and a drum
    //! track never is either, so there is no chain to walk and no cycle to refuse; a file that says
    //! otherwise opens with that one layer silent.
    //!
    //! **The shape applies to what the source sounds.** A [`LayerShape`](auris_core::LayerShape)
    //! — key range, top or bottom voice, transpose, velocity, length, offset — runs after the
    //! source clip's own performance stack, and
    //! [`Project::played_clips`](auris_core::Project::played_clips) is the one answer the renderer
    //! and the MIDI writer share.
    //!
    //! **A layer holds no clips.** [`TrackKind::holds_notes`](auris_core::TrackKind::holds_notes)
    //! is `false` for one, which is what keeps every command that writes, pastes or moves notes off
    //! it. Removing the source detaches its layers in the same step:
    //! [`Session::detach_layer`](crate::Session::detach_layer) preserves the sound in ordinary
    //! clips. An identity shape retains the source's editable loops, performance stack and recipe.
    //! A shaped layer freezes every performed pass before applying its shape, then removes the
    //! baked stack and recipe. Its curves keep their original reset boundaries; when those differ
    //! from the frozen note clip's boundaries, separate control clips preserve their timing.
}

pub mod realtime {
    //! What may and may not happen on the audio callback thread.
    //!
    //! # The contract
    //!
    //! [`Instrument::process`](auris_core::plugin::Instrument::process) and
    //! [`Effect::process`](auris_core::plugin::Effect::process) run on the audio callback thread.
    //! In those functions there is **no allocation, no locking, no blocking and no I/O**. A missed
    //! deadline is not a slow frame that nobody notices; it is an audible click in every listener's
    //! monitors.
    //!
    //! Anything expensive goes in
    //! [`prepare`](auris_core::plugin::Instrument::prepare), which the engine calls from a normal
    //! thread and hands a [`PrepareContext`](auris_core::plugin::PrepareContext) carrying the
    //! sample rate, the largest block that will ever arrive, and the channel count. Size every
    //! buffer for that block; `process` may then index into them freely.
    //!
    //! Indexing counts too. Every slice index reachable from `process` is derived from a
    //! `min`-clamped length, because a panic on the audio thread takes the stream down.
    //!
    //! # How the two sides talk
    //!
    //! | Direction | Mechanism | Cost |
    //! | --- | --- | --- |
    //! | UI → audio, structural | a whole new [`auris_engine::RenderGraph`] down a bounded queue | one allocation-free swap |
    //! | UI → audio, small | [`auris_engine::EngineCommand`] | a few words |
    //! | audio → UI, graphs | the retired graph, returned to be dropped | a refcount |
    //! | audio → UI, levels | [`auris_engine::MeterBank`], lock-free | a relaxed atomic per track |
    //! | audio → UI, playhead | one relaxed atomic | free |
    //!
    //! The graph handover is the important one. Freeing a graph means dropping plugin instances
    //! and sample buffers, which allocates; doing that inside the callback would risk an xrun. So
    //! the audio thread pushes the old graph back and the UI thread drops it, on its next call to
    //! [`EngineHandle::collect_garbage`](auris_engine::EngineHandle::collect_garbage).
    //!
    //! # Ramps, and why they are counted in frames
    //!
    //! A value that jumps between blocks is a step in the waveform, and a step is a click. Faders,
    //! pan and mute all slide instead. The slides are counted in *frames*, never in blocks, so
    //! splitting a callback in two and rendering the halves separately lands on exactly the same
    //! samples — a property the engine's tests assert on directly. Deriving each sample's gain
    //! from its position rather than accumulating it matters for the same reason: an accumulating
    //! ramp drifts by a rounding error per frame, and the drift depends on where the block
    //! boundaries happened to fall.
    //!
    //! # Latency and tails
    //!
    //! An effect that looks ahead reports it through
    //! [`Effect::latency_frames`](auris_core::plugin::Effect::latency_frames), and the engine
    //! equalises it over the whole routing. The rule is one sentence: **a signal's whole journey
    //! to the output must take the same time however it goes.** A track's chain is only part of
    //! that journey — the bus it feeds has a chain too, and so does the master — so what is
    //! equalised is the *path*, not the chain. A bus carrying a look-ahead limiter therefore holds
    //! back the tracks that do *not* pass through it, and an export renders the resulting lead-in
    //! and drops it so the file still starts on the timeline.
    //!
    //! Each outgoing *edge* gets a delay of its own on top, because one track can take two paths
    //! at once: feeding the master dry while sending to that same limiting bus. With a single
    //! delay for the whole track the dry and the wet land the lookahead apart and comb-filter each
    //! other, which no fader can undo. Every copy is taken from an undelayed tap and held back by
    //! its own amount; in a graph where nothing looks ahead all of them are zero and cost nothing.
    //!
    //! [`Effect::tail_frames`](auris_core::plugin::Effect::tail_frames) says how long the effect
    //! keeps sounding after its input stops. Tails **add up** along a path rather than overlap,
    //! because a delay feeding a reverb keeps feeding it for the whole of its own decay — and for
    //! the same reason a track's tail, its bus's and the master's add end to end. The offline
    //! renderer uses the longest such path to decide how far past the last clip to keep going.
    //! Before processing, it asks
    //! [`Effect::tail_frames_with_context`](auris_core::plugin::Effect::tail_frames_with_context)
    //! with the planned tempo bounds. A synced delay can therefore size its echo at the song's
    //! tempo without advancing audio or plugin state. The bounds include tempo changes during
    //! whole-project ring-out; ranged exports stop their transport, and cycle warm-up uses only
    //! the cycle's tempos. Effects without a tempo-dependent tail retain their ordinary report.
    //!
    //! Both figures come from plugins, so the arithmetic that combines them saturates rather than
    //! wrapping: a plugin reporting an absurd tail should pad an export, not overflow it.
    //!
    //! # A repeat is flattened, not remembered
    //!
    //! A clip may be looped: [`loop_end`](auris_core::MidiClip::loop_end) says how far past its own
    //! end the content keeps being laid down. The audio thread never learns that. Building the
    //! graph walks [`loop_passes`](auris_core::loop_passes) and writes each pass out as though a
    //! person had duplicated the clip by hand — a MIDI clip becomes note events at every repeat, an
    //! audio clip becomes one window onto its buffer per repeat — and the renderer plays a flat
    //! list it cannot tell from an unlooped song.
    //!
    //! That is not an optimisation, it is the only shape the rule above permits. A source that knew
    //! it repeated would have to answer "which pass is frame *n* in" inside the callback, on every
    //! block, for every track; the same question asked once at build time costs a `Vec` push per
    //! repeat and is asked on a thread that may allocate.
    //!
    //! It also settles what a loop *is*. `loop_passes` yields **one pass for a clip that does not
    //! repeat**, so there is no looped code path and unlooped code path to keep in step — the
    //! renderer, the MIDI exporter and the arrangement painter all walk passes and the ordinary
    //! case falls out of the general one. And a loop is a *length* rather than a count, which is
    //! what lets its edge be dragged continuously and its last pass be cut half way through.
    //!
    //! Every door says the same length. The name bar's loop edge, the L key, the inspector's
    //! switch and a model's `edit_clip` `loop` all end in
    //! [`Session::set_clip_loop`](crate::Session::set_clip_loop), and the three that are not
    //! dragging start a fresh loop where [`default_loop_end`](auris_core::default_loop_end) says —
    //! up to the next clip on the lane. A model reads the loop back as `loop_end_tick` from
    //! `inspect_project` and `repeats_through_bar` from `read_notes`, because a model that cannot
    //! see a loop writes its second pass out by hand on top of it.
    //!
    //! # A stretch is prepared, not performed
    //!
    //! An audio clip may [`follow the tempo`](auris_core::AudioClip::follows_tempo): it is
    //! stretched so that it goes on covering the same bars when the piece is played at another
    //! speed. Time stretching is expensive — a search of tens of operations per output sample —
    //! and it allocates the whole result, so it is subject to the rule above and cannot happen
    //! anywhere near the callback.
    //!
    //! So it happens twice removed from it. The session runs `auris_dsp::stretch` while it is
    //! building a graph, puts the result in the render bank beside the source it came from, and
    //! the graph *looks it up*: `AudioSourceBank::stretched`, keyed by the source and by
    //! [`stretch_key`](auris_core::project::stretch_key). The audio thread sees nothing but
    //! another buffer, exactly as it does for a source resampled to the device's rate — which is
    //! the same arrangement, for the same reason, and was here first.
    //!
    //! Three things follow from the key being a *number the clip works out*:
    //!
    //! * It is **rounded to a thousandth**. The side that fills the cache and the side that reads
    //!   it both call [`AudioClip::stretch_in`](auris_core::AudioClip::stretch_in), and two
    //!   readings of one stretch have to be the same `f64` bit for bit or the lookup misses.
    //! * A copy nobody asks for any more is **dropped on the next rebuild**. Dragging a tempo from
    //!   90 to 140 asks for a copy at every value it passes through.
    //! * A lookup that misses **plays the clip as recorded** and says so in the log. A clip out of
    //!   time is wrong in a way somebody can hear and put right; silence is not.
    //!
    //! One clip is one stretch, taken from the tempo where the clip *starts*. A tempo change
    //! underneath a long clip therefore does not bend it — the audio carries on at the speed it
    //! began at. Following a curve would mean re-stretching continuously, which is a feature to
    //! build when somebody asks for it rather than a thing to half-do now.
    //!
    //! Which leaves one question that only shows up at an edit: what happens to that "where the
    //! clip starts" when a clip is cut in two the far side of a tempo change. The half that moves
    //! would read the tempo at its new start, come back at another speed, and put a seam through
    //! the middle of one take — an edit about *where the boundary is* changing what is heard. So a
    //! clip can be anchored: [`AudioClip::tempo_anchor`](auris_core::AudioClip::tempo_anchor) is
    //! the tick whose tempo it obeys, written by a split and by a front trim, and everything reads
    //! it through [`anchored_at`](auris_core::AudioClip::anchored_at) rather than looking at
    //! `start`. A **move** clears it again, and that is the line the field draws: dividing a clip
    //! keeps the sound and changes the boundary, moving one asks for it somewhere else, and
    //! somewhere else is allowed to be a different tempo.
    //!
    //! # How the rule is enforced
    //!
    //! `auris-engine`'s test suite installs a counting global allocator and asserts that a run of
    //! `render_block` calls allocates exactly zero times, including under the worst event load the
    //! scheduler can produce — every pitch held at once, a seek on every block so the note chase
    //! runs every time, and a full audition queue on top. The rule is a test failure, not a
    //! comment.
}

pub mod plugins {
    //! Writing an instrument or an effect.
    //!
    //! A sound source is a trait implementation and nothing else. Instruments and effects describe
    //! their own parameters, register themselves by id, and the engine and the UI pick them up
    //! without knowing anything further about them.
    //!
    //! # The two traits
    //!
    //! [`Instrument`](auris_core::plugin::Instrument) turns note events into audio;
    //! [`Effect`](auris_core::plugin::Effect) transforms audio in place. Both require
    //! [`Parameterized`](auris_core::plugin::Parameterized), which is what makes a plugin
    //! inspectable: it declares [`ParamDescriptor`](auris_core::param::ParamDescriptor)s and reads
    //! and writes them by [`ParamId`](auris_core::param::ParamId).
    //!
    //! **The parameters you declare become the editor.** The UI is generated from the descriptors
    //! — the right widget, range, unit and scaling — rather than hand-written per plugin, so a new
    //! parameter is one line rather than one line and a control.
    //!
    //! [`Model::ElectricGuitar`](auris_synth::Model::ElectricGuitar) supplies a sample-free
    //! pickup DI, sharing the plucked-string primitive with the acoustic guitar. Its
    //! independent observation and electrical response stay in the instrument. The dry mono
    //! Rock rhythm DI and Palm muted DI patches use a bridge humbucker, Rock lead DI a neck
    //! humbucker. Set `coil_spacing` to zero for a single coil. The spacing in millimetres
    //! and pickup position affect new notes. The `palm_mute` floor also damps sounding
    //! strings, and CC75 can add pressure. Lower `palm_velocity` to let harder accents
    //! bypass the floor. The first pick decides for a 30 ms strum. `string_spread`
    //! adds a fixed tuning offset per string in cents. Palm muted DI matches the open
    //! rhythm patch's attack level so its shorter sustain survives distortion. The separate
    //! [`GuitarAmp`](auris_dsp::GuitarAmp) effect owns oversampled saturation, tone controls
    //! and analytic speaker coloration. Registry discovery makes both available in every
    //! frontend; saved state and automation use the ordinary plugin parameter contract.
    //! The reeds and the whistles are two more [`Model`](auris_synth::Model)s of the same
    //! type, and General MIDI hints 71, 74 and 78 reach them without a SoundFont, as 15
    //! reaches the hammered dulcimer. Their parameters, composition choices and saved
    //! projects use the same registry/session path as every other built-in instrument.
    //!
    //! # Observing mechanical motion
    //!
    //! [`Instrument::motion_monitor`](auris_core::Instrument::motion_monitor) optionally exposes
    //! fixed-size, coherent mechanical frames. The instrument remains the sole DSP-state owner;
    //! a reader cannot advance it, lock it or modify its waves. The graph exposes reader handles
    //! while being built, and the session rebinds them by track on every rebuild, disabling
    //! retired readers first. Frontends use
    //! [`Session::watch_instrument_motion`](crate::Session::watch_instrument_motion) and
    //! [`Session::instrument_motion`](crate::Session::instrument_motion) through the session
    //! boundary. Physical instruments publish
    //! at most about 30 frames per second only while watched, reconstructing a spatial projection
    //! from live delay histories or low modal coordinates. No output waveform is substituted for
    //! the model state, and observer activation leaves rendered PCM unchanged.
    //! Readers make three bounded attempts and skip an overlapping publication. Writers never
    //! wait for readers. Freeze and window dismissal disable sampling without stopping playback.
    //! The built-in [`DrumKit`](auris_synth::DrumKit) uses reduced circular-membrane and
    //! free-edge plate modes. Strike position and hardness redistribute excitation, while
    //! a lossy cavity follows the moving head without an independent oscillator. Modal
    //! damping and decay control loss. Snappy wires and metal collisions use a diffuse
    //! noise-energy approximation. Each observed body carries its own geometry, so a drum kit
    //! can display a membrane and a cymbal together on 8×8 spatial grids. Their projections
    //! use the same prepared bases as strike and pickup weights. Drum preview is a repeatable
    //! one-shot gesture, with pad selection instead of octave transposition.
    //!
    //! Every physical model publishes a body. The reeds and whistles publish their bores as
    //! acoustic pressure from the mouthpiece to the open end
    //! ([`MotionGeometry::Bore`](auris_core::motion::MotionGeometry::Bore)), read out of the
    //! very delay line the reed or jet drives; the choir publishes its first singer's tract,
    //! glottis to lips, with the eight tube cross-sections in place of modes
    //! ([`MotionGeometry::Tract`](auris_core::motion::MotionGeometry::Tract)); the dulcimer
    //! publishes each course as the sum of its modes' shapes.
    //!
    //! A physical model also publishes what a lane cannot show. Each voice carries its first
    //! twenty-four partials — the phasors themselves for a string, a bar or a bell, and the
    //! harmonics of one period of the wave for a bowed or blown one — and a trace of what
    //! excites it: a hammer's or a mallet's force through the blow, a string's speed under
    //! the bow, a reed's opening and a jet's swing through one period, each read back out of
    //! the state the note is already keeping. The frame carries the lowest modes of the
    //! soundboard or box the bodies drive. The desktop draws that body as a surface and the
    //! partials' decay as another, on the GPU where there is one.
    //!
    //! The two oscillator synthesisers, [`Fm2`](auris_synth::Fm2) and
    //! [`Chiptune`](auris_synth::Chiptune), have no body and publish through the same channel
    //! anyway, as [`MotionGeometry::Oscillator`](auris_core::motion::MotionGeometry::Oscillator):
    //! one cycle of each sounding voice's waveform at its envelope's level, that cycle's first
    //! eight harmonics, and for the operator pair the modulation index the voice has decayed to.
    //! A frontend therefore draws and plays every built-in pitched instrument with one view,
    //! whose second picture — the operators and their sidebands, or the chip voice's cycle — it
    //! computes from the parameters, because that has to be there before a note is played.
    //!
    //! A body can also be touched.
    //! [`Session::touch_instrument`](crate::Session::touch_instrument) sends
    //! [`TOUCH_CONTROLLER`](auris_core::motion::TOUCH_CONTROLLER) ahead of a note, and the
    //! instrument excites that one note where the frontend says it was touched — along a string,
    //! from the centre of a head — instead of where its position control says. The touch is
    //! consumed by the note, not held as channel state: a pointer poking at a string never moves
    //! where the song's own notes are played, and nothing reaches the document.
    //!
    //! # Watching an effect work
    //!
    //! An effect publishes what it is doing the way a physical instrument publishes its motion:
    //! [`Effect::resonance_monitor`](auris_core::Effect::resonance_monitor) is the effect-side
    //! twin of the motion monitor above, read by slot through
    //! [`Session::effect_resonance`](crate::Session::effect_resonance). What it carries is one
    //! fixed-size [`ResonanceFrame`](auris_core::resonance::ResonanceFrame) — two free curves, a
    //! response, strings, modes and eight readings — and a
    //! [`ResonanceKind`](auris_core::resonance::ResonanceKind) saying which picture they are for,
    //! so that another effect costs a kind at most and never a field.
    //!
    //! Every built-in effect does this but the equalizer, whose picture is its curve over the
    //! analyser's spectrum. The plain ones in `auris-dsp` share a writer, `Telemetry`, and that
    //! is where the rules are kept. Nobody looking costs one relaxed load a block, and a window
    //! asks only the effect it is showing
    //! ([`Session::watch_effect_resonance`](crate::Session::watch_effect_resonance)). Somebody
    //! looking costs about thirty frames a second however short the blocks are, and never an
    //! allocation or a changed sample: `auris-dsp` renders each effect watched and unwatched and
    //! compares the two bit for bit.
    //!
    //! A frame says what an effect *was* doing. The last one published stands until there is
    //! another, and an effect nobody runs — bypassed, or on a muted track — publishes no other,
    //! so it is news only while
    //! [`Session::effect_resonance_count`](crate::Session::effect_resonance_count) keeps moving.
    //! Where there is no frame at all there are still the parameters, and so the curves a frame
    //! carries are also plain functions of them: `compressor_curve_db`, `filter_response_db`,
    //! `echo_taps` and their like, in the [`prelude`](crate::prelude) beside the equalizer's
    //! `eq_response_db` and for its reason — a frontend that worked a curve out for itself would
    //! be a second implementation of the effect.
    //!
    //! # Resonating effects
    //!
    //! Three effects are made of the physical instruments' own parts, which is why
    //! [`SynthPack`](auris_synth::SynthPack) registers them beside the instruments rather than
    //! `auris-dsp` beside the other effects. [`BodyResonance`](auris_synth::BodyResonance) puts
    //! a track through an instrument's body — the mode banks the guitar, the bowed strings, the
    //! piano and the dulcimer sound through, plus a speaker cabinet —
    //! [`GuitarCabinet`](auris_synth::GuitarCabinet) through a guitar's loudspeaker, with the
    //! cone, its suspension and the microphone in front of it as well as the box, and
    //! [`SympatheticStrings`](auris_synth::SympatheticStrings) hangs a bank of unplayed strings
    //! beside it.
    //!
    //! The strings tune themselves to the song. An effect that answers
    //! [`Effect::follows_harmony`](auris_core::Effect::follows_harmony) is handed the document's
    //! key and chords as a [`HarmonyTimeline`](auris_core::resonance::HarmonyTimeline) laid out in
    //! frames when the graph is built, and looks the playhead up in it once per control tick on
    //! the audio thread. Harmony edits still leave the engine alone; it is
    //! [`Session::poll`](crate::Session::poll), and the start of playback, that notice a graph
    //! tuned to a harmony the document no longer has and rebuild it. A project with no such
    //! effect pays nothing for this.
    //!
    //! Five more model studio hardware the same way, as the thing that moves rather than the
    //! curve it is usually reduced to:
    //! [`PlateReverb`](auris_synth::PlateReverb) (a steel sheet whose bending waves carry the
    //! top of an attack first), [`SpringReverb`](auris_synth::SpringReverb) (coiled springs that
    //! carry it last, as a rising chirp), [`TapeEcho`](auris_synth::TapeEcho) (a tape loop with
    //! wow, flutter, head bump and a Jiles–Atherton oxide), [`TubeStage`](auris_synth::TubeStage)
    //! (a Koren triode on a load line, with its coupling and cathode capacitors and an output
    //! transformer, oversampled four times) and [`RotarySpeaker`](auris_synth::RotarySpeaker)
    //! (a horn and a drum turning with their own inertia, heard through Doppler and their beams).
    //! Theirs are the frames whose curves are a hysteresis loop or a load line. Where a picture is
    //! slowed down to be seen — the plate's sheet is a coarse thin-plate grid stepped at the
    //! control rate — the effect's documentation says so.
    //!
    //! # A key is which note; a pitch is where it sounds
    //!
    //! A note-on carries both, because the document's [`Tuning`](auris_core::Tuning) separates
    //! them. The key is what the document stores and what a note-off names; the pitch is a float
    //! on the MIDI scale, 69.0 being A440, and in 31-tone equal temperament key 61 sounds at
    //! 60.39. An instrument **releases by key and sounds by pitch**, and a sampler choosing among
    //! recordings chooses by the pitch rounded — the key of a retuned note may be a long way from
    //! the recording that suits it.
    //!
    //! Everything about a sound follows the pitch, its random seeds included, so a note sounds
    //! the same whichever key a tuning has playing it; `auris_synth`'s pack tests hold every
    //! pitched built-in to that sample for sample. What stays with the key is what names a note
    //! or a sound: the voice a release finds, a kit's pad, an unpitched sampler's map, and the
    //! damper a piano key lifts — which is the damper of the string nearest the pitch, so the
    //! key's release lets that same one fall.
    //!
    //! A hosted plugin is sent the key nearest the pitch, so one that understands nothing more
    //! still plays the nearest semitone, with the rest as a tuning of that note alone: a CLAP note
    //! expression aimed at the note's own id, or the VST3 note-on's tuning field. That makes the
    //! translation stateful — the note-off must name the key and id the note went out with, and a
    //! CLAP bend, sent to every note at once, would erase each note's own offset unless the offsets
    //! go again on top of it — which is `auris_clap`'s `NoteMap`. A CLAP plugin that speaks only
    //! MIDI 1.0 cannot be told about anything between two keys;
    //! [`Session::tracks_playing_untuned`](crate::Session::tracks_playing_untuned) names the tracks
    //! that are losing it, for as long as they are.
    //!
    //! The retuning happens in one place: the render graph adds the tuning's offset for the key to
    //! every note-on just before the block reaches the instrument
    //! ([`NoteEvent::retuned`](auris_core::plugin::NoteEvent::retuned)). The song, the chase after
    //! a seek, a note clicked in the piano roll and a MIDI keyboard all pass through it, so none of
    //! them has to know a tuning exists, and an instrument outside the graph — an analysis probe, a
    //! test — sounds the standard tuning by building its notes with
    //! [`NoteEvent::note_on`](auris_core::plugin::NoteEvent::note_on). A drum track is never
    //! retuned: its keys name sounds, not pitches.
    //!
    //! # A note-off names a key, not a note
    //!
    //! [`NoteEvent::NoteOff`](auris_core::plugin::NoteEvent) carries a key and a frame, and that
    //! is all it can carry — nothing in MIDI, in CLAP or here gives a release the identity of the
    //! strike it answers. So an instrument that finds *two* notes of that key still sounding has
    //! to choose which of them it ends, and there is one right answer:
    //!
    //! **Release the one that started first.** Then the next off ends the next one, each note
    //! sounds for the span it was written, and a held pedal note is not cut short by a line
    //! crossing it. Releasing the newest instead plays the older note over the newer one's span
    //! and leaves the newer one a click, which is a note the piece silently loses.
    //!
    //! [`VoiceAllocator::note_off`](auris_synth::VoiceAllocator::note_off) is the built-in voices'
    //! implementation of it and is worth using rather than repeating; the sampler keeps its own
    //! because its channels are a font's and not a voice pool's, and it answers the same way.
    //!
    //! The rule is here rather than in either of them because it is a fact about the *workspace*:
    //! a project that played differently depending on whether a part landed on a font or on an
    //! oscillator would be one nobody could mix. `auris-compose` takes it further and writes no
    //! overlap at all — see `parts::untangle` — because a hosted CLAP plugin is under no
    //! obligation to have read this page.
    //!
    //! # A worked example
    //!
    //! ```
    //! use auris_core::prelude::*;
    //!
    //! /// An effect that multiplies by a gain, to show the shape of one.
    //! struct Trim {
    //!     params: Vec<ParamDescriptor>,
    //!     gain: f32,
    //! }
    //!
    //! impl Trim {
    //!     fn new() -> Self {
    //!         Self {
    //!             params: vec![ParamDescriptor::new(0u32, "gain", "Gain", 0.0, 2.0, 1.0)],
    //!             gain: 1.0,
    //!         }
    //!     }
    //! }
    //!
    //! impl Parameterized for Trim {
    //!     fn parameters(&self) -> &[ParamDescriptor] {
    //!         &self.params
    //!     }
    //!
    //!     fn param(&self, id: ParamId) -> f32 {
    //!         if id.index() == 0 { self.gain } else { 0.0 }
    //!     }
    //!
    //!     fn set_param(&mut self, id: ParamId, value: f32) {
    //!         if id.index() == 0 {
    //!             // Clamping through the descriptor is what keeps a stale project file, or a
    //!             // host sending nonsense, from reaching the audio path.
    //!             self.gain = self.params[0].clamp(value);
    //!         }
    //!     }
    //! }
    //!
    //! impl Effect for Trim {
    //!     fn descriptor(&self) -> PluginDescriptor {
    //!         PluginDescriptor::effect(
    //!             "example.fx.trim",
    //!             "Trim",
    //!             "Multiplies by a linear gain",
    //!             PluginCategory::Utility,
    //!         )
    //!     }
    //!
    //!     // Nothing to size: this effect has no state. A real one allocates here and nowhere
    //!     // else.
    //!     fn prepare(&mut self, _ctx: &PrepareContext) {}
    //!
    //!     fn reset(&mut self) {}
    //!
    //!     fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
    //!         buffer.apply_gain(self.gain);
    //!     }
    //! }
    //!
    //! let mut registry = PluginRegistry::new();
    //! registry.register_effect(|| Box::new(Trim::new()));
    //! assert!(registry.has_effect("example.fx.trim"));
    //! ```
    //!
    //! # Registering a set of them
    //!
    //! A [`PluginPack`](auris_core::registry::PluginPack) installs a whole family at once —
    //! [`auris_dsp::DspPack`] and [`auris_synth::SynthPack`] are the two that ship — so an
    //! application writes `registry.install::<DspPack>()` rather than one line per plugin.
    //! [`crate::Session::new`] calls [`crate::default_registry`] on behalf of every frontend.
    //!
    //! # A plugin that needs something a factory cannot carry
    //!
    //! A factory takes no arguments and a [`PluginState`](auris_core::plugin::PluginState) is a
    //! map of `f32`, so neither can deliver two hundred megabytes of samples to an instrument.
    //! [`auris_sampler`] resolves that with banks: the session owns an
    //! [`auris_sampler::SoundFontBank`] and an [`auris_sampler::SampleBank`],
    //! [`auris_sampler::register_sampler`] captures both in the factory's closure, and the
    //! document names a sound by font id, bank and patch — three numbers small enough to save — or
    //! by the ids of the audio sources it plays. Anything that needs to reach a large shared
    //! resource from inside a plugin can be built the same way; what must not happen is the
    //! resource travelling through the state.
    //!
    //! The one [`auris_sampler::Sampler`] plays either source, with one set of controls: a level,
    //! a fine tune, and an envelope — which a SoundFont plays in place of its own only once its
    //! envelope switch is on — so a track keeps them when its source changes. [`auris_sampler::sampler`] is the account of
    //! which source plays and what the controls mean. Recordings are the cheaper source, because
    //! they are not a new kind of asset at all. Loading files ([`crate::Session::load_samples`])
    //! adds ordinary audio sources to the document — copied into the project folder, relocated,
    //! reported when missing — and places no clip; the track's instrument state holds a map of
    //! [`auris_sampler::SampleZone`]s naming the sources by id, in place of the preset it held. A note plays the zone with the nearest root inside its velocity layer, unless a zone
    //! names its own keys; [`auris_sampler::zones`] gives the rule and why it is that one. The session mirrors its decoded sources
    //! into an [`auris_sampler::SampleBank`] in [`crate::Session::rebuild_graph`], the one moment
    //! a sampler reads it, so no edit has to remember to keep the two in step.
    //!
    //! The **drum sampler** ([`auris_sampler::DRUM_SAMPLER_ID`]) is the recordings player under its
    //! own name, with key tracking and the loop taken away: a drum track's lanes are its pads, and a
    //! file given to a lane ([`crate::Session::place_drum_sample`]) is a zone on that key alone.
    //! A new pad ([`crate::Session::add_drum_pad`]) takes the next key nothing uses and a lane
    //! named after its file, and removing one ([`crate::Session::remove_drum_pad`]) takes the
    //! lane too, so the plugin window alone can build a kit from files.
    //! The pads are not stored apart from the lanes and the zones; why, and how a kit's lanes
    //! survive the switch, is the `drum_samples` module's account.
    //! [`auris_sampler::needs_asset`] names both samplers for whatever picks an instrument on
    //! somebody's behalf: each is registered, and each is silent until a file is chosen.
    //!
    //! A SoundFont import places the file on the library's shelf — the `SoundFonts` folder
    //! beside the application's `soundfonts.json` catalog — and lists the placed file there. A
    //! hard link where the filesystem allows one and a copy where it does not, so the place the
    //! font was picked from can be emptied and every song that plays it goes on playing. It used
    //! to list the picked path, which made the library as durable as a downloads folder.
    //! [`crate::read_soundfont_onto`] does the placing where the font is read, off the thread
    //! that draws. Every new or opened document adopts the catalog's entries without creating an
    //! undo step or making the project dirty, and an external reference to the same font by name
    //! and size is re-aimed at the shelf rather than joined by a second one. A project still
    //! takes no copy of its own; collecting project assets remains the opt-in way to get one.
    //! Missing library files stay listed as unavailable and never prevent a project from opening.
    //! [`crate::Session::remove_soundfont`] is the way back off the shelf, and is not an edit
    //! either: the catalog entry goes, the file stays, and a document keeps a font only while the
    //! library lists it, one of its tracks plays it, or it was collected into the project folder —
    //! the rule an opened document is held to as well, so an older song cannot bring it back.
    //! Decoded library samples survive document changes, but document ids are allocated anew.
    //! [`crate::SessionOptions::soundfont_library`] selects the catalog; headless tests disable
    //! it or supply an isolated temporary file.
    //!
    //! It is also why [`PluginRegistry::set_default_instrument`](auris_core::registry::PluginRegistry::set_default_instrument)
    //! exists. A new track takes
    //! [`default_instrument_id`](auris_core::registry::PluginRegistry::default_instrument_id),
    //! which without a nomination is simply the first id in alphabetical order — and a sampler
    //! with no font imported yet would have won that race and handed somebody silence.
    //!
    //! # State
    //!
    //! [`save_state`](auris_core::plugin::Parameterized::save_state) and
    //! [`load_state`](auris_core::plugin::Parameterized::load_state) round-trip a plugin through
    //! the project file as a map of *stable string keys* to values. Keys rather than indices,
    //! because inserting a parameter in the middle would otherwise silently re-aim every saved
    //! value after it. A key the loading plugin does not recognise is ignored rather than
    //! rejected, so a project saved by a later version still opens.
    //!
    //! # Reporting latency and tails
    //!
    //! Override [`latency_frames`](auris_core::plugin::Effect::latency_frames) if your `process`
    //! hands audio back later than it went in, and
    //! [`tail_frames`](auris_core::plugin::Effect::tail_frames) if it keeps sounding after its
    //! input stops. Both are acted on — see [`super::realtime`] — so reporting them wrongly is
    //! audible rather than cosmetic. A latency that depends on a parameter is allowed; the session
    //! notices the change and rebuilds the graph around it.
    //!
    //! # A plugin that wants a picture
    //!
    //! Descriptors buy an editor, not a *display*. An equalizer's whole job is deciding where to
    //! put a curve, and twenty-four numbers do not say where — so its window draws the response,
    //! and each band that is switched in gets a node on it that follows the pointer.
    //!
    //! What that costs is one rule: **the picture is computed by the crate that makes the sound.**
    //! [`auris_dsp::eq_response_db`] takes the settings a display is holding and returns the same
    //! sum [`auris_dsp::Equalizer`] makes from its cached coefficients, over the same
    //! [`auris_dsp::EQ_LAYOUT`] table; the frontend reads the band's four parameters by the keys
    //! that table names and draws what comes back. A frontend that worked the curve out itself
    //! would be a second implementation of the cookbook filters, and the two would agree until the
    //! day one of them was corrected.
    //!
    //! Which plugin gets a picture is a *frontend's* decision and is spelled there — one id, in
    //! `auris_gpui::ui::analyser`. Asking every plugin author about a window they have never seen
    //! would put a frontend's concern into the plugin contract, and a `draws_a_curve` method on
    //! the [`Effect`](auris_core::plugin::Effect) trait is exactly that.
    //!
    //! The envelope graph is the same idea without the id: any plugin declaring all four of
    //! `attack`, `decay`, `sustain` and `release` is drawn one, and dragging its corners writes
    //! those four parameters. All four or none — three of them is not an envelope with a piece
    //! missing but a different shape, and the drum synth's lone decay would be drawn as a ramp
    //! with two corners invented for it. That is why a sampler gains the picture the day
    //! it gains the parameters, without a line changing in the frontend.
    //!
    //! # An envelope over a sound that already has one
    //!
    //! The SoundFont player does not synthesise its own voices: a font's regions carry their own
    //! volume envelopes, and rustysynth neither exposes them nor lets a caller reach a voice. It
    //! once laid an envelope over them anyway, by giving each note a MIDI channel of its own and
    //! fading that channel's expression, which cost the player all but fourteen notes of
    //! polyphony and a drum kit's choke groups. That mechanism is gone. The player plays the font
    //! as it was written, and a sound that needs a different attack or release is rendered and
    //! played from the audio sampler, whose envelope is its own. The lesson generalises: when a
    //! library does not offer a control, reshaping the *material* beats forcing the library.
    //!
    //! # Where a new plugin goes
    //!
    //! Effects belong in [`auris_dsp`] and instruments in [`auris_synth`], unless the instrument
    //! plays recorded material, which is [`auris_sampler`]'s half. DSP code in this workspace
    //! lives behind unit tests that assert on *numbers* — levels, frequencies, lengths — rather
    //! than on "it runs".
    //!
    //! # Somebody else's plugin
    //!
    //! A CLAP plugin is hosted rather than written, and everything above stops applying at once.
    //! It cannot be held to the realtime contract, it cannot be trusted not to crash the process,
    //! and its state is a byte stream nobody here may read. [`auris_clap`] is where all of that is
    //! kept, and three facts about it are worth carrying:
    //!
    //! **A hosted plugin is two objects, because CLAP splits the same two threads Auris does.**
    //! `ClapPlugin` is not [`Send`] and stays on the session's thread, where it answers what the
    //! parameters are and what the state is. `ClapEffect` and `ClapInstrument` are [`Send`],
    //! implement [`Effect`](auris_core::plugin::Effect) and
    //! [`Instrument`](auris_core::plugin::Instrument), and are the only halves a graph ever holds
    //! — so [`auris_engine`] needs no CLAP dependency and has none. The two reference-count one
    //! instance, so either may be dropped first, on any thread, which is exactly what the
    //! engine's return channel does to a retired graph. CLAP itself has only one kind of plugin;
    //! which half it hands out is the session's choice, made from the plugin's declared features.
    //!
    //! **It cannot go through the registry.** [`PluginRegistry`](auris_core::registry::PluginRegistry)'s
    //! factory is `Fn() -> Box<dyn Effect>`, which cannot produce the main-thread half as well.
    //! So the session builds hosted plugins itself and hands them to
    //! [`RenderGraph::build_with`](auris_engine::RenderGraph::build_with) through the
    //! [`PlacedEffects`](auris_engine::PlacedEffects) and
    //! [`PlacedInstruments`](auris_engine::PlacedInstruments) maps. Every other plugin takes the
    //! path it always did.
    //!
    //! **A slot owns up to two instances, and that is not an optimisation.** A graph is rebuilt on
    //! every structural edit, and the graph being replaced does not come back until the audio
    //! thread has swapped it out — after the replacement had to exist. So at the moment a new
    //! effect is needed the old one is still rendering, and a CLAP plugin will not activate twice.
    //! The session keeps the outgoing instance, hands its state to the incoming one, and reuses it
    //! next time round. A quiet session settles back to one instance; what is never paid twice is
    //! reading the plugin off disk. It is all in `auris_session::session::hosted`.
    //!
    //! **VST3 uses independent control and render instances.**
    //! [`auris_vst3::Vst3Plugin`] stays with the session for its native editor and opaque state.
    //! Each graph receives another instance restored from that state. Normalized parameter edits
    //! move from the session instance to every renderer through an atomic snapshot, so saving or
    //! moving a native-editor control never competes with `process()` for a mutex. Before the
    //! session rebuilds for an opaque preset/restart change it republishes every normalized
    //! value; a save captures those values and the opaque bytes under the same control-instance
    //! guard, then fails visibly rather than writing a mismatched pair. Before the
    //! renderer starts, its event and parameter storage is bounded, preallocated and transferred
    //! irreversibly to its one owner; processor output MIDI, editor feedback and host metering are
    //! absent from that realtime path. A complete block that cannot fit is rejected before any
    //! event is queued, the renderer stops, and [`Session::take_vst3_render_error`](crate::Session::take_vst3_render_error)
    //! exposes the reason instead of replaying half a note pair or rebuilding forever. Stop, seek,
    //! loop discontinuities and graph resets send every tracked release plus the VST3 panic
    //! controllers in a zero-sample flush before destination notes are chased. A full engine
    //! panic also restarts each VST3 effect with `IAudioProcessor::setProcessing(false/true)`,
    //! the VST3 audio-thread transition that clears delay, reverb and filter history without the
    //! control-thread-only `IComponent::setActive` lifecycle.
    //! The graph calls `Effect::prepare` for caller-built inserts as well as registry effects,
    //! just as it does for instruments. CLAP activation has already sized the plugin's own
    //! buffers; its callback reserves host event storage. VST3 uses the callback to start its
    //! independent renderer, so constructing the wrapper alone is insufficient for processing.
    //!
    //! Agent parameter inspection preserves read-only flags and discrete position counts.
    //! VST3 arithmetic remains normalized to 0..1 even when its display unit is Hz or dB;
    //! instrument, insert and automation reports identify that domain separately. Session
    //! commands reject writes to read-only outputs before changing the document or history.
    //!
    //! **Notes are translated, and the translation is lossy in one direction only.** A note port
    //! declares which dialects it speaks. CLAP's own carries the key as a field and a bend as a
    //! tuning in *semitones*, so nothing has to be scaled by a pitch-bend range the host was never
    //! told; MIDI is the only one of the two with controllers. A plugin speaking both gets
    //! the better half of each, and one speaking neither gets no notes rather than events into a
    //! void. `auris_clap::notes` is the rule, with the whole of it under test.
    //!
    //! **Floating first, embedded when it has to be — and never a panel.** CLAP lets a plugin offer
    //! a window it makes and manages itself, an embedded one it draws inside a window of the host's,
    //! or both, and it is allowed to offer only one. Floating is the one to prefer: everything about
    //! such a window is the plugin's problem rather than a second window implementation living
    //! here, and the plugin is simply told through `set_transient` which window to stay above.
    //!
    //! It is also not what most plugins offer. Everything built on JUCE — most of them, Surge XT
    //! included — draws only into a window it is handed, so the host has to be able to make one.
    //! `auris_clap::window` is that window: a plain native `HWND` or `NSView` with a title bar,
    //! owned by the application's window so it stays above it, painting nothing, because the
    //! plugin's own drawing covers every pixel. `auris_clap::gui::plan_for` is the choice between
    //! the two, and `auris_clap::window::CAN_LEND` is asked *before* a button appears rather than
    //! after it fails.
    //!
    //! What is still ruled out is a panel *inside* the application, and for the reason it always
    //! was: gpui draws its whole interface onto one surface and has no child window to give away,
    //! so a panel reserving a rectangle would be reserving a rectangle of a picture. A second gpui
    //! window does not stand in for one either — on Windows gpui presents through a flip-model swap
    //! chain, and a child window over one of those is composited away rather than drawn.
    //!
    //! So the plugin ends up in a window of its own either way and the difference is only who made
    //! it. Which matters for one thing: a window the host made reports a close by *not destroying
    //! anything*, because the plugin's window is its child and pulling it out from under code that
    //! has not been told yet is a crash. The flag is raised, the window is left standing, and the
    //! owner takes the two down in order — plugin first — when it next looks.
    //!
    //! [`Session::set_plugin_window_parent`] is how the frontend names the window to stay above,
    //! once, and [`PluginWindow`] is what everything else is addressed by.
    //!
    //! **A window belongs to an instance, and wanting one open is a fact about the slot.** Which is
    //! why the wish is kept beside the pair rather than read off either half of it: on the rare
    //! rebuild that really does swap instances, the window moves to whichever one the parameter
    //! panel is now reading. A window drawn by one instance beside a panel reading another is two
    //! views of one slot that disagree.
    //!
    //! **A hosted plugin has no clock and its window will not repaint without one.** It registers
    //! a timer with the host and waits to be called back;
    //! [`Session::poll`](crate::Session::poll) is what calls it, off the same tick the interface
    //! repaints on. This is also where a window the user closed is noticed — the plugin sets a
    //! flag and says nothing else about it.
    //!
    //! [`Session::set_plugin_window_parent`]: crate::Session::set_plugin_window_parent
    //! [`PluginWindow`]: crate::PluginWindow
}

pub mod composition {
    //! Writing parts: one clip at a time, over the harmony a document already holds.
    //!
    //! There is no whole-song writer. A song is written by a person or an agent — a form in the
    //! section lane, a progression in the harmony lane, sounds on tracks — and [`auris_compose`]
    //! writes *one part over one stretch* of it when asked:
    //! [`write_phrase`](auris_compose::write_phrase) takes a
    //! [`ClipRecipe`](auris_core::ClipRecipe), a range and the chords under that range, and
    //! answers with the notes of one clip. Generation is a pure function of the recipe, its seed
    //! and the harmony within a build, so the same clip writes the same notes.
    //!
    //! [`Session::analyze_lyrics`](crate::Session::analyze_lyrics) exposes source-located musical
    //! phrases, established readings, moras and pronunciation provenance without changing the
    //! document. Explicit kana readings are request-local diagnostics, not saved pronunciations.
    //! Source offsets count Unicode scalars in the original lyric. Dictionary output does not
    //! establish character-to-mora alignment, so no such alignment is guessed.
    //!
    //! [`Session::write_lyrics_with_reading`](crate::Session::write_lyrics_with_reading) accepts
    //! written lyrics and an independent kana pronunciation, including without a dictionary.
    //! One note sings one mora, and its lyric is that mora in kana; the written spelling —
    //! kanji, punctuation and all — is kept on the song's lyric lines, which workshop cards
    //! read rather than the notes.
    //! Kana spells a long o as おう, a long e as えい and 言う as いう, which the table sings as
    //! spelt. A dictionary knows better: the reading is aligned with what it hears in the
    //! written text, and where they run together the spoken form is sung — 行こう read いこう
    //! sings *i-ko-o*, 言う sings *yu-u*, 迷う keeps its *u* — while a word read another way is
    //! sung as the reading has it, without costing the rest of the line. Bare kana is read by
    //! the dictionary's words too. The note keeps the kana as written and the phonemes carry the
    //! sound; a backend that sings labels is given the label's spoken kana in the score.
    //!
    //! A mora is a unit of the language, not of the melody, and two kinds need no note of
    //! their own: a held long vowel (ー, or the second あ of さあ) may end the note before it,
    //! and っ is the rest after a note. [`Session::analyze_lyrics_fitted`](crate::Session::analyze_lyrics_fitted)
    //! says which moras those are, the range of note counts a phrase can be sung on, and
    //! whether it fits a given count — the check that keeps a line sung to a repeated motif
    //! free of 字余り and 字足らず. It never merges or splits to force a fit. Its reading cut
    //! into notes with `|` is what `write_lyrics_with_reading` accepts; a grouped っ sings no
    //! closure, so the write is refused unless a rest follows that note. A reading without
    //! `|` keeps one mora to a note.
    //!
    //! [`Session::lyric_accent`](crate::Session::lyric_accent) is the other half of fitting
    //! words to a tune: not how many notes, but which way they move. It measures a singer
    //! track's melody against the Tokyo pitch accent the dictionary gives its sung lines,
    //! counting where speech rises or falls between two notes and whether the melody steps the
    //! same way, repeats or goes against it. It warns only on a whole section that goes against
    //! speech too often and merely notes one that traces it almost exactly, because listeners
    //! punish the first and do not reward the second, and departing from speech on purpose is
    //! a composer's right; [`lyric_accent`](crate::session::lyric_accent) has the measurements
    //! behind that asymmetry. The accent it used is shown in kana with ＼ after the nucleus,
    //! the form [`analyze_lyrics`](crate::Session::analyze_lyrics) also reports, and a wrong
    //! one is corrected for a single measurement, never saved.
    //!
    //! [`Session::lyric_rhythm`](crate::Session::lyric_rhythm) is the third check: not how
    //! many notes or which way, but *when*. The composing agent cannot hear,
    //! so it draws every sung line on its beat grid in text, the way rhythm notation lets a
    //! composer read what they cannot play, and measures what the literature on Japanese text
    //! setting agrees a score can show: the pace in moras per second, whether lines end on a
    //! held mora, and ん or the い of a diphthong held longer than the mora they belong to. The
    //! analysis side of the same idea is the `feet` each phrase reports, its moras paired the
    //! way Japanese verse is timed; [`lyric_rhythm`](crate::session::lyric_rhythm) has the
    //! sources and thresholds.
    //!
    //! Kana is read a phrase at a time, never a mora at a time, because three kana are read
    //! by the words around them: the particles は and へ sing *wa* and *e*
    //! ([`spoken_kana_lyric`](auris_vocal::spoken_kana_lyric)). A space ends a word, and with
    //! a dictionary its own word boundaries count too; the note keeps the は as written and
    //! the phonemes carry the *wa*. を needs no context, being nothing but the particle.
    //!
    //! Existing singer phrases are compared through explicit
    //! [`ClipComparison`](crate::lyric_harness::ClipComparison) relationships. Each selected span
    //! is a contiguous monophonic run with one established mora per note. Pitch, relative onset,
    //! duration and ornaments must agree when a shared melody is requested. Unknown alignment
    //! is reported as incomplete. These relationships are request-local, not inferred from labels.
    //! [`Session::repair_lyrics`](crate::Session::repair_lyrics) checks up to three alternatives
    //! against an immutable note-slot/closure template, literal keywords and a document revision.
    //! A preview changes no history; application writes only a passing candidate's lyrics
    //! and phonemes, labelling each note with the kana of the mora it sings. It clears obsolete timing pins on changed notes as one Undo step. Every other
    //! authored field is retained. A structural pass does not establish semantic or artistic
    //! quality; the agent reviews meaning and rechecks related phrases before synthesizing a take.
    //! The live agent's per-user-turn budget retains the template and keywords across previews
    //! and application, allowing at most three distinct alternatives for a target and revision.
    //!
    //! A song workshop request names exact sounds for its parts:
    //! [`PartSource`](crate::session::PartSource) is a SoundFont file, bank and patch, or a
    //! CLAP/VST3 instrument and its stable plugin id. The session validates these sources before
    //! building the song's document, including hosted instrument activation, and never
    //! substitutes another sound. Chosen sources use the existing sampler and hosted track
    //! representation for playback and saving.
    //!
    //! # Auditioning rendered audio
    //!
    //! Retained renders are auditioned through
    //! [`prepare_output_preview`](crate::prepare_output_preview) and
    //! [`Session::play_output_preview`](crate::Session::play_output_preview): worker-side rate
    //! conversion and uniform level adjustment, then PCM directly at the device output. This
    //! bypasses the project graph so an already rendered mix is not processed twice. The callback
    //! retains finished PCM until replacement and returns old buffers for destruction off-thread.
    //! Each request exposes its own callback clock,
    //! pause, seek and volume controls through [`OutputPreviewStatus`](crate::OutputPreviewStatus).
    //! These use atomics, never callback locks or allocations, and do not edit the document mixer.
    //! Initial position and volume are queued together with PCM, including muted starts. Completion,
    //! cancellation and device loss remain terminal; replay queues a fresh request. Desktop
    //! preview surfaces compose the same player with keyboard-operable seek and volume sliders.
    //!
    //! Workshop auditions retain an [`AuditionTimeline`](crate::AuditionTimeline) with each
    //! immutable buffer. Workers measure bounded absolute peaks across all channels; section
    //! times come from the captured score's tempo map. The frontend draws Atelier's `PeakBars`
    //! under proportional section buttons and keeps the timeline of the audio actually chosen
    //! while newer drafts arrive. Seeking a section or the waveform changes only the audition
    //! clock. Unnamed score gaps and rendered effect tails stay unnamed.
    //!
    //! A loop song — looping on, with a region holding all the music — is auditioned as a loop.
    //! So is one whose usage is loop music and that has no region: it loops its whole form, and
    //! finishing the candidate writes that region into the document. A region already there is
    //! kept, and the `loop_covers_song` check reports one that is off or misses the form's end.
    //! [`RenderJob::render_audition`](crate::RenderJob::render_audition) renders the lead-in
    //! before the region as written and then one warmed-up cycle of it, so what rings over the
    //! loop's end already sounds at its start and the buffer ends exactly at the region's end.
    //! The timeline's `loop_start_seconds` names the wrap point; it is recognised from the
    //! buffer's length, so an ordinary render with a tail still plays once.
    //! [`prepare_looping_output_preview`](crate::prepare_looping_output_preview) converts the cycle
    //! with itself as context on both sides, and the callback wraps mid-block, so neither the rate
    //! conversion nor the block boundary puts a click on the seam. A loop never completes; Stop
    //! ends it. A region with bars still to come is somebody listening to a passage, and plays once.
    //!
    //! # Two stages
    //!
    //! **The frame is planned first and then frozen.** The chords under the range, shared phrase
    //! boundaries and a melodic skeleton are decided before any part exists. That is what makes
    //! the parts agree without knowing about each other: the bass and the melody both read the
    //! same chord at the same tick, so they cannot drift.
    //!
    //! The skeleton — one structural pitch per chord — is chosen by a dynamic program over the
    //! whole phrase rather than note by note. Picking each note from its predecessor gives a line
    //! that wanders, because nothing is looking ahead to where the phrase has to end; solving the
    //! phrase at once is what makes it arrive somewhere.
    //!
    //! **Then every part is drafted as a pure function of that frame and its own name.** They all
    //! read the same harmony, and the rhythm section all reads the same groove — the bass follows
    //! the kick *pattern*, not the kick *part*.
    //!
    //! Generated chords and arpeggios leave space around the foreground and answer in its planned
    //! breaths: local generation and regeneration read the overlapping foreground already in the
    //! document through [`accompany_foreground`](auris_compose::arrangement::accompany_foreground),
    //! changing only the requested clip. Bass, drums, sustained ambient textures and authored
    //! rhythm patterns retain their own attacks. Every result is ordinary editable note data;
    //! playback never runs this planning pass.
    //!
    //! Reading the same harmony has to mean reading the same *notes*, which is why a part steps
    //! through [`ChordScale`](auris_core::theory::chord_scale::ChordScale) rather than through
    //! the key's own scale. A chord that borrows does not add a note, it replaces the degree the
    //! note came from — and a melody drawn from the plain scale went on playing the degree it
    //! replaced, so both versions sounded at once. That is the one dissonance an ear calls a
    //! mistake rather than colour. Over a G7 in C minor the notes are `D Eb F G Ab B`, the
    //! harmonic minor, arrived at rather than named.
    //!
    //! # Figures, and why a section repeats
    //!
    //! Each part invents one short figure per stretch and restates it, because a passage built of
    //! something recognisable is a passage and one built of continuous novelty is not. The figure
    //! is written in scale steps from whatever pitch the skeleton puts under it rather than in
    //! absolute notes, so restating it over the next chord keeps its shape and still belongs to
    //! the harmony.
    //!
    //! The tune's figure is two bars — a bar that calls and a calmer one that answers it — and
    //! its line is drawn across both, because one bar said in every bar is a loop rather than a
    //! hook. It is also the one part allowed over a bar line: an answering bar may enter an
    //! offbeat early and hold across it, and a phrase may be led into by a pickup.
    //!
    //! Shared phrases assign statement, continuation, answer and release functions over several
    //! bars. The melodic head returns while its tail develops; bass approaches and comping
    //! closures use those same boundaries. Voicings compare individual noncrossing voices, and a
    //! melodic suspension must be prepared before the chord change and resolve by step afterward.
    //!
    //! The streams a clip draws from are keyed by the label of the section it sits in, so two
    //! clips in stretches both called サビ draw the same figures: a section played twice is the
    //! same section both times.
    //!
    //! # Named random streams
    //!
    //! A writer drawing from one sequential generator is impossible to edit: adding a roll
    //! anywhere shifts every later draw, so changing the drum density silently rewrites the
    //! melody. Here every decision names its own stream — `["part", "lead", "surface", "chorus",
    //! 2]` — and a stream's numbers depend only on the seed and that name. Adding a part, or a
    //! pass, or a roll inside one pass, leaves every other stream untouched.
    //!
    //! Two consequences worth knowing. A roll is drawn *whether or not the caller can use it*, so
    //! pinning one field does not shift the numbers after it. And streams are named with a slice
    //! of components rather than a formatted string, so a name cannot be built by accidental
    //! concatenation: `["a", "bc"]` and `["ab", "c"]` are different streams.
    //!
    //! # Drum tracks
    //!
    //! **A drum kit is one drum track.** [`TrackKind::Drum`](auris_core::TrackKind::Drum) is
    //! distinct from a melodic instrument track, with its own editor and generation presets.
    //! Kick, snare and hat remain separate writers inside one clip, with their own random
    //! streams. A composite recipe keeps each voice's instructions; voice-scoped performance
    //! transforms keep its timing separate from the written notes. Fixed accents survive local
    //! regeneration. The kit's stereo output has one fader, pan and effect path. Its internal
    //! balance belongs to the instrument; strike velocity is not a substitute for an audio fader.
    //!
    //! Both kinds share [`InstrumentTrack`](auris_core::InstrumentTrack) for plugin state and
    //! note clips. `is_instrument` and `as_instrument` deliberately include drums; presentation
    //! and recipe compatibility use `is_drum`. Built-in, SoundFont and hosted source changes
    //! preserve the track kind. Drum clips move and paste only between drum tracks, and drum
    //! recipes can only be generated on that kind. Melodic clips still move between instrument
    //! and singer tracks. MIDI channel 10 imports as drums and drum exports use that channel.
    //! Every other imported track starts on the built-in voice that answers for the General MIDI
    //! program it selected before its first note, and export writes the reverse program, so a
    //! file written here reads back on the voices it was written with. A family no built-in voice
    //! covers keeps the registry default; the shipped font is adopted only by an explicit choice.
    //!
    //! **Drum analysis listens to a drum track's instrument.** A separate instance renders individual
    //! notes at several velocities. The classifier receives samples and measurement settings,
    //! never note names, General MIDI numbers or author labels. Spectral energy, noise content
    //! and the attack and decay produce role-fit scores, not probabilities. A kit may have no
    //! suitable sound for a role. Measurements, role fitness and a chosen note mapping are
    //! separate results: choosing to use a tom as a kick does not change what was measured. The
    //! desktop queues new or changed drum sources for background analysis, including tracks in
    //! an opened project. It keeps results per track, avoids repeating an unchanged source, and
    //! rejects stale results. Accepting a map remains an explicit edit: automatic analysis never
    //! changes an assignment or rewrites stored notes. The accepted mapping travels with the
    //! instrument state.
    //! [`set_drum_assignment`](crate::Session::set_drum_assignment) adds, replaces or removes a
    //! musical role's MIDI address without acoustic analysis. It preserves the other assignments
    //! and plugin state, records one undo step, and affects editor labels and future generation.
    //! Existing clip recipes keep their saved maps, including on regeneration, unless
    //! [`set_drum_assignment_remapping`](crate::Session::set_drum_assignment_remapping) is asked
    //! for instead: in the same undo step it moves every generated drum voice, and the recipe
    //! that wrote it, onto the map — the remap a measured map offers — leaving untagged hits
    //! where they were. Regeneration is still a separate command. Empty assignments
    //! are stored explicitly; neither SoundFont conventions nor built-in defaults fill them in.
    //! Choosing a library sound is where they come from: a drum track whose new sound stores no
    //! map takes the user's saved map for it, or the one its source declares.
    //! [`drum_analysis_source_key`](crate::Session::drum_analysis_source_key) supports scheduling
    //! with a digest of source state, availability and render context. It excludes the score,
    //! mixer and musical assignments and performs no plugin snapshot or filesystem scan.
    //! Native CLAP and VST3 editor notifications advance a source revision in the session's
    //! ordinary poll; the worker request still captures and fingerprints the complete source
    //! before a measurement starts. Measurement uses the tempo at the project's beginning;
    //! playback and seeking through later tempo changes do not invalidate its conditions.
    //!
    //! **Drum assignments can also be authored directly.** Each of the six roles can name a
    //! MIDI address from 0 to 127 or remain unassigned. Adding, changing or clearing an
    //! assignment is an undoable session command. It updates the track's map for future
    //! generation and the drum editor's role labels, without changing existing notes or their
    //! recipes. Those recipes keep their own saved assignments when regenerated. A manual
    //! assignment is a musical choice, so it neither depends on a completed acoustic scan nor
    //! replaces that scan's evidence.
    //!
    //! Signal measurements belong in `auris-dsp`; session commands own probing, source state
    //! and applying a mapping. The writers only read musical instructions and mappings, and
    //! never load a SoundFont or a hosted plugin to decide what to write.
    //!
    //! # Balancing levels
    //!
    //! [`Session::balance_levels`](crate::Session::balance_levels) renders each track alone,
    //! measures it and sets its fader, as one undo step. A responsive frontend runs the same pass
    //! in stages: [`Session::begin_balance_levels_job`](crate::Session::begin_balance_levels_job)
    //! captures a [`ComposeBalanceJob`](crate::ComposeBalanceJob) that renders and measures one
    //! track or mix on a worker, and
    //! [`Session::continue_composed_balance`](crate::Session::continue_composed_balance) captures
    //! the next job on the session thread, where hosted plugin factories must remain. Progress
    //! covers every track render and both mix renders. Faders are calculated in a detached
    //! document and applied together after the last measurement. An intervening edit or Undo
    //! rejects the stale result; a failed render leaves the written levels intact.
    //!
    //! # Every clip knows what it is
    //!
    //! The inspector opens a resizable Rhythm window with one bar of step buttons and a row for each
    //! drum instrument. The first manual click adopts the displayed rhythm and toggles one hit.
    //! [`Session::toggle_clip_rhythm_step`](crate::Session::toggle_clip_rhythm_step) changes only
    //! that writer; the other drum voices keep their stored notes. Each row's Automatic button
    //! restores its generated rhythm. Patterns repeat within each bar; melodic steps follow the
    //! subdivision and drum steps are sixteenths. Each edit supports Undo and remains in the
    //! saved recipe. Fixed arrangement accents appear as read-only rows.
    //!
    //! Rhythmic chord clips use one chord preset. Density above 75% fills the chosen subdivision;
    //! at 100% it strikes every step, while gate independently controls note length. The
    //! foreground-arrangement pass preserves this dense rhythm, and authored rests stay intact.
    //!
    //! Chords and pad clips also take a left hand and a strum, the piano-comp texture of a root
    //! under a voicing rolled upward. [`ClipRecipe::low_root`](auris_core::ClipRecipe::low_root)
    //! strikes the chord's root (its slash bass) at least an octave under the voicing without
    //! joining the voice leading; [`ClipRecipe::strum`](auris_core::ClipRecipe::strum) delays each
    //! note above the lowest by a note value, written into the score, with every release left
    //! where the strike would have ended. That is the difference from the stroke performance
    //! transform, which spreads in milliseconds and leaves the text alone. Both reach the agent
    //! through the recipe patch (`edit_recipe`, `accompaniment`).
    //!
    //! Their register is a note, not an octave. [`ClipRecipe::centre`](auris_core::ClipRecipe::centre)
    //! names the MIDI note the voicings average to, and the writer pulls every chord's middle
    //! toward it while choosing the inversion and spacing that move the voices least; unset, it is
    //! middle C moved by the octave dial, which is why the window draws a centre slider for these
    //! two presets and no octave row. [`ClipRecipe::voices`](auris_core::ClipRecipe::voices) is
    //! how many notes each chord sounds: zero is the chord's own tones (one more at the top of the
    //! density dial), fewer drops the perfect fifth and then the root, and more doubles the root,
    //! the fifth and the third in octaves. A requested pitch range sets the centre directly.
    //!
    //! A generated clip carries its [`ClipRecipe`](auris_core::ClipRecipe). That one field is the
    //! whole of the feature: another take, write it again, the dial panel and keep this one all
    //! read [`Session::clip_recipe`](crate::Session::clip_recipe) and nothing else. A clip's seed
    //! is held to six digits because a seed is a number a person reads off a panel and types
    //! back in.
    //!
    //! One consequence to know rather than to be surprised by: a generated clip is generated in
    //! every respect, so dragging its edge rewrites it. Keep This One is how a take stops being at
    //! the mercy of a gesture.
    //!
    //! # The other direction
    //!
    //! [`auris_compose::analysis`] runs the same machinery backwards: notes in, harmony out. It
    //! reads a key off a melody by correlating what the melody actually plays against the
    //! probe-tone profiles, then picks one chord per bar by how much of the bar each of the key's
    //! seven triads accounts for. Nothing in it draws a random number, so the same melody always
    //! reads the same way.
    //!
    //! [`Session::accompany`](crate::Session::accompany) is what that is for. It writes the
    //! detected key and the chart into the document's harmony lane and then generates parts over
    //! the melody's span through the ordinary [`ClipRecipe`](auris_core::ClipRecipe) path — so the
    //! parts it produces are indistinguishable from parts written by hand from a progression
    //! written by hand, which is the point. What it guessed is *visible* and every part it wrote
    //! can be rewritten, because a melody is one voice and one voice cannot settle every question
    //! it raises: a tune in A minor and a tune in C major play the same notes.
    //!
    //! This is one transaction rather than a document swap, because the melody is the part
    //! somebody wrote.
}

pub mod singing {
    //! The singer track: notes that carry words, the frames a voice model is fed, and the take
    //! it sings back.
    //!
    //! A [`SingerTrack`](auris_core::SingerTrack) is the frontend for a singing-voice
    //! synthesiser that renders offline. Notes carry lyrics; lyrics become phonemes and frames
    //! become audio through DiffSinger, LeapSinger or VOICEVOX. Playback uses the saved
    //! [`SingerTake`](auris_core::SingerTake). Frame import and export run through the same
    //! cached models as the editor, with ONNX inference split into bounded phrases.
    //!
    //! A singer track is a mono channel. A voice is one point in the room, so the graph folds
    //! the track's two sides back into one signal after its insert chain and before its sends
    //! and its pan ([`RenderTrack::is_mono`](auris_engine::RenderTrack::is_mono)): the pan
    //! alone places the singer, a stereo take or a widening insert cannot spread it, and the
    //! meter shows one bar. Width belongs on a send to a stereo bus, such as a reverb. Note
    //! tracks are not folded, so the physical instruments keep the stereo image they place
    //! their notes in.
    //!
    //! # The voice, and the take
    //!
    //! A voice enters through one path. For DiffSinger it is
    //! the voicebank's `dsconfig.yaml`, which names its acoustic model, text or JSON phoneme table
    //! and bundled vocoder. Language IDs and speaker embedding files belong to that deployment;
    //! voicebanks needing acoustic variance curves also run their linguistic and variance graphs.
    //! Auris supplies written pitch and timing, and applies dynamics to the resulting waveform.
    //! For LeapSinger it is a `.leapsinger.json` entry naming exported acoustic and
    //! NHVSing vocoder graphs, their frame grid and a matching phoneme dictionary. Its full and
    //! DiffSinger export variants both consume manual phonemes and timing pins; inference stays
    //! in ONNX Runtime and needs no Python process. For VOICEVOX it is a `.voicevox.json`
    //! connection naming a running Engine and
    //! its singing/query style pair. [`SingingBackend`](crate::SingingBackend) is the boundary
    //! between those packages and the session: metadata, frame curves, and where necessary the
    //! lyric-bearing score go in; mono audio comes out. The session therefore
    //! caches and renders [`VoiceModel`](crate::VoiceModel) without knowing whether one ONNX
    //! graph or an acoustic-model/vocoder pair is behind it. A new backend belongs behind that
    //! boundary, not in a frontend or in the document model.
    //!
    //! LeapSinger setup uses [`LeapSingerSetup`](crate::LeapSingerSetup), preserving the
    //! manifest's projected speaker vectors while editing its paths and frame grid.
    //! [`check_leapsinger_setup`](crate::check_leapsinger_setup) runs both models on CPU and
    //! measures a short synthesized vowel without writing a file.
    //! [`write_leapsinger_manifest`](crate::write_leapsinger_manifest) validates their contracts
    //! before atomically registering the entry; an existing entry's source snapshot prevents
    //! another writer's changes from being overwritten. Models and dictionaries must remain
    //! inside the voice folder, matching the automatic-render policy. Both operations belong
    //! on worker threads; the desktop adds the saved folder to its voice library and invalidates
    //! any cached model. The upstream export and vocabulary packaging are developer tooling,
    //! while the saved deployment needs only ONNX Runtime.
    //!
    //! The entry path gets the policy a SoundFont gets — a library shared by every project,
    //! referenced where it lies — while its display name is written into the document, so a
    //! track header does not load models merely to draw. Loaded voices are kept for the session,
    //! keyed by path, shared by every track that sings with them.
    //! [`Session::singer_voice_info`](crate::Session::singer_voice_info) reads the saved identity
    //! and cached metadata without opening a file or taking the inference mutex. Metadata is
    //! copied before the model is shared, so inspecting a speaker list or changing the speaker
    //! does not wait for a running render. A cold voice has no cached speaker list yet; an
    //! explicit picker action may load it, while repainting the inspector must not.
    //! Artwork follows a separate path: [`Session::singer_portrait_source`](crate::Session::singer_portrait_source)
    //! snapshots the selected voice without I/O. The inspector uses a bounded display and
    //! asynchronous cache. [`load_singer_portrait`](crate::load_singer_portrait) reads its
    //! optional image on a worker. VOICEVOX resolves the decoding style's singer
    //! UUID and requests `/singer_info` in URL format, downloading only the selected style's
    //! portrait or its character fallback. The frontend bounds decoded image dimensions, caches
    //! missing artwork and failures too, and only displays results for the current saved source
    //! and view generation. Neither an absent image nor a disconnected Engine changes a singer's take.
    //! The library lists one row per VOICEVOX singing style, so a singer is picked the way a
    //! sound is; a DiffSinger or LeapSinger bank stays one row and its speakers are the
    //! inspector's choice. [`library::voice_shelf`](crate::library::voice_shelf) builds the
    //! rows from the styles a connection file has saved and, once
    //! [`library::fetch_shelf_catalog`](crate::library::fetch_shelf_catalog) has asked the
    //! Engine, every style it advertises — one row per pair of Engine styles, however many
    //! saved names share it. Choosing a style the file does not name yet writes it in first
    //! ([`Session::save_voicevox_shelf_style`](crate::Session::save_voicevox_shelf_style)),
    //! exactly as the inspector's speaker menu would, because a track names its style by the
    //! name the file holds. Each row takes the smaller image the same way:
    //! [`load_singer_icon`](crate::load_singer_icon) downloads the decoding style's square
    //! `icon` — never the standing figure cropped — for a
    //! [`SingerPortraitSource::for_library_voice`](crate::SingerPortraitSource::for_library_voice)
    //! or [`for_library_style`](crate::SingerPortraitSource::for_library_style). Listing is
    //! automatic, so only a loopback Engine is contacted, for its singers or its faces, merely
    //! because a connection file is on the shelf. A row without a face keeps the singer mark.
    //!
    //! Where a model runs its inference is the settings' choice, applied through
    //! [`Session::set_singer_acceleration`](crate::Session::set_singer_acceleration) — a
    //! machine fact like the dictionary, not an edit. [`Acceleration::Auto`](crate::Acceleration)
    //! (the default) takes the platform's GPU provider — DirectML on Windows, Core ML on
    //! macOS — whenever the linked runtime carries one, and the loaded voice demotes itself
    //! to the CPU if the provider takes the session and then refuses its shapes mid-render,
    //! which is how DirectML treats this model family today: auto promises the render, not
    //! the processor. Insisting on the GPU turns each of those refusals into a visible error
    //! instead. Changing the choice empties the model cache, so the very next render follows
    //! it. A GPU also rounds in its own way, which is one more reason a take is a thing the
    //! file *keeps* rather than a thing a seed re-derives on another machine.
    //!
    //! [`Session::sing`](crate::Session::sing) is the whole pipeline in one synchronous call;
    //! a window that must keep painting takes the three-step form —
    //! [`sing_plan`](crate::Session::sing_plan) checks and gathers everything up front,
    //! [`VoiceModel::sing_render_with`](crate::VoiceModel::sing_render_with) runs on the caller's thread,
    //! [`land_singer_render`](crate::Session::land_singer_render) files the result. The take lands
    //! in `Audio/` exactly as a recorded take does: an ordinary audio source, reloaded with
    //! everything else when the project reopens, played by the graph from the beginning of the
    //! timeline. The engine keeps the preview instrument standing by under a take, fed nothing
    //! but auditioned notes, so clicking a note in the roll still sounds.
    //! Repaint-driven re-singing instead starts with
    //! [`sing_plan_for_automatic_access`](crate::Session::sing_plan_for_automatic_access): it
    //! refuses an external Windows network path stored in the document before touching the
    //! filesystem. Manifest-backed voices also keep every subordinate model and dictionary
    //! below the selected voicebank, and a saved VOICEVOX connection may contact only a numeric
    //! loopback address. An explicitly loaded model that exceeds those background rules is not
    //! reused by the automatic cache. The inspector applies the same loopback rule before it
    //! requests VOICEVOX artwork. The manual Sing command and voice picker
    //! retain ordinary explicit access to the path or service the person chose.
    //!
    //! A backend that predicts pitch also returns the acoustic curve used for decoding, after
    //! musical edits and with decoder padding removed. The take keeps that curve with its audio
    //! through saving, reopening and undo. The piano roll draws one curve, the pitch the voice
    //! sings: that returned curve for a backend that predicts pitch, and the host's frames for
    //! one that is fed them, since those are what it sings. The host's guide is never drawn
    //! beside a predicted curve, which would show a line nobody hears. The curve has gaps at
    //! unvoiced frames, is drawn only within the selected clip's notes, breaking at rests even
    //! when the backend predicts nonzero pitch there, and a switch in the roll's header hides it
    //! (with the ornament handles on it) so the lyrics under it can be read. The session exposes
    //! the backend curve only while the take matches the current synthesis inputs;
    //! editing the score hides it until the next successful render. Loading an older take simply
    //! leaves this optional curve absent until that track is sung again.
    //!
    //! Once a voice is chosen, the audition itself sings. The pieces:
    //! [`Session::preview_note_frames`](crate::Session::preview_note_frames) writes a tiny
    //! fixed-length score around the one grabbed note,
    //! [`Session::singer_voice_model`](crate::Session::singer_voice_model) hands the loaded
    //! model to whatever thread the frontend renders on, and the finished audio goes to the
    //! engine as a *one-shot*: [`Session::singer_preview_buffer`](crate::Session::singer_preview_buffer)
    //! resamples it to the engine's rate off the audio thread, and
    //! [`Session::play_singer_preview`](crate::Session::play_singer_preview) sends the whole
    //! buffer across the command channel — the `SetGraph` discipline in miniature. The
    //! callback only adds the buffer into the track's scratch; a replaced or spent buffer is
    //! never freed there, it travels back up the retired-data channel with the graphs. A
    //! frontend is expected to cache renders by voice entry path, speaker, seed, pitch and
    //! phonemes, so a drag across pitches is instant everywhere it has already been. A display
    //! name does not identify a voice or its speaker, and results from an earlier voice selection
    //! must not repopulate the cache after that selection changes.
    //!
    //! # A take is kept, never silently rewritten
    //!
    //! The contract from "the score does not change; the performer does": Auris' own random
    //! choices are pinned by a seed the document stores. DiffSinger and LeapSinger graphs draw
    //! noise internally, so repeating a seed does not reproduce their waveform. The saved audio
    //! take preserves the performance across backends. Regeneration is always a command
    //! aimed at the track, and an edit after a render leaves the take *playing* — a voice
    //! someone chose must not fall back to the formant preview over one edited word. What an
    //! edit does change is the answer to
    //! [`Session::singer_take_state`](crate::Session::singer_take_state), which compares a
    //! fingerprint of everything the render read (the frames, the voice, the seed) against the
    //! one the take carries: `Behind` is a badge a frontend shows, never a fallback the
    //! playback takes.
    //!
    //! # Two representations, one stored
    //!
    //! A note on a singer track holds its [`lyric`](auris_core::Note::lyric) — what the person
    //! typed — and its [`phonemes`](auris_core::Note::phonemes) — what the model is given, as
    //! IPA tokens. The phonemes are **stored, not derived at the moment of use**, for two
    //! reasons that are really one: deriving needs a grapheme-to-phoneme step that may consult
    //! a dictionary the machine opening the document does not have, and a person corrects a
    //! reading by hand, which only a stored list can remember. The command that sets a lyric
    //! writes both fields; [`Session::set_note_phonemes`](crate::Session::set_note_phonemes)
    //! writes the phonemes alone and leaves the word as spelt.
    //!
    //! One note sings one mora, and its lyric is that mora in kana; the written spelling of a
    //! phrase, kanji and punctuation included, is kept on the song's lyric lines rather than on
    //! any note. A singer clip's name is an ordinary name nothing overwrites. The agent's
    //! `write_lyrics` names the clip after the lyric lines that start inside it, so a song
    //! written by an agent reads in kanji in the arrangement. Lyric writing rejects insufficient
    //! note slots before recording an edit, so the score never silently loses the tail.
    //!
    //! Which corrections reach the sound is a backend capability, exposed through
    //! [`Session::singer_capabilities`](crate::Session::singer_capabilities) and
    //! [`VoiceCapabilities`](crate::VoiceCapabilities). VOICEVOX derives pronunciation and
    //! phoneme timing from the lyric-bearing score in its Engine; manual IPA and timing pins
    //! are therefore refused without changing the document. Frontends use these capabilities
    //! to disable those edits and explain the restriction, while keeping notes, lyrics, pitch
    //! and volume editable. A track without a voice still permits phoneme authoring for a voice
    //! chosen later.
    //!
    //! Curve ownership is independent for pitch and energy: [`auris_singer::CurveSources`]
    //! declares whether each comes from the host or a backend predictor. The session samples
    //! [`auris_vocal::render_frames_with_sources`] accordingly. Host curves include acoustic
    //! articulation; backend controls omit the automatic pitch glide or the phoneme levels
    //! and note envelope, respectively. Written bends, ornaments, velocity and expression
    //! remain available in either case.
    //!
    //! A predictor implements [`auris_singer::CurveGenerator`]. Its prediction retains typed,
    //! backend-owned decoder context beside optional pitch and energy arrays and their leading
    //! and trailing frame counts. Optional [`auris_singer::ExpressionSpan`] ranges associate an
    //! anticipated articulation with its owning note's controls. The common preparation step
    //! validates the frame grid,
    //! modulates predicted pitch relative to score keys, returns velocity times expression as
    //! a per-frame gain for the decoded audio, and copies host-owned curves unchanged.
    //! Predicted energy is not scaled: VOICEVOX reads its volume as articulation, and a
    //! quieter volume changes the consonant it sings rather than only its level. Controls extend into rests for anticipated consonants
    //! and trailing decoder context; predicted energy still determines silence. A consonant
    //! that overlaps the preceding note still uses its own note's velocity and pitch edits,
    //! so a quiet preceding vowel cannot mute it or apply a different bend. VOICEVOX uses
    //! this contract with its frame query as context; another backend can keep tensors instead.
    //! Before its final query, VOICEVOX predicts consonant timing with internal rests connected
    //! to the preceding note. Rests no longer than the following predicted consonant stay connected
    //! in the synthesis score; longer pauses remain. This prevents the Engine from truncating
    //! consonants to fit tiny gaps. To restore longer pauses, the adapter splits them out of the
    //! preceding vowel and recalculates pitch and volume for that phoneme timeline. It does not
    //! predict consonant lengths again: the changed rest context could truncate them a second
    //! time. Saved notes, vowel onsets, host controls and total duration are unchanged.
    //! When a predicted consonant fills a short preceding note completely, one of its frames
    //! is reserved for that note's vowel and the acoustic curves are recalculated. A one-frame
    //! note directly before a consonant cannot represent both sounds on the Engine's grid and
    //! is reported as a lyric-duration error before inference, rather than deleting a phoneme.
    //!
    //! File formats provide default capabilities, while a loaded
    //! [`auris_singer::SingingBackend::capabilities`] can override them for a particular model.
    //! The session caches this immutable description outside the inference mutex. Full renders
    //! load the voice before sampling controls; previews and take fingerprints use the same
    //! cached sources without waiting for inference. A cold metadata read uses format defaults
    //! until the model is loaded. No predicted curves or capability flags are stored in the song.
    //!
    //! The frame-level representation is never stored. It is a pure function of the track and
    //! the tempo map — [`auris_vocal::render_frames`] — sampled at the track's
    //! [`frame_hop`](auris_core::SingerTrack::frame_hop): one phoneme id, one pitch in Hz and
    //! one energy per hop, with the bend curve moving the pitch and controller 11 scaling the
    //! energy. The timing rules (consonants take their width at a note's edges, syllabics
    //! stretch, one note sounds at a time, the pitch travels between two notes that touch)
    //! live in [`auris_vocal::frames`] beside tests that measure them. Unpinned consonants
    //! use sixty milliseconds; manual timing pins override that layout. Speaker selection is
    //! checked against the loaded backend before editing the document.
    //!
    //! A VOICEVOX connection can also discover the running Engine's named singers through
    //! [`crate::fetch_voicevox_catalog`]. Fetching only reads; it never rewrites the connection
    //! or the document. [`Session::set_voicevox_speaker`](crate::Session::set_voicevox_speaker)
    //! appends a chosen query/decoder pair while retaining every existing style's name, index
    //! and IDs. Older projects therefore keep their original voices, including legacy default
    //! names. The track's named selection is undoable; the shared library entry remains usable.
    //! A stale connection snapshot is refused before a write, and only catalogue HTTP work
    //! needs a background thread: reading or switching connection metadata never waits on singing.
    //!
    //! The Engine process itself belongs to [`crate::VoicevoxSupervisor`], one per application,
    //! since the Engine is the machine's and every open project shares it. `auris-singer` never
    //! starts a process: a render through a loopback connection calls the launcher that
    //! [`crate::install_voicevox_launcher`] installed, which starts the Engine the settings name
    //! (or the one VOICEVOX installed) when nothing answers and waits for it to load. Only an
    //! Engine the supervisor started is ever stopped; one started by the VOICEVOX editor is used
    //! and left alone.
    //!
    //! # One vocabulary, two readers
    //!
    //! Lyrics in kana go through a built-in table ([`auris_vocal::kana`]) and need nothing
    //! installed; kanji and mixed text go through jpreprocess over a **dictionary folder loaded
    //! at run time** — a prebuilt `naist-jdic`, named in the settings and opened where it lies,
    //! exactly the policy a SoundFont gets and for the same reason: it is a library shared by
    //! every project, and bundling it would mean a build script that downloads. The two paths
    //! must emit identical tokens for the same syllable — the vocabulary is OpenJTalk's
    //! phonemic analysis written in IPA glyphs — and a test in [`auris_vocal::openjtalk`] pins
    //! them together, because one syllable spelt two ways is two symbols a model has to learn
    //! were the same sound. Text that needs the dictionary on a machine without one is its own
    //! error variant, so a frontend answers with the setting that fixes it.
    //!
    //! # Why the preview is an instrument and the model is never `process`
    //!
    //! Without a take, a singer track plays through `auris.synth.vocal` — a formant filter
    //! over a saw, one vowel, built from the same primitives as every other built-in — by way
    //! of the same render-graph arm an instrument track uses. Neural inference can never take
    //! that path: [`realtime`](super::realtime) is the contract it would break — allocation,
    //! latency, everything — so the model renders **offline**, frames in, audio out, and what
    //! reaches the audio thread is the finished take. Nor is a whole song ever one inference:
    //! the model's attention grows with the square of the frame count, so `auris-singer` cuts
    //! the timeline at silences into bounded chunks and stitches the answers — memory is paid
    //! per chunk, not per song.
    //!
    //! # Where each piece lives
    //!
    //! The same split as everything else. What a track *stores* is `auris-core`. How text
    //! becomes phonemes and notes become frames is [`auris_vocal`], which depends on the
    //! document model and nothing else local, the same shape as `auris-compose`; how frames
    //! become audio is `auris-singer`, one step further down the same pipeline, and the only
    //! crate that knows an inference runtime exists. What a person can *ask for* — add the
    //! track, set a lyric, choose a voice, sing — is a command on
    //! [`Session`](crate::Session), so every frontend gets it. The lyric sheet, the picker,
    //! the progress overlay and the behind-the-notes badge are presentation, and stay in the
    //! frontend — which reaches the model type through this crate's re-export
    //! ([`VoiceModel`](crate::VoiceModel)), never by naming `auris-singer` itself.
}

pub mod documents {
    //! External editors share a saved document, not the window's undo stack. Saving in place
    //! checks the last disk snapshot and refuses to overwrite another editor's changes.
    //! [`Session::reload_external_changes`](crate::Session::reload_external_changes) accepts
    //! the disk version as one undoable edit, retaining the window's previous edits. The agent
    //! panel applies commands directly to the live session through its normal undoable API.
    //!
    //! Undo ends with the session; the project's [`versions`](crate::versions) do not. A
    //! version is kept at every save, on either side of every agent request (carrying what the
    //! user asked), and wherever somebody names one, in `.auris-history/` inside the project
    //! folder, so relative asset references keep their meaning and the history travels with the
    //! folder; Save As carries it to the new one. Each track is stored once under the hash of its
    //! JSON, so a version costs what changed. A document about to be overwritten that no version
    //! holds — one saved by an older build, or the project a Save As replaces — is kept first as
    //! a baseline. Writing happens on a thread of the session's own, in order, and a version that
    //! cannot be written is a warning, never a failed save. Headless editing tools call
    //! [`Session::save_from_tool`](crate::Session::save_from_tool), which credits the version to
    //! the tool and waits for it, because their process ends with the call. Restoring a version
    //! is an undoable document replacement. Versions contain no audio and do not collect assets.
    //!
    //! Hearing a version is not restoring it.
    //! [`Session::audition_version`](crate::Session::audition_version) builds the render graph
    //! from the version and leaves the document, its selection and its undo stack alone, so a
    //! person can switch between the two while the transport runs. It lasts until the song's
    //! revision changes or [`Session::end_audition`](crate::Session::end_audition) is called: an
    //! edit made while something else is sounding would be an edit nobody could hear.
    //!
    //! A comparison is [`diff_projects`](crate::diff::diff_projects), not a text diff of the two
    //! files. A note is several lines of JSON and a moved clip rewrites one number, so a line
    //! diff is noise to a person and wasted context to a model; the report is in tracks and
    //! clips by id, note counts, bars and the names of the fields that differ. It is data with no
    //! words in it, so the agents read it as JSON and a frontend can say it in its own language.
    //!
    //! Within a session, Undo followed by a new edit does not throw the undone steps away. The
    //! [`History`](crate::History) keeps the state they reached as a branch, and
    //! [`Session::restore_undo_branch`](crate::Session::restore_undo_branch) returns to it as one
    //! ordinary edit. Undo and Redo stay linear; a branch is reached only by asking for it, from a
    //! frontend or an agent's history tool, and returning to one under a phase lock is checked as
    //! any other edit is. Branches live as long as the undo stack does.
    //! In-place writers hold `.auris-write.lock` while comparing the disk document with their
    //! saved base and replacing it, preventing two cooperating writers from losing an edit.
    //!
    //! What a project is on disk, and how it refers to files it does not contain.
    //!
    //! # A folder, not a file
    //!
    //! The document is pretty-printed JSON — [`auris_io::save_project`] writes it, and it holds
    //! no samples, only ids and parameter values. It lives in a folder of its own, with the audio
    //! the song owns beside it:
    //!
    //! ```text
    //! MySong/
    //!   MySong.auris
    //!   Audio/
    //!     kick.wav
    //!   Workspace/
    //!     renders/mix.wav
    //! ```
    //!
    //! [`Session::save_as`](crate::Session::save_as) creates that folder rather than trusting
    //! anyone to, and [`auris_io::document_in_folder`] is the rule it applies: choosing
    //! `MySong.auris` gives `MySong/MySong.auris`. The invariant being defended is **one folder,
    //! one project** — two documents sharing a folder would share its `Audio/`, and saving one
    //! under a new name would leave both pointing at the same files.
    //!
    //! `Workspace/` is the agents' half of the folder. A file tool given a path *relative* to it
    //! — `render` to `renders/mix.wav`, `load_sample` from `samples/kick.wav` — runs without a
    //! permission prompt, because [`workspace_relative`](crate::workspace_relative) and
    //! [`Session::resolve_workspace_path`](crate::Session::resolve_workspace_path) together
    //! guarantee it names nothing outside the folder, by `..` or by a link; an absolute path could
    //! be anything on the machine and is still asked about. The document never refers into the
    //! workspace: loading or importing from it copies the file into `Audio/` like any import, so
    //! the user may tidy the workspace away without silencing a track. It belongs to the folder all
    //! the same, so Save As and the move of an unsaved song into its recovery folder carry it — which
    //! is also what keeps a workshop candidate's renders with it from checkpoint to finished song.
    //!
    //! # Why an asset reference is not a path
    //!
    //! An absolute path is the weakest reference there is: it breaks when the folder moves, when
    //! the project is copied to another machine, when a drive is mounted under a different letter.
    //! [`AssetPath`](auris_core::AssetPath) splits the two cases that want opposite treatment.
    //!
    //! * `Inside` — relative to the project folder, so the folder is what moves. Stored with `/`
    //!   separators on every platform, because `Audio\kick.wav` is a *file called that* on a Unix
    //!   system, and a project saved on Windows would arrive on a Mac with silent tracks.
    //! * `External` — absolute, because nothing else would find it.
    //!
    //! Which one an asset gets is policy, not a property of the file. Imported audio belongs to
    //! one song and is copied in by [`Session::import_audio`](crate::Session::import_audio). A
    //! SoundFont is a library shared by every project that uses it, often hundreds of megabytes,
    //! and no project takes a copy: the document names the one the application keeps on its
    //! library shelf, or — in a session with no library — the file where it lies.
    //! [`Session::collect_assets`](crate::Session::collect_assets) is how somebody archiving a
    //! project asks for those too.
    //!
    //! Save As carries project-local VOICEVOX connections and the offline banks imported into
    //! the project's `Voices/` library. A DiffSinger or LeapSinger bank travels as a complete
    //! directory, including its vocoder, dictionaries, and any separate model data. The saved
    //! document keeps a relative entry path and can synthesize once the original is removed.
    //! Shared library banks keep their external reference. An asset that cannot be copied
    //! retains its original reference and appears in the save report's uncollected assets.
    //!
    //! # Finding a file that moved anyway
    //!
    //! [`Session::open`](crate::Session::open) resolves in two passes. Everything whose stored
    //! reference is still true is read first; only then is there a set of directories that assets
    //! are demonstrably living in, and the ones that moved are looked for there and in the project
    //! folder. A candidate is confirmed by size where the document recorded one, so a different
    //! file wearing the same name is not quietly adopted — which is what
    //! [`SoundFontRef::byte_size`](auris_core::SoundFontRef::byte_size) is for.
    //!
    //! The directories searched include the shipped library — see [`crate::library`] — because the
    //! font that comes with the application is named by its path like any other, and that path is
    //! whatever it was on the machine the project was saved on. Every installation has that file
    //! somewhere, so the reference most likely to break when a project changes hands is the one
    //! reference that always has an answer.
    //!
    //! Anything found under a new path is written back into the document, so the search happens
    //! once rather than on every open. That leaves the project dirty, which is the honest
    //! signal: there is a repair to save. Anything genuinely gone is returned to the caller and
    //! the project still opens, because refusing to open a session over one moved sample would be
    //! a poor trade.
    //!
    //! What is returned is a [`MissingAsset`](crate::MissingAsset) for each file: its path, whether
    //! it was audio or a SoundFont, and the tracks that play it. A font is in the list only when
    //! a track plays it, and the list is drawn up after the library has been adopted — every
    //! project names each font that was on the shelf when it was saved, so a list drawn up from
    //! the references alone warned about a file the song never used, in most songs.
    //!
    //! Opening is where a missing file is harmless. *Exporting* is where it is not: an offline
    //! render does not fail for want of a sound, it writes the track as silence and succeeds.
    //! [`Session::silent_tracks`](crate::Session::silent_tracks) is the question an export asks
    //! first — which tracks have notes and nothing to play them with — and the command line
    //! refuses to render while the answer is not empty, unless told to. The window puts the same
    //! list to the user before it asks where to write the file. The audio lint carries
    //! the same answer on its silent-track finding as a
    //! [`SilenceCause`](crate::prelude::SilenceCause).
    //!
    //! Plugin parameter lanes survive opening and saving on a machine where their plugin is
    //! unavailable. The document keeps their keys and points along with the saved plugin state.
    //! The next build that can load the plugin can realign each lane with its current parameter
    //! list and remove lanes for parameters that the list confirms are gone.
    //!
    //! # Versions
    //!
    //! [`Project::FORMAT_VERSION`](auris_core::Project::FORMAT_VERSION) is checked before the full
    //! parse. Version 27 is also accepted with the original bowed volume contour supplied by
    //! default; other versions must match this build. Asset paths use tagged `inside` or
    //! `external` objects.
}

pub mod timelines {
    //! The maps laid along the song, and what the meter has that they lack.
    //!
    //! Four things about a song change as it goes on, and at any one moment every track obeys the
    //! same one of each. None belongs to a track, because a track that could disagree with its
    //! neighbour about where bar nine is would be a bug with no home to fix it in. So all four
    //! sit on the [`Project`](auris_core::Project) beside one another:
    //!
    //! | Map | Says | Anchored at tick 0 with |
    //! |---|---|---|
    //! | [`TempoMap`](auris_core::time::TempoMap) | how fast | the song's tempo |
    //! | [`SignatureMap`](auris_core::time::SignatureMap) | how the bars are counted | the song's meter |
    //! | [`KeyMap`](auris_core::harmony::KeyMap) | what key | the song's key |
    //! | [`ChordMap`](auris_core::harmony::ChordMap) | what chord | nothing — a song may have none |
    //!
    //! A fifth sits beside them and is the odd one out twice over.
    //! [`Automation`](auris_core::automation::Automation) is a *set* of maps — one lane per
    //! automated parameter — rather than one map for the project, because a fader and a cutoff
    //! have nothing to say to each other. And a lane is **not anchored at tick 0**: it holds its
    //! nearest value flat outside the stretch it was written over, because it made a claim about
    //! that stretch and none about the rest of the song. A tempo has to be defined from the first
    //! sample; a filter cutoff does not.
    //!
    //! The contract that lets a mix be automated one control at a time is that
    //! [`Automation::value_at`](auris_core::automation::Automation::value_at) returns an
    //! `Option`. No lane is not "a lane at the default" — it is no answer, and the parameter
    //! keeps the static value on its strip or in its plugin state.
    //!
    //! They are deliberately the same shape — a sorted list of points, each in force until the
    //! next, deserialised through a repr rather than a plain derive so a hand-edited file cannot
    //! produce a list the binary search will misread — so that a reader who knows one knows the
    //! rest. Each answers `…_at(tick)` for the value and `change_at(tick)` for where the change
    //! governing that stretch sits. That second one is what an editor acts *through*: "remove the
    //! tempo change here" means the one driving the clock, not one that happens to begin under the
    //! pixel the pointer landed on.
    //!
    //! # The meter is the one that moves the ruler
    //!
    //! Three of the four can change anywhere. A tempo may turn on an off-beat, a key may change
    //! mid-bar, and the notes underneath neither move nor care.
    //!
    //! A meter cannot. It decides where the bar lines *are*, so a 3/4 beginning half way through a
    //! bar of 4/4 leaves that bar with no length and the bars after it uncountable — and bar
    //! numbers are how a person says where anything is. So [`SignatureMap`] carries a fourth
    //! invariant beside the three the others keep: every change sits a whole number of the
    //! previous meter's bars past the change before it. A change written anywhere is moved onto
    //! the nearest bar line, and a change written *before* one already there pushes the later ones
    //! onto the new grid — which is a real edit to their positions, and the honest one. The
    //! alternative is storing bar numbers, and a stored bar number moves the notes underneath it
    //! every time an earlier bar changes length.
    //!
    //! Because bar numbering is an accumulation rather than a division,
    //! [`SignatureMap::spans`] hands out each stretch with the bar it opens on. That is what the
    //! ruler and the grid painter walk: within a stretch the arithmetic is the uniform arithmetic
    //! it always was, and only the phase changes.
    //!
    //! # What reaches the audio, and what does not
    //!
    //! [`Session::set_tempo_at`](crate::Session::set_tempo_at) re-flattens the render graph and
    //! republishes the loop region, because notes are scheduled in frames and the mapping from
    //! ticks to frames has just moved. Every automation command rebuilds it too, for a different
    //! reason: the lanes are resolved to graph positions when the graph is built, so a lane the
    //! graph has not seen is a lane nothing is driving.
    //!
    //! The meter and the harmony touch nothing. A meter is notation — positions are ticks, the
    //! tempo map turns ticks into samples, and neither asks how many beats are in a bar. Harmony
    //! is already written into the notes that were generated from it. Changing either moves bar
    //! lines and words on screen and not one sample, which is why
    //! [`set_signature_at`](crate::Session::set_signature_at) and its neighbours record an undo
    //! step and stop.
    //!
    //! Automation is read once per rendered segment rather than once per sample. For a fader that
    //! is not an approximation — a gain and a pan are targets the strip ramps across the block it
    //! is given, so a segment-rate write comes out as a slope — and for a plugin parameter there
    //! is nowhere finer to put one. A seek or a loop wrap *arrives* at its values rather than
    //! sliding to them, the same distinction a track draws with `continued_from` when it chases
    //! notes: a playhead that jumped is not a fader that moved.
    //!
    //! [`SignatureMap`]: auris_core::time::SignatureMap
    //! [`SignatureMap::spans`]: auris_core::time::SignatureMap::spans
}

pub mod harmony {
    //! The key and the chords, and why they belong to the timeline.
    //!
    //! # Whose property harmony is
    //!
    //! Harmony changes as a song goes on, and at any one moment every track obeys the same one.
    //! That is the same shape as tempo, and so [`Harmony`](auris_core::harmony::Harmony) sits
    //! beside [`TempoMap`](auris_core::time::TempoMap) on the
    //! [`Project`](auris_core::Project) — not on a track, which could then disagree with its
    //! neighbour, and not as a single constant, which could not hold a modulation.
    //!
    //! It is deliberately built to imitate the tempo map: a sorted list of points, each in force
    //! until the next, anchored at tick 0, and deserialised through a repr rather than a plain
    //! derive so a hand-edited file cannot produce a list the binary search will misread.
    //!
    //! It parts company with the tempo map on what a bad value costs. An impossible tempo divides
    //! by zero in the render path and refuses the file; an impossible chord costs that one chord
    //! and is dropped, because a song with a typo in bar nine should still open.
    //!
    //! # Two timelines
    //!
    //! [`KeyMap`](auris_core::harmony::KeyMap) and
    //! [`ChordMap`](auris_core::harmony::ChordMap) are separate because a key change and a chord
    //! change are separate events. Eight bars of `I V vi IV` should not restate the key eight
    //! times, and a modulation should not rewrite eight chords. The cost is two lookups, which
    //! [`Harmony::chord_at`](auris_core::harmony::Harmony::chord_at) does together.
    //!
    //! They differ in one way that matters. A key map is never empty and
    //! [`key_at`](auris_core::harmony::KeyMap::key_at) always answers; a chord map may be empty and
    //! [`numeral_at`](auris_core::harmony::ChordMap::numeral_at) may answer `None`. A song nobody
    //! has written chords into has no chords, and putting an imaginary `I` at tick 0 to make the
    //! lookup total would be a lie the composer would then go and obey.
    //!
    //! # Numerals, so that a key change means something
    //!
    //! A span stores a [`Numeral`](auris_core::theory::numeral::Numeral) — `IVmaj7` — and not a
    //! [`Chord`](auris_core::theory::chord::Chord). Transposing the key then transposes the
    //! progression, and a modulation halfway through a section reharmonises the rest of it without
    //! a single span being touched. Storing the sounding chord would make both of those into
    //! rewrites.
    //!
    //! That decision has a sharp edge in the file format.
    //! [`Numeral`](auris_core::theory::numeral::Numeral) is stored as the text a musician writes,
    //! but *not* its [`Display`](std::fmt::Display) form: `Quality::Major`'s suffix is empty and
    //! `Quality::Dominant7`'s is `7`, so `IM` would print as `I` and a forced dominant would print
    //! as the extension `7`, and both would read back as something else.
    //! [`Numeral::to_text`](auris_core::theory::numeral::Numeral::to_text) writes the unambiguous
    //! spelling. Without it a chord the user spelled out would come back from a save as a chord the
    //! composer is free to rewrite.
    //!
    //! # Ticks, built from bars
    //!
    //! Positions are [`Ticks`](auris_core::time::Ticks), like every other position in the
    //! document, because a stored bar number changes meaning the moment the time signature is
    //! edited — notes would stay where they sound while chords slid elsewhere. Bars are how a
    //! position is *built*: [`SignatureMap::position`](auris_core::time::SignatureMap::position)
    //! takes a bar and a fractional beat, so several chords in one bar and a chord on an off-beat
    //! are both sayable, and nothing hands out a bare tick.
    //!
    //! A [`Chart`](auris_core::theory::chart::Chart) — the named progressions like `@axis` — is a
    //! tool that stamps spans, never a thing that is stored. Storing the chart would leave the
    //! timeline uneditable: changing one chord of bar six would mean editing a pattern that also
    //! governs bars two and ten.
    //!
    //! A quoted chart follows its **chords** rather than its degrees. Each catalogue entry says
    //! which mode it was written in, and
    //! [`Chart::spelled_in`](auris_core::theory::chart::Chart::spelled_in) reads it against the
    //! relative key when the music is in the other one — so 丸サ進行 asked for in C minor is
    //! Abmaj7, G7, Cm7, Eb7, the loop centred where the piece is, and not its degrees read
    //! against an aeolian scale. That is the same principle as never recolouring a quotation:
    //! the whole value of naming a progression is that it comes out sounding like itself. A
    //! chart somebody wrote out by hand declares no mode and is taken at face value.
    //!
    //! An unwritten song chart (`chords = "?"`, or the progression picker's automatic choice)
    //! is composed for the section's full bar count. Short phrases shape the arrivals without
    //! turning a long section into repetitions of an eight-bar loop. Sections sharing a chart
    //! name and length share its invention; a different length gets its own phrase boundaries.
    //! Generation selects complete four-chord phrases in the chosen mode, compresses them for
    //! shorter phrases, and brings the opening phrase back every other phrase. Energy and tension
    //! may add ii before V in major or iv before V in minor, sharing one bar. The seed makes
    //! these choices repeatable within a build. Explicit charts keep their written harmonic rhythm.
    //!
    //! # Clips that write themselves
    //!
    //! The read-only `suggest_harmony` command collects a bounded authored melody passage,
    //! including clip windows and loops, and delegates musical search to
    //! [`auris_compose::harmony_suggestions`]. Duration and metric salience support colour;
    //! suspensions and diminished chords require resolving successors. Mood adjusts costs,
    //! never a complexity quota or the declared key. A plain comparison always remains.
    //! Reports contain per-bar evidence, a content revision and literal harmony objects for
    //! explicit acceptance through `accompaniment`; neither notes nor metadata change during
    //! suggestion. Performed transforms and audio are not evidence for this symbolic search.
    //!
    //! The shared agent `accompaniment` command keeps explicit foreground clip IDs protected
    //! while generating backing on existing tracks, using the same phrase writer as the editor.
    //! It also accepts explicit generated backing clip IDs and an optional bounded harmony
    //! replacement: only those clips are rewritten, and their IDs, seeds, recipe controls,
    //! authored curves and performance stacks survive. Hand-edited and frozen targets are refused.
    //! A detached [`accompaniment::Job`](crate::accompaniment::Job) prepares a project snapshot;
    //! the owner checks document identity, numeric/content revisions, folder and cancellation
    //! before applying the complete result as one Undo. Saved execution uses the same worker
    //! protocol and checkpointed save. No implicit regeneration follows an ordinary harmony edit.
    //! `docs/agent-accompaniment.md` describes the bounded request and response contract.
    //!
    //! A [`MidiClip`](auris_core::MidiClip) may carry a
    //! [`ClipRecipe`](auris_core::ClipRecipe): a preset, a seed and a few dials saying how the
    //! notes in it were written. Melodic presets read the harmony underneath; drum presets read
    //! the clip's meter, length and groove and can generate on an empty timeline without adding
    //! chords to the document. It can then be written again — after
    //! the chords move, or with a different feel, or simply as another take —
    //! and [`freeze_clip`](crate::Session::freeze_clip) drops the recipe when one of the takes
    //! turns out to be the keeper.
    //!
    //! Generation is a property of a clip on a melodic or drum track. Both retain the same
    //! stored note representation and playback path; their track kind selects the editor and
    //! the applicable presets. Freezing keeps the notes and the track kind while removing the
    //! recipe. A generated drum clip therefore remains a drum clip after it is frozen.
    //!
    //! [`Session::generate_clip_here`](crate::Session::generate_clip_here) places a phrase in
    //! the free interval containing the pointer on the target track. A bounded, named section
    //! supplies the extent, with the final section ending at the project's last clip when it
    //! extends beyond the pointer. Otherwise it uses up to four bars from the pointer's bar,
    //! bounded by section changes. Neighbouring clips trim either edge, and an occupied position is
    //! refused. These resolved edges are preserved even between grid lines.
    //! The live agent's `generate_phrase` command uses [`Session::generate_clip`](crate::Session::generate_clip)
    //! with an explicit bar range, part and seed. It adds stored notes and a recipe as one Undo
    //! step in the open document. A drum part's intensity follows the section most of the range
    //! lies in — a verse softer, a chorus harder, the last of several choruses hardest, at the
    //! levels the composer gives sections of those names — because drums generated at one level
    //! are what the arrangement check reports as a chorus struck no harder than the verse. Its
    //! settings name the groove, fill and other recipe controls the part's writer reads; one it
    //! does not read is left out and reported, and a
    //! drum part whose roles are all unassigned is refused rather than written empty. The shared live catalog exposes it to native model APIs,
    //! Codex and Claude Code with the same edit permissions; melodic parts require existing
    //! harmony in the selected range.
    //!
    //! # The score does not change; the performer does
    //!
    //! What the recipe promises — and what it deliberately does not — is one contract in three
    //! clauses, and it is the contract for every derived layer in Auris, not just this one.
    //!
    //! **Within one build, everything is deterministic.** The notes are stored, not recomputed
    //! on load, so a project plays and exports without the composer running at all; and every
    //! random choice is drawn from a seed the file carries, so the same file is the same piece
    //! on every open. This clause is absolute — it is also what makes the measurements in
    //! `docs/evaluation.md` mean anything.
    //!
    //! **Across builds, the text is immutable and the performance may drift.** What a saved file
    //! guarantees forever is what was written down: the notes somebody typed, edited or froze.
    //! Everything that *performs* that text — the instruments, the effects, and the composer when
    //! it is asked to write again — is code, and code improves. A seed therefore names a take
    //! within a build, not an archival format: regenerating under a newer composer is a redraw
    //! in the current style, not a reproduction of the old take, and the old take cannot be
    //! re-derived once replaced. Old composers are never kept around to run old recipes — that
    //! would be a museum of every writer ever shipped, bugs preserved — because the protection
    //! for a keeper is [`freeze_clip`](crate::Session::freeze_clip), which already exists and
    //! costs nothing.
    //!
    //! **Nothing rewrites a clip implicitly.** Regeneration is a command aimed at the clip: the
    //! button, or the resize that must write the phrase again because stretching a recipe means
    //! writing it again. Nothing rewrites a clip because something *nearby* changed, which is
    //! what makes it safe to edit a generated clip by hand — and why contrast between a verse
    //! and a chorus is two clips with two sets of dials rather than a notion of song form that
    //! the document would otherwise have to carry. Safe, and *seen*: every write stamps a
    //! digest of the text into the recipe ([`ClipRecipe::text_digest`](auris_core::ClipRecipe)),
    //! so a clip whose notes have drifted from it —
    //! [`clip_hand_edited`](crate::Session::clip_hand_edited) — says so on its own panel, before
    //! the button that would replace the edits rather than after. A warning, never a gate.
    //!
    //! The contract repeats at every layer. A recipe is text that the writers perform; a
    //! stored note is text that the instruments and effects perform. The left side is saved
    //! verbatim and outlives every update, and the right side is allowed to get better.
    //!
    //! # Performed, not rewritten
    //!
    //! The contract's performer has a note-domain half. A clip — played or written, recipe or
    //! none — may carry [`NoteTransform`](auris_core::NoteTransform)s: swing, gate, interpretation,
    //! strum, ghost, expression, pedal and pitch performance, applied in order as
    //! [`sounding_notes`](auris_core::MidiClip::sounding_notes) answers. The renderer and the
    //! MIDI writer both ask that one question, so what exports is what plays. The MIDI editors'
    //! Source tab edits the stored text by itself. The Overlay tab edits the same stored notes with
    //! the performed notes added faintly for direct comparison, while the read-only Performance tab
    //! shows that result by itself, including each loop pass. Both performed views refresh during
    //! parameter gestures. A document revision invalidates the preview cache, including on undo and
    //! redo.
    //! The live agent reads this layer with `inspect_performance` and applies presets or typed,
    //! partial `set_performance` edits across one clip, a track, a list of clips, or a batch of
    //! targets in one Undo transaction. Unspecified controls, stage order, seeds, stored notes,
    //! recipes and authored curves are retained. Explicit stage-family resets remain
    //! non-destructive. An optional named drum writer scopes changes inside its `ForDrumVoice`
    //! stage; other writers and global stages are preserved. Validation precedes the Undo
    //! transaction, and identical retries record no step. Native model APIs, Codex and Claude Code
    //! expose the same typed commands and permissions.
    //! Inspection also measures the first performed pass. Note-event diagnostics explain
    //! whether strum offsets attacks, and bounded pitch diagnostics compare rendered control
    //! curves with only that gesture disabled while retaining authored curves and other gestures.
    //! An incomplete measurement remains unknown; a changed curve is not proof that an external
    //! instrument responds. Agents independently read back the measured effect and compare the
    //! same audio range before claiming an audible change. These diagnostics never bake
    //! performance into the score.
    //!
    //! A stack has eight stage families, and most are answered the same way for every part of one
    //! kind, so there are **presets**: a named stack filed under an instrument family
    //! ([`PerformancePreset`](auris_core::PerformancePreset)). The built-ins are a catalogue in
    //! `auris-core`; user presets saved from the panel live in one file in the configuration
    //! directory ([`PerformancePresetBook`](crate::performance_presets::PerformancePresetBook))
    //! shared by every project. Applying one
    //! ([`apply_performance_preset`](crate::Session::apply_performance_preset) or
    //! `set_performance` with `preset`) *copies* its stages into the clip, reseeded as that clip's
    //! own take, in one undo step; the clip keeps no link to the preset, so a document stays
    //! portable and a preset edited later rewrites no song — the same reason a kept chord
    //! progression is copied rather than quoted. No built-in swings, because swing is the song's
    //! decision rather than one part's.
    //!
    //! A writer installs its own stack as it writes; notes typed by hand, by a person or an agent,
    //! arrive with none and play exactly on the grid. The panel offers a
    //! [`suggested_preset`](crate::performance_presets::suggested_preset) read off the instrument
    //! and the clip's shape, and the agent's arrangement instructions ask it to give every part it
    //! wrote a starting feel. Nothing applies one unasked.
    //!
    //! Every wander draws from a seed
    //! the transform stores, through the same named streams the composer draws from
    //! ([`auris_core::rng`]), and it draws per loop pass — a repeated bar is loose differently
    //! each time around, which is the one thing baking the wobble into the notes could never do.
    //!
    //! Articulation is phrase-aware: [`performed_notes`](auris_core::performed_notes) sees
    //! simultaneous chords and the spaces between them. Inserted ghost notes carry no copied
    //! lyrics; they are note events, so their timbre still comes from the selected instrument.
    //! [`Interpretation`](auris_core::Interpretation) combines melodic contour, chord voicing
    //! balance and phrase articulation in one score-reading stage.
    //! [`GhostNotes`](auris_core::GhostNotes) separates placement, probability, velocity and
    //! duration. Its seed addresses positions, so changing loudness does not reroll placement.
    //! A target pitch scopes the source and collision checks; rest protection preserves
    //! phrase endings and long gaps.
    //! [`Strum`](auris_core::Strum) can advance its alternating hand on a continuous eighth-
    //! or sixteenth-note clock, including rests. It supports partial upper-pitch upstrokes
    //! and lower-pitch downstroke accents. Skipped strings retain optional source slots
    //! through scoped stages; playback flattens them and freezing uses their positions to
    //! preserve hidden text and source mapping. Zero velocity still means the softest note.
    //! [`Expression`](auris_core::Expression) separates timing and velocity wander, adds a
    //! phrase arch, signed beat accents and millisecond pocket delay, and blends private motion
    //! with a group-addressed absolute-timeline gesture. The shared gesture uses the 120 BPM beat
    //! scale so clips starting under different tempo segments agree; private timing retains
    //! milliseconds.
    //! [`PitchPerformance`](auris_core::PitchPerformance) is a derived channel bend and brightness
    //! stage for monophonic instrument clips. It is sampled after the note stages in elapsed
    //! seconds, added to the authored bend, and reset at gaps and pass ends. Connections meet at
    //! the two notes' midpoint, replacing conflicting scoop/fall gestures on connected ends.
    //! Overlapping and short notes are excluded because channel bend cannot distinguish voices.
    //! `MidiClip::performance_curves` and `sounding_performance_curve_events` are shared by
    //! the scheduler, MIDI writer and read-only preview. Freezing materialises the first
    //! pass's combined bend, sustain and brightness curves along with its notes; source curves
    //! remain untouched otherwise.
    //!
    //! Playback and MIDI export use [`sounding_notes_with_meter`](auris_core::MidiClip::sounding_notes_with_meter)
    //! with the project signature map: the ghost grid starts at each bar line,
    //! even across meter changes or when a clip starts off the grid. Preparation allocates the performed phrase
    //! off the audio thread. Humanisation mixes smooth four-beat and one-beat random gestures
    //! with a smaller independent residual; timing and velocity have separate named streams.
    //! Nearby notes therefore share a tendency, while seed and loop pass retain reproducibility.
    //!
    //! Generated clips perform through the same stack. The writers put their text on the grid —
    //! swing excepted, which the groove decides and the writers keep — and the feel arrives as
    //! transforms on the clip: the wander per pitched part, the lean its role table says (the
    //! hat pushes, the snare lays back), nothing at all on a kick that keeps the time. `auris_compose::perform` is that table. A recipe therefore carries no
    //! `humanize` dial any more: how loosely a clip is played is its stack's business, one
    //! panel edits it, and writing the text again — regenerate, another take, a dial on the
    //! recipe — leaves the stack alone save for the wander's seed, which follows the take so
    //! one number keeps naming both.
    //!
    //! A recipe's `style` names an `auris_compose::PerformanceStyle`, the musical vocabulary the
    //! writers choose figures from. Guitar strokes, quiet ghost pickups and solo pitch gestures
    //! remain clip transforms; they never enter the writers or their note digests.
    //! Retaking updates inherited ghost/expression seeds without replacing edited controls or
    //! ensemble groups. Singing melody parts keep the singer's separate ornament pipeline.
    //!
    //! The independent `writing_style` field selects the written vocabulary: phrase span,
    //! melodic moves, bass figures, comping rhythm and lyric rhythm. It uses the same palette
    //! names but is stored in `ClipRecipe::style` for regeneration. Changing only `performance`
    //! still cannot alter the score. Presets select both fields.
    //!
    //! [`set_clip_transforms`](crate::Session::set_clip_transforms) replaces the stack whole,
    //! and [`freeze_clip_transforms`](crate::Session::freeze_clip_transforms) is the recipe's
    //! trade again: the performance is written into the text and stops being derived from
    //! anything — including the pass, so a frozen loop rehearses its first pass forever. The
    //! transform arithmetic lives in `auris-core` beside the document, and carries the same
    //! duty every effect carries: changing how it sounds changes saved pieces, so its numbers
    //! are pinned by tests and re-measured when they move.
    //!
    //! A [`Glissando`](auris_core::Glissando) sits between the two halves. It is text — a line
    //! through time and pitch, and the pitch classes it may strike — and moves, copies, splits and
    //! joins with its clip the way a note does. The run it stands for is never stored:
    //! [`source_notes`](auris_core::MidiClip::source_notes) produces it beside the playable written
    //! notes, after them so freezing still reads the first slots as the notes they came from, and
    //! the stack performs both. Readers that ask what was *written* — the linter, the analyses —
    //! keep reading [`playable_notes`](auris_core::MidiClip::playable_notes) and see the line, not
    //! a hundred notes nobody typed. [`bake_glissando`](crate::Session::bake_glissando) writes one
    //! run out; freezing the stack writes them all, since a line left beside its frozen run would
    //! strike it twice. Runs are refused on drum and singer tracks, whose notes are not a scale.
    //! Agents reach the lines through `edit_glissando`, whose points are song bar and beat like
    //! `edit_notes`; because `read_notes` reports what was written, a run shows there only once
    //! it is baked.
    //!
    //! # Hearing it before anything plays it
    //!
    //! Writing the chords first is the workflow the lane exists for, and until this the result was
    //! silent until a part had been generated from it — structure first, but confirmation last.
    //! [`harmony_voicing`](crate::Session::harmony_voicing) answers with the pitches to sound at a
    //! position and [`audition_track`](crate::Session::audition_track) finds somebody's instrument
    //! to sound them on, because harmony belongs to the timeline and owns none.
    //!
    //! The voicing is deliberately not a part's.
    //! [`voice_for_audition`](crate::Session::voice_for_audition) puts the body
    //! around middle C and the bass an octave and a half under it, every time, so that a slash
    //! chord is audibly a slash chord and consecutive chords are comparable. A part instead has a
    //! register to keep, neighbours to stay clear of and a previous chord to lead from — all of
    //! which make it *better music* and a *worse answer* to "what did I just write down".
    //!
    //! # Two grids, and editing through the chord rather than at it
    //!
    //! Harmony is written coarser than notes are. Everything that writes it rounds through
    //! [`snap_harmony`](crate::Session::snap_harmony), which is the beat — or the editing grid
    //! where that is coarser, since somebody who set the grid to a bar asked for whole bars. A
    //! sixteenth is the right resolution for placing a hi-hat and the wrong one for placing a
    //! chord: at a normal zoom the two are three pixels apart, and nobody aiming at bar five means
    //! bar five and a sixteenth.
    //!
    //! Editing runs the other way. A chord occupies everything from where it starts to the next
    //! change, so [`remove_chord`](crate::Session::remove_chord),
    //! [`move_chord`](crate::Session::move_chord) and
    //! [`remove_key`](crate::Session::remove_key) resolve their argument through
    //! [`change_at`](auris_core::harmony::ChordMap::change_at) — the change *in force* there —
    //! rather than by rounding it. Rounding would be wrong twice over: the chord being edited
    //! almost never starts under the pointer, and a stamped progression divides each bar
    //! musically, so three chords in a bar of 4/4 sit on thirds of it and no editing grid can name
    //! them at all.
}

pub mod platforms {
    //! Where macOS and Windows differ, and the rules that keep both alive.
    //!
    //! Both run the desktop application and CI builds the whole workspace on both. Development
    //! happens on macOS, so the Windows-only paths are the ones that rot. Four rules keep them
    //! honest, and one place deliberately breaks with both platforms' conventions at once.
    //!
    //! # Never name a platform key
    //!
    //! gpui's `Modifiers::platform` is ⌘ on macOS and the *Windows key* on Windows, which the
    //! shell claims first. Read `Modifiers::secondary()`, and write `secondary-` in a keystroke,
    //! never `cmd-`. A default written as `cmd-s` binds the Windows key from a Mac and the command
    //! silently stops existing.
    //!
    //! # The keystroke a user sees is not the keystroke that is stored
    //!
    //! `secondary-s` is what is stored. One function turns it into what the keyboard actually
    //! reports, for comparing; another turns it into ⌘S or Ctrl+S, for reading. Three forms, and
    //! mixing them up produces a binding that works until someone looks at it.
    //!
    //! # Decide with `cfg!`, not `#[cfg]`
    //!
    //! Wherever it is a *choice* rather than an API that exists on only one platform, both arms
    //! then compile and their tests run everywhere. That is the only reason the Windows menu bar
    //! can be checked from a Mac.
    //!
    //! # Windows sets no locale variables
    //!
    //! [`Language::from_system`](auris_i18n::Language::from_system) asks the operating system
    //! after the locale variables, which is what makes a Japanese Windows install come up in
    //! Japanese; reading `LANG` alone would leave it in English.
    //!
    //! # What differs at runtime
    //!
    //! | | macOS | Windows |
    //! | --- | --- | --- |
    //! | Menu bar | drawn by the system | drawn inside the window |
    //! | Command modifier | ⌘ | Ctrl |
    //! | Audio | CoreAudio | WASAPI |
    //! | Window | Metal | DirectX |
    //! | `auris-gpu` | Metal | Vulkan |
    //!
    //! The menu is one table rendered two ways, so a command added to it reaches both platforms
    //! without being written twice and drifting.
    //!
    //! macOS builds require 13.4 or later, matching the shipped Core ML ONNX Runtime library.
    //! Cargo's deployment target and the application bundle declare the same floor. Native
    //! termination requests (including Dock Quit) are cancelled before GPUI's irrevocable quit
    //! notification, then routed through the desktop's ordinary Save/Discard/Cancel guard.
    //!
    //! [`auris_gpu`] uses wgpu's Metal and Vulkan backends. It is optional analysis that steps
    //! aside when no backend is present, so a machine without Vulkan still works — everything
    //! simply runs on the CPU.
    //!
    //! # One configuration directory, and it is not the platform's
    //!
    //! [`config_dir`](crate::config_dir) answers `~/.config/auris-studio` on macOS and on Windows
    //! as well as on Linux, rather than `~/Library/Application Support` and `%APPDATA%`.
    //! Six files live there — `settings.json`, `progressions.json` and `soundfonts.json` from this crate,
    //! `keymap.json`, `appearance.json` and `layout.json` from the desktop frontend — and they
    //! are small, hand-editable and worth version controlling. The people who do that keep a
    //! dotfiles repository checked out over `~/.config`, and a file in `%APPDATA%` cannot join
    //! it.
    //!
    //! It is the one rule above inverted on purpose, so it is worth being explicit about the
    //! trade: the platform convention buys migration by an OS installer and a location a support
    //! page can name, and neither is worth as much here as being able to carry a keymap between
    //! two machines by cloning a repository. `AURIS_CONFIG_DIR` names the directory outright and
    //! `XDG_CONFIG_HOME` moves its parent, for a setup that has already relocated one.
    //!
}

#[cfg(test)]
mod tests {
    /// What this module actually says, as one line of prose.
    ///
    /// The doc lines alone rather than the whole source, because a test asking whether the guide
    /// names a file would otherwise be answered by the name written in the test. Joined with a
    /// space rather than kept as lines, so that rewrapping a paragraph — which is an edit to how
    /// it reads and not to what it claims — cannot fail this.
    fn account() -> String {
        include_str!("guide.rs")
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("//!"))
            .map(str::trim)
            .collect::<Vec<&str>>()
            .join(" ")
    }

    /// The account of the configuration directory has to name every file that turns up in it.
    ///
    #[test]
    fn every_configuration_file_is_named_in_the_account_of_the_directory() {
        let account = account();

        // The catalogs this account names, asked of the code rather than written out again.
        for path in [
            crate::Settings::path(),
            crate::progressions::ProgressionBook::path(),
            crate::SessionOptions::default().soundfont_library.unwrap(),
        ] {
            let name = path
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .expect("a configuration file has a name");
            assert!(
                account.contains(name),
                "{name} is written into the configuration directory and the guide does not say so"
            );
        }

        // And the three the desktop frontend writes. Spelled out rather than asked for, because
        // `auris-gpui` sits above this crate and nothing here may name it — which is also why the
        // guide is where the whole list lives.
        for name in ["keymap.json", "appearance.json", "layout.json"] {
            assert!(
                account.contains(name),
                "{name} is written into the configuration directory and the guide does not say so"
            );
        }

        assert!(
            account.contains("Six files live there"),
            "the count and the list are one claim, so they have to move together"
        );
    }
}
