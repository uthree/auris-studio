# Features

[日本語](features.ja.md)

What the application does, panel by panel. The overview is in [the README](../README.md);
how a piece writes itself is in [Automatic composition](composition.md).

## Tracks

* **Instrument tracks** — notes on a timeline, played by a software instrument.
* **Singer tracks** — notes that carry words, for a singing-voice synthesiser; see
  [Singer tracks](#singer-tracks) and [Singing backends](singing-backends.md).
* **Audio tracks** — imported audio, arranged as clips with trim, gain and fades.
* **Buses** — mixing points with no clips of their own; see [Buses and outputs](#buses-and-outputs).
* Every track carries a **colour**, tinting its header and its clips. A new one takes the next
  palette entry; the track's right-click menu offers the other seven as swatches, since the order
  tracks were made in has nothing to do with which of them are drums.

**Drag a track header up or down** to move it in the list. The arrangement reorders as the pointer
moves rather than showing a line and jumping on release, so what follows the hand is the thing
itself; the whole drag is one undo step. A press that does not travel is a selection, as before, and
a press that lands on the header's fader, pan or mute keeps its own gesture.

Only the list moves. Everything the document holds names a track by id — automation lanes, a
a routing output — so a bus can end up above the tracks feeding it without changing a note of
what is heard.

Right-click an audio track header or an empty part of its lane and choose **Audio Display →
Spectrogram** to see frequency content over time. Low frequencies are at the bottom, high
frequencies at the top, on a logarithmic scale from 20 Hz to the lower of 20 kHz and Nyquist.
Dark purple through orange to pale yellow shows increasing source level, from −90 to 0 dBFS.
The display combines the strongest frequency levels from each channel, so stereo phase
cancellation does not hide audio.

Analysis runs in the background when the source becomes visible, and its image is reused while
scrolling, trimming, stretching or looping clips. The image describes the source recording;
clip gain, fades and track effects are applied during playback. Long recordings use a coarser
time overview that preserves peaks. Choose **Waveform** to return to the default display.
Display choices apply to the current window and reset when opening a project.

## Track grid

Run **Track grid** from the command palette to see all tracks in a responsive grid.
Run the same command again to return to the timeline. Physical instruments show their live
mechanical motion; other instruments, audio tracks, singers and buses show their own post-fader
stereo waveform. Select a track by its name, use its **Mute** and **Solo** buttons, or right-click
for its usual track menu. **Freeze** holds the displays without stopping playback.
These display choices do not change the saved project.

## Dragging files in

Drop an audio file on the window and it arrives on a **new audio track**. Drop an `.sf2` and it
goes on the library's shelf, with the font opened where its sounds are chosen. Drop a handful and
each is read in turn, in the order they were dragged, with the status line naming the one being
read — decoding is slow enough that a folder of takes would otherwise be several seconds of a
window with nothing to say.

Drop a **`.mid`** and it opens as a new piece, tempo and meter and all — see
[MIDI files](#midi-files).

Drop a **`.auris` project** and it opens, the same way **File → Open** would: unsaved work in the
document you have open is asked about first, and answering *Save* saves it and then opens the one
you dropped. A project has to arrive **on its own**, though — it is a document rather than
something that goes into one, so a drop holding a project and three takes has no reading that does
not risk the work on screen, and the whole drop is refused with a line saying why.

A drop is understood by **what the file is, not where it was let go**: the window takes it whether
the pointer is over the lanes, the mixer or the library, so there is no target to aim at and no
rule to learn first. Where it landed decides one thing — audio dropped on the lanes starts *there*,
snapped to the grid the way a dragged clip would be, and audio dropped anywhere else starts at the
playhead. A border lights up while a drag holding something readable is over the window, so a
folder or a PDF says beforehand that it will not be understood.

## Panels, and where you put them

The arrangement is the middle of the window. Everything else — the library, the piano roll, the
mixer, the inspector — is a panel, and every panel lives in one of three docks: a column down the
left, a column down the right, or the strip along the bottom. They start where a DAW puts them,
library left, inspector right, the two editors sharing the bottom, and none of that is fixed.

The title bar follows the selected colour scheme and carries the project name, an unsaved-change
mark and playback controls above the position and tempo readouts. Panel icons sit to the right,
grouped by their dock. In narrow windows they move to the status bar: the left dock's at the
left-hand end, the bottom dock's and then the right dock's at the other. Clicking one
shows that panel, clicking the one already showing shuts its dock, and right-clicking offers **Dock
Left**, **Dock Bottom** and **Dock Right** — so the mixer can be a right-hand column with the roll
still along the bottom, or both editors on the bottom as tabs. A dock shows one panel at a time,
which is what keeps a 240-pixel column from becoming two half-panels; the panel it is *not* showing
still has its icon, so nothing can be put away and lost.

Each dock's divider drags to resize it, and no drag can squeeze the arrangement out of existence.
Where you leave the panels is where they are next launch — the whole arrangement is written to
`layout.json`.

## Editing

Right-clicking any component opens its menu: tracks and clips offer duplicate, rename, delete
and mute; a clip adds split-at-playhead and cycle-over-clip; the piano roll offers duplicate,
delete, transposition and dynamics — pp through ff — for the selected notes; effect slots offer
bypass, reorder and remove. A menu can be answered from the keyboard as well as the pointer.
Renaming goes through the platform's input handler, so an IME composes into the field the way
it does anywhere else.

Creating and deleting are pointer gestures, and which gesture does which is a setting. The
defaults are Logic's — ⌘-click (Ctrl-click on Windows) creates a note or a clip, and ⌥-click
(Alt-click on Windows) deletes what is under the pointer — with the double-click available for
either, though nothing destructive is bound there by default: a double-click opens a clip in
every editor that has clips, and the gesture people
arrive with should not destroy their work. Dragging across empty space in the piano roll or the
arrangement sweeps a selection rectangle; ⇧-drag adds to what is already selected, and a multiple
selection moves, duplicates and deletes as one. A press on empty arrangement that never travelled
was a *click* rather than a sweep, and moves the playhead there — the ruler is no longer the only
place that will take one.

**Create can be a plain click**, for anyone who would rather not hold a modifier to write a note.
Choosing it moves the rubber band to ⇧-drag, which is said on the settings page as you choose it —
⇧ already means *extend the selection* on every other press, so the gesture was there rather than
invented for the occasion. It applies to both surfaces, so a click on an empty lane then makes a
clip instead of moving the playhead; that is the other half of what a bare click costs, and the
reason the modifier remains the default. Deleting cannot be a plain click and is not offered:
creating on a bare click leaves something you can see and undo, and deleting on one would remove
every note you tried to pick up.

The wheel over the arrangement moves down the tracks; ⇧ turns it sideways along the song, and
**Ctrl or ⌥** zooms the time axis about the pointer, so the bar being looked at stays where it is.
The piano roll and the drum editor take the same keys over their own time axis, which zooms and
scrolls apart from the arrangement's: the view under the pointer is the one that zooms. In the
piano roll the plain wheel moves up and down the keyboard, and **Ctrl+⇧** (or ⌥⇧) zooms the pitch
axis.

**No bar takes the wheel.** A fader, a plugin parameter, a clip dial — every one of
them is swept with the pointer and none of them answers a scroll. They all sit inside panels that
scroll, and rolling down a column of tracks used to change the level of whichever fader the pointer
crossed on the way: silently, with no drag to remember having started, and nothing on screen saying
which one moved. The wheel belongs to the thing being scrolled.

**Every panel that scrolls says so.** A bar appears along the edge of the browser, the inspector,
the log, the lane column and the mixer's strips the moment there is more than fits, and takes no
room at all while everything does. The thumb is as long a share of its track as the view is of the
content; dragging it carries the panel, and pressing the track anywhere jumps there, because with
forty channel strips the alternative is dragging the whole way.

The piano roll has three tools on an instrument track and two elsewhere, and the strip in its
header says which one is in hand — as does the status line, when the key is used and the roll is
not on screen to show it. **T** puts the next tool in hand; like every other binding it can be
changed in the settings window. The pointer
selects, moves, resizes and creates — a note's end is a handle, and the pointer turns into a ↔
over one, the same way a clip's edges do in the arrangement. The velocity tool does one thing:
drag a note up or down and
it is struck harder or softer, with the value shown beside it as it goes. A selection is dragged
together and keeps its shape — a phrase written soft-loud-soft is still soft-loud-soft once it
has been played harder — and running off either end and coming back restores that shape rather
than leaving the whole chord flat against the limit it was pushed into. One drag is one undo
step, and Escape during it puts the notes back. Every note also carries a bar inside it showing
the same value, because the colour ramp can say roughly where in the range a note sits but not
the difference between 96 and 100, which is the difference the drag is being made to find.

The glissando tool writes a run as one line rather than as its notes. Drag across empty grid to
draw a line from one pitch to another; the keys it passes are struck where the line crosses them,
drawn faintly under it and heard in playback and export, while the clip keeps the line alone. A
line strikes the key it starts on and stops short of the one it arrives at, which is written as
an ordinary note. Drag a point to move it, drag the line itself to bend it with a new point — a
steep stretch runs fast and a shallow one slow — and use the delete gesture on a point or on the
line to take it away. Right-click a line under any tool to choose which keys it strikes (the
notes of the song's key, the white keys, the black keys or every key), how long each is held,
how hard the run is struck, or to write it out as notes. The run goes through the clip's
performance stack like a written note, so a transposition moves it; freezing the performance
writes the runs out as well. Drum and singer clips have no glissando tool.

After sweeping a note selection, drag the right edge of any selected note to resize the whole
selection by the same amount, preserving its differences in length. Each note stops at one tick;
dragging back restores its original difference. Hold **Shift** while resizing to align the
selected notes' ends, or **Alt+Shift** (**Option+Shift** on Mac) to give them the same length.
With the velocity tool, **Alt+Shift** gives the selected notes the same velocity. These modifiers
can also be changed during the drag. Resizing a selection is one undo step, and Escape cancels it.

New piano-roll notes reuse the length of the last note clicked, created or resized, including
notes added through the context menu. Until a note has been handled, the current grid division
supplies the length. A small pointer wobble preserves this length; dragging deliberately sets
a new length. Cancelling a resize with Escape keeps the previous length for the next note.

**Length Snap** in the piano-roll header controls duration snapping to the current editing grid
and shares the setting in General preferences. It starts enabled. Drawing with the create
modifier held still snaps; holding Ctrl (Command on Mac) while resizing an existing note allows
fine adjustment. Set the grid to Free or turn Length Snap off for unsnapped drawing.

Selected notes reverse their fill's luminance and gain a contrasting outline; their velocity
bars and lyrics remain readable. Moving a selection auditions its pitches together on the
track's instrument, updating when pitches change. Horizontal movement does not repeatedly
strike the same pitches. Releasing the pointer or pressing Escape stops the preview.

With the piano roll's pointer tool, **Alt-drag** (**Option-drag** on Mac) duplicates the
selected notes and moves the copies. Grabbing an unselected note copies only that note. The
copies retain lyrics, velocities and performance settings, and become the new selection.
Copying starts after the drag threshold; releasing Alt/Option afterwards continues the same
copy gesture. One Undo removes the copies; Escape cancels and restores the previous selection.
When Alt/Option-click is configured to delete, deletion waits for release without dragging.
Alt+Shift on a right edge continues to match note lengths.

While drawing, moving, copying or resizing a note, a readout beside it shows the grabbed note's
pitch, selection count, song position and duration. Values follow the written notes after
snapping. Position is `bar:beat:tick` with bars and beats starting at one; duration uses the
same units starting at zero and the meter at the note's start. The readout moves inside the
visible piano roll near its edges and disappears when the gesture ends or is cancelled.

Logic offers that gesture on ⌃⌥-drag as well as on the tool, and that half cannot be carried
across: on macOS a ⌃-click becomes a right-click before the window sees it — ⌃ stripped off on
the way — so it would arrive as a request for the context menu rather than as a drag.

**Cut, copy and paste** are ⌘X, ⌘C and ⌘V (Ctrl+X, Ctrl+C and Ctrl+V on Windows), and they mean
notes in the piano roll and clips in the arrangement — the same three keys, scoped to wherever
the keyboard is, exactly as ⌘A and ⌘D already are. Both are on the Edit menu in pairs so it is
possible to find out which one you just
got. A paste lands at the playhead; a right-click on an empty lane offers *Paste Here* instead,
because that is the one place a paste has a position of its own behind it.

What is on the clipboard is a *shape* rather than a place. Notes come back with the gaps between
them intact; a block of clips copied off four tracks lands on four consecutive tracks starting
wherever you aim it, and goes on doing so after the tracks it came from have been renamed,
reordered or deleted. What arrives becomes the selection, so it can be dragged straight away
without hunting for it. A paste that fits nowhere — a MIDI clip aimed at an audio track, or a
block whose lower rows run off the bottom of the track list — lands what it can and says so. This
is Auris Studio's own clipboard and not the system's: nothing here goes to another application,
and nothing copied in one arrives here.

Everything placed snaps to the grid button's division, which cycles down to *free* — one tick,
which is as fine as the document gets. Holding ⌘ (Ctrl on Windows) suspends snapping for the
length of a drag, for when one thing has to sit off the beat. A double-click on any fader or knob
puts it back to its default: 0 dB on a volume, centre on a pan.

**Quantise** puts notes that were played back onto that same grid, after the fact. It comes in
three, because the two numbers a note has are separately wrong: *Quantise Starts* (**Q**) tidies
where the notes begin, *Quantise Lengths* tidies how long they are held, and *Quantise Both* does
the two together. A part played a shade ahead of the beat wants its lengths evened out and its feel
left alone; doing both to a take that only needed one is how it stops sounding like anybody played
it. All three are on the roll's right-click menu and on the Edit menu, they act on the selected
notes, and they snap to the division the grid button is showing — quantising to something you
cannot see is a jump with no explanation. A length never rounds down to nothing: on a sixteenth
grid a clipped grace note becomes a sixteenth rather than disappearing. The status line says how
many notes actually moved, which tells you how straight the rest of them already were.

Either edge of a clip is a handle, and the pointer turns into a ↔ over one so you can see that
before you press. Dragging one changes the clip's length, and what that means depends on what the
clip is. An **audio** clip is trimmed, and the trim stops where the material
does — the front walks the clip's window into the source rather than sliding the take along the
timeline, so dragging it back out uncovers what was hidden instead of repeating what is left. A
clip somebody **played** keeps every note exactly where it is. A clip that **wrote itself** is
written again over the stretch it now covers, since it is its recipe rather than its notes: pull
it out and it fills the bars it gained, pull it in and it stops where it stops. Nothing is lost
by that — the recipe still says what the clip is, so dragging back out writes the material back.

**A clip can loop.** The right edge of a clip's *name bar* is a second handle, sitting on top of
the resize handle until it is used: drag it out and the clip goes on saying itself for as long as
you pull, in faded repeats divided by a hairline, and drag it back over the clip's own end to stop.
The clip itself is untouched by any of it — one block, one name, one selection, however many times
it is heard — and the edge below the name bar still resizes, so the phrase and the number of times
it is played are two different things you can change. *Loop Clip* on the right-click menu, on the
Edit menu, and on **L**, does the same thing without the mouse: on, it reaches out to the next clip
on the lane, or doubles where there is nothing in front of it.

Both kinds loop. The last repeat is cut off wherever the loop ends rather than being rounded to a
whole pass, so a loop can stop half way through a bar; on an audio clip the fades stay on the
clip's own two edges and the joins between repeats run flat, because a fade-out at the end of every
pass would pump once a bar. Splitting a looped clip stops both halves repeating — the repeats were
of a block that no longer exists — and duplicating one lands the copy past the repeats rather than
on top of them. An exported file, WAV or MIDI, contains the repeats: nothing about a loop stops at
playback.

An audio clip fades in and out by its handles: the pair sits in a band just under the clip's
name bar, one at each end, and dragging one draws the fade as a dimmed wedge over the waveform
with the ramp across it. Fades ignore the grid on purpose — they are shaped by ear against the
waveform, and no grid position has anything to do with where a breath ends. The clip's own gain
is on its right-click menu, in decibels, applied before the track's effects; while it is not
0 dB the clip prints the number beside its name, and *Remove Fades* on the same menu takes both
fades back off.

**To crossfade two takes**, drag one over the other on the same track so they overlap. The join is
shaped when you let go — the earlier clip fades out across the overlap while the later one fades
in across the same stretch — and it is part of the same Undo as the move, because the fade only
exists because the clip landed there. Nothing moves to make room: how long the join is is how far
you dragged, so the way to lengthen a crossfade is to lengthen the overlap.

**A fade you drew is never written over.** The drop shapes a join only where neither of the two
meeting edges already carries a fade; where one does, *Crossfade* on either clip's right-click
menu does it on demand.

A join uses a different fade shape from an edge. A fade **to or from silence** is a straight line
in amplitude, which is what it looks like it should be. A **crossfade** is a quarter of a sine
against a quarter of a cosine, because two straight ramps crossing sum to about three decibels
less in the middle than at either end whenever the two clips are not the same performance — a hole
in the join. The shapes are drawn as they sound: a crossfade's ramp is bowed where an edge fade's
is straight.

Either shape can be chosen by hand — *Fade-In Shape* and *Fade-Out Shape* on the clip's menu,
which appear once that edge has a fade on it. That is for the joins made another way: a fade
dragged out by its handle over a neighbour, or a clip trimmed back until it met one.

The transport — the playback buttons, the readouts, the grid and zoom, and the meters — has two
layouts, chosen under *Settings → Top toolbar → Layout*. *Spacious*, the default, gives it a row
of its own under the title bar at every width: the grid and zoom at one end, playback and the
captioned readouts in the middle, the meters at the other. *Compact* puts it in the title bar
when the window is at least 1280 points wide, so the window has one bar as Atelier asks; a
narrower window still gives it its own row. In the title bar each readout is one line and names
itself in a tooltip.

The transport's readouts are the position, the tempo and the time
signature. The first two are typeable — double-click either and the number can be entered
directly. A wheel is for finding a tempo by feel and a drag for nudging it, but neither is any
way to reach 174 from 120, or bar 97 from bar 1. The position takes as much of
`bar.beat.hundredth` as you care to give it — `97` is the top of bar 97, `97.3` is its third
beat. All three are on the command palette too, so none of them needs the mouse.

The tempo can change along the timeline. The readout shows — and edits — the tempo of the
stretch the playhead is in; a change elsewhere is written from the ruler's right-click menu
(*Tempo from Here…*), lands on the beat, and is marked along the ruler's lower edge with its
number. The same menu removes the change in force under the pointer. The song's opening tempo
at the start of the timeline is always there and cannot be removed, exactly like the key.

## Singer tracks

A singer track holds ordinary note clips — everything the piano roll does applies unchanged —
but each note can carry a **lyric** and the **phonemes** it is sung as, written in IPA. Until
a voice is chosen, the track plays through the built-in **Vocal** preview instrument (a
formant filter singing one open vowel), so a melody with words on it can be heard while it is
written.

A voice lives on the **library shelf, with the instruments**: the browser's Voices section
lists voices found in a `Voices` folder — beside the binaries, in the configuration
directory (`AURIS_VOICES` overrides the search), or in any folder registered from the
section's own *Add Voice Folder…* row, remembered and never copied, the way plugin folders
are. **One click puts the voice on the selected singer track**, exactly as one click puts a
sound on an instrument track, and the search box finds voices by name like everything else.
**Track → Choose Voice…** remains as the file dialog for a one-off file somewhere unusual.
**Find Voices**, beside Find Sounds at the top of the library, places every installed speaker by
how it sounds and auditions it before choosing; see [Voice map](voice-map.md).
DiffSinger, LeapSinger, and VOICEVOX entries carry backend badges on the shelf, and every
singing style of a VOICEVOX Engine is a shelf row of its own. A
LeapSinger voice enters through a `.leapsinger.json` file naming its exported acoustic model,
NHVSing vocoder, and phoneme dictionary; [setup and export instructions](singing-backends.md#leapsinger-voices)
cover the supported variants and speaker choices. Settings' Voice Setup buttons create a
DiffSinger `dsconfig.yaml`, configure and test LeapSinger model paths and frame grids, or start
and verify a VOICEVOX Engine and save its URL and singing style IDs. LeapSinger registration
preserves projected speaker embeddings, validates the model contracts on a worker thread and
refreshes the voice library without editing configuration files by hand.
A voice trained on several corpora carries one **speaker** per source, and **Track → Next
Speaker** moves the track round that list, the status line saying who sings now and where
they stand in it; a single-speaker voice says so and stays. The choice is the track's, saved
with the document, and a take is pinned by the speaker the way it is by the seed. Either way
the track is pointed at a voice entry, left where it lies, and from then on the track sings for
real. The render is a **take**: an ordinary audio file in `Audio/` that plays, exports and reopens
with everything else. DiffSinger and LeapSinger graphs generate noise internally, so repeating the seed can produce a different
waveform. The saved audio preserves the performance on every machine. **The window keeps the take abreast of
the score by itself**: shortly after an edit settles, the voice re-renders in the background
— the header badge reads *… ♪ voice* while it works, and an edit landing mid-render throws
the stale work away and starts over at the next quiet moment. **Track → Sing** remains as
the explicit ask (it shows the export overlay's progress bar and stop button), and is the
road to a *different* take: another seed is another performance. A take is never silently
rewritten to different text — between the edit and the re-render it keeps playing, with the
badge reading *! ♪ voice*, behind the notes.

Auditioning sings too: once a voice is chosen, clicking or dragging a note sounds the model
singing that note's own syllable at the grabbed pitch, rendered in the background and played
the moment it is ready. Renders are cached, so dragging across pitches is instant everywhere
the drag has already been; a track with no voice previews through the formant instrument as
before.

While a singer clip is open, the piano roll draws the **sung pitch curve** over the notes:
the contour the model is fed — pitch plus bend in fractional semitones, consonants riding
their vowel's pitch, the pitch travelling across each boundary where two notes touch, rests
leaving a gap in the line — so a drawn portamento or vibrato reads exactly as it will sound. The **phoneme segmentation** is drawn from the same frames:
a faint divider inside the note at each cut and the IPA symbol above the note where its
frames begin, so the milliseconds a consonant takes are the same milliseconds on screen
however long the note holds. Zoomed far out the symbols step aside and the dividers stay.

Where the model computes is a preference in **Settings → Singing → Local Voice Models**:
*Auto* (the default) sings on the platform's own GPU provider — DirectML on Windows, Core ML
on macOS — whenever the runtime offers one, and on the CPU everywhere else, including
mid-render: a GPU that accepts the model and then refuses its shapes hands the render to the
CPU and it finishes. *GPU* insists, and shows the refusal as an error instead; *CPU* opts
out. The choice takes effect from the next render.

The cuts are yours to move: **drag a divider** and the phoneme to its left is pinned to the
length you gave it, stored on the note beside its phonemes so it travels and saves with the
word. The rule lays the unpinned phonemes out around the pins — the last syllabic still
absorbs the rest of the note, and pins that outgrow the note squeeze together proportionally
so every phoneme keeps sounding. Retyping the word takes its pins with it (they belonged to
phonemes that no longer exist), the note's right-click menu offers **Reset Phoneme Timing**
while any pin stands, one drag is one undo step, and the take re-renders itself afterwards
like after any other edit.

A sung note can also carry **pitch ornaments** — a **scoop** (しゃくり) rising into it from
below, a **fall** dropping away at its end, and a **vibrato** swaying around it once settled.
The note's right-click menu puts each one on with a measured default (about a semitone of
scoop over a tenth of a second; a vibrato near six hertz at a third of a semitone, fading in
after a moment) and the same rows take them off again. Each ornament then wears a small
square **handle on the drawn pitch curve**: the scoop's and the fall's sit at the corner of
the gesture — drag horizontally for how long, vertically for how deep — and the vibrato's
rides the crest of its first sway, moving its onset and its depth the same way. A scoop or
fall never takes more than half its note, so the two cannot collide; ornaments are stored on
the note beside its lyric, travel and save with it, and — being pitch, not phonemes — survive
the word being retyped. One drag is one undo step, the curve on screen is the exact contour
the voice model is fed, and the take re-renders itself afterwards like after any other edit.
Anything an ornament cannot say — a slide between notes, an off-template swoop — is still the
bend curve's to draw, and the two add together.

**Double-click a note** to type its word. **Return commits and walks to the next note**, so a
verse is typed word after word without touching the mouse; an empty field takes the word off.
The note's right-click menu offers **Edit Lyric…**, **Edit Phonemes…** (space-separated IPA,
for correcting a reading by hand — the lyric stays as spelt) and **Write Lyrics…**, which lays
a phrase across the selected notes one mora to a note: こんにちは across five notes reads
こ・ん・に・ち・は. A kanji word is read and each note is labelled with the kana it sings —
桜 across three notes reads さ・く・ら — while the written word stays on the lyrics lane.

Lyrics in **kana need nothing installed** — a built-in table reads them directly. **Kanji**
goes through the Japanese dictionary, and **a release ships one**: the prebuilt `naist-jdic`
(jpreprocess's build, BSD-3-Clause) sits in a `Dictionary` directory beside the binaries —
inside the bundle on macOS — and is found the way the SoundFonts are, including from a
checkout after `tools/fetch-dictionary.sh`. The setting (*Settings → Singing → Japanese
Dictionary*) is an **override** for swapping in a folder of your own; *Clear* returns to the
shipped one, and `AURIS_DICTIONARY` overrides the search the way `AURIS_SOUNDFONTS` does.
`auris dictionary` at the command line says which one is answering.

**File → Export Singer Frames…** writes what a voice model consumes: one phoneme id, one pitch
in Hz and one energy per frame, as JSON, sampled at the track's frame hop (10 ms unless
changed). Pitch is the note plus its bend curve plus its ornaments; energy is the velocity shaped by an envelope
and the expression pedal (controller 11), which the preview instrument also obeys — what you
hear and what the model is told stay one story.

## Playing a MIDI keyboard

**Plug a MIDI keyboard in and play.** Every MIDI input the system has is listened to, from launch
and whenever one is plugged in later — it is looked for every two seconds — and the status line
names it when it opens. There is nothing to set up; **Settings → MIDI** is where to switch a
particular input off (a control surface, a loopback port), turn MIDI off altogether, and choose a
**velocity curve** — *Soft* for keys too stiff to reach the top of their range, *Hard* for a heavy
hand, *Fixed* to play every note alike. The piano roll's keyboard lights the keys being held.

**What you play sounds on the selected track**, the same track Musical Typing plays: an instrument
track, or the first one in the song when the selection cannot play notes. A key let go of is
released on the track it went down on, so moving the selection with a chord held leaves nothing
hanging. The note sounds the moment it arrives — it does not wait for the window's next frame.

**A small keyboard reaches the whole range by moving its octave.** `Shift+Z` and `Shift+X` move
every key of a MIDI keyboard down and up an octave, up to four either way — Musical Typing's own
octave keys with Shift added, so they stay out of the letters it plays. **Transport → MIDI Keyboard
Octave Down / Up** and **Settings → MIDI → Octave** do the same. While the keyboard is moved, the
transport says so (`MIDI +1`); clicking that puts it back. A key held down while the octave moves
still releases the note it struck. The shift is remembered across launches. A keyboard's own octave
buttons, where it has them, work as well and add to this.

**Latency** is measured once in **Settings → MIDI → Latency**: press Measure, listen to a bar of
clicks, then play any key on every click for two more. The median distance from the click is kept
and taken off every note a take writes from the keyboard, so notes land where you played them
rather than where they reached the computer — the keyboard's scan, its USB link and driver, and
your own habit of playing a shade early or late, all together. The first-run guide has a MIDI
keyboard step that says which keyboards it can see and points here.

**Record on an instrument track writes down what is played.** Select the track, press **Record**
(or `R`), play, press it again: the notes become one clip at the position you were *hearing* when
you struck them, as one undo step. A take keeps the keyboard on its own track even if the
selection moves during it. The count-in works as it does for audio, and a pickup played during the
count lands in front of the downbeat.

* **Velocity** is how hard the key was struck, from the keyboard's own reading.
* **The pitch bend wheel** bends two semitones each way, the range the MIDI specification gives a
  keyboard, and is written into the clip's bend curve.
* **The modulation wheel and every other controller** are written into the clip's controller
  lanes, which **Lanes** opens in the piano roll.
* **A sustain pedal** goes as the pedal it is, half pedals included, to an instrument that
  answers it itself: the physical piano, hammered strings, mallets and bells, a SoundFont, and a
  plugin the pedal can reach — a CLAP plugin that takes MIDI, or a VST3 plugin that assigns
  CC64 to one of its parameters. A take writes the keys as long as they were held and the pedal
  as a CC64 lane. Every other instrument has its notes held past their keys instead, and its
  take writes each note as long as it was heard, with no pedal lane.
* **Quantize while recording** (Settings → MIDI) pulls each note of a take towards a grid — 1/4 to
  1/32, triplets included — by a strength of 25 to 100 %, as the take is written. Each note keeps
  the length it was held for, and nothing already on the track is touched.

**MIDI Learn** in the drum editor takes the next note struck on a MIDI keyboard as it takes one
from Musical Typing.

**Sing or hum a part instead of playing it.** Turn on **Hum Notes from the Microphone** on the
**Record** button's right-click menu (or **Voice input** in Settings → MIDI), select an instrument
track and record: the microphone is followed as you sing, and each note you meant is written down
where you sang it, with how loudly you sang it as its velocity. A vibrato stays one note, a step
from one pitch to the next without a breath is two, and a dip in level on one pitch ("dum dum")
strikes the note again. Everything above applies to a sung take too — the count-in, the recording
mode, the loop and quantizing while recording, which is worth turning on for a voice. The notes
are written but not played while you sing; a `Voice` badge on the transport says the microphone
will be opened, and clicking it turns voice input off.

**A hummed recording can be converted afterwards, too.** Right-click an audio clip holding one
voice and choose **Convert Humming to Notes**: the notes are written onto a new instrument track
under the clip, through its trim, stretch and repeats, as one undo step, and the audio is left in
place to check them against. Done after the fact, each note's pitch is read from its middle rather
than its first frames, so a scoop into a note does not decide it, and velocity is scaled against
the loudest note of the clip. A recording with an accompaniment or chords in it is not one voice
and will not come out right.

**What a take does with what is already there** is the note recording mode, in **Settings → MIDI**:

* **Takes** (the default) — every take is a clip of its own. With the loop on, every pass round it
  is a clip of its own too, stacked on the same bars, and all but the last are muted. **Next Take**
  on the clip's menu plays the next one in the stack and mutes the rest; nothing is deleted.
* **Merge** — the notes go into the clip already on the track there, which grows to hold them.
  Round a loop, every pass is laid on top of the last: the way to build a drum part a hit at a time.
* **Replace** — the notes already on the track under the take are taken away first. Round a loop,
  only the last pass is kept.

**Step input** (**Transport → Step Input**, `⌘⇧K`; Ctrl+Shift+K on Windows) writes a part with
the transport standing still. Play a note or a chord, and when every key is up again it is written
at the playhead, one grid division long, and the playhead moves on a division. A chord is every key
that was down together, so it can be rolled on rather than struck at once. **→** leaves a rest and
**←** takes the last step away to be played again; each chord is one undo step. With a clip open in
the editor the notes go into it; otherwise the first chord makes a clip on the selected track. The
grid sets the step length, and Musical Typing feeds step input as well as a MIDI keyboard does.

One project listens at a time: the one holding the audio output, or — since a project opens with
its output asleep — the one in front, whose output the first key played wakes. That first note is
spent waking it; everything after it is heard.

## MIDI files

**File → Import MIDI File…**, or dropping a `.mid` on the window, reads it as a **new piece**: its
tempo map, its meter, and one track per part with the notes where the file put them. A new document
rather than tracks added to the open one, because a MIDI file brings its own clock — its notes
dropped into a piece running at a different speed would be the right notes at the wrong lengths,
with nothing on screen to say why. Unsaved work is asked about first, exactly as it is for **Open**.

A part that played on **channel 10** gets the noise-drum instrument. That is the only thing a bare
MIDI file says about what a track is *for*, and a General MIDI drum part played on a lead synth is
not something anyone would keep.

**File → Export MIDI File…** writes the other direction, at the application's own resolution — 960
ticks to the quarter note, which an SMF header holds — so a piece that leaves and comes back has
every note in the same place. Tempo is the one thing that does not survive exactly: a MIDI file
stores whole microseconds per quarter note, so 144 bpm goes out as 416 667 and comes back as
143.999 88. A thousandth of a beat per minute, and 96 or 120 divide evenly and return exact.

**Pitch bend and modulation travel both ways.** A clip carries both curves itself — on the clip
rather than in an automation lane, because they belong to the phrase and a clip dragged four bars
later takes them along. **View → Pitch Bend** (`⌘⌥B`; Ctrl+Alt+B on Windows) and
**View → Modulation** (`⌘⌥W`; Ctrl+Alt+W on Windows) put a strip under the piano roll for each:
a press on empty strip writes the point it is about to drag, so placing a curve and shaping it is
one gesture; ⌥-click takes one off; right-click straightens the
whole clip. They span the same timeline as the notes above them, because both happen at a moment in
the phrase and the only useful way to look at one is with the note it is shaping directly overhead.

One set of gestures and one painter for both, differing in exactly two things: the bend goes both
ways from a line across the middle, and the wheel goes up from a floor, because there is nothing
below the bottom of its travel.

Neither is exact through a file, and for opposite reasons. A bend is fourteen bits across the range
a receiver assumes, so a semitone is quantised to about a fiftieth of a cent; the wheel is
controller 1, seven bits, which is all the resolution the wire has — a receiver reading this file
hears exactly what it would hear reading anybody else's.

A curve that does not end at zero is **let go before the clip ends**. Both are channel state an
instrument holds until it is told otherwise: a clip finishing two semitones sharp would detune
everything after it, and one finishing with the wheel up would leave it wobbling.

What a `.mid` has nowhere to put, in either direction: audio tracks, every mixer setting including
mute and solo, which instrument each track plays, and the automation. A MIDI file is the notes and
the clock.

A file counted in **SMPTE frames** rather than beats is refused rather than guessed at. It has no
beats, so it has no bars, and laying it on a musical timeline would mean choosing a tempo on the
file's behalf and writing it down as though the file had said so.

## Automation

Right-click a track header and choose **Automate Volume** or **Automate Pan**: a lane opens under
that track showing the parameter's curve over the same timeline the clips sit on. Choosing the
other parameter swaps what the lane draws; choosing the same one again closes it.

A press on empty lane writes a point and starts dragging it, so placing a value and shaping it is
one gesture. Dragging a point moves it in both directions at once — along the timeline and up or
down through the parameter's range — snapped to the grid unless the platform's command modifier is
held, exactly like a clip. The delete gesture takes a point off. A drag is one undo step.

**A parameter with no lane is not automated at all**, and keeps whatever its fader or knob is set
to. Only once a point exists does the lane take over, which is what lets a mix be automated one
control at a time. Taking the last point off — or **Clear Automation** — hands the parameter back
to its stored value.

A lane holds its nearest value flat outside the stretch it was written over: it makes a claim
about that stretch and none about the rest of the song. So a single point at bar 40 sets the level
for the whole piece, and a fade written across bars 40 to 44 leaves everything before bar 40 at
where the fade begins.

Playback and export take the same path, so what you hear is what is written. The lane is read once
per processing block rather than once per sample — for a fader that is not an approximation, since
a gain is a target the mixer ramps across the block it is given, and for a plugin parameter there
is nowhere finer to put one. Seeking or looping *arrives* at the values under the playhead rather
than sliding to them: a playhead that jumped is not a fader that moved.

Volume and pan are what the lane offers today. The document, the engine and the commands underneath
already address every parameter a plugin has — see
[`ParamTarget`](https://docs.rs/auris-core) — so widening the menu is a menu change.

## Buses and outputs

**Bus** on the arrangement's header, or **New Bus** in any track menu, adds a mixing point: a track
with no clips, whose material is whatever is routed into it. It has a fader, a pan, a mute, an
effect chain and an automation lane, because it is a track.

Every strip in the mixer says where it goes. Clicking that name offers the master and every bus,
and ticking more than one sends the track to all of them at once. There is no separate send: a
copy of a track fed to a reverb at a level of its own is simply another output, beside wherever
else the track goes. Once a strip has anything beyond its one unity output, each output gets a
level row. Its slider is a mixer control like any other, so it drags, resets on a double click and
can be automated. Right-clicking one moves it before the fader — where a reverb wants to follow
the fader down, a headphone mix does not — or takes it away.

Solo travels both ways along the routing. Soloing a drum track leaves the drum bus open, because
its audio has nowhere else to go; soloing the drum *bus* leaves the drum tracks open, because a bus
has nothing of its own to play. A track is heard exactly when it lies on a path through something
soloed.

Keying an effect from a track is a route as well, and counts as one here: a compressor on the bass
listening to the kick means the kick has to be mixed first. See **Built-in effects** for what that
is for.

A route that would send a signal back into itself is refused, in the mixer and in the picker both:
the list of destinations only ever holds the legal ones. A project file that somehow holds a loop —
nothing here can write one — is repaired on open rather than refused, with a line in the log.

Plugin delay compensation follows the routing rather than the track list. A limiter on a bus holds
back the tracks that *do not* pass through it, so the mix stays in step; and a track feeding the
master dry while also feeding that same bus has each copy delayed on its own, so the dry and the wet
still arrive together instead of comb-filtering each other.

In the mixer's graph view, hover over a wire or its label to see the connection's source,
destination and live peak level in dBFS. Parallel wires have individual tooltips, and an
output's shows its level and whether it is taken before the fader. Silence reads **−∞ dBFS**. The card updates while open and closes on Escape or when
the pointer leaves the wire.

Use **Ctrl+wheel** over the graph to zoom about the pointer, normally from 50% to 200%. Nodes, controls,
ports and labels resize together. The **−** and **+** buttons zoom about the canvas centre;
click the percentage to return to 100%. An unmodified wheel pans the graph. These view changes
do not enter the project's undo history.

**Fit graph** centres all nodes, wires and labels in the visible canvas with a margin. For a
large graph it can zoom below 50%; that fitted scale also becomes available to the normal zoom
controls. Node positions and audio routing stay as they were.

## Setting the levels by listening

**Compose → Balance the Mix** renders every track on its own, measures it, and moves its fader
until the part sits where it is supposed to sit. Then it renders the whole mix and lifts it onto
−14 LUFS, which is where streaming services normalise to. Composing a piece ends by doing this, so
the command is for a piece written before it existed, or one whose instruments have changed since.

The measurement is programme loudness to ITU-R BS.1770 — the same one every broadcaster and
streaming service uses — and not a peak or an RMS. A peak is one sample and hears nothing about the
rest; an RMS weights 40 Hz the same as 3 kHz, where the ear is twenty decibels more sensitive. A
balance struck by either comes out wrong in the same direction every time: the kick too quiet
because it is peaky, the pad too loud because it is not.

What it is *for* is that a fader position is not a level. What a track is worth depends on the
instrument that answered — the composer picks the part and the session finds out which SoundFont,
if any, is installed to play it — and the same number on the same fader is a lead at −18.6 LUFS on
the built-in synth and −25.8 through the shipped font. Before this, which preset you picked decided
how loud your piece was: the eight of them spanned ten decibels, from −17.0 to −27.0 LUFS. They now
sit between −14.0 and −17.9.

Only a track that knows what it is gets moved. The composer writes down what each part is aiming at
and a hand-made track has no such number, so running this over a project you mixed yourself
normalises its loudness and leaves your balance alone. Running it twice does nothing the second
time.

It costs a render per track and two of the whole piece — about two and a half seconds for an
eight-part song, on top of the moment composing already takes — and the window does not answer
while it runs.

Two limits it will tell you about rather than hide. A fader stops at +12 dB, so a part playing an
instrument that is quieter than that can reach may end up short of where it wanted to be, and the
status line says so. And the master fader is *after* the master's effects, so a piece driven hard
after it was measured can push past the limiter's ceiling — the ceiling guarantees what leaves the
effect chain, not what leaves the mixer.

A new document starts with the same limiter last on its master, at -1 dBTP, so a song written by
hand or by an agent has something to lean on when it is normalised. Take it off and the mix can
only be made as loud as its single loudest moment allows.

## The time signature

So can the meter. The signature readout shows the one the playhead is in, and clicking it drops
the common meters — 4/4, 3/4, 6/8, 7/8 and the rest — with *Other…* for anything else the
notation can hold, up to 32 beats over a whole, half, quarter, eighth or sixteenth note. Choosing
one turns the stretch the playhead is in.

A change further along is written from the ruler's right-click menu (*Time Signature from Here…*).
It **lands on a bar line**, always: a 3/4 beginning half way through a bar of 4/4 would leave that
bar with no length and every bar number after it uncountable. The bar it starts on is numbered on
the ruler whatever the zoom, with the new signature printed beside the number, and the bar lines
and the grid follow it from there — a bar of 7/8 is seven eighths wide and the next bar number is
the next bar number.

Writing a change *before* one already there moves the later ones onto the new bar grid, because
that invariant has to hold across the whole song. Nothing else moves: notes, clips, chords and
sections are stored in ticks, so changing the meter moves the bar lines over them and not one
sample of what you hear. Undo takes it back in one step.

## The metronome

The button beside the cycle button in the transport, **Transport → Metronome**, or **K** — Logic's
key for it. It clicks on every beat while the transport is rolling, an octave higher on the bar
line so the downbeat is findable without counting.

The beat it clicks is the one you *feel*, not the one the meter is written in: a bar of 6/8 gets
two clicks rather than six, because 6/8 is counted in two dotted quarters. Meter changes and tempo
changes are both followed, so a piece that moves from 4/4 into 7/8 at bar nine has its accents move
with it.

The click is laid over the mix rather than mixed into it. It is past the master fader, past the
master mute and past the meters — so it cannot be turned down by accident, it is audible with every
strip in the project muted, and switching it on does not move a single number on a level meter. It
**never appears in an export**: an offline render takes the same code path as playback in every
other respect, and this is the one line that differs, which is what guarantees a bounce cannot
contain it.

Whether it is on is stored with the project, like the cycle region, because whether a piece wants
counting in is a fact about the piece. It is not an undo step: a practice pass is a run of toggles,
and putting those on the stack would push the edits the pass was checking off the end of it.

## Languages

The interface is available in English and Japanese, chosen under Settings → General or followed
from the system locale.

That is the window. `auris` prints English whatever the setting says, because a terminal is not a
surface that can promise to render anything else: a Windows console on a code page other than
UTF-8 turns Japanese into mojibake, and a pipe into a tool that assumes ASCII does worse. Names
that came out of a document — a project's, a track's — are still whatever you typed, because
those are your words rather than the program's.

Plugin names and parameters are translated where the term is known and left in the plugin
author's own wording where it is not, so a third-party plugin degrades to English rather than to
a missing-string marker.

## The harmony lane

A strip under the bar ruler carries the key and the chords, spanning every track because that is
what harmony is: one thing the whole arrangement obeys at any one moment, belonging to no track.
Like the tempo map, it changes as the song goes on. A key is marked where it *changes*: writing E
minor at the head of three sections in E minor stores one key, not three, exactly as two bars of
`C` are one chord.

The structure strip, the key row, the chord row, the lyrics strip and the tempo marks along the
ruler are each shown or hidden on their own — from the **View** menu, or from the right-click menu
of any of the strips or of the blank corner above the track headers — and where you leave them is
where they are next launch. A piece with no chords written pays fifty pixels a row for two empty
strips; a piece being arranged around a chorus wants all of them. Hiding a lane hides the drawing
of something and never the thing — the document keeps its chords whether or not they are on
screen.

Right-click it to type a chord (`IV`, `vi`, `bVII7`) or a key (`Eb`, `F# minor`), or to write one
of the named progressions — `axis`, `marusa`, `royal-road`, `canon` and a dozen more, the same
catalogue `auris progressions` lists and the composer reads as `@marusa`. A progression is written
across the cycle region when there is one, and across its own length otherwise.

The box says what it wants and offers it: a line of syntax under the field, and a row of the
degrees or keys it would accept, narrowing as you type. Clicking one answers the box; **Tab** walks
the row without leaving the keyboard, marking where it has got to, and wraps at the end. The walk
follows what was *typed* rather than what the last press wrote, so `b` reaches all four borrowings
rather than completing to `bIII` and stopping there. The rule worth stating before it is broken
rather than after is the case of a numeral — `IV` is major and `iv` is minor — which nothing else
on screen was saying.

A chord is stored as a roman numeral, not as `Fmaj7`, so changing the key transposes the whole
progression and a modulation halfway through a section reharmonises the rest of it without a
single chord being rewritten. What the lane shows is both: `IVmaj7 · Fmaj7`.

The lane can also be **filled in from a melody you played**. Right-click a clip holding a tune and
choose *Accompany This Melody*: its key and one chord per bar are written here, and a bass, a comp
and a kit are added as tracks beside it. The melody itself is not touched, everything it guessed is
here to be corrected. Choose **Write It Again** on the generated clips to follow a correction — see
[composition.md](composition.md) for what it reads and what it cannot know.

## Tuning

The key and the chords are written in a pitch system, and the tuning is which one. It is chosen
from *Tuning (…)…* on the harmony lane's right-click menu, which lists 12-tone equal
temperament; 19, 22, 24, 31 and 53 equal steps to the octave; just intonation, quarter-comma
meantone and Pythagorean tuning on the song's key; Werckmeister III; and the Bohlen–Pierce scale.
*Reference Pitch…* sets the frequency the tuning is pinned to — A4 = 442 in equal temperament —
with every interval kept. A scale of your own comes in as a Scala file: *Import Scala Scale
(.scl)…* for the scale, *Import Keyboard Map (.kbm)…* to move its root or its pitch. Only keyboard
maps that play consecutive degrees on consecutive keys are read.

A note is still a key. The piano roll has one row per key in every tuning, and what the tuning
changes is where each key sounds. In a twelve-note tuning the roll looks as it always has; in any
other, the strong line falls under each key that plays the scale's root, named after the note it
sounds nearest, and a row is dark where the equal-tempered key nearest its sound is a black one.
Dragging a note shows where it sounds, in cents off the nearest equal-tempered note when it is not
on one. A drum track is never retuned.

Every built-in instrument, the sampler, with a SoundFont or with recordings, and the singers play each note
where the tuning puts it. A CLAP or VST3 plugin is sent each note on the key nearest its pitch,
with the rest as that note's own tuning; a plugin that ignores the tuning plays the nearest
semitone. A CLAP plugin that speaks only MIDI 1.0 cannot be told anything finer, and its track
header says *12-TET* for as long as the tuning puts notes between keys. There are 128 keys, so 31
steps to the octave reach about four octaves and 53 a little over two.

The composer, *Accompany This Melody*, the chord and note recognisers and the chord suggestions
read a key as a semitone of a twelve-note scale, so they work in the twelve-note tunings — just
intonation and the meantones included — and say so rather than run in any other. A drum part is
written in every tuning. The music linter leaves out its rules about intervals, chords, frets and
range there too, and keeps the ones about timing, level and the sung line.

## The structure lane

Above the harmony sits the song's own shape: a strip of section names — イントロ, Aメロ, サビ,
or Intro, Verse, Chorus — each in force until the next, snapping to bar lines because "the
chorus starts at this bar" is the thing being said. Double-click to name the section under the
pointer (the field offers the usual vocabulary and completes it with **Tab**; the label is free
text, so Cメロ and 落ちサビ are as sayable as anything on the list), drag a boundary's leading
edge to move it, and right-click to rename, remove, or end the structure where an outro stops.
A label that repeats is numbered where it is drawn — サビ 1, サビ 2 — counted from the start of
the song rather than stored, so the numbering can never disagree with the timeline.

The labels are more than a map. A clip generated inside a named section draws its figures from
the *label*: two clips written into stretches both called サビ come out recognisably the same
idea, and a stretch called Bメロ writes something else — the same rule that makes a repeated
section recognisable, read off the timeline. It is the difference between clips that happen
to coexist and clips that belong to the same song.

## Game cues

A cue (an ME, in game-audio terms) is a few bars that resolve and stop: a fanfare over a result
screen, a jingle for an item, a sting between scenes. The agent tool `compose_cue` writes one in
the document's key and tempo:

| Kind | Cadence | Default length |
| --- | --- | --- |
| `victory` | the bVI–bVII–I fanfare | 4 bars |
| `level_up` | IV–V–I | 2 bars |
| `item` | V–I | 2 bars |
| `game_over` | borrowed minor, falling to i | 4 bars |
| `stinger` | bVI–bVII into the tonic | 2 bars |

It writes the progression into the harmony lane, marks the cue as a section named after its kind,
and writes one clip on each of the lead, chords, bass and drums tracks it is given. Every part is
cut at the final downbeat and the chord struck there is held to the end, and the tune lands on
the tonic. The length is given in bars or in seconds (rounded to bars at the tempo where it
starts); by default the cue goes one bar after the last clip.

Its clips are frozen: regenerating them would write the phrase again without the ending. Compose
again with another seed for another take. Since each cue is its own section,
`auris render --sections` writes a project full of them as one file each (see
[Delivering game audio](#delivering-game-audio)).

## Built-in instruments

Deliberately simple chiptune voices, enough to hear the engine working:

| Id | Name | What it is |
| --- | --- | --- |
| `auris.synth.chiptune` | Chiptune | Sine / square / saw / triangle / LFSR noise with pulse width, ADSR, glide, vibrato, unison and bit-crush |
| `auris.synth.fm2` | FM 2-Op | A two-operator FM voice, included to show a different synthesis method dropping in unchanged |
| `auris.synth.noisedrum` | Noise Drum | Pitch-swept noise through a band-pass, for percussion |
| `auris.synth.sfx` | Sound Effects | Retro 8-bit game sound effects (sfxr style): one chiptune oscillator under a pitch program, sweeps and a crusher |
| `auris.synth.drumkit` | Drum Kit | One polyphonic kit with kicks, snares, hats, cymbals and toms; shared hat choking |

Square and saw are PolyBLEP band-limited, so high notes stay clean instead of aliasing.

### Subtractive synthesiser

Ten ready-made synthesiser sounds, every one the same subtractive engine with its own settings,
listed as separate instruments so a pad is found by looking for a pad:

| Id | Name | What it is |
| --- | --- | --- |
| `auris.synth.supersaw` | SuperSaw | Seven detuned saws spread across the stereo field: trance leads and wide chords |
| `auris.synth.pad` | Synth Pad | Slow detuned saws behind a gently opening filter |
| `auris.synth.lead` | Synth Lead | A bright resonant saw lead with glide |
| `auris.synth.bass` | Synth Bass | A saw over a sub-octave square with a punchy filter envelope |
| `auris.synth.pwm_strings` | PWM Strings | A pulse stack whose width an LFO keeps moving |
| `auris.synth.brass` | Synth Brass | Saws behind a slowly opening filter that swells with velocity |
| `auris.synth.pluck` | Synth Pluck | A short filter envelope over a percussive amp |
| `auris.synth.house_bass` | House Bass | A driven, low-cut saw stab whose filter snaps shut, over a clean sine sub: bass house |
| `auris.synth.growl_bass` | Growl Bass | An FM saw through a driven filter that talks in eighth notes |
| `auris.synth.reese_bass` | Reese Bass | Detuned saws beating against each other, driven, over a clean sine sub |

The controls are shared, so any patch can be turned into any other. A **unison stack** of up to
seven saws, squares or triangles is spread over ±**Detune** semitones — unevenly, so the copies
never beat in a regular pulse — with the side copies at **Mix** and alternating left and right
across **Stereo Width**; every copy starts at its own phase. A **Sub Oscillator** an octave down
and **Noise Level** join the stack; **PWM Depth** and **PWM Rate** move a square's width per copy,
in opposite directions on neighbouring copies. All of it goes through a gentle saturator into a
resonant **24 dB low-pass** (two state-variable sections), whose **Cutoff** moves with its own
envelope by **Filter Envelope** semitones, with **Key Tracking** from C4 and **Velocity to
Filter**. **Filter LFO** opens the cutoff by that many semitones and back, at an **LFO Rate**
that is a note value (1/1 to 1/16, triplets too) at the project's tempo, restarted on every note
so each wobble lands on the beat it was played on.

After the filter, **Drive** pushes each voice into a `tanh` clipper — after the filter, so a stab
whose filter has closed keeps its grit — and **Low Cut** takes the bottom out of what came through
with a 12 dB high-pass. **Sine Sub** then adds a clean sine at the note itself, after both, so the
weight of a bass stays undistorted while the saw above it is hollowed out. **Pitch Envelope**
starts every note that many semitones high and drops it into place over **Pitch Decay**, and
**FM Depth** phase-modulates the whole stack with a sine at **FM Ratio** times the note. Each of
these is off at its zero. Amp ADSR, glide and the same vibrato controls as the other synths
follow.

The three bass patches are the post-filter stages put to work for bass house. House Bass was set
against a club track at 130 BPM: between its hats, its bass stabs measured a spectral centroid of
414 Hz, 1–4 kHz 16.8 dB under 150 Hz–1 kHz, and a 30–55 Hz sine 2.6 dB over that, which the patch
matches within 13 Hz, 2.4 dB and 0.1 dB. The kick-driven pump of the genre is the engine's
sidechain, not the instrument's.

In the instrument view the patch is drawn as the **unison stack** — every copy at its detune in
cents and its level — beside the **filter**: its response over multiples of the note, faint at the
cutoff that is set and coloured where the loudest voice's envelope has it now, with the note's
harmonics standing under it. The waveform lanes show each voice's cycle as it leaves the filter,
so a pluck is seen closing from a saw to a sine.

### Sound effects

The built-in library covers all 128 General MIDI melodic programs in bank 0.
Orchestra Hit (55), Reverse Cymbal (119), Guitar Fret Noise (120), Breath Noise (121),
Bird Tweet (123) and Gunshot (127) play through after a short key press. Hold a note
for Seashore (122), Telephone Ring (124), Helicopter (125) or Applause (126).
Each of these ten instruments has its own MIDI export number, stereo width and level.
Numbers here start at zero.

**Sound Effects** (`auris.synth.sfx`) is for the short sounds a game makes: coins, shots,
explosions, jumps, menu blips. It is one oscillator — the chiptune shapes and the noise
register — under a small program that moves after the key is struck. What it makes is the
retro, 8-bit sound of sfxr and its descendants: right for chiptune and pixel-art games, wrong
for realistic or cinematic ones, which want recorded sounds instead.


* **Pitch Slide** moves the pitch at a constant rate in semitones per second, with **Slide
  Acceleration** on top; **Pitch Jump** steps it once by an interval after **Jump Time**, which
  is the second note of a coin; **Retrigger Rate** restarts the slide and the jump, so a rising
  slide becomes a stepped power-up.
* **Pulse Sweep** narrows or widens a square, **Cutoff Sweep** and **High-pass Sweep** move the
  filters in octaves per second, and **Flange** with **Flange Sweep** combs the sound with a
  moving delay.
* The envelope is **Attack**, **Hold** and **Decay**, with **Punch** starting the hold louder. A
  **One Shot** effect plays its whole envelope however briefly the key is held, because an effect
  is triggered rather than performed; switched off, the hold lasts as long as the key, for alarms
  and engines.
* **Crush Rate** holds samples at a lower rate and **Bit Depth** quantises them.

The noise starts from **Seed** on every note, so a noise effect sounds the same each time it is
played. Above the knobs, **Generate** writes a whole patch for a kind of effect — pickup, laser,
explosion, power-up, hit, jump or blip — and **Mutate** nudges about half the controls of the one
there is. A generated effect is meant to be played from middle C; its pitch is in **Transpose**.
Each press is one undo step, and what the project keeps is the knob values, not the draw, so the
effect still sounds the same after the recipes change. Agents reach the same buttons through the
`design_sfx` tool, which takes the category and the seed.

### Electronic drums and kick basses

Drum machines and heavy low end built the way the analogue machines built theirs — oscillators,
noise and filters, written down as formulas, with no recording anywhere:

| Id | Name | What it is |
| --- | --- | --- |
| `auris.synth.electro_kit` | Electro Kit | The analogue drum machine: booming sine kick, two-tone snare, clap, metallic hats, cowbell |
| `auris.synth.edm_kit` | EDM Kit | A club kit: a short, hard, clicky and distorted kick, a wide clap and crisp hats |
| `auris.synth.trap_kit` | Trap Kit | A long, distorted sub-bass boom of a kick, a tight snare and fast hats |
| `auris.synth.boom_bass` | Boom Bass | The trap "808": the kick's long sine boom played from the keyboard, gliding between held notes |
| `auris.synth.kick_bass` | Kick Bass | The club kick bass: every note a hard, distorted kick tuned to its key |
| `auris.synth.sub_bass` | Sub Bass | A clean, sustained sine sub-bass |

The three kits share one set of controls and sit on the General MIDI keys: 35 a lower, longer
**boom kick**, 36 kick, 37 rim, 38/40 snare, 39 clap, 42/44 closed and 46 open hat (a closed hat
chokes an open one), 41–50 six toms tuned by key, 49 crash, 51 ride, 56 cowbell. A drum track that
picks one starts with those pads already named in its lanes.

The kick is a sine whose pitch falls exponentially from **Kick Punch** octaves above its **Kick
Tune** onto it — the punch, then the boom — with a filtered **Kick Click** on top. **Kick Drive**
puts it through `tanh`: a little rounds it, a lot squares the boom off into the odd harmonics that
let a sub-bass be heard on speakers too small to play its fundamental. The snare is two damped
sines under high-passed noise (**Snare Snap**); the clap four bursts of band-passed noise inside
30 ms, then a tail; the hats and cymbals six inharmonic square oscillators and noise (**Metal**
balances the two) through a high-pass and a band-pass.

The three basses are one monophonic voice with the same punch, click and drive, a tone low-pass
and an ADSR. With **Glide** above zero, a note played while another is held slides to it rather
than striking again.

All six open in the instrument window the way the synthesisers and physical models do. A bass
draws its sounding note as one cycle and, beside it, the first quarter second of a note — the
punch falling onto the pitch under its envelope — and the drive's transfer curve; a kit draws each
pad it is sounding as the last moments of its own output, the kick as struck, and the hats' six
square oscillators' harmonics under their filter. The pictures take a drag: punch time and punch,
drive, kick decay and punch, hat tone and metal.

The pitched voices open in the same view the physical instruments do. Where a physical model
draws its strings, **Oscillator waveforms** draws one cycle of each sounding voice — two periods,
so the join shows — at the height its envelope has reached: an FM note's bright attack visibly
settling into a sine, a pulse narrowing as its duty cycle is turned, a triangle breaking into the
bit depth's steps. At rest the first lane holds the patch's own cycle, faintly. Hold on a waveform
to play its note, louder the farther from the centre line; it stops when let go, as a key does.

Under it, the patch as a picture. For **FM 2-Op**, the two operators — the modulator at its
ratio, the carrier, and the depth between them, live while a note sounds — and the **sidebands**
that depth throws out: frequencies as multiples of the note, amplitudes from the Bessel functions
of the depth, faint for the note's start and coloured for the loudest voice now. An integer ratio
puts every line on a harmonic; 3.5 puts them between. For **Chiptune**, **one cycle** as the
waveform, pulse width and bit depth make it, and its first sixteen harmonics.

Both pitched voices have a **vibrato**, in three controls: **Vibrato Rate** in hertz, **Vibrato**
— how far this *sound* wobbles, whatever anybody is doing with a controller — and **Mod Depth**,
how much further the modulation wheel can push it. `Vibrato` starts at zero, so a patch nobody has
touched sounds exactly as it did before any of this existed; `Mod Depth` starts at half a semitone,
because a wheel that does nothing until a parameter is found is a wheel nobody discovers.

The LFO is per voice and restarted at each note on, so a chord struck together wobbles together —
a single instrument-wide one would have every note somewhere different in its cycle, and the chord
would arrive detuned by however far the wheel happened to be up. It keeps running when the depth is
zero, so turning the wheel up mid-note picks the cycle up where it would have been instead of
jumping.

A plugin's window draws its continuous parameters as **knobs**, packed side by side, and its
switches and choices as rows between them, in the plugin's own order. Drag a knob up or to the
right to turn it up; hold **Shift** to turn it a fifth as fast; the arrow keys, Home and End move
it once Tab reaches it; a double click puts it back to its default; a right click offers the same
menu a slider does (a typed value, automation). A turn is one Undo step however long it takes.
The mixer's volume, pan and send levels stay sliders, because a single value on its own row reads
better along a line.

A plugin carrying all four of attack, decay, sustain and release draws them as **the shape they
are**, above its knobs: a polyline with a handle on each corner, dragged the way Logic drags one.
The attack and release corners move along the time axis and the middle one moves in both — sideways
is how long the fall takes, upwards is how far it falls to, which is the pair a hand is reaching for
anyway. The time axis is cube-rooted rather than proportional, because a default five-millisecond
attack against a two-second range is a quarter of one per cent, and a handle a pixel wide is a
control that does not exist. The knobs stay: a graph is how a shape is found and a number is how
it is said, and neither answers for the other. All four or none — the drum synth has a decay and
nothing else, and inventing two corners for it would be a picture of something that is not
happening.

## The log

**View → Log** (`⌘⌥L` / `Ctrl+Alt+L`) opens a panel holding the last five hundred records the
application wrote. It is off by default and remembered in `layout.json` with the rest of the
furniture.

It exists because a DAW is *meant* to fail quietly: a SoundFont whose file has moved costs one
track its sound rather than the session, an unknown plugin is substituted, an engine command
dropped under load is dropped. All of that is logged — and until this panel the log went to a
terminal, which a release build does not open and which nobody launching from an icon has ever
looked at. The result was a track that went silent and said nothing about why.

Newest line first, because the reason anybody opened it is the thing that just happened. The
log's panel icon turns amber while there is a warning or an error nobody has looked
at, which is the only part of this that a person who has never opened the panel will see.

A **release build has no console at all** — `windows_subsystem = "windows"`, so double-clicking
`auris-studio.exe` opens the window and nothing else. A debug build keeps its terminal, because
`cargo run` and `RUST_LOG=debug` are how this is worked on, and the records go to both.

**The records are also written to disk**, one file per launch, because the panel is memory and a
crash takes memory with it. **Help → Open Log Folder** (or the button on the log panel) opens the
folder: `~/Library/Logs/Auris Studio` on macOS, where Console.app lists it too,
`%LOCALAPPDATA%\Auris Studio\Logs` on Windows and `~/.local/state/auris-studio/logs` elsewhere;
`AURIS_LOG_DIR` moves it. The newest ten launches are kept, and one launch's file stops at 8 MiB.

**A panic writes a crash report** into `crashes/` in the same folder: the build, the platform,
what panicked and where, a backtrace, and the two hundred records before it. The next launch's
start screen offers to turn it into an Issue draft, once; dismissed, it stays on disk, and
**Help → Report a problem…** lists the newest report as an excerpt to review and allow like the
others. A native crash inside a hosted plugin does not unwind and leaves no report — the launch's
log file, which is written line by line, is what is left of it.

The library panel is a tree: instruments, SoundFonts, singer voices and effects, each opening into
groups rather than a flat list — the plugins by category, a font by the banks it declares. Every
branch remembers whether it was left open. Clicking an instrument sets it on the selected track,
clicking an effect appends it to that track's chain.

**Every row carries a colour mark**, and the marks line up into a column down the left of the
panel. A plugin wears its category's colour and the category heading wears it too, so where one
group ends and the next begins is answerable without reading a word. A font's sounds are banded
eight at a time, which is General MIDI's own division into sixteen families — Piano, Organ,
Guitar, Bass — and is what makes a hundred and twenty-eight rows of small grey text into something
an eye can find a place in. The percussion bank is one band rather than sixteen: its patches are
kits, not programs.

Nothing in the panel *depends* on the colour. Every coloured row has its name and its number
beside the mark, the mark is never the text, and the hues are placed as far apart on the wheel as
their count allows and then walked outwards until each one clears 3:1 against the surface it is
drawn on — in all four colour schemes, which is checked rather than eyeballed.

## Physical instruments

The library includes **Physical Piano, Electric Piano, Harpsichord, Organ, Hammered Strings, Guitar,
Electric Guitar, Bass, Harp, Folk Plucked, Sitar & Banjo, Strings, Folk Bowed, Mallet, Handpan,
Bell, Timpani, Melodic Percussion, Reeds, Saxophone, Folk Reed, Whistles, Bamboo Flute, Vessel
Flute and Brass**, plus **Physical Choir, Physical Drums (Stick, Wire Brush and Orchestra modes),
Physical Percussion and Botanical Foley Kit**, with no sample files to install. New melodic
tracks start on Physical Piano. Each is a model of the instrument itself — a hammer's felt, a
bow's pressure, a reed's stiffness — and its editor shows the strings, the soundboard and what
excites them as it plays.
See [physical instruments](physical-instruments.md) for the models, controls and composition use.
## Importing a SoundFont of your own

**File → Import SoundFont…** — or dropping the file on the window — reads an `.sf2` and puts its
sounds on the shelf. The library panel lists every imported font; opening one shows the banks it
declares and opening a bank shows its sounds, and clicking a sound points the selected track at
it — switching that track to the sampler in the same edit, so it is one click and one undo step
rather than two.

**The reading happens away from the window.** A two-hundred-megabyte font, and an audio file that
has to be decoded and resampled to the project's rate, are both read on a worker thread: the status
line says which file is being read, and everything else — playback included — carries on while it
is. Files dropped together are read one at a time, so a folder of takes does not arrive in memory
all at once.

**The font is kept in the application's own folder.** Importing places the file in `SoundFonts/`
inside the configuration folder, and that is the file the library and every song then name — not
the one you picked. So the downloads folder it came from can be tidied afterwards and the songs
that play it go on playing. Where both are on one drive the placing is a hard link, which costs
no disk space and no time; across drives it is one copy. Taking a font off the shelf again leaves
that file where it is, because an older song may still play it.

A project stores the font's *path* and names each sound by bank and patch, never by position in
the list. That is what makes a piece saved last week open playing the same instrument: a position
moves the moment anyone edits the file. The samples themselves stay out of the document, so a
project referring to a two-hundred-megabyte orchestral set is still a few kilobytes of JSON, and
a font whose file has gone costs one track its sound rather than costing you the session.

A font is *not* copied into the project folder, unlike imported audio — see
[The project folder](#the-project-folder). One font is shared by every project that uses it, and
paying two hundred megabytes per project to shorten a path would be a poor trade. What the
document keeps instead is enough to recognise the file again if it moves: its name and its size.
A file of that name and size put back in `SoundFonts/` is found the next time the song opens.

**A font that cannot be found is said, with the tracks it silences.** Opening the project shows
which SoundFont is missing and which tracks play it, those tracks read *No sound* in their
headers, and the song check reports each as a silent track whose SoundFont is not loaded. A font
no track plays is not mentioned: every project names each font that was in the library when it
was saved, and the absence of one the song does not use costs it nothing.

Playback is `rustysynth`, which both parses the format and renders it. Building the synthesiser
happens off the audio thread; what runs on it allocates nothing.

### Shaping a font

A SoundFont plays through the **sampler**, the same instrument that plays a song's own recordings,
and takes the same controls: Level, Fine Tune, and an Attack, Decay, Sustain and Release.

A font plays the envelope its author gave it until the **Envelope** switch is turned on, and the
envelope graph and its four controls are hidden until then. With the switch on, every note takes
exactly the shape the controls and the graph show, in place of the font's. That is the only way the
controls can reach a piano, whose own envelope decays for ten seconds or more towards no sustain
at all — making the controls add to the font's times and scale its sustain was tried first, and
the decay and sustain made no audible difference. The cost of the switch is a font's tracking of
the keyboard: a piano's low notes ring for longer than its high ones, and while the switch is on
they all take the same decay. A change reaches the next note, not one already sounding.

Key Tracking and the loop are a recording's controls and are hidden while the sampler plays a font,
which maps its own keys and loops its own samples. Recordings have no envelope of their own, so
they always play the controls' shape, and the switch is not shown for them. Loading recordings onto a track that plays a
font replaces the font and keeps the level, tuning and envelope; choosing a font sound for a track
playing recordings does the same the other way.

The envelope is changed inside the synthesiser, voice by voice, so a font keeps its full polyphony,
its drum kits' choke groups and its expression controller.

An export ends where the song does, plus whatever tail its effects report: an instrument reports
none of its own, so a long release on the song's final notes is cut off there unless an effect such
as a reverb carries the render past it.

## Built-in effects

| Id | Name | Notes |
| --- | --- | --- |
| `auris.fx.gain` | Gain & Pan | Constant-power pan law, stereo width, phase invert |
| `auris.fx.eq` | Equalizer | Six bands (HP, low shelf, two peaks, high shelf, LP) with a live response curve |
| `auris.fx.compressor` | Compressor | Soft knee, gain-reduction metering, keyable from another track |
| `auris.fx.delay` | Delay | Ping-pong, damped feedback |
| `auris.fx.reverb` | Reverb | Freeverb-style comb/all-pass network |
| `auris.fx.distortion` | Distortion | Soft clip, hard clip, wavefolder, bitcrusher |
| `auris.fx.guitar_amp` | Guitar Amp | Eight-times oversampled saturation, tone stack, open/closed speaker coloration |
| `auris.fx.cabinet` | Guitar Cabinet | Coupled cone breakup, open/closed box air resonance and off-axis mic placement (1x12, 2x12, 4x12, 1x10) |
| `auris.fx.granular` | Granular Cloud | Causal octave-bandlimited grain cloud, crystal shimmer and tempo-synced micro-glitch stutter |
| `auris.fx.limiter` | Limiter | Lookahead with 4x FIR peak detection and 0.1 dB guard band for inter-sample peaks |
| `auris.fx.filter` | Filter | One resonant low-pass, high-pass, band-pass or notch whose cutoff glides, for automated sweeps |
| `auris.fx.ring_mod` | Ring Modulator | Multiplies by a sine carrier: every partial becomes a pair either side of it |
| `auris.fx.pitch_shift` | Pitch Shifter | Two crossfaded delay taps; ±24 semitones and cents, automatable, faintly grainy on sustained tones |
| `auris.fx.transient` | Transient Shaper | Attack and sustain gains from how fast the level changes, not how loud it is |
| `auris.fx.gate` | Gate | Threshold, attack, hold, release and a floor; every channel shares one gain |

There is no convolution reverb: an impulse response is a recording, and an effect's settings are
a list of numbers, so it would need a sample bank of its own the way the sampler has one.

Effects can be chained on any track and on the master bus. A chain that looks ahead — the limiter
does — hands its audio back late, so every other track is held back to match it and the parts stay
in step with each other. An export renders the resulting lead-in and drops it, so the file still
lines up with the timeline.

Clicking an effect opens its controls in a floating window. Every control is built from the
parameters the plugin declares, so a plugin you have never seen has an editor; the built-in ones
draw a picture as well.

**Dragging an effect reorders the chain.** Take hold of its name and move it over another slot in
the same strip, in the inspector or on the mixer; the chain rearranges as the pointer travels, so
what you are looking at is the order itself rather than a line predicting it. Dropping it on the
empty slot at the end puts it last. The chevrons beside each row do the same thing one step at a
time, and the menu on each slot still offers bypass, reorder and remove.

**An effect can listen to another track.** The compressor does, and so does any CLAP or VST3 plugin with a
sidechain input — those are the slots whose menu has a **Sidechain** row, and whose window carries
one under its title. Pick a track there and the effect keys off *that* signal instead of the one
passing through it: a bass compressor pointed at the kick pulls the bass down when the kick lands
and leaves it alone otherwise, which is how a low end with both in it stays legible.

What the effect hears is what the source puts into the mix — its own chain, fader, pan and mute.
So pulling the kick down ducks less, and muting it stops the duck altogether. The list only offers
tracks that can actually be used: one that would leave a strip waiting for itself is not on it, and
neither is the track the effect is sitting on. Deleting a track clears the keys read from it.

**Every built-in effect shows what it is doing.** Its picture stands beside its controls: the curve
of a compressor with the signal riding on it and the last four seconds of gain, the echoes of a
delay on either side, the grains of a cloud, the two reading heads of a pitch shifter, the cones of
a cabinet swinging behind the microphone. It is taken from the effect as it runs, so automation, a
sidechain and a cutoff still gliding to its place are all in it. While nothing is playing it is
worked out from the controls instead, and turning one still moves the curve it sets. The corner of
the card says which of the two it is — **Live**, **Waiting for audio**, or **Bypassed**, when the
signal is going past the effect unchanged.

**The equalizer draws its curve.** The spectrum going into it sits behind, the response it is
making is drawn over that, and each band that is switched in has a node on the curve:

* **Drag a node.** Sideways is the frequency, up and down is the gain.
* **The wheel over a node** narrows the band — forwards for tighter, back for wider.
* A high-pass or low-pass node moves **sideways only**, and sits on the centre line. Those shapes
  have a corner, not a level; the gain the knob offers is a number the audio never reads.
* A band that is switched **off** has no node and is not on the curve. Its **On** button in the
  list below is what puts it there.

The knobs under the graph do everything the nodes do and reach a little further — a band can be
set below the 30 Hz the display starts at, and Q is a number as well as a gesture. A graph is how a
shape is found; a number is how it is said.

**An instrument with an amplitude envelope draws that**, on the same principle: attack, decay,
sustain and release are one shape with three corners to drag, not four numbers to imagine.

## Recording

Click an audio track, press **Record** in the transport — or `R` — and play. Pressing it again
stops the take and puts it on the timeline as a clip, at the position you were hearing when its
first sample was captured. The transport rolls when you start, so a take recorded against the rest
of the song lines up with it.

**The round trip is taken off.** What you hear leaves the speaker later than the playhead says —
by the output buffer, the device and any delay compensation the mix carries — and what you play
reaches Auris later again by the input's own latency. Auris measures both from the timestamps the
two devices report and moves the take back by their sum, so an overdub lands where it was played
rather than a few tens of milliseconds behind. Where the devices' clocks give no believable
answer, the take lands at the playhead as it did before.

**The selected audio track is where the take lands**, and its **R** button is outlined to say so
before you press anything. Selecting another audio track moves the take with it; selecting a track
that could not hold one — a bus — leaves nowhere to record, and Record says that rather than
reaching past it for the nearest audio track. Record on an instrument track records **notes**
instead; see [Playing a MIDI keyboard](#playing-a-midi-keyboard).

**Filling that R button in aims a take somewhere other than where you are looking**, which is the
only thing the selection cannot say: record the vocal while you read the drum part. It stays where
you put it until you click it off, and clicking it off hands the aim back to the selection. Only
audio tracks show the button at all.

**Arm several tracks and they all record**, each from its own input channel — a band goes down at
once, one file and one clip per track. A track takes the whole device where that is a pair or less
— a laptop's microphone, a stereo interface — and a single channel otherwise: the lowest one
nobody else is reading. So arming four tracks on a four-input interface gives you inputs 1, 2, 3
and 4 without choosing anything, and recording one track through a stereo interface records both
sides the way it always did. The status line names the input each time, because the button is one
lamp and cannot.

**To choose the input yourself**, right-click the track — in the arrangement or in the mixer — and
open **Record Input**. Every channel is offered on its own and every pair together: a microphone
is one input and a stereo keyboard is two. Picking one arms the track as well, so it is also how
you arm a track on something other than what was picked for it. Inputs are numbered the way they
are printed on the interface, from 1.

Two things follow from there being one device rather than several:

* **A channel the interface does not have records silence.** An arm outlives the box it was made
  for, so a project armed to inputs 5-8 opened on a laptop gives you those tracks silent rather
  than four copies of the built-in microphone.
* **Every track can monitor at once**, up to eight, each through its own input channels: the
  singer hears the microphone their take will be made of, at their own track's fader and through
  its effects. Past eight it says so rather than quietly listening to fewer — every ring is made
  when the device opens, because the input callback may not make one while it is running.
* **Every armed track has its own meter**, a thin bar to the left of the one that shows what the
  track puts out. It reads the channels that track is armed to, so four microphones are four
  readings rather than one number for the interface — which is what the transport bar's input
  meter is, and stays. It appears only while the track is armed and something has the device open.

**Recording needs a saved project**, and pressing Record on one that has never been saved opens
the save dialog rather than refusing. The take is written straight to disk while it happens, into
the project folder's `Audio/`, so a project with no folder has nowhere to put it — and inventing a
temporary directory would mean leaving an hour of playing somewhere the machine tidies up. Files
are named after the track and numbered from the first free number: `Vocals 1.wav`, `Vocals 2.wav`.

After that first save, recording uses the project's existing folder. Save explicitly to keep
subsequent document changes; [Autosave](#autosave) maintains a separate private snapshot.

Takes are **32-bit float**, and there is no bit depth to choose. Every integer depth is a decision
about how much of a performance to throw away before anyone has heard it, and float cannot clip —
a singer who leant in on the last chorus is recoverable rather than square.

The input device is chosen in **Settings → Audio**, separately from the output. Choosing one does
not interrupt playback: it is opened only while a take is running.

Two things worth knowing:

* **The input and output run on separate clocks.** The take is pinned to the timeline at its first
  sample, and after that its length is counted at the input device's own rate. Between two
  different pieces of hardware those rates differ very slightly, so an hour-long take can end up a
  few frames long. Nothing corrects for it, deliberately: a take that is visibly a few frames out
  can be nudged, and one that has been quietly resampled cannot.
* **A disk that stalls costs frames**, and you are told how many. There is over a second of slack
  before that can happen. If it does, the take is still usable — but everything after the gap has
  moved earlier by that much.

## Counting in

Right-click the metronome button to choose a count-in: **No Count-In**, or one to four bars. Then
press Record from a standstill and the click counts those bars before anything moves — the song
does not play, the playhead sits where the take will begin, and the transport bar shows the beats
left where it normally shows the take's clock.

* **Bars are counted in the meter you are in.** Two bars of 7/8 is fourteen beats; two bars of 6/8
  is four, because 6/8 is felt in two. The tempo is the one where the take begins, and it does not
  change part way through the count.
* **It counts at bar one as well.** The count is a pause in front of the playhead rather than a
  stretch of timeline before it, so a song that starts at the very beginning is counted in like
  any other.
* **The click sounds whether or not the click is on.** Turning it on for the count and off for the
  take is the ordinary way to work, so the count-in does not ask you to leave the click running.
* **Already rolling? No count.** Pressing Record over a song that is playing starts recording at
  once: the bars are already going past.
* **Recording starts immediately, and the count is trimmed off.** The file in `Audio/` therefore
  holds the count as well — a lead-in you played early is still there if you want it back.

## Punching in

One bad bar in a good take does not need the take recorded again. Right-click the ruler → **Punch
In Here** and **Punch Out Here** to mark the stretch, or **Punch Over Cycle Region** if you have
already been looping the bars in question. The title bar's punch button — the cycle's outline
with a record dot in it, or `⌘P` / `Ctrl+P` — switches it on, and the region is washed over the
timeline in red for as long as it is.

Then record as usual: roll from a bar or two before, play through, and **only what falls inside the
region is kept**. The transport rolls out of the take on its own at the punch-out, which is the
part nobody can do by hand with an instrument in both.

**A punched take removes what it lands on**, on its own track and only where the new clip covers.
That is the point — the bar you were fixing would otherwise play behind the fix. A clip that spans
the region comes back as two, keeping the parts outside it, and the whole thing is one Undo.

Two details worth knowing:

* **Record is still pressed by hand.** Punch says what a take *keeps*, not when one starts. A
  transport that began writing to disk because the playhead crossed a region set an hour ago is one
  nobody would leave rolling.
* **The file holds the whole take**, not just the punch — it is in the project folder's `Audio/`
  under the track's name. If the punch was set to the wrong bar, what you played is still there.
  If nothing at all fell inside the region, the status line says so and the file is still kept.

## Hearing yourself

The **I** button on an audio track's header — or `U` — plays the live input through that track, so
you hear what you are playing. It goes in where the track's own material does: through its effects,
its fader, its pan and wherever it is routed. A singer hears themselves through the reverb they are
about to be recorded into, at the level the fader is set to, and a muted track stays silent.

It works with the transport stopped, which is when you set a level in the first place, and it does
not need a take running. Recording and monitoring are independent switches on the same device.

**A switch per track**, like the arm: press **I** on as many as you like and every one of them
plays, each through its own strip. Each plays the channels *that* track is armed to read, so a
track armed to input 5 monitors input 5, one armed to 7-8 monitors that pair, and one that is not
armed monitors the first pair. A band therefore hears itself the way it will be recorded — each
player through their own fader, their own effects and their own microphone.

**Eight at once** is the limit. Every path back into the mix is a buffer that has to exist before
the input device starts running, so they are made when the device opens rather than on demand; the
ninth says so instead of quietly listening to fewer.

**Software monitoring costs latency and an interface's own does not.** The signal has to travel
input device → Auris → output device, and Auris holds three blocks of buffer in the middle so the
two devices' unsynchronised clocks cannot run it dry. At a 512-frame block that is around 32 ms on
top of what the hardware costs. If you are recording through an interface with direct monitoring,
use that instead — and use only one of the two, because both at once is hearing yourself twice, a
few milliseconds apart.

That is why it is a switch rather than something that happens whenever a track is armed, and why
the status line names the cost every time you turn it on.

**If the monitor breaks up, the status line says how many times.** The two clocks drift, and once
the gap between them stops being usable Auris jumps back to the live edge rather than replaying
what you have already heard. A handful over a long session is normal; a steady stream means the
machine is not keeping up with the block size, which **Settings → Audio** can change.

## Autosave

Auris keeps a recovery snapshot in the session's private working folder about every thirty seconds
while there are unsaved changes. This also works before the first save, and waits for a drag to
finish. Successful snapshots are silent; failed writes are reported on the status line.

The project file and the title bar's unsaved mark stay unchanged. **Save** or **Save As** writes
your changes to the permanent project and clears the older snapshot. Closing without saving keeps
the last manually saved version.

After an interrupted exit, the next launch offers abandoned snapshots from newest to oldest.
**Recover** opens the snapshot as an unsaved document, so saving it is always a deliberate choice
and never overwrites the original project automatically. **Discard** permanently removes that
snapshot; **Not Now** leaves it available for a later launch. Workspaces still owned by another
running Auris process are locked and never appear in this list.

Autosave is on by default. **Settings → General → Autosave** turns it off.

## History

**View → History** (⌘⌥Z, or Ctrl+Alt+Z on Windows) opens a panel listing the song's past. At
the top are the edits an Undo walked back from: a new edit after Undo keeps those steps instead of
discarding them, and **Restore** returns to them. Below are the saved versions, newest first: one
at every save, one before and one after every agent request, with the request's words underneath,
and any you name with **File → Name Version…**. Choosing a version shows what has changed since
it, in tracks, clips, notes and bars. **Restore** brings it back as a single edit, which Undo takes
back. **Listen** plays the version in the song's place without changing it, so you can switch
between the two while the song plays; press it again, or **Hear Current Song**, to go back. Any
edit, or hiding the panel, also goes back to the song. Before the first save the versions are kept in the session's working folder, and Save As
carries them into the new project folder.

## The project folder

A project is a folder, not a lone file. **Save As** creates it: choosing `MySong.auris` writes

```
MySong/
  MySong.auris        the document, pretty-printed JSON
  Audio/
    kick.wav          every audio file the song uses
```

Audio is copied in as it is imported, and the document refers to it *relative to the folder*. So
the folder is the thing you move, rename, copy to another machine, zip up or put in version
control, and it opens on the other side with nothing missing. That only holds while one folder
holds one project, which is why Save As creates the folder rather than trusting anyone to: two
documents sharing a folder would share its `Audio/`, and saving one under a new name would
silently leave both pointing at the same files. Relative paths are stored with `/` separators
whatever the platform wrote them, so a project saved on Windows opens on a Mac.

Because the document goes one folder deeper than the name you type, the system save dialog cannot
warn you about replacing one — it is asking about a path nothing is written to. Auris asks
instead, naming the project that would go. It also asks before New Project, Open Project, closing
the window or quitting throw away unsaved changes, since each of those clears the undo history
along with the document.

SoundFonts stay out of the project folder, for the reason given above. **File → Collect Assets into Project**
(or `auris collect`) copies those in too, for archiving a project or handing it to someone else —
explicit, because the bill is measured in hundreds of megabytes.

When a file has moved anyway, opening the project looks for it: in the project folder, and in the
directories the project's other files turned out to be living in. A font is confirmed by its
recorded size, so a different one wearing the same name is not quietly adopted. Anything found is
written back into the document, so the search happens once rather than on every open. Anything
genuinely gone is reported, and the project still opens with that one track silent.

CLAP and VST3 plugins are named by path too, but a path in a document is never enough to run one.
A plugin is loaded only from a **plugin folder**: the standard CLAP and VST3 folders for your
platform, and the folders and files you added in the plugin browser. A project that names a plugin
anywhere else — beside itself, on the disk image it arrived on — opens with that slot silent, and
the status line names the file. Add its folder to load it. Opening a project is opening a document,
and a document from somebody else must not be able to run code they put next to it.

A plugin whose file has gone is looked for by the id it was saved with, which outlives the file:
a plugin author can rename one or fold several into one, as AmiSynth did when Modular moved into
`AmiSynth.clap`, and a project opened on another machine names a path under somebody else's home.
After the project opens, the installed files in the plugin folders are asked which plugins they
hold — a file of the same name first, then the old folder, then the rest — each in a worker process
of its own, so the window keeps answering and a plugin that crashes takes nothing with it. Each one
found is pointed at in the document as a single step that **Undo** takes back, and the status line
says how many were relinked and names the files nothing installed holds. The change is unsaved
until you save, like any other edit.

## Key bindings

Every command is rebindable, and the settings window is where. Press a key onto a row and it takes
that key; ＋ gives the same command a second one; — leaves it with no key at all, which is a
different answer from putting the default back and used to be one nothing could say. Only what you
change is written to `keymap.json`, so a later change to a default still reaches you.

**Some rows start with no key.** Muting a track, soloing it, duplicating it, muting a clip: things
a right-click already reaches, common enough to want under a finger and not common enough to be
worth taking a chord away from everyone who wanted it for something else. The row is there, and
one press puts your key on it. It is the same "no key at all" that — produces, so a command you
gave a key and then took it back from settles where it started rather than in a third state.

A binding is captured the way *this* keyboard reported it and stored the way both keyboards spell
it, so a `keymap.json` kept in a dotfiles repository binds ⌘ on the Mac and Ctrl on the Windows
machine from the same line.

Bindings are scoped to where the keyboard is. Most of them are the window's and fire wherever you
are; some belong to one panel, and the row says which — **T** puts the next tool in the piano
roll's hand and does nothing while you are in the mixer. **Tab** and **⇧Tab** move between panels,
and the one holding the keyboard is outlined. Two commands on one key in *different* panels is not
a conflict and is not reported as one; a clash you could actually reach is shown, and allowed —
you may be halfway through swapping a pair over.

Nothing needs the mouse. **F10** drops open the menu bar this window draws for itself on Windows
and Linux; ← and → walk the menus, ↑ and ↓ the rows, Return runs one and Escape closes it. A
right-click menu answers to the same keys. While either is open every binding is out of reach, so
walking a menu cannot also run the command a letter is bound to.

## The command palette

**⌘⇧P** — Ctrl+Shift+P on Windows — opens a box that finds any command by typing a few letters of
it. `nit` reaches New Instrument Track; a match at the start of a word counts for more than one in
the middle, so `save` puts Save above Add Audio Track. Every rebindable command is there with its
keystroke beside it, which is also how you find out a command *has* one.

Every row answers to its English name as well as to the one on screen, whatever language the
interface is set to. A window drawn in Japanese still finds Save by `save` — that is the name the
documentation, the keystroke chart and every other audio program use, and typing is not the moment
to make somebody switch alphabets. The same goes for the key search in the settings window, so a
query means the same thing in both lists.

It also sets values, which is the part that would otherwise mean a trip to a window or to a corner
of the transport bar: type `1/16` for the editing grid, `6/8` for the meter of the stretch the
playhead is in, a colour scheme's name to repaint the window, or `日本語` to switch language — the
languages are listed in themselves, since the person opening that list is the one who cannot read
what is currently on screen.

## Settings, where dotfiles can reach them

The search field at the top of Settings searches General, Audio, Agent and key bindings together.
Settings match Japanese and English labels and descriptions, regardless of the interface language;
space-separated words narrow the results. Matching sections keep their controls, so changes can
be made directly from the results. Clear the field, press Escape in it, or choose a tab to return
to the full page.

**General → Panel positions** assigns the library, piano roll, mixer, inspector, log and agent
to the left, bottom or right dock. A moved panel opens at its new position, replacing the panel
that dock was showing. The layout is saved for the next launch, and changes made through a panel's
own menu also appear in Settings.

Settings uses dropdowns for mutually exclusive choices, including language, pointer gestures,
audio devices and export formats. Open a selector with Enter or Space, move through its options
with the arrow keys, and press Enter to apply or Escape to cancel. Refresh devices on the Audio
page after connecting an interface.

The General page also offers an interface font picker and a colour theme editor. Choose an
installed font or return to the system default; the change applies to all application windows,
with fallback fonts retained for Japanese and other scripts. Create a theme from an existing
palette, give it a name, and enter its accent colour as `#RRGGBB`. The preview leaves the applied
theme alone until **Save and apply**. Saved custom themes can be selected and edited here.

**Glass effect** is enabled by default and can be switched off independently of the colour
theme. The choice is saved and applies to every application window. Presets include Solarized
Dark/Light, Iceberg, Dracula, Nord, Monokai, Rosé Pine, Cobalt and Catppuccin Mocha/Latte.
**Import theme…** reads VS Code JSON/JSONC themes and their local `include` files, adding a
custom theme without replacing existing presets. It maps the editor background, accent and
terminal palette to Auris; surface shades and text contrast follow Auris's readability rules.
Imported themes can be edited through the same theme editor.
To export the current VS Code palette, run **Developer: Generate Color Theme from Current
Settings** in its Command Palette and save the generated JSON, as described in the
[VS Code theme guide](https://code.visualstudio.com/api/extension-guides/color-theme#create-a-new-color-theme).

Every preset has its own eight track, clip and library palette colours, which the editor
copies when creating a theme. Changing the base updates inherited colours and keeps colours
already edited in the draft. Enter `#RRGGBB` for a
slot, or leave it blank to derive its colour from the accent. New tracks choose a slot by kind:
instrument, drums, singer, audio or bus. The library uses the corresponding colours, with effects
sharing the bus slot. A track's colour menu offers all eight slots; its clips inherit the chosen
colour. Changing the theme updates their appearance without changing the saved project.

Chord blocks, the current-chord readout and chord completion chips share seven I–VII colours.
The primary written numeral selects the colour: quality, accidentals, inversions and secondary
targets do not change it (`V`, `V7` and `V7/V` share V; `VII` and `bVII` share VII).
The theme editor provides an override for each degree; blank entries follow the first seven
track palette slots. Theme changes recolour the progression without editing its chords or keys.
Dragged blocks keep their degree colour with a stronger tint, and labels retain readable contrast.

Transport and indicator colours have their own editable palette: playback and normal meter
levels, warnings/solo and high levels, recording/clipping/errors, and mute. Every preset uses
colours from its own colour scheme. Blank entries follow the accent (playback), bus colour
(warning and mute) or drum colour (recording and clipping). Indicators adjust lightness for
readability, including on hovered controls. All track and master meters share these colours.

Piano-roll note colours use each theme's velocity gradient. The theme editor offers both
endpoints, intermediate points with editable positions (%) and colours, and a live preview.
Points can be added and removed; positions must be distinct and strictly between 0 and 100%.
Colours interpolate along the shortest hue arc between adjacent points. GitHub presets use
blue, purple and red, with no green in their track palettes, playback indicators or meters.
Blank endpoints follow the instrument and drum palette slots; explicit colours survive a base
theme change. Inherited intermediate points follow the base until edited.
Changing these colours only changes the display, not note velocities.
The displayed gradient adjusts lightness to stay visible against both piano-roll lane shades.

Preferences live in `~/.config/auris-studio/` on every platform — macOS and Windows included,
rather than `~/Library/Application Support` and `%APPDATA%`:

```
~/.config/auris-studio/
  settings.json       audio device, sample rate, buffer size, interface language
  progressions.json   the chord progressions you have kept
  keymap.json         key bindings you have changed from the defaults
  appearance.json     selected and custom colour themes, interface font
  layout.json         where each panel is docked, and how large each dock is
```

Five small JSON files, readable and hand-editable, in the directory a dotfiles repository is
already checked out over. Set `AURIS_CONFIG_DIR` to name a directory outright, or `XDG_CONFIG_HOME`
to move the parent. An installation predating the move keeps its settings: the old directory's
files are copied across on the first run, never over a file already in the new place.

## Export

The export dialog renders the whole project to WAV, FLAC, MP3 or Ogg Vorbis, faster than realtime.
WAV offers 16-bit PCM, 24-bit PCM and 32-bit float.
For Ogg Vorbis, choose Q3, Q5 or Q8 to set the variable-bitrate quality, with Q5 as the default.
The renderer keeps going past the last clip for as long as the effects take to fall
silent — the tails along a chain add up rather than overlap, because a delay feeding a reverb
keeps feeding it for the whole of its own decay — so nothing is cut off.

Choose a sample rate supported by the selected format. The renderer converts the sources to
that rate before exporting, preserving the piece's pitch and duration.

The cycle region exports on its own through *File → Export Cycle…*, or `auris render --loop`
from the command line. It writes exactly one repetition after warming up the instruments and
effects for at least one cycle and their reported tail duration. Reverb and delay carry into
the opening; no tail is appended, so the file can repeat at the marked boundary. Ordinary
whole-project and explicit frame-range exports continue to include their release tails.

An export asks first when a track has notes and nothing to play them with — its SoundFont or
sample was not found, or its instrument could not be loaded. It names each such track and what is
missing; *Export Anyway* writes the file with those tracks silent, and *Cancel* writes nothing.
Stems and videos ask the same question.

### Stems

*File → Export Stems…* asks for a folder and writes **one file per track** into it, named after
the track. `auris render Song.auris --stems Stems/` does the same from the command line.

A stem is the track **as it sounds when it alone is soloed**, which is not the same as the track
on its own: it carries the buses it is routed through, so a part sent to a reverb arrives with its
reverb rather than dry. That is the difference between a stem somebody else can mix with and a
file they have to rebuild the session around.

* **One file per track that makes a sound.** Buses do not get their own — what comes out of one is
  already inside the stems of the tracks feeding it, and exporting both would be that reverb twice
  over when the stems are added back up.
* **Muted tracks are left out** rather than written as silence, so what you get is the mix taken
  apart. A solo is ignored: it is how you are listening this minute, not what the piece is.
* **Two tracks of one name still make two files** — the second is numbered.
* **The master chain is in every stem**, because a stem is what the mix sounds like with one part
  in it. Where that chain is linear the stems add back up to the mix exactly; where it is a
  limiter or a compressor they will not, because each stem was limited on its own. Bypass it
  first if the stems have to sum.

Everything is rendered from one graph rather than one per track, so the hosted plugins are
instantiated once — but the rendering itself happens once per track, and a twenty-track project
takes twenty times as long as its mixdown. There is a progress bar and a Cancel; whatever was
finished before you press it stays on disk.

### Delivering game audio

A sound effect or a jingle handed to a game engine has to start on its first sound, sit at the
level the rest of the game was set to, and — for music — say where it loops. `auris render` does
all three:

| Option | What it does |
| --- | --- |
| `--format ogg` (or `-o name.ogg`) | Ogg Vorbis at quality 6, the format engines take for both music and effects |
| `--sections <folder>` | One file per section of the [structure lane](#the-structure-lane), named after its label (numbered when a label repeats) |
| `--intro-loop` | The lead-in before the cycle region and exactly one warm cycle, with the loop points written in |
| `--trim-silence` | Cut what lies under -60 dBFS before the first sound and after the last, keeping 1 ms before the attack |
| `--mono` | Fold to one channel |
| `--normalize-peak <dBFS>` | Set the sample peak |
| `--normalize-lufs <LUFS>` | Set the integrated loudness, holding the true peak under -1 dBTP |

Laying effects out one per section, each followed by a gap, and exporting with `--sections
cues/ --trim-silence --format ogg` turns a project into a folder of finished effects. Each section
is rendered without the tail that would run into the next one; the last keeps its tail.

Loop points are written as the `LOOPSTART` and `LOOPLENGTH` comments in Ogg and as a `smpl` chunk
in WAV, both in frames; FLAC and MP3 have no convention engines agree on and carry none. A looping
file is never trimmed, since that would move the loop. `--intro-loop` needs looping on and a cycle
region that holds the music, and is refused otherwise rather than writing a file that claims to
loop and does not.

Loudness needs at least 0.4 s of sound to measure (ITU-R BS.1770 measures whole 400 ms blocks), so
a short blip is refused with a pointer to `--normalize-peak`. When reaching the loudness target
would push the true peak past -1 dBTP, the gain stops there and the report says so.

In the window, *File → Export Sections…* writes one file per section into a folder, and the
export dialog of every audio export but stems offers the shaping: *Trim Silence*, *Mono*, and a
*Normalize* preset (peak at -1 or -3 dBFS, or -16 or -23 LUFS). The choices are kept for the
next export, like the format. Stems leave them out, since a stem trimmed or normalised on its
own no longer lines up with the others.

The mix export's dialog also offers *Intro + Loop* in WAV and Ogg: the same file as
`--intro-loop`, suggested as `Name (loop).ogg`. It is enabled only while looping is on and the
cycle region holds the whole song, takes *Trim Silence* away while it is on, and starts off on
every export, since it belongs to the song rather than to the habit.

Agents get the same through the `render` tool: an `.ogg` path or `format`, a `sections`
destination, the shaping fields and `intro_loop` (see
[delivering audio from an agent](agent-audio-delivery.md#game-audio)).

## GPU acceleration

`auris-gpu` runs the large, embarrassingly parallel offline reductions on the GPU through
[wgpu](https://wgpu.rs): waveform min/max/RMS extraction for clip drawing, and whole-file
loudness analysis. Every kernel has a CPU fallback, and the application runs correctly with no
GPU present.

Realtime per-block DSP deliberately stays on the CPU — a round trip to the GPU costs more
latency than an entire audio block is allowed to take.

## Frontends

The backend is a set of crates that know nothing about any UI, and each frontend is a thin
layer on top of the same [`Session`](../crates/auris-session) — one document, one engine, one
method per user command.

```bash
cargo run --release                 # the desktop application
cargo run --release -p auris-cli -- help
```

The command line tool exists as much to keep the split honest as to be useful: it drives the
identical session with no window and no audio device, so anything that leaks into the UI stops
compiling here.

```bash
auris progressions                             # every chord progression known by name
auris plugins                                  # every registered instrument and effect
auris soundfonts                               # optional libraries and whether they are installed
auris new song.auris --bpm 128
auris info song.auris                          # tracks, clips, duration
auris render song.auris -o song.wav --bit-depth 24   # --force to replace an existing song.wav
auris render song.auris -o hires.wav --sample-rate 96000   # hi-res: rendered at 96 kHz, not relabelled
auris collect song.auris                       # gather every file it uses into its folder
```

`auris render` and `auris video` refuse to write a file when a track has notes and nothing to play
them with — its SoundFont or sample was not found, or its instrument could not be loaded. They
name each such track and exit with a failure, because the alternative is a file that reports
success and is missing a part, or is silence from end to end. `--allow-silent` writes the file
without those tracks and says which they were once it has.

See [Agent composition and revision](agent-workflows.md) for sound/voice availability,
motif-preserving regeneration, effect chains, sidechains, parameter automation and Ollama settings.

`auris-mcp` is the third frontend: the same session behind the
[Model Context Protocol](https://modelcontextprotocol.io), over stdio, so a language model's
harness can drive it. The tools cover the loop of writing a song and hearing it —
`create_project` starts an empty project, `edit_notes` writes the parts note by note,
`render` turns a project into WAV files (the mix, or one per track), `describe` reads a
project back with every clip numbered, and `list_progressions` is the vocabulary of named
chord progressions. Answers are written for a reader that will act on the text: a rejected
edit names its fields, a render reports each file's length and peak.

The loop that *improves* a piece is `analyze`: the server renders the project and listens in
the model's place, reporting loudness and peaks for the whole mix, per named section — the
piece's dynamic arc as numbers — and, on request, per track alone. Against that answer the
model either edits the notes, or aims `edit_recipe` at generated clips
numbered by `describe`. Its `take` selects `{kind:"same"}` to follow the current harmony,
`{kind:"next"}` for new takes, or `{kind:"seed",seed:42}` for one exact seed.
`teach_progression` keeps a chord progression by name on
this machine, and `forget_progression` takes it back out.

The mix has a smaller loop of its own, one tool per hand on the desk: `mixer` reads the whole
board — every fader, pan, send and effect parameter with its range — `set_level`, `routing`
and `set_effect` move one each, and `section_gain` holds a track's (or the master's) gain at a
level across one named section, written as gain automation with short ramps so the fader keeps
ruling outside the stretch and holds on different sections compose. Where `analyze` says a
section is too loud, a part is buried or the master limiter is pinned, these move whole
decibels in one call instead of clawing tenths back through reseeding.

The arrangement can be edited in place, so one more part is an edit rather than a
recomposition: `add_track` puts a new track in an existing project — voiced by a built-in
instrument id (`list_instruments` names them) or by a musical sound hint, asked for by name
("Electric Piano 1") or program number. Supported families choose native models; other hints
can use an optional installed GM library. `add_part` writes a generated part (lead, chords, pad, arp, bass, or
the kit and its pieces) onto a track from the key and chords already under the song, keeping
its recipe so `edit_recipe` applies to it like any generated clip, and
`set_instrument`, `rename_track` and `remove_track` do what they say.

Notes can be placed one by one, which turns the composer around: `add_clip` opens an empty
clip, `edit_notes` places and removes notes by name and position ("F#4", bar 2, beat 3.5 —
removals and additions in one call), `notes` reads a clip back numbered in time order, and
`accompany` reads a melody clip and writes the key, the chords and a backing band under it
without touching a note of the tune — the same command as the window's accompany, so a model
and a person derive the same band from the same melody. The intended shape: the model writes
the tune note by note where it wants control, and derives everything else from the harmony
where it does not.

The song can also sing through this door. `add_track` with kind `singer` makes a track whose
notes carry lyrics; `write_lyrics` lays a phrase across a clip's notes one syllable each, kana
through the built-in table and anything else through the Japanese dictionary where one is
installed (`notes` reads the words back beside the pitches); and `sing` renders the track
through its voice model — chosen once with `voice`, an absolute path to the backend's voice
entry — into the take that playback and `render` then play. It uses the same rendering pipeline
as the window, including each backend's seed behavior, and preserves the result as audio.
The same tool set is available at both model doors.

Existing songs can be revised without composing a replacement. `inspect_composition` reads
the original specification separately from the current harmony, tempo, sections and clip
recipes. `edit_harmony` changes a specified bar range while leaving notes and the mix intact;
`edit_recipe` explicitly updates the parts that should follow it. `edit_recipe` changes one
clip's density, intensity, rhythm, octave or groove, retaining its seed and unspecified
controls. Hand-edited notes need an explicit replacement flag. `edit_clip` moves, duplicates,
splits, resizes, removes, mutes or freezes a note clip. `analyze_music` measures stored notes'
pitch range, density and exact bar-pattern repetition; these are descriptive measurements,
not an aesthetic score.

Every `track` argument also accepts a stable selector such as `id:4`, shown by `describe`
and `mixer`. IDs continue to address the same track after a rename, including in documents
that already contain duplicate names. Adding or renaming a track through the tools requires
a unique name. `edit_recipe` checks every targeted clip before changing
anything; hand edits require `replace_hand_edits: true`, just as with `edit_recipe`.

`section_gain` accepts either an absolute `gain_db` or a relative `gain_delta_db`. A relative
change shifts the existing envelope, preserves its shape and blends the adjustment in and
out inside the section. `mixer` lists the gain envelope's points and each section's midpoint
value, so a model can read the automation instead of mistaking the base fader for playback.

`render` can export a contiguous range with `start_bar` and `bars`, or a `section` label and
its 1-based `instance`. Repeated section labels require an instance. Range exports omit effect
tails by default; `include_tail: true` retains them. A requested range outside the arrangement
is refused. Whole-project exports retain their previous behavior.

`preview` uses the same range selectors for an audition of at most 120 seconds. It writes
a 24 kHz, 16-bit WAV without effect tails under `.auris-previews/`, leaving the document
unchanged. Both frontends return the absolute local WAV path and measurements; the client
can open the file in a local player or attach it in the panel. Both export paths
warn when the rendered signal would clip in an integer WAV.

A saved project keeps its versions in `.auris-history/`: one at every save, one on either side
of every agent request with the words the user typed, and any version someone names. Each
lists who made it and how many tracks, clips and notes changed. Save As carries the history to
the new folder. The `checkpoints` tool lists versions, names the current song, compares two
versions or one with the current song in tracks, clips, notes and bars, and restores one as a
single Undo step. Versions share the project's assets; they do not duplicate audio or replace
collecting assets for an archive.

Registering the server with a client is one line:

```bash
claude mcp add auris -- ./target/release/auris-mcp
```

A project open in the desktop application follows edits made through this door (or by
anything else that writes the file): the window watches the file's modification time and
accepts changes while the window holds nothing unsaved, or offers an undoable acceptance when
it does. Manual in-place saves refuse to overwrite a newer disk version. Autosave writes a
private recovery snapshot without overwriting the project file.
Accepting the changes retains the previous window document on the undo stack; Save As can
also preserve it separately. Cooperating writers serialize the check and save with a project
file lock.

The Agent Panel connects to a local Ollama server or an OpenAI-compatible API. Connection and generation
preferences live in Settings → Agent (Ctrl+, on Windows). The model picker and model-list
refresh remain in the panel. Its model runtime lives in the UI-free `auris-agent` library, linked into `auris-studio`. A dedicated
background thread handles the conversation while the UI remains responsive. `cargo run`
builds the desktop and its agent together.

Choose a provider in Settings and a model in the panel. Model discovery runs in the background too; the URL
and API-key environment variable name are saved in shared settings. Secrets remain in the
process environment. The transcript shows tool calls, results and the model's answer.

The model edits the current session through live commands, including an unsaved empty
project. `inspect_project` reads the current arrangement. The model chooses the musical
parts and writes them through flat track, clip and note tools. `edit_notes` applies bounded atomic patches/replacements using exact ticks and a
revision from `read_notes`; `edit_timeline` and `set_loop` control tempo/meter and looping.
Changes appear before the model's final reply. Existing music is preserved unless its
removal is explicitly requested. The song's title is its file name, which only the user sets
through Save As; `inspect_project` reports it, or no title while the document is unsaved. Save the
project normally when ready.

The panel can attach audio, stop a running turn and start a new conversation. Send with Enter or the Send button. Answers use selectable Markdown blocks with compact headings and indented lists; Copy Markdown copies the complete answer. Opening another
document rebinds the agent. In saved projects, successful
user/answer pairs are saved locally in `.auris-conversation.json` and resumed on the next
message. Context compaction summarizes earlier exchanges while retaining the latest two
verbatim, automatically or using Compact context. The text store has a final safety cap of
256 turns and one million characters; tool payloads and encoded audio are not retained. The current
selection is sent afresh with each message. New conversation clears the saved text memory.

The panel offers Read-only, Edit, Plan, Auto review and Bypass modes, operation
allow/deny rules, and confirmation before operations that require approval.
Codex and Claude Code also provide native file and shell tools. Auto review uses
a separate model conversation to review pending operations on the user's behalf,
returning uncertain decisions to manual confirmation. See
[Agent permissions and context compaction](agent-workflows.md#agent-permissions-and-context-compaction)
for mode semantics and keyboard commands.
