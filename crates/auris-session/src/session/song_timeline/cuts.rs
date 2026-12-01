//! Where a picture could change: the moments the score itself turns at.
//!
//! Parts are read on a grid of sixteenths, as what reaches the mix rather than what is written: a
//! part whose notes play on under a fader pulled to nothing — its own, or a bus's on the way out
//! — is not playing. That is how a stop before a last chorus is usually made.

use std::collections::{BTreeMap, BTreeSet};

use auris_core::project::Tap;
use auris_core::time::Ticks;
use auris_core::{ParamTarget, Project, Track, TrackId};
use serde::Serialize;

use super::{Clock, Moment, TimelineSection};

/// The grid parts are read on.
const SLOT: Ticks = Ticks(Ticks::QUARTER.0 / 4);

/// Bars a part must rest before it can be heard to leave and to come back.
const REST_BARS: f64 = 1.5;

/// Bars a part must rest for that to count when it does so alone. A bell that answers every
/// other bar rests too, and its answers are not turns in the song.
const LONE_REST_BARS: f64 = 4.0;

/// How many parts moving together make a turn of any rest.
const TOGETHER: usize = 3;

/// How far under its loudest a part's automated level must be to count as silent, in dB.
const SILENT_DB: f32 = -24.0;

/// The shortest silence of the whole backing that is a break, in slots: one quarter note.
const BREAK_SLOTS: usize = 4;

/// Bars the backing must have played without such a gap before one is a break: in sparse writing
/// the gaps are the rhythm.
const STEADY_BARS: usize = 2;

/// How many parts must have been playing for their silence to be a break.
const BREAK_PARTS: usize = 2;

/// The tempo ratio that is a jump rather than a nuance.
const TEMPO_JUMP: f64 = 1.05;

/// How many hits a drum bar must differ by from its section's usual one to be a fill: a cymbal
/// added or a kick dropped is not one.
const FILL_HITS: usize = 4;

/// What happens at a cut.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CutReason {
    /// A named section begins.
    Section {
        /// Its name.
        label: String,
        /// Which occurrence of the name it is.
        instance: usize,
    },
    /// Parts begin, or come back after a rest.
    PartsEnter {
        /// The track names.
        parts: Vec<String>,
    },
    /// Parts fall silent for a while.
    PartsLeave {
        /// The track names.
        parts: Vec<String>,
    },
    /// Every instrument and drum stops.
    Break {
        /// When one of them sounds again, unless none does.
        #[serde(skip_serializing_if = "Option::is_none")]
        until: Option<Moment>,
    },
    /// The instruments come back after such a break.
    Return,
    /// The drums leave their usual bar on the way to a section.
    Fill {
        /// The section it leads into.
        into: String,
    },
    /// The key changes.
    Key {
        /// The new key.
        key: String,
    },
    /// The tempo jumps.
    Tempo {
        /// The new tempo.
        bpm: f64,
    },
    /// The meter changes.
    Meter {
        /// The new signature.
        signature: String,
    },
    /// The rendered sound changes where nothing above does.
    Sound,
}

impl CutReason {
    /// How much this alone recommends a cut, with `parts` in the whole song.
    fn weight(&self, parts: usize) -> f64 {
        let share = |names: &[String]| names.len() as f64 / parts.max(1) as f64;
        match self {
            Self::Section { .. } => 0.5,
            Self::PartsEnter { parts } => 0.1 + 0.9 * share(parts),
            Self::PartsLeave { parts } => 0.05 + 0.5 * share(parts),
            Self::Break { .. } => 0.3,
            Self::Return => 0.4,
            Self::Fill { .. } => 0.1,
            Self::Key { .. } => 0.3,
            Self::Tempo { .. } | Self::Meter { .. } => 0.2,
            Self::Sound => 0.0,
        }
    }
}

/// One part of the song, on the grid.
struct Part {
    name: String,
    /// Whether it is one of the instruments whose silence is a break.
    backing: bool,
    /// Whether it is heard, slot by slot.
    sounding: Vec<bool>,
}

/// A moment of the score and what happens at it.
pub(super) struct ScoreCut {
    pub(super) tick: Ticks,
    pub(super) reasons: Vec<CutReason>,
    pub(super) strength: f64,
}

/// Every moment of the score a picture could change at, in order. The first is never the start
/// of the song, which is not a cut.
pub(super) fn score_cuts(
    project: &Project,
    sections: &[TimelineSection],
    clock: Clock,
) -> Vec<ScoreCut> {
    let slots = slot_of(project.end_tick()).max(0) as usize;
    let (parts, drums) = read_parts(project, slots);
    let mut at: BTreeMap<i64, Vec<CutReason>> = BTreeMap::new();
    let mut add = |tick: Ticks, reason| at.entry(tick.raw()).or_default().push(reason);

    let spans = project.sections.spans_in(Ticks::ZERO, project.end_tick());
    for (span, section) in spans.iter().zip(sections) {
        add(
            span.start,
            CutReason::Section {
                label: section.label.clone(),
                instance: section.instance,
            },
        );
    }

    let mut enters: BTreeMap<usize, Vec<Edge>> = BTreeMap::new();
    let mut leaves: BTreeMap<usize, Vec<Edge>> = BTreeMap::new();
    for part in &parts {
        let phrases = phrases(project, &part.sounding);
        for (index, (from, to)) in phrases.iter().enumerate() {
            let rested = index.checked_sub(1).map(|before| from - phrases[before].1);
            let rests = phrases.get(index + 1).map(|next| next.0 - to);
            let edge = |rest: Option<usize>, at: usize| Edge {
                part: &part.name,
                lone: rest
                    .is_none_or(|rest| rest as f64 >= bar_slots(project, at) * LONE_REST_BARS),
            };
            enters.entry(*from).or_default().push(edge(rested, *from));
            if *to < slots {
                leaves.entry(*to).or_default().push(edge(rests, *to));
            }
        }
    }
    for (slot, parts) in turns(enters) {
        add(tick_of(slot), CutReason::PartsEnter { parts });
    }
    for (slot, parts) in turns(leaves) {
        add(tick_of(slot), CutReason::PartsLeave { parts });
    }

    for (from, until) in breaks(project, &parts, slots) {
        add(
            tick_of(from),
            CutReason::Break {
                until: until
                    .map(|slot| clock.at(project.tempo_map.ticks_to_seconds(tick_of(slot)).0)),
            },
        );
        if let Some(until) = until {
            add(tick_of(until), CutReason::Return);
        }
    }

    for pair in spans.windows(2) {
        if let Some(tick) = fill(project, &drums, pair[0].start, pair[1].start) {
            add(
                tick,
                CutReason::Fill {
                    into: pair[1].label.clone(),
                },
            );
        }
    }

    for pair in project.harmony.keys.points().windows(2) {
        if pair[0].key != pair[1].key {
            add(
                pair[1].tick,
                CutReason::Key {
                    key: pair[1].key.to_text(),
                },
            );
        }
    }
    let tempos = project.tempo_map.stepped(Ticks::QUARTER);
    for pair in tempos.windows(2) {
        let ratio = pair[1].bpm / pair[0].bpm;
        if !(1.0 / TEMPO_JUMP..TEMPO_JUMP).contains(&ratio) {
            add(pair[1].tick, CutReason::Tempo { bpm: pair[1].bpm });
        }
    }
    for point in project.signatures.points().iter().skip(1) {
        add(
            point.tick,
            CutReason::Meter {
                signature: point.signature.to_string(),
            },
        );
    }

    let moments = at
        .into_iter()
        .filter(|(tick, _)| *tick > 0 && *tick < project.end_tick().raw())
        .map(|(tick, reasons)| ScoreCut {
            tick: Ticks(tick),
            strength: strength(&reasons, parts.len()),
            reasons,
        })
        .collect();
    gather(moments, parts.len())
}

fn strength(reasons: &[CutReason], parts: usize) -> f64 {
    let weight: f64 = reasons.iter().map(|reason| reason.weight(parts)).sum();
    (weight.min(1.0) * 100.0).round() / 100.0
}

/// Takes what happens within a quarter note of a stronger moment into that moment: a pickup into
/// a chorus and the strings a sixteenth late are the chorus beginning.
fn gather(mut moments: Vec<ScoreCut>, parts: usize) -> Vec<ScoreCut> {
    moments.sort_by(|a, b| b.strength.total_cmp(&a.strength).then(a.tick.cmp(&b.tick)));
    let mut kept: Vec<ScoreCut> = Vec::new();
    for moment in moments {
        let near = kept
            .iter_mut()
            .filter(|cut| (cut.tick - moment.tick).raw().abs() < Ticks::QUARTER.raw())
            .min_by_key(|cut| (cut.tick - moment.tick).raw().abs());
        match near {
            Some(cut) => moment
                .reasons
                .into_iter()
                .for_each(|reason| take_in(&mut cut.reasons, reason)),
            None => kept.push(moment),
        }
    }
    for cut in &mut kept {
        cut.strength = strength(&cut.reasons, parts);
    }
    kept.sort_by_key(|cut| cut.tick);
    kept
}

/// Adds a reason, joining the parts that enter or leave into one list.
fn take_in(reasons: &mut Vec<CutReason>, reason: CutReason) {
    for known in reasons.iter_mut() {
        match (known, &reason) {
            (CutReason::PartsEnter { parts }, CutReason::PartsEnter { parts: more })
            | (CutReason::PartsLeave { parts }, CutReason::PartsLeave { parts: more }) => {
                parts.extend_from_slice(more);
                return;
            }
            _ => {}
        }
    }
    reasons.push(reason);
}

/// One part starting or stopping.
struct Edge<'a> {
    part: &'a str,
    /// Whether it counts without company.
    lone: bool,
}

/// The edges that are turns of the song, by slot.
fn turns(edges: BTreeMap<usize, Vec<Edge>>) -> impl Iterator<Item = (usize, Vec<String>)> {
    edges.into_iter().filter_map(|(slot, edges)| {
        let together = edges.len() >= TOGETHER;
        let parts: Vec<String> = edges
            .iter()
            .filter(|edge| together || edge.lone)
            .map(|edge| edge.part.to_owned())
            .collect();
        (!parts.is_empty()).then_some((slot, parts))
    })
}

/// Where the whole backing stops after playing steadily, and where it comes back.
fn breaks(project: &Project, parts: &[Part], slots: usize) -> Vec<(usize, Option<usize>)> {
    let backing: Vec<bool> = (0..slots)
        .map(|slot| parts.iter().any(|part| part.backing && part.sounding[slot]))
        .collect();
    let mut found = Vec::new();
    // Silence before the first note is not a break, and nothing returns from the one at the end.
    let mut slot = backing.iter().position(|on| *on).unwrap_or(slots);
    let mut steady_from = slot;
    while let Some(from) = (slot..slots).find(|&slot| !backing[slot]) {
        let until = (from..slots).find(|&slot| backing[slot]);
        let to = until.unwrap_or(slots);
        if to - from >= BREAK_SLOTS {
            let bar = bar_slots(project, from) as usize;
            let before = from.saturating_sub(bar)..from;
            let playing = parts
                .iter()
                .filter(|part| part.backing && part.sounding[before.clone()].contains(&true))
                .count();
            if from - steady_from >= bar * STEADY_BARS && playing >= BREAK_PARTS {
                found.push((from, until));
            }
            steady_from = to;
        }
        slot = to;
    }
    found
}

/// The length of the bar at a slot, in slots.
fn bar_slots(project: &Project, slot: usize) -> f64 {
    let meter = &project.signatures;
    let bar = meter.signature_at(tick_of(slot)).ticks_per_bar();
    bar.raw() as f64 / SLOT.raw() as f64
}

pub(super) fn slot_of(tick: Ticks) -> i64 {
    (tick.raw() + SLOT.raw() / 2).div_euclid(SLOT.raw())
}

fn tick_of(slot: usize) -> Ticks {
    SLOT * slot as i64
}

/// Every part on the grid, and the drum hits heard, as slot and key.
fn read_parts(project: &Project, slots: usize) -> (Vec<Part>, BTreeSet<(usize, u8)>) {
    let mut parts = Vec::new();
    let mut drums = BTreeSet::new();
    for (track, audible) in project.tracks.iter().zip(project.solo_resolution()) {
        if track.mixer.mute || !audible {
            continue;
        }
        let mut sounding = vec![false; slots];
        let mut hits = Vec::new();
        let mut mark = |start: Ticks, end: Ticks| {
            let from = slot_of(start).max(0) as usize;
            let to = (slot_of(end).max(0) as usize).max(from + 1).min(slots);
            if let Some(slots) = sounding.get_mut(from..to) {
                slots.fill(true);
            }
            from
        };
        if let Some(audio) = track.kind.as_audio() {
            for clip in audio.clips.iter().filter(|clip| !clip.muted) {
                mark(
                    clip.start,
                    clip.start + project.audio_clip_sounding_ticks(clip),
                );
            }
        } else if let Some(played) = project.played_clips(track) {
            for clip in played.clips.iter().filter(|clip| !clip.muted) {
                let bpm = project.tempo_map.bpm_at(clip.start);
                for note in played.sounding_notes(clip, bpm, project.signatures.clone()) {
                    let start = clip.start + note.start;
                    let slot = mark(start, start + note.length);
                    if track.kind.is_drum() {
                        hits.push((slot, note.pitch));
                    }
                }
            }
        }
        if !sounding.contains(&true) {
            continue;
        }
        let open = open_slots(project, track, slots);
        for (on, open) in sounding.iter_mut().zip(&open) {
            *on &= open;
        }
        if sounding.contains(&true) {
            drums.extend(
                hits.into_iter()
                    .filter(|(slot, _)| open.get(*slot).copied().unwrap_or(false)),
            );
            parts.push(Part {
                name: track.name.clone(),
                backing: track.kind.as_audio().is_none() && !track.kind.is_singer(),
                sounding,
            });
        }
    }
    (parts, drums)
}

/// Whether a track's volume lets it be heard, slot by slot.
pub(super) fn open_slots(project: &Project, track: &Track, slots: usize) -> Vec<bool> {
    let levels: Vec<f32> = (0..slots)
        .map(|slot| level(project, track, tick_of(slot), 0))
        .collect();
    let loudest = levels.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    levels
        .into_iter()
        .map(|level| level.is_finite() && level > loudest + SILENT_DB)
        .collect()
}

/// The level a track reaches the master at by its loudest post-fader route, in dB.
fn level(project: &Project, track: &Track, tick: Ticks, depth: usize) -> f32 {
    // Routes cannot form a loop; the bound keeps a damaged document from making one.
    if track.mixer.mute || depth > project.tracks.len() {
        return f32::NEG_INFINITY;
    }
    let value = |target, still| project.automation.value_at(target, tick).unwrap_or(still);
    let fader = value(ParamTarget::TrackGain(track.id), track.mixer.gain_db);
    let route = track
        .outputs
        .iter()
        .filter(|output| output.tap == Tap::PostFader)
        .map(|output| {
            let target = ParamTarget::Output {
                track: track.id,
                to: output.to,
                tap: output.tap,
            };
            let onward = match output.to.bus().and_then(|id: TrackId| project.track(id)) {
                Some(bus) => level(project, bus, tick, depth + 1),
                None => 0.0,
            };
            value(target, output.gain_db) + onward
        })
        .fold(f32::NEG_INFINITY, f32::max);
    fader + route
}

/// The stretches a part plays without resting long, as slots.
fn phrases(project: &Project, sounding: &[bool]) -> Vec<(usize, usize)> {
    let mut phrases: Vec<(usize, usize)> = Vec::new();
    let mut slot = 0;
    while let Some(from) = (slot..sounding.len()).find(|&slot| sounding[slot]) {
        let to = (from..sounding.len())
            .find(|&slot| !sounding[slot])
            .unwrap_or(sounding.len());
        let bar = bar_slots(project, from);
        match phrases.last_mut() {
            Some((_, end)) if ((from - *end) as f64) < bar * REST_BARS => *end = to,
            _ => phrases.push((from, to)),
        }
        slot = to;
    }
    phrases
}

/// Where the last bar of the section `start..end` leaves the section's usual drum bar, when it
/// does by enough to be a fill.
fn fill(
    project: &Project,
    drums: &BTreeSet<(usize, u8)>,
    start: Ticks,
    end: Ticks,
) -> Option<Ticks> {
    let meter = &project.signatures;
    let mut bars: Vec<(Ticks, BTreeSet<(usize, u8)>)> = Vec::new();
    let mut bar = meter.bar_floor(start);
    while bar < end {
        let next = bar + meter.signature_at(bar).ticks_per_bar();
        let (from, to) = (slot_of(bar) as usize, slot_of(next) as usize);
        let hits = drums
            .range((from, 0)..(to, 0))
            .map(|(slot, key)| (slot - from, *key))
            .collect();
        bars.push((bar, hits));
        bar = next;
    }
    let (last, hits) = bars.pop()?;
    let mut counts: BTreeMap<&BTreeSet<(usize, u8)>, usize> = BTreeMap::new();
    for (_, hits) in bars.iter().filter(|(_, hits)| !hits.is_empty()) {
        *counts.entry(hits).or_default() += 1;
    }
    let usual = counts.into_iter().max_by_key(|(_, count)| *count)?.0;
    // Only hits that are added: drums that stop are a break, not a fill.
    let added: Vec<usize> = hits.difference(usual).map(|(slot, _)| *slot).collect();
    (added.len() >= FILL_HITS).then(|| {
        let beat = meter.signature_at(last).ticks_per_beat().raw().max(1);
        let first = SLOT.raw() * added[0] as i64;
        last + Ticks(first / beat * beat)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Session, SessionOptions};
    use auris_core::project::{Destination, Output};
    use auris_core::theory::key::Key;
    use auris_core::{AutomationCurve, Note};

    const BAR: Ticks = Ticks(Ticks::QUARTER.0 * 4);

    fn session() -> Session {
        Session::new(SessionOptions::headless()).unwrap()
    }

    /// A track of eighth notes through each range of bars, counted from 0.
    fn part(session: &mut Session, name: &str, bars: &[(i64, i64)]) -> TrackId {
        let track = session.add_default_instrument_track(name).unwrap();
        for (from, to) in bars {
            let length = BAR * (to - from);
            let clip = session
                .add_midi_clip(track, name, BAR * *from, length)
                .unwrap();
            let eighth = Ticks(Ticks::QUARTER.raw() / 2);
            let notes = (0..length.raw() / eighth.raw())
                .map(|index| Note::new(60, eighth * index, eighth))
                .collect();
            session.replace_notes(clip, notes).unwrap();
        }
        track
    }

    fn cuts(session: &Session) -> Vec<(u32, f64, Vec<CutReason>)> {
        session
            .song_timeline(None)
            .unwrap()
            .cuts
            .into_iter()
            .map(|cut| (cut.bar, cut.beat, cut.reasons))
            .collect()
    }

    fn enter(names: &[&str]) -> CutReason {
        CutReason::PartsEnter {
            parts: names.iter().map(|name| name.to_string()).collect(),
        }
    }

    fn leave(names: &[&str]) -> CutReason {
        CutReason::PartsLeave {
            parts: names.iter().map(|name| name.to_string()).collect(),
        }
    }

    #[test]
    fn a_part_enters_and_leaves_but_a_short_rest_is_phrasing() {
        let mut session = session();
        part(&mut session, "Keys", &[(0, 16)]);
        part(&mut session, "Pad", &[(4, 6), (8, 10)]);
        assert_eq!(
            cuts(&session),
            [
                (5, 1.0, vec![enter(&["Pad"])]),
                (11, 1.0, vec![leave(&["Pad"])])
            ]
        );
    }

    #[test]
    fn several_parts_resting_together_is_a_turn() {
        let mut session = session();
        part(&mut session, "Keys", &[(0, 12)]);
        for name in ["A", "B", "C"] {
            part(&mut session, name, &[(0, 6), (8, 12)]);
        }
        assert_eq!(
            cuts(&session),
            [
                (7, 1.0, vec![leave(&["A", "B", "C"])]),
                (9, 1.0, vec![enter(&["A", "B", "C"])])
            ]
        );
    }

    #[test]
    fn a_bus_pulled_to_nothing_silences_what_plays_into_it() {
        let mut session = session();
        part(&mut session, "Keys", &[(0, 12)]);
        let bus = session.project.add_bus_track("Band");
        for name in ["A", "B", "C"] {
            let track = part(&mut session, name, &[(0, 12)]);
            session.project.track_mut(track).unwrap().outputs =
                vec![Output::new(Destination::Bus(bus))];
        }
        for (bar, level) in [(0, 0.0), (6, -60.0), (8, 0.0)] {
            session.project.automation.set_point(
                ParamTarget::TrackGain(bus),
                None,
                AutomationCurve::Hold,
                BAR * bar,
                level,
            );
        }
        let found = cuts(&session);
        assert_eq!(found[0], (7, 1.0, vec![leave(&["A", "B", "C"])]));
        assert_eq!(found[1], (9, 1.0, vec![enter(&["A", "B", "C"])]));
    }

    #[test]
    fn a_break_interrupts_a_steady_band_and_returns() {
        let mut session = session();
        part(&mut session, "Keys", &[(0, 4), (5, 8)]);
        part(&mut session, "Bass", &[(0, 4), (5, 8)]);
        let timeline = session.song_timeline(None).unwrap();
        let reasons: Vec<_> = timeline.cuts.iter().map(|cut| &cut.reasons[..]).collect();
        assert_eq!(reasons.len(), 2);
        assert_eq!(timeline.cuts[0].bar, 5);
        assert!(
            matches!(reasons[0], [CutReason::Break { until: Some(until) }] if until.seconds == 10.0)
        );
        assert_eq!(
            (timeline.cuts[1].bar, reasons[1]),
            (6, &[CutReason::Return][..])
        );
        // One instrument pausing is not the band stopping.
        let mut alone = self::session();
        part(&mut alone, "Keys", &[(0, 4), (5, 8)]);
        assert!(cuts(&alone).is_empty());
    }

    #[test]
    fn what_falls_within_a_beat_is_one_cut_at_the_strongest() {
        let mut session = session();
        part(&mut session, "Keys", &[(0, 8)]);
        let track = session.add_default_instrument_track("Voice").unwrap();
        let pickup = BAR * 4 - Ticks(Ticks::QUARTER.raw() / 2);
        let clip = session
            .add_midi_clip(track, "Voice", pickup, BAR * 4)
            .unwrap();
        session
            .replace_notes(clip, vec![Note::new(60, Ticks::ZERO, BAR * 4)])
            .unwrap();
        session
            .project
            .sections
            .set_point(BAR * 4, Some("Chorus".into()));
        session.project.harmony.keys.set_point(
            BAR * 4,
            Key::new(
                auris_core::theory::pitch::PitchClass::new(2),
                auris_core::theory::scale::ScaleId::Major,
            ),
        );
        let found = cuts(&session);
        assert_eq!((found[0].0, found[0].1), (5, 1.0));
        let kinds = &found[0].2;
        assert!(
            matches!(&kinds[0], CutReason::Section { label, instance: 1 } if label == "Chorus")
        );
        assert!(matches!(&kinds[1], CutReason::Key { key } if key.starts_with('D')));
        assert_eq!(kinds[2], enter(&["Voice"]));
    }

    #[test]
    fn a_fill_is_named_for_the_section_it_leads_into() {
        let mut session = session();
        let track = session.add_default_drum_track("Kit").unwrap();
        let clip = session
            .add_midi_clip(track, "Kit", Ticks::ZERO, BAR * 8)
            .unwrap();
        let mut notes: Vec<Note> = (0..32)
            .map(|beat| Note::new(36, Ticks::QUARTER * beat, Ticks(120)))
            .collect();
        // Sixteenths from the third beat of the fourth bar.
        notes.extend(
            (0..8).map(|step| Note::new(45, BAR * 3 + Ticks::QUARTER * 2 + SLOT * step, SLOT)),
        );
        session.replace_notes(clip, notes).unwrap();
        for (bar, label) in [(0, "Verse"), (4, "Chorus")] {
            session
                .project
                .sections
                .set_point(BAR * bar, Some(label.into()));
        }
        let found = cuts(&session);
        assert_eq!(
            found[0],
            (
                4,
                3.0,
                vec![CutReason::Fill {
                    into: "Chorus".into()
                }]
            )
        );
        assert_eq!(found[1].0, 5);
    }

    #[test]
    fn a_jump_of_tempo_or_a_new_meter_is_a_cut_and_a_nuance_is_not() {
        let mut session = session();
        part(&mut session, "Keys", &[(0, 8)]);
        session.project.tempo_map.set_point(BAR * 2, 122.0);
        session.project.tempo_map.set_point(BAR * 4, 90.0);
        assert_eq!(
            cuts(&session),
            [(5, 1.0, vec![CutReason::Tempo { bpm: 90.0 }])]
        );
    }
}
