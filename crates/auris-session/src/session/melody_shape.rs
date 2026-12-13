//! How a melody moves across the song's sections, and whether each chorus lifts.
//!
//! A chorus that sits where the verse and pre-chorus already were is heard as more of the same,
//! however good its words are. Composers asked to "open the range in the chorus" wrote choruses a
//! semitone or two above the pre-chorus on average and a whole tone above it at the peak, which
//! nobody hears as a lift. The numbers here are what a composer can check before calling the
//! score done: each section's register and movement, and for every chorus the lift over the
//! section that leads into it.

use auris_core::theory::pitch::midi_name;
use auris_core::{Project, Ticks, TrackId, loop_passes};
use serde_json::{Value, json};

/// Average lift, in semitones, below which a chorus is reported as not rising.
///
/// A minor third: the smallest move of a whole section's centre that is heard as a new register
/// rather than as the same tune sung a little higher.
pub const MIN_MEAN_LIFT: f64 = 3.0;

/// Peak lift, in semitones, below which a chorus is reported as not reaching higher.
pub const MIN_PEAK_LIFT: i32 = 2;

/// An interval this wide or wider, in semitones, counts as a leap: a perfect fourth.
pub const LEAP: i32 = 5;

/// Whether a section label names a chorus, in the words composers actually use. A pre-chorus
/// or a post-chorus leads into one or away from it and is not one, however it is spelled:
/// `Pre-chorus 1`, `PreChorus2`, `プリサビ`.
pub fn is_chorus(label: &str) -> bool {
    let label: String = label
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && !"-_‐・".contains(*c))
        .collect();
    ["サビ", "chorus", "hook", "refrain"].iter().any(|word| {
        label.match_indices(word).any(|(at, _)| {
            !["pre", "post", "プリ", "プレ", "ポスト"]
                .iter()
                .any(|prefix| label[..at].ends_with(prefix))
        })
    })
}

struct Section {
    label: String,
    pitches: Vec<i32>,
    opening_return: Option<Value>,
    lower_voice: Vec<Value>,
}

// Offer a short sketch only where harmony is known. Stay near a third
// below, preferring a smooth line through changes. Never write the take.
fn lower_voice(project: &Project, notes: &[(Ticks, i32)]) -> Vec<Value> {
    let mut previous: Option<i32> = None;
    notes
        .iter()
        .take(8)
        .filter_map(|&(at, lead)| {
            let chord = project.harmony.chord_at(at)?;
            let pitch = (3..=7)
                .map(|gap| lead - gap)
                .filter(|&p| p >= 0 && chord.contains_midi(p))
                .min_by_key(|&p| {
                    previous.map_or(0, |last| (p - last).abs()) + (lead - p - 4).abs()
                })?;
            previous = Some(pitch);
            Some(json!({"tick":at.raw(),"midi":pitch}))
        })
        .collect()
}

// Find a short restatement even when the answer changes the rest of the line.
// Compare written intervals and onset spacing, ignoring release and transposition.
fn opening_return(project: &Project, notes: &[(Ticks, i32)]) -> Option<Value> {
    const MOTIF: usize = 4;
    let head = notes.get(..MOTIF)?;
    let mut contour = None;
    for answer in notes[MOTIF..].windows(MOTIF) {
        if !(1..MOTIF).all(|i| head[i].0 - head[0].0 == answer[i].0 - answer[0].0) {
            continue;
        }
        let shift = answer[0].1 - head[0].1;
        if (1..MOTIF).all(|i| answer[i].1 - head[i].1 == shift) {
            return Some(json!({
                "from_bar": project.signatures.bar_beat_at(head[0].0).0,
                "returns_at_bar": project.signatures.bar_beat_at(answer[0].0).0,
                "match": "intervals", "transpose_semitones": shift,
            }));
        }
        // A chord change can turn a major third into a minor one. Compare
        // every pair so the relative heights and repeated pitches survive,
        // then keep looking for a stronger, interval-for-interval return.
        if contour.is_none()
            && (1..MOTIF)
                .all(|i| (0..i).all(|j| head[i].1.cmp(&head[j].1) == answer[i].1.cmp(&answer[j].1)))
        {
            contour = Some(answer[0].0);
        }
    }
    contour.map(|at| {
        json!({
            "from_bar": project.signatures.bar_beat_at(head[0].0).0,
            "returns_at_bar": project.signatures.bar_beat_at(at).0,
            "match": "contour",
        })
    })
}

impl Section {
    fn mean(&self) -> f64 {
        self.pitches.iter().map(|p| f64::from(*p)).sum::<f64>() / self.pitches.len() as f64
    }

    fn low(&self) -> i32 {
        self.pitches.iter().copied().min().unwrap_or_default()
    }

    fn high(&self) -> i32 {
        self.pitches.iter().copied().max().unwrap_or_default()
    }

    fn intervals(&self) -> impl Iterator<Item = i32> + '_ {
        self.pitches
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
    }
}

/// The section-by-section shape of one track's melody, with a warning for each chorus that
/// does not lift above the section leading into it.
pub fn melody_shape(project: &Project, track: TrackId) -> Result<Value, String> {
    let source = project.track(track).ok_or("Unknown track ID")?;
    let clips = source
        .kind
        .note_clips()
        .ok_or("Choose an instrument or singer track holding the melody")?;
    let mut notes: Vec<(Ticks, i32)> = Vec::new();
    let mut last_end = Ticks::ZERO;
    for clip in clips.iter().filter(|clip| !clip.muted) {
        for (offset, span) in loop_passes(clip.length, clip.loop_end) {
            for note in clip.playable_notes().filter(|note| note.start < span) {
                let at = clip.start + offset + note.start;
                notes.push((at, i32::from(note.pitch)));
                last_end = last_end.max(at + note.length.min(span - note.start));
            }
        }
    }
    notes.sort();
    // The top line of anything sounding together: a melody, not its doubled chord tones.
    notes.dedup_by(|later, earlier| {
        if later.0 == earlier.0 {
            earlier.1 = earlier.1.max(later.1);
            true
        } else {
            false
        }
    });
    if notes.is_empty() {
        return Err("The track has no notes".into());
    }
    let end = notes.last().map_or(Ticks::ZERO, |note| note.0) + Ticks(1);
    let mut sections: Vec<Section> = Vec::new();
    for span in project.sections.spans_in(Ticks::ZERO, end) {
        let start = notes.partition_point(|(at, _)| *at < span.start);
        let stop = notes.partition_point(|(at, _)| *at < span.end);
        let part = &notes[start..stop];
        if !part.is_empty() {
            sections.push(Section {
                lower_voice: if source.kind.as_singer().is_some() && is_chorus(&span.label) {
                    lower_voice(project, part)
                } else {
                    Vec::new()
                },
                label: span.label,
                pitches: part.iter().map(|&(_, pitch)| pitch).collect(),
                opening_return: opening_return(project, part),
            });
        }
    }
    if sections.is_empty() {
        return Err(
            "No named section holds this track's notes; name the sections with edit_harmony first"
                .into(),
        );
    }
    let song_high = sections.iter().map(Section::high).max().unwrap_or_default();
    let checks = super::style_checks::style_checks(project.style);
    let mut warnings = Vec::new();
    let mut lifts = Vec::new();
    for (index, chorus) in sections.iter().enumerate() {
        if !checks.chorus_lift || !is_chorus(&chorus.label) {
            continue;
        }
        let leaps = chorus.intervals().filter(|step| *step >= LEAP).count();
        let widest = chorus.intervals().max().unwrap_or_default();
        let Some(before) = index.checked_sub(1).map(|i| &sections[i]) else {
            continue;
        };
        if is_chorus(&before.label) {
            continue;
        }
        let mean_lift = chorus.mean() - before.mean();
        let peak_lift = chorus.high() - before.high();
        lifts.push(json!({
            "chorus": chorus.label, "after": before.label,
            "mean_lift_semitones": (mean_lift * 10.0).round() / 10.0,
            "peak_lift_semitones": peak_lift,
            "chorus_leaps": leaps, "chorus_widest_interval": widest,
        }));
        if mean_lift < MIN_MEAN_LIFT {
            warnings.push(format!(
                "{} sits only {:.1} semitones above {} on average; lift its register by at least {MIN_MEAN_LIFT} or set {} lower",
                chorus.label, mean_lift, before.label, before.label
            ));
        }
        if peak_lift < MIN_PEAK_LIFT {
            warnings.push(format!(
                "{} peaks at {}, only {peak_lift} semitones above {}'s {}; give the chorus the higher peak",
                chorus.label,
                midi_name(chorus.high()),
                before.label,
                midi_name(before.high())
            ));
        }
        if leaps == 0 {
            warnings.push(format!(
                "{} moves only by step (widest {widest} semitones); a chorus hook usually needs at least one leap of a fourth or more",
                chorus.label
            ));
        }
    }
    // A style with no lifted chorus is not asked where its chorus is.
    let choruses: Vec<&Section> = sections.iter().filter(|s| is_chorus(&s.label)).collect();
    if checks.chorus_lift && choruses.is_empty() {
        warnings.push(
            "No section is labelled as a chorus (サビ, chorus, hook), so no lift was checked"
                .into(),
        );
    } else if checks.chorus_lift && choruses.iter().all(|chorus| chorus.high() < song_high) {
        let peak = sections.iter().find(|s| s.high() == song_high).unwrap();
        warnings.push(format!(
            "The song's highest note, {}, is in {}, not in a chorus",
            midi_name(song_high),
            peak.label
        ));
    }
    // The frame around the melody, while the form is still the score's to change: an intro
    // cannot be lengthened later without moving everything after it.
    let bar = |at: Ticks| {
        project
            .signatures
            .signature_at(at)
            .ticks_per_bar()
            .raw()
            .max(1) as f64
    };
    let first = notes.first().map_or(Ticks::ZERO, |note| note.0);
    let intro_bars = first.raw() as f64 / bar(Ticks::ZERO);
    let song_end = project.sections.end().max(last_end);
    let outro_bars = (song_end - last_end).raw().max(0) as f64 / bar(last_end);
    if let Some(frame) = checks.frame_bars {
        if intro_bars < frame {
            warnings.push(format!(
                "The melody starts after {intro_bars:.1} bars; plan an intro of at least {frame} bars into the form now, before anything is written after it"
            ));
        }
        if outro_bars < frame {
            warnings.push(format!(
                "The form ends {outro_bars:.1} bars after the melody; plan an outro of at least {frame} bars"
            ));
        }
    }
    let seconds = |at| project.tempo_map.ticks_to_seconds(at).0;
    let (lines, form_warnings) = super::melody_form::melody_form(project, track);
    warnings.extend(form_warnings);
    let report: Vec<Value> = sections
        .iter()
        .map(|section| {
            json!({
                "section": section.label, "notes": section.pitches.len(),
                "opening_return": section.opening_return,
                "lower_voice_sketch": section.lower_voice,
                "low": midi_name(section.low()), "high": midi_name(section.high()),
                "range_semitones": section.high() - section.low(),
                "mean_pitch": (section.mean() * 10.0).round() / 10.0,
                "leaps": section.intervals().filter(|step| *step >= LEAP).count(),
                "widest_interval": section.intervals().max().unwrap_or_default(),
            })
        })
        .collect();
    Ok(json!({
        "track": track.0, "sections": report, "chorus_lifts": lifts, "lines": lines, "warnings": warnings,
        "intro_seconds": (seconds(first)*10.0).round()/10.0,
        "outro_seconds": ((seconds(song_end)-seconds(last_end))*10.0).round()/10.0,
        "intro_bars": (intro_bars * 10.0).round() / 10.0,
        "outro_bars": (outro_bars * 10.0).round() / 10.0,
        "note": "Top written notes. Lift compares to the preceding section. opening_return finds the first four notes again in the same section with identical onset spacing. It prefers matching intervals, then the same pitch ordering (contour). Null is not a fault.",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::Note;

    /// A one-bar pre-chorus and one-bar chorus, framed by `intro` and `outro` bars.
    fn framed(verse: &[u8], chorus: &[u8], intro: i64, outro: i64) -> (Project, TrackId) {
        let mut project = Project::new("Song", 48_000.0);
        let track = project.add_singer_track("Lead", "auris.synth.vocal");
        let bar = Ticks::QUARTER * 4;
        project
            .sections
            .set_point(Ticks::ZERO, Some("Intro".into()));
        project
            .sections
            .set_point(bar * intro, Some("Bメロ".into()));
        project
            .sections
            .set_point(bar * (intro + 1), Some("サビ1".into()));
        project
            .sections
            .set_point(bar * (intro + 2), Some("Outro".into()));
        project.sections.set_point(bar * (intro + 2 + outro), None);
        let clip = project
            .add_midi_clip(track, "Lead", bar * intro, bar * 2)
            .unwrap();
        let notes = verse
            .iter()
            .chain(chorus)
            .enumerate()
            .map(|(i, pitch)| Note::new(*pitch, Ticks::QUARTER * i as i64, Ticks::QUARTER))
            .collect();
        project.midi_clip_mut(clip).unwrap().notes = notes;
        (project, track)
    }

    fn song(verse: &[u8], chorus: &[u8]) -> (Project, TrackId) {
        framed(verse, chorus, 8, 8)
    }

    #[test]
    fn frame_reports_elapsed_time() {
        let (project, track) = song(&[60, 62, 64, 65], &[67, 69, 71, 72]);
        let report = melody_shape(&project, track).unwrap();
        assert_eq!(report["intro_seconds"], 16.0);
        assert!(report["outro_seconds"].as_f64().unwrap() >= 16.0);
    }

    #[test]
    fn lower_voice_needs_a_chord_and_obeys_changes() {
        use auris_core::theory::numeral::Numeral;
        let mut project = Project::new("Test", 48000.0);
        let notes = [(Ticks::ZERO, 67), (Ticks::QUARTER, 67)];
        assert!(lower_voice(&project, &notes).is_empty());
        project
            .harmony
            .chords
            .set_point(Ticks::ZERO, Numeral::parse("I"));
        project
            .harmony
            .chords
            .set_point(Ticks::QUARTER, Numeral::parse("V"));
        let sketch = lower_voice(&project, &notes);
        assert_eq!(sketch[0]["midi"], 64);
        assert_eq!(sketch[1]["midi"], 62);
    }

    #[test]
    fn opening_returns_allow_transposition_but_require_the_same_rhythm() {
        let project = Project::new("Hook", 48_000.0);
        let mut notes: Vec<_> = [60, 67, 65, 62, 62, 69, 67, 64]
            .into_iter()
            .enumerate()
            .map(|(i, pitch)| (Ticks::QUARTER * i as i64, pitch))
            .collect();
        assert_eq!(
            opening_return(&project, &notes),
            Some(json!({
                "from_bar":1, "returns_at_bar":2, "match":"intervals", "transpose_semitones":2
            }))
        );
        notes[6].0 += Ticks(120);
        assert!(opening_return(&project, &notes).is_none());
        let (project, track) = song(&[60, 67, 65, 62], &[62, 69, 67, 64]);
        let report = melody_shape(&project, track).unwrap();
        assert!(report["sections"][0]["opening_return"].is_null());
    }

    #[test]
    fn a_varied_return_keeps_pitch_order_but_a_later_exact_return_wins() {
        let project = Project::new("Drop", 48_000.0);
        let mut notes: Vec<_> = [76, 71, 68, 71, 74, 70, 65, 70, 76, 71, 68, 71]
            .into_iter()
            .enumerate()
            .map(|(i, pitch)| (Ticks::QUARTER * i as i64, pitch))
            .collect();
        let varied = opening_return(&project, &notes[..8]).unwrap();
        assert_eq!(varied["match"], "contour");
        assert_eq!(varied["returns_at_bar"], 2);
        assert!(varied.get("transpose_semitones").is_none());
        assert_eq!(
            opening_return(&project, &notes).unwrap()["returns_at_bar"],
            3
        );
        notes[7].1 = 72;
        assert!(opening_return(&project, &notes[..8]).is_none());
    }

    #[test]
    fn a_short_frame_is_reported_while_the_form_can_still_change() {
        let (project, track) = framed(&[60, 62, 64, 62], &[67, 72, 67, 74], 4, 2);
        let report = melody_shape(&project, track).unwrap();
        let warnings: Vec<&str> = report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w.as_str().unwrap())
            .collect();
        assert_eq!(report["intro_bars"], 4.0);
        assert_eq!(report["outro_bars"], 2.0);
        assert!(
            warnings[0].contains("starts after 4.0 bars"),
            "{warnings:?}"
        );
        assert!(warnings[1].contains("ends 2.0 bars after"), "{warnings:?}");
    }

    #[test]
    fn a_chorus_that_stays_where_the_pre_chorus_was_is_reported() {
        // Up a semitone and a half on average, a whole tone at the peak, and only by step.
        let (project, track) = song(&[64, 65, 67, 65], &[65, 67, 69, 66]);
        let report = melody_shape(&project, track).unwrap();
        let warnings = report["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(
            warnings[0]
                .as_str()
                .unwrap()
                .contains("1.5 semitones above Bメロ")
        );
        assert!(warnings[1].as_str().unwrap().contains("only by step"));
        assert_eq!(report["chorus_lifts"][0]["mean_lift_semitones"], 1.5);
        assert_eq!(report["chorus_lifts"][0]["peak_lift_semitones"], 2);
    }

    #[test]
    fn a_style_without_a_lifted_chorus_is_not_asked_for_one() {
        use auris_core::style::Genre;
        let (mut project, track) = song(&[64, 65, 67, 65], &[65, 67, 69, 66]);
        project.style.genre = Some(Genre::Ambient);
        let report = melody_shape(&project, track).unwrap();
        assert_eq!(report["warnings"], json!([]));
        assert_eq!(report["chorus_lifts"], json!([]));
    }

    #[test]
    fn a_loop_has_no_frame_to_report() {
        use auris_core::style::Usage;
        let (mut project, track) = framed(&[60, 62, 64, 62], &[67, 72, 67, 74], 4, 2);
        project.style.usage = Some(Usage::LoopBgm);
        let report = melody_shape(&project, track).unwrap();
        assert_eq!(report["warnings"], json!([]));
        // The measurements stay: only the demand for eight bars goes.
        assert_eq!(report["intro_bars"], 4.0);
    }

    #[test]
    fn a_pre_chorus_is_not_a_chorus_however_it_is_spelled() {
        for label in [
            "Pre-chorus 1",
            "PreChorus2",
            "pre chorus",
            "Post-Chorus",
            "プリサビ",
        ] {
            assert!(!is_chorus(label), "{label}");
        }
        for label in [
            "Chorus 1",
            "Final Chorus",
            "サビ2",
            "落ちサビ",
            "ラストサビ",
            "Hook",
        ] {
            assert!(is_chorus(label), "{label}");
        }
    }

    #[test]
    fn a_chorus_is_judged_against_a_pre_chorus_named_in_english() {
        let (mut project, track) = song(&[64, 65, 67, 65], &[65, 67, 69, 66]);
        let bar = Ticks::QUARTER * 4;
        project
            .sections
            .set_point(bar * 8, Some("Pre-chorus 1".into()));
        project.sections.set_point(bar * 9, Some("Chorus 1".into()));
        let report = melody_shape(&project, track).unwrap();
        assert_eq!(report["chorus_lifts"].as_array().unwrap().len(), 1);
        assert_eq!(report["chorus_lifts"][0]["chorus"], "Chorus 1");
        assert_eq!(report["chorus_lifts"][0]["after"], "Pre-chorus 1");
        let warnings = report["warnings"].as_array().unwrap();
        assert!(
            warnings
                .iter()
                .all(|w| !w.as_str().unwrap().starts_with("Pre-chorus")),
            "{warnings:?}"
        );
    }

    #[test]
    fn a_chorus_that_lifts_and_leaps_passes() {
        let (project, track) = song(&[60, 62, 64, 62], &[67, 72, 67, 74]);
        let report = melody_shape(&project, track).unwrap();
        assert_eq!(report["warnings"].as_array().unwrap().len(), 0, "{report}");
        assert_eq!(report["sections"][1]["high"], "D5");
        assert_eq!(report["sections"][1]["widest_interval"], 7);
    }
}
