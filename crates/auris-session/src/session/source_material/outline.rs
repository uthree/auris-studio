//! What another song holds, in the terms placing bars of it is asked in.
//!
//! An agent choosing which chorus goes where in a medley needs the form before the notes: the
//! sections and their bars, the tempo and key each one is in, the chords it runs over, what is
//! sung there, and the tracks it could take. That is all this reports — no notes — so a song of
//! a hundred bars outlines in a few kilobytes, and each answer is in the units `place` takes.

use auris_core::{Project, Ticks, TrackKind};
use auris_sampler::{DRUM_SAMPLER_ID, SAMPLER_ID, plays_recordings, stored_preset};
use serde_json::{Value, json};

/// The most sections an outline lists.
const MAX_SECTIONS: usize = 48;
/// The most bars of chords one section lists.
const MAX_CHORD_BARS: u32 = 64;
/// The most characters of lyrics one section lists.
const MAX_LYRIC_CHARS: usize = 400;
/// The most tracks an outline lists.
const MAX_TRACKS: usize = 64;

// The arrangement ends just before the exclusive end tick, including at meter changes.
pub(super) fn bar_count(project: &Project, end: Ticks) -> u32 {
    if end > Ticks::ZERO {
        project.signatures.bar_of(end - Ticks(1))
    } else {
        0
    }
}

/// A song's form and tracks, without its notes.
pub fn outline(project: &Project) -> Value {
    let signatures = &project.signatures;
    let end = project.end_tick();
    let last_bar = bar_count(project, end);
    let bar = |tick: Ticks| signatures.bar_of(tick);
    let bars_between = |from: Ticks, to: Ticks| {
        let first = bar(from);
        let last = bar((to - Ticks(1)).max(from));
        last + 1 - first
    };

    let mut sections = Vec::new();
    let spans = project.sections.spans_in(Ticks::ZERO, end.max(Ticks(1)));
    for span in spans.iter().take(MAX_SECTIONS) {
        let first = bar(span.start);
        let count = bars_between(span.start, span.end);
        let chords: Vec<String> = (first..first + count.min(MAX_CHORD_BARS))
            .map(|n| {
                project
                    .harmony
                    .numeral_at(signatures.bar_start(n))
                    .map_or_else(|| "-".into(), |numeral| numeral.to_string())
            })
            .collect();
        let mut lyrics = String::new();
        for line in project.lyrics.spans_in(span.start, span.end) {
            if !lyrics.is_empty() {
                lyrics.push(' ');
            }
            lyrics.push_str(&line.text);
        }
        if lyrics.chars().count() > MAX_LYRIC_CHARS {
            lyrics = lyrics.chars().take(MAX_LYRIC_CHARS).collect::<String>() + "…";
        }
        sections.push(json!({
            "section": span.label, "instance": span.instance,
            "start_bar": first, "bars": count,
            "bpm": round(project.tempo_map.bpm_at(span.start)),
            "meter": signatures.signature_at(span.start).to_string(),
            "key": project.harmony.key_at(span.start).to_text(),
            "chords": chords.join(" | "),
            "lyrics": (!lyrics.is_empty()).then_some(lyrics),
        }));
    }

    let tracks: Vec<Value> = project
        .tracks
        .iter()
        .take(MAX_TRACKS)
        .map(|track| {
            let clips = track.kind.note_clips();
            let notes: usize = clips
                .into_iter()
                .flatten()
                .map(|clip| clip.notes.len())
                .sum();
            let span = clips.into_iter().flatten().fold(None, |range, clip| {
                let (from, to) = (clip.start, clip.sounding_end());
                Some(match range {
                    None => (from, to),
                    Some((a, b)) => (std::cmp::min(a, from), std::cmp::max(b, to)),
                })
            });
            let audio = track.kind.as_audio().map(|inner| inner.clips.len());
            json!({
                "track": track.id.0, "name": track.name, "kind": track.kind.label(),
                "sound": sound(project, &track.kind),
                "notes": clips.map(|_| notes),
                "audio_clips": audio,
                "bars": span.map(|(from, to)| json!([bar(from), bar((to - Ticks(1)).max(from))])),
                "routed_to": track.outputs.iter().filter_map(|output| match output.to {
                    auris_core::Destination::Bus(bus) => Some(bus.0),
                    auris_core::Destination::Master => None,
                }).collect::<Vec<_>>(),
            })
        })
        .collect();

    json!({
        "bars": last_bar,
        "seconds": round(project.duration_seconds()),
        "bpm": round(project.bpm()),
        "tempo_changes": project.tempo_map.points().len().saturating_sub(1),
        "key": project.harmony.key_at(Ticks::ZERO).to_text(),
        "meter": signatures.signature_at(Ticks::ZERO).to_string(),
        "sections": sections,
        "more_sections": spans.len() > MAX_SECTIONS,
        "tracks": tracks,
        "more_tracks": project.tracks.len() > MAX_TRACKS,
        "brief": project.creation_brief.as_deref().map(|brief| brief.chars().take(600).collect::<String>()),
    })
}

/// What a track sounds with, in a phrase: a SoundFont preset by name, a voice, a hosted plugin
/// or an instrument id.
fn sound(project: &Project, kind: &TrackKind) -> Option<String> {
    match kind {
        TrackKind::Instrument(inner) | TrackKind::Drum(inner) => {
            if inner.is_hosted() {
                return Some(format!("hosted plugin {}", inner.instrument_id));
            }
            if inner.instrument_id == SAMPLER_ID || inner.instrument_id == DRUM_SAMPLER_ID {
                if plays_recordings(&inner.instrument_state) {
                    return Some("sampler playing recordings".into());
                }
                if let Some(preset) = stored_preset(&inner.instrument_state) {
                    let font = project
                        .soundfonts
                        .get(&preset.font)
                        .map_or("missing SoundFont", |font| font.name.as_str());
                    return Some(format!("{font} {}:{}", preset.bank, preset.patch));
                }
            }
            Some(inner.instrument_id.clone())
        }
        TrackKind::Singer(inner) => inner
            .voice
            .as_ref()
            .map(|voice| format!("voice {}", voice.name)),
        TrackKind::Audio(_) | TrackKind::Bus => None,
    }
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use auris_core::theory::key::Key;
    use auris_core::theory::numeral::Numeral;
    use auris_core::{Note, Project, Ticks};

    #[test]
    fn an_outline_names_each_section_with_its_bars_key_chords_and_lyrics() {
        let bar = |n: i64| Ticks(3840 * n);
        let mut project = Project::new("Song", 48_000.0);
        project
            .harmony
            .keys
            .set_initial(Key::parse("D major").unwrap());
        project
            .harmony
            .chords
            .set_point(Ticks::ZERO, Some(Numeral::parse("I").unwrap()));
        project
            .harmony
            .chords
            .set_point(bar(1), Some(Numeral::parse("V").unwrap()));
        project
            .sections
            .set_point(Ticks::ZERO, Some("Verse".into()));
        project.sections.set_point(bar(2), Some("Chorus".into()));
        project.lyrics.set_line(bar(2), Some("ひかりのなか".into()));
        let lead = project.add_instrument_track("Lead", "x");
        let clip = project
            .add_midi_clip(lead, "Line", Ticks::ZERO, bar(4))
            .unwrap();
        project
            .midi_clip_mut(clip)
            .unwrap()
            .notes
            .push(Note::new(62, Ticks::ZERO, bar(4)));

        let outline = super::outline(&project);
        assert_eq!(outline["bars"], 4);
        let sections = outline["sections"].as_array().unwrap();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0]["section"], "Verse");
        assert_eq!(sections[0]["start_bar"], 1);
        assert_eq!(sections[0]["bars"], 2);
        assert_eq!(sections[0]["chords"], "I | V");
        assert_eq!(sections[1]["start_bar"], 3);
        assert_eq!(sections[1]["key"], "D major");
        assert_eq!(sections[1]["lyrics"], "ひかりのなか");
        assert_eq!(outline["tracks"][0]["notes"], 1);
        assert_eq!(outline["tracks"][0]["bars"], serde_json::json!([1, 4]));
    }
}
