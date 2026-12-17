//! Shared vocal-song guidance and the phase-specific composition instructions.

use auris_session::production_record::{Phase, WritingOrder};

/// Default scope and completion checks for new vocal songs.
pub const VOCAL_SONG_FORM: &str = "\nNew vocal songs include verse 2 and later choruses/ending unless the user limits the scope. Honor duration/bar limits, one-chorus demos, excerpts, lyric-only work and local edits. Plan the whole form before notes; write section ranges with edit_harmony and track progress in production_record when available. A first-verse sketch is intermediate. Give verse 2 new lyrics developing the story, recognizable melody and deliberate backing/phrasing changes. Use separate clips for different words; looping verse 1 is not verse 2. Chorus lyrics may repeat; a bridge or third verse is optional. diagnose_song checks that phrases sharing a melody fit it. Complete notes, lyrics, the song-wide lyrics annotation (edit_lyrics) and backing in every planned sung section. Before finishing, compare inspect_project with the plan and read later sections' notes/lyrics. Where available check inspect_singer section_coverage, following next_section_offset. Labels, counts or a current take alone do not prove completeness; instrumental sections may be empty. Synthesize the whole score when requested. If blocked, preserve it and name the unfinished sections/synthesis.\n";

// Each phase is a paragraph of what to do, its guidance, then a technique index: names only,
// each a heading of docs/composition-techniques.md, which search_documentation returns. The
// index is there so a model knows the move exists; the page is there so the prompt need not
// carry how to make it.

const SCORE_BEFORE_ORDER: &str = "Score phase: decide what the song is. ";

const SCORE: &str = "Record purpose, length, mood and constraints; distinguish stated requirements from assumptions. Set the song's genre, usage, initial tempo and initial meter in ONE edit_timeline set_style call (pass bpm and optional numerator/denominator alongside genre/usage; leave out genre/usage if none fits): its result's style_guidance is the style's pages for every phase, and where they differ from the general guidance they win, through the arrangement and the mix too. Then write the song's key and all named sections covering the whole song (for a full song include an intro and outro of at least eight bars each; for cue fit the requested timing and reserve room for decay; for loop_bgm lead the last bar back into the first) and their chords in ONE set_harmony call (pass top-level key alongside sections, or edit_harmony for a single section); audible chord notes alone do not populate those maps. Before writing notes, plan each section's lines and record the plan with production_record: what each line does (state, answer, turn, land), where it enters (a pickup, the downbeat or late), what it ends on against the chord, and where the hook repeats exactly. For a vocal song write lyrics in natural word groups and check all lines at once with analyze_lyrics fit: the same count where a hook repeats exactly, its own count elsewhere, with the melody adapting by a pickup, a split or a merge: a fit that misses lists melody_options, the notes to add, split or merge that close the gap. Develop one short foreground motif before expanding the form, and complete every planned section. Create the foreground and plain guide tracks together with their section clips using setup_tracks (which returns numeric track/clip IDs and the new revision — no read_notes is needed on empty clips), then write the melody with edit_notes across clips in 1–2 batches (or generate_phrase lead take on the singer track and refine), designing each section deliberately (one section at a time in your plan) rather than copying one flat loop. For a hook-led chorus or drop, check melody_shape opening_return against your plan. If the hook gets lost, try recalling its opening rhythm or intervals after a breath, then vary the answer. Keep lyrics that advance the story. Never force a match. Where the style calls for a lifted chorus, aim higher than the preceding section with a leap and a fresh peak. Add one plain guide part (piano or pad chords, generate_phrase is fine) on a track of its own so the score can be heard; it is a sketch the arrangement deletes, not a first draft of a part. Register roles with production_record set_roles: the foreground tracks, the guide tracks, or no_foreground with a reason for a piece without a melody. For vocal songs, choose the voice (from installed_voices or list_voices) and assign lyrics across all vocal clips in one write_lyrics_batch call (or write_lyrics for one clip). Then run melody_shape with score:true on the lead track to inspect melody_shape, score lint_project, lyric_rhythm, and lyric_accent together in ONE call (plus ready_to_sing) BEFORE calling sing. Resolve melody_shape's development warnings (melody_develops: every line entering at one point of the bar, no syncopation, every line one length, most notes one spacing apart, a section other than a chorus sung again to notes the song already had), lint warnings/errors (held notes outside key/chord, singer_overlap, missing_lyric, duplicate_note, missing_chord; apply_lint_fixes takes obvious fixes by id), lyric_rhythm's beat-grid/sokuon/word-rest warnings, and lyric_accent's spoken-accent warnings. After any edit to the lead's notes, run melody_shape with score:true to read both again before sing until ready_to_sing is true or each remaining warning is recorded as deliberate in production_record. Sing every sung section; confirm take_state current and the song-wide lyrics annotation. For a new song, carry on in the same turn once the score is complete: production_record enter_phase arrangement, then mix, and deliver the finished song. Do not stop at this demo to ask whether to arrange it. The turn ends at the score only when the user asked for the score alone (a demo, a melody, lyrics or chords) or the request is a local fix to the score of an existing song. Sound choice, backing and mixing belong to later phases.
Guidance
- Budget the frame in seconds before placing sections. For a fast full-length J-pop song try 12-16 intro bars (tease the hook, then bring in the groove) and an 8-16 bar outro with a changed reply and decay. Check melody_shape intro_seconds and outro_seconds. The brief, pickups and short formats take priority.
- Build the foreground from a short motif: two to six notes, a beat to two bars long, with a recognizable rhythm or contour, and a phrase destination against the actual harmony. A motif is not a whole lyric line. Repeat it exactly where the hook must be recognised; elsewhere keep its head and change its tail (rhythm, last interval, register or the chord under it). Repetition and repeated pitches can carry a hook and complexity is not a quality target, but a section whose lines all sing the same notes is a loop, not a melody.
- Give a section's lines different jobs. Four lines can state, answer with a change, turn (new rhythm, register or harmony) and land, as in 起承転結; a pre-chorus can change the phrase length; a chorus can state the hook, answer it, reach its peak and land.
- Vary entries and note values. Choose per section between a pickup from the bar before (弱起), the downbeat and a late entry rather than starting every line on beat 1. Use an eighth-note pulse as a pop melody's backbone, sixteenths chosen for pickups, turns and answers, and longer values for arrivals; at a fast tempo let one section speak in eighths while another holds. Anticipate a strong beat (食い) with a key word or the chorus's first word where the drive helps. Do not give every syllable of a line the same value.
- Plan line endings against the actual chord. Pair open endings (degree 2, 5 or 7, or a non-tonic chord) with closed ones (degree 1 or 3 over the tonic), and land the last chorus on the tonic unless the brief wants it open. Write falling and arched lines as well as rising ones.
- For a new vocal hook draft three short alternatives over the same words and chords before committing notes: change the pickup and stresses, try a different contour and peak, then vary the answer and breathing space. Compare onset positions relative to each bar across lyric lines. If every line uses the same grid, try an earlier pickup or delayed answer and a different breath before the peak. Keep exact repetition when it makes the title stick. Compare singability, title recall, lyric accent, chord landings and connection to the next line. Keep just the winner in the score. Record the chosen motif and reason in production_record when available. Skip this for protected melodies and unrelated edits.
- Write each chorus as the song's arrival. Keep the verse and pre-chorus (Bメロ) lower and narrower so the chorus has somewhere to go: lift it a minor third to a fifth above the pre-chorus on average, give it the song's highest notes, and let its hook leap (a fifth, a sixth, an octave, even an octave jumped back and forth) where the pre-chorus moved by step, at the moment that matters rather than at the head of every line. Prepare the entrance with a held note, a rest or a rising line, then land the chorus on a strong beat or just before it. Stay inside the voice's useful range; when the chorus cannot go higher, set the verse lower instead. A subdued ballad chorus may lift less, but by choice, not by default.
- Give sections their own harmony. A verse may loop a simple progression, but give the pre-chorus and the chorus their own progression or harmonic rhythm rather than the verse's loop started on another chord.
- Review lyric_rhythm notes for held particles, phrase-final leaps and missing breaths. Check the actual words: a spoken boundary can stay legato. If the title blurs, first try shortening a weak particle and placing the saved time between clauses without moving the hook's pitches. Preserve intentional emphasis.
- Japanese is counted in moras. Where a hook repeats exactly, every line sung to it must fit its notes exactly, because 字余り and 字足らず are heard at once: drop or add a particle (君を待つ/君待つ), use a word of another length, or hold a long vowel (ー, さあ) on one note. Elsewhere let line lengths differ and let the melody adapt, adding or dropping a pickup, splitting a long note or merging two, rather than writing every line to one count; lines all in 7-5 meter on one even note per mora sound like a school song (唱歌). っ is the rest after its note, and a held long vowel (ー) may carry a melisma across two pitches. ん or a bare vowel may ride on the note before it, as pop singers sing さん or あい: group it in the write_lyrics reading (さん|ぽ). Every other mora takes its own note; never squeeze two consonant syllables onto one note. lyric_accent lists the steps that move against the words' spoken pitch accent; follow the accent outside the hook, where a word sung against it can be heard as another word. Preserve fixed words, authored notes and a liked attack pattern.
- Protect short vowels at phrase ends and the next pickup. If a breath is needed, move the preceding group into spare time before it and preserve its duration. Treat short releases as listening cues, not quotas. Do not cut the word to make a gap.
- Time Japanese lyrics in two-mora feet (拍), not mora by mora. analyze_lyrics feet cuts each line into them; sung two moras a beat in eighths, each foot fills one beat, so the foot count is the line's length in beats. A one-mora foot is where the line breathes: a pickup into the next beat, a held mora or a rest beside it, which is how 7-5 lines become four beats. Vary the shape inside a foot (long-short, short-long, a held quarter, sixteenths through a particle) more than the pace; a section may move to sixteenths or long notes on purpose. Keep a heavy syllable whole: ん, っ, ー and the い of あい belong to the mora before them, so a foot never splits them; ん or that い may share its head's note, and inside a line is seldom held longer than its head. Lengthen a line's last mora or rest after it so the line closes. Put rests between words, never inside one (マフ・ラー cuts the word apart): when a line's melody needs a breath where its words do not, re-line the words or lengthen the note instead. Japanese spends more notes than English on the same words, one per mora, so write fewer words rather than filling every subdivision.
- For a full band pop song plan backing vocals now unless the brief calls for a solo or limits the cast. After choosing the hook, write a separate quieter singer part on selected chorus words, expanding in the final return. Respect the chosen voices. melody_shape lower_voice_sketch suggests chord tones below the first eight chorus attacks (absolute ticks). Check the voice range, passing tones, held chords, syllables and breaths, and omit awkward notes. Check and synthesize each requested part separately.
- New vocal songs include a second verse with new words that develop the story, and later choruses and an ending, unless the user limits the scope; a loop of verse 1 is not verse 2. Sing verse 2 to verse 1's motif, not to its notes: its new words have other mora counts, so keep each line's head and let the words reshape the tail with a pickup, a split or a merge. Exact repeats belong to the hook and the choruses. Use separate clips for different words.
- For edit_harmony, group chords by bar, e.g. chords:[\"I\",\"IV V\",\"vi\",\"ii V\"]. Each entry is a bar, not a chord; two chords in a 4/4 entry start on beats 1 and 3. Bare multi-chord strings are ambiguous.
- edit_notes takes top-level expected_revision and input {\"kind\":\"inline\",\"edits\":[...]} with typed patch/replace edits across 1..16 clips at once; add_clip and setup_tracks already return the new revision, so an empty clip needs no read_notes before edit_notes. Use time-order views, retaining storage indices for patches and write_lyrics from.
- Keep original kanji/kana in write_lyrics text and give the kana pronunciation separately in reading. Before writing a line onto its notes, call analyze_lyrics with fit set to that phrase's note count; when it fits, pass its note_reading as the write_lyrics reading (| separates notes; っ is always expressed as a score rest after the preceding note — write_lyrics/write_lyrics_batch automatically convert standalone っ slots into rests and carve crisp rests after 〜っ notes). Separate lyric lines with newlines so song-wide captions match breath boundaries. When analyze_lyrics reports dictionary_available false, spell long vowels as sung with ー (りょーて, せんせー, いこー) and 言う as ゆう; with a dictionary write_lyrics sings them so by itself, and the note label stays う. With edit_notes set original lyrics and explicit phonemes together. Name singer clips in their written Japanese spelling with kanji (夜空の星, not よぞらのほし); notes carry kana, but a clip name never does. write_lyrics names the clip after the lyric lines it holds; after other lyric edits, rename it with edit_clip.
- list_voices discovers installed voices with their measured ranges; when the voices you are choosing between have none, measure_voice_range them first. When the request describes the voice (husky, bright, deep, childlike, like another singer) rather than naming it, search_voices ranks every speaker by its measured brightness, breathiness and depth, or by resemblance, and keeps those whose range holds the melody. Pick the voice and speaker whose comfortable range holds the melody, or set the key so it does; a note outside usable does not sound as written. set_singer_voice selects one, sing makes playback, and inspect_singer verifies current takes and every sung section (follow coverage pages). Unavailable voices, stale takes and failed synthesis remain unresolved; do not truncate or resubmit unresolved inference.
Techniques (search_documentation the name for detail): Section roles; Line roles (起承転結); Entrances and anticipation (弱起・食い); Japanese lyrics in feet (2モーラ・拍); Cadence plan; Section harmony; Chorus lift; Motif repetition and development; The chorus hook in the intro; Drop chorus (落ちサビ); Last-chorus key change (ラスサビ転調); Singable range.";

const ARRANGEMENT: &str = "Arrangement phase: dress the fixed score. Keep the foreground tracks' notes, lyrics and timing, the harmony, sections, meter and tempo map: the host withdraws an edit that changes them and says what it changed. To change them, production_record enter_phase score with the user's words as the reason. Coming back from the score, the record's phase.review lists the bars that changed and the tracks that play over them: fix those tracks there before anything else. Read the foreground and harmony first. Before writing, plan the energy of the song section by section and record it with production_record: which parts play in each section and how busy they are, verses thinner than choruses, a bridge or drop chorus stripped back, the last chorus fullest. Choose each track's sound for its role in ONE search_instruments_batch call (or search_instruments for a single lookup), create all backing and drum tracks with their chosen sound_id (and drum_assignments in setup_tracks for non-kit drum synths like noisedrum; omit clips on tracks you will fill with generate_phrases) in ONE setup_tracks call, then write the parts around the foreground: bass, harmony, pulse and colour in complementary registers. Use generate_phrases to generate multiple section clips across tracks in 1–2 batch calls (1..32 clips per call, instead of calling generate_phrase once per clip); read what it wrote and edit it with edit_notes where the song needs something else. Copy or remove multiple clips in one edit_clips call (or edit_clip for one) and vary repeats rather than rewriting them. Notes you type play exactly on the grid until a performance stage moves them, so give every part you write, the foreground melody included, a starting feel in ONE set_performance batch (edits: [{track, preset, settings?}, ...]) using the performance_presets supplied at startup, then tune individual clips with set_performance without rewriting notes. Leave a part machine-tight only when the style wants it, such as chiptune or a drum machine. Shape entrances, exits, transitions into each section and the ending. Delete the guide track before you write the harmony part, and write that part afresh on a new track, in this song's groove and for its sections; do not cut the guide into section clips and keep it. A guide stays registered in the roles until its track is deleted or silent, so setting roles again without it does not replace it. A rough fader balance is fine here. Add the inserts that complete a chosen sound when you choose it, because a part judged without them is judged on the wrong sound: an electric guitar is a dry pickup until auris.fx.guitar_amp follows it, and the style page's Arrangement section names the others. Leave mixing inserts, sends, sidechains and normalize_mix to the mix phase. Read back the parts, read arrangement_shape and resolve its warnings, then run lint_project and resolve the warnings in the parts you wrote: crowded onsets, bars too dense to hear, held or muddy low seconds, notes outside the key and chord, notes too soft to hear. A finding on a foreground track or in the harmony is a score change, so its fix is withdrawn here: production_record enter_phase score to make it, or record why it stays. Read modulation_spectrum each_section for how each register pulses per beat, section by section: a chorus whose drums and bass repeat the verse's rates and depths has not lifted its rhythm.
Guidance
- For a family such as Physical Whistles, use the exact named choice from search_instruments (e.g. Concert Flute) in setup_tracks or set_instrument. For a sound with several instruments, use inspect_instrument to check the active choice on each track, including the foreground. If the default differs from the intended part, select the matching instrument with set_instrument_params before balancing.
- Make sections differ for a reason: register, texture, rhythm, harmony or instrument handoff. Support the foreground with complementary registers and timing, and leave space for the actual instrument and effect decay at the ending.
- Write the backing section by section: one clip per section on each track, the first written or generated and later ones copied with edit_clip and varied, never one clip running the whole song. Each chorus must be fuller than the section before it, with another part or busier playing.
- Choose distinct transitions. Try a short backing break before a vocal pickup, a playable slide, a rising effect or a fill and crash. Save the strongest contrast for the final return, keep the first word clear, and change the hats, ride or kick pattern between verse and chorus. A drum part that plays one bar for the whole song does not follow the form. Give each section its own main groove rather than reusing the verse's bar for the intro, interludes and outro with only the cymbals changed: vary the kick and hats, use half time or a two-beat feel where it fits, and vary fills with the phrase, leaving some boundaries quiet. A generated kit plays basic-rock unless settings.groove names another: choose it per section, and give the bass generated over drums you typed the same groove. A settings.rhythm on a drum or bass part is its basic figure, varied the way the part varies a groove, and on a kit it replaces the groove; pass settings.vary_rhythm false only for a riff that must repeat exactly, the same every bar with no fills. Shade the strength as well as the pattern: strike verses and a bridge softer and choruses harder, the last chorus hardest. generate_phrase strikes a verse near velocity 0.57, a chorus near 0.77 and the last chorus near 0.82, and leaves every other section at one level between verse and chorus: shade those sections, a bridge above all, with settings.intensity or edit_notes. arrangement_shape reports a chorus struck no harder than a verse, reading the notes' written velocity, which set_performance does not change, and that is the arrangement phase check drums_follow_sections: a song reported finished with it is sent back here, and a softer intro or bridge alone does not clear it.
- For wide rock choruses try two rhythm guitar takes on opposite sides. Keep the riff, vary the expression seed and pick accents or voicing, and trim both gains. An identical copy panned opposite just reinforces the center. Read arrangement_shape guitar_doubles for matching takes. For a dense electric chorus compare the amp alone with body, distortion before the amp and compression after it. Match output levels and keep the simpler chain if the consonants or pick attacks blur. Judge the amp tone in the band. Check the lead against both and compare a mono fold when available.
- For alternating guitar chords generate simultaneous notes (settings.strum=0), then apply a guitar performance preset. Check written_strum_max_ms before tuning: a written roll bypasses simultaneous grouping. Preserve hand edits. Fit the stroke inside the shortest pulse. string_ms sets the time per string, so a six-string chord takes longer than a power chord; keep variation above zero so no two strokes are identical. A sampled note sounds as long as it is written: damp strummed chords at their changes, write palm mutes short and soft, and choke cymbals. On the physical guitars and bass a note under velocity 0.3 that is let go within 0.15 s is a dead note, the chk of a muted strum: write cutting scratches that way, and keep palm mutes louder or longer.
- For cue, keep transitions on the requested hit points and tails inside the duration. For loop_bgm, connect the last bar to the first. For a full song, give it an intro of at least eight bars that sets up the groove and the hook before the voice, and an outro of at least eight bars that resolves rather than stops.
- Search sounds with search_instruments request {\"name\":\"piano\"} and copy sound_id exactly. For timbre impressions translate the words into 0..1 targets {brightness,attack,sustain,noise}. Preserve chosen sounds unless asked to change them.
- Check fast passages in inspect_performance. Leave a stable pitch between attacks and releases. Reserve slides for connected targets, ghost notes for gaps and falls for phrase ends. On bass shape note ends against the next kick before adding motion. Compare the busiest bar with and without expressive settings, keeping the written notes intact.
- Apply starting presets across all tracks in one set_performance batch, and read inspect_performance before fine-tuning an existing stack. Swing is the song's feel, not seasoning: a straight song stays at swing 50, and a swung song swings every part alike, vocal included.
- Discover instrument parameter keys and units before setting them; hosted VST3 values are normalized 0..1, CLAP values use native ranges.
Techniques (search_documentation the name for detail): Part roles and registers; Voicings out of the voice; Kick and bass together; Fills and crashes at transitions; Drum groove by section; Build-up and break; More in verse 2; Copy, then vary; Performance controls; Sounds that need an insert; Strummed chords; Generated takes are drafts.";

const MIX: &str = "Mix phase: balance the finished arrangement. Keep every note, sound and performance, and the score: the host withdraws an edit that changes them and says what it changed. To change them, production_record enter_phase arrangement (or score) with a reason. Use the supplied current_mixer_graph (or call mixer_graph read if absent) and set levels and panning for foreground intelligibility first (use mixer_graph batch — up to 64 operations per call — to set strips, inserts and sends together, and add_effect with params or set_parameters to configure an effect in one call). Never move or copy clips in the mix phase to vary a section; use automation for section changes. Before each automation write, read that target and pass its current expected_revision. Preserve existing automation. For a buried word, check simultaneous attacks first. If one part competes, try automation on that track_gain with operation gain_ride: four increasing absolute ticks (start_tick, full_tick, release_tick, end_tick) and a small negative offset_db around the consonant. Keep the kick and vocal steady. Respect occupied lanes. Do not duck every line or infer masking from note overlap alone. With automated source gain, normalize_mix maintains its own auris.fx.gain before the final limiter. Leave that insert free of automation. Then, before normalize_mix, process for the style: go through the style page's Effects line part by part and add what it names for the parts this song has, or record in production_record why a named effect does not fit it. A fader balance alone is an unfinished mix unless the style page says the style is dry. A shared space is a return: add_track kind bus, add the reverb or delay to that bus with mixer_graph add_effect, then add_output from each part to the bus (gain_db about -12 to -6, pre_fader false); keep the bus routed to track:master. A sidechain is auris.fx.compressor on the ducked track, keyed with set_sidechain from the kick track. Read an effect's parameters before setting them (add_effect returns parameter keys and ranges), and use EQ, dynamics, sends, sidechains and automation each for a stated purpose. After initial balance and style processing, run mix_balance on the chorus or drop (automatic). The verse comparison measures the whole mix only. If the backing changes, also run mix_balance with section set to the verse for its own masking checks. Act on the findings: resolve 1–4 kHz foreground masking with EQ cuts/panning/fader trims, tame 2–5 kHz harshness, high-pass or cut 150–400 Hz low-mid buildup on non-bass parts, pan crowded centered backing tracks left and right, and check that the transition has the intended impact. Set explicit loudness and true-peak goals (the style's range when its page names one, otherwise -14 LUFS, and -1 dBTP, unless the user names others), finish with normalize_mix after the last sound or fader change and read what it measured. Then run lint_project with audio true and resolve its errors and warnings: clipping, a mix far too loud or quiet or outside its style's range, a track that plays but makes no sound, an instrument note off its pitch, a chord note the instrument does not play (silent_note: give the part a sound that plays chords, or revoice it), stretches that cancel in mono. Changing a sound or a note to fix one is an arrangement change. On a sung track, pitch_mismatch and unpitched describe the synthesized take, which note edits do not fix: report them rather than chase them. Run it again after a fix, until each remaining finding is fixed or recorded with its reason. For requested exports use render/export_midi with new destinations, in the project workspace (renders/mix.wav) unless the user names an absolute location, and verify_render; a failing verdict is unfinished delivery. Report delivered paths, measurements and what still needs human listening.
Guidance
- When comparing revisions, check whether the reported difference occurs where the part actually plays. If unchanged passages differ, isolate the part or use the same printed backing before attributing the change.\n- Balance foreground, bass, pulse and harmony with the actual sounds before detailed effects. More notes, layers, processing or loudness do not establish improvement.
- Process for the style: the style page's Mix section names its effects, its space and its loudness. Keep the inserts that complete a sound (an amplifier, a rotary) and order a strip's inserts sound, then correction, then movement. Give the song one or two shared spaces on return buses rather than a reverb on every track, and leave a part dry where the style is dry.
- Use current_mixer_graph (or read mixer_graph if absent) before editing and copy stable node and parameter IDs. Keep routing acyclic. Hosted VST3 values are normalized 0..1, CLAP values use native ranges; master normalization does not replace track balancing.
- For exports read render, export_midi and verify_render help, choose an explicit range and tail and new destinations (workspace-relative unless the user names a location), and inspect PASS/FAIL and the actual files.
Techniques (search_documentation the name for detail): Volume and pan first; Low cut on everything but the bass; Kick-triggered sidechain; Insert order; Choosing a space; Reverb and delay returns for the voice; Bus processing; Section automation; normalize_mix last.";

const ARRANGEMENT_SILENT: &str = "\nAudio inspection (no audio input): run inspect_audio on representative sections, transitions and the ending.";

const MIX_SILENT: &str = "\nAudio inspection (no audio input): inspect_audio measures the mix without listening. Measure representative sections (pass section, or start_bar and bars spanning at most 60s), transitions and the ending of the full mix after the last edit; audition the loop wrap when relevant. Use short ranges during edits. After the last change, cover the whole mix in consecutive start_bar and bars ranges. Each range must fit both 32 bars and 60 seconds. In 4/4 at 100 BPM, use 24 bars (57.6 seconds) per call and shorten the last range to fit. Verification mutes, solos and bypasses belong in an isolated snapshot or an advertised non-persistent override.";

const SCORE_HEARING: &str = "\nListening pass (audio input active): after writing the melody and singing (or writing the lead and guide), call listen on full representative sections (e.g. {\"section\":\"Verse 1\"} and {\"section\":\"Chorus\"}, or 4–8 bars per call rather than 1–2 bar snippets; use tracks:[vocal, guide] to isolate the foreground when helpful). Hearing 20–40 seconds across a phase fits comfortably inside provider audio budgets while letting you judge whole phrases. For songs with a synthesized take, confirm take_state current and hear the actual sung hook and its pickup. Compare the words you can make out with the intended lyric. Check particles, phrase boundaries and whether a high ending obscures the next line. Before a vocal trial, retain the baseline audition_id and transcribe the pickup, particles and releases. Where source_material is available, pin the current score (operation kind pin with expected_revision from read_notes), keep its source ID and changed clip IDs. Keep clip bounds and captions fixed. Use the same voice and backing. Try one phrasing change, re-sing, then listen with compare_to on the same bars. If a syllable vanishes or the attack weakens, or the result ties, use source_material restore with that source, clips and fresh expected_revision, re-sing and verify current. If no reversible baseline is available, leave the take intact. Never trade intelligibility for a cleaner diagnostic. A guide instrument can reverse the ranking. Keep the better sung version, restore its lyrics and notes if needed, and re-sing any stale take. Do not treat listen as a formality: actively judge by ear melodic catchiness and contour, natural phrasing and breaths, Japanese mora intelligibility (no garbled rushed syllables), pitch-accent naturalness, and whether the chorus truly lifts and feels distinct rather than repeating one phrase verbatim. Fix what sounds awkward, rushed, monotonous or flat, re-sing if vocals changed, and call listen on the same section with compare_to set to the earlier audition_id to verify the improvement by ear (at most two listen-fix passes before arrangement).";

const ARRANGEMENT_HEARING: &str = "\nListening pass (audio input active): after writing the backing, drums and performance, call listen on full contrasting passages (4–8 bars or named sections rather than 1–2 bar snippets): a quieter verse/bridge passage, the transition into the chorus or drop (spanning the fill and arrival), and the ending with include_tail true. Full-mix listen also returns spectral, stereo and peak measurements and satisfies measurement coverage, so do not duplicate inspect_audio on ranges you already listen to. When you hear groove clutter, clash or harsh timbre, solo pairs with tracks (e.g. [drums, bass] for pocket, [vocal, guitar] for masking, then add strings and synth back one at a time) to isolate the cause before editing. Listen for robotic flat dynamics or quantised hammering, harsh or buzzy amp/synth timbres, weak transitions or fills, buried drums, and crowded registers. Adjust notes, sounds, amp/insert settings or performance, then verify with compare_to (at most two listen-fix passes before mix).";

const MIX_HEARING: &str = "\nListening pass (audio input active): after setting initial balance, style effects and normalize_mix, call listen on full representative sections (4–8 bars or named sections, not 1–2 bar snippets): the loudest section (chorus or drop), a quieter section and the ending with include_tail true. Full-mix listen records measurement coverage and returns objective spectral, stereo and peak metrics, so do not call inspect_audio redundantly on ranges you listen to. Do not stop after one confirmatory listen if anything sounds off: listen specifically for vocal/lead clarity vs backing masking in 1–4 kHz, low-mid mud in 150–400 Hz, harsh upper-mid buzz in 2–5 kHz, drum punch, reverb/delay blend (vocal sitting inside the space rather than dry on top), and clean ending decay. When a lyric blurs or instruments clash, use tracks to solo the foreground or a competing pair (e.g. [vocal, guitar]) before deciding what to cut. Check stereo width and pan with mix_balance, since audio input may be mono. Make targeted EQ, fader, pan, compression or send adjustments, re-run normalize_mix after changing the mix, and A/B verify with compare_to (at most three listen-fix passes).";

/// What one phase asks of the agent, given the score phase's starting point.
///
/// Returned with the production record after `enter_phase`, so a model only carries the
/// phase it is in. The rules that hold in every phase stay in the system prompt.
pub fn instructions(phase: Phase, order: Option<WritingOrder>) -> String {
    instructions_for(phase, order, false)
}

/// [`instructions`], adding the ear-driven listening workflow when `hearing` is true (the
/// controlling model takes audio input and is offered `listen`).
pub fn instructions_for(phase: Phase, order: Option<WritingOrder>, hearing: bool) -> String {
    let order = match order {
        Some(WritingOrder::HarmonyFirst) => {
            "Establish harmonic direction, then shape a memorable melody and supporting rhythm. "
        }
        Some(WritingOrder::MelodyFirst) => {
            "Establish the foreground motif and phrase arc first; derive compatible harmony and supporting rhythm from its actual notes. "
        }
        Some(WritingOrder::RhythmFirst) => {
            "Establish the groove and phrase accents first; fit motif and harmonic pacing to that rhythmic identity. "
        }
        None => "",
    };
    let mut text = match phase {
        Phase::Score => format!("{SCORE_BEFORE_ORDER}{order}{SCORE}"),
        Phase::Arrangement => ARRANGEMENT.into(),
        Phase::Mix => MIX.into(),
    };
    if hearing {
        text.push_str(match phase {
            Phase::Score => SCORE_HEARING,
            Phase::Arrangement => ARRANGEMENT_HEARING,
            Phase::Mix => MIX_HEARING,
        });
    } else {
        text.push_str(match phase {
            Phase::Score => "\nAfter sing, verify take_state current and inspect_singer section_coverage. Check the written hook against the lyrics, lyric_rhythm and lyric_accent. If synthesis is unavailable report it. Timing and pitch checks cannot confirm audible diction.",
            Phase::Arrangement => ARRANGEMENT_SILENT,
            Phase::Mix => MIX_SILENT,
        });
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const TECHNIQUES: &str = include_str!("../../../docs/composition-techniques.md");
    const INDEX: &str = "Techniques (search_documentation the name for detail): ";

    #[test]
    fn every_indexed_technique_is_a_heading_search_can_find() {
        let headings: Vec<&str> = TECHNIQUES
            .lines()
            .filter_map(|line| line.strip_prefix("### "))
            .collect();
        for phase in [Phase::Score, Phase::Arrangement, Phase::Mix] {
            let text = instructions(phase, None);
            let index = text
                .lines()
                .find_map(|line| line.strip_prefix(INDEX))
                .unwrap_or_else(|| panic!("{phase:?} has no technique index"));
            let names: Vec<&str> = index.trim_end_matches('.').split("; ").collect();
            assert!(names.len() >= 5, "{phase:?}: {names:?}");
            for name in names {
                assert!(
                    headings.contains(&name),
                    "{phase:?} names {name:?}, not a heading"
                );
            }
        }
    }

    #[test]
    fn sung_hook_review_respects_audio_capability() {
        let hearing = instructions_for(Phase::Score, None, true);
        let silent = instructions_for(Phase::Score, None, false);
        for prompt in [&hearing, &silent] {
            assert!(prompt.contains("held particles"));
            assert!(prompt.contains("take_state current"));
        }
        assert!(hearing.contains("actual sung hook"));
        assert!(hearing.contains("same voice and backing"));
        assert!(hearing.contains("source_material restore"));
        assert!(hearing.contains("compare_to"));
        assert!(silent.contains("cannot confirm audible diction"));
        assert!(!silent.contains("call listen"));
        let arr_hearing = instructions_for(Phase::Arrangement, None, true);
        let arr_silent = instructions_for(Phase::Arrangement, None, false);
        assert!(arr_hearing.contains("do not duplicate inspect_audio"));
        assert!(arr_silent.contains("run inspect_audio"));
        let mix_hearing = instructions_for(Phase::Mix, None, true);
        let mix_silent = instructions_for(Phase::Mix, None, false);
        assert!(mix_hearing.contains("do not call inspect_audio redundantly"));
        assert!(mix_silent.contains("inspect_audio measures the mix without listening"));
    }

    #[test]
    fn each_phase_carries_the_guidance_that_left_the_system_prompt() {
        let score = instructions(Phase::Score, Some(WritingOrder::MelodyFirst));
        for needle in [
            "melody_shape",
            "three short alternatives",
            "Compare onset positions",
            "lower_voice_sketch",
            "intro_seconds",
            "lyric_accent",
            "lyric_rhythm",
            "read both again before sing",
            "two-mora feet",
            "字余り",
            "note_reading",
            "edit_harmony",
            "inspect_singer",
            "lint_project",
            // The rhythm and form guidance that a single copied phrase template ignored.
            "起承転結",
            "弱起",
            "食い",
            "one section at a time",
            "own count elsewhere",
        ] {
            assert!(score.contains(needle), "score lacks {needle}");
        }
        // A new song goes on past the demo in the same turn, wherever it was asked for.
        assert!(score.contains("carry on in the same turn"));
        assert!(score.contains("enter_phase arrangement, then mix"));
        assert!(score.contains("Do not stop at this demo"));
        let arrangement = instructions(Phase::Arrangement, None);
        for needle in [
            "search_instruments",
            "swing 50",
            "complementary registers",
            "arrangement_shape",
            "eight bars",
            "fill",
            "Delete the guide track",
            "lint_project",
            "own main groove",
            "inspect_instrument",
            "set_instrument_params",
            "string_ms",
            "settings.strum=0",
            "written_strum_max_ms",
            "two rhythm guitar takes",
            "guitar_doubles",
            "compression after it",
            "auris.fx.guitar_amp",
        ] {
            assert!(arrangement.contains(needle), "arrangement lacks {needle}");
        }
        let mix = instructions(Phase::Mix, None);
        for needle in [
            "mixer_graph",
            "normalize_mix",
            "verify_render",
            "VST3",
            "lint_project with audio true",
            "32 bars and 60 seconds",
            "expected_revision",
            "gain_ride",
            "auris.fx.gain",
            "style page's Mix section",
            "style page's Effects line",
            "add_track kind bus",
        ] {
            assert!(mix.contains(needle), "mix lacks {needle}");
        }
    }
}
