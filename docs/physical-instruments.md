# Physical instruments

[日本語](physical-instruments.ja.md)

Choose **Physical Piano, Electric Piano, Harpsichord, Organ, Hammered Strings, Guitar,
Electric Guitar, Bass, Harp, Folk Plucked, Sitar & Banjo, Strings, Folk Bowed, Mallet,
Handpan, Bell, Timpani, Melodic Percussion, Reeds, Saxophone, Folk Reed, Whistles, Bamboo
Flute, Vessel Flute or Brass** in the sound library. Each is a built-in plugin with its own stable
ID, such as `auris.physical.guitar`. New melodic tracks use Physical Piano. There are no sample
files to install. **[Physical Choir](physical-choir.md)** is a separate instrument with its
own page, and **Physical Drums (Stick, Wire Brush and Orchestral Percussion modes), Physical
Percussion and Botanical Foley Kit** apply the same modal and collision models to drum and foley kits.

Every one of them is a model of the thing itself, not a recording of it: what you turn is a
hammer's felt, a bow's pressure, a reed's stiffness, and the sound follows from that.

## How they are built

Two kinds of thing make sound in these instruments, and each is computed as what it is.

**What rings on its own** — a string's partials, a bar's or a bell's modes, the soundboard or
box they drive — is a bank of damped oscillators, one per partial, each with its own
frequency and decay. A piano note is up to ninety-six partials of each of its three strings.

**What only sounds while it is fed** — a string under a bow, the air in a pipe — is the wave
going round it, and the hammer, the bow's rosin, the reed and the air jet are solved against
that wave sample by sample.

| Instrument | What is modelled | What to turn |
| --- | --- | --- |
| Piano | A felt hammer that stiffens as it is driven in, thrown at one, two or three strings that share a bridge; dampers; every other string answering; a soundboard; the knock of the case | Contact hardness, excitation position, unison detune, sympathetic resonance, string stiffness, release (the dampers), damper noise, pedal noise |
| Electric Piano | An asymmetric tine over a tonebar pickup, a reed under an electrostatic pickup, or a tangent-struck string on a clavinet | Instrument (Tine, Reed, Clavinet), hammer hardness, pickup bark, tine bell, decay, damping, pickup position, stereo tremolo, damper noise |
| Harpsichord | Goose-quill plectra plucking one to three choirs of thin brass and iron wire (8'+8', 8'+8'+4', single 8', buff lute stop) over a spruce soundboard, with jack return noise | Registration, quill stiffness, pluck position, decay, damping, choir detune, soundboard, release, jack noise |
| Organ | Coupled 91-wheel tonewheel generator with foldback and key click, flue pipe ranks with chiff, cathedral reed tutti (Bombarde, Trompette, Clairon and breaking Plein Jeu mixtures), 60s transistor divide-down combo organ, 90s house fifth/sub organ, musette accordion, blues harmonica, or breath-shared melodica | Instrument, four drawbar groups, percussion, key click / chiff, drive, chorus / musette, vibrato |
| Hammered Strings | A light hammer on courses of thin wire over a shallow box | Hammer hardness, strike position, course detune, bridge damping |
| Guitar | Plucked strings moving in two directions at once, on a box with an air resonance and a top plate; the open strings nobody is playing answer through the bridge | Pick hardness, pluck position, damping, body, pickup blend (box to saddle), technique |
| Electric Guitar | Steel strings under a magnet, before the amplifier | Pick and pickup position, tone, pickup Q, decay per octave, technique |
| Bass | Plucked bass strings under a pickup, or on an upright's body; slapped, a thumb thrown at the string and the frets the string comes down on | Hardness, position, body (zero is electric, one is upright), tone, technique |
| Strings | Each player a string under a bow whose rosin grips and lets go; a section of one to four players; violin, viola, cello and bass bodies | Bow pressure, speed, position and response, players, instrument, vibrato, legato, technique, bow changes, finger noise |
| Folk Bowed | Skin-covered hexagonal erhu with qianjin slide, horsehair morin khuur, or wheel-rubbed hurdy-gurdy with drones and buzzing chien bridge | Instrument (Erhu, Morin Khuur, Hurdy-Gurdy), bow pressure, speed, position, damping, body & skin, chien & rosin grit, sympathetic & drone, vibrato, slide time, legato, technique |
| Harp | A gut or nylon string for every note, plucked open near its middle by a fingertip, on a long soundboard; left to ring | Fingertip hardness, pluck position, decay, damping, body, release (a hand laid back on the strings; at its top the notes ring on), technique, pedal noise, hand noise |
| Folk Plucked | Silk/nylon koto over a long paulownia body, skin-covered shamisen with passive sawari buzz ridge, or small-bodied nylon ukulele | Instrument (Koto, Shamisen, Ukulele), pluck hardness, pluck position, decay, damping, sawari buzz, body resonance, bachi & pick click, release, technique |
| Sitar & Banjo | Parabolic jawari bridge rolling contact with sympathetic taraf & chikari strings over a gourd, circular stretched-membrane banjo with 5th drone string, or paired-course fretless oud | Instrument (Sitar, Banjo, Oud), pluck hardness, pluck position, decay, damping, jawari buzz, sympathetic & drone, body & head, mizrab & pick click, release, technique |
| Mallet | A bar over a resonator tube or wooden box: marimba, vibraphone, xylophone, glockenspiel, celesta tine, or cantilevered toy piano rod | Bar, mallet hardness, strike position, tubes, tremolo, and on the vibraphone pedal noise and motor noise |
| Handpan | Tuned 1 : 2 : 3 dimpled steel dome with Helmholtz Gu port and adjacent-field bloom, slit tongue drum, or struck and wet-finger rubbed glass harp | Instrument (Handpan, Tongue Drum, Glass Harp), hardness, strike position, decay, damping, sympathetic bloom, warble, release, technique (Struck, Rubbed) |
| Bell | Paired modes that beat as they ring: a cast bell, a tubular bell, a handbell, a singing bowl (struck or rim-rubbed) | Bell, hardness, where round the rim it is struck, warble, technique |
| Timpani | A head whose modes the kettle's air brings to a fifth, an octave and a tenth over the note, struck with felt, once or in a roll | Mallet hardness, how far in from the rim it lands, decay, damping, release, technique, roll rate |
| Melodic Percussion | Twin-hide nagado taiko with air-coupled barrel and rim clack, concert melodic tom, 80s swept synth drum, split-pair agogo bell, or slotted woodblock | Instrument (Taiko, Melodic Tom, Synth Drum, Agogo, Woodblock), stick hardness, strike position, pitch sweep, decay, damping, shell & noise, release, technique (Single, Roll), roll rate |
| Reeds | A reed valve on a cylinder of air closed at the reed, a clarinet; or on a cone, an oboe, a cor anglais and a bassoon | Instrument, breath pressure, reed stiffness, breath noise, attack, vibrato, legato, technique, breathing, lung capacity, key noise |
| Saxophone | A single-reed valve on a wide parabolic-flared brass cone with bell radiation, growl and subtone: alto, tenor, soprano, baritone | Instrument, breath pressure, reed stiffness, breath noise, attack, release, vibrato, legato, technique, breathing, lung capacity, key noise |
| Folk Reed | Arm-squeezed bagpipe with conical chanter, three drones and finger grace cuts, flared-brass-bell shanai with shruti drone, or wide-reed apricot-wood cylindrical duduk | Instrument (Bagpipe, Shanai, Duduk), breath pressure, reed stiffness, breath noise, bag & shruti drones, bell & wood, slide time, attack, release, vibrato, legato, technique (Normal, Grace Cut, Flutter), finger noise |
| Whistles | An air jet across the window of an open pipe: a tin whistle, a flute, a piccolo, a recorder | Instrument, breath pressure, jet shape, breath noise, attack, vibrato, legato, technique, breathing, lung capacity, key noise |
| Bamboo Flute | End-blown shakuhachi with meri head-nod and mura-iki breath burst, dizi coupled to a nonlinear dimo reed membrane, or closed-pipe pan flute | Instrument (Shakuhachi, Dizi, Pan Flute), breath pressure, jet shape, breath noise, dimo membrane, meri head-nod, attack, release, vibrato, legato, technique |
| Vessel Flute | Closed-cavity Helmholtz resonator with quarter-period jet delay and no pipe harmonic series: terracotta ocarina, blown glass bottle, or unglazed clay xun | Instrument (Ocarina, Blown Bottle, Xun), breath pressure, jet shape, breath noise, vessel tone, breath scoop, attack, release, vibrato, legato, technique (Normal, Overblown Chiff, Flutter), finger noise |
| Brass | Lips buzzing as a valve into a tube that flares into a bell; the wave steepening on its way there, open or muted: trumpet, horn, trombone, tuba | Instrument, mute (Open, Harmon, Straight, Cup), breath pressure, brassiness, breath noise, attack, vibrato, legato, technique, breathing, lung capacity, key noise |

Every model also has **Level**, **Stereo Width** and **Quality**.

Some of what these do is worth knowing before you hear it.

- **A piano's registers are as loud as its strings make them, and its hammers are voiced.**
  A string can only give the bridge the energy it loses, so how far each register moves the
  soundboard comes from how fast its notes die away — measured on a Steinway B from the
  University of Iowa Musical Instrument Samples, one value for each C. The hammers' felt is
  voiced against the same recordings, as a technician needles a grand's: softer than the
  published hammers everywhere, and softest in the fifth octave. A note falls fast and then
  slowly, because the bridge takes what a unison's strings share and leaves what they do not.
- **Every key is as loud as the next.** A soundboard or a box is a crowd of resonances, and a
  crowd heard carelessly has holes in it: notes that fall between two resonances and all but
  vanish. Here every resonance is heard in the same sense, over what the bridge radiates by
  itself, and nothing cancels. What is left is the instrument's own — a guitar's air and top
  plate, a violin's body — and the notes those favour are plucked or bowed a little more
  gently, as a player learns to.
- **A blow knocks the case.** Under every piano note is a third of a second of pitchless knock
  from the keybed and the case, louder under the top two octaves as it is on the recorded
  grand: nothing beside a bass note, and a good part of what is heard of the top octave.
- **A guitar's open strings answer.** Play A3 and let it go: the open fifth string, whose
  second harmonic it is, goes on ringing about thirty-five decibels down. B♭3, which falls
  between every open string's partials, leaves nothing. A string being fretted is the note's
  own and does not ring open; turning **Body** down, or the pickup blend over to the saddle,
  takes the bridge's coupling away with it.
- **A slapped bass meets its frets.** With **Technique** on Slap, the notes below E2 are
  struck with the side of the thumb and the ones from E2 up are popped: hooked by a finger,
  pulled away from the board and let go. Either way the string is driven at the fingerboard
  and comes down on the frets, and that is the sound — a clank of metal for a few hundredths
  of a second, and a rattle for as long as the string swings further than the frets allow.
  The frets are as far under the string as they are however hard it is slapped, so a harder
  slap is mostly a harder clank: the note it leaves grows less than the blow does. **Excitation Position** is
  where the hand is, and a slapping hand is over the last fret, at 32%: there the thumb has
  the board under it, and nearer the bridge it comes down past the end of the neck. **Contact
  Hardness** runs from the pad of the thumb to its bone. Thumb and Pop play every note one
  way. The **Slap bass** sound sets all of this.
- **Technique chooses how the other instruments are played, too.** The strings are bowed
  (Arco), plucked (Pizzicato) or bowed in a tremolo. A plucked string is held aside by a
  finger over the end of the fingerboard and let go: it rings and dies away as a bowed
  string does once the bow has left it, a low string for seconds and the top one for a
  fraction of one, and the note is over when it has died away whether or not its key is
  still down. In a tremolo each player's bow goes back and forth about eleven times a
  second, in their own time, and each tunes by ear from the whole periods between one turn
  of the bow and the next; the note stays within a few cents of the bowed one. The guitars and
  the bass play **Harmonics**: the note is plucked on a string an octave under it with a
  finger lying on the string's middle, which stops every partial that moves there within a
  few hundredths of a second. What rings on is purer than the fretted note and lasts
  longer. The reeds and whistles **Flutter-tongue**: the tongue is rolled against the
  breath two dozen times a second. A low note, whose pipe is slow to answer, flutters less
  deeply than a high one.
- **A key pressed very gently makes no sound and lifts its damper.** Take a low C at velocity
  1, play the C above and let it go: the low strings ring on at the higher note's pitch. The
  sustain pedal does that for every string at once.
- **Unison Detune** at twelve cents is a honky-tonk; at its default it is a piano a tuner has
  just left, whose trebles beat no faster than its tenors.
- **A bowed string does not have to play a note.** Pressed too lightly it slips twice a
  period and whistles an octave up; pressed too hard it will not let go. The pressure control
  runs between those two, measured against the most the string takes at that bow speed and
  place. Each note is caught firmly and eased to the pressure you set, and a player whose
  string slips leans in until it stops — which is why a low **Bow Pressure** on a low note is
  less light than it says. A firm bow also pulls a note flat, and each player moves the finger
  until it is in tune again, over the first few tenths of a second.
- **Pressing harder is brighter, not louder.** Bow speed is loudness. Pressure sharpens the
  corner that travels round the string, and the top of the spectrum comes up by several
  decibels while the bottom stays where it was.
- **The corner reaches the bridge as a sweep, not a click.** A stiff string carries its top
  faster than its bottom, so the instant the string lets go arrives at the bridge spread over a
  quarter of a period, the highest partials first. Nothing is louder or softer for it; without
  it a low string's corners came a fifteenth of a second apart as clicks with silence between,
  and were heard as a crackle over the note.
- **A gripped string rolls under the hair.** The bow holds the string's surface, and what the
  stick asks beyond the motion the string is already making partly twists it instead of
  carrying it, which is soon lost. Helmholtz's motion asks almost nothing of the stick and is
  untouched; the old stroke's wave after a turn of the bow, and the chatter of a note not yet
  settled, are what it soaks up. The string does not roll at less than twice the note's
  frequency, nor before it has first let go, so a note speaks as soon as it did; and it rolls
  fully at C3 and below, less up to C4 and not at all above, where notes came right within a
  dozen or two periods anyway. How strongly it rolls is an effective damping, about six times a
  real string's torsion, chosen because it brings low notes right; see below.
- **A section is several players**, each a string of their own, a few cents and a few
  milliseconds from the next and a seat apart, with subtle per-desk body-colour differences and
  staggered vibrato bloom so a section sounds like distinct wooden instruments rather than copies
  of one. With **Instrument** on Section, a low note is played on a cello or a bass and sounds
  through that body.
- **The bow does not stay where it is put.** Where the hair meets the string decides which
  partials it drives: a string bowed at an eleventh of its length from the bridge is barely
  driven at its eleventh and twenty-second partials, so a bow held still carves the same notches
  into every period. No arm holds it still. Each player's bow is drawn a degree or two off
  square, so its contact walks along the string as the hair goes by, the other way once the bow
  is turned, and the player steers it back over about half a second; the arm trembles it by a
  few per cent about that, and the hand's weight on the stick wavers with it by about a tenth.
  Each desk of a section draws up to an eighth nearer the bridge or further from it than the
  first. The wandering sets in over the note's first half second, and a bow asked nearer
  the bridge than the string holds stays pressed to that edge and wanders the less for it. Nor is
  the bow drawn at one speed: each player's speeds up and slows by about eight per cent over
  half a second or so, and the hand's weight goes with it, so that the level moves and the tone
  stays. Measured
  over the sustain of a solo violin, each partial's level moves by four fifths of what the
  recorded violin's does, where a bow held still moved it by half (see below).
- **A bow is only so long.** With **Bow Changes** on, as it starts, each player's hair is drawn
  past the string as fast as the bow moves, and where it ends the bow is turned round: a dip of
  about six decibels, a twenty-fifth of a second on a violin and a tenth or more on the low strings,
  in which the string lets go and is caught
  the other way. A solo violin bowed at the default speed changes about every six seconds
  *pianissimo* and every two and a half *fortissimo*; a faster **Bow speed**, a higher velocity
  or more expression gets there sooner. A slur is one bow for as long as it lasts, and a new
  note is a stroke the other way from wherever the last one ended, or the same way again if too
  little bow is left. After half a second's rest the bow is back at the frog. The players of a
  section start at different places on the bow, so they change one after another and the sound
  goes on. A tremolo's strokes are too short to come to an end. Off, the bow has no end. It is
  set for each instrument's own bow: 60 cm of usable hair on a violin and a viola, 57 on a
  cello, 50 on a bass.
- **The other hand is heard under a slur.** The bow goes on and only a finger moves: going up,
  a finger comes down on the string and knocks it against the fingerboard; going down, the
  finger that stopped it comes off and plucks it a little as it goes, most of all onto an open
  string. Each player of a section moves theirs in their own time, up to eight milliseconds
  apart. **Finger Noise** is how hard; at its middle a violin's knock is 20 to 35 dB under the
  note over the thirty milliseconds after it lands. It is a guess, not measured, and a slur to
  the same note moves no finger.
- **A clarinet is quiet until it speaks.** Breath is measured from the pressure at which the
  note begins to sound at all, so the softest breath still plays every note, nearly as a
  sine; half-way to shutting the reed it is nearly a square wave. A tongued note starts from
  nearly nothing and is there in about a tenth of a second, as a recorded clarinet's is: a
  soft one is started with a little more breath than it is held with, or it would take most
  of a second to speak. The breath in the tone is rough the way a recorded clarinet's is,
  about 33 dB under the tone at every dynamic and falling away above a kilohertz.
- **Loud brass is brighter because the wave steepens on its way to the bell.** Sound travels a
  little faster where the air is compressed, so down the length of a tube the crest of a loud
  wave gains on the trough ahead of it; a quiet note reaches the bell as it left the lips and a
  loud one nearly as a sawtooth. Each sample is carried to the bell in a time that depends on
  its own pressure, and **Brassiness** scales how far it has to travel to steepen: at zero a
  fortissimo is only louder, and at the top it brays earlier. The lips are a mass on a spring
  that the breath pushes open; they pull a note toward their own resonance, and the model,
  like a player, times each period it plays and moves the tube until the note is where it is
  written, within a few periods of the start. The softest breath is never less than what
  keeps the note going, which rises as the bell stops sending the note back: a soft note holds
  its level as long as it is held. Each instrument's bell, how sharply it radiates
  and how its lips stand were fitted to the Iowa recordings of that instrument at three
  dynamics — the trumpet's bright band near 1.2 kHz, the trombone's lower one, the horn's hand
  in its bell. There is no mute yet: General MIDI's muted trumpet plays the open one.
- **Wind players can be made to breathe.** With **Breathing** on, the air that sounds a brass
  instrument, a reed or a whistle comes out of a chest of **Lung Capacity** litres. As the last
  eighth goes the pressure gives way and the note thins; when it is gone the player breathes in
  for about half a second and, if the key is still down, starts the note again. At the default
  four litres a *fortissimo* in the middle of the range lasts about four seconds on a tuba, seven
  on a trombone, eight on a flute, nine on a trumpet or a horn, twelve on a piccolo, fourteen on
  a whistle, seventeen on a clarinet, twenty on a bassoon and thirty on an oboe, and a softer
  note mostly longer — a clarinet's least of all, whose reed lets more through as it beats less.
  Nobody goes more than forty-five seconds, however little a note takes. A rest is a breath, as
  much of one as there is time for, and the gap the tongue leaves between two notes is not. Each
  note of a chord is a player with a chest of their own, a little larger or smaller than the next
  one's, and a line goes on being played by whoever was playing it. Playback that starts in the
  middle of a song starts with everybody rested. It is off until it is turned on, because a part
  written without breaths in it comes out with gaps. What a unit of each model's flow is in litres
  is set by what playing takes — a tenth of a litre a second to one — and not measured. A breath
  is heard: a player who has used more than a seventh of the chest draws the next one through the
  corners of the mouth, a broad hiss around 3 kHz from just after the tongue's gap until the chest
  is full or the next note comes, as loud as **Breath Noise** makes the air in the tone.
- **The fingers are heard on the keys.** A change of note moves fingers, and on the clarinet,
  the double reeds, the flute and the piccolo every finger that moves brings a pad down on its
  hole or lifts it off: a knock high and short, a few milliseconds of a cup ringing near
  2.4 kHz. A step moves one finger and a leap up to four, never quite together, and closing holes
  on the way down is louder than opening them on the way up. A trumpet's, a horn's and a tuba's
  valves knock lower and duller. **Key Noise** is how loud, from none to what a close microphone
  hears; the tin whistle, whose holes are under the fingers, and the trombone, whose notes are on
  its slide, make none. Each player keeps their own fingering, so the notes of a chord move
  nobody's fingers but their own.
- **An oboe, a cor anglais and a bassoon are cones, and a cone sounds every harmonic.** A
  clarinet's cylinder, closed at the reed, sounds mostly the odd ones. What makes a cone a cone
  at the reed is its missing tip, cut off where the reed goes, and the model drives a short
  second tube beside the bore, as long as that tip: the two together make one period, and the
  harmonics at which the short one is a whole period long are taken out — the double reeds'
  nasal dip. A cone does not grow out of its threshold as a cylinder does; it jumps at once
  to a wave that shuts the reed every period. A double reed is played soft with the lips,
  which pinch the reed nearly shut, and **velocity** is how far they let it open. A cone's
  reed pulls its note further than a player would leave it, so the model times each period
  and moves the bore, as it does for the brass; the tongue starts the reed on the note
  fingered, or a low note would squeal on one of its harmonics.
- **A flute's jet is longer than a whistle's.** Its low notes carry a strong octave, it
  breathes more, and it brightens more as it is blown harder. A piccolo is voiced as the
  flute, an octave up.
- **A harp's notes ring on after the key is let go**, as a harpist leaves them: **Release**
  is a hand laid back on the strings, and at the top of its travel, where it rests, the hand
  stays off. Each note has its own string, plucked near its middle, so its even harmonics are
  weak and its tone round. A string dies away nearly twice as fast for each octave up, as the
  recorded harp's do: the lowest ring for half a minute and more, the top ones for under a
  second. A harp has seven strings to the octave and seven pedals that sharpen or flatten
  every string of one letter, so a note whose pedal is set for another needs a foot to move
  it, and **Pedal Noise** is how hard that pedal knocks the base. MIDI says which key and not
  which letter, so a note is spelled on a pedal already set for it where one is, as a natural
  where a natural will do, and otherwise on whichever letter was played longest ago; a letter's
  first note is taken to have been set before the piece began. A scale in one key therefore
  moves nothing, and an F sharp after an F moves the F pedal. With **Release** below its top,
  each string let go is stopped by a hand, and **Hand Noise** is how hard the string, still
  swinging, slaps it: a note stopped at once slaps loudly, one that has nearly died away
  barely. Both noises are guessed, not measured, and peak 26–28 dB under the note.
- **A timpano is heard at the note, with a fifth and an octave over it.** A membrane's own
  overtones are nowhere near harmonic; the air in the kettle and the room bring the modes with
  one, two, three and four nodal diameters to a fifth, an octave and a tenth over the first.
  The modes that squeeze the kettle hand their energy to the room within a fraction of a
  second and are the thud of the stroke, most of what is heard in its first tenth of a second.
  The note itself fades before the fifth over it, which is what is left a second or two on,
  and the head's higher modes ring under both. Each mode with nodal diameters rings in two
  orientations a few cents apart, so the partials beat. Its notes ring on as a harp's do. With **Technique**
  on Roll, a held note is struck from alternating sticks at the **Roll Rate**, each stroke a
  little uneven, until the key is let go.
- **A bell's warble depends on where you strike it.** Each partial is two shapes a
  fraction of a hertz apart, and the place round the rim shares the blow between them.

## Controls and performance

Velocity changes what excites the instrument, not only how loud the result is: a harder
hammer blow is shorter and so brighter, a faster bow presses harder, a harder breath opens
the reed further.

Changes to **Decay**, **Damping**, **Release** and **Unison Detune** reach notes that are
already sounding. Hardness, position, stiffness and the **Technique** of the strings, the
guitars and the bass belong to the blow, the pluck or the stroke, and wait for the next one.
On the reeds, whistles and brass the tongue starts and stops rolling at once. On the strings, **Bow Position** moves the bow at once.

MIDI CC7 is channel volume. CC11 is expression: level, and also bow speed and breath. CC1
deepens the vibrato of the bowed and blown instruments. CC64 lifts the piano's dampers and the
vibraphone's; pressing it after a key has come up catches a note that is already fading. It is
read as a depth, not a switch: the first quarter of its travel is free play, and between a
quarter and three quarters the dampers rise off the strings, so a half pedal shortens a released
note without stopping it. CC66 is the piano's sostenuto, holding up only the dampers that were up
as it went down. CC67 is its soft pedal: a note struck with it down meets two strings of three,
with softer felt, and comes out quieter and darker. CC68 is the legato footswitch: on the
strings, reeds, whistles and brass it slurs as the **Legato** control does, for as long as it is down.
CC75, the General MIDI 2 decay-time controller, rests at its middle; below it the guitars and
the bass hear a palm laid on the strings at the bridge. It shortens notes that are held, the
upper partials first, so at the bottom a note is its pick's click and a short, dark thump. It
reaches notes already sounding, and the open strings too. Above the middle it does nothing.
Letting a key go is the fretting hand easing off: the note stops within **Release**. On the
guitars and the bass a note played softer than **Mute Velocity** and let go within **Mute Length** is a
dead note instead. The fretting finger stops most of the motion in a few milliseconds.
A faint ring follows, with the high partials fading first. On bass the ring is stronger
and lasts longer, including on slapped notes. Nothing about such a
note is decided before its key comes up, since an instrument cannot know how long a note will
be, so until then it is a soft pluck; write the chk short. **Mute Velocity** at zero turns this
off. A finger that leaves a fretted note on a wound string (the lowest three of a guitar's, every
string of a bass, whose heavier winding squeaks lower) may slide off it, and
crosses the ridges of its winding as it goes: a squeak that rises with the hand's speed, a
couple of kilohertz at the top, and stops short where the finger comes down. **Finger Noise**
is how many of those notes squeak; the plain strings, open strings, harmonics and dead notes
never do. A held note slid along a wound string drags the same finger over the same ridges for
as long as it moves. The heavier bass windings add a broadband scratch to the winding tone.
A pitch bend that keeps going one way for at least two and a half semitones triggers
the slide, and the squeak follows the hand, higher the faster it goes and lower up the neck,
where a semitone is a shorter move. A vibrato, which turns round inside that, and a bend sent
all at once are not slides. Slides squeak whenever **Finger Noise** is above zero.
**Fret Buzz** lowers the action, three quarters of the way at its top: a hard pluck then digs
the string toward the board far enough to meet its frets, and the note loses a little of its
level and gains a rattle above 2 kHz. A soft pluck moves the string along the board and still
clears them. At a half, a guitar's low strings buzz only at full velocity, and a fretted note
or a bass from about 0.7. It is off by default, since a string held to its frets is worked out
sample by sample for as long as it reaches them.
CC74, brightness, also rests at its middle; on the strings it is where the bow is drawn. Above
the middle the bow is asked nearer the bridge, as near as a third of **Bow Position** (sul
ponticello). It goes as near as the string still holds its note, which is about where a bow is
usually drawn, and leans harder for the rest of the way: the note is brighter, as loud as it
was and on its pitch. A **Bow Position** set nearer the bridge than that does the same. Below
the middle the bow goes out over the end of the fingerboard, up to twice as far, with a lighter
stroke (sul tasto, veiled). CC65 turns portamento on for the strings, reeds,
whistles and brass: a slurred note slides to the next instead of moving the finger at once, taking the
time CC5 gives, from a fiftieth of a second to a second and a half. Pitch bend is not slowed.
On everything struck or plucked (the pianos, guitars, bass, mallets and bells), CC74 is how hard
the next hammer, pick, mallet or beater is: harder above its middle and softer below it, by up
to half of the instrument's own hardness control. A soft mallet high on a xylophone is already
off the bar as fast as the bar throws it back, so there it can only go harder. CC2, the breath
controller, blows the reeds, whistles and brass beneath the expression pedal. It rests all the way up;
a wind controller sends it, and in the bottom tenth of its travel the pipe stops speaking. On the
vibraphone the modulation wheel turns the motor, wherever it is further up than **Tremolo**.
A vibraphone's damper rail knocks the frame as the pedal moves it, louder as it lands on the
bars than as it leaves them, and **Pedal Noise** is how hard; at its middle the landing peaks
35 dB under a mezzo-forte note, as the Iowa vibraphone's damped notes show nothing above the
room as the damper lands. **Motor Noise** is the motor's hum while it turns the discs, 24 times
the tremolo rate with a bump once a turn; it is a guess and is off by default. Neither is heard
on the other bars. The Vibraphone sounds damp a released note at 82 dB a second, as the Iowa
vibraphone's are: a **Release** of 0.8 seconds, with the bar's own decay on top.
CC64 is also the damper pedal of the tubular chimes and of the hammered strings, like a
cimbalom's.
A technique is not a controller. MIDI has no message for a slap, a plucked violin or a
harmonic, and General MIDI gives each of them a program of its own, so here each is the
instrument's **Technique** control, automated like any other where a part changes hands.
Pitch bend reaches sounding notes, up to two octaves either way. On the piano **Release** is
the damper: the time it takes to remove 80 dB, longer in the bass, and the keys above F6 have
none.
A damper that lands on strings still moving hisses as its felt drags over the wire, for as long
as they move: a tenth of a second or less, far under the note, and heard mostly above 8 kHz,
where little of a released note is left. A damper only brushing them under a half pedal rubs
more lightly for as long as it brushes. **Damper Noise** sets how loud; at its middle the 8–16
kHz band stands about 60 dB under the note let go, where the unpedalled releases of a recorded
Steinway C stand (52 to 67 dB on D4, A4, G3 and G2). The sustain pedal knocks the case as it
goes down and as it comes up, and going down it lifts every damper at once, a brief rush the
freed strings answer. **Pedal Noise** sets how loud; nothing of the pedal was measured, and at
its middle it knocks like a soft key. A pedal let go because playback stopped makes no sound.

With **Legato** on, the strings, reeds, whistles and brass play one line: overlapping notes reuse
the sounding string or pipe without a new attack, and letting the newest key go returns to the
one still held. Off, two keys are two notes. It is on by default for the reeds and whistles and
for the solo string sounds (Violin, Viola, Cello, Contrabass), and off for the string sections
and the brass, which play chords.

A slur reaches only so far. On the strings a note more than a fifth from the one it is slurred
from is on another string or out of the hand's reach, and is played afresh with a new stroke,
while the string it left rings out; on the whistles and brass that is more than an octave, and on
the reeds more than a twelfth. Portamento has no such limit: with CC65 on, a slur slides however
far it is asked to.

**Quality** holds for playback and for an export, a freeze or a bounce alike, so what plays as
you work is what is written. Draft keeps about a third of the partials and runs the bowed and
blown instruments at the project's sample rate; Standard and High run them at twice that. It
defaults to Standard.

Rendering is the same whatever block size the audio device asks for, and the same every time.
The piano holds thirty-two notes at once and the others twelve to twenty-four; past that the
quietest released note is taken for the next.

## Composition

A song can name a native instrument directly:

```toml
performance = "pop-band"
form = ["verse"]

[[part]]
name = "guitar"
role = "chords"
instrument = "auris.physical.guitar"
```

General MIDI programs resolve to these instruments, with a patch that makes the model the
instrument named:

| Programs | Instrument |
| --- | --- |
| 0–3, 6–7 | Piano; 3 is the honky-tonk, 6–7 a hard short attack |
| 8–13, 108 | Mallet: celesta and glockenspiel on steel bars, music box and kalimba on tines, vibraphone, marimba, xylophone |
| 14, 112 | Bell: tubular bells, handbell |
| 15 | Hammered Strings |
| 24–25 | Guitar: nylon, steel |
| 26–28, 31 | Electric Guitar; 28 is muted, 31 is harmonics |
| 32–37 | Bass: 32 is the upright, 36–37 are slapped |
| 40–45, 48–49 | Strings: solo violin, viola, cello and contrabass, and sections of four; 44 is the tremolo, 45 pizzicato |
| 46 | Harp |
| 47 | Timpani |
| 56–61 | Brass: trumpet (56, and the muted trumpet 59 and the brass section 61), trombone, tuba, horn |
| 68–71 | Reeds: oboe, cor anglais, bassoon, clarinet |
| 72–74, 78 | Whistles: piccolo, flute, recorder, whistle |

These are starting parameters for Auris's own instruments, not General MIDI patch emulation.
A program none of them is a model of — a saxophone, a pan flute, an ocarina — keeps its SoundFont sound
or the session's reported fallback. An explicit SoundFont source always chooses that font.

## Looking inside

Open an instrument's parameter editor from its track's instrument row. Beside the parameters
are the bodies themselves — up to four sounding notes, each drawn as what it is: a string
between its ends with the place it was struck, plucked or bowed marked; a bar on its supports;
a bell's rim; a drum head from above; a pipe's air from the mouthpiece to the open end. **Every body can be touched.**
Pull a guitar string aside and let go to pluck it there; press a piano string to strike it and
let go to lower its damper; hold on a violin string to bow it at that place for as long as
you hold.

Under the audition keyboard is **Inside the instrument**:

- **Body** is the soundboard or box the strings drive, as a surface: where each of its lowest
  modes is in its swing, laid out the way a plate's modes lie. Piano, hammered strings, guitar,
  harp, upright bass and the bowed strings have one.
- **Decay** is the newest note's first twenty-four partials over the last second and a third,
  height in decibels. A piano's two decays, a honky-tonk's beating and a bell's warble are
  seen here rather than heard.
- **Partials** is the same spectrum now, for every note showing.
- The last plot is what excites the instrument: a hammer's or a mallet's force through the six
  milliseconds of its blow; a string's speed under the bow through one period, flat at the
  bow's own speed while the rosin grips and flying back when it lets go; a reed's opening
  through one period; where an air jet meets the edge; how far a brass player's lips stand
  apart through one period, from touching.

Drag the surface to turn it. It is shaded on the graphics processor where there is one, and
drawn the same without.

The pictures are read from the state the instrument is already keeping, about thirty times a
second, and only while the editor is open. They are relative, not measured in metres, and a
string's shape is a snapshot, not a slow-motion film. **Freeze** holds a picture while the
sound goes on. Watching changes nothing that is heard.

## Measured against recordings

The instruments are checked against recordings of real ones with the tools under `tools/eval`,
which render through the code the application runs. These are what they read on 2026-11-11,
on 2026-11-28 for the winds and the timpani, and on 2026-12-10 for the harp; smaller is
closer.

| Measure | Recorded | Reads | A model fitted to the same recordings |
| --- | --- | --- | --- |
| Piano, mel distance | Steinway B, C3–G4, 12 held-out notes | 0.193 | 0.152 |
| Piano, partial decay and envelope | Steinway B, C1–C8 | 6.1 dB, 1.8 dB | 5.4 dB, 2.0 dB |
| Piano, partial balance, register level, knock | the same | 4.4 dB, 2.0 dB, 5.1 dB | 4.2 dB, 1.7 dB, 3.4 dB |
| Guitar, mel distance | classical guitar, 44 held-out notes | 0.160, and 0.154 as Nylon guitar | 0.144 |
| Strings, mel distance | solo violin, 39 held-out notes | 0.094 (0.097 as section) | 0.080 |
| Reeds, mel distance | B♭ clarinet, held-out pitches | 0.041 | 0.054 |
| Whistles, mel distance of the settled tone | tin whistle scale | 0.017 | 0.018 |
| Hammered Strings, mel distance | hammered dulcimer | 0.234 | 0.241 |
| Brass, first ten harmonics and the octave bands from 2 to 16 kHz | trumpet E3–B5, horn C2–B4, trombone E2–B3, tuba C1–B2, at *pp*, *mf*, *ff*; the middle note of each capture held out | 2.4, 3.0, 3.5, 4.0 dB | — |
| Timpani, partials over time | five drums struck *forte*, 90–190 Hz | 2.0 dB | — |
| Harp, decay rate of the fundamental | VSCO-2 harp, 23 notes E1–F7 | a factor of 1.25 (median, either way) | — |
| Flute and double reeds, first ten harmonics | flute without vibrato, oboe, bassoon at *pp*, *mf*, *ff*; the middle note of each capture held out | 8.0, 10.7, 8.0 dB | — |

The last column is the instruments these replaced, which were fitted to the recordings in the
second column. It is the mark a fitted model reaches, and the piano, the guitar and the
strings are still short of it. The mel distance is a spectrogram
distance over a note's first second, defined in `tools/eval/physical_mel.py`; it says how
close a note is to one recording, not how it sounds. The recordings, what each measure
compares and the commands behind every row are in
[physical instruments against real recordings](physical-copy-synthesis.md).

From C3 to G4 the piano's pianissimo lies 11.3 dB under its mezzo-forte and its fortissimo
10.3 dB over, at velocities of 0.35, 0.65 and 0.95; the recorded Steinway's lie 13.3 dB under
and 9.6 dB over.

Key to key, a piano's notes are within 0.8 dB rms of the keys around them, and a guitar's and
the strings' within 1.5 dB.

The piano's registers were levelled again on 2026-12-12, against all eighty-three notes of
the same Steinway at *mezzo forte* and *fortissimo* and read against the notes from C3 to B4
rather than against C4 alone, which is one of the dullest keys of its octave. The fifth
octave had stood six to nine decibels under the recording and the fourth three over, so
that a melody an octave above middle C came out five decibels quieter than the same melody
at middle C. The knock under the top two octaves, which stood ten decibels under the
recording's, was raised with them. The register level reads 2.0 dB again (it had drifted to
3.8 dB) and the knock 3.4 dB; nothing else moved.

The piano and the brass are levelled with the other instruments at *mezzo forte* (velocity
0.65) rather than at 0.8, because their touch is the recorded instruments': a step from one
to the other raises them five decibels where it raises the rest two. Played *mezzo forte*
they are as loud as anything else; played harder they rise past it.

The piano's bass was voiced again on 2026-11-24, against the same Steinway's G1, C2 and G2 as
well as its Cs. The blow of a low note had 6 to 20 dB less than the recording's between one
and eight kilohertz, and has within 11 dB of it now: the two lowest octaves' hammers are
harder, and a hammer that strikes one string or two leaves room for 144 partials of each
where there were 96, which had ended the lowest C at three kilohertz. The two planes of a
wound string, and the strings of a low pair, lie a few hundredths of a hertz further apart
than a treble unison's. Of the measures in the table the envelope moved from 1.5 to 1.4 dB
and each partial's decay from 4.8 to 4.9 dB; the balance, the level and the knock are where
they were, and no key above C3 changed.

The middle was voiced again on 2026-11-26, against fifty-five of the same Steinway's notes
from C3 to E6 at three dynamics rather than its Cs alone. Its C4 and C5 turn out to be the two
dullest keys of that stretch, and hammers needled to them had left every note around them
dull: the partials above two kilohertz stood 13 dB short of the recording on average, and from
eight to twelve kilohertz the model had almost nothing, because the strings' internal
friction, fitted below four kilohertz as the square of frequency, was carried on up and had
that band dying at 55 to 90 dB a second where the recording's dies at 10 to 30. The hammers
from C3 to C6 are harder now, the friction levels off above five kilohertz, and the registers
there were brought down by what the harder hammers added at mezzo-forte. The partials above
two kilohertz stand within 4 dB of the recording on average, and the second to eighth partials
of a pianissimo note are 10.5 dB from it where they were 14.2. What it cost is in the table:
the balance read at the Cs alone went from 4.0 to 4.3 dB, and the mel distance from 0.162 to
0.170, all of it in the pianissimo notes. Decay, envelope and key-to-key evenness did not
move.

The same day a key's velocity was given the recorded grand's range of touch. A hammer's speed
had followed a power of velocity, fitted to the pianissimo, and it left the fortissimo 7 dB
over the mezzo-forte where the Steinway's stands 11 dB over, with the bands from two to eight
kilohertz rising 6 dB less than the recording's as the blow hardened. The speed now rises by
the same number of decibels for each step of velocity, 32 across the whole range, and over
twenty-two notes from C2 to C7 a fortissimo stands 11.2 dB over a mezzo-forte, the recording's
11.3, and a pianissimo 13.6 dB under it, the recording's 12.7.

On 2026-12-11 a soft note was heard as cheap, as if the key had nothing metallic in it. Over
the same Steinway's notes from C3 to C6, with the recording's hiss taken off, its partials from
two to fourteen kilohertz stand 61 to 67 dB under its 250 Hz to 1 kHz band at every dynamic.
The model's fortissimo had them, but its mezzo-forte was 24 dB short above eight kilohertz and
its pianissimo 22 dB short from four to eight and 47 dB above: a soft blow lasts milliseconds,
and a force as smooth as the felt's law draws it has next to nothing that high. The hammer's
force now wavers by three thousandths of itself from sample to sample, the grain of its felt,
which puts a floor under every blow's spectrum at that level and leaves the softest within
4 dB of the recording in both bands; the fortissimo moved by 1.4 dB, and no band under two
kilohertz by more than a tenth of a decibel. Heard blind against the model without it, the
grain was taken for the instrument, and three times as much was not. The recording has no
click at the blow and no knock from the key ahead of it: what the soft notes lacked was
partials, not noise.

The lowest notes, those of one wound string, were given their two decays on 2026-11-26. The
recorded Steinway's A0 to A1 fall 4 to 10 dB in their first second and then 2 or 3 dB a
second for as long as they are measured; the piano's fell 4 or 5 dB a second from the start
and lost 9 to 12 dB between the first second and the third, where the recording loses 3 to 7.
A wound string moves in two planes, and they had shared one direction of the bridge, so the
second only pulled against the first. They meet the bridge in two directions now: the first is
drained four and a half times as fast as a unison's shared motion, the second at a twentieth of
that, and each is heard by itself. Over those notes each partial's decay reads 6.9 dB from the
recording where it read 7.4, and the envelope 1.6 dB where it read 2.3. From C2 up the strings
come in pairs and nothing changed.

The same day the piano was given what makes a grand's bass sound like wire and not like a
coil spring. Three things were missing, each read off the recordings:

* **The strings' longitudinal motion.** A string that swings is stretched, and its tension
  carries the sums and differences of its partials into the modes along its length, which ring
  at a frequency no transverse partial explains — 852 Hz on the recorded C2, 949 Hz on G1,
  1,442 Hz on A1, the same whether the key is struck softly or hard. Between them and the
  phantom partials they pass on, the recording has energy 12 to 35 dB under its partials off the
  transverse series from A0 to A2, and the model had none at all. It has it now, worked out
  sample by sample from the transverse partials, and within 3 dB of the recording at most of
  those keys; it fades out by E3, above which the recording's lie under its noise.
* **A board that drains each partial its own way.** The bridge took from every partial along a
  smooth curve, so a low note's partials faded in step. It now takes from each through the
  soundboard's modes: below a few hundred hertz a partial that falls on one dies quickly and one
  that falls between two rings on.
* **Strings that are not all the same wire.** The strings of a unison were drawn to one gauge,
  so a tuner's unison stayed together at every partial and barely beat. Their stiffness now
  differs by a few hundredths, the key's own, and their upper partials drift apart and beat
  each at its own rate. The recording's partials swing 3 to 5 dB about their decay from C2 to
  C6 and the model's swung 1 to 2 dB; at C4 they now swing 3.8.

What it cost is in the table: each partial's decay went from 4.9 to 5.1 dB and the envelope
from 1.3 to 1.5 dB, because beats of the model's own rarely fall where the recorded piano's
do. The mel distance went from 0.171 to 0.170, and the keys stand within 0.8 dB of their
neighbours at every dynamic. Still short of the recording: from A0 to E3 the band from 500 Hz
to 1 kHz pulses with every period of the note about 10 dB more than the recording's does.

The middle of the keyboard was next, which still did not sound like a piano from C3 to C4 once
the bass did. Its partials fell evenly, all of them about ten decibels a second, where the
Steinway's fall by twenty or thirty in their first second and then hold or swell again, beating
as they go; one note's partials differed in how fast they fell by a third as much as the
recording's, and swung about their decay by half as much. Three things changed:

* **A bridge that takes the shared motion quickly.** The bridge drains a unison's shared motion
  twice as fast as before at C3, three times at C4 and twice at C5. The whole of the recorded
  C4 loses 31 dB a second between a tenth of a second and six tenths, and C5 39; the model's
  lost 17 and 14, and now loses 32 and 32. The registers were brought down by most of what the
  bridge now takes, so that each note stands as loud over its first half second as it did.
* **Three strings from F2.** Keys from C2 to F#3 had two strings; a concert grand has three
  from about F2, and a pair has one beat where three strings have two.
* **A tuner's unison.** The outer strings of every unison were tuned exactly symmetrically
  about the middle one, so every key's unison beat in the same pattern. Each string is now
  left up to a cent off, the key's own.

Every measure that holds a note to one recording frame by frame moved away, as the table shows
— the mel distance from 0.170, each partial's decay from 5.1 dB and the envelope from 1.5 dB —
and so did the decay bands of `piano_character.py`, while its beats and spreads moved closer.
Two blind listening rounds against the recorded phrase from C3 to E4 preferred this to what
the measures preferred, both times. A model whose beats come at moments of its own is held to
the recording's moments by those measures; the ear holds it to how much it beats.

A clarinet's breath, read between the harmonics of the same recordings' settled notes, lies
31 to 35 dB under the tone from pianissimo to fortissimo, and 33 to 35 dB here; it had been 21
to 31 dB, an even hiss that stood over the harmonics above two kilohertz. A pianissimo note
takes 134 ms to rise from a tenth of its level to nine tenths in the recordings and 131 ms
here, where it had taken 277 ms. The reeds' row above was read again on 2026-11-24.

Every instrument was played across its range on 2026-11-24, at three dynamics and at the ends
of its controls, and read for its pitch, for what lies between its harmonics and for how
evenly it speaks. Four things were out and were put right.

With the bow asked three times nearer the bridge than it is usually drawn, which is the top of
controller 74, 172 of 185 bowed notes were hoarse and 148 were more than five cents off their
pitch, by as much as 88. The least force that holds a bowed string's motion grows as the
square of how near the bridge the bow is, and the most this string takes was found not to
grow at all, so there no force does both; and a player who pressed until the string stopped
whistling crushed the note. The bow now stops where the string holds and leans harder for the
rest. Four of the 185 are hoarse and 13 are off their pitch, nearly all of those from A♯6 up,
where a leaning bow still pulls the note flat. With the bow where it is usually drawn nothing
changed.

A clarinet blown at nine tenths of its breath pressure sounded up to 8 cents sharp, and a
whistle's top notes 4 cents flat; both are within a cent and a half now at every pressure. A
soft note under a flutter-tongue had kept little but its breath, 13 to 28 dB under the same
note played plainly, and lies about 6 dB under it. A guitar's harmonics were evened against
the note of the string they are played on and not the note heard: they are within 1.8 dB rms
of the harmonics beside them where they were within 2.9.

On 2026-12-04 the low strings were heard to carry a crackle of their own, around C2. A
recorded cello's C2 (the Iowa *mezzo forte* and *fortissimo*, C string) has its partials around
three kilohertz and above spread through the period as noise, with a kurtosis near three; a
solo cello's C2 here had them only when the string let go, as one click a period with a
kurtosis of 32 to 35. The string itself was in order: once settled it was more periodic than
the recording. The click is now spread over 0.27 of the period, which leaves every partial's
level where it was — the level, pitch and centroid of every note in the probe are unchanged and
only its peaks are 2 to 4 dB lower — and brings that kurtosis to 5 to 8. The guarding test reads
the bare string between 3 and 6 kHz, where B1 had read 66 and E1, B1, C2 and E2 now read 7 to 9.

The same notes were also slow to come right: half a second to more than a second after the
attack, and as long again after every turn of the bow, while C4 took a tenth. Read in periods
the low notes took ten to sixty against C4's two dozen, and no setting of pressure, speed or
place, nor of how the bow is turned and taken up, shortened the turns. A loss at the stopping
finger did shorten the attack, by darkening the note. The string's rolling under the hair is
what did it: in a bare string's period-to-period residual, the time B1, C2 and E2 spend not
moving as they should over eight seconds fell from 3.6 s to 0.8 s after the attack and from
9.1 s to 2.4 s after the turns, each turn now 0.14 to 0.28 s, with the centroid and level of a
single player unchanged.

That rolling is stronger than a real string's, and is kept as an effective damping rather than
as torsion. Woodhouse's measured cello D string has a sideways impedance of 0.55 kg/s against a
torsional one of 1.8 kg/s at its surface, which makes the ratio here about 0.31 rather than 2;
and a real twist travels to the bridge and the finger and comes back, with a Q of 34 (Mansour,
Woodhouse and Scavone), where here it is simply lost. Modelled that way, with the twist on two
delay lines of its own, the same measure read 2.6 s after the attacks and 8.4 s after the turns.
Woodhouse found that a thermal friction model, in which rosin's grip follows the contact's
temperature, makes starting transients shorter and more regular without torsion; a simplified
one here, cooled by one pole or by six standing in for diffusion, read 1.6 to 2.6 s and 5.1 to
8.0 s, and fell apart when its heating was changed by a factor of 1.6. Keeping the bow's weight
on through a turn, reversing it at a constant acceleration, or starting it at one, read 5.8 to
16.5 s after the turns. What does this work on a real string is not known.

One thing was found and left: the lowest notes of a bowed bass, E1 and F1, are rougher than a
recorded one's a third above them.

On 2026-12-12 the bow was set moving along the string, read with `tools/eval/bow_profile.py`
over the sustains of the Iowa violin's 23 notes (G, D and E strings, three dynamics) and the
same notes from a solo violin. Once a note's own level is taken out, a recorded partial's level
moves from one ninety-millisecond frame to the next by 2.65 dB, the median over partials 2 to
20; a bow held at one place moved them by 1.32 dB, and one that wanders, trembles and is
steered back moves them by 2.14. The spectral centroid moves by 5.6 per cent where it moved by
5.0, against the recording's 6.7, and the partials' mean levels are 7.9 dB from the recording's
where they were 8.4. The notches a still bow carves are shallower for it: the envelope departs
from its own running median by 2.2 dB rms where it did by 2.9, and the recording's by 4.8, whose
unevenness is mostly its body rather than its bow. The mel distance of the table is unchanged
within a per cent: 0.1116 to 0.1125 on the fitted notes and 0.1140 to 0.1144 on the held-out
ones. Two things were tried and dropped. A bow bearing six per cent harder at the frog than at
the tip made the fitted notes' mel distance five per cent worse, and at twelve left the lowest
key 5 dB under its neighbours. A tremble of eight per cent rather than four filled the notches
to 1.6 dB for nothing the other measures showed.

The same day the bow's speed was let sway within a stroke, by eight per cent over about half a
second, with the hand's weight in proportion. A recorded sustain's level wanders by 1.4 dB from
frame to frame; a bow at one speed moved the model's by 0.39 dB and the swaying one by 0.54.
Without vibrato the model's level moves about its own trend by 0.67 dB where it moved by 0.55,
against the recording's 1.7. The partials wander by 2.24 dB where they did by 2.14, the mel
distance is unchanged at 0.1124 on the fitted notes and 0.1150 on the held-out ones, and the
envelope is 8.1 dB from the recording's where it was 7.9. Half as much sway again reached only
0.75 dB, and larger sways, with a weight that did not follow the speed all the way, blurred the
pressure and place contrasts the tests listen for; what moves a recorded violin's level the
rest of the way is not found yet. Three other things were tried and dropped. A finger wavering
the pitch by a cent or two, as a recording's does about its trend, darkened the spectral
centroid by a fifth to a third at every bow place, by a mechanism not found, and lost what
CC74 and the bow pressure are heard to do. A body tilted down above a kilohertz, and less of the
bow's roughness, hardly moved the bands where the model is louder than the recording, 500 Hz
to 1.5 kHz by about 5 dB and 6 to 10 kHz by about 7; the tilt moved the mel distance both ways
and the smoother bow made it worse, 0.1190 on the fitted notes. How quickly a note's level
rises was found to vary from note to note about as much as the recording's, and left.

On 2026-12-15 the bowed-string bodies, dynamics, rosin noise, attack shaping and section desks
were reworked together against the Iowa MIS violin, viola, cello and contrabass recordings and
VSCO-2 CE solo and ensemble captures. Five things changed:

- **Bodies.** The violin body was re-voiced against the Iowa training notes with stronger A0/B1-
  warmth, a recessed 600–1500 Hz midrange, a broad bridge hill up to 5 kHz, wider mode-to-mode
  radiation spread (`variation`) and a second-order high-frequency radiation roll-off
  (`ceiling_hz`). Viola, cello and contrabass now carry dedicated body tables calibrated to their
  own recordings rather than a scaled violin (the viola had been a 0.84-scaled violin).
- **Dynamics.** Bow speed, bow-to-bridge distance and bridge loss cutoff now track velocity
  together: *fortissimo* draws faster and nearer the bridge with sharper upper harmonics, while
  *pianissimo* draws slower and further toward the fingerboard with a softer tone. On matched
  Iowa training pitches, the *ff*–*mf* level spread rose from +2.2 dB to +5.1 dB (recorded
  +7.7 dB), and brightness no longer inverts on louder notes.
- **Rosin roughness.** White friction noise at `0.12` had left 2–10 kHz inter-harmonic noise 5 to
  7 dB above the anechoic recordings. Passing the friction noise through a per-instrument one-pole
  low-pass (`750`–`1750 Hz`), halving its steady level and adding a brief 45 ms onset bite keeps
  natural woody rosin while removing metallic high-frequency fizz.
- **Attack shaping.** Note starts follow a smooth S-shaped bow acceleration scaled by instrument
  size and velocity, with softer initial catch pressure on quiet strokes so soft entries bloom
  gently while *fortissimo* notes remain crisp.
- **Ensemble individuality.** When **Players** is above one, each desk passes through two
  complementary lightweight peaking filters representing distinct wooden instruments, alongside
  staggered entry delays, acceleration rates and vibrato bloom (bypassed for solo playing).

On the Iowa violin benchmark, factory mel distance fell from 0.1124 to 0.0957 on the 30 training
notes and from 0.1150 to 0.0966 on the 39 held-out validation notes; solo violin mel distance fell
from 0.1123 to 0.0909 (train) and 0.1132 to 0.0940 (validation). On `bow_profile.py`, partial
envelope error fell from 8.09 to 7.16 dB, corpus unevenness (`notches`) rose from 2.00 to 2.58 dB
(recorded 4.80), partial wander moved from 2.24 to 2.36 dB (recorded 2.65), and centroid wander
moved from 5.59 to 6.06 per cent (recorded 6.71). Piano and guitar benchmarks were unchanged to
six decimal places.

Fast passages (*détaché*, *spiccato*, rapid slurs and cello arpeggios) were tuned on the same day
against VSCO-2 CE spiccato captures (solo violin, violin/viola/cello sections and solo contrabass)
and a chamber-orchestra recording of Vivaldi's *Summer* Presto. Each desk now tracks its recent
note cadence: entries from rest keep the unhurried sustained onset (leaving the Iowa single-note
benchmarks unchanged to six decimal places), while rapid successive notes or short **Bow response**
settings tighten the effective bow response, focus the initial rosin bite and brightness into the
first ~25 ms, narrow section entry spread from 36 ms down toward 10 ms, damp the same desk's
previous ringing tail so fast runs stay distinct, and shorten non-portamento slur pitch settling
from 30 ms to 7 ms so sixteenth-note slurs land cleanly on pitch without sliding. Across four
sixteenth-note test passages (132–150 BPM), solo *détaché*, section *spiccato* and solo cello
arpeggio effective levels rose by +5.0 to +6.3 dB to match sustained legato level without harshness.

A recorded classical guitar's first string was found then to have about 17 dB less between two
and four kilohertz than at its fundamental in a note's first half second, where these had
35 dB less, and letting the plain strings go more quickly made the mel distance of the table
worse. The guitar was read again the same day, partial by partial against that recording: the
level of each of a note's first sixteen partials over its first tenth of a second, and how
fast each falls. Three things were out, and were put right together.

- **The pluck.** Every string had been let go alike. The recorded sixth string agrees with
  that; the first, whose wave runs four times as fast, had 15 dB more above its eighth partial
  played softly, 22 dB at a middling pluck and 34 dB played hard. A string is now let go
  sooner the faster it is, and sooner still the harder it is plucked.
- **The strings' losses.** The recorded partials fall faster the higher they are, the first
  string's sixteenth at about 200 dB a second; these fell at under 50. The guitar's
  **Damping** rests at a half now, where its strings lose what that guitar's lose, and its
  **Decay** at 12.5 s so that the fundamental lasts as it did.
- **The box.** Against its level from 150 to 350 Hz the recorded guitar is about 5 dB quieter
  from 400 Hz to 1.5 kHz than this box was, which is what had made a high note's second
  partial too strong; and it has no trough between its air resonance and its top plate's.
  The bridge radiates by itself only up to 500 Hz, the plates' modes above 350 Hz are lower,
  and the air resonance is broader and weaker.

Over every string and dynamic the partials' levels are 3.6 dB from the recording's where they
were 6.3 dB, and their falls 10 dB a second from it where they were 21. The mel distance of
the table went from 0.167 to 0.160, and from 0.157 to 0.154 as Nylon guitar. The first string
has 8 dB less than the recording between two and four kilohertz in a note's first half second
where it had 18 dB less, and the open sixth string's fundamental is still 12 dB stronger than
the recording's. The electric guitar and the bass were set against recordings of their own and
did not change. A guitar saved with its controls written out keeps the damping and decay it
had, and with them a brighter top that rings as long as it did. The Body effect's guitar is
this box and changed with it.

The bass was read the same day against the three recorded electric basses its slap was set
on: sixty finger-style notes, each left to ring for two or three seconds. Their level falls
at 3.7 dB a second and their fundamental at 3.5; this bass fell at 12.6 and 12.0, three times
as fast. A recorded fundamental loses about 2 dB a second open or at the third fret on every
string, the low ones as the high, and nearly twice that an octave up the same string; here a
note decayed faster the higher it was, whatever string it was on.

The bass's **Decay** rests at 35 s now, where its open strings ring as the recorded ones do.
A stopped string decays faster by how much shorter it sounds, and pitch by itself no longer
shortens a note. A wound string's two losses are set apart, more to its friction and less to
its bending: the E string's partials between one and two kilohertz had died at 74 dB a second
where the recorded ones die at 30. Note for note the level's fall is 1.1 dB a second from the
recordings' where it was 8.8, and the partials' falls 2.5 to 5 from theirs where they were 6
to 8. A full pluck had also pulled a note 12 cents sharp, which a string that rings this long
would carry for seconds; the recorded notes are 0.7 cents sharper over their first half second
than two seconds on, and a full pluck is 2 cents sharp now. The Upright bass keeps the 7 s it
had. What slapping does to a note moved by half a decibel or less, and the table below is
read on this bass.

Whether a bass's or an electric guitar's high strings are let go sooner than its low ones, as
the guitar's are, was looked for on both. A magnet hears a comb of each string's partials,
with its teeth at different frequencies on each string and on each recorded instrument, which
moves single bands by 20 dB, so the strings could not be compared band by band as the guitar's
were. On the bass, with the guitar's law and without it, the model lies 7.8 dB rms from the
recordings between strings, and the bass keeps one corner.

The electric guitar was settled by fitting. All of its controls were fitted to 48 clean notes
of a recorded Stratocaster, on both pickups, once with one corner for every string and once
with the law's power free, and each fit was read on 46 notes at other pitches. Without the law
the fit ends at the hardest pick there is; with it, at a soft pick and a power of 1.3, and the
error on the held-out notes is 5% lower, 0.127 for 0.134, with the interval of the difference
clear of zero. Both fits put the pickups at 24% and 7% of the string, where a Stratocaster has
them and where the combs alone put them. The electric guitar has the law now, at a power of
1.4, and a softer pick: **Contact Hardness** rests at 0.3 where it stood at 0.6. With its
other controls as they were the held-out error is 0.145 where it was 0.150, and 33 of the 46
notes are closer. Those notes were played at one dynamic, so a harder stroke adds nothing to
the power here as it does on the guitar.

Two things are left open on it. Read from the combs alone, the same recordings can also be
told as a pick 3.5% of the string from the bridge and no law, 4.3 dB from the recorded
partials where a pick further up with a law is 5.1 dB; the instrument puts a pick no nearer
than 5%, and with it there the low strings are much too bright. And the same fits ask for
more than the pluck: with **Damping** near 0.3, where it rests at 0.03, the held-out error is
0.127, which is not taken up here.

The slapped bass is read beside three recorded electric basses, each note played finger-style,
with the thumb and popped. What is compared is what slapping does to a note: each measure less
the same measure of the same note plucked. These are means over notes that had no part in
setting the model, read on 2026-11-24.

| Slapped less plucked | Recorded, thumb | Here | Recorded, pop | Here |
| --- | --- | --- | --- | --- |
| Level | −3.3 dB | −2.2 dB | −2.1 dB | −3.9 dB |
| The blow over the note it leaves | 6.0 dB | 3.1 dB | 2.1 dB | 4.1 dB |
| The peak over the note | 6.0 dB | 5.1 dB | 2.6 dB | 3.8 dB |
| The fundamental's share | −4.7 dB | −3.8 dB | −0.6 dB | −6.2 dB |
| Fall from 0.1 s to 0.5 s | 0.5 dB | 1.3 dB | 0.7 dB | 1.6 dB |

A thumbed note's blow is the measure furthest out: it stands 3 dB less over the note it leaves
than a recorded one's.

A plucked violin's notes on its D and E strings fall by 17 to 310 dB a second in the Iowa
recordings, read from 5 dB under their loudest to 25 dB under, and by 66 to 450 dB a second
here; the median of one over the other is 1.25. The recorded open string rings four times as
long as a stopped one beside it, which the model does not tell apart. The tremolo, the
harmonics and the flutter-tongue are held to what each of them is by the tests, not to a
recording.

## Development verification

```sh
cargo test -p auris-synth -p auris-session
cargo test -p auris-gpui --bins physical
cargo run --release -p auris-synth --example physical_probe
cargo run --release -p auris-synth --example physical_bench

cargo build --release -p auris-synth --example physical_fit_render
uv run tools/eval/fetch_physical_reference.py target/physical-reference
uv run tools/eval/prepare_physical_reference.py target/physical-reference \
  --lock tools/eval/references/iowa-notes.json
uv run tools/eval/evaluate_physical_mel.py target/physical-reference \
  <a worker frozen earlier> target/release/examples/physical_fit_render target/physical-eval
uv run tools/eval/piano_register.py target/piano-register prepare
uv run tools/eval/piano_register.py target/piano-register evaluate \
  <a worker frozen earlier> target/release/examples/physical_fit_render target/piano-register/evaluation.json
uv run tools/eval/bass_slap.py fetch target/slap-reference
uv run tools/eval/bass_slap.py measure target/slap-reference \
  target/release/examples/physical_fit_render target/slap-reference/measure.json
```

The tests assert on numbers: that every model is in tune across its range at three sample
rates, that a render does not depend on the host's block size, that nothing on the audio thread
allocates; that a piano is stretched the way a tuner stretches one and falls fast and then
slowly; that a bowed string moves as Helmholtz said at every pressure; that a clarinet has no
even harmonics and speaks at the softest breath; that a slapped string never gains energy from
its frets, and a thumb and a string never hold more between them than the thumb came with;
that a plucked string ends with its key down, a tremolo's bow turns a dozen times a second, a
harmonic has lost the octave under it within a tenth of a second, and a fluttered note stays
on its pitch. `physical_probe` plays single notes and prints
each one's level, pitch and decay; `physical_bench` prints the share of a processor each model
takes. `physical_fit_render` is the worker the measuring scripts under `tools/eval` drive:
freeze a copy of it before changing anything that sounds, and compare the two against the
recordings afterwards. The recordings are downloaded into `target/` and never committed.

A search over a voicing turns the dials in `auris_synth::physical::calibration` through the
worker's `dials` field, without rebuilding for each candidate. That needs
`--features physical-calibration`; an application build has no dials.
