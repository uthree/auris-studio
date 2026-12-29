//! Chords: a root, a quality, and the notes that follow from them.

use std::fmt;

use super::key::Key;
use super::pitch::{OCTAVE, PitchClass, Spelling};
use super::scale::ScaleId;

/// The shape of a chord above its root.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Quality {
    /// A major triad.
    Major,
    /// A minor triad.
    Minor,
    /// Root and perfect fifth, with no third.
    Power5,
    /// A diminished triad.
    Diminished,
    /// An augmented triad.
    Augmented,
    /// The third replaced by a second.
    Sus2,
    /// The third replaced by a fourth.
    Sus4,
    /// Major triad with a major seventh.
    Major7,
    /// Major triad with a minor seventh: the dominant.
    Dominant7,
    /// Minor triad with a minor seventh.
    Minor7,
    /// Diminished triad with a minor seventh: half-diminished.
    HalfDiminished7,
    /// Diminished triad with a diminished seventh.
    Diminished7,
    /// Minor triad with a major seventh.
    MinorMajor7,
    /// Major triad with an added sixth.
    Major6,
    /// Minor triad with an added sixth.
    Minor6,
    /// Major triad with an added sixth and ninth.
    Major6Add9,
    /// Major triad with an added ninth and no seventh.
    Add9,
    /// Minor triad with an added ninth and no seventh.
    MinorAdd9,
    /// Major triad with an added eleventh and no seventh or ninth.
    Add11,
    /// Dominant seventh with a ninth.
    Dominant9,
    /// Major seventh with a ninth.
    Major9,
    /// Minor seventh with a ninth.
    Minor9,
    /// Dominant seventh with a ninth and eleventh.
    Dominant11,
    /// Major seventh with a ninth and eleventh.
    Major11,
    /// Minor seventh with a ninth and eleventh.
    Minor11,
    /// Dominant seventh with a thirteenth.
    Dominant13,
    /// Major seventh with a thirteenth.
    Major13,
    /// Minor seventh with a thirteenth.
    Minor13,
    /// Suspended fourth with a minor seventh.
    Dominant7Sus4,
    /// Dominant seventh with a flattened fifth.
    Dominant7Flat5,
    /// Dominant seventh with an augmented fifth (`aug7` / `7#5`).
    Dominant7Sharp5,
    /// Dominant seventh with a flattened ninth.
    Dominant7Flat9,
    /// Dominant seventh with a sharpened ninth.
    Dominant7Sharp9,
    /// Dominant seventh with a sharpened eleventh.
    Dominant7Sharp11,
    /// Dominant seventh with a flattened thirteenth.
    Dominant7Flat13,
    /// Altered dominant seventh (`7alt`: altered ninths and fifths/eleventh/thirteenth).
    Dominant7Altered,
    /// Major seventh with a sharpened eleventh (Lydian).
    Major7Sharp11,
    /// Major seventh with an augmented fifth (`augMaj7` / `maj7#5`).
    Major7Sharp5,
    /// Major seventh with a flattened fifth.
    Major7Flat5,
    /// Minor seventh with an augmented fifth.
    Minor7Sharp5,
    /// Half-diminished ninth (`m9b5`).
    HalfDiminished9,
    /// Half-diminished eleventh (`m11b5`).
    HalfDiminished11,
    /// Diminished triad with a major seventh (`dimMaj7`).
    DiminishedMajor7,
    /// Suspended fourth with a minor seventh and ninth (`9sus4`).
    Dominant9Sus4,
    /// Suspended fourth with a minor seventh, ninth and thirteenth (`13sus4`).
    Dominant13Sus4,
    /// Suspended fourth with a major seventh (`maj7sus4`).
    Major7Sus4,
    /// Suspended second with a minor seventh (`7sus2`).
    Dominant7Sus2,
    /// Suspended second with a major seventh (`maj7sus2`).
    Major7Sus2,
    /// Suspended fourth with an added ninth (`sus4add9`).
    Sus4Add9,
    /// Minor triad with an added sixth and ninth (`m6/9`).
    Minor6Add9,
    /// Minor-major seventh with a ninth (`mMaj9`).
    MinorMajor9,
    /// Minor-major seventh with a ninth and eleventh (`mMaj11`).
    MinorMajor11,
    /// Minor-major seventh with a ninth and thirteenth (`mMaj13`).
    MinorMajor13,
    /// Minor triad with an added eleventh and no seventh or ninth (`madd11`).
    MinorAdd11,
    /// Major triad with an added fourth (`add4`).
    Add4,
    /// Minor triad with an added fourth (`madd4`).
    MinorAdd4,
    /// Major triad with an added thirteenth and no seventh (`add13`).
    Add13,
    /// Minor triad with an added thirteenth and no seventh (`madd13`).
    MinorAdd13,
    /// Three-note quartal voicing stacked in perfect fourths (`quartal`).
    Quartal,
}

impl Quality {
    /// Every quality, for tests and pickers.
    pub const ALL: [Quality; 59] = [
        Quality::Major,
        Quality::Minor,
        Quality::Power5,
        Quality::Diminished,
        Quality::Augmented,
        Quality::Sus2,
        Quality::Sus4,
        Quality::Major7,
        Quality::Dominant7,
        Quality::Minor7,
        Quality::HalfDiminished7,
        Quality::Diminished7,
        Quality::MinorMajor7,
        Quality::Major6,
        Quality::Minor6,
        Quality::Major6Add9,
        Quality::Add9,
        Quality::MinorAdd9,
        Quality::Add11,
        Quality::Dominant9,
        Quality::Major9,
        Quality::Minor9,
        Quality::Dominant11,
        Quality::Major11,
        Quality::Minor11,
        Quality::Dominant13,
        Quality::Major13,
        Quality::Minor13,
        Quality::Dominant7Sus4,
        Quality::Dominant7Flat5,
        Quality::Dominant7Sharp5,
        Quality::Dominant7Flat9,
        Quality::Dominant7Sharp9,
        Quality::Dominant7Sharp11,
        Quality::Dominant7Flat13,
        Quality::Dominant7Altered,
        Quality::Major7Sharp11,
        Quality::Major7Sharp5,
        Quality::Major7Flat5,
        Quality::Minor7Sharp5,
        Quality::HalfDiminished9,
        Quality::HalfDiminished11,
        Quality::DiminishedMajor7,
        Quality::Dominant9Sus4,
        Quality::Dominant13Sus4,
        Quality::Major7Sus4,
        Quality::Dominant7Sus2,
        Quality::Major7Sus2,
        Quality::Sus4Add9,
        Quality::Minor6Add9,
        Quality::MinorMajor9,
        Quality::MinorMajor11,
        Quality::MinorMajor13,
        Quality::MinorAdd11,
        Quality::Add4,
        Quality::MinorAdd4,
        Quality::Add13,
        Quality::MinorAdd13,
        Quality::Quartal,
    ];

    /// Semitones above the root, ascending.
    pub fn intervals(self) -> &'static [i32] {
        match self {
            Quality::Major => &[0, 4, 7],
            Quality::Minor => &[0, 3, 7],
            Quality::Power5 => &[0, 7],
            Quality::Diminished => &[0, 3, 6],
            Quality::Augmented => &[0, 4, 8],
            Quality::Sus2 => &[0, 2, 7],
            Quality::Sus4 => &[0, 5, 7],
            Quality::Major7 => &[0, 4, 7, 11],
            Quality::Dominant7 => &[0, 4, 7, 10],
            Quality::Minor7 => &[0, 3, 7, 10],
            Quality::HalfDiminished7 => &[0, 3, 6, 10],
            Quality::Diminished7 => &[0, 3, 6, 9],
            Quality::MinorMajor7 => &[0, 3, 7, 11],
            Quality::Major6 => &[0, 4, 7, 9],
            Quality::Minor6 => &[0, 3, 7, 9],
            Quality::Major6Add9 => &[0, 4, 7, 9, 14],
            Quality::Add9 => &[0, 4, 7, 14],
            Quality::MinorAdd9 => &[0, 3, 7, 14],
            Quality::Add11 => &[0, 4, 7, 17],
            Quality::Dominant9 => &[0, 4, 7, 10, 14],
            Quality::Major9 => &[0, 4, 7, 11, 14],
            Quality::Minor9 => &[0, 3, 7, 10, 14],
            Quality::Dominant11 => &[0, 4, 7, 10, 14, 17],
            Quality::Major11 => &[0, 4, 7, 11, 14, 17],
            Quality::Minor11 => &[0, 3, 7, 10, 14, 17],
            Quality::Dominant13 => &[0, 4, 7, 10, 21],
            Quality::Major13 => &[0, 4, 7, 11, 21],
            Quality::Minor13 => &[0, 3, 7, 10, 21],
            Quality::Dominant7Sus4 => &[0, 5, 7, 10],
            Quality::Dominant7Flat5 => &[0, 4, 6, 10],
            Quality::Dominant7Sharp5 => &[0, 4, 8, 10],
            Quality::Dominant7Flat9 => &[0, 4, 7, 10, 13],
            Quality::Dominant7Sharp9 => &[0, 4, 7, 10, 15],
            Quality::Dominant7Sharp11 => &[0, 4, 7, 10, 18],
            Quality::Dominant7Flat13 => &[0, 4, 7, 10, 20],
            Quality::Dominant7Altered => &[0, 4, 10, 13, 15, 18, 20],
            Quality::Major7Sharp11 => &[0, 4, 7, 11, 18],
            Quality::Major7Sharp5 => &[0, 4, 8, 11],
            Quality::Major7Flat5 => &[0, 4, 6, 11],
            Quality::Minor7Sharp5 => &[0, 3, 8, 10],
            Quality::HalfDiminished9 => &[0, 3, 6, 10, 14],
            Quality::HalfDiminished11 => &[0, 3, 6, 10, 14, 17],
            Quality::DiminishedMajor7 => &[0, 3, 6, 11],
            Quality::Dominant9Sus4 => &[0, 5, 7, 10, 14],
            Quality::Dominant13Sus4 => &[0, 5, 7, 10, 14, 21],
            Quality::Major7Sus4 => &[0, 5, 7, 11],
            Quality::Dominant7Sus2 => &[0, 2, 7, 10],
            Quality::Major7Sus2 => &[0, 2, 7, 11],
            Quality::Sus4Add9 => &[0, 5, 7, 14],
            Quality::Minor6Add9 => &[0, 3, 7, 9, 14],
            Quality::MinorMajor9 => &[0, 3, 7, 11, 14],
            Quality::MinorMajor11 => &[0, 3, 7, 11, 14, 17],
            Quality::MinorMajor13 => &[0, 3, 7, 11, 14, 21],
            Quality::MinorAdd11 => &[0, 3, 7, 17],
            Quality::Add4 => &[0, 4, 5, 7],
            Quality::MinorAdd4 => &[0, 3, 5, 7],
            Quality::Add13 => &[0, 4, 7, 21],
            Quality::MinorAdd13 => &[0, 3, 7, 21],
            Quality::Quartal => &[0, 5, 10],
        }
    }

    /// The suffix written after the root.
    pub fn suffix(self) -> &'static str {
        match self {
            Quality::Major => "",
            Quality::Minor => "m",
            Quality::Power5 => "5",
            Quality::Diminished => "dim",
            Quality::Augmented => "aug",
            Quality::Sus2 => "sus2",
            Quality::Sus4 => "sus4",
            Quality::Major7 => "maj7",
            Quality::Dominant7 => "7",
            Quality::Minor7 => "m7",
            Quality::HalfDiminished7 => "m7b5",
            Quality::Diminished7 => "dim7",
            Quality::MinorMajor7 => "mMaj7",
            Quality::Major6 => "6",
            Quality::Minor6 => "m6",
            Quality::Major6Add9 => "6/9",
            Quality::Add9 => "add9",
            Quality::MinorAdd9 => "madd9",
            Quality::Add11 => "add11",
            Quality::Dominant9 => "9",
            Quality::Major9 => "maj9",
            Quality::Minor9 => "m9",
            Quality::Dominant11 => "11",
            Quality::Major11 => "maj11",
            Quality::Minor11 => "m11",
            Quality::Dominant13 => "13",
            Quality::Major13 => "maj13",
            Quality::Minor13 => "m13",
            Quality::Dominant7Sus4 => "7sus4",
            Quality::Dominant7Flat5 => "7b5",
            Quality::Dominant7Sharp5 => "7#5",
            Quality::Dominant7Flat9 => "7b9",
            Quality::Dominant7Sharp9 => "7#9",
            Quality::Dominant7Sharp11 => "7#11",
            Quality::Dominant7Flat13 => "7b13",
            Quality::Dominant7Altered => "7alt",
            Quality::Major7Sharp11 => "maj7#11",
            Quality::Major7Sharp5 => "maj7#5",
            Quality::Major7Flat5 => "maj7b5",
            Quality::Minor7Sharp5 => "m7#5",
            Quality::HalfDiminished9 => "m9b5",
            Quality::HalfDiminished11 => "m11b5",
            Quality::DiminishedMajor7 => "dimMaj7",
            Quality::Dominant9Sus4 => "9sus4",
            Quality::Dominant13Sus4 => "13sus4",
            Quality::Major7Sus4 => "maj7sus4",
            Quality::Dominant7Sus2 => "7sus2",
            Quality::Major7Sus2 => "maj7sus2",
            Quality::Sus4Add9 => "sus4add9",
            Quality::Minor6Add9 => "m6/9",
            Quality::MinorMajor9 => "mMaj9",
            Quality::MinorMajor11 => "mMaj11",
            Quality::MinorMajor13 => "mMaj13",
            Quality::MinorAdd11 => "madd11",
            Quality::Add4 => "add4",
            Quality::MinorAdd4 => "madd4",
            Quality::Add13 => "add13",
            Quality::MinorAdd13 => "madd13",
            Quality::Quartal => "quartal",
        }
    }

    /// The suffix to write after a roman numeral, where the plain one would be misread.
    ///
    /// After a chord *letter*, `C7` can only be a dominant seventh. After a *numeral*, `V7` means
    /// "with a seventh, whichever one the key holds" — an extension, which the key resolves —
    /// and a quality that was forced to `Dominant7` has to be spelled out to survive being read
    /// back. The same goes for `6`, `9`, `11` and `13`, and for a plain major, whose suffix is
    /// empty and would vanish entirely.
    ///
    /// Every spelling here is one [`Self::parse`] already accepts; nothing new is invented.
    pub fn numeral_suffix(self) -> &'static str {
        match self {
            Quality::Major => "M",
            Quality::Major6 => "maj6",
            Quality::Major6Add9 => "6add9",
            Quality::Minor6Add9 => "m6add9",
            Quality::Dominant7 => "dom7",
            Quality::Dominant9 => "dom9",
            Quality::Dominant11 => "dom11",
            Quality::Dominant13 => "dom13",
            other => other.suffix(),
        }
    }

    /// Reads a quality suffix, accepting the spellings chord charts actually use.
    pub fn parse(text: &str) -> Option<Self> {
        let normalized;
        let text = if text.contains('♭') || text.contains('♯') {
            normalized = text.replace('♭', "b").replace('♯', "#");
            normalized.as_str()
        } else {
            text
        };
        Some(match text {
            "" | "M" | "maj" | "major" => Quality::Major,
            "m" | "min" | "-" | "minor" => Quality::Minor,
            "5" => Quality::Power5,
            "dim" | "o" | "°" => Quality::Diminished,
            "aug" | "+" => Quality::Augmented,
            "sus2" => Quality::Sus2,
            "sus" | "sus4" => Quality::Sus4,
            "maj7" | "M7" | "Maj7" | "Δ" | "Δ7" | "ma7" => Quality::Major7,
            "7" | "dom7" => Quality::Dominant7,
            "m7" | "min7" | "-7" => Quality::Minor7,
            "m7b5" | "min7b5" | "-7b5" | "ø" | "ø7" | "halfdim" => Quality::HalfDiminished7,
            "dim7" | "o7" | "°7" => Quality::Diminished7,
            "mMaj7" | "mM7" | "minmaj7" | "-Maj7" | "m(maj7)" | "m(M7)" => Quality::MinorMajor7,
            "6" | "maj6" | "M6" => Quality::Major6,
            "m6" | "min6" | "-6" => Quality::Minor6,
            "6/9" | "6add9" | "69" => Quality::Major6Add9,
            "m6/9" | "m6add9" | "m69" | "min6/9" | "-6/9" => Quality::Minor6Add9,
            "add9" | "add2" => Quality::Add9,
            "madd9" | "minadd9" | "madd2" => Quality::MinorAdd9,
            "add11" => Quality::Add11,
            "madd11" | "minadd11" => Quality::MinorAdd11,
            "add4" => Quality::Add4,
            "madd4" | "minadd4" => Quality::MinorAdd4,
            "add13" => Quality::Add13,
            "madd13" | "minadd13" => Quality::MinorAdd13,
            "9" | "dom9" => Quality::Dominant9,
            "maj9" | "M9" | "Maj9" | "Δ9" => Quality::Major9,
            "m9" | "min9" | "-9" => Quality::Minor9,
            "11" | "dom11" => Quality::Dominant11,
            "maj11" | "M11" | "Maj11" | "Δ11" => Quality::Major11,
            "m11" | "min11" | "-11" => Quality::Minor11,
            "13" | "dom13" => Quality::Dominant13,
            "maj13" | "M13" | "Maj13" | "\u{394}13" => Quality::Major13,
            "m13" | "min13" | "-13" => Quality::Minor13,
            "7sus4" | "7sus" => Quality::Dominant7Sus4,
            "9sus4" | "9sus" => Quality::Dominant9Sus4,
            "13sus4" | "13sus" => Quality::Dominant13Sus4,
            "maj7sus4" | "M7sus4" | "Maj7sus4" | "Δ7sus4" => Quality::Major7Sus4,
            "7sus2" => Quality::Dominant7Sus2,
            "maj7sus2" | "M7sus2" | "Maj7sus2" | "Δ7sus2" => Quality::Major7Sus2,
            "sus4add9" => Quality::Sus4Add9,
            "7b5" => Quality::Dominant7Flat5,
            "7#5" | "aug7" | "+7" | "7+" => Quality::Dominant7Sharp5,
            "7b9" => Quality::Dominant7Flat9,
            "7#9" => Quality::Dominant7Sharp9,
            "7#11" => Quality::Dominant7Sharp11,
            "7b13" => Quality::Dominant7Flat13,
            "7alt" | "alt" => Quality::Dominant7Altered,
            "maj7#11" | "M7#11" | "Maj7#11" | "Δ7#11" => Quality::Major7Sharp11,
            "maj7#5" | "M7#5" | "Maj7#5" | "Δ7#5" | "augMaj7" | "augM7" | "+maj7" | "+M7" => {
                Quality::Major7Sharp5
            }
            "maj7b5" | "M7b5" | "Maj7b5" | "Δ7b5" => Quality::Major7Flat5,
            "m7#5" | "min7#5" | "-7#5" => Quality::Minor7Sharp5,
            "m9b5" | "min9b5" | "-9b5" | "ø9" => Quality::HalfDiminished9,
            "m11b5" | "min11b5" | "-11b5" | "ø11" => Quality::HalfDiminished11,
            "dimMaj7" | "dimM7" | "dim(maj7)" | "oMaj7" | "°Maj7" => Quality::DiminishedMajor7,
            "mMaj9" | "mM9" | "minmaj9" | "-Maj9" => Quality::MinorMajor9,
            "mMaj11" | "mM11" | "minmaj11" | "-Maj11" => Quality::MinorMajor11,
            "mMaj13" | "mM13" | "minmaj13" | "-Maj13" => Quality::MinorMajor13,
            "quartal" | "4" => Quality::Quartal,
            _ => return None,
        })
    }

    /// Parses a quality suffix together with any trailing parenthesized or chained modifiers
    /// such as `7(b9,#11)`, `m7(no5)`, `9#11`, or `add9(#11)`.
    pub fn parse_with_modifiers(text: &str) -> Option<(Self, ChordModifiers)> {
        let normalized;
        let text = if text.contains('♭') || text.contains('♯') {
            normalized = text.replace('♭', "b").replace('♯', "#");
            normalized.as_str()
        } else {
            text
        };

        // Try direct quality match first so canonical qualities like `7b9` stay `Dominant7Flat9`
        // rather than splitting into `Dominant7` + `(b9)`.
        if let Some(quality) = Self::parse(text) {
            return Some((quality, ChordModifiers::EMPTY));
        }

        // Peel trailing parenthesized modifier groups: e.g. `7(b9,#11)` or `maj7(9)(#11)`.
        let mut head = text.trim();
        let mut modifiers = ChordModifiers::EMPTY;
        while let Some(stripped) = head.strip_suffix(')') {
            let open = stripped.rfind('(')?;
            let inside = &stripped[open + 1..];
            let parsed = ChordModifiers::parse_group(inside)?;
            modifiers = modifiers.union(parsed);
            head = stripped[..open].trim_end();
            if let Some(quality) = Self::parse(head) {
                return Some((quality, modifiers));
            }
        }

        // Peel unparenthesized trailing modifiers such as `9#11`, `13b9`, `7b9#11`, `m7no5`.
        // Keep peeling as long as a simpler base quality still parses so `7b9#11` normalises to
        // `7(b9,#11)` instead of `7b9(#11)`.
        let mut extra = ChordModifiers::EMPTY;
        let mut cursor = head;
        let mut matched: Option<(Self, ChordModifiers)> = None;
        while let Some((rest, token)) = ChordModifiers::strip_trailing_token(cursor) {
            extra = extra.union(token);
            cursor = rest;
            if let Some(quality) = Self::parse(cursor) {
                matched = Some((quality, modifiers.union(extra)));
            }
        }

        matched
    }

    /// `true` when the chord has a minor third.
    pub fn is_minor(self) -> bool {
        self.intervals().contains(&3)
    }

    /// `true` when the chord already has a seventh or a sixth of some kind.
    pub fn has_seventh(self) -> bool {
        self.intervals()
            .iter()
            .any(|interval| matches!(interval, 9..=11))
    }

    /// The same chord with a seventh added, or itself when that means nothing.
    ///
    /// Which seventh a chord takes is decided by the triad underneath: a major triad takes a
    /// major seventh, a minor triad a minor one. A chord that already has one is left alone,
    /// which is what keeps a dominant a dominant.
    pub fn with_seventh(self) -> Self {
        match self {
            Quality::Major => Quality::Major7,
            Quality::Minor => Quality::Minor7,
            Quality::Diminished => Quality::HalfDiminished7,
            Quality::Sus2 => Quality::Dominant7Sus2,
            Quality::Sus4 => Quality::Dominant7Sus4,
            Quality::Major6 => Quality::Major7,
            Quality::Minor6 => Quality::Minor7,
            other => other,
        }
    }

    /// The same chord with a ninth added, or itself when that means nothing.
    pub fn with_ninth(self) -> Self {
        match self {
            Quality::Major => Quality::Add9,
            Quality::Major7 => Quality::Major9,
            Quality::Dominant7 => Quality::Dominant9,
            Quality::Minor7 => Quality::Minor9,
            Quality::MinorMajor7 => Quality::MinorMajor9,
            Quality::HalfDiminished7 => Quality::HalfDiminished9,
            Quality::Dominant7Sus4 => Quality::Dominant9Sus4,
            Quality::Major6 => Quality::Major6Add9,
            Quality::Minor6 => Quality::Minor6Add9,
            other => other,
        }
    }

    /// The same ninth chord with an eleventh added, or itself when that means nothing.
    pub fn with_eleventh(self) -> Self {
        match self {
            Quality::Major9 => Quality::Major11,
            Quality::Dominant9 => Quality::Dominant11,
            Quality::Minor9 => Quality::Minor11,
            Quality::MinorMajor9 => Quality::MinorMajor11,
            Quality::HalfDiminished9 => Quality::HalfDiminished11,
            other => other,
        }
    }

    /// The same seventh, ninth or eleventh chord with a thirteenth added, or itself when that
    /// means nothing.
    pub fn with_thirteenth(self) -> Self {
        match self {
            Quality::Major7 | Quality::Major9 | Quality::Major11 => Quality::Major13,
            Quality::Dominant7 | Quality::Dominant9 | Quality::Dominant11 => Quality::Dominant13,
            Quality::Minor7 | Quality::Minor9 | Quality::Minor11 => Quality::Minor13,
            Quality::MinorMajor7 | Quality::MinorMajor9 | Quality::MinorMajor11 => {
                Quality::MinorMajor13
            }
            Quality::Dominant7Sus4 | Quality::Dominant9Sus4 => Quality::Dominant13Sus4,
            other => other,
        }
    }
}

/// Bitmask of arbitrary chord alterations, added tensions, and tone omissions.
///
/// Kept `Copy` so [`Chord`] and [`Numeral`](super::numeral::Numeral) remain lightweight value
/// types while supporting combinations beyond the fixed [`Quality`] table: `7(b9,#11)`,
/// `m7(no5)`, `add9(#11)`, `C(omit3)`, and so on.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ChordModifiers(u16);

impl ChordModifiers {
    /// No alterations, added tensions, or omissions.
    pub const EMPTY: Self = Self(0);
    /// Flattened fifth (`b5`): replaces a perfect fifth with 6 semitones.
    pub const FLAT_5: Self = Self(1 << 0);
    /// Augmented fifth (`#5`): replaces a perfect fifth with 8 semitones.
    pub const SHARP_5: Self = Self(1 << 1);
    /// Flattened ninth (`b9`): adds 13 semitones.
    pub const FLAT_9: Self = Self(1 << 2);
    /// Natural ninth (`9` / `add9`): adds 14 semitones.
    pub const NAT_9: Self = Self(1 << 3);
    /// Augmented ninth (`#9`): adds 15 semitones.
    pub const SHARP_9: Self = Self(1 << 4);
    /// Added fourth (`add4`): adds 5 semitones.
    pub const ADD_4: Self = Self(1 << 5);
    /// Natural eleventh (`11` / `add11`): adds 17 semitones.
    pub const NAT_11: Self = Self(1 << 6);
    /// Augmented eleventh (`#11`): adds 18 semitones.
    pub const SHARP_11: Self = Self(1 << 7);
    /// Flattened thirteenth (`b13`): adds 20 semitones.
    pub const FLAT_13: Self = Self(1 << 8);
    /// Natural thirteenth (`13` / `add13`): adds 21 semitones.
    pub const NAT_13: Self = Self(1 << 9);
    /// Altered dominant tensions (`alt`): removes the perfect fifth and adds `b9`, `#9`, `#11`, `b13`.
    pub const ALT: Self = Self(1 << 10);
    /// Omit the root (`no1` / `omit1`).
    pub const OMIT_1: Self = Self(1 << 11);
    /// Omit the third (`no3` / `omit3`).
    pub const OMIT_3: Self = Self(1 << 12);
    /// Omit the fifth (`no5` / `omit5`).
    pub const OMIT_5: Self = Self(1 << 13);

    /// `true` when no modifiers are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// `true` when every bit in `flag` is set.
    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    /// Combines two modifier sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Parses a comma-separated group inside parentheses, such as `b9,#11` or `no5`.
    pub fn parse_group(group: &str) -> Option<Self> {
        let group = group.trim();
        if group.is_empty() {
            return None;
        }
        let mut combined = Self::EMPTY;
        for part in group.split(',') {
            let token = part.trim();
            if token.is_empty() {
                return None;
            }
            if let Some(single) = Self::parse_token(token) {
                combined = combined.union(single);
            } else {
                // Allow concatenated tokens inside parentheses such as `(b9#11)`.
                let mut rest = token;
                let mut found = false;
                while !rest.is_empty() {
                    let (next, parsed) = Self::strip_trailing_token(rest)?;
                    combined = combined.union(parsed);
                    rest = next;
                    found = true;
                }
                if !found {
                    return None;
                }
            }
        }
        (!combined.is_empty()).then_some(combined)
    }

    /// Parses a single modifier token.
    fn parse_token(token: &str) -> Option<Self> {
        Some(match token {
            "b5" | "-5" => Self::FLAT_5,
            "#5" | "+5" => Self::SHARP_5,
            "b9" | "-9" => Self::FLAT_9,
            "9" | "add9" | "add2" => Self::NAT_9,
            "#9" | "+9" => Self::SHARP_9,
            "add4" => Self::ADD_4,
            "11" | "add11" => Self::NAT_11,
            "#11" | "+11" => Self::SHARP_11,
            "b13" | "-13" => Self::FLAT_13,
            "13" | "add13" => Self::NAT_13,
            "alt" => Self::ALT,
            "no1" | "omit1" | "rootless" => Self::OMIT_1,
            "no3" | "omit3" => Self::OMIT_3,
            "no5" | "omit5" => Self::OMIT_5,
            _ => return None,
        })
    }

    /// Strips one recognized unparenthesized modifier from the end of `text`.
    fn strip_trailing_token(text: &str) -> Option<(&str, Self)> {
        // Ordered longest-first so `#11` matches before `11` and `b13` before `13`.
        const TOKENS: [(&str, ChordModifiers); 19] = [
            ("omit1", ChordModifiers::OMIT_1),
            ("omit3", ChordModifiers::OMIT_3),
            ("omit5", ChordModifiers::OMIT_5),
            ("add11", ChordModifiers::NAT_11),
            ("add13", ChordModifiers::NAT_13),
            ("add9", ChordModifiers::NAT_9),
            ("add4", ChordModifiers::ADD_4),
            ("no1", ChordModifiers::OMIT_1),
            ("no3", ChordModifiers::OMIT_3),
            ("no5", ChordModifiers::OMIT_5),
            ("#11", ChordModifiers::SHARP_11),
            ("b13", ChordModifiers::FLAT_13),
            ("alt", ChordModifiers::ALT),
            ("b9", ChordModifiers::FLAT_9),
            ("#9", ChordModifiers::SHARP_9),
            ("b5", ChordModifiers::FLAT_5),
            ("#5", ChordModifiers::SHARP_5),
            ("-5", ChordModifiers::FLAT_5),
            ("+5", ChordModifiers::SHARP_5),
        ];
        for (suffix, flag) in TOKENS {
            if let Some(rest) = text.strip_suffix(suffix) {
                return Some((rest, flag));
            }
        }
        None
    }

    /// Applies these alterations, tensions, and omissions to `base` intervals, returning sorted,
    /// deduplicated semitone offsets above the root.
    pub fn apply(self, base: &[i32]) -> Vec<i32> {
        let mut intervals = base.to_vec();
        if self.is_empty() {
            return intervals;
        }

        if self.contains(Self::FLAT_5) {
            intervals.retain(|&i| i != 7);
            intervals.push(6);
        }
        if self.contains(Self::SHARP_5) {
            intervals.retain(|&i| i != 7);
            intervals.push(8);
        }
        if self.contains(Self::ALT) {
            intervals.retain(|&i| i != 7);
            intervals.extend_from_slice(&[13, 15, 18, 20]);
        }
        if self.contains(Self::ADD_4) {
            intervals.push(5);
        }
        if self.contains(Self::FLAT_9) {
            intervals.push(13);
        }
        if self.contains(Self::NAT_9) {
            intervals.push(14);
        }
        if self.contains(Self::SHARP_9) {
            intervals.push(15);
        }
        if self.contains(Self::NAT_11) {
            intervals.push(17);
        }
        if self.contains(Self::SHARP_11) {
            intervals.push(18);
        }
        if self.contains(Self::FLAT_13) {
            intervals.push(20);
        }
        if self.contains(Self::NAT_13) {
            intervals.push(21);
        }
        if self.contains(Self::OMIT_3) {
            intervals.retain(|&i| i != 3 && i != 4);
        }
        if self.contains(Self::OMIT_5) {
            intervals.retain(|&i| i != 7);
        }
        if self.contains(Self::OMIT_1) && intervals.iter().any(|&i| i != 0) {
            intervals.retain(|&i| i != 0);
        }

        intervals.sort_unstable();
        intervals.dedup();
        intervals
    }

    /// Writes the canonical parenthesized modifier list, or nothing when empty.
    pub fn write_to<W: fmt::Write>(self, out: &mut W) -> fmt::Result {
        if self.is_empty() {
            return Ok(());
        }
        const LABELS: [(ChordModifiers, &str); 14] = [
            (ChordModifiers::FLAT_5, "b5"),
            (ChordModifiers::SHARP_5, "#5"),
            (ChordModifiers::ADD_4, "add4"),
            (ChordModifiers::FLAT_9, "b9"),
            (ChordModifiers::NAT_9, "9"),
            (ChordModifiers::SHARP_9, "#9"),
            (ChordModifiers::NAT_11, "11"),
            (ChordModifiers::SHARP_11, "#11"),
            (ChordModifiers::FLAT_13, "b13"),
            (ChordModifiers::NAT_13, "13"),
            (ChordModifiers::ALT, "alt"),
            (ChordModifiers::OMIT_1, "no1"),
            (ChordModifiers::OMIT_3, "no3"),
            (ChordModifiers::OMIT_5, "no5"),
        ];
        out.write_str("(")?;
        let mut first = true;
        for (flag, label) in LABELS {
            if self.contains(flag) {
                if !first {
                    out.write_str(",")?;
                }
                out.write_str(label)?;
                first = false;
            }
        }
        out.write_str(")")
    }
}

impl fmt::Display for ChordModifiers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write_to(f)
    }
}

/// The upper chord of a polychord (upper structure), such as the `D` in `D//C`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct UpperChord {
    /// The root of the upper chord.
    pub root: PitchClass,
    /// Its quality above `root`.
    pub quality: Quality,
    /// Any alterations, added tensions, or omissions on the upper chord.
    pub modifiers: ChordModifiers,
}

impl UpperChord {
    /// An upper structure with no extra modifiers.
    pub fn new(root: PitchClass, quality: Quality) -> Self {
        Self {
            root,
            quality,
            modifiers: ChordModifiers::EMPTY,
        }
    }

    /// Semitone offsets above `self.root`, ascending.
    pub fn intervals(self) -> Vec<i32> {
        self.modifiers.apply(self.quality.intervals())
    }

    /// Moves the upper chord by `semitones`.
    pub fn transposed(self, semitones: i32) -> Self {
        Self {
            root: self.root.transposed(semitones),
            ..self
        }
    }

    /// Writes the upper chord using `spelling`.
    fn write_name<W: fmt::Write>(&self, out: &mut W, spelling: Spelling) -> fmt::Result {
        write!(
            out,
            "{}{}{}",
            self.root.name(spelling),
            self.quality.suffix(),
            self.modifiers
        )
    }

    /// Parses an upper chord symbol (no slash bass).
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let (root, quality, modifiers) = parse_chord_body(text)?;
        Some(Self {
            root,
            quality,
            modifiers,
        })
    }
}

/// Parses `<root><quality>[<modifiers>]` without slash bass or polychord separators.
fn parse_chord_body(body: &str) -> Option<(PitchClass, Quality, ChordModifiers)> {
    if body.is_empty() {
        return None;
    }
    let mut split = body
        .chars()
        .next()
        .map(char::len_utf8)
        .unwrap_or(body.len());
    for (index, character) in body.char_indices().skip(1) {
        if matches!(character, '#' | 'b' | '♯' | '♭') {
            split = index + character.len_utf8();
        } else {
            break;
        }
    }
    let (root_text, quality_text) = body.split_at(split.min(body.len()));
    let root = PitchClass::parse(root_text)?;
    let (quality, modifiers) = Quality::parse_with_modifiers(quality_text)?;
    Some((root, quality, modifiers))
}

/// A chord: a root, a quality, optional modifiers, a bass note, and an optional upper structure.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    /// The note the chord is built on.
    pub root: PitchClass,
    /// Its shape above that root.
    pub quality: Quality,
    /// Arbitrary alterations, added tensions, and omissions applied on top of `quality`.
    pub modifiers: ChordModifiers,
    /// The note in the bass, when it is not the root — the `/E` of `C/E`.
    pub bass: Option<PitchClass>,
    /// An upper structure stacked above this chord — the `D` of `D//C`.
    pub upper: Option<UpperChord>,
}

impl Chord {
    /// A chord in root position.
    pub fn new(root: PitchClass, quality: Quality) -> Self {
        Self {
            root,
            quality,
            modifiers: ChordModifiers::EMPTY,
            bass: None,
            upper: None,
        }
    }

    /// This chord with `modifiers` applied.
    pub fn with_modifiers(self, modifiers: ChordModifiers) -> Self {
        Self { modifiers, ..self }
    }

    /// This chord over `bass`.
    pub fn over(self, bass: PitchClass) -> Self {
        Self {
            bass: Some(bass),
            ..self
        }
    }

    /// This chord with `upper` stacked above it as a polychord (`upper//self`).
    pub fn with_upper(self, upper: UpperChord) -> Self {
        Self {
            upper: Some(upper),
            ..self
        }
    }

    /// The note that actually sounds lowest: the slash bass when there is one.
    pub fn bass_class(self) -> PitchClass {
        self.bass.unwrap_or(self.root)
    }

    /// Semitones above `self.root`, ascending, including modifiers and any upper structure.
    pub fn intervals(self) -> Vec<i32> {
        let mut intervals = self.modifiers.apply(self.quality.intervals());
        if let Some(upper) = self.upper {
            let mut offset = self.root.distance_up_to(upper.root);
            let floor = intervals.last().copied().unwrap_or(0);
            while offset <= floor {
                offset += OCTAVE;
            }
            for tone in upper.intervals() {
                intervals.push(offset + tone);
            }
            intervals.sort_unstable();
            intervals.dedup();
        }
        intervals
    }

    /// The chord's pitch classes, root first (deduplicated).
    pub fn classes(self) -> Vec<PitchClass> {
        let mut out = Vec::new();
        for interval in self.intervals() {
            let class = self.root.transposed(interval);
            if !out.contains(&class) {
                out.push(class);
            }
        }
        out
    }

    /// The chord voiced upward from `low`, one note per interval.
    ///
    /// The root lands on the first pitch at or above `low` and the rest follow at their written
    /// intervals, so a ninth really does sound an octave and a tone above the root rather than
    /// being folded into the triad.
    pub fn voiced_from(self, low: i32) -> Vec<i32> {
        let mut root = low - low.rem_euclid(OCTAVE) + self.root.semitones();
        if root < low {
            root += OCTAVE;
        }
        self.intervals()
            .into_iter()
            .map(|interval| root + interval)
            .collect()
    }

    /// The chord voiced with its root within half an octave of `centre`, above or below.
    ///
    /// [`Self::voiced_from`] takes a floor, so its roots land in `centre..centre + 11` — the same
    /// span, sitting entirely above the pitch that was named. That is right for a part with a
    /// register to stay inside, and wrong for asking to hear a chord *around* middle C, which
    /// would come out an average of half an octave sharp of it.
    pub fn voiced_near(self, centre: i32) -> Vec<i32> {
        self.voiced_from(centre - OCTAVE / 2)
    }

    /// `true` when `pitch` is one of the chord's notes, in any octave.
    pub fn contains(self, pitch: PitchClass) -> bool {
        self.classes().contains(&pitch)
    }

    /// `true` when the MIDI pitch is one of the chord's notes.
    pub fn contains_midi(self, midi: i32) -> bool {
        self.contains(PitchClass::new(midi))
    }

    /// This chord moved by `semitones`.
    pub fn transposed(self, semitones: i32) -> Self {
        Self {
            root: self.root.transposed(semitones),
            quality: self.quality,
            modifiers: self.modifiers,
            bass: self.bass.map(|bass| bass.transposed(semitones)),
            upper: self.upper.map(|upper| upper.transposed(semitones)),
        }
    }

    /// The chord tone nearest to `midi`, preferring the lower one on a tie.
    pub fn nearest_tone(self, midi: i32) -> i32 {
        let mut best = midi;
        let mut best_distance = i32::MAX;
        for class in self.classes() {
            // Searching the octave either side is always enough to find the nearest.
            let base = midi - midi.rem_euclid(OCTAVE) + class.semitones();
            for candidate in [base - OCTAVE, base, base + OCTAVE] {
                let distance = (candidate - midi).abs();
                if distance < best_distance || (distance == best_distance && candidate < best) {
                    best_distance = distance;
                    best = candidate;
                }
            }
        }
        best
    }

    /// The chord's name, spelled the way `key` spells its accidentals.
    ///
    /// This is what belongs on screen. The IV of E flat major is A flat, and calling it G sharp —
    /// which is what a chord with no key to consult has to do — is the kind of wrongness a
    /// musician reads as a bug in the program.
    pub fn name_in(self, key: Key) -> String {
        let mut name = String::new();
        // Writing into a `String` cannot fail, so the error is unreachable rather than ignored.
        let _ = self.write_name(&mut name, key.spelling());
        name
    }

    /// Writes the chord using `spelling` for anything that needs an accidental.
    fn write_name<W: fmt::Write>(&self, out: &mut W, spelling: Spelling) -> fmt::Result {
        if let Some(upper) = self.upper {
            upper.write_name(out, spelling)?;
            out.write_str("//")?;
        }
        write!(
            out,
            "{}{}{}",
            self.root.name(spelling),
            self.quality.suffix(),
            self.modifiers
        )?;
        if let Some(bass) = self.bass {
            write!(out, "/{}", bass.name(spelling))?;
        }
        Ok(())
    }

    /// Reads a chord symbol such as `C`, `Am7`, `F#m7b5`, `G7(b9,#11)`, `C(no3)`, `G7/B`, or a
    /// polychord such as `D//C` (also accepting `D|C`).
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let (upper, lower_text) = if let Some((upper_text, lower_text)) = text.split_once("//") {
            (Some(UpperChord::parse(upper_text)?), lower_text.trim())
        } else if let Some((upper_text, lower_text)) = text.split_once('|') {
            (Some(UpperChord::parse(upper_text)?), lower_text.trim())
        } else {
            (None, text)
        };
        if lower_text.is_empty() {
            return None;
        }

        let (body, bass) = match lower_text.rsplit_once('/') {
            Some((body, bass)) => match PitchClass::parse(bass.trim()) {
                Some(bass) => (body, Some(bass)),
                None => (lower_text, None),
            },
            None => (lower_text, None),
        };
        let (root, quality, modifiers) = parse_chord_body(body)?;
        Some(Self {
            root,
            quality,
            modifiers,
            bass,
            upper,
        })
    }

    /// Identifies the most natural chord voiced by a set of simultaneously held MIDI pitches.
    ///
    /// Returns `None` when fewer than two distinct pitch classes are sounding. Root-position
    /// matches are preferred over inversions/slash chords, and simpler qualities over exotic
    /// ones. When no fixed [`Quality`] matches all sounding pitch classes exactly, falls back to
    /// common root-position or inverted voicings with omitted fifths (`no5`) and/or altered or
    /// extended tensions (`ChordModifiers`).
    pub fn identify(pitches: &[u8]) -> Option<Self> {
        let bass_midi = *pitches.iter().min()?;
        let bass = PitchClass::new(i32::from(bass_midi));

        let mut held_mask = 0u16;
        let mut pcs = Vec::with_capacity(12);
        for &midi in pitches {
            let pc = PitchClass::new(i32::from(midi));
            let bit = 1u16 << pc.semitones();
            if (held_mask & bit) == 0 {
                held_mask |= bit;
                pcs.push(pc);
            }
        }
        if pcs.len() < 2 {
            return None;
        }

        // 1. Exact pitch-class match against any known Quality.
        let mut best: Option<(u32, Self)> = None;
        for &root in &pcs {
            let rel_mask = rotate_mask_down(held_mask, root.semitones());
            for quality in Quality::ALL {
                if quality_pc_mask(quality) != rel_mask {
                    continue;
                }
                let inversion_penalty = if root == bass { 0 } else { 40 };
                let score = inversion_penalty + quality_identify_rank(quality);
                let candidate = if root == bass {
                    Self::new(root, quality)
                } else {
                    Self::new(root, quality).over(bass)
                };
                if best.is_none_or(|(best_score, _)| score < best_score) {
                    best = Some((score, candidate));
                }
            }
        }
        if let Some((_, chord)) = best {
            return Some(chord);
        }

        // 2. Fallback: exact match using a base quality + ChordModifiers (e.g. rootless/no5
        // voicings like C-E-Bb -> C7(no5), or combined alterations like C7(b9,#11)).
        const BASE_QUALITIES: [(Quality, u32); 7] = [
            (Quality::Dominant7, 0),
            (Quality::Major7, 1),
            (Quality::Minor7, 2),
            (Quality::Major, 3),
            (Quality::Minor, 4),
            (Quality::MinorMajor7, 5),
            (Quality::Dominant7Sus4, 6),
        ];
        const EXTRA_TENSIONS: [(i32, ChordModifiers); 8] = [
            (1, ChordModifiers::FLAT_9),
            (2, ChordModifiers::NAT_9),
            (3, ChordModifiers::SHARP_9),
            (5, ChordModifiers::NAT_11),
            (6, ChordModifiers::SHARP_11),
            (8, ChordModifiers::FLAT_13),
            (9, ChordModifiers::NAT_13),
            (6, ChordModifiers::FLAT_5),
        ];

        for &root in &pcs {
            let rel_mask = rotate_mask_down(held_mask, root.semitones());
            for (quality, base_rank) in BASE_QUALITIES {
                let full_mask = quality_pc_mask(quality);
                for omit5 in [false, true] {
                    let core_mask = if omit5 {
                        full_mask & !(1 << 7)
                    } else {
                        full_mask
                    };
                    // Every core tone (except possibly omitted 5th) must be present.
                    if (rel_mask & core_mask) != core_mask {
                        continue;
                    }
                    let extra_mask = rel_mask & !core_mask;
                    let mut mods = if omit5 {
                        ChordModifiers::OMIT_5
                    } else {
                        ChordModifiers::EMPTY
                    };
                    let mut explained = 0u16;
                    let mut extra_count = 0u32;
                    for pc in 1..12 {
                        let bit = 1u16 << pc;
                        if (extra_mask & bit) == 0 {
                            continue;
                        }
                        if let Some(&(_, flag)) =
                            EXTRA_TENSIONS.iter().find(|&&(semi, _)| semi == pc)
                        {
                            mods = mods.union(flag);
                            explained |= bit;
                            extra_count += 1;
                        }
                    }
                    if explained != extra_mask || mods.is_empty() {
                        continue;
                    }
                    let inversion_penalty = if root == bass { 0 } else { 40 };
                    let omit_penalty = if omit5 { 6 } else { 0 };
                    let score =
                        100 + inversion_penalty + base_rank + omit_penalty + extra_count * 4;
                    let mut candidate = Self::new(root, quality).with_modifiers(mods);
                    if root != bass {
                        candidate = candidate.over(bass);
                    }
                    if best.is_none_or(|(best_score, _)| score < best_score) {
                        best = Some((score, candidate));
                    }
                }
            }
        }
        best.map(|(_, chord)| chord)
    }
}

/// 12-bit pitch-class mask of `quality` relative to its root.
fn quality_pc_mask(quality: Quality) -> u16 {
    let mut mask = 0u16;
    for &interval in quality.intervals() {
        mask |= 1u16 << interval.rem_euclid(OCTAVE);
    }
    mask
}

/// Rotates a 12-bit pitch-class mask down by `root` semitones so `root` becomes bit 0.
fn rotate_mask_down(mask: u16, root: i32) -> u16 {
    let shift = root.rem_euclid(OCTAVE) as u32;
    let mask = mask & 0x0fff;
    ((mask >> shift) | (mask << (12 - shift))) & 0x0fff
}

/// Preference rank for [`Chord::identify`]: lower is preferred when two qualities share the same
/// pitch-class set (e.g. `Major` before `Add9`, `Minor7` before `Major6` when both match).
fn quality_identify_rank(quality: Quality) -> u32 {
    match quality {
        Quality::Major | Quality::Minor => 0,
        Quality::Dominant7 | Quality::Major7 | Quality::Minor7 => 2,
        Quality::Sus4 | Quality::Sus2 | Quality::Diminished | Quality::Augmented => 4,
        Quality::Power5 => 5,
        Quality::HalfDiminished7
        | Quality::Diminished7
        | Quality::MinorMajor7
        | Quality::Dominant7Sus4 => 6,
        Quality::Major6 | Quality::Minor6 | Quality::Add9 | Quality::MinorAdd9 => 8,
        Quality::Dominant9 | Quality::Major9 | Quality::Minor9 | Quality::Dominant9Sus4 => 10,
        Quality::Major6Add9
        | Quality::Minor6Add9
        | Quality::Add4
        | Quality::MinorAdd4
        | Quality::Add11
        | Quality::MinorAdd11 => 12,
        Quality::Dominant7Flat9
        | Quality::Dominant7Sharp9
        | Quality::Dominant7Sharp5
        | Quality::Dominant7Flat5
        | Quality::Dominant7Sharp11
        | Quality::Dominant7Flat13
        | Quality::Major7Sharp11
        | Quality::Major7Sharp5
        | Quality::Major7Flat5
        | Quality::Minor7Sharp5
        | Quality::DiminishedMajor7
        | Quality::Major7Sus4
        | Quality::Dominant7Sus2
        | Quality::Major7Sus2
        | Quality::Sus4Add9 => 14,
        Quality::Dominant11
        | Quality::Major11
        | Quality::Minor11
        | Quality::Dominant13
        | Quality::Major13
        | Quality::Minor13
        | Quality::Dominant13Sus4
        | Quality::MinorMajor9
        | Quality::MinorMajor11
        | Quality::MinorMajor13
        | Quality::HalfDiminished9
        | Quality::HalfDiminished11
        | Quality::Add13
        | Quality::MinorAdd13 => 16,
        Quality::Dominant7Altered | Quality::Quartal => 20,
    }
}

impl fmt::Display for Chord {
    /// Writes the chord as it would be written in the key of the same name.
    ///
    /// A chord on its own has no key to be spelled against, and the pitch class alone cannot
    /// decide: the same key of a piano is D sharp in E major and E flat in E flat major. Falling
    /// back to the chord's own major key gets the common cases right — E flat, A flat and B flat
    /// rather than D sharp, G sharp and A sharp — and is at least a rule rather than a habit.
    ///
    /// Anywhere the key *is* known, [`Chord::name_in`] is the right call and this is the wrong
    /// one.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write_name(f, Key::new(self.root, ScaleId::Major).spelling())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chord_with_no_key_is_spelled_as_the_key_of_its_own_name_would_be() {
        // `Display` has no key to consult, so it falls back to the major key of the same name.
        // That gets the common roots right, which is all a context-free rule can do.
        assert_eq!(Chord::parse("Eb").unwrap().to_string(), "Eb");
        assert_eq!(Chord::parse("D#").unwrap().to_string(), "Eb");
        assert_eq!(Chord::parse("Abm7").unwrap().to_string(), "Abm7");
        assert_eq!(Chord::parse("Bb").unwrap().to_string(), "Bb");
        assert_eq!(Chord::parse("Gb").unwrap().to_string(), "F#", "six of each");
    }

    #[test]
    fn a_chord_told_its_key_is_spelled_for_that_key() {
        let chord = Chord::parse("D#").unwrap();
        assert_eq!(chord.name_in(Key::parse("Eb major").unwrap()), "Eb");
        assert_eq!(chord.name_in(Key::parse("E major").unwrap()), "D#");

        let slash = Chord::parse("Bb/D").unwrap();
        assert_eq!(slash.name_in(Key::parse("F major").unwrap()), "Bb/D");
        assert_eq!(slash.name_in(Key::parse("B major").unwrap()), "A#/D");
    }

    fn class(name: &str) -> PitchClass {
        PitchClass::parse(name).unwrap()
    }

    fn names(classes: &[PitchClass]) -> Vec<&'static str> {
        classes.iter().map(|class| class.sharp_name()).collect()
    }

    #[test]
    fn triads_and_sevenths_spell_the_notes_they_should() {
        assert_eq!(
            names(&Chord::parse("C").unwrap().classes()),
            ["C", "E", "G"]
        );
        assert_eq!(
            names(&Chord::parse("Am").unwrap().classes()),
            ["A", "C", "E"]
        );
        assert_eq!(
            names(&Chord::parse("G7").unwrap().classes()),
            ["G", "B", "D", "F"]
        );
        assert_eq!(
            names(&Chord::parse("Cmaj7").unwrap().classes()),
            ["C", "E", "G", "B"]
        );
        assert_eq!(
            names(&Chord::parse("Bm7b5").unwrap().classes()),
            ["B", "D", "F", "A"],
            "the half-diminished chord of a major key"
        );
        assert_eq!(
            names(&Chord::parse("Bdim7").unwrap().classes()),
            ["B", "D", "F", "G#"]
        );
    }

    #[test]
    fn chord_symbols_parse_the_way_they_are_written() {
        assert_eq!(Chord::parse("C").unwrap().quality, Quality::Major);
        assert_eq!(Chord::parse("Cm").unwrap().quality, Quality::Minor);
        assert_eq!(Chord::parse("F#m7").unwrap().root, class("F#"));
        assert_eq!(Chord::parse("Bbmaj7").unwrap().root, class("Bb"));
        assert_eq!(Chord::parse("Ebm9").unwrap().quality, Quality::Minor9);
        assert_eq!(Chord::parse("G11").unwrap().quality, Quality::Dominant11);
        assert_eq!(Chord::parse("Cmaj11").unwrap().quality, Quality::Major11);
        assert_eq!(Chord::parse("Dm11").unwrap().quality, Quality::Minor11);
        assert_eq!(Chord::parse("C5").unwrap().quality, Quality::Power5);
        assert_eq!(Chord::parse("C6/9").unwrap().quality, Quality::Major6Add9);
        assert_eq!(Chord::parse("Cmadd9").unwrap().quality, Quality::MinorAdd9);
        assert_eq!(Chord::parse("Cadd11").unwrap().quality, Quality::Add11);
        assert_eq!(Chord::parse("Cmaj13").unwrap().quality, Quality::Major13);
        assert_eq!(Chord::parse("Cm13").unwrap().quality, Quality::Minor13);
        assert_eq!(
            Chord::parse("G7sus4").unwrap().quality,
            Quality::Dominant7Sus4
        );
        assert_eq!(Chord::parse("Am/C").unwrap().bass, Some(class("C")));
        assert_eq!(Chord::parse("C/G").unwrap().bass_class(), class("G"));
        assert_eq!(
            Chord::parse("C").unwrap().bass_class(),
            class("C"),
            "no slash means the root sounds lowest"
        );
        assert!(Chord::parse("Xm7").is_none());
        assert!(Chord::parse("Cwhat").is_none());
        assert!(Chord::parse("").is_none());
    }

    #[test]
    fn every_quality_round_trips_and_ascends() {
        for quality in Quality::ALL {
            assert_eq!(
                Quality::parse(quality.suffix()),
                Some(quality),
                "{quality:?}"
            );
            let chord = Chord::new(class("C"), quality);
            assert_eq!(Chord::parse(&chord.to_string()), Some(chord), "{chord}");

            let intervals = quality.intervals();
            assert_eq!(intervals[0], 0, "{quality:?} does not start on its root");
            assert!(
                intervals.windows(2).all(|pair| pair[0] < pair[1]),
                "{quality:?} is not ascending"
            );
        }
    }

    #[test]
    fn voicing_upward_puts_the_root_at_or_above_the_floor() {
        let c = Chord::parse("C").unwrap();
        assert_eq!(c.voiced_from(60), vec![60, 64, 67]);
        assert_eq!(c.voiced_from(61), vec![72, 76, 79], "the next C above");
        assert_eq!(c.voiced_from(48), vec![48, 52, 55]);

        // A ninth really is an octave and a tone up, not folded into the triad.
        assert_eq!(
            Chord::parse("C9").unwrap().voiced_from(48),
            vec![48, 52, 55, 58, 62]
        );
        assert_eq!(
            Chord::parse("C11").unwrap().voiced_from(48),
            vec![48, 52, 55, 58, 62, 65]
        );
        assert_eq!(
            Chord::parse("Cadd11").unwrap().voiced_from(48),
            vec![48, 52, 55, 65],
            "an added eleventh does not imply a seventh or ninth"
        );
        assert_eq!(
            Chord::parse("C6/9").unwrap().voiced_from(48),
            vec![48, 52, 55, 57, 62]
        );
    }

    #[test]
    fn voicing_near_a_centre_straddles_it_where_voicing_upward_sits_above_it() {
        // Both bound a progression to one octave of movement — that is not the difference. The
        // difference is *which* octave: from a floor, I–V–vi–IV in C sits above middle C and
        // averages a fourth sharp of it; around the same pitch it sits either side.
        let roots = |voice: fn(Chord) -> Vec<i32>| -> Vec<i32> {
            ["C", "G", "Am", "F"]
                .iter()
                .map(|name| voice(Chord::parse(name).unwrap())[0])
                .collect()
        };
        assert_eq!(roots(|chord| chord.voiced_from(60)), vec![60, 67, 69, 65]);
        assert_eq!(roots(|chord| chord.voiced_near(60)), vec![60, 55, 57, 65]);

        // Every root lands within half an octave of the centre, whichever chord it is.
        for semitone in 0..12 {
            let chord = Chord::new(PitchClass::new(semitone), Quality::Major);
            let root = chord.voiced_near(60)[0];
            assert!((root - 60).abs() <= 6, "{semitone} landed on {root}");
        }
    }

    #[test]
    fn the_nearest_chord_tone_is_the_nearest_one() {
        let c = Chord::parse("C").unwrap();
        assert_eq!(c.nearest_tone(60), 60, "already a chord tone");
        assert_eq!(c.nearest_tone(61), 60, "C# falls to C");
        assert_eq!(
            c.nearest_tone(62),
            60,
            "D is a tone from both, and ties low"
        );
        assert_eq!(c.nearest_tone(63), 64, "D# rises to E");
        assert_eq!(c.nearest_tone(66), 67, "F# rises to G");
    }

    #[test]
    fn adding_a_seventh_follows_the_triad_underneath() {
        assert_eq!(Quality::Major.with_seventh(), Quality::Major7);
        assert_eq!(Quality::Minor.with_seventh(), Quality::Minor7);
        assert_eq!(Quality::Diminished.with_seventh(), Quality::HalfDiminished7);
        assert_eq!(
            Quality::Dominant7.with_seventh(),
            Quality::Dominant7,
            "a chord that already has one is left alone"
        );
        assert!(Quality::Major7.has_seventh());
        assert!(!Quality::Major.has_seventh());
        assert!(Quality::Diminished7.has_seventh());
    }

    #[test]
    fn adding_a_ninth_keeps_the_seventh_that_was_there() {
        assert_eq!(Quality::Major7.with_ninth(), Quality::Major9);
        assert_eq!(Quality::Dominant7.with_ninth(), Quality::Dominant9);
        assert_eq!(Quality::Minor7.with_ninth(), Quality::Minor9);
        assert_eq!(Quality::Major.with_ninth(), Quality::Add9);
        assert_eq!(Quality::Major6.with_ninth(), Quality::Major6Add9);
        assert_eq!(
            Quality::Diminished7.with_ninth(),
            Quality::Diminished7,
            "nothing sensible to add"
        );
    }

    #[test]
    fn adding_an_eleventh_keeps_the_ninth_and_seventh_that_were_there() {
        assert_eq!(Quality::Major9.with_eleventh(), Quality::Major11);
        assert_eq!(Quality::Dominant9.with_eleventh(), Quality::Dominant11);
        assert_eq!(Quality::Minor9.with_eleventh(), Quality::Minor11);
        assert_eq!(
            Quality::Diminished7.with_eleventh(),
            Quality::Diminished7,
            "nothing sensible to add"
        );
    }

    #[test]
    fn transposing_moves_the_bass_with_the_root() {
        let up = Chord::parse("Am/C").unwrap().transposed(2);
        assert_eq!(up.root, class("B"));
        assert_eq!(up.bass, Some(class("D")));
        assert_eq!(up.quality, Quality::Minor);
    }

    #[test]
    fn membership_ignores_the_octave() {
        let g7 = Chord::parse("G7").unwrap();
        assert!(g7.contains(class("F")));
        assert!(g7.contains_midi(53), "F3");
        assert!(g7.contains_midi(77), "F5");
        assert!(!g7.contains_midi(60), "C is not in G7");
    }

    #[test]
    fn altered_extended_omitted_and_polychord_symbols_parse_and_round_trip() {
        let symbols = [
            "G7b5",
            "G7#5",
            "G7b9",
            "G7#9",
            "G7#11",
            "G7b13",
            "G7alt",
            "Fmaj7#11",
            "Cmaj7#5",
            "Cmaj7b5",
            "Am7#5",
            "Bm9b5",
            "Bm11b5",
            "BdimMaj7",
            "G9sus4",
            "G13sus4",
            "Cmaj7sus4",
            "G7sus2",
            "Cmaj7sus2",
            "Gsus4add9",
            "Am6/9",
            "AmMaj9",
            "AmMaj11",
            "AmMaj13",
            "Amadd11",
            "Cadd4",
            "Amadd4",
            "Cadd13",
            "Amadd13",
            "Cquartal",
            "G7(b9,#11)",
            "G7(#9,b13)",
            "C(no3)",
            "Am7(no5)",
            "Cadd9(#11)",
            "D//C",
            "F#m//Cmaj7",
        ];
        for symbol in symbols {
            let chord =
                Chord::parse(symbol).unwrap_or_else(|| panic!("failed to parse `{symbol}`"));
            let printed = chord.to_string();
            assert_eq!(
                Chord::parse(&printed),
                Some(chord),
                "`{symbol}` printed as `{printed}` did not round-trip"
            );
        }

        // Aliases: aug7, augMaj7, dim(maj7), omit3, unparenthesized chained modifiers, pipe polychord.
        assert_eq!(
            Chord::parse("Gaug7").unwrap().quality,
            Quality::Dominant7Sharp5
        );
        assert_eq!(
            Chord::parse("CaugMaj7").unwrap().quality,
            Quality::Major7Sharp5
        );
        assert_eq!(
            Chord::parse("Bdim(maj7)").unwrap().quality,
            Quality::DiminishedMajor7
        );
        assert_eq!(
            Chord::parse("C(omit3)").unwrap(),
            Chord::parse("C(no3)").unwrap()
        );
        assert_eq!(
            Chord::parse("G7b9#11").unwrap(),
            Chord::parse("G7(b9,#11)").unwrap()
        );
        assert_eq!(Chord::parse("D|C").unwrap(), Chord::parse("D//C").unwrap());

        // Intervals reflect omissions and upper structures accurately.
        assert_eq!(Chord::parse("C(no3)").unwrap().intervals(), vec![0, 7]);
        assert_eq!(
            Chord::parse("Cm7(no5)").unwrap().intervals(),
            vec![0, 3, 10]
        );
        let poly = Chord::parse("D//C").unwrap();
        assert_eq!(poly.intervals(), vec![0, 4, 7, 14, 18, 21]);
        assert!(poly.contains(class("F#")));
    }

    #[test]
    fn identify_recognizes_triads_sevenths_inversions_altered_and_no5_voicings() {
        // Fewer than two distinct pitch classes cannot form a chord.
        assert_eq!(Chord::identify(&[]), None);
        assert_eq!(Chord::identify(&[60]), None);
        assert_eq!(Chord::identify(&[48, 60, 72]), None);

        assert_eq!(Chord::identify(&[60, 64, 67]).unwrap().to_string(), "C");
        assert_eq!(Chord::identify(&[64, 67, 72]).unwrap().to_string(), "C/E");
        assert_eq!(
            Chord::identify(&[60, 64, 67, 71]).unwrap().to_string(),
            "Cmaj7"
        );
        assert_eq!(
            Chord::identify(&[60, 64, 67, 69]).unwrap().to_string(),
            "C6"
        );
        assert_eq!(
            Chord::identify(&[57, 60, 64, 67]).unwrap().to_string(),
            "Am7"
        );
        assert_eq!(Chord::identify(&[60, 62, 67]).unwrap().to_string(), "Csus2");
        assert_eq!(Chord::identify(&[55, 60, 62]).unwrap().to_string(), "Gsus4");
        assert_eq!(Chord::identify(&[60, 67]).unwrap().to_string(), "C5");
        assert_eq!(
            Chord::identify(&[60, 64, 67, 70, 73]).unwrap().to_string(),
            "C7b9"
        );
        assert_eq!(
            Chord::identify(&[60, 64, 67, 70, 75]).unwrap().to_string(),
            "C7#9"
        );
        assert_eq!(
            Chord::identify(&[60, 65, 67, 70, 74]).unwrap().to_string(),
            "C9sus4"
        );
        // Common jazz shell voicing (root + 3rd + 7th, omitted 5th).
        assert_eq!(
            Chord::identify(&[60, 64, 70]).unwrap().to_string(),
            "C7(no5)"
        );
    }
}
