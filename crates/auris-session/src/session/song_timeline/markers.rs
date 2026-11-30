//! The timeline as markers a video editor imports.

use std::fmt::Write as _;

use super::{CutReason, SongTimeline, TimelineCut};
use crate::error::SessionError;

/// The weakest cut that becomes a marker.
pub(crate) const MARKED_CUT: f64 = 0.4;

/// What a marker marks.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Kind {
    Section,
    Cut,
    Direction,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Section => "section",
            Self::Cut => "cut",
            Self::Direction => "direction",
        }
    }

    /// The colour as DaVinci Resolve names it.
    fn color(self) -> &'static str {
        match self {
            Self::Section => "ResolveColorBlue",
            Self::Cut => "ResolveColorYellow",
            Self::Direction => "ResolveColorRed",
        }
    }
}

struct Marker {
    seconds: f64,
    kind: Kind,
    name: String,
    comment: String,
}

/// The sections, the stronger cuts and the directions, in order.
fn markers(timeline: &SongTimeline) -> Vec<Marker> {
    let mut markers: Vec<Marker> = Vec::new();
    for section in &timeline.sections {
        let cut = timeline
            .cuts
            .iter()
            .find(|cut| cut.at.seconds == section.span.start.seconds);
        markers.push(Marker {
            seconds: section.span.start.seconds,
            kind: Kind::Section,
            name: section_name(&section.label, section.instance),
            comment: cut.map(comment).unwrap_or_default(),
        });
    }
    for cut in &timeline.cuts {
        let named = timeline
            .sections
            .iter()
            .any(|section| section.span.start.seconds == cut.at.seconds);
        if !named && cut.strength >= MARKED_CUT {
            markers.push(Marker {
                seconds: cut.at.seconds,
                kind: Kind::Cut,
                name: cut.reasons.first().map(reason).unwrap_or_default(),
                comment: comment(cut),
            });
        }
    }
    for note in timeline.notes.iter().filter(|note| note.direction) {
        let mut lines = note.text.lines();
        markers.push(Marker {
            seconds: note.at.seconds,
            kind: Kind::Direction,
            name: lines.next().unwrap_or_default().to_owned(),
            comment: lines.collect::<Vec<_>>().join(" "),
        });
    }
    markers.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
    markers
}

fn section_name(label: &str, instance: usize) -> String {
    match instance {
        0 | 1 => label.to_owned(),
        more => format!("{label} ({more})"),
    }
}

fn comment(cut: &TimelineCut) -> String {
    let reasons: Vec<String> = cut
        .reasons
        .iter()
        .filter(|reason| !matches!(reason, CutReason::Section { .. }))
        .map(reason)
        .collect();
    reasons.join("; ")
}

fn reason(reason: &CutReason) -> String {
    match reason {
        CutReason::Section { label, instance } => section_name(label, *instance),
        CutReason::PartsEnter { parts } => format!("In: {}", parts.join(", ")),
        CutReason::PartsLeave { parts } => format!("Out: {}", parts.join(", ")),
        CutReason::Break { .. } => "Break".to_owned(),
        CutReason::Return => "Return".to_owned(),
        CutReason::Fill { into } => format!("Fill into {into}"),
        CutReason::Key { key } => format!("Key: {key}"),
        CutReason::Tempo { bpm } => format!("Tempo: {bpm:.0}"),
        CutReason::Meter { signature } => format!("Meter: {signature}"),
        CutReason::Sound => "Sound".to_owned(),
    }
}

/// One line of text, whatever was typed.
fn line(text: &str) -> String {
    text.split(|c: char| c.is_control() || c == '|')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A frame rate an editor has: the whole rate it counts in, and whether it runs at 1000/1001.
fn rate(timeline: &SongTimeline) -> Result<(u64, bool), SessionError> {
    let refused = |text: &str| Err(SessionError::Timeline(text.into()));
    let Some(fps) = timeline.fps else {
        return refused("editor markers count in frames: name a frame rate");
    };
    let whole = fps.round();
    if (fps - whole).abs() < 1e-3 {
        return Ok((whole as u64, false));
    }
    let whole = fps.ceil();
    if (fps - whole * 1000.0 / 1001.0).abs() < 0.01 {
        return Ok((whole as u64, true));
    }
    refused("editor markers need a whole frame rate or 23.976, 29.97, 59.94 or the like")
}

/// The frame a moment falls in, at the rate the timeline counts in.
fn frame(timeline: &SongTimeline, seconds: f64) -> u64 {
    (seconds * timeline.fps.unwrap_or_default()).round() as u64
}

/// A spreadsheet: one marker a row.
pub(super) fn csv(timeline: &SongTimeline) -> String {
    let cell = |text: &str| format!("\"{}\"", line(text).replace('"', "\"\""));
    let mut text = String::from("seconds,frame,kind,name,comment\n");
    for marker in markers(timeline) {
        let frame = timeline
            .fps
            .map(|_| frame(timeline, marker.seconds).to_string())
            .unwrap_or_default();
        let _ = writeln!(
            text,
            "{:.6},{frame},{},{},{}",
            marker.seconds,
            marker.kind.name(),
            cell(&marker.name),
            cell(&marker.comment)
        );
    }
    text
}

/// An edit list whose events carry the marker comments DaVinci Resolve reads, on a timeline that
/// starts at one hour as Resolve's do.
pub(super) fn edl(timeline: &SongTimeline) -> Result<String, SessionError> {
    let (whole, _) = rate(timeline)?;
    let code = |frame: u64| {
        let seconds = frame / whole;
        format!(
            "{:02}:{:02}:{:02}:{:02}",
            1 + seconds / 3600,
            seconds / 60 % 60,
            seconds % 60,
            frame % whole
        )
    };
    let mut text = format!(
        "TITLE: {}\nFCM: NON-DROP FRAME\n\n",
        line(&timeline.project)
    );
    for (index, marker) in markers(timeline).iter().enumerate() {
        let at = frame(timeline, marker.seconds);
        let (from, to) = (code(at), code(at + 1));
        let name = match marker.comment.is_empty() {
            true => line(&marker.name),
            false => format!("{} - {}", line(&marker.name), line(&marker.comment)),
        };
        let _ = write!(
            text,
            "{:03}  001      V     C        {from} {to} {from} {to}  \n |C:{} |M:{name} |D:1\n\n",
            index + 1,
            marker.kind.color(),
        );
    }
    Ok(text)
}

/// A Final Cut Pro 7 XML sequence holding nothing but the markers, as Premiere Pro imports.
pub(super) fn xml(timeline: &SongTimeline) -> Result<String, SessionError> {
    let (whole, ntsc) = rate(timeline)?;
    let escape = |text: &str| {
        line(text)
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let clock = format!(
        "<rate><timebase>{whole}</timebase><ntsc>{}</ntsc></rate>",
        if ntsc { "TRUE" } else { "FALSE" }
    );
    let end = (timeline.ends.last_bar.seconds * timeline.fps.unwrap_or_default()).ceil() as u64;
    let mut text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n<xmeml version=\"4\">\n\
         <sequence>\n<name>{}</name>\n<duration>{end}</duration>\n{clock}\n\
         <media><video><format><samplecharacteristics>{clock}</samplecharacteristics></format>\
         <track/></video></media>\n",
        escape(&timeline.project)
    );
    for marker in markers(timeline) {
        let _ = writeln!(
            text,
            "<marker><name>{}</name><comment>{}</comment><in>{}</in><out>-1</out></marker>",
            escape(&marker.name),
            escape(&marker.comment),
            frame(timeline, marker.seconds)
        );
    }
    text.push_str("</sequence>\n</xmeml>\n");
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::super::TimelineFormat;
    use crate::prelude::CommentHost;
    use crate::{Session, SessionOptions};
    use auris_core::Note;
    use auris_core::time::Ticks;

    const BAR: Ticks = Ticks(Ticks::QUARTER.0 * 4);

    /// Eight bars at 120 BPM: Verse, then a chorus marked up with awkward text.
    fn session() -> Session {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        session.project.name = "A & B".into();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Tune", Ticks::ZERO, BAR * 8)
            .unwrap();
        session
            .replace_notes(clip, vec![Note::new(60, Ticks::ZERO, BAR * 8)])
            .unwrap();
        let sections = &mut session.project.sections;
        sections.set_point(Ticks::ZERO, Some("Verse".into()));
        sections.set_point(BAR * 4, Some("サビ <1>".into()));
        let host = CommentHost::Track(track);
        session
            .add_comment(host, BAR * 2, None, "MV: 夜空|に \"流星\"\n左から右へ")
            .unwrap();
        session
            .add_comment(host, BAR * 3, None, "kick is too loud")
            .unwrap();
        session
    }

    #[test]
    fn comments_are_notes_and_those_for_the_video_are_directions() {
        let timeline = session().song_timeline(None).unwrap();
        let read: Vec<_> = timeline
            .notes
            .iter()
            .map(|note| (note.at.seconds, note.direction, note.text.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                (4.0, true, "夜空|に \"流星\"\n左から右へ"),
                (6.0, false, "kick is too loud"),
            ]
        );
        assert_eq!(timeline.notes[0].track, "Lead");
    }

    #[test]
    fn a_spreadsheet_has_a_row_a_marker() {
        let timeline = session().song_timeline(Some(30.0)).unwrap();
        assert_eq!(
            timeline.to_text(TimelineFormat::Csv).unwrap(),
            "seconds,frame,kind,name,comment\n\
             0.000000,0,section,\"Verse\",\"\"\n\
             4.000000,120,direction,\"夜空 に \"\"流星\"\"\",\"左から右へ\"\n\
             8.000000,240,section,\"サビ <1>\",\"\"\n"
        );
        let unframed = session().song_timeline(None).unwrap();
        let text = unframed.to_text(TimelineFormat::Csv).unwrap();
        assert!(text.contains("8.000000,,section"));
    }

    #[test]
    fn an_edit_list_starts_at_one_hour_and_counts_whole_frames() {
        let timeline = session().song_timeline(Some(30.0)).unwrap();
        let text = timeline.to_text(TimelineFormat::Edl).unwrap();
        assert!(text.starts_with("TITLE: A & B\nFCM: NON-DROP FRAME\n\n"));
        assert!(text.contains(
            "002  001      V     C        01:00:04:00 01:00:04:01 01:00:04:00 01:00:04:01  \n \
             |C:ResolveColorRed |M:夜空 に \"流星\" - 左から右へ |D:1\n"
        ));
        // Eight seconds at 29.97 is frame 240, which non-drop code calls eight seconds too.
        let ntsc = session().song_timeline(Some(30000.0 / 1001.0)).unwrap();
        let text = ntsc.to_text(TimelineFormat::Edl).unwrap();
        assert!(text.contains("01:00:08:00"), "{text}");
        for fps in [None, Some(27.3)] {
            let timeline = session().song_timeline(fps).unwrap();
            assert!(timeline.to_text(TimelineFormat::Edl).is_err());
            assert!(timeline.to_text(TimelineFormat::Xml).is_err());
        }
    }

    #[test]
    fn an_xml_sequence_escapes_names_and_says_its_rate() {
        let timeline = session().song_timeline(Some(24000.0 / 1001.0)).unwrap();
        let text = timeline.to_text(TimelineFormat::Xml).unwrap();
        assert!(text.contains("<timebase>24</timebase><ntsc>TRUE</ntsc>"));
        assert!(text.contains("<name>A &amp; B</name>"));
        assert!(text.contains("<name>サビ &lt;1&gt;</name><comment></comment><in>192</in>"));
        assert_eq!(text.matches("<marker>").count(), 3);
    }

    #[test]
    fn strong_cuts_are_marked_and_weak_ones_are_not() {
        let mut session = session();
        let track = session.add_default_instrument_track("Pad").unwrap();
        session
            .add_midi_clip(track, "Pad", BAR, BAR * 7)
            .and_then(|clip| session.replace_notes(clip, vec![Note::new(60, Ticks::ZERO, BAR * 7)]))
            .unwrap();
        let mut timeline = session.song_timeline(Some(30.0)).unwrap();
        let text = timeline.to_text(TimelineFormat::Csv).unwrap();
        assert!(
            text.contains("2.000000,60,cut,\"In: Pad\",\"In: Pad\""),
            "{text}"
        );
        timeline.cuts[0].strength = 0.39;
        let text = timeline.to_text(TimelineFormat::Csv).unwrap();
        assert!(!text.contains(",cut,"));
    }
}
