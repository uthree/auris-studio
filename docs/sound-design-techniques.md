# Sound design techniques

How to make a sound effect or an ambience by reasoning rather than by taste: name the physical
event, derive its numbers, build it, and check the numbers on the result. One technique per
section, each with what it is for and how to do it with the Auris tools. The
`auris-sound-design` skill names these techniques in a short index; this page is what
`search_documentation` returns for the detail, and the only place it is written.

Physics gives the pitches, the decays and the timing of an event. It does not by itself make a
convincing game sound: listeners rate physically modelled effects below recordings, and the
experts who reviewed procedurally made effects asked for more low end, layering, a stronger first
impact and some space. The techniques below therefore come in three groups: planning, the
physical models, and the craft that turns a correct sound into a usable one.

## Planning

### Sound brief

Before building anything, write down what is being made: the event, the style of the project
(realistic, cinematic, cartoon, sci-fi, fantasy, retro 8-bit), where it plays (a game event, a
UI action, a loop under a scene, a cut in a video), its length, mono or stereo, how many
variations, whether it loops, the file format and sample rate, and the peak or loudness target.
A brief that names none of these still implies them: a footstep is short, mono and needs
variations; an ambience is long, stereo and loops. Record the defaults chosen and why.

### Choosing the source

The style decides where the sound comes from, before any synthesis:

| Style | First choice | Also |
| --- | --- | --- |
| Retro 8-bit, chiptune, pixel-art | `design_sfx` on a Sound Effects (`auris.synth.sfx`) track | `auris.synth.chiptune` notes |
| Realistic everyday sounds (doors, footsteps, glass, cloth, water, ambience) | A recording (`audio_assets` `search_online`, `search`, `import_url`) | A physical model when no recording fits, for variations, or as a layer |
| Cinematic action and impacts | Layers: a recording or a physical model for the body, synthesis for the weight | Auris physical instruments for metal and resonance |
| Sci-fi, magic, UI | Synthesis: physical-model scripts and Auris instruments (mallets, bells, FM, pads) | Recordings processed beyond recognition |

The Sound Effects instrument is the sfxr voice: pulse, saw, triangle and register noise under a
pitch program, with a crusher. Its sound is retro whatever the settings, so it is not a noise
source for a realistic or cinematic brief; filtered noise from a script is. A recording carries
its licence: keep the source page, the credit and the licence with the project, and do not use
a file whose terms are unknown.

### Event analysis

Name the physical event in one sentence: what strikes, rubs, breaks, flows or moves through the
air, made of what, how large, how fast. Then split it:

* **Excitation** — what puts energy in: an impact (short force pulse), friction (stick-slip),
  turbulence (air past an edge), many small collisions, bubbles, a blast.
* **Resonators** — what rings: the struck object, the surface it hits, a cavity, a room.
* **Radiation and space** — how it reaches the listener: distance, direction, the room or the
  open air.

Each part gets numbers from the techniques below (sizes, speeds, materials, counts, rates), and
each number is written into the script that makes the sound, with its reason in a comment. A
door opening is a latch impact, a hinge creaking by stick-slip, a leaf ringing as a thick wooden
plate, an edge scraping stone, and a stop; each is its own layer.

## Physical models

### Modal impacts

A struck or dropped object rings as a sum of damped sinusoids, one per mode:
`x(t) = Σ a_k · exp(-t / T_k) · sin(2π f_k t)`. Three things decide what it sounds like.

The material sets the decay. Each mode falls to 1/e in `T_k = τ / f_k` seconds, so high modes die
first; a decay that is the same at every frequency does not sound like any one material. In
Klatzky, Pai and Krotkov's listening tests the boundaries where half the listeners named each
material lay at about τ = 3 for rubber and wood, 130 for glass and 450 for steel. Damping by a
hand, a mount or a gasket shortens these.

The shape sets the frequency ratios. A free bar (a xylophone bar, a plank, a block) rings at
about 1 : 2.756 : 5.404 : 8.933; a bar clamped at one end (a tine, a music-box tooth) at
1 : 6.267 : 17.55 : 34.39; an ideal circular membrane at 1 : 1.594 : 2.136 : 2.296 : 2.653; a
string at whole-number multiples. Plates and irregular objects have dense, inharmonic modes:
draw them from a seeded random spread around the size's fundamental rather than inventing a
pattern. Larger objects ring lower in proportion to their size.

The contact sets the brightness. An impact is a force pulse about as long as the contact lasts,
modelled as a half-sine; its spectrum falls away above about 1 / (contact time). A hard, fast
strike is short and excites the high modes; a soft or slow one (a fingertip, felt, rubber) is
long and leaves only the low ones. Where the object is struck changes which modes are loud:
a mode with a node at the strike point stays silent.

### Bounces and drops

An object that bounces strikes again after `2v / g` seconds at a speed reduced by the
coefficient of restitution `e` (about 0.5 for a soft block, 0.8 to 0.9 for a hard ball), so the
intervals shorten and the impacts weaken in a fixed ratio. Each bounce is a modal impact whose
force pulse follows the speed; a cartoon bounce can exaggerate `e` or the number of bounces, but
keeps the shortening, which is what makes it read as a bounce.

### Friction

Creaks, squeaks and scrapes are stick-slip: the surfaces stick, the force builds, they slip,
and each slip is a small impulse into the resonators. The slip rate follows the sliding speed
and the pressure, so a hinge creak rises and falls with how fast the door turns and is never a
steady tone. Model it as a train of short pulses whose rate follows a speed curve, with some
jitter in timing and size, driving the modes of what rubs (the hinge, the door leaf). A scrape
over a rough surface is the same with the roughness as the excitation: noise, band-limited
by the contact, whose level and brightness follow the speed.

### Aeolian whoosh

Something thin moving through air sheds vortices at the Strouhal frequency `f = 0.2 · u / d`,
with `u` the speed and `d` the thickness. A swung blade or rod moves faster towards its tip
(`u = ω r`), so each point along it sheds at its own frequency: the whoosh is band-limited noise
spread over that range, rising and falling with the swing's speed and louder as it gets faster.
Shape the angular speed over the swing (a smooth accelerate-then-stop curve), compute the band
at each moment from the blade's dimensions, and filter noise through it. An object flying past
adds a Doppler shift, `f' = f · c / (c - v)` approaching and `c / (c + v)` receding, and a level
that peaks at the closest point.

### Particle collisions

Gravel, rain, debris, shards, maracas, sand and coins are many small collisions. Cook's PhISEM
controls them with four quantities: the energy put in, how quickly the system loses it, the
number of objects, and their resonant frequencies. Place the collisions as a Poisson process
whose rate follows the energy over time, give each a random size, and render each as a short
modal impact or a burst of filtered noise at its object's frequencies. A footstep on gravel is a
heel landing, a load that rises then falls as the weight rolls to the toe, and a crunch whose
collision rate follows that load; three footsteps are three seeds of the same model.

### Bubbles and liquid

A bubble in water rings at about `3.26 / r` Hz with `r` its radius in metres (1 mm sounds near
3.3 kHz), decays within a few tens of milliseconds, and rises in pitch as it nears the surface:
a short upward chirp. Pouring, dripping and splashing are bubble populations with a spread of
sizes placed in time like particle collisions. A drop on glass or a roof is an impact on that
surface first, then a splash.

### Blasts

An explosion's pressure wave follows the Friedlander form,
`p(t) = P · (1 - t / t*) · exp(-b · t / t*)`: a sharp rise, a short positive phase, then a
weaker suction. Larger charges lengthen `t*` and lower the sound; distance removes the high
frequencies first. A usable blast layers that pulse with a low thump (a falling sine), the
debris (particle collisions), and the space's reflections. Gunshots add the mechanism (modal
impacts of metal parts) to a short muzzle blast.

### Electrical and invented sounds

Sci-fi and magic sounds have no real event to model, but they can still be built from physical
ingredients and explicit numbers: a discharge is a broadband crack followed by arcs placed as a
Poisson process of impulses; an energy shot is a falling tone plus turbulence; a sparkle is a
cascade of struck glass or metal modes (long τ) with a slow swell under it. Decide the
ingredients and their timing, then exaggerate freely; avoid square and pulse oscillators unless
the brief is retro.

## Craft

### Layers

Build a sound from layers with separate jobs: a transient (the first few milliseconds that say
what was hit), a body (the ringing or the main tone), and a tail (decay, debris, room). Take each
layer from the source that does it best — a recorded body under a synthesized transient, or a
physical model with a recorded tail — align their onsets to the sample, and give them separate
registers so they add rather than mask. Put each layer on its own track so its level and effects
can be balanced and changed later.

### Exaggeration

Games and films exaggerate. A physically correct sound is often too thin and too polite: add low
end the real event would not have (a sub layer, a lower-pitched copy), make the first impact
stronger than the body, shorten what drags, and widen the contrast between the event and its
tail. Exaggerate after the model is right, as a deliberate layer or setting, so the physical part
stays explainable.

### Space around the sound

A dry synthesized sound sounds like nothing is around it. Add the space the scene has: a few
early reflections for a room, a short reverb for an interior, little but distance for open air.
Distance lowers the level by about 6 dB per doubling and removes high frequencies first. When
the game engine adds its own reverb or positioning, deliver the effect dry (and, if useful, a wet
version beside it) and say which is which.

### Variations

A sound that plays often (footsteps, hits, UI taps) needs several takes, or it becomes a
machine-gun repetition. Make three to five variations from different seeds of the same model, or
from different recordings processed alike, keeping the level and character matched. Game engines
then add a random pitch offset of a few tens of cents and a small volume change per play and
avoid repeating the last one; say so in the delivery notes rather than baking it in.

### Seamless loops

An ambience loop must join its end to its start with no click and no event cut in half. Build it
circular: make every filter and every random event wrap around the loop length (an FFT filter of
the whole buffer, events whose tails continue at the start), or render longer and crossfade the
end into the beginning. Check the join with `sound_design` `inspect_join` (end of the file
against its start) and keep the step well below the level of the material around it.

### Delivery format

Effects are usually mono, 48 kHz, with no silence at the head (a sound that starts late feels
late) and a short tail that has decayed into silence rather than been cut. Keep the sample peak
at or below -1 dBFS. Short effects are levelled by peak; integrated loudness needs at least
0.4 s of sound and suits ambiences and longer cues. Follow the project's own loudness target when
it has one, and match the level of effects that play side by side.

## Checking without ears

### Measure what was derived

A model without audio input cannot listen, so check the numbers the design promised. Render each
candidate to a WAV and measure it with `sound_design` `analyze`: the time to onset should be
near zero, the attack time short for an impact and long for a swell, and the time to 90% of the
energy close to the intended length. With `"profile": {}` the band levels over time show whether
the high bands die before the low ones as `τ / f` requires, whether a whoosh's energy moves up
and down with the swing, and whether a loop keeps an even level. Compare two candidates with
`compare_to` and report what differs. Numbers confirm that the design was carried out; they do
not prove the sound is good, and a report must not claim it was heard.

### Candidates and seeds

Make two or three candidates that differ in one deliberate way (a material's τ, the contact
time, the layer balance), measure them, and choose by the brief, giving the reason. Keep every
random choice behind an explicit seed and keep the script with its arguments in the project's
Workspace, so a chosen take can be rebuilt and a variation is a new seed rather than a new
script.

### Style check

Before delivery, check the result against the brief's style. For anything that is not retro, the
project should have no Sound Effects (`auris.synth.sfx`) track, no bit crusher, and no square or
pulse oscillator in a script; if one crept in as a convenient noise source, replace it. For a
recording, check that the licence allows the use and that the credit travels with the delivery.
